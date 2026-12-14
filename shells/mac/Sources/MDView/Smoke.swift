import AppKit
import Foundation
import WebKit

enum Smoke {
    static var outputDir: String? {
        guard let v = ProcessInfo.processInfo.environment["MDV_SMOKE_OUT"], !v.isEmpty else { return nil }
        return v
    }

    static var waitMs: Int {
        if let s = ProcessInfo.processInfo.environment["MDV_SMOKE_WAIT"], let n = Int(s), n >= 0 {
            return n
        }
        return 4000
    }

    static func schedule(webView: WKWebView, onDone: @escaping () -> Void) {
        guard let outDir = outputDir else { return }
        let delay = Double(waitMs) / 1000.0
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) {
            runDiagnostic(webView: webView, outDir: outDir, onDone: onDone)
        }
    }

    private static func runDiagnostic(webView: WKWebView, outDir: String, onDone: @escaping () -> Void) {
        let js = """
        const mediaEls = Array.from(document.querySelectorAll('#docs video, #docs audio'));
        for (const m of mediaEls) {
          try {
            m.preload = 'auto';
            m.load();
          } catch {}
        }
        await new Promise((r) => setTimeout(r, 1500));
        const app = window.__mdvApp;
        const v = app && app.activeView;
        const imgs = Array.from(document.querySelectorAll('#docs img')).map((img) => ({
          src: img.getAttribute('src') || '',
          alt: img.getAttribute('alt') || '',
          ok: img.complete && img.naturalWidth > 0,
          naturalWidth: img.naturalWidth,
          naturalHeight: img.naturalHeight,
        }));
        const media = mediaEls.map((m) => ({
          tag: m.tagName.toLowerCase(),
          src: m.currentSrc || m.getAttribute('src') || '',
          readyState: m.readyState,
          duration: Number.isFinite(m.duration) ? m.duration : -1,
          error: m.error ? { code: m.error.code, message: m.error.message || '' } : null,
        }));
        return JSON.stringify({
          errors: window.__mdvErrors || [],
          title: document.title,
          tabs: app && app.tabs ? app.tabs.tabs.length : 0,
          activeView: v ? {
            kind: v.kind || null,
            path: v.path || null,
            error: v.error ? String(v.error) : null,
            textLength: v.article ? v.article.textContent.length : 0,
          } : null,
          imgs,
          media,
          katexCount: document.querySelectorAll('#docs .katex').length,
          svgCount: document.querySelectorAll('#docs svg').length,
          hljsCount: document.querySelectorAll('#docs [class*="hljs"]').length,
          treeItems: document.querySelectorAll('#sidebar .tree-row, #sidebar .tree-item').length,
          bodyClassName: document.body.className,
        }, null, 2);
        """

        webView.callAsyncJavaScript(js, arguments: [:], in: nil, in: .page) { result in
            let dirURL = URL(fileURLWithPath: outDir, isDirectory: true)
            try? FileManager.default.createDirectory(at: dirURL, withIntermediateDirectories: true)
            let reportURL = dirURL.appendingPathComponent("report.json")
            switch result {
            case .success(let val):
                let str = (val as? String) ?? "{\"errors\":[\"unexpected smoke return\"]}"
                try? str.data(using: .utf8)?.write(to: reportURL)
            case .failure(let err):
                let fallback = "{\"errors\":[\(String(reflecting: err.localizedDescription))]}"
                try? fallback.data(using: .utf8)?.write(to: reportURL)
            }

            let snapCfg = WKSnapshotConfiguration()
            webView.takeSnapshot(with: snapCfg) { image, _ in
                if let img = image,
                   let tiff = img.tiffRepresentation,
                   let rep = NSBitmapImageRep(data: tiff),
                   let png = rep.representation(using: .png, properties: [:]) {
                    try? png.write(to: dirURL.appendingPathComponent("shot.png"))
                }
                // MDV_SMOKE_PDF: also export the active document, as "Export as PDF" does after its dialog.
                guard let pdf = ProcessInfo.processInfo.environment["MDV_SMOKE_PDF"], !pdf.isEmpty else {
                    onDone()
                    return
                }
                let prep = "await window.__mdvApp.activeView.prepareForPrint(); return true;"
                webView.callAsyncJavaScript(prep, arguments: [:], in: nil, in: .page) { _ in
                    PdfExport.write(webView: webView, to: URL(fileURLWithPath: pdf)) { err in
                        if let err = err {
                            try? err.data(using: .utf8)?.write(to: dirURL.appendingPathComponent("pdf-error.txt"))
                        }
                        onDone()
                    }
                }
            }
        }
    }
}
