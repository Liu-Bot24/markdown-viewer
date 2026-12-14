use serde_json::Value;
use std::path::PathBuf;

#[cfg(windows)]
struct WinOwner(raw_window_handle::RawWindowHandle);

#[cfg(windows)]
impl raw_window_handle::HasWindowHandle for WinOwner {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(self.0) })
    }
}

#[cfg(windows)]
impl raw_window_handle::HasDisplayHandle for WinOwner {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        let dh = raw_window_handle::RawDisplayHandle::Windows(
            raw_window_handle::WindowsDisplayHandle::new(),
        );
        Ok(unsafe { raw_window_handle::DisplayHandle::borrow_raw(dh) })
    }
}

#[cfg(windows)]
fn make_owner(parent_hwnd: Option<isize>) -> Option<WinOwner> {
    let nz = std::num::NonZeroIsize::new(parent_hwnd?)?;
    let wh = raw_window_handle::Win32WindowHandle::new(nz);
    Some(WinOwner(raw_window_handle::RawWindowHandle::Win32(wh)))
}

pub fn open_file_dialog(parent_hwnd: Option<isize>) -> Vec<PathBuf> {
    let mut dlg = rfd::FileDialog::new()
        .set_title("打开 Markdown 文件")
        .add_filter("Markdown", &["md", "markdown", "mdown", "mkd", "mkdn", "mdwn"])
        .add_filter("所有文件", &["*"]);
    #[cfg(windows)]
    if let Some(owner) = make_owner(parent_hwnd) {
        dlg = dlg.set_parent(&owner);
        return dlg.pick_files().unwrap_or_default();
    }
    #[cfg(not(windows))]
    let _ = parent_hwnd;
    dlg.pick_files().unwrap_or_default()
}

pub fn open_folder_dialog(parent_hwnd: Option<isize>) -> Option<PathBuf> {
    let mut dlg = rfd::FileDialog::new().set_title("打开文件夹");
    #[cfg(windows)]
    if let Some(owner) = make_owner(parent_hwnd) {
        dlg = dlg.set_parent(&owner);
        return dlg.pick_folder();
    }
    #[cfg(not(windows))]
    let _ = parent_hwnd;
    dlg.pick_folder()
}

/// Where to save an exported PDF; always ends in `.pdf`. None when cancelled.
pub fn save_pdf_dialog(parent_hwnd: Option<isize>, dir: Option<&str>, name: &str) -> Option<PathBuf> {
    let mut dlg = rfd::FileDialog::new()
        .set_title("导出为 PDF")
        .add_filter("PDF 文档", &["pdf"])
        .set_file_name(name);
    if let Some(d) = dir.filter(|d| std::path::Path::new(d).is_dir()) {
        dlg = dlg.set_directory(d);
    }
    #[cfg(windows)]
    if let Some(owner) = make_owner(parent_hwnd) {
        dlg = dlg.set_parent(&owner);
    }
    #[cfg(not(windows))]
    let _ = parent_hwnd;
    let p = dlg.save_file()?;
    let is_pdf = p
        .extension()
        .map(|e| e.to_string_lossy().eq_ignore_ascii_case("pdf"))
        .unwrap_or(false);
    Some(if is_pdf {
        p
    } else {
        let mut s = p.into_os_string();
        s.push(".pdf");
        PathBuf::from(s)
    })
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Show a Win32 TaskDialog with custom button labels (matching Electron's dialog.showMessageBox).
/// Returns the 0-based index of the clicked button (or `cancel_id` when dismissed via Esc/X).
#[cfg(windows)]
pub fn ask_task_dialog(
    parent_hwnd: Option<isize>,
    kind: &str,
    title: &str,
    message: &str,
    detail: Option<&str>,
    buttons: &[String],
    default_id: usize,
    cancel_id: usize,
) -> usize {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Controls::{
        TaskDialogIndirect, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TASKDIALOG_BUTTON,
        TDF_ALLOW_DIALOG_CANCELLATION, TD_ERROR_ICON, TD_INFORMATION_ICON, TD_WARNING_ICON,
    };

    if buttons.is_empty() {
        return 0;
    }

    let w_title = to_wide(title);
    let w_msg = to_wide(message);
    let w_detail = detail.filter(|d| !d.is_empty()).map(to_wide);

    // Custom button IDs start at 1000 so they never collide with IDCANCEL (2) / IDOK (1).
    let w_buttons: Vec<Vec<u16>> = buttons.iter().map(|b| to_wide(b)).collect();
    let td_buttons: Vec<TASKDIALOG_BUTTON> = w_buttons
        .iter()
        .enumerate()
        .map(|(i, wb)| TASKDIALOG_BUTTON {
            nButtonID: 1000 + i as i32,
            pszButtonText: PCWSTR(wb.as_ptr()),
        })
        .collect();

    let icon = match kind {
        "warning" => TD_WARNING_ICON,
        "error" => TD_ERROR_ICON,
        _ => TD_INFORMATION_ICON,
    };

    let cfg = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: parent_hwnd
            .map(|h| HWND(h as *mut std::ffi::c_void))
            .unwrap_or(HWND(std::ptr::null_mut())),
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: PCWSTR(w_title.as_ptr()),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: icon,
        },
        pszMainInstruction: PCWSTR(w_msg.as_ptr()),
        pszContent: w_detail
            .as_ref()
            .map(|w| PCWSTR(w.as_ptr()))
            .unwrap_or(PCWSTR::null()),
        cButtons: td_buttons.len() as u32,
        pButtons: td_buttons.as_ptr(),
        nDefaultButton: 1000 + default_id.min(buttons.len() - 1) as i32,
        ..Default::default()
    };

    let mut pressed = 0i32;
    let res = unsafe { TaskDialogIndirect(&cfg, Some(&mut pressed), None, None) };
    if res.is_ok() && pressed >= 1000 && (pressed - 1000) < buttons.len() as i32 {
        (pressed - 1000) as usize
    } else {
        cancel_id.min(buttons.len() - 1)
    }
}

pub fn ask_from_json(parent_hwnd: Option<isize>, opts: &Value) -> usize {
    let kind = opts.get("type").and_then(|v| v.as_str()).unwrap_or("question");
    let title = opts.get("title").and_then(|v| v.as_str()).unwrap_or("MD Viewer");
    let message = opts.get("message").and_then(|v| v.as_str()).unwrap_or("");
    let detail = opts.get("detail").and_then(|v| v.as_str());
    let buttons: Vec<String> = opts
        .get("buttons")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_else(|| vec!["确定".to_string()]);
    let default_id = opts
        .get("defaultId")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let cancel_id = opts
        .get("cancelId")
        .and_then(|v| v.as_u64())
        .map(|v| v as usize)
        .unwrap_or_else(|| buttons.len().saturating_sub(1));

    ask_task_dialog(
        parent_hwnd,
        kind,
        title,
        message,
        detail,
        &buttons,
        default_id,
        cancel_id,
    )
}
