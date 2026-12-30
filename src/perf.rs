use std::collections::{HashMap, HashSet};
use std::mem::{size_of, zeroed};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, SetPriorityClass,
    BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_QUOTA,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
};

// Soft working-set flags: Windows trims cold pages above max, but NEVER blocks or OOM-kills active allocations.
const QUOTA_LIMITS_HARDWS_MIN_DISABLE: u32 = 0x0000_0002;
const QUOTA_LIMITS_HARDWS_MAX_DISABLE: u32 = 0x0000_0008;

#[repr(C)]
struct MemoryStatusEx {
    dw_length: u32,
    dw_memory_load: u32,
    ull_total_phys: u64,
    ull_avail_phys: u64,
    ull_total_page_file: u64,
    ull_avail_page_file: u64,
    ull_total_virtual: u64,
    ull_avail_virtual: u64,
    ull_avail_extended_virtual: u64,
}

#[repr(C)]
struct ProcessMemoryCounters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(attrs: *const std::ffi::c_void, initial_owner: i32, name: *const u16)
        -> HANDLE;
    fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    fn K32GetProcessMemoryInfo(
        process: HANDLE,
        ppsmem_counters: *mut ProcessMemoryCounters,
        cb: u32,
    ) -> i32;
}

fn to_wide(s: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// Returns `(total_ram_mb, avail_ram_mb)` from Windows.
pub fn system_ram_mb() -> (u64, u64) {
    unsafe {
        let mut ms: MemoryStatusEx = zeroed();
        ms.dw_length = size_of::<MemoryStatusEx>() as u32;
        if GlobalMemoryStatusEx(&mut ms) != 0 {
            return (
                ms.ull_total_phys / (1024 * 1024),
                ms.ull_avail_phys / (1024 * 1024),
            );
        }
    }
    (8192, 4096)
}

/// Computes a safe, dynamic V8 heap ceiling in MB based on installed system RAM
/// (12.5% of total RAM, clamped between 1024 MB and 4096 MB — never OOMs WASM sites, stops runaway leaks).
pub fn dynamic_v8_heap_mb() -> u64 {
    let (total_mb, _) = system_ram_mb();
    (total_mb / 8).clamp(1024, 4096)
}

/// Acquires a per-app named mutex. If an instance is already running, focuses its window and returns `None`.
pub fn acquire_single_instance(slug: &str, window_title: &str) -> Option<HANDLE> {
    let mutex_name = to_wide(&format!("Local\\LiteApp_Instance_{}", slug));
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if handle.is_null() {
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(handle);
            let title_w = to_wide(window_title);
            let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
            return None;
        }
        Some(handle)
    }
}

/// Gently lowers/restores ONLY the LiteApp host priority without starving WebView2's GPU compositor.
pub fn set_host_background_priority(background: bool) {
    let priority = if background {
        BELOW_NORMAL_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    unsafe {
        let h = GetCurrentProcess();
        SetPriorityClass(h, priority);
    }
}

fn collect_process_tree(root_pid: u32) -> Vec<u32> {
    let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return vec![root_pid];
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                children_map
                    .entry(entry.th32ParentProcessID)
                    .or_default()
                    .push(entry.th32ProcessID);
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }

    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![root_pid];
    while let Some(pid) = stack.pop() {
        if seen.insert(pid) {
            result.push(pid);
            if let Some(kids) = children_map.get(&pid) {
                for &k in kids {
                    stack.push(k);
                }
            }
        }
    }
    result
}

/// Dynamic soft-cap memory governor called ONLY when the app has been unfocused/idle.
/// Scales soft working-set ceiling to available system RAM (180–450 MB per process) and uses
/// `HARDWS_MAX_DISABLE` (soft hint only) so Windows pages out cold RAM without ever crashing or stalling GPU.
pub fn apply_dynamic_idle_soft_cap() {
    let (_, avail_mb) = system_ram_mb();
    // Tighter when system RAM is scarce, roomier when plenty is free
    let soft_max_mb = (avail_mb / 16).clamp(180, 450);
    let soft_max_bytes = (soft_max_mb as usize) * 1024 * 1024;
    let soft_min_bytes = 48usize * 1024 * 1024;

    let root_pid = unsafe { GetCurrentProcessId() };
    let pids = collect_process_tree(root_pid);

    for pid in pids {
        unsafe {
            let h = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
                0,
                pid,
            );
            if h.is_null() {
                continue;
            }
            let mut pmc: ProcessMemoryCounters = zeroed();
            pmc.cb = size_of::<ProcessMemoryCounters>() as u32;
            if K32GetProcessMemoryInfo(h, &mut pmc, pmc.cb) != 0
                && pmc.working_set_size > soft_max_bytes
            {
                let _ = SetProcessWorkingSetSizeEx(
                    h,
                    soft_min_bytes,
                    soft_max_bytes,
                    QUOTA_LIMITS_HARDWS_MIN_DISABLE | QUOTA_LIMITS_HARDWS_MAX_DISABLE,
                );
            }
            CloseHandle(h);
        }
    }
}
