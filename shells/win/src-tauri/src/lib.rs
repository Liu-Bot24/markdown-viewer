mod cdp;
mod cli;
mod dialogs;
mod fsops;
mod menu;
mod paths_url;
mod pdf;
mod protocol;
#[cfg(feature = "selftest")]
mod selftest;
mod shell;
mod single_instance;
mod state;
mod textfile;
mod watcher;
mod window;

use cli::{parse_args, ParsedArgs, Target};
use fsops::{exists_any, fs_kinds, fs_list, fs_stat, stat_kind};
use serde_json::{json, Value};
use state::{resolve_user_data_dir, StateStore};
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry};
use textfile::{write_text_file, WriteOptions};
use watcher::FileWatchers;

struct AppCtx {
    store: StateStore,
    watchers: Arc<FileWatchers>,
    is_selftest: bool,
    renderer_ready: Mutex<bool>,
    pending_targets: Mutex<Vec<Value>>,
    ctx_menu_tx: Mutex<Option<mpsc::Sender<Option<String>>>>,
    allow_close: Mutex<bool>,
    _single_instance: Option<single_instance::SingleInstanceGuard>,
}

fn emit_to_web(app: &AppHandle<Wry>, ch: &str, payload: Value) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.emit("mdv", json!({ "ch": ch, "payload": payload }));
    }
}

fn send_menu(app: &AppHandle<Wry>, cmd: &str, arg: Option<Value>) {
    emit_to_web(
        app,
        "menu",
        match arg {
            Some(a) => json!({ "cmd": cmd, "arg": a }),
            None => json!({ "cmd": cmd }),
        },
    );
}

fn rebuild_menu(app: &AppHandle<Wry>, store: &StateStore) {
    let ver = app.package_info().version.to_string();
    let st = store.snapshot();
    if let Ok(m) = menu::build_app_menu(app, &st, &ver) {
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.set_menu(m);
        }
    }
}

fn deliver_parsed(app: &AppHandle<Wry>, ctx: &AppCtx, parsed: ParsedArgs) {
    let mut folder = parsed.folder;
    let mut targets: Vec<Target> = Vec::new();
    for t in parsed.targets {
        if stat_kind(&t.path) == Some("dir") {
            folder = Some(t.path);
        } else {
            targets.push(t);
        }
    }
    let msg = json!({
        "targets": targets,
        "folder": folder,
        "newTab": parsed.new_tab,
    });
    if std::env::var("MDV_LOG").is_ok() {
        println!("open-targets {}", msg);
    }
    if targets.is_empty() && folder.is_none() {
        return;
    }
    let ready = *ctx.renderer_ready.lock().unwrap();
    if ready {
        emit_to_web(app, "open-targets", msg);
    } else {
        ctx.pending_targets.lock().unwrap().push(msg);
    }
}

fn open_file_dialog_and_deliver(app: &AppHandle<Wry>) {
    let hwnd = app
        .get_webview_window("main")
        .and_then(|w| window::hwnd_of(&w));
    let app_clone = app.clone();
    std::thread::spawn(move || {
        let paths = dialogs::open_file_dialog(hwnd);
        if paths.is_empty() {
            return;
        }
        let targets: Vec<Target> = paths
            .into_iter()
            .map(|p| Target {
                path: p.to_string_lossy().into_owned(),
                anchor: String::new(),
                missing: None,
            })
            .collect();
        let ctx = app_clone.state::<AppCtx>();
        deliver_parsed(
            &app_clone,
            &ctx,
            ParsedArgs {
                targets,
                folder: None,
                new_tab: false,
                selftest: None,
            },
        );
    });
}

