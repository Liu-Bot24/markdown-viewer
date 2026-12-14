import AppKit
import UniformTypeIdentifiers
import WebKit

private final class ContextMenuTarget: NSObject {
    var selectedId: String?

    @objc func pick(_ sender: NSMenuItem) {
        selectedId = sender.representedObject as? String
    }
}

final class WebBridge: NSObject, WKScriptMessageHandlerWithReply {
    private static let riskyExts: Set<String> = [
        "app", "command", "tool", "sh", "zsh", "bash", "csh", "pkg", "mpkg",
        "terminal", "workflow", "action", "scpt", "applescript", "jar",
        "py", "pl", "rb", "js", "prefpane",
    ]

    weak var delegate: AppDelegate?
    private let bgQueue = DispatchQueue(label: "local.mdview.bridge.io", qos: .userInitiated, attributes: .concurrent)

    init(delegate: AppDelegate) {
        self.delegate = delegate
        super.init()
    }

    /// The bundled app page (mdvapp://app/index.html), as opposed to a local-file route.
    static func isAppEntry(_ url: URL?) -> Bool {
        guard let url = url, url.scheme?.lowercased() == "mdvapp", url.host?.lowercased() == "app" else {
            return false
        }
        return url.path == "/index.html" || url.path == "/" || url.path.isEmpty
    }

    func userContentController(
        _ userContentController: WKUserContentController,
        didReceive message: WKScriptMessage,
        replyHandler: @escaping (Any?, String?) -> Void
    ) {
        // Native commands come only from the app's own page in the main frame.
        guard message.frameInfo.isMainFrame, Self.isAppEntry(message.frameInfo.request.url) else {
            replyHandler(NSNull(), "untrusted sender")
            return
        }
        guard let body = message.body as? [String: Any],
              let ch = body["ch"] as? String else {
            replyHandler(NSNull(), "invalid message")
            return
        }
        let args = (body["args"] as? [Any]) ?? []
        handle(ch: ch, args: args, reply: replyHandler)
    }

    private func strArg(_ args: [Any], _ idx: Int) -> String? {
        guard idx < args.count else { return nil }
        return args[idx] as? String
    }

    private func boolArg(_ args: [Any], _ idx: Int, default def: Bool = false) -> Bool {
        guard idx < args.count else { return def }
        if let b = args[idx] as? Bool { return b }
        if let n = args[idx] as? NSNumber { return n.boolValue }
        return def
    }

    private func intArg(_ args: [Any], _ idx: Int, default def: Int = 0) -> Int {
        guard idx < args.count else { return def }
        if let n = args[idx] as? NSNumber { return n.intValue }
        return def
    }

