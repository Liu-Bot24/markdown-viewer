// Chrome DevTools Protocol calls into the window's WebView2 (ICoreWebView2::CallDevToolsProtocolMethod).
// Used for PDF export, and by the self-test runner to drive the page.
use serde_json::{json, Value};
use std::sync::mpsc;
use std::time::Duration;
use tauri::{WebviewWindow, Wry};

/// Run one CDP method and return its result. Blocks until WebView2 answers, so call it off the
/// main thread (the call itself is posted to the main thread by `with_webview`).
pub fn cdp_call(win: &WebviewWindow<Wry>, method: &str, params: &Value) -> Result<Value, String> {
    let params_str = serde_json::to_string(params).map_err(|e| e.to_string())?;
    let method_owned = method.to_string();
    let (tx, rx) = mpsc::channel::<Result<String, String>>();

    win.with_webview(move |webview| {
        #[cfg(windows)]
        unsafe {
            use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
            use windows_core::PCWSTR;

            let w_method: Vec<u16> = method_owned
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let w_params: Vec<u16> = params_str
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();

            let tx_cb = tx.clone();
            let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                move |hr: windows_core::Result<()>, result_json: String| {
                    let res = match hr {
                        Ok(()) => Ok(result_json),
                        Err(e) => Err(format!("CDP {} error: {}", method_owned, e)),
                    };
                    let _ = tx_cb.send(res);
                    Ok(())
                },
            ));

            match webview.controller().CoreWebView2() {
                Ok(core) => {
                    if let Err(e) = core.CallDevToolsProtocolMethod(
                        PCWSTR(w_method.as_ptr()),
                        PCWSTR(w_params.as_ptr()),
                        &handler,
                    ) {
                        let _ = tx.send(Err(format!("CallDevToolsProtocolMethod failed: {}", e)));
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(format!("CoreWebView2 unavailable: {}", e)));
                }
            }
        }
    })
    .map_err(|e| format!("with_webview failed: {}", e))?;

    let raw = rx
        .recv_timeout(Duration::from_secs(65))
        .map_err(|_| format!("CDP {} timed out", method))??;
    if raw.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(&raw).map_err(|e| format!("CDP {} invalid json: {} ({})", method, e, raw))
}