fn open_folder_dialog_and_deliver(app: &AppHandle<Wry>) {
    let hwnd = app
        .get_webview_window("main")
        .and_then(|w| window::hwnd_of(&w));
    let app_clone = app.clone();
    std::thread::spawn(move || {
        let Some(dir) = dialogs::open_folder_dialog(hwnd) else {
            return;
        };
        let ctx = app_clone.state::<AppCtx>();
        deliver_parsed(
            &app_clone,
            &ctx,
            ParsedArgs {
                targets: Vec::new(),
                folder: Some(dir.to_string_lossy().into_owned()),
                new_tab: false,
                selftest: None,
            },
        );
    });
}

/// Runs a menu bar command, whether it came from a click or from a shortcut the page forwarded.
fn dispatch_menu_id(h: &AppHandle<Wry>, id: &str) {
    if let Some(cmd) = id.strip_prefix("cmd:") {
        send_menu(h, cmd, None);
        return;
    }
    if let Some(edit_cmd) = id.strip_prefix("edit:") {
        if let Some(win) = h.get_webview_window("main") {
            let _ = win.eval(&format!(
                "window.mdv && window.mdv.editNative({})",
                serde_json::to_string(edit_cmd).unwrap_or_default()
            ));
        }
        return;
    }
    if let Some(ref_val) = id.strip_prefix("ref:") {
        send_menu(h, "set-ref-click", Some(json!(ref_val)));
        return;
    }
    if let Some(t_val) = id.strip_prefix("theme:") {
        let ctx = h.state::<AppCtx>();
        ctx.store.patch(&json!({ "settings": { "theme": t_val } }));
        if let Some(win) = h.get_webview_window("main") {
            window::apply_theme(&win, t_val);
        }
        rebuild_menu(h, &ctx.store);
        return;
    }
    if let Some(idx_str) = id.strip_prefix("recent:") {
        if let Ok(idx) = idx_str.parse::<usize>() {
            let ctx = h.state::<AppCtx>();
            let list = ctx.store.recent();
            if let Some(p) = list.get(idx) {
                deliver_parsed(
                    h,
                    &ctx,
                    ParsedArgs {
                        targets: vec![Target {
                            path: p.clone(),
                            anchor: String::new(),
                            missing: None,
                        }],
                        folder: None,
                        new_tab: false,
                        selftest: None,
                    },
                );
            }
        }
        return;
    }
    match id {
        "action:open-file" => open_file_dialog_and_deliver(h),
        "action:open-folder" => open_folder_dialog_and_deliver(h),
        "action:clear-recent" => {
            let ctx = h.state::<AppCtx>();
            ctx.store.patch(&json!({ "recent": [] }));
            rebuild_menu(h, &ctx.store);
            send_menu(h, "recent-changed", None);
        }
        "action:quit" => {
            if let Some(win) = h.get_webview_window("main") {
                let _ = win.close();
            }
        }
        "action:fullscreen" => {
            if let Some(win) = h.get_webview_window("main") {
                let fs = win.is_fullscreen().unwrap_or(false);
                let _ = win.set_fullscreen(!fs);
            }
        }
        "action:devtools" => {
            if let Some(win) = h.get_webview_window("main") {
                if win.is_devtools_open() {
                    win.close_devtools();
                } else {
                    win.open_devtools();
                }
            }
        }
        "zoom:in" | "zoom:out" | "zoom:reset" => {
            let dir = match id {
                "zoom:in" => 1,
                "zoom:out" => -1,
                _ => 0,
            };
            let ctx = h.state::<AppCtx>();
            if let Some(win) = h.get_webview_window("main") {
                let z = window::step_zoom(&win, &ctx.store, dir);
                send_menu(h, "zoom-changed", Some(json!(z)));
            }
        }
        _ => {}
    }
}

fn str_arg(args: &[Value], idx: usize) -> Option<&str> {
    args.get(idx).and_then(|v| v.as_str())
}

