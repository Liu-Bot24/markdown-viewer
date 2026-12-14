import AppKit
import UniformTypeIdentifiers
import WebKit

/// "Export as PDF": the page printed with its print styles (app.css: only the active document,
/// as in reading mode or the chat view) through WebKit's printing, saved where the user chooses.
enum PdfExport {
    /// Keeps the print delegate alive until WebKit reports back.
    private static var running: [Completion] = []

    private final class Completion: NSObject {
        let done: (String?) -> Void
        init(_ done: @escaping (String?) -> Void) { self.done = done }

        @objc func printOperationDidRun(_ op: NSPrintOperation, success: Bool, contextInfo: UnsafeMutableRawPointer?) {
            done(success ? nil : "打印没有完成")
            PdfExport.running.removeAll { $0 === self }
        }
    }

    /// Ask where to save, then write the PDF there. Replies { ok, path } or { ok: false, code, message }.
    static func run(webView: WKWebView, window: NSWindow?, name: String, dir: String?,
                    reply: @escaping (Any?, String?) -> Void) {
        let panel = NSSavePanel()
        panel.title = "导出为 PDF"
        panel.allowedContentTypes = [.pdf]
        panel.canCreateDirectories = true
        panel.nameFieldStringValue = name
        if let d = dir, FileManager.default.fileExists(atPath: d) {
            panel.directoryURL = URL(fileURLWithPath: d, isDirectory: true)
        }
        let finish: (NSApplication.ModalResponse) -> Void = { resp in
            guard resp == .OK, let url = panel.url else {
                reply(["ok": false, "code": "ECANCELED"], nil)
                return
            }
            write(webView: webView, to: url) { err in
                if let err = err {
                    reply(["ok": false, "code": "EIO", "message": err], nil)
                } else {
                    reply(["ok": true, "path": url.path], nil)
                }
            }
        }
        if let w = window, w.isVisible {
            panel.beginSheetModal(for: w, completionHandler: finish)
        } else {
            finish(panel.runModal())
        }
    }

    /// Print the page to `url` as an A4 PDF.
    static func write(webView: WKWebView, to url: URL, done: @escaping (String?) -> Void) {
        guard let window = webView.window else {
            done("没有窗口")
            return
        }
        let info = (NSPrintInfo.shared.copy() as? NSPrintInfo) ?? NSPrintInfo()
        let mm = 72.0 / 25.4
        info.paperSize = NSSize(width: 210 * mm, height: 297 * mm)
        info.topMargin = 16 * mm
        info.bottomMargin = 18 * mm
        info.leftMargin = 15 * mm
        info.rightMargin = 15 * mm
        info.horizontalPagination = .fit
        info.verticalPagination = .automatic
        info.isHorizontallyCentered = false
        info.isVerticallyCentered = false
        info.jobDisposition = .save
        info.dictionary()[NSPrintInfo.AttributeKey.jobSavingURL] = url
        if #available(macOS 13.3, *) {
            webView.configuration.preferences.shouldPrintBackgrounds = true
        }
        let op = webView.printOperation(with: info)
        op.showsPrintPanel = false
        op.showsProgressPanel = false
        // WebKit lays the pages out from the view's frame; without it the pages come out blank.
        op.view?.frame = webView.bounds
        let target = Completion(done)
        running.append(target)
        // WKWebView prints asynchronously: run() on its own returns before the pages exist.
        op.runModal(for: window, delegate: target,
                    didRun: #selector(Completion.printOperationDidRun(_:success:contextInfo:)),
                    contextInfo: nil)
    }
}
