use crate::textfile::{map_io_code, mtime_ms};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

pub fn stat_kind(p: &str) -> Option<&'static str> {
    let meta = fs::metadata(p).ok()?;
    if meta.is_file() {
        Some("file")
    } else if meta.is_dir() {
        Some("dir")
    } else {
        None
    }
}

pub fn fs_stat(p: &str) -> Value {
    match fs::metadata(p) {
        Ok(m) => json!({
            "ok": true,
            "isFile": m.is_file(),
            "isDir": m.is_dir(),
            "size": m.len(),
            "mtimeMs": mtime_ms(&m),
        }),
        Err(e) => json!({ "ok": false, "code": map_io_code(&e) }),
    }
}

/// Raw directory listing matching `spec/shell-contract.md`:
/// skips dot-prefixed names, resolves symlink targets, returns size & mtimeMs when `details` is true.
/// Sorting, pagination, markdown filtering, and yearMarks happen in `packages/bridge`.
pub fn fs_list(dir: &str, details: bool) -> Value {
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => return json!({ "ok": false, "code": map_io_code(&e), "entries": [] }),
    };

    let mut entries = Vec::new();
    for item in rd {
        let Ok(ent) = item else { continue };
        let name = ent.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(ft) = ent.file_type() else { continue };
        let mut is_dir = ft.is_dir();
        let mut meta_opt: Option<fs::Metadata> = None;

        if ft.is_symlink() {
            if let Ok(m) = fs::metadata(ent.path()) {
                is_dir = m.is_dir();
                meta_opt = Some(m);
            }
        } else if details && !is_dir {
            // On Windows, DirEntry::metadata() reads FindNextFile's WIN32_FIND_DATA with no extra syscall.
            meta_opt = ent.metadata().ok();
        }

        if details && !is_dir {
            if let Some(m) = meta_opt {
                entries.push(json!({
                    "name": name,
                    "isDir": false,
                    "size": m.len(),
                    "mtimeMs": mtime_ms(&m),
                }));
                continue;
            }
        }
        entries.push(json!({
            "name": name,
            "isDir": is_dir,
        }));
    }

    json!({ "ok": true, "entries": entries })
}

pub fn fs_kinds(paths: &[String]) -> Value {
    let kinds: Vec<Value> = paths
        .iter()
        .map(|p| match stat_kind(p) {
            Some(k) => Value::String(k.to_string()),
            None => Value::Null,
        })
        .collect();
    Value::Array(kinds)
}

pub fn exists_any(p: &str) -> bool {
    Path::new(p).exists()
}