#[tauri::command]
async fn mdv(
    app: AppHandle<Wry>,
    ch: String,
    args: Vec<Value>,
) -> Result<Value, String> {
    let ctx = app.state::<AppCtx>();
    match ch.as_str() {
        "state:get" => {
            let st = ctx.store.snapshot();
            let pending_non_empty = !ctx.pending_targets.lock().unwrap().is_empty();
            let home = std::env::var("USERPROFILE").unwrap_or_default();
            Ok(json!({
                "settings": st["settings"],
                "recent": st["recent"],
                "rootFolder": st["rootFolder"],
                "session": if ctx.is_selftest { json!([]) } else { st["session"].clone() },
                "version": app.package_info().version.to_string(),
                "isSelftest": ctx.is_selftest,
                "hasInitialTargets": pending_non_empty,
                "homeDir": home,
            }))
        }

        "state:patch" => {
            if let Some(partial) = args.first() {
                let (new_theme, settings_changed) = ctx.store.patch(partial);
                if !new_theme.is_empty() {
                    if let Some(win) = app.get_webview_window("main") {
                        window::apply_theme(&win, &new_theme);
                    }
                }
                if settings_changed {
                    rebuild_menu(&app, &ctx.store);
                }
            }
            Ok(json!(true))
        }

        "recent:add" => {
            if let Some(p) = str_arg(&args, 0) {
                let list = ctx.store.add_recent(p);
                #[cfg(windows)]
                shell::add_recent_doc(p);
                rebuild_menu(&app, &ctx.store);
                return Ok(list);
            }
            Ok(ctx.store.snapshot()["recent"].clone())
        }

        "recent:remove" => {
            if let Some(p) = str_arg(&args, 0) {
                let list = ctx.store.remove_recent(p);
                rebuild_menu(&app, &ctx.store);
                return Ok(list);
            }
            Ok(ctx.store.snapshot()["recent"].clone())
        }

        "renderer:ready" => {
            let queued: Vec<Value> = {
                *ctx.renderer_ready.lock().unwrap() = true;
                std::mem::take(&mut *ctx.pending_targets.lock().unwrap())
            };
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.set_zoom(ctx.store.zoom());
                let _ = win.show();
            }
            for m in queued {
                emit_to_web(&app, "open-targets", m);
            }
            Ok(json!(true))
        }

        "fs:stat" => {
            let p = str_arg(&args, 0).unwrap_or("").to_string();
            let res = tauri::async_runtime::spawn_blocking(move || fs_stat(&p))
                .await
                .map_err(|e| e.to_string())?;
            Ok(res)
        }

        "fs:list" => {
            let dir = str_arg(&args, 0).unwrap_or("").to_string();
            let details = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
            let res = tauri::async_runtime::spawn_blocking(move || fs_list(&dir, details))
                .await
                .map_err(|e| e.to_string())?;
            Ok(res)
        }

        "fs:kinds" => {
            let paths: Vec<String> = args
                .first()
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let res = tauri::async_runtime::spawn_blocking(move || fs_kinds(&paths))
                .await
                .map_err(|e| e.to_string())?;
            Ok(res)
        }

        "fs:write" => {
            let p = str_arg(&args, 0).unwrap_or("").to_string();
            let opts = args.get(1).cloned().unwrap_or(Value::Null);
            let res = tauri::async_runtime::spawn_blocking(move || {
                let Some(text) = opts.get("text").and_then(|v| v.as_str()) else {
                    return json!({ "ok": false, "code": "EIO", "message": "missing text" });
                };
                let Some(encoding) = opts.get("encoding").and_then(|v| v.as_str()) else {
                    return json!({ "ok": false, "code": "EIO", "message": "missing encoding" });
                };
                let expect_hash = opts.get("expectHash").and_then(|v| v.as_str());
                let allow_conflict = opts
                    .get("allowConflict")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let allow_lossy = opts
                    .get("allowLossy")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                write_text_file(
                    Path::new(&p),
                    WriteOptions {
                        text,
                        encoding,
                        expect_hash,
                        allow_conflict,
                        allow_lossy,
                    },
                )
            })
            .await
            .map_err(|e| e.to_string())?;
            Ok(res)
        }

        "fs:watch" => {
            if let Some(p) = str_arg(&args, 0) {
                ctx.watchers.add(p);
            }
            Ok(json!(true))
        }

        "fs:unwatch" => {
            if let Some(p) = str_arg(&args, 0) {
                ctx.watchers.remove(p);
            }
            Ok(json!(true))
        }

        "shell:openExternal" => {
            let url = str_arg(&args, 0).unwrap_or("").to_string();
            let ok = tauri::async_runtime::spawn_blocking(move || shell::open_external(&url))
                .await
                .unwrap_or(false);
            Ok(json!(ok))
        }

        "shell:reveal" => {
            let p = str_arg(&args, 0).unwrap_or("").to_string();
            let ok = tauri::async_runtime::spawn_blocking(move || shell::reveal_in_explorer(&p))
                .await
                .unwrap_or(false);
            Ok(json!(ok))
        }

        "shell:openPath" => {
            let p = str_arg(&args, 0).unwrap_or("").to_string();
            let hwnd = app
                .get_webview_window("main")
                .and_then(|w| window::hwnd_of(&w));
            let msg = tauri::async_runtime::spawn_blocking(move || shell::open_path(&p, hwnd))
                .await
                .unwrap_or_default();
            Ok(json!(msg))
        }

        "shell:openWith" => {
            let p = str_arg(&args, 0).unwrap_or("").to_string();
            let ok = tauri::async_runtime::spawn_blocking(move || shell::open_with(&p))
                .await
                .unwrap_or(false);
            Ok(json!(ok))
        }

        "clipboard:write" => {
            let t = str_arg(&args, 0).unwrap_or("").to_string();
            let ok = tauri::async_runtime::spawn_blocking(move || shell::clipboard_write(&t))
                .await
                .unwrap_or(false);
            Ok(json!(ok))
        }

        "clipboard:read" => {
            let text = tauri::async_runtime::spawn_blocking(shell::clipboard_read)
                .await
                .unwrap_or_default();
            Ok(json!(text))
        }

        "dialog:open" => {
            let kind = str_arg(&args, 0).unwrap_or("file");
            if kind == "folder" {
                open_folder_dialog_and_deliver(&app);
            } else {
                open_file_dialog_and_deliver(&app);
            }
            Ok(json!(true))
        }

        "dialog:ask" => {
            let opts = args.first().cloned().unwrap_or(Value::Null);
            let hwnd = app
                .get_webview_window("main")
                .and_then(|w| window::hwnd_of(&w));
            let idx = tauri::async_runtime::spawn_blocking(move || {
                dialogs::ask_from_json(hwnd, &opts)
            })
            .await
            .unwrap_or(0);
            Ok(json!(idx))
        }

        "pdf:export" => {
            let opts = args.first().cloned().unwrap_or(Value::Null);
            let name = opts
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("文档.pdf")
                .to_string();
            let dir = opts.get("dir").and_then(|v| v.as_str()).map(str::to_string);
            let Some(win) = app.get_webview_window("main") else {
                return Ok(json!({ "ok": false, "code": "EIO", "message": "no window" }));
            };
            let hwnd = window::hwnd_of(&win);
            let res = tauri::async_runtime::spawn_blocking(move || {
                let Some(path) = dialogs::save_pdf_dialog(hwnd, dir.as_deref(), &name) else {
                    return json!({ "ok": false, "code": "ECANCELED" });
                };
                match pdf::print_to_file(&win, &path) {
                    Ok(()) => json!({ "ok": true, "path": path.to_string_lossy() }),
                    Err(e) => json!({ "ok": false, "code": "EIO", "message": e }),
                }
            })
            .await
            .unwrap_or_else(|e| json!({ "ok": false, "code": "EIO", "message": e.to_string() }));
            Ok(res)
        }

        "menu:keys" => Ok(json!(menu::page_keys())),

        // A menu shortcut the page did not handle (see menu::ACCELERATORS).
        "menu:key" => {
            let key = str_arg(&args, 0).unwrap_or("");
            if std::env::var("MDV_LOG").is_ok() {
                println!("menu-key {}", key);
            }
            match menu::id_for_page_key(key) {
                Some(id) => {
                    let h = app.clone();
                    let _ = app.run_on_main_thread(move || dispatch_menu_id(&h, id));
                    Ok(json!(true))
                }
                None => Ok(json!(false)),
            }
        }

        "menu:context" => {
            let items = args
                .first()
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let (tx, rx) = mpsc::channel::<Option<String>>();
            {
                let mut guard = ctx.ctx_menu_tx.lock().unwrap();
                if let Some(prev) = guard.take() {
                    let _ = prev.send(None);
                }
                *guard = Some(tx);
            }
            let app_for_ui = app.clone();
            let _ = app.run_on_main_thread(move || {
                let ok = if let Some(win) = app_for_ui.get_webview_window("main") {
                    match menu::build_context_menu(&app_for_ui, &items) {
                        Ok(m) => win.popup_menu(&m).is_ok(),
                        Err(_) => false,
                    }
                } else {
                    false
                };
                // On Windows, TrackPopupMenu returns before WM_COMMAND finishes dispatching.
                // Schedule a short settle on a worker thread so a click's on_menu_event wins,
                // while a dismissed menu resolves cleanly to null.
                let app_done = app_for_ui.clone();
                std::thread::spawn(move || {
                    if ok {
                        std::thread::sleep(Duration::from_millis(60));
                    }
                    let ctx = app_done.state::<AppCtx>();
                    let tx = ctx.ctx_menu_tx.lock().unwrap().take();
                    if let Some(tx) = tx {
                        let _ = tx.send(None);
                    }
                });
            });
            let chosen = tauri::async_runtime::spawn_blocking(move || rx.recv().ok().flatten())
                .await
                .ok()
                .flatten();
            Ok(match chosen {
                Some(id) => json!(id),
                None => Value::Null,
            })
        }

        "win:close" => {
            *ctx.allow_close.lock().unwrap() = true;
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.close();
            }
            Ok(json!(true))
        }

        "edit:native" => Ok(json!(true)),

        "zoom:step" => {
            let dir = args.first().and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let z = if let Some(win) = app.get_webview_window("main") {
                let z = window::step_zoom(&win, &ctx.store, dir);
                send_menu(&app, "zoom-changed", Some(json!(z)));
                z
            } else {
                ctx.store.zoom()
            };
            Ok(json!(z))
        }

        "zoom:get" => Ok(json!(ctx.store.zoom())),

        _ => Err(format!("unknown mdv channel: {}", ch)),
    }
}

