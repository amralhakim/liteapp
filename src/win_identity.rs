use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

#[repr(C)]
#[derive(Copy, Clone)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
#[derive(Copy, Clone)]
struct PropertyKey {
    fmtid: Guid,
    pid: u32,
}

#[repr(C)]
struct PropVariant {
    vt: u16,
    w_reserved1: u16,
    w_reserved2: u16,
    w_reserved3: u16,
    data: u64,
    padding: u64,
}

const VT_LPWSTR: u16 = 31;
const GCLP_HICON: i32 = -14;
const GCLP_HICONSM: i32 = -34;
const HKEY_CURRENT_USER: isize = -2147483647i32 as isize;
const REG_SZ: u32 = 1;
const KEY_WRITE: u32 = 0x20006;

// {886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99}
const IID_IPROPERTY_STORE: Guid = Guid {
    data1: 0x886D_8EEB,
    data2: 0x8CF2,
    data3: 0x4446,
    data4: [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99],
};

// PKEY_AppUserModel_* FMTID: {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}
const FMTID_APP_USER_MODEL: Guid = Guid {
    data1: 0x9F4C_2855,
    data2: 0x9F79,
    data3: 0x4B39,
    data4: [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
};

const PKEY_AUMID_RELAUNCH_COMMAND: PropertyKey = PropertyKey {
    fmtid: FMTID_APP_USER_MODEL,
    pid: 2,
};
const PKEY_AUMID_RELAUNCH_ICON_RESOURCE: PropertyKey = PropertyKey {
    fmtid: FMTID_APP_USER_MODEL,
    pid: 3,
};
const PKEY_AUMID_RELAUNCH_DISPLAY_NAME: PropertyKey = PropertyKey {
    fmtid: FMTID_APP_USER_MODEL,
    pid: 4,
};
const PKEY_AUMID_ID: PropertyKey = PropertyKey {
    fmtid: FMTID_APP_USER_MODEL,
    pid: 5,
};

#[repr(C)]
struct IPropertyStoreVtbl {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(this: *mut IPropertyStore) -> u32,
    get_count: usize,
    get_at: usize,
    get_value: usize,
    set_value: unsafe extern "system" fn(
        this: *mut IPropertyStore,
        key: *const PropertyKey,
        propvar: *const PropVariant,
    ) -> i32,
    commit: unsafe extern "system" fn(this: *mut IPropertyStore) -> i32,
}

#[repr(C)]
struct IPropertyStore {
    vtbl: *const IPropertyStoreVtbl,
}

#[link(name = "shell32")]
extern "system" {
    fn SHGetPropertyStoreForWindow(
        hwnd: isize,
        riid: *const Guid,
        ppv: *mut *mut IPropertyStore,
    ) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn SetClassLongPtrW(hwnd: isize, index: i32, new_long: isize) -> isize;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegCreateKeyExW(
        hkey: isize,
        sub_key: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        sam_desired: u32,
        security_attributes: *const std::ffi::c_void,
        phk_result: *mut isize,
        lpdw_disposition: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        hkey: isize,
        value_name: *const u16,
        reserved: u32,
        dw_type: u32,
        lp_data: *const u8,
        cb_data: u32,
    ) -> i32;
    fn RegCloseKey(hkey: isize) -> i32;
    fn RegDeleteTreeW(hkey: isize, sub_key: *const u16) -> i32;
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

unsafe fn set_prop_str(store: *mut IPropertyStore, key: &PropertyKey, value: &str) {
    let wide = to_wide(value);
    let pv = PropVariant {
        vt: VT_LPWSTR,
        w_reserved1: 0,
        w_reserved2: 0,
        w_reserved3: 0,
        data: wide.as_ptr() as u64,
        padding: 0,
    };
    let _ = ((*(*store).vtbl).set_value)(store, key, &pv);
}

/// Stamps official Windows Shell AppUserModelID + Relaunch icon/command/name onto the HWND
/// so Windows 11 Taskbar, Alt+Tab, and third-party docks (like Windhawk mac-island-dock)
/// always display the real website icon instead of a generic executable icon.
pub fn apply_hwnd_app_identity(
    hwnd: isize,
    app_id: &str,
    display_name: &str,
    icon_path: &str,
    relaunch_cmd: &str,
) {
    unsafe {
        let mut store: *mut IPropertyStore = null_mut();
        let hr = SHGetPropertyStoreForWindow(hwnd, &IID_IPROPERTY_STORE, &mut store);
        if hr >= 0 && !store.is_null() {
            set_prop_str(store, &PKEY_AUMID_ID, app_id);
            set_prop_str(store, &PKEY_AUMID_RELAUNCH_DISPLAY_NAME, display_name);
            if !relaunch_cmd.is_empty() {
                set_prop_str(store, &PKEY_AUMID_RELAUNCH_COMMAND, relaunch_cmd);
            }
            if !icon_path.is_empty() && Path::new(icon_path).exists() {
                let icon_res = format!("{},0", icon_path);
                set_prop_str(store, &PKEY_AUMID_RELAUNCH_ICON_RESOURCE, &icon_res);
            }
            let _ = ((*(*store).vtbl).commit)(store);
            let _ = ((*(*store).vtbl).release)(store);
        }
    }
}

/// Also sets window-class HICONs (`GCLP_HICON` / `GCLP_HICONSM`) for docks/switchers that inspect the class icon.
pub fn apply_class_icons(hwnd: isize, h_big: isize, h_small: isize) {
    unsafe {
        if h_big != 0 {
            SetClassLongPtrW(hwnd, GCLP_HICON, h_big);
        }
        if h_small != 0 {
            SetClassLongPtrW(hwnd, GCLP_HICONSM, h_small);
        }
    }
}

/// Registers HKCU\Software\Classes\AppUserModelId\<app_id> with DisplayName and IconUri (no admin needed).
pub fn register_app_id(app_id: &str, display_name: &str, icon_path: &str) {
    let sub = to_wide(&format!("Software\\Classes\\AppUserModelId\\{}", app_id));
    unsafe {
        let mut hk: isize = 0;
        let mut disp: u32 = 0;
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            0,
            null(),
            0,
            KEY_WRITE,
            null(),
            &mut hk,
            &mut disp,
        ) == 0
        {
            let name_w = to_wide(display_name);
            let dn = to_wide("DisplayName");
            let _ = RegSetValueExW(
                hk,
                dn.as_ptr(),
                0,
                REG_SZ,
                name_w.as_ptr() as *const u8,
                (name_w.len() * 2) as u32,
            );
            if !icon_path.is_empty() && Path::new(icon_path).exists() {
                let ico_w = to_wide(icon_path);
                let iu = to_wide("IconUri");
                let _ = RegSetValueExW(
                    hk,
                    iu.as_ptr(),
                    0,
                    REG_SZ,
                    ico_w.as_ptr() as *const u8,
                    (ico_w.len() * 2) as u32,
                );
            }
            let _ = RegCloseKey(hk);
        }
    }
}

pub fn unregister_app_id(app_id: &str) {
    let sub = to_wide(&format!("Software\\Classes\\AppUserModelId\\{}", app_id));
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, sub.as_ptr());
    }
}
