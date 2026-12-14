use serde_json::Value;
use tauri::menu::{CheckMenuItemBuilder, Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Wry};

/// The menu bar's keyboard shortcuts as (accelerator, menu item id); the single source for both the
/// menu items and the page's key forwarding. Windows only routes these through the window's
/// accelerator table while the window itself has keyboard focus. While WebView2 has it, which is
/// nearly always, the keys stay in the page, so the bridge forwards the ones the page leaves
/// unhandled to `menu:accelerator` (the order Electron uses for menu accelerators).
const ACCELERATORS: &[(&str, &str)] = &[
    ("CmdOrCtrl+O", "action:open-file"),
    ("CmdOrCtrl+Shift+O", "action:open-folder"),
    ("CmdOrCtrl+S", "cmd:save"),
    ("CmdOrCtrl+P", "cmd:export-pdf"),
    ("F5", "cmd:reload"),
    ("CmdOrCtrl+W", "cmd:close-tab"),
    ("CmdOrCtrl+Shift+T", "cmd:reopen-tab"),
    ("CmdOrCtrl+Shift+C", "cmd:copy-path"),
    ("CmdOrCtrl+Shift+R", "cmd:reveal"),
    ("CmdOrCtrl+F", "cmd:find"),
    ("F3", "cmd:find-next"),
    ("Shift+F3", "cmd:find-prev"),
    ("CmdOrCtrl+H", "cmd:replace"),
    ("CmdOrCtrl+E", "cmd:toggle-edit"),
    ("CmdOrCtrl+Shift+E", "cmd:toggle-split"),
    ("CmdOrCtrl+B", "cmd:toggle-sidebar"),
    ("CmdOrCtrl+Shift+B", "cmd:toggle-outline"),
    ("CmdOrCtrl+Shift+W", "cmd:toggle-width"),
    ("CmdOrCtrl+Shift+M", "cmd:toggle-chat-view"),
    ("CmdOrCtrl+Equal", "zoom:in"),
    ("CmdOrCtrl+Minus", "zoom:out"),
    ("CmdOrCtrl+0", "zoom:reset"),
    ("F11", "action:fullscreen"),
    ("Alt+Left", "cmd:back"),
    ("Alt+Right", "cmd:forward"),
    ("CmdOrCtrl+Home", "cmd:scroll-top"),
    ("CmdOrCtrl+End", "cmd:scroll-bottom"),
    ("CmdOrCtrl+Shift+I", "action:devtools"),
];

/// Shortcuts that act like a menu item without having one of their own.
const EXTRA_ACCELERATORS: &[(&str, &str)] = &[("CmdOrCtrl+Plus", "zoom:in")];

fn accel_opt(id: &str) -> Option<&'static str> {
    ACCELERATORS.iter().find(|(_, i)| *i == id).map(|(a, _)| *a)
}

/// The form the bridge builds from a keydown: modifiers in Ctrl, Alt, Shift order, then the key.
fn page_key(accel: &str) -> String {
    accel.replace("CmdOrCtrl", "Ctrl")
}

/// Every shortcut the page should forward, in `page_key` form.
pub fn page_keys() -> Vec<String> {
    ACCELERATORS
        .iter()
        .chain(EXTRA_ACCELERATORS)
        .map(|(a, _)| page_key(a))
        .collect()
}

/// The menu item a forwarded page key stands for.
pub fn id_for_page_key(key: &str) -> Option<&'static str> {
    ACCELERATORS
        .iter()
        .chain(EXTRA_ACCELERATORS)
        .find(|(a, _)| page_key(a) == key)
        .map(|(_, id)| *id)
}

enum Entry<'a> {
    Item(&'a str, &'a str),
    Check(&'a str, &'a str, bool),
    Sub(&'a tauri::menu::Submenu<Wry>),
    Sep,
}

