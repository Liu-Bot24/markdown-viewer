// End-to-end self-test runner for Windows Tauri 2 (mirrors src/main/selftest.js).
// Uses WebView2's Chrome DevTools Protocol (ICoreWebView2::CallDevToolsProtocolMethod)
// to execute JS promises, dispatch real keyboard/mouse events, and capture PNG screenshots.
use crate::{send_menu, window};
use base64::Engine;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, LogicalSize, Manager, WebviewWindow, Wry};

fn cdp_call(win: &WebviewWindow<Wry>, method: &str, params: &Value) -> Result<Value, String> {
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

fn eval_js(win: &WebviewWindow<Wry>, expr: &str, await_promise: bool, timeout_ms: u64) -> Result<Value, String> {
    let wrapped = if await_promise {
        format!(
            "Promise.race([Promise.resolve().then(() => ({})), new Promise((_, rej) => setTimeout(() => rej(new Error('step did not finish within {} ms')), {}))])",
            expr, timeout_ms, timeout_ms
        )
    } else {
        expr.to_string()
    };

    let resp = cdp_call(
        win,
        "Runtime.evaluate",
        &json!({
            "expression": wrapped,
            "awaitPromise": await_promise,
            "returnByValue": true,
        }),
    )?;

    if let Some(ex) = resp.get("exceptionDetails") {
        let msg = ex
            .pointer("/exception/description")
            .or_else(|| ex.get("text"))
            .and_then(|v| v.as_str())
            .unwrap_or("JS exception");
        return Err(msg.to_string());
    }
    Ok(resp
        .pointer("/result/value")
        .cloned()
        .unwrap_or(Value::Null))
}

fn expand_str(s: &str, vars: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find('}') {
            let token = &after[..end];
            if let Some(env_name) = token.strip_prefix("env:") {
                out.push_str(&std::env::var(env_name).unwrap_or_default());
            } else if let Some(val) = vars.get(token) {
                out.push_str(val);
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn expand_val(v: &Value, vars: &HashMap<String, String>) -> Value {
    match v {
        Value::String(s) => Value::String(expand_str(s, vars)),
        Value::Array(a) => Value::Array(a.iter().map(|x| expand_val(x, vars)).collect()),
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, x)| (k.clone(), expand_val(x, vars)))
                .collect(),
        ),
        _ => v.clone(),
    }
}

fn get_dotted(val: &Value, dotted: &str) -> Option<Value> {
    let mut cur = val;
    let parts: Vec<&str> = dotted.split('.').collect();
    for (idx, part) in parts.iter().enumerate() {
        let is_last = idx + 1 == parts.len();
        match cur {
            Value::Object(m) => cur = m.get(*part)?,
            Value::Array(a) => {
                if is_last && *part == "length" {
                    return Some(json!(a.len()));
                }
                let i: usize = part.parse().ok()?;
                cur = a.get(i)?;
            }
            Value::String(s) if is_last && *part == "length" => {
                return Some(json!(s.chars().count()));
            }
            _ => return None,
        }
    }
    Some(cur.clone())
}

fn check_expect(result: &Value, expect: Option<&Value>) -> Vec<String> {
    let mut failures = Vec::new();
    let Some(Value::Object(map)) = expect else {
        return failures;
    };
    for (k, want) in map {
        let got_owned = get_dotted(result, k).unwrap_or(Value::Null);
        let got = &got_owned;
        if let Value::Object(rule) = want {
            if let Some(min) = rule.get("min").and_then(|v| v.as_f64()) {
                if !got.as_f64().is_some_and(|g| g >= min) {
                    failures.push(format!("{}={} < {}", k, got, min));
                }
            }
            if let Some(max) = rule.get("max").and_then(|v| v.as_f64()) {
                if !got.as_f64().is_some_and(|g| g <= max) {
                    failures.push(format!("{}={} > {}", k, got, max));
                }
            }
            if let Some(eq) = rule.get("eq") {
                if got != eq {
                    failures.push(format!("{}={} != {}", k, got, eq));
                }
            }
            if let Some(inc) = rule.get("includes").and_then(|v| v.as_str()) {
                if !got.as_str().is_some_and(|s| s.contains(inc)) {
                    failures.push(format!("{}={} lacks {}", k, got, inc));
                }
            }
            if let Some(exc) = rule.get("excludes").and_then(|v| v.as_str()) {
                if !got.as_str().is_some_and(|s| !s.contains(exc)) {
                    failures.push(format!("{}={} has {}", k, got, exc));
                }
            }
        } else if got != want {
            failures.push(format!("{}={} != {}", k, got, want));
        }
    }
    failures
}

fn key_info(k: &str) -> (&str, &str, i32) {
    match k {
        "Escape" | "Esc" => ("Escape", "Escape", 27),
        "Enter" | "Return" => ("Enter", "Enter", 13),
        "Tab" => ("Tab", "Tab", 9),
        "Backspace" => ("Backspace", "Backspace", 8),
        "Delete" => ("Delete", "Delete", 46),
        "ArrowLeft" | "Left" => ("ArrowLeft", "ArrowLeft", 37),
        "ArrowUp" | "Up" => ("ArrowUp", "ArrowUp", 38),
        "ArrowRight" | "Right" => ("ArrowRight", "ArrowRight", 39),
        "ArrowDown" | "Down" => ("ArrowDown", "ArrowDown", 40),
        "Home" => ("Home", "Home", 36),
        "End" => ("End", "End", 35),
        "Space" | " " => (" ", "Space", 32),
        other => (other, other, other.chars().next().map(|c| c.to_ascii_uppercase() as i32).unwrap_or(0)),
    }
}

fn dispatch_keys(app: &AppHandle<Wry>, win: &WebviewWindow<Wry>, keys: &[String]) -> Result<(), String> {
    let _ = win.set_focus();
    for raw in keys {
        let (mods, key_raw): (Vec<String>, &str) = if raw.contains('+') {
            let parts: Vec<&str> = raw.split('+').collect();
            let k = *parts.last().unwrap_or(&"");
            let ms = parts[..parts.len() - 1]
                .iter()
                .map(|m| m.to_ascii_lowercase())
                .collect();
            (ms, k)
        } else {
            (Vec::new(), raw.as_str())
        };

        let has_ctrl = mods.iter().any(|m| m == "control" || m == "ctrl");
        let has_alt = mods.iter().any(|m| m == "alt");
        let has_shift = mods.iter().any(|m| m == "shift");
        let mut mod_bits = 0i32;
        if has_alt {
            mod_bits |= 1;
        }
        if has_ctrl {
            mod_bits |= 2;
        }
        if has_shift {
            mod_bits |= 8;
        }

        // Handle menu accelerators identically to Electron's sendInputEvent -> menu dispatch.
        if has_ctrl && !has_alt {
            match (has_shift, key_raw.to_ascii_lowercase().as_str()) {
                (false, "s") => {
                    send_menu(app, "save", None);
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }
                (false, "f") => {
                    send_menu(app, "find", None);
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }
                (false, "h") => {
                    send_menu(app, "replace", None);
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }
                (false, "w") => {
                    send_menu(app, "close-tab", None);
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }
                (false, "e") => {
                    send_menu(app, "toggle-edit", None);
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }
                (true, "e") => {
                    send_menu(app, "toggle-split", None);
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }
                _ => {}
            }
        }

        let (key, code, vk) = key_info(key_raw);
        let is_char = key.chars().count() == 1 && !has_ctrl && !has_alt;
        let code_str = if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() {
            format!("Key{}", key.to_ascii_uppercase())
        } else {
            code.to_string()
        };

        let mut down = json!({
            "type": if is_char { "keyDown" } else { "rawKeyDown" },
            "key": key,
            "code": code_str,
            "windowsVirtualKeyCode": vk,
            "nativeVirtualKeyCode": vk,
            "modifiers": mod_bits,
        });
        if is_char {
            down["text"] = json!(key);
            down["unmodifiedText"] = json!(key);
        }
        cdp_call(win, "Input.dispatchKeyEvent", &down)?;
        cdp_call(
            win,
            "Input.dispatchKeyEvent",
            &json!({
                "type": "keyUp",
                "key": key,
                "code": code_str,
                "windowsVirtualKeyCode": vk,
                "nativeVirtualKeyCode": vk,
                "modifiers": mod_bits,
            }),
        )?;
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

fn dispatch_mouse(win: &WebviewWindow<Wry>, params: &Value) -> Result<Value, String> {
    let _ = win.set_focus();
    let sel = params
        .get("selector")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "mouse missing selector".to_string())?;
    let sel_json = serde_json::to_string(sel).unwrap();
    let box_val = eval_js(
        win,
        &format!(
            "(() => {{ const n = document.querySelector({}); if (!n) return null; const b = n.getBoundingClientRect(); return {{ left: b.left, top: b.top, width: b.width, height: b.height }}; }})()",
            sel_json
        ),
        false,
        10_000,
    )?;
    if box_val.is_null() {
        return Err(format!("no element {}", sel));
    }
    let left = box_val["left"].as_f64().unwrap_or(0.0);
    let top = box_val["top"].as_f64().unwrap_or(0.0);
    let width = box_val["width"].as_f64().unwrap_or(0.0);
    let height = box_val["height"].as_f64().unwrap_or(0.0);

    let (x0, y0) = if let Some(off) = params.get("offset").and_then(|v| v.as_array()) {
        let ox = off.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
        let oy = off.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0);
        ((left + ox).round(), (top + oy).round())
    } else {
        let frac = params.get("frac").and_then(|v| v.as_array());
        let fx = frac.and_then(|a| a.first()).and_then(|v| v.as_f64()).unwrap_or(0.5);
        let fy = frac.and_then(|a| a.get(1)).and_then(|v| v.as_f64()).unwrap_or(0.5);
        ((left + fx * width).round(), (top + fy * height).round())
    };

    let (dx, dy) = if let Some(d) = params.get("drag").and_then(|v| v.as_array()) {
        (
            d.first().and_then(|v| v.as_f64()).unwrap_or(0.0),
            d.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0),
        )
    } else {
        (0.0, 0.0)
    };

    let probe = params.get("probe").and_then(|v| v.as_bool()).unwrap_or(false);
    let probe_at = |x: f64, y: f64| -> Result<Value, String> {
        let step_json = serde_json::to_string(&json!({ "do": "lbState", "x": x, "y": y })).unwrap();
        eval_js(win, &format!("window.__mdvTest.step({})", step_json), true, 15_000)
    };

    let before = if probe { Some(probe_at(x0, y0)?) } else { None };
    let button = params.get("button").and_then(|v| v.as_str()).unwrap_or("left");
    let buttons_bit = if button == "right" { 2 } else { 1 };

    cdp_call(
        win,
        "Input.dispatchMouseEvent",
        &json!({ "type": "mouseMoved", "x": x0, "y": y0 }),
    )?;
    cdp_call(
        win,
        "Input.dispatchMouseEvent",
        &json!({ "type": "mousePressed", "x": x0, "y": y0, "button": button, "buttons": buttons_bit, "clickCount": 1 }),
    )?;
    if dx != 0.0 || dy != 0.0 {
        let n = 8;
        for i in 1..=n {
            std::thread::sleep(Duration::from_millis(16));
            let mx = (x0 + dx * (i as f64) / (n as f64)).round();
            let my = (y0 + dy * (i as f64) / (n as f64)).round();
            cdp_call(
                win,
                "Input.dispatchMouseEvent",
                &json!({ "type": "mouseMoved", "x": mx, "y": my, "button": button, "buttons": buttons_bit }),
            )?;
        }
    }
    let x1 = x0 + dx;
    let y1 = y0 + dy;
    cdp_call(
        win,
        "Input.dispatchMouseEvent",
        &json!({ "type": "mouseReleased", "x": x1, "y": y1, "button": button, "buttons": 0, "clickCount": 1 }),
    )?;

    let settle = params.get("settle").and_then(|v| v.as_u64()).unwrap_or(300);
    std::thread::sleep(Duration::from_millis(settle));

    let mut res = Map::new();
    res.insert("x".into(), json!(x1 as i64));
    res.insert("y".into(), json!(y1 as i64));
    if let Some(b) = before {
        let after = probe_at(x1, y1)?;
        if let Value::Object(am) = &after {
            for (k, v) in am {
                res.insert(k.clone(), v.clone());
            }
        }
        let dsl = after["scrollLeft"].as_f64().unwrap_or(0.0) - b["scrollLeft"].as_f64().unwrap_or(0.0);
        let dst = after["scrollTop"].as_f64().unwrap_or(0.0) - b["scrollTop"].as_f64().unwrap_or(0.0);
        res.insert("dScrollLeft".into(), json!(dsl));
        res.insert("dScrollTop".into(), json!(dst));
    }
    Ok(Value::Object(res))
}

