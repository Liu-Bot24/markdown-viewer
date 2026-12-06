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

fn accel(id: &str) -> &'static str {
    ACCELERATORS
        .iter()
        .find(|(_, i)| *i == id)
        .map(|(a, _)| *a)
        .expect("menu item has an accelerator entry")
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

    // Recent files submenu
    let mut recent_sub = SubmenuBuilder::new(app, "最近打开");
    let recent_arr: Vec<&str> = state["recent"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).take(15).collect())
        .unwrap_or_default();
    if recent_arr.is_empty() {
        recent_sub = recent_sub.item(
            &MenuItemBuilder::with_id("noop:recent-empty", "（无）")
                .enabled(false)
                .build(app)?,
        );
    } else {
        for (i, p) in recent_arr.iter().enumerate() {
            let label = p.replace('&', "&&");
            recent_sub = recent_sub.item(
                &MenuItemBuilder::with_id(format!("recent:{}", i), label).build(app)?,
            );
        }
        recent_sub = recent_sub
            .separator()
            .item(&MenuItemBuilder::with_id("action:clear-recent", "清除列表").build(app)?);
    }
    let recent_menu = recent_sub.build()?;

    // 文件(&F)
    let file_menu = SubmenuBuilder::new(app, "文件(&F)")
        .item(
            &MenuItemBuilder::with_id("action:open-file", "打开文件…")
                .accelerator(accel("action:open-file"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("action:open-folder", "打开文件夹…")
                .accelerator(accel("action:open-folder"))
                .build(app)?,
        )
        .item(&recent_menu)
        .separator()
        .item(
            &MenuItemBuilder::with_id("cmd:save", "保存")
                .accelerator(accel("cmd:save"))
                .build(app)?,
        )
        .separator()
        .item(
            &MenuItemBuilder::with_id("cmd:reload", "重新载入")
                .accelerator(accel("cmd:reload"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("cmd:close-tab", "关闭标签页")
                .accelerator(accel("cmd:close-tab"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("cmd:reopen-tab", "重新打开关闭的标签页")
                .accelerator(accel("cmd:reopen-tab"))
                .build(app)?,
        )
        .separator()
        .item(
            &MenuItemBuilder::with_id("cmd:copy-path", "复制文件路径")
                .accelerator(accel("cmd:copy-path"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("cmd:reveal", "在资源管理器中显示")
                .accelerator(accel("cmd:reveal"))
                .build(app)?,
        )
        .item(&MenuItemBuilder::with_id("cmd:open-default", "用默认程序打开").build(app)?)
        .item(&MenuItemBuilder::with_id("cmd:open-with", "用其他程序打开…").build(app)?)
        .separator()
        .item(&MenuItemBuilder::with_id("action:quit", "退出").build(app)?)
        .build()?;

    // 编辑(&E) — Undo/Redo/Cut/Copy/Paste omit accelerators so CodeMirror & inputs receive them directly.
    let edit_menu = SubmenuBuilder::new(app, "编辑(&E)")
        .item(&MenuItemBuilder::with_id("cmd:undo", "撤销\tCtrl+Z").build(app)?)
        .item(&MenuItemBuilder::with_id("cmd:redo", "重做\tCtrl+Y").build(app)?)
        .separator()
        .item(&MenuItemBuilder::with_id("edit:cut", "剪切\tCtrl+X").build(app)?)
        .item(&MenuItemBuilder::with_id("edit:copy", "复制\tCtrl+C").build(app)?)
        .item(&MenuItemBuilder::with_id("edit:paste", "粘贴\tCtrl+V").build(app)?)
        .item(&MenuItemBuilder::with_id("cmd:select-all", "全选\tCtrl+A").build(app)?)
        .separator()
        .item(
            &MenuItemBuilder::with_id("cmd:find", "查找…")
                .accelerator(accel("cmd:find"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("cmd:find-next", "查找下一个")
                .accelerator(accel("cmd:find-next"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("cmd:find-prev", "查找上一个")
                .accelerator(accel("cmd:find-prev"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("cmd:replace", "替换…")
                .accelerator(accel("cmd:replace"))
                .build(app)?,
        )
        .separator()
        .item(
            &MenuItemBuilder::with_id("cmd:toggle-edit", "编辑 / 阅读")
                .accelerator(accel("cmd:toggle-edit"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("cmd:toggle-split", "并排预览")
                .accelerator(accel("cmd:toggle-split"))
                .build(app)?,
        )
        .build()?;

    // 视图(&V)
    let ref_sub = SubmenuBuilder::new(app, "点击消息引用时")
        .item(
            &CheckMenuItemBuilder::with_id("ref:peek", "在侧边预览")
                .checked(ref_click != "jump")
                .build(app)?,
        )
        .item(
            &CheckMenuItemBuilder::with_id("ref:jump", "直接跳转")
                .checked(ref_click == "jump")
                .build(app)?,
        )
        .build()?;

    let theme_sub = SubmenuBuilder::new(app, "主题")
        .item(
            &CheckMenuItemBuilder::with_id("theme:system", "跟随系统")
                .checked(theme == "system")
                .build(app)?,
        )
        .item(
            &CheckMenuItemBuilder::with_id("theme:light", "浅色")
                .checked(theme == "light")
                .build(app)?,
        )
        .item(
            &CheckMenuItemBuilder::with_id("theme:dark", "深色")
                .checked(theme == "dark")
                .build(app)?,
        )
        .build()?;

    let view_menu = SubmenuBuilder::new(app, "视图(&V)")
        .item(
            &CheckMenuItemBuilder::with_id("cmd:toggle-sidebar", "文件夹目录")
                .checked(sidebar)
                .accelerator(accel("cmd:toggle-sidebar"))
                .build(app)?,
        )
        .item(
            &CheckMenuItemBuilder::with_id("cmd:toggle-outline", "大纲")
                .checked(outline)
                .accelerator(accel("cmd:toggle-outline"))
                .build(app)?,
        )
        .item(
            &CheckMenuItemBuilder::with_id("cmd:toggle-width", "宽版阅读")
                .checked(wide)
                .accelerator(accel("cmd:toggle-width"))
                .build(app)?,
        )
        .separator()
        .item(
            &CheckMenuItemBuilder::with_id("cmd:toggle-chat-view", "聊天视图")
                .checked(chat_view)
                .accelerator(accel("cmd:toggle-chat-view"))
                .build(app)?,
        )
        .item(
            &CheckMenuItemBuilder::with_id("cmd:toggle-inline-media", "内联显示媒体链接")
                .checked(inline_media)
                .build(app)?,
        )
        .item(&ref_sub)
        .separator()
        .item(&theme_sub)
        .item(
            &MenuItemBuilder::with_id("zoom:in", "放大")
                .accelerator(accel("zoom:in"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("zoom:out", "缩小")
                .accelerator(accel("zoom:out"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("zoom:reset", "实际大小")
                .accelerator(accel("zoom:reset"))
                .build(app)?,
        )
        .separator()
        .item(
            &MenuItemBuilder::with_id("action:fullscreen", "全屏")
                .accelerator(accel("action:fullscreen"))
                .build(app)?,
        )
        .build()?;

    // 转到(&G)
    let go_menu = SubmenuBuilder::new(app, "转到(&G)")
        .item(
            &MenuItemBuilder::with_id("cmd:back", "后退")
                .accelerator(accel("cmd:back"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("cmd:forward", "前进")
                .accelerator(accel("cmd:forward"))
                .build(app)?,
        )
        .separator()
        .item(&MenuItemBuilder::with_id("cmd:next-tab", "下一个标签页\tCtrl+Tab").build(app)?)
        .item(
            &MenuItemBuilder::with_id("cmd:prev-tab", "上一个标签页\tCtrl+Shift+Tab").build(app)?,
        )
        .separator()
        .item(
            &MenuItemBuilder::with_id("cmd:scroll-top", "文档开头")
                .accelerator(accel("cmd:scroll-top"))
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("cmd:scroll-bottom", "文档末尾")
                .accelerator(accel("cmd:scroll-bottom"))
                .build(app)?,
        )
        .build()?;

    // 帮助(&H)
    let help_menu = SubmenuBuilder::new(app, "帮助(&H)")
        .item(
            &MenuItemBuilder::with_id("action:devtools", "开发者工具")
                .accelerator(accel("action:devtools"))
                .build(app)?,
        )
        .separator()
        .item(&MenuItemBuilder::with_id("cmd:about", format!("关于 MD Viewer {}", version)).build(app)?)
        .build()?;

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