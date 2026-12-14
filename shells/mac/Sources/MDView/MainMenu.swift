import AppKit

final class MainMenuBuilder: NSObject {
    weak var delegate: AppDelegate?

    init(delegate: AppDelegate) {
        self.delegate = delegate
        super.init()
    }

    func rebuild() {
        guard let delegate = delegate else { return }
        let settings = delegate.store.settings
        let recent = delegate.store.recent
        let theme = delegate.store.theme

        let mainMenu = NSMenu()

        // 1. App menu
        let appMenuItem = NSMenuItem()
        let appMenu = NSMenu(title: "MD Viewer")
        appMenu.addItem(withTitle: "关于 MD Viewer", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: "隐藏 MD Viewer", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        let hideOthers = NSMenuItem(title: "隐藏其他", action: #selector(NSApplication.hideOtherApplications(_:)), keyEquivalent: "h")
        hideOthers.keyEquivalentModifierMask = [.command, .option]
        appMenu.addItem(hideOthers)
        appMenu.addItem(withTitle: "全部显示", action: #selector(NSApplication.unhideAllApplications(_:)), keyEquivalent: "")
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: "退出 MD Viewer", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appMenuItem.submenu = appMenu
        mainMenu.addItem(appMenuItem)

        // 2. 文件
        let fileItem = NSMenuItem()
        let fileMenu = NSMenu(title: "文件")
        fileMenu.addItem(actionItem("打开文件…", key: "o", mods: [.command], sel: #selector(actOpenFile)))
        fileMenu.addItem(actionItem("打开文件夹…", key: "o", mods: [.command, .shift], sel: #selector(actOpenFolder)))

        let recentItem = NSMenuItem(title: "最近打开", action: nil, keyEquivalent: "")
        let recentMenu = NSMenu(title: "最近打开")
        if recent.isEmpty {
            let none = NSMenuItem(title: "（无）", action: nil, keyEquivalent: "")
            none.isEnabled = false
            recentMenu.addItem(none)
        } else {
            for p in recent.prefix(15) {
                let it = NSMenuItem(title: p, action: #selector(actOpenRecent(_:)), keyEquivalent: "")
                it.target = self
                it.representedObject = p
                recentMenu.addItem(it)
            }
            recentMenu.addItem(.separator())
            recentMenu.addItem(actionItem("清除列表", key: "", mods: [], sel: #selector(actClearRecent)))
        }
        recentItem.submenu = recentMenu
        fileMenu.addItem(recentItem)

        fileMenu.addItem(.separator())
        fileMenu.addItem(cmdItem("保存", cmd: "save", key: "s", mods: [.command]))
        fileMenu.addItem(cmdItem("导出为 PDF…", cmd: "export-pdf", key: "p", mods: [.command]))
        fileMenu.addItem(.separator())
        fileMenu.addItem(cmdItem("重新载入", cmd: "reload", key: "r", mods: [.command]))
        fileMenu.addItem(cmdItem("关闭标签页", cmd: "close-tab", key: "w", mods: [.command]))
        fileMenu.addItem(cmdItem("重新打开关闭的标签页", cmd: "reopen-tab", key: "t", mods: [.command, .shift]))
        fileMenu.addItem(.separator())
        fileMenu.addItem(cmdItem("复制文件路径", cmd: "copy-path", key: "c", mods: [.command, .option]))
        fileMenu.addItem(cmdItem("在访达中显示", cmd: "reveal", key: "r", mods: [.command, .shift]))
        fileMenu.addItem(cmdItem("用默认程序打开", cmd: "open-default", key: "", mods: []))
        fileMenu.addItem(cmdItem("用其他程序打开…", cmd: "open-with", key: "", mods: []))
        fileMenu.addItem(.separator())
        fileMenu.addItem(withTitle: "关闭窗口", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "")
        fileItem.submenu = fileMenu
        mainMenu.addItem(fileItem)

        // 3. 编辑
        let editItem = NSMenuItem()
        let editMenu = NSMenu(title: "编辑")
        editMenu.addItem(cmdItem("撤销", cmd: "undo", key: "z", mods: [.command]))
        editMenu.addItem(cmdItem("重做", cmd: "redo", key: "z", mods: [.command, .shift]))
        editMenu.addItem(.separator())
        editMenu.addItem(withTitle: "剪切", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: "拷贝", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: "粘贴", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: "全选", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editMenu.addItem(.separator())
        editMenu.addItem(cmdItem("查找…", cmd: "find", key: "f", mods: [.command]))
        editMenu.addItem(cmdItem("查找下一个", cmd: "find-next", key: "g", mods: [.command]))
        editMenu.addItem(cmdItem("查找上一个", cmd: "find-prev", key: "g", mods: [.command, .shift]))
        editMenu.addItem(cmdItem("替换…", cmd: "replace", key: "f", mods: [.command, .option]))
        editMenu.addItem(.separator())
        editMenu.addItem(cmdItem("编辑 / 阅读", cmd: "toggle-edit", key: "e", mods: [.command]))
        editMenu.addItem(cmdItem("并排预览", cmd: "toggle-split", key: "e", mods: [.command, .shift]))
        editItem.submenu = editMenu
        mainMenu.addItem(editItem)

        // 4. 视图
        let viewItem = NSMenuItem()
        let viewMenu = NSMenu(title: "视图")
        viewMenu.addItem(cmdItem("文件夹目录", cmd: "toggle-sidebar", key: "b", mods: [.command], checked: boolVal(settings["sidebar"], true)))
        viewMenu.addItem(cmdItem("大纲", cmd: "toggle-outline", key: "b", mods: [.command, .shift], checked: boolVal(settings["outline"], true)))
        viewMenu.addItem(cmdItem("宽版阅读", cmd: "toggle-width", key: "w", mods: [.command, .shift], checked: (settings["readingWidth"] as? String) == "wide"))
        viewMenu.addItem(.separator())
        viewMenu.addItem(cmdItem("聊天视图", cmd: "toggle-chat-view", key: "m", mods: [.command, .shift], checked: boolVal(settings["chatView"], true)))
        viewMenu.addItem(cmdItem("内联显示媒体链接", cmd: "toggle-inline-media", key: "", mods: [], checked: boolVal(settings["inlineMedia"], true)))

        let refClick = (settings["refClick"] as? String) ?? "peek"
        let refItem = NSMenuItem(title: "点击消息引用时", action: nil, keyEquivalent: "")
        let refMenu = NSMenu(title: "点击消息引用时")
        refMenu.addItem(cmdItem("在侧边预览", cmd: "set-ref-click", arg: "peek", key: "", mods: [], checked: refClick != "jump"))
        refMenu.addItem(cmdItem("直接跳转", cmd: "set-ref-click", arg: "jump", key: "", mods: [], checked: refClick == "jump"))
        refItem.submenu = refMenu
        viewMenu.addItem(refItem)

        viewMenu.addItem(.separator())
        let themeItem = NSMenuItem(title: "主题", action: nil, keyEquivalent: "")
        let themeMenu = NSMenu(title: "主题")
        for (label, val) in [("跟随系统", "system"), ("浅色", "light"), ("深色", "dark")] {
            let it = NSMenuItem(title: label, action: #selector(actSetTheme(_:)), keyEquivalent: "")
            it.target = self
            it.representedObject = val
            it.state = (theme == val) ? .on : .off
            themeMenu.addItem(it)
        }
        themeItem.submenu = themeMenu
        viewMenu.addItem(themeItem)

        viewMenu.addItem(actionItem("放大", key: "=", mods: [.command], sel: #selector(actZoomIn)))
        let zoomInAlt = actionItem("放大", key: "+", mods: [.command], sel: #selector(actZoomIn))
        zoomInAlt.isAlternate = true
        viewMenu.addItem(zoomInAlt)
        viewMenu.addItem(actionItem("缩小", key: "-", mods: [.command], sel: #selector(actZoomOut)))
        viewMenu.addItem(actionItem("实际大小", key: "0", mods: [.command], sel: #selector(actZoomReset)))
        viewMenu.addItem(.separator())
        let fsItem = NSMenuItem(title: "进入全屏", action: #selector(NSWindow.toggleFullScreen(_:)), keyEquivalent: "f")
        fsItem.keyEquivalentModifierMask = [.command, .control]
        viewMenu.addItem(fsItem)
        viewItem.submenu = viewMenu
        mainMenu.addItem(viewItem)

        // 5. 转到
        let goItem = NSMenuItem()
        let goMenu = NSMenu(title: "转到")
        goMenu.addItem(cmdItem("后退", cmd: "back", key: "[", mods: [.command]))
        goMenu.addItem(cmdItem("前进", cmd: "forward", key: "]", mods: [.command]))
        goMenu.addItem(.separator())
        goMenu.addItem(cmdItem("下一个标签页", cmd: "next-tab", key: "}", mods: [.command]))
        goMenu.addItem(cmdItem("上一个标签页", cmd: "prev-tab", key: "{", mods: [.command]))
        goMenu.addItem(.separator())
        goMenu.addItem(cmdItem("文档开头", cmd: "scroll-top", key: String(UnicodeScalar(NSUpArrowFunctionKey)!), mods: [.command]))
        goMenu.addItem(cmdItem("文档末尾", cmd: "scroll-bottom", key: String(UnicodeScalar(NSDownArrowFunctionKey)!), mods: [.command]))
        goItem.submenu = goMenu
        mainMenu.addItem(goItem)

        // 6. 窗口
        let winItem = NSMenuItem()
        let winMenu = NSMenu(title: "窗口")
        winMenu.addItem(withTitle: "最小化", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        winMenu.addItem(withTitle: "缩放", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        winItem.submenu = winMenu
        mainMenu.addItem(winItem)
        NSApp.windowsMenu = winMenu

        // 7. 帮助
        let helpItem = NSMenuItem()
        let helpMenu = NSMenu(title: "帮助")
        helpMenu.addItem(actionItem("项目主页", key: "", mods: [], sel: #selector(actHomepage)))
        helpItem.submenu = helpMenu
        mainMenu.addItem(helpItem)
        NSApp.helpMenu = helpMenu

        NSApp.mainMenu = mainMenu
    }

    private func boolVal(_ v: Any?, _ def: Bool) -> Bool {
        if let b = v as? Bool { return b }
        if let n = v as? NSNumber { return n.boolValue }
        return def
    }

    private func actionItem(_ title: String, key: String, mods: NSEvent.ModifierFlags, sel: Selector) -> NSMenuItem {
        let it = NSMenuItem(title: title, action: sel, keyEquivalent: key)
        it.target = self
        if !key.isEmpty { it.keyEquivalentModifierMask = mods }
        return it
    }

    private func cmdItem(_ title: String, cmd: String, arg: Any? = nil, key: String, mods: NSEvent.ModifierFlags, checked: Bool? = nil) -> NSMenuItem {
        let it = NSMenuItem(title: title, action: #selector(actCmd(_:)), keyEquivalent: key)
        it.target = self
        if !key.isEmpty { it.keyEquivalentModifierMask = mods }
        it.representedObject = (cmd, arg)
        if let c = checked { it.state = c ? .on : .off }
        return it
    }

    @objc private func actCmd(_ sender: NSMenuItem) {
        guard let pair = sender.representedObject as? (String, Any?) else { return }
        delegate?.sendMenu(pair.0, arg: pair.1)
    }

    @objc private func actOpenFile() {
        delegate?.openFileDialog()
    }

    @objc private func actOpenFolder() {
        delegate?.openFolderDialog()
    }

    @objc private func actOpenRecent(_ sender: NSMenuItem) {
        guard let p = sender.representedObject as? String else { return }
        delegate?.deliver(OpenRequest(targets: [OpenTarget(path: p, anchor: "")], folder: nil, newTab: false))
    }

    @objc private func actClearRecent() {
        delegate?.store.clearRecent()
        rebuild()
        delegate?.sendMenu("recent-changed")
    }

    @objc private func actSetTheme(_ sender: NSMenuItem) {
        guard let theme = sender.representedObject as? String else { return }
        delegate?.setTheme(theme)
    }

    @objc private func actZoomIn() {
        _ = delegate?.zoomStep(1)
    }

    @objc private func actZoomOut() {
        _ = delegate?.zoomStep(-1)
    }

    @objc private func actZoomReset() {
        _ = delegate?.zoomStep(0)
    }

    @objc private func actHomepage() {
        if let url = URL(string: "https://github.com/Liu-Bot24/markdown-viewer") {
            NSWorkspace.shared.open(url)
        }
    }
}
