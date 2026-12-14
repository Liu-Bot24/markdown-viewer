// "Export as PDF": the page printed with its print styles (app.css: only the active document,
// as in reading mode or the chat view) through WebView2's own Chromium printing.
use crate::cdp::cdp_call;
use base64::Engine;
use serde_json::json;
use std::fs;
use std::path::Path;
use tauri::{WebviewWindow, Wry};

/// Print the page to `path`. Blocks until done, so run it off the main thread.
pub fn print_to_file(win: &WebviewWindow<Wry>, path: &Path) -> Result<(), String> {
    let res = cdp_call(
        win,
        "Page.printToPDF",
        &json!({
            "printBackground": true,
            // page size, margins and page numbers come from the @page rules
            "preferCSSPageSize": true,
            // headings become the PDF's bookmarks
            "generateTaggedPDF": true,
            "generateDocumentOutline": true,
        }),
    )?;
    let data = res
        .get("data")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "WebView2 returned no PDF data".to_string())?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| format!("PDF data: {}", e))?;
    // Write beside the target and move it into place, so a failed export never leaves a
    // half-written file under the chosen name.
    let tmp = path.with_extension("pdf.part");
    fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}
