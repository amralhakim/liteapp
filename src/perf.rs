use std::collections::{HashMap, HashSet};
use std::mem::{size_of, zeroed};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, ProcessPowerThrottling, SetPriorityClass,
    SetProcessInformation, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
    PROCESS_SET_QUOTA,
};

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(attrs: *const std::ffi::c_void, initial_owner: i32, name: *const u16)
        -> HANDLE;
}
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
};

fn to_wide(s: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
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

/// Collects this process's PID plus all descendant processes (WebView2 browser/renderer/gpu children).
fn collect_process_tree(root_pid: u32) -> Vec<u32> {
    let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE || snap.is_null() {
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

/// Applies native Windows 11 Efficiency Mode (EcoQoS), process priority, and optional RAM working-set trim
/// across the LiteApp host and all its WebView2 child processes.
pub fn set_background_efficiency(background: bool) {
    let root_pid = unsafe { GetCurrentProcessId() };
    let pids = collect_process_tree(root_pid);

    let priority = if background {
        BELOW_NORMAL_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };

    let mut throttle = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if background {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };

    for pid in pids {
        unsafe {
            let h = OpenProcess(
                PROCESS_SET_INFORMATION | PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            );
            if h.is_null() {
                continue;
            }
            SetPriorityClass(h, priority);
            SetProcessInformation(
                h,
                ProcessPowerThrottling,
                &mut throttle as *mut _ as *const _,
                size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            );
            if background {
                // Immediately flush unused pages out of working set RAM
                SetProcessWorkingSetSizeEx(h, usize::MAX, usize::MAX, 0);
            }
            CloseHandle(h);
        }
    }
}
