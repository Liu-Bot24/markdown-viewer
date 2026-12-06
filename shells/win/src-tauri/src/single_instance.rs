use crate::textfile::sha256_hex;
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Serialize, Deserialize)]
pub struct HandoffMessage {
    pub args: Vec<String>,
    pub cwd: String,
}

#[cfg(windows)]
pub struct SingleInstanceGuard {
    _mutex: windows::Win32::Foundation::HANDLE,
    pipe_name: String,
}

#[cfg(windows)]
unsafe impl Send for SingleInstanceGuard {}
#[cfg(windows)]
unsafe impl Sync for SingleInstanceGuard {}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn lock_names(user_data_dir: &Path) -> (String, String) {
    let norm = user_data_dir
        .to_string_lossy()
        .replace('/', "\\")
        .to_lowercase();
    let tag = &sha256_hex(norm.as_bytes())[..16];
    (
        format!("Local\\MDViewer-SingleInstance-{}", tag),
        format!("\\\\.\\pipe\\mdview-si-{}", tag),
    )
}

/// Acquire a single-instance lock scoped to `user_data_dir` (so `MDV_USER_DATA`
/// isolates tests & portable sessions exactly like Electron).
/// Returns `Some(guard)` if we are the primary instance, or `None` after forwarding
/// our CLI arguments to the running primary instance.
#[cfg(windows)]
pub fn acquire_or_forward(
    user_data_dir: &Path,
    args: &[String],
    cwd: &str,
) -> Option<SingleInstanceGuard> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;

    let (mutex_name, pipe_name) = lock_names(user_data_dir);
    let wide = to_wide(&mutex_name);
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }.ok()?;
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;

    if already {
        let msg = HandoffMessage {
            args: args.to_vec(),
            cwd: cwd.to_string(),
        };
        if let Ok(payload) = serde_json::to_vec(&msg) {
            // Retry while the primary starts up (several files opened at once launch together,
            // and the first one only listens once its setup runs) or reconnects its pipe instance.
            for _ in 0..200 {
                if let Ok(mut f) = OpenOptions::new().write(true).open(&pipe_name) {
                    let _ = f.write_all(&payload);
                    let _ = f.flush();
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
        }
        return None;
    }

    Some(SingleInstanceGuard {
        _mutex: handle,
        pipe_name,
    })
}

#[cfg(windows)]
impl SingleInstanceGuard {
    /// Start background named-pipe listener for second-instance handoffs.
    pub fn start_listener<F>(&self, on_handoff: F)
    where
        F: Fn(HandoffMessage) + Send + Sync + 'static,
    {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
        use windows::Win32::Storage::FileSystem::{ReadFile, PIPE_ACCESS_INBOUND};
        use windows::Win32::System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
            PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
        };

        let pipe_name = self.pipe_name.clone();
        std::thread::spawn(move || {
            let wide = to_wide(&pipe_name);
            loop {
                let pipe = unsafe {
                    CreateNamedPipeW(
                        PCWSTR(wide.as_ptr()),
                        PIPE_ACCESS_INBOUND,
                        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                        PIPE_UNLIMITED_INSTANCES,
                        65536,
                        65536,
                        0,
                        None,
                    )
                };
                if pipe == INVALID_HANDLE_VALUE {
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                }

                let connected = unsafe { ConnectNamedPipe(pipe, None) }.is_ok()
                    || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;

                if connected {
                    let mut data = Vec::new();
                    let mut buf = [0u8; 4096];
                    loop {
                        let mut read = 0u32;
                        let ok = unsafe { ReadFile(pipe, Some(&mut buf), Some(&mut read), None) }.is_ok();
                        if !ok || read == 0 {
                            break;
                        }
                        data.extend_from_slice(&buf[..read as usize]);
                    }
                    if let Ok(msg) = serde_json::from_slice::<HandoffMessage>(&data) {
                        on_handoff(msg);
                    }
                    unsafe {
                        let _ = DisconnectNamedPipe(pipe);
                    }
                }

                unsafe {
                    let _ = CloseHandle(pipe);
                }
            }
        });
    }
}