fn find_repo_root() -> PathBuf {
    if let Ok(r) = std::env::var("MDV_TEST_ROOT") {
        if !r.trim().is_empty() {
            return PathBuf::from(r);
        }
    }
    let mut cur = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    for _ in 0..6 {
        if cur.join("test").join("fixtures").is_dir() {
            return cur;
        }
        if !cur.pop() {
            break;
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub fn start(app: AppHandle<Wry>, spec_path: String, user_data_dir: PathBuf) {
    std::thread::spawn(move || {
        let exit_code = match run_spec(&app, &spec_path, &user_data_dir) {
            Ok(failed) => if failed > 0 { 1 } else { 0 },
            Err(e) => {
                eprintln!("selftest error: {}", e);
                2
            }
        };
        std::process::exit(exit_code);
    });
}

fn run_spec(app: &AppHandle<Wry>, spec_path: &str, user_data_dir: &Path) -> Result<usize, String> {
    let raw = fs::read_to_string(spec_path).map_err(|e| format!("read spec {}: {}", spec_path, e))?;
    let spec: Value = serde_json::from_str(&raw).map_err(|e| format!("parse spec: {}", e))?;

    let test_root = find_repo_root();
    let mut vars = HashMap::new();
    vars.insert(
        "fixtures".into(),
        test_root.join("test").join("fixtures").to_string_lossy().into_owned(),
    );
    vars.insert("root".into(), test_root.to_string_lossy().into_owned());
    vars.insert("tmp".into(), user_data_dir.to_string_lossy().into_owned());

    let out_rel = spec
        .get("outDir")
        .and_then(|v| v.as_str())
        .unwrap_or("test/output/selftest");
    let out_dir = test_root.join(expand_str(out_rel, &vars));
    let _ = fs::create_dir_all(&out_dir);
    if let Ok(rd) = fs::read_dir(&out_dir) {
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().into_owned();
            if name.ends_with(".png") && name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                let _ = fs::remove_file(ent.path());
            }
        }
    }

    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "main window missing".to_string())?;

    // Wait for window.__mdvTest to be installed by the renderer
    let mut hooked = false;
    for _ in 0..300 {
        if let Ok(Value::Bool(true)) = eval_js(&win, "Boolean(window.__mdvTest)", false, 5000) {
            hooked = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if !hooked {
        return Err("window.__mdvTest never became ready".into());
    }

    println!("selftest: ready");
    let _ = std::io::stdout().flush();

    let steps = spec
        .get("steps")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut report_steps = Vec::new();
    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut skipped = 0usize;

    for raw_step in &steps {
        let step = expand_val(raw_step, &vars);
        let do_name = step.get("do").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let name = step
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&do_name)
            .to_string();

        if let Some(req) = step.get("requires") {
            let req_path = req.as_str().unwrap_or("");
            if req_path.is_empty() || !Path::new(req_path).exists() {
                skipped += 1;
                report_steps.push(json!({
                    "name": name,
                    "do": do_name,
                    "skipped": if req_path.is_empty() { "not configured".to_string() } else { format!("missing {}", req_path) },
                }));
                continue;
            }
        }

        let t0 = Instant::now();
        let result: Value = match do_name.as_str() {
            "writeFile" => (|| -> Result<Value, String> {
                let p = step["path"].as_str().ok_or("writeFile missing path")?;
                let path = Path::new(p);
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let data: Vec<u8> = if let Some(b64) = step.get("base64").and_then(|v| v.as_str()) {
                    base64::engine::general_purpose::STANDARD
                        .decode(b64)
                        .map_err(|e| e.to_string())?
                } else {
                    step.get("content")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .as_bytes()
                        .to_vec()
                };
                if step.get("append").and_then(|v| v.as_bool()).unwrap_or(false) {
                    let mut f = OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)
                        .map_err(|e| e.to_string())?;
                    f.write_all(&data).map_err(|e| e.to_string())?;
                } else {
                    fs::write(path, &data).map_err(|e| e.to_string())?;
                }
                Ok(json!({ "ok": true }))
            })()
            .unwrap_or_else(|e| json!({ "error": e })),

            "readFile" => (|| -> Result<Value, String> {
                let p = step["path"].as_str().ok_or("readFile missing path")?;
                let b = fs::read(p).map_err(|e| e.to_string())?;
                Ok(json!({
                    "base64": base64::engine::general_purpose::STANDARD.encode(&b),
                    "size": b.len(),
                }))
            })()
            .unwrap_or_else(|e| json!({ "error": e })),

            "keys" => (|| -> Result<Value, String> {
                let ks: Vec<String> = step
                    .get("keys")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                dispatch_keys(app, &win, &ks)?;
                let settle = step.get("settle").and_then(|v| v.as_u64()).unwrap_or(400);
                std::thread::sleep(Duration::from_millis(settle));
                Ok(json!({ "ok": true }))
            })()
            .unwrap_or_else(|e| json!({ "error": e })),

            "mouse" => dispatch_mouse(&win, &step).unwrap_or_else(|e| json!({ "error": e })),

            "closeWindow" => {
                let _ = win.close();
                let settle = step.get("settle").and_then(|v| v.as_u64()).unwrap_or(1000);
                std::thread::sleep(Duration::from_millis(settle));
                let still_open = app
                    .get_webview_window("main")
                    .and_then(|w| w.is_visible().ok())
                    .unwrap_or(false);
                json!({ "stillOpen": still_open })
            }

            "windowState" => {
                let st = step.get("state").and_then(|v| v.as_str()).unwrap_or("restore");
                if st == "minimize" {
                    let _ = win.minimize();
                } else {
                    let _ = win.unminimize();
                }
                let settle = step.get("settle").and_then(|v| v.as_u64()).unwrap_or(800);
                std::thread::sleep(Duration::from_millis(settle));
                let minimized = win.is_minimized().unwrap_or(false);
                let vis = eval_js(&win, "document.visibilityState", false, 5000)
                    .unwrap_or(json!(""));
                json!({ "minimized": minimized, "visibility": vis })
            }

            "windowSize" => {
                if win.is_maximized().unwrap_or(false) {
                    let _ = win.unmaximize();
                }
                let w = step["width"].as_f64().unwrap_or(1440.0);
                let h = step["height"].as_f64().unwrap_or(920.0);
                let _ = win.set_size(LogicalSize::new(w, h));
                std::thread::sleep(Duration::from_millis(500));
                let scale = win.scale_factor().unwrap_or(1.0);
                let sz = win.inner_size().unwrap_or(tauri::PhysicalSize::new(w as u32, h as u32));
                let css_w = eval_js(&win, "window.innerWidth", false, 5000).unwrap_or(json!(0));
                json!({
                    "width": (sz.width as f64 / scale).round() as u32,
                    "height": (sz.height as f64 / scale).round() as u32,
                    "cssWidth": css_w,
                })
            }

            "setTheme" => {
                let t = step.get("theme").and_then(|v| v.as_str()).unwrap_or("system");
                window::apply_theme(&win, t);
                // Also notify CDP Emulation so prefers-color-scheme updates deterministically across WebView2 versions.
                let features = match t {
                    "dark" => json!([{ "name": "prefers-color-scheme", "value": "dark" }]),
                    "light" => json!([{ "name": "prefers-color-scheme", "value": "light" }]),
                    _ => json!([]),
                };
                let _ = cdp_call(&win, "Emulation.setEmulatedMedia", &json!({ "features": features }));
                std::thread::sleep(Duration::from_millis(300));
                let dark = eval_js(
                    &win,
                    "window.matchMedia('(prefers-color-scheme: dark)').matches",
                    false,
                    5000,
                )
                .and_then(|v| v.as_bool().ok_or_else(|| "not bool".into()))
                .unwrap_or(t == "dark");
                json!({ "dark": dark })
            }

            _ => {
                let mut params_obj = step.as_object().cloned().unwrap_or_default();
                for k in ["name", "expect", "screenshot", "requires"] {
                    params_obj.remove(k);
                }
                let timeout = params_obj
                    .get("stepTimeout")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(60_000);
                let p_json = serde_json::to_string(&Value::Object(params_obj)).unwrap();
                eval_js(&win, &format!("window.__mdvTest.step({})", p_json), true, timeout)
                    .unwrap_or_else(|e| json!({ "error": e }))
            }
        };

        let ms = t0.elapsed().as_millis() as u64;
        let failures = if let Some(err) = result.get("error") {
            vec![format!("error: {}", err)]
        } else {
            check_expect(&result, step.get("expect"))
        };
        let ok = failures.is_empty();

        let mut shot_file: Option<String> = None;
        if step.get("screenshot").and_then(|v| v.as_bool()).unwrap_or(false) {
            std::thread::sleep(Duration::from_millis(250));
            if let Ok(resp) = cdp_call(&win, "Page.captureScreenshot", &json!({ "format": "png" })) {
                if let Some(b64) = resp.get("data").and_then(|v| v.as_str()) {
                    if let Ok(png) = base64::engine::general_purpose::STANDARD.decode(b64) {
                        let safe_name: String = name
                            .chars()
                            .map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' })
                            .collect();
                        let p = out_dir.join(format!("{:02}-{}.png", report_steps.len() + 1, safe_name));
                        if fs::write(&p, png).is_ok() {
                            shot_file = Some(p.to_string_lossy().into_owned());
                        }
                    }
                }
            }
        }

        if ok {
            passed += 1;
            println!("PASS {} ({} ms)", name, ms);
        } else {
            failed += 1;
            println!("FAIL {} ({} ms) {}", name, ms, failures.join("; "));
        }
        let _ = std::io::stdout().flush();

        let mut entry = json!({
            "name": name,
            "do": do_name,
            "ms": ms,
            "result": result,
            "ok": ok,
        });
        if !ok {
            entry["failures"] = json!(failures);
        }
        if let Some(sf) = shot_file {
            entry["screenshot"] = json!(sf);
        }
        report_steps.push(entry);
    }

    let report = json!({
        "spec": spec_path,
        "steps": report_steps,
        "passed": passed,
        "failed": failed,
        "skipped": skipped,
    });
    let report_path = out_dir.join("report.json");
    let _ = fs::write(&report_path, serde_json::to_string_pretty(&report).unwrap());
    println!(
        "selftest: {} passed, {} failed, {} skipped -> {}",
        passed,
        failed,
        skipped,
        report_path.display()
    );
    Ok(failed)
}
