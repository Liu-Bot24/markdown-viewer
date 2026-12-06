use crate::dialogs::ask_task_dialog;
use std::path::Path;
use std::process::Command;

const RISKY_EXTS: &[&str] = &[
    "exe", "bat", "cmd", "com", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "msi", "msix",
    "scr", "lnk", "reg", "hta", "cpl", "jar", "appx", "appxbundle", "msixbundle", "pif", "psm1",
    "sh",
];

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
pub fn set_app_user_model_id(id: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let w = to_wide(id);
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(PCWSTR(w.as_ptr()));
    }
}

#[cfg(windows)]
pub fn add_recent_doc(path: &str) {
    use windows::Win32::UI::Shell::{SHAddToRecentDocs, SHARD_PATHW};
    let w = to_wide(path);
    unsafe {
        SHAddToRecentDocs(SHARD_PATHW.0 as u32, Some(w.as_ptr() as *const std::ffi::c_void));
    }
}

pub fn open_external(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:"))
    {
        return false;
    }
    shell_execute_open(url).is_ok()
}

pub fn reveal_in_explorer(path: &str) -> bool {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{ILCreateFromPathW, SHOpenFolderAndSelectItems};

        let norm = path.replace('/', "\\");
        let w = to_wide(&norm);
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let pidl = ILCreateFromPathW(PCWSTR(w.as_ptr()));
            if !pidl.is_null() {
                let ok = SHOpenFolderAndSelectItems(pidl, None, 0).is_ok();
                CoTaskMemFree(Some(pidl as *const std::ffi::c_void));
                if ok {
                    return true;
                }
            }
        }
        // Fallback: explorer.exe /select,<path>
        Command::new("explorer.exe")
            .arg(format!("/select,{}", norm))
            .spawn()
            .is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

pub fn open_path(path: &str, parent_hwnd: Option<isize>) -> String {
    let p = Path::new(path);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if RISKY_EXTS.contains(&ext.as_str()) {
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(path);
        let choice = ask_task_dialog(
            parent_hwnd,
            "warning",
            "可执行文件",
            &format!("“{}”是可执行或脚本文件。", name),
            Some("直接打开会运行它。建议先在资源管理器中查看。"),
            &[
                "在资源管理器中显示".to_string(),
                "仍然打开".to_string(),
                "取消".to_string(),
            ],
            0,
            2,
        );
        if choice == 0 {
            reveal_in_explorer(path);
        }
        if choice != 1 {
            return String::new();
        }
    }

    match shell_execute_open(path) {
        Ok(()) => String::new(),
        Err(e) => e,
    }
}

pub fn open_with(path: &str) -> bool {
    let norm = path.replace('/', "\\");
    Command::new("rundll32.exe")
        .args(["shell32.dll,OpenAs_RunDLL", &norm])
        .spawn()
        .is_ok()
}

fn shell_execute_open(target: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let op = to_wide("open");
        let file = to_wide(target);
        let res = unsafe {
            ShellExecuteW(
                HWND(std::ptr::null_mut()),
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res.0 as isize) > 32 {
            Ok(())
        } else {
            Err(format!("ShellExecuteW failed ({})", res.0 as isize))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = target;
        Err("unsupported platform".into())
    }
}

pub fn clipboard_write(text: &str) -> bool {
    arboard::Clipboard::new()
        .and_then(|mut cb| cb.set_text(text.to_string()))
        .is_ok()
}

pub fn clipboard_read() -> String {
    arboard::Clipboard::new()
        .and_then(|mut cb| cb.get_text())
        .unwrap_or_default()
}
