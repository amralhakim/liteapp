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

// CLSID_ShellLink: {00021401-0000-0000-C000-000000000046}
const CLSID_SHELL_LINK: Guid = Guid {
    data1: 0x0002_1401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
// IID_IShellLinkW: {000214F9-0000-0000-C000-000000000046}
const IID_ISHELL_LINK_W: Guid = Guid {
    data1: 0x0002_14F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
// IID_IPersistFile: {0000010B-0000-0000-C000-000000000046}
const IID_IPERSIST_FILE: Guid = Guid {
    data1: 0x0000_010B,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const CLSCTX_INPROC_SERVER: u32 = 1;
const COINIT_APARTMENTTHREADED: u32 = 2;

#[repr(C)]
struct ComObj {
    vtbl: *const usize,
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(pv_reserved: *const std::ffi::c_void, dw_co_init: u32) -> i32;
    fn CoCreateInstance(
        rclsid: *const Guid,
        p_unk_outer: *mut std::ffi::c_void,
        dw_cls_context: u32,
        riid: *const Guid,
        ppv: *mut *mut ComObj,
    ) -> i32;
}

/// Creates a Windows `.lnk` shortcut WITH `System.AppUserModel.ID` stamped inside it via COM.
/// This causes Windows Shell to index the app into `FOLDERID_AppsFolder` under `app_id`,
/// so Taskbar, Start Menu, and docks like Windhawk `mac-island-dock` load the real website icon.
pub fn create_shortcut_with_aumid(
    lnk_path: &Path,
    exe_path: &Path,
    args: &str,
    icon_path: &str,
    description: &str,
    app_id: &str,
) -> bool {
    if let Some(parent) = lnk_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    unsafe {
        let _ = CoInitializeEx(null(), COINIT_APARTMENTTHREADED);
        let mut sl: *mut ComObj = null_mut();
        if CoCreateInstance(
            &CLSID_SHELL_LINK,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut sl,
        ) < 0
            || sl.is_null()
        {
            return false;
        }
        let vt = (*sl).vtbl;
        // IShellLinkW vtable offsets:
        // 0 QueryInterface, 1 AddRef, 2 Release, 7 SetDescription, 9 SetWorkingDirectory,
        // 11 SetArguments, 17 SetIconLocation, 20 SetPath
        let qi: unsafe extern "system" fn(*mut ComObj, *const Guid, *mut *mut ComObj) -> i32 =
            std::mem::transmute(*vt.add(0));
        let release: unsafe extern "system" fn(*mut ComObj) -> u32 =
            std::mem::transmute(*vt.add(2));
        let set_desc: unsafe extern "system" fn(*mut ComObj, *const u16) -> i32 =
            std::mem::transmute(*vt.add(7));
        let set_dir: unsafe extern "system" fn(*mut ComObj, *const u16) -> i32 =
            std::mem::transmute(*vt.add(9));
        let set_args: unsafe extern "system" fn(*mut ComObj, *const u16) -> i32 =
            std::mem::transmute(*vt.add(11));
        let set_icon: unsafe extern "system" fn(*mut ComObj, *const u16, i32) -> i32 =
            std::mem::transmute(*vt.add(17));
        let set_path: unsafe extern "system" fn(*mut ComObj, *const u16) -> i32 =
            std::mem::transmute(*vt.add(20));

        let exe_w = to_wide(&exe_path.to_string_lossy());
        let args_w = to_wide(args);
        let dir_w = to_wide(&exe_path.parent().unwrap_or(Path::new(".")).to_string_lossy());
        let desc_w = to_wide(description);
        let exe_str = exe_path.to_string_lossy();
        let ico_str = if !icon_path.is_empty() && Path::new(icon_path).exists() {
            icon_path
        } else {
            &*exe_str
        };
        let ico_w = to_wide(ico_str);
        let _ = set_path(sl, exe_w.as_ptr());
        let _ = set_args(sl, args_w.as_ptr());
        let _ = set_dir(sl, dir_w.as_ptr());
        let _ = set_desc(sl, desc_w.as_ptr());
        let _ = set_icon(sl, ico_w.as_ptr(), 0);

        if !app_id.is_empty() {
            let mut ps: *mut ComObj = null_mut();
            if qi(sl, &IID_IPROPERTY_STORE, &mut ps) >= 0 && !ps.is_null() {
                let store = ps as *mut IPropertyStore;
                set_prop_str(store, &PKEY_AUMID_ID, app_id);
                let _ = ((*(*store).vtbl).commit)(store);
                let _ = ((*(*store).vtbl).release)(store);
            }
        }

        let mut ok = false;
        let mut pf: *mut ComObj = null_mut();
        if qi(sl, &IID_IPERSIST_FILE, &mut pf) >= 0 && !pf.is_null() {
            let pvt = (*pf).vtbl;
            // IPersistFile::Save is vtable slot 6
            let save: unsafe extern "system" fn(*mut ComObj, *const u16, i32) -> i32 =
                std::mem::transmute(*pvt.add(6));
            let pf_rel: unsafe extern "system" fn(*mut ComObj) -> u32 =
                std::mem::transmute(*pvt.add(2));
            let lnk_w = to_wide(&lnk_path.to_string_lossy());
            ok = save(pf, lnk_w.as_ptr(), 1) >= 0;
            let _ = pf_rel(pf);
        }

        let _ = release(sl);
        ok
    }
}