pub fn run() {
    #[cfg(windows)]
    shell::set_app_user_model_id("local.mdview");

    // args_os: a path that is not valid Unicode must not crash the launch.
    let raw_args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let initial = parse_args(&raw_args, &cwd, exists_any);
    let is_selftest = initial.selftest.is_some();
    let user_data_dir = resolve_user_data_dir(is_selftest);

    // Single-instance check scoped to user_data_dir (mirrors Electron's requestSingleInstanceLock).
    #[cfg(windows)]
    let si_guard = match single_instance::acquire_or_forward(&user_data_dir, &raw_args, &cwd) {
        Some(g) => Some(g),
        None => std::process::exit(0),
    };
    #[cfg(not(windows))]
    let si_guard: Option<single_instance::SingleInstanceGuard> = None;

    let store = StateStore::load(&user_data_dir);
    #[cfg(feature = "selftest")]
    let selftest_spec = initial.selftest.clone();

    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("mdvfile", |_ctx, request, responder| {
            std::thread::spawn(move || {
                let resp = protocol::handle_request(&request);
                responder.respond(resp);
            });
        })
        .invoke_handler(tauri::generate_handler![mdv])
        .setup(move |app| {
            let app_handle = app.handle().clone();

            let watchers = Arc::new(FileWatchers::new({
                let h = app_handle.clone();
                move |path, kind| {
                    emit_to_web(&h, "file-changed", json!({ "path": path, "type": kind }));
                }
            }));


            let ctx = AppCtx {
                store: store.clone(),
                watchers,
                is_selftest,
                renderer_ready: Mutex::new(false),
                pending_targets: Mutex::new(Vec::new()),
                ctx_menu_tx: Mutex::new(None),
                allow_close: Mutex::new(false),
                _single_instance: si_guard,
            };
            app.manage(ctx);

            // Listen for later launches only now: the handler reads AppCtx, which must be managed.
            if let Some(guard) = app.state::<AppCtx>()._single_instance.as_ref() {
                let h = app_handle.clone();
                guard.start_listener(move |msg| {
                    let parsed = parse_args(&msg.args, &msg.cwd, exists_any);
                    let ctx = h.state::<AppCtx>();
                    deliver_parsed(&h, &ctx, parsed);
                    if let Some(win) = h.get_webview_window("main") {
                        window::focus_window(&win);
                    }
                });
            }
            let url_path = if is_selftest {
                "index.html?selftest=1"
            } else {
                "index.html"
            };
            let theme_str = if is_selftest {
                "system".to_string()
            } else {
                store.theme()
            };

            let win = WebviewWindowBuilder::new(app, "main", WebviewUrl::App(url_path.into()))
                .title("MD Viewer")
                .inner_size(1360.0, 900.0)
                .min_inner_size(640.0, 400.0)
                .visible(false)
                .zoom_hotkeys_enabled(false)
                // No browser shortcuts (Ctrl+R/F5 reloading the whole app, Ctrl+P, the browser's
                // find bar): F5, Ctrl+F and the like are this app's menu commands.
                .browser_accelerator_keys(false)
                // The page titles itself after the active file ("● name - MD Viewer" when unsaved);
                // show that in the title bar, taskbar and Alt+Tab as Electron does.
                .on_document_title_changed(|w, title| {
                    let _ = w.set_title(&title);
                })
                .theme(window::theme_from_str(&theme_str))
                .on_navigation(|url| {
                    // Only allow our own bundled app origin.
                    let s = url.as_str();
                    s.starts_with("http://tauri.localhost")
                        || s.starts_with("https://tauri.localhost")
                        || s.starts_with("tauri://")
                })
                .on_new_window(|url, _| {
                    let s = url.as_str();
                    if s.starts_with("http://") || s.starts_with("https://") {
                        let _ = shell::open_external(s);
                    }
                    tauri::webview::NewWindowResponse::Deny
                })
                .build()?;

            // Browser behaviour Electron does not have, switched off:
            // - WebView2's own right-click menu where the page shows none (sidebar, status bar,
            //   input boxes): it offers Refresh (reloading the app, dropping unsaved edits), Save as,
            //   Print, Inspect. The app's own menus are native popups and are unaffected.
            // - the link-URL bubble in the corner (the app's status bar already shows the link),
            // - pinch zoom, which magnifies outside the app's own zoom setting,
            // - autofill suggestions in the filter and find boxes.
            #[cfg(windows)]
            let _ = win.with_webview(|wv| unsafe {
                use webview2_com::Microsoft::Web::WebView2::Win32::{
                    ICoreWebView2Settings4, ICoreWebView2Settings5,
                };
                use windows_core::Interface;
                if let Ok(settings) = wv.controller().CoreWebView2().and_then(|core| core.Settings()) {
                    let _ = settings.SetAreDefaultContextMenusEnabled(false);
                    let _ = settings.SetIsStatusBarEnabled(false);
                    if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
                        let _ = s4.SetIsGeneralAutofillEnabled(false);
                        let _ = s4.SetIsPasswordAutosaveEnabled(false);
                    }
                    if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
                        let _ = s5.SetIsPinchZoomEnabled(false);
                    }
                }
            });

            let st_snap = store.snapshot();
            window::restore_bounds(&win, &st_snap, is_selftest);
            rebuild_menu(&app_handle, &store);

            // Menu events (both app menu bar and context menu popups)
            app.on_menu_event({
                let h = app_handle.clone();
                move |_app, event| {
                    let id = event.id().0.as_str();
                    if let Some(ctx_id) = id.strip_prefix("ctx:") {
                        let ctx = h.state::<AppCtx>();
                        if let Some(tx) = ctx.ctx_menu_tx.lock().unwrap().take() {
                            let _ = tx.send(Some(ctx_id.to_string()));
                        }
                        return;
                    }
                    dispatch_menu_id(&h, id);
                }
            });

            // Window events: bounds persistence, native drag-drop, clean close/save
            win.on_window_event({
                let h = app_handle.clone();
                let win_ref = win.clone();
                move |event| match event {
                    WindowEvent::Resized(_) | WindowEvent::Moved(_) => {
                        let ctx = h.state::<AppCtx>();
                        window::save_window_bounds(&win_ref, &ctx.store, ctx.is_selftest);
                    }
                    WindowEvent::DragDrop(ev) => match ev {
                        DragDropEvent::Enter { .. } | DragDropEvent::Over { .. } => {
                            emit_to_web(&h, "drag-state", json!({ "over": true }));
                        }
                        DragDropEvent::Leave => {
                            emit_to_web(&h, "drag-state", json!({ "over": false }));
                        }
                        DragDropEvent::Drop { paths, .. } => {
                            emit_to_web(&h, "drag-state", json!({ "over": false }));
                            let targets: Vec<Target> = paths
                                .iter()
                                .map(|p| Target {
                                    path: p.to_string_lossy().into_owned(),
                                    anchor: String::new(),
                                    missing: None,
                                })
                                .collect();
                            let ctx = h.state::<AppCtx>();
                            deliver_parsed(
                                &h,
                                &ctx,
                                ParsedArgs {
                                    targets,
                                    folder: None,
                                    new_tab: false,
                                    selftest: None,
                                },
                            );
                        }
                        _ => {}
                    },
                    WindowEvent::CloseRequested { api, .. } => {
                        let ctx = h.state::<AppCtx>();
                        let ready = *ctx.renderer_ready.lock().unwrap();
                        if *ctx.allow_close.lock().unwrap() || !ready {
                            ctx.watchers.clear();
                            ctx.store.save_now();
                        } else {
                            // Let the renderer run its unsaved-changes guard (beforeunload -> confirmClose -> closeWindow).
                            api.prevent_close();
                            let _ = win_ref.eval(
                                "(function(){var ev=new Event('beforeunload',{cancelable:true});if(window.dispatchEvent(ev)){window.mdv&&window.mdv.closeWindow();}})()",
                            );
                        }
                    }
                    WindowEvent::Destroyed => {
                        let ctx = h.state::<AppCtx>();
                        ctx.watchers.clear();
                        ctx.store.save_now();
                    }
                    _ => {}
                }
            });

            // Deliver initial CLI targets
            {
                let ctx = app_handle.state::<AppCtx>();
                deliver_parsed(&app_handle, &ctx, initial);
            }

            // The window stays hidden until the page reports ready. If the page never does (a
            // script that fails to load), show it anyway: an invisible window would otherwise
            // keep running and swallow every later launch.
            {
                let h = app_handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(10));
                    let ready = *h.state::<AppCtx>().renderer_ready.lock().unwrap();
                    if !ready {
                        if let Some(win) = h.get_webview_window("main") {
                            let _ = win.show();
                        }
                    }
                });
            }

            #[cfg(feature = "selftest")]
            if let Some(spec_path) = selftest_spec {
                selftest::start(app_handle.clone(), spec_path, user_data_dir.clone());
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running MD Viewer");
}
