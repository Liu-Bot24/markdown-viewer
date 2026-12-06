use crate::state::StateStore;
use serde_json::{json, Value};
use tauri::{PhysicalPosition, PhysicalSize, Theme, WebviewWindow, Wry};

pub const ZOOM_STEPS: &[f64] = &[
    0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0,
];

pub fn theme_from_str(s: &str) -> Option<Theme> {
    match s {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None, // None = follow system
    }
}

pub fn apply_theme(win: &WebviewWindow<Wry>, theme: &str) {
    let _ = win.set_theme(theme_from_str(theme));
}

pub fn step_zoom(win: &WebviewWindow<Wry>, store: &StateStore, dir: i32) -> f64 {
    let cur_z = store.zoom();
    let next_z = if dir == 0 {
        1.0
    } else {
        let idx = ZOOM_STEPS
            .iter()
            .position(|&s| s >= cur_z - 0.001)
            .unwrap_or(ZOOM_STEPS.len() - 1) as i32;
        let next_idx = (idx + dir).clamp(0, (ZOOM_STEPS.len() - 1) as i32) as usize;
        ZOOM_STEPS[next_idx]
    };
    let _ = win.set_zoom(next_z);
    store.patch(&json!({ "settings": { "zoom": next_z } }));
    next_z
}

/// Reliably bring the window to the foreground on Windows (mirrors Electron's brief always-on-top toggle).
pub fn focus_window(win: &WebviewWindow<Wry>) {
    if win.is_minimized().unwrap_or(false) {
        let _ = win.unminimize();
    }
    if !win.is_visible().unwrap_or(true) {
        let _ = win.show();
    }
    let _ = win.set_always_on_top(true);
    let _ = win.set_focus();
    let _ = win.set_always_on_top(false);
}

/// Check if saved logical/physical bounds intersect any active monitor work area.
pub fn restore_bounds(win: &WebviewWindow<Wry>, st: &Value, is_selftest: bool) {
    if is_selftest {
        let _ = win.set_size(tauri::LogicalSize::new(1440.0, 920.0));
        return;
    }
    let wb = &st["window"];
    let w = wb["width"].as_f64().unwrap_or(1360.0).max(640.0);
    let h = wb["height"].as_f64().unwrap_or(900.0).max(400.0);
    let _ = win.set_size(tauri::LogicalSize::new(w, h));

    if let (Some(x), Some(y)) = (wb["x"].as_f64(), wb["y"].as_f64()) {
        let scale = win.scale_factor().unwrap_or(1.0);
        let px = (x * scale) as i32;
        let py = (y * scale) as i32;
        let pw = (w * scale) as i32;
        let visible = win
            .available_monitors()
            .unwrap_or_default()
            .into_iter()
            .any(|m| {
                let pos = m.position();
                let sz = m.size();
                px < pos.x + sz.width as i32 - 100
                    && px + pw > pos.x + 100
                    && py >= pos.y - 20
                    && py < pos.y + sz.height as i32 - 100
            });
        if visible {
            let _ = win.set_position(PhysicalPosition::new(px, py));
        }
    }
    if wb["maximized"].as_bool().unwrap_or(false) {
        let _ = win.maximize();
    }
}

pub fn save_window_bounds(win: &WebviewWindow<Wry>, store: &StateStore, is_selftest: bool) {
    if is_selftest {
        return;
    }
    // A minimized window reports a parked position (-32000) and no size: nothing worth keeping.
    if win.is_minimized().unwrap_or(false) {
        return;
    }
    if win.is_maximized().unwrap_or(false) {
        // `patch` replaces the whole `window` object, so carry the last normal bounds along;
        // otherwise un-maximizing after a restart forgets the size and position.
        let mut wb = store.snapshot()["window"].clone();
        if !wb.is_object() {
            wb = json!({});
        }
        wb["maximized"] = json!(true);
        store.patch(&json!({ "window": wb }));
        return;
    }
    let scale = win.scale_factor().unwrap_or(1.0);
    let pos: PhysicalPosition<i32> = match win.outer_position() {
        Ok(p) => p,
        Err(_) => return,
    };
    let size: PhysicalSize<u32> = match win.inner_size() {
        Ok(s) => s,
        Err(_) => return,
    };
    store.patch(&json!({
        "window": {
            "x": (pos.x as f64 / scale).round() as i32,
            "y": (pos.y as f64 / scale).round() as i32,
            "width": (size.width as f64 / scale).round() as u32,
            "height": (size.height as f64 / scale).round() as u32,
            "maximized": false,
        }
    }));
}

#[cfg(windows)]
pub fn hwnd_of(win: &WebviewWindow<Wry>) -> Option<isize> {
    win.hwnd().ok().map(|h| h.0 as isize)
}

#[cfg(not(windows))]
pub fn hwnd_of(_win: &WebviewWindow<Wry>) -> Option<isize> {
    None
}