    private func handle(ch: String, args: [Any], reply: @escaping (Any?, String?) -> Void) {
        guard let delegate = delegate else {
            reply(NSNull(), nil)
            return
        }

        switch ch {
        case "log":
            if let text = strArg(args, 0) {
                fputs("[renderer] \(text)\n", stderr)
            }
            reply(true, nil)

        case "state:get":
            let ver = (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "2.0.0"
            let st: [String: Any] = [
                "settings": delegate.store.settings,
                "recent": delegate.store.recent,
                "rootFolder": delegate.store.rootFolder,
                "session": delegate.isSmokeMode ? [] : delegate.store.session,
                "version": ver,
                "isSelftest": false,
                "hasInitialTargets": delegate.hasInitialTargets,
                "homeDir": NSHomeDirectory(),
            ]
            reply(st, nil)

        case "state:patch":
            if let partial = args.first as? [String: Any] {
                let oldTheme = delegate.store.theme
                delegate.store.patch(partial)
                if let s = partial["settings"] as? [String: Any] {
                    if let newTheme = s["theme"] as? String, newTheme != oldTheme {
                        delegate.applyAppearance(newTheme)
                    }
                    delegate.menuBuilder?.rebuild()
                }
            }
            reply(true, nil)

        case "recent:add":
            if let p = strArg(args, 0) {
                let list = delegate.store.addRecent(p)
                NSDocumentController.shared.noteNewRecentDocumentURL(URL(fileURLWithPath: p))
                delegate.menuBuilder?.rebuild()
                reply(list, nil)
            } else {
                reply(delegate.store.recent, nil)
            }

        case "recent:remove":
            if let p = strArg(args, 0) {
                let list = delegate.store.removeRecent(p)
                delegate.menuBuilder?.rebuild()
                reply(list, nil)
            } else {
                reply(delegate.store.recent, nil)
            }

        case "renderer:ready":
            delegate.onRendererReady()
            reply(true, nil)

        case "fs:stat":
            guard let p = strArg(args, 0) else {
                reply(["ok": false, "code": "ENOENT"], nil)
                return
            }
            bgQueue.async {
                let res = FileOps.stat(p)
                DispatchQueue.main.async { reply(res, nil) }
            }

        case "fs:list":
            guard let dir = strArg(args, 0) else {
                reply(["ok": false, "code": "ENOENT", "entries": []], nil)
                return
            }
            let details = boolArg(args, 1)
            bgQueue.async {
                let res = FileOps.listDir(dir, details: details)
                DispatchQueue.main.async { reply(res, nil) }
            }

        case "fs:kinds":
            let paths = (args.first as? [String]) ?? []
            bgQueue.async {
                let kinds: [Any] = paths.map { p in
                    if let k = FileOps.statKind(p) { return k }
                    return NSNull()
                }
                DispatchQueue.main.async { reply(kinds, nil) }
            }

        case "fs:write":
            guard let p = strArg(args, 0),
                  let opts = args.count > 1 ? (args[1] as? [String: Any]) : nil,
                  let text = opts["text"] as? String,
                  let encoding = opts["encoding"] as? String else {
                reply(["ok": false, "code": "EIO", "message": "invalid write arguments"], nil)
                return
            }
            let expectHash = opts["expectHash"] as? String
            let allowConflict = (opts["allowConflict"] as? NSNumber)?.boolValue ?? false
            let allowLossy = (opts["allowLossy"] as? NSNumber)?.boolValue ?? false
            bgQueue.async {
                let res = TextFile.write(
                    path: p,
                    text: text,
                    encoding: encoding,
                    expectHash: expectHash,
                    allowConflict: allowConflict,
                    allowLossy: allowLossy
                )
                DispatchQueue.main.async { reply(res, nil) }
            }

        case "fs:watch":
            if let p = strArg(args, 0) {
                delegate.watcher?.add(p)
            }
            reply(true, nil)

        case "fs:unwatch":
            if let p = strArg(args, 0) {
                delegate.watcher?.remove(p)
            }
            reply(true, nil)

        case "shell:openExternal":
            guard let raw = strArg(args, 0),
                  let url = URL(string: raw),
                  let scheme = url.scheme?.lowercased(),
                  scheme == "http" || scheme == "https" || scheme == "mailto" else {
                reply(false, nil)
                return
            }
            let ok = NSWorkspace.shared.open(url)
            reply(ok, nil)

        case "shell:reveal":
            if let p = strArg(args, 0) {
                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: p)])
            }
            reply(true, nil)

        case "shell:openPath":
            guard let p = strArg(args, 0) else {
                reply("", nil)
                return
            }
            openLocalPath(p, window: delegate.window, reply: reply)

        case "shell:openWith":
            guard let p = strArg(args, 0) else {
                reply(false, nil)
                return
            }
            openWithPanel(p, window: delegate.window, reply: reply)

        case "clipboard:write":
            let text = strArg(args, 0) ?? ""
            let pb = NSPasteboard.general
            pb.clearContents()
            pb.setString(text, forType: .string)
            reply(true, nil)

        case "dialog:open":
            let kind = strArg(args, 0) ?? "file"
            if kind == "folder" {
                delegate.openFolderDialog()
            } else {
                delegate.openFileDialog()
            }
            reply(true, nil)

        case "menu:context":
            let items = (args.first as? [[String: Any]]) ?? []
            showContextMenu(items: items, webView: delegate.webView, reply: reply)

        case "dialog:ask":
            let opts = (args.first as? [String: Any]) ?? [:]
            showAskDialog(opts: opts, window: delegate.window, reply: reply)

        case "pdf:export":
            let opts = (args.first as? [String: Any]) ?? [:]
            guard let wv = delegate.webView else {
                reply(["ok": false, "code": "EIO", "message": "no web view"], nil)
                return
            }
            PdfExport.run(webView: wv, window: delegate.window,
                          name: (opts["name"] as? String) ?? "文档.pdf",
                          dir: opts["dir"] as? String, reply: reply)

        case "win:close":
            delegate.approveAndClose()
            reply(true, nil)