fn build_submenu(app: &AppHandle<Wry>, title: &str, entries: &[Entry<'_>]) -> tauri::Result<tauri::menu::Submenu<Wry>> {
    let mut b = SubmenuBuilder::new(app, title);
    for e in entries {
        match *e {
            Entry::Sep => b = b.separator(),
            Entry::Sub(s) => b = b.item(s),
            Entry::Item(id, label) => {
                let mut mb = MenuItemBuilder::with_id(id, label);
                if let Some(a) = accel_opt(id) {
                    mb = mb.accelerator(a);
                }
                b = b.item(&mb.build(app)?);
            }
            Entry::Check(id, label, checked) => {
                let mut cb = CheckMenuItemBuilder::with_id(id, label).checked(checked);
                if let Some(a) = accel_opt(id) {
                    cb = cb.accelerator(a);
                }
                b = b.item(&cb.build(app)?);
            }
        }
    }
    b.build()
}

/// Build the full Windows application menu bar matching `src/main/menu.js`.
pub fn build_app_menu(
    app: &AppHandle<Wry>,
    state: &Value,
    version: &str,
) -> tauri::Result<Menu<Wry>> {
    let settings = &state["settings"];
    let theme = settings["theme"].as_str().unwrap_or("system");
    let ref_click = settings["refClick"].as_str().unwrap_or("peek");
    let sidebar = settings["sidebar"].as_bool().unwrap_or(true);
    let outline = settings["outline"].as_bool().unwrap_or(true);
    let wide = settings["readingWidth"].as_str() == Some("wide");
    let chat_view = settings["chatView"].as_bool().unwrap_or(true);
    let inline_media = settings["inlineMedia"].as_bool().unwrap_or(true);

    let mut recent_sub = SubmenuBuilder::new(app, "最近打开");
    let recent_arr: Vec<&str> = state["recent"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).take(15).collect())
        .unwrap_or_default();
    if recent_arr.is_empty() {
        recent_sub = recent_sub.item(&MenuItemBuilder::with_id("noop:recent-empty", "（无）").enabled(false).build(app)?);
    } else {
        for (i, p) in recent_arr.iter().enumerate() {
            recent_sub = recent_sub.item(&MenuItemBuilder::with_id(format!("recent:{}", i), p.replace('&', "&&")).build(app)?);
        }
        recent_sub = recent_sub
            .separator()
            .item(&MenuItemBuilder::with_id("action:clear-recent", "清除列表").build(app)?);
    }
    let recent_menu = recent_sub.build()?;

    let file_menu = build_submenu(app, "文件(&F)", &[
        Entry::Item("action:open-file", "打开文件…"),
        Entry::Item("action:open-folder", "打开文件夹…"),
        Entry::Sub(&recent_menu),
        Entry::Sep,
        Entry::Item("cmd:save", "保存"),
        Entry::Item("cmd:export-pdf", "导出为 PDF…"),
        Entry::Sep,
        Entry::Item("cmd:reload", "重新载入"),
        Entry::Item("cmd:close-tab", "关闭标签页"),
        Entry::Item("cmd:reopen-tab", "重新打开关闭的标签页"),
        Entry::Sep,
        Entry::Item("cmd:copy-path", "复制文件路径"),
        Entry::Item("cmd:reveal", "在资源管理器中显示"),
        Entry::Item("cmd:open-default", "用默认程序打开"),
        Entry::Item("cmd:open-with", "用其他程序打开…"),
        Entry::Sep,
        Entry::Item("action:quit", "退出"),
    ])?;
    let edit_menu = build_submenu(app, "编辑(&E)", &[
        Entry::Item("cmd:undo", "撤销\tCtrl+Z"),
        Entry::Item("cmd:redo", "重做\tCtrl+Y"),
        Entry::Sep,
        Entry::Item("edit:cut", "剪切\tCtrl+X"),
        Entry::Item("edit:copy", "复制\tCtrl+C"),
        Entry::Item("edit:paste", "粘贴\tCtrl+V"),
        Entry::Item("cmd:select-all", "全选\tCtrl+A"),
        Entry::Sep,
        Entry::Item("cmd:find", "查找…"),
        Entry::Item("cmd:find-next", "查找下一个"),
        Entry::Item("cmd:find-prev", "查找上一个"),
        Entry::Item("cmd:replace", "替换…"),
        Entry::Sep,
        Entry::Item("cmd:toggle-edit", "编辑 / 阅读"),
        Entry::Item("cmd:toggle-split", "并排预览"),
    ])?;
    let ref_sub = build_submenu(app, "点击消息引用时", &[
        Entry::Check("ref:peek", "在侧边预览", ref_click != "jump"),
        Entry::Check("ref:jump", "直接跳转", ref_click == "jump"),
    ])?;
    let theme_sub = build_submenu(app, "主题", &[
        Entry::Check("theme:system", "跟随系统", theme == "system"),
        Entry::Check("theme:light", "浅色", theme == "light"),
        Entry::Check("theme:dark", "深色", theme == "dark"),
    ])?;
    let view_menu = build_submenu(app, "视图(&V)", &[
        Entry::Check("cmd:toggle-sidebar", "文件夹目录", sidebar),
        Entry::Check("cmd:toggle-outline", "大纲", outline),
        Entry::Check("cmd:toggle-width", "宽版阅读", wide),
        Entry::Sep,
        Entry::Check("cmd:toggle-chat-view", "聊天视图", chat_view),
        Entry::Check("cmd:toggle-inline-media", "内联显示媒体链接", inline_media),
        Entry::Sub(&ref_sub),
        Entry::Sep,
        Entry::Sub(&theme_sub),
        Entry::Item("zoom:in", "放大"),
        Entry::Item("zoom:out", "缩小"),
        Entry::Item("zoom:reset", "实际大小"),
        Entry::Sep,
        Entry::Item("action:fullscreen", "全屏"),
    ])?;
    let go_menu = build_submenu(app, "转到(&G)", &[
        Entry::Item("cmd:back", "后退"),
        Entry::Item("cmd:forward", "前进"),
        Entry::Sep,
        Entry::Item("cmd:next-tab", "下一个标签页\tCtrl+Tab"),
        Entry::Item("cmd:prev-tab", "上一个标签页\tCtrl+Shift+Tab"),
        Entry::Sep,
        Entry::Item("cmd:scroll-top", "文档开头"),
        Entry::Item("cmd:scroll-bottom", "文档末尾"),
    ])?;
    let about = format!("关于 MD Viewer {}", version);
    let help_menu = build_submenu(app, "帮助(&H)", &[
        Entry::Item("action:devtools", "开发者工具"),
        Entry::Sep,
        Entry::Item("cmd:about", &about),
    ])?;

    MenuBuilder::new(app)
        .items(&[&file_menu, &edit_menu, &view_menu, &go_menu, &help_menu])
        .build()
}

