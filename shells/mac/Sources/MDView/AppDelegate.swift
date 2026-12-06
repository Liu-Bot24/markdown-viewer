import AppKit
import Foundation
import WebKit

final class DropWebView: WKWebView {
    var onDropURLs: (([URL]) -> Void)?

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let pb = sender.draggingPasteboard
        let urls = (pb.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]) ?? []
        let handled = super.performDragOperation(sender)
        if !urls.isEmpty {
            onDropURLs?(urls)
            return true
        }
        return handled
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate, WKNavigationDelegate, WKUIDelegate {
    static let openNotificationName = Notification.Name("local.mdview.open")
    private static let zoomSteps: [Double] = [0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0]

    private let initialRequest: OpenRequest
    var store: StateStore!
    var window: NSWindow?
    var webView: DropWebView?
    var bridge: WebBridge?
    var watcher: FileWatcher?
    var menuBuilder: MainMenuBuilder?
    private var schemeHandler: SchemeHandler?
    private var titleObservation: NSKeyValueObservation?

    private var rendererReady = false
    private var pending: [OpenRequest] = []
    private var closeApproved = false
    private var windowShown = false
    private var checkingClose = false
    private var smokeScheduled = false

    var isSmokeMode: Bool { Smoke.outputDir != nil }
    var hasInitialTargets: Bool { !pending.isEmpty }
    var currentZoom: Double { Double(webView?.pageZoom ?? 1.0) }

    init(initialRequest: OpenRequest) {
        self.initialRequest = initialRequest
        super.init()
    }

    func applicationWillFinishLaunching(_ notification: Notification) {
        store = StateStore()
        applyAppearance(store.theme)
        // deliver() sorts a folder argument into `folder`; the renderer is not ready yet, so it queues.
        deliver(initialRequest)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        watcher = FileWatcher { [weak self] path, eventType in
            self?.emit("file-changed", payload: ["path": path, "type": eventType])
        }

        menuBuilder = MainMenuBuilder(delegate: self)
        menuBuilder?.rebuild()

        setupWindowAndWebView()

        DistributedNotificationCenter.default().addObserver(
            self,
            selector: #selector(handleOpenNotification(_:)),
            name: Self.openNotificationName,
            object: nil
        )
    }

    private func setupWindowAndWebView() {
        let cfg = WKWebViewConfiguration()
        cfg.websiteDataStore = .nonPersistent()
        cfg.mediaTypesRequiringUserActionForPlayback = .all

        let handler = SchemeHandler()
        schemeHandler = handler
        cfg.setURLSchemeHandler(handler, forURLScheme: "mdvapp")

        let br = WebBridge(delegate: self)
        bridge = br
        cfg.userContentController.addScriptMessageHandler(br, contentWorld: .page, name: "mdv")

        let errScript = """
        window.__mdvErrors = [];
        (function () {
          function record(msg) {
            const s = String(msg);
            window.__mdvErrors.push(s);
            try {
              window.webkit.messageHandlers.mdv.postMessage({ ch: 'log', args: [s] });
            } catch {}
          }
          window.addEventListener('error', (e) => {
            record('error: ' + (e.message || '') + (e.filename ? ' @ ' + e.filename + ':' + e.lineno : ''));
          });
          window.addEventListener('unhandledrejection', (e) => {
            const r = e.reason;
            record('unhandledrejection: ' + (r && r.stack ? r.stack : String(r)));
          });
          const origErr = console.error.bind(console);
          console.error = function (...args) {
            record('console.error: ' + args.map((a) => (a && a.stack ? a.stack : String(a))).join(' '));
            return origErr(...args);
          };
        })();
        """
        cfg.userContentController.addUserScript(
            WKUserScript(source: errScript, injectionTime: .atDocumentStart, forMainFrameOnly: true)
        )

        let wv = DropWebView(frame: NSRect(x: 0, y: 0, width: 1360, height: 900), configuration: cfg)
        wv.navigationDelegate = self
        wv.uiDelegate = self
        wv.allowsLinkPreview = false
        wv.allowsBackForwardNavigationGestures = false
        if #available(macOS 13.3, *) {
            wv.isInspectable = true
        }
        wv.pageZoom = CGFloat(store.zoom)
        wv.onDropURLs = { [weak self] urls in
            self?.handleDroppedURLs(urls)
        }
        webView = wv

        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1360, height: 900),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        win.minSize = NSSize(width: 640, height: 400)
        win.title = "MD Viewer"
        win.tabbingMode = .disallowed
        win.backgroundColor = .windowBackgroundColor
        win.delegate = self
        win.contentView = wv
        if !isSmokeMode {
            win.setFrameAutosaveName("MDViewerMain")
            if !win.setFrameUsingName("MDViewerMain") {
                win.center()
            }
        } else {
            win.setContentSize(NSSize(width: 1440, height: 920))
            win.center()
        }
        window = win

        titleObservation = wv.observe(\.title, options: [.new]) { [weak self] wv, _ in
            DispatchQueue.main.async {
                let t = (wv.title ?? "").isEmpty ? "MD Viewer" : wv.title!
                self?.window?.title = t
                self?.window?.isDocumentEdited = t.hasPrefix("● ")
            }
        }

        if let url = URL(string: "mdvapp://app/index.html") {
            wv.load(URLRequest(url: url))
        }

        // Fallback show timer in case didFinish takes too long
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { [weak self] in
            self?.showWindowIfNeeded()
        }
    }

    private func showWindowIfNeeded() {
        guard !windowShown, let win = window else { return }
        windowShown = true
        win.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        webView.pageZoom = CGFloat(store.zoom)
        showWindowIfNeeded()
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        rendererReady = false
        webView.reload()
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        guard let url = navigationAction.request.url else {
            decisionHandler(.cancel)
            return
        }
        let scheme = (url.scheme ?? "").lowercased()
        if scheme == "mdvapp" {
            // Frames may load app and local-file routes, but the top-level document may only be
            // the app itself: a local HTML file must never become the page that talks to Swift.
            let isMainFrame = navigationAction.targetFrame?.isMainFrame ?? true
            decisionHandler(!isMainFrame || WebBridge.isAppEntry(url) ? .allow : .cancel)
            return
        }
        if scheme == "about" {
            decisionHandler(.allow)
            return
        }
        if navigationAction.navigationType == .linkActivated && (scheme == "http" || scheme == "https" || scheme == "mailto") {
            NSWorkspace.shared.open(url)
        }
        decisionHandler(.cancel)
    }

    func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        if let url = navigationAction.request.url,
           let scheme = url.scheme?.lowercased(),
           scheme == "http" || scheme == "https" {
            NSWorkspace.shared.open(url)
        }
        return nil
    }

    func emit(_ ch: String, payload: Any) {
        guard let webView = webView else { return }
        webView.callAsyncJavaScript(
            "if (window.__mdvEmit) window.__mdvEmit(ch, payload);",
            arguments: ["ch": ch, "payload": payload],
            in: nil,
            in: .page,
            completionHandler: nil
        )
    }

    func sendMenu(_ cmd: String, arg: Any? = nil) {
        var payload: [String: Any] = ["cmd": cmd]
        if let a = arg { payload["arg"] = a }
        emit("menu", payload: payload)
    }

    func deliver(_ req: OpenRequest) {
        var normalized = req
        var kept: [OpenTarget] = []
        for t in normalized.targets {
            if FileOps.statKind(t.path) == "dir" {
                normalized.folder = t.path
            } else {
                kept.append(t)
            }
        }
        normalized.targets = kept
        if normalized.isEmpty { return }

        if rendererReady {
            emit("open-targets", payload: normalized.toPayload())
        } else {
            pending.append(normalized)
        }
    }

    func onRendererReady() {
        rendererReady = true
        let queued = pending
        pending.removeAll()
        for req in queued {
            emit("open-targets", payload: req.toPayload())
        }
        if isSmokeMode && !smokeScheduled, let wv = webView {
            smokeScheduled = true
            Smoke.schedule(webView: wv) { [weak self] in
                self?.closeApproved = true
                NSApp.terminate(nil)
            }
        }
    }

    private func handleDroppedURLs(_ urls: [URL]) {
        var targets: [OpenTarget] = []
        var folder: String? = nil
        for u in urls where u.isFileURL {
            let p = u.path
            if FileOps.statKind(p) == "dir" {
                folder = p
            } else {
                targets.append(OpenTarget(path: p, anchor: ""))
            }
        }
        deliver(OpenRequest(targets: targets, folder: folder, newTab: false))
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        var targets: [OpenTarget] = []
        var folder: String? = nil
        for u in urls where u.isFileURL {
            let p = u.path
            if FileOps.statKind(p) == "dir" {
                folder = p
            } else {
                targets.append(OpenTarget(path: p, anchor: ""))
            }
        }
        deliver(OpenRequest(targets: targets, folder: folder, newTab: false))
        if let win = window {
            win.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        }
    }

    @objc private func handleOpenNotification(_ note: Notification) {
        if let json = note.userInfo?["req"] as? String,
           let req = CLI.decodeJSON(json) {
            deliver(req)
        }
        if let win = window {
            if win.isMiniaturized { win.deminiaturize(nil) }
            win.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        }
    }

    func openFileDialog() {
        let panel = NSOpenPanel()
        panel.title = "打开 Markdown 文件"
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        let finish: (NSApplication.ModalResponse) -> Void = { [weak self] resp in
            guard resp == .OK else { return }
            let targets = panel.urls.map { OpenTarget(path: $0.path, anchor: "") }
            self?.deliver(OpenRequest(targets: targets, folder: nil, newTab: false))
        }
        if let win = window {
            panel.beginSheetModal(for: win, completionHandler: finish)
        } else {
            finish(panel.runModal())
        }
    }

    func openFolderDialog() {
        let panel = NSOpenPanel()
        panel.title = "打开文件夹"
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        let finish: (NSApplication.ModalResponse) -> Void = { [weak self] resp in
            guard resp == .OK, let u = panel.url else { return }
            self?.deliver(OpenRequest(targets: [], folder: u.path, newTab: false))
        }
        if let win = window {
            panel.beginSheetModal(for: win, completionHandler: finish)
        } else {
            finish(panel.runModal())
        }
    }

    func applyAppearance(_ theme: String) {
        switch theme {
        case "light":
            NSApp.appearance = NSAppearance(named: .aqua)
        case "dark":
            NSApp.appearance = NSAppearance(named: .darkAqua)
        default:
            NSApp.appearance = nil
        }
    }

    func setTheme(_ theme: String) {
        applyAppearance(theme)
        store.patch(["settings": ["theme": theme]])
        menuBuilder?.rebuild()
    }

    @discardableResult
    func zoomStep(_ dir: Int) -> Double {
        guard let wv = webView else { return 1.0 }
        var z = Double(wv.pageZoom)
        if dir == 0 {
            z = 1.0
        } else {
            let steps = Self.zoomSteps
            let idx = steps.firstIndex(where: { $0 >= z - 0.001 }) ?? (steps.count - 1)
            let nextIdx = max(0, min(steps.count - 1, idx + dir))
            z = steps[nextIdx]
        }
        wv.pageZoom = CGFloat(z)
        store.patch(["settings": ["zoom": z]])
        sendMenu("zoom-changed", arg: z)
        return z
    }

    func approveAndClose() {
        closeApproved = true
        checkingClose = false
        window?.close()
    }

    private func triggerCloseGuard() {
        guard let wv = webView else {
            approveAndClose()
            return
        }
        if checkingClose { return }
        checkingClose = true
        let js = """
        const a = window.__mdvApp;
        if (!a || !a.dirtyViews().length) return false;
        a.confirmClose();
        return true;
        """
        wv.callAsyncJavaScript(js, arguments: [:], in: nil, in: .page) { [weak self] result in
            guard let self = self else { return }
            self.checkingClose = false
            switch result {
            case .success(let val):
                let hasDirty = (val as? Bool) ?? ((val as? NSNumber)?.boolValue ?? false)
                if !hasDirty {
                    self.approveAndClose()
                }
            case .failure:
                // The page could not say whether edits are unsaved: ask rather than discard them.
                let alert = NSAlert()
                alert.messageText = "无法确认是否有未保存的修改"
                alert.informativeText = "仍要关闭吗？未保存的修改会丢失。"
                alert.addButton(withTitle: "取消")
                alert.addButton(withTitle: "关闭")
                if alert.runModal() == .alertSecondButtonReturn {
                    self.approveAndClose()
                }
            }
        }
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        if closeApproved || isSmokeMode {
            return true
        }
        triggerCloseGuard()
        return false
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if closeApproved || window == nil || isSmokeMode {
            return .terminateNow
        }
        triggerCloseGuard()
        return .terminateCancel
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    func applicationWillTerminate(_ notification: Notification) {
        watcher?.clear()
        store?.saveNow()
    }
}