        case "edit:native":
            if let cmd = strArg(args, 0) {
                switch cmd {
                case "cut": NSApp.sendAction(#selector(NSText.cut(_:)), to: nil, from: nil)
                case "copy": NSApp.sendAction(#selector(NSText.copy(_:)), to: nil, from: nil)
                case "paste": NSApp.sendAction(#selector(NSText.paste(_:)), to: nil, from: nil)
                default: break
                }
            }
            reply(true, nil)

        case "zoom:step":
            let dir = intArg(args, 0)
            let z = delegate.zoomStep(dir)
            reply(z, nil)

        case "zoom:get":
            reply(delegate.currentZoom, nil)

        default:
            reply(NSNull(), "unknown channel: \(ch)")
        }
    }

    private func openLocalPath(_ p: String, window: NSWindow?, reply: @escaping (Any?, String?) -> Void) {
        let url = URL(fileURLWithPath: p)
        let ext = url.pathExtension.lowercased()
        let doOpen = {
            let cfg = NSWorkspace.OpenConfiguration()
            NSWorkspace.shared.open(url, configuration: cfg) { _, err in
                DispatchQueue.main.async {
                    reply(err?.localizedDescription ?? "", nil)
                }
            }
        }

        if Self.riskyExts.contains(ext) {
            let opts: [String: Any] = [
                "type": "warning",
                "message": "“\(url.lastPathComponent)”是可执行或脚本文件。",
                "detail": "直接打开会运行它。建议先在访达中查看。",
                "buttons": ["在访达中显示", "仍然打开", "取消"],
                "defaultId": 0,
                "cancelId": 2,
            ]
            showAskDialog(opts: opts, window: window) { idxAny, _ in
                let idx = (idxAny as? Int) ?? 2
                if idx == 0 {
                    NSWorkspace.shared.activateFileViewerSelecting([url])
                    reply("", nil)
                } else if idx == 1 {
                    doOpen()
                } else {
                    reply("", nil)
                }
            }
        } else {
            doOpen()
        }
    }

    private func openWithPanel(_ p: String, window: NSWindow?, reply: @escaping (Any?, String?) -> Void) {
        let panel = NSOpenPanel()
        panel.title = "选择应用程序"
        panel.directoryURL = URL(fileURLWithPath: "/Applications", isDirectory: true)
        panel.allowedContentTypes = [.application]
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        let finish: (NSApplication.ModalResponse) -> Void = { response in
            guard response == .OK, let appURL = panel.url else {
                reply(false, nil)
                return
            }
            let cfg = NSWorkspace.OpenConfiguration()
            NSWorkspace.shared.open([URL(fileURLWithPath: p)], withApplicationAt: appURL, configuration: cfg) { _, _ in
                DispatchQueue.main.async { reply(true, nil) }
            }
        }
        if let w = window {
            panel.beginSheetModal(for: w, completionHandler: finish)
        } else {
            finish(panel.runModal())
        }
    }

    private func showContextMenu(items: [[String: Any]], webView: WKWebView?, reply: @escaping (Any?, String?) -> Void) {
        DispatchQueue.main.async {
            guard let webView = webView, let window = webView.window else {
                reply(NSNull(), nil)
                return
            }
            let menu = NSMenu()
            menu.autoenablesItems = false
            let target = ContextMenuTarget()
            for it in items {
                if (it["type"] as? String) == "separator" {
                    menu.addItem(.separator())
                    continue
                }
                let label = (it["label"] as? String) ?? ""
                let id = it["id"] as? String
                let enabled = (it["enabled"] as? NSNumber)?.boolValue ?? true
                let mi = NSMenuItem(title: label, action: #selector(ContextMenuTarget.pick(_:)), keyEquivalent: "")
                mi.target = target
                mi.representedObject = id
                mi.isEnabled = enabled
                menu.addItem(mi)
            }
            let screenPt = NSEvent.mouseLocation
            let winPt = window.convertPoint(fromScreen: screenPt)
            let viewPt = webView.convert(winPt, from: nil)
            menu.popUp(positioning: nil, at: viewPt, in: webView)
            reply(target.selectedId ?? NSNull(), nil)
        }
    }

    private func showAskDialog(opts: [String: Any], window: NSWindow?, reply: @escaping (Any?, String?) -> Void) {
        let alert = NSAlert()
        alert.messageText = (opts["message"] as? String) ?? "MD Viewer"
        alert.informativeText = (opts["detail"] as? String) ?? ""
        switch (opts["type"] as? String) ?? "question" {
        case "warning": alert.alertStyle = .warning
        case "error", "critical": alert.alertStyle = .critical
        default: alert.alertStyle = .informational
        }
        let buttons = (opts["buttons"] as? [String]) ?? ["确定"]
        for title in buttons {
            alert.addButton(withTitle: title)
        }
        let defaultId = (opts["defaultId"] as? NSNumber)?.intValue ?? 0
        let cancelId = (opts["cancelId"] as? NSNumber)?.intValue ?? max(0, buttons.count - 1)
        for btn in alert.buttons {
            btn.keyEquivalent = ""
        }
        if defaultId >= 0 && defaultId < alert.buttons.count {
            alert.buttons[defaultId].keyEquivalent = "\r"
        }
        if cancelId >= 0 && cancelId < alert.buttons.count && cancelId != defaultId {
            alert.buttons[cancelId].keyEquivalent = "\u{1b}"
        }
        let finish: (NSApplication.ModalResponse) -> Void = { resp in
            let idx = resp.rawValue - NSApplication.ModalResponse.alertFirstButtonReturn.rawValue
            reply(idx, nil)
        }
        if let w = window, w.isVisible {
            alert.beginSheetModal(for: w, completionHandler: finish)
        } else {
            finish(alert.runModal())
        }
    }
}