/// Build a native context menu from JS `[{id, label, enabled?, type?}]`.
/// Item IDs are prefixed with `ctx:` so the menu event handler resolves the popup promise.
pub fn build_context_menu(app: &AppHandle<Wry>, items: &[Value]) -> tauri::Result<Menu<Wry>> {
    let mut b = MenuBuilder::new(app);
    for it in items {
        if it.get("type").and_then(|v| v.as_str()) == Some("separator") {
            b = b.separator();
            continue;
        }
        let Some(id) = it.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let label = it.get("label").and_then(|v| v.as_str()).unwrap_or("");
        let enabled = it.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
        let item = MenuItemBuilder::with_id(format!("ctx:{}", id), label.replace('&', "&&"))
            .enabled(enabled)
            .build(app)?;
        b = b.item(&item);
    }
    b.build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_keys_map_back_to_menu_items() {
        assert_eq!(id_for_page_key("Ctrl+Shift+B"), Some("cmd:toggle-outline"));
        assert_eq!(id_for_page_key("Ctrl+Plus"), Some("zoom:in"));
        assert_eq!(id_for_page_key("Alt+Left"), Some("cmd:back"));
        assert_eq!(id_for_page_key("Shift+F3"), Some("cmd:find-prev"));
        assert_eq!(id_for_page_key("Ctrl+Z"), None);
        let keys = page_keys();
        assert!(keys.iter().all(|k| !k.contains("CmdOrCtrl")));
        let mut uniq = keys.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(uniq.len(), keys.len(), "two menu items share a shortcut");
    }
}