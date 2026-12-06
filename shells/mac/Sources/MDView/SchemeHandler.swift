import Darwin
import Foundation
import UniformTypeIdentifiers
import WebKit

final class SchemeHandler: NSObject, WKURLSchemeHandler {
    private static let maxReadBytes: Int64 = 64 * 1024 * 1024
    private static let maxOpenRangeBytes: Int64 = 8 * 1024 * 1024
    private static let streamChunkSize = 1 * 1024 * 1024

    private static let mimeTable: [String: String] = [
        "html": "text/html; charset=utf-8",
        "htm": "text/html; charset=utf-8",
        "js": "text/javascript; charset=utf-8",
        "mjs": "text/javascript; charset=utf-8",
        "css": "text/css; charset=utf-8",
        "json": "application/json",
        "map": "application/json",
        "woff": "font/woff",
        "woff2": "font/woff2",
        "ttf": "font/ttf",
        "otf": "font/otf",
        "png": "image/png",
        "jpg": "image/jpeg",
        "jpeg": "image/jpeg",
        "jfif": "image/jpeg",
        "gif": "image/gif",
        "webp": "image/webp",
        "bmp": "image/bmp",
        "ico": "image/x-icon",
        "svg": "image/svg+xml",
        "avif": "image/avif",
        "mp4": "video/mp4",
        "m4v": "video/mp4",
        "mov": "video/quicktime",
        "webm": "video/webm",
        "ogv": "video/ogg",
        "mp3": "audio/mpeg",
        "m4a": "audio/mp4",
        "aac": "audio/aac",
        "wav": "audio/wav",
        "ogg": "audio/ogg",
        "oga": "audio/ogg",
        "opus": "audio/ogg",
        "flac": "audio/flac",
        "pdf": "application/pdf",
        "txt": "text/plain; charset=utf-8",
        "md": "text/plain; charset=utf-8",
    ]

    private let rendererDir: URL
    private let ioQueue = DispatchQueue(label: "local.mdview.scheme", qos: .userInitiated, attributes: .concurrent)
    // Accessed only on the main thread.
    private var activeTasks = Set<ObjectIdentifier>()

    override init() {
        if let envDir = ProcessInfo.processInfo.environment["MDV_RENDERER_DIR"], !envDir.isEmpty {
            self.rendererDir = URL(fileURLWithPath: envDir, isDirectory: true).standardizedFileURL
        } else if let resDir = Bundle.main.resourceURL?.appendingPathComponent("renderer", isDirectory: true),
                  FileManager.default.fileExists(atPath: resDir.appendingPathComponent("index.html").path) {
            // resourceURL is set even for a bare `swift run` binary, so only use it when it holds the renderer.
            self.rendererDir = resDir.standardizedFileURL
        } else {
            let cwd = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
            let macOut = cwd.appendingPathComponent("dist/renderer-mac", isDirectory: true).standardizedFileURL
            if FileManager.default.fileExists(atPath: macOut.path) {
                self.rendererDir = macOut
            } else {
                self.rendererDir = cwd.appendingPathComponent("dist/renderer", isDirectory: true).standardizedFileURL
            }
        }
        super.init()
    }

    static func mimeOf(_ path: String) -> String {
        let ext = URL(fileURLWithPath: path).pathExtension.lowercased()
        if let m = mimeTable[ext] { return m }
        if !ext.isEmpty, let ut = UTType(filenameExtension: ext), let m = ut.preferredMIMEType {
            return m
        }
        return "application/octet-stream"
    }

    private static func decodeEncodedPath(_ encodedRest: String) -> String {
        encodedRest
            .split(separator: "/", omittingEmptySubsequences: false)
            .map { seg in String(seg).removingPercentEncoding ?? String(seg) }
            .joined(separator: "/")
    }

    /// Decodes a /@file or /@read route into a POSIX path, segment by segment. Nil when a segment
    /// decodes to ".." or smuggles in a "/" or NUL, matching the bridge's decodeLocalRoute.
    static func decodeLocalPath(_ encodedRest: String) -> String? {
        var segs: [String] = []
        for seg in encodedRest.split(separator: "/", omittingEmptySubsequences: false) {
            guard let d = String(seg).removingPercentEncoding else { return nil }
            if d == ".." || d.contains("/") || d.contains("\0") { return nil }
            segs.append(d)
        }
        return segs.joined(separator: "/")
    }

    func webView(_ webView: WKWebView, start urlSchemeTask: WKURLSchemeTask) {
        let taskId = ObjectIdentifier(urlSchemeTask)
        activeTasks.insert(taskId)
        let request = urlSchemeTask.request
        ioQueue.async { [weak self] in
            self?.handle(task: urlSchemeTask, id: taskId, request: request)
        }
    }

    func webView(_ webView: WKWebView, stop urlSchemeTask: WKURLSchemeTask) {
        activeTasks.remove(ObjectIdentifier(urlSchemeTask))
    }

    private func isAlive(_ id: ObjectIdentifier) -> Bool {
        if Thread.isMainThread {
            return activeTasks.contains(id)
        }
        return DispatchQueue.main.sync { self.activeTasks.contains(id) }
    }

    private func sendResponse(_ task: WKURLSchemeTask, id: ObjectIdentifier, url: URL, status: Int, headers: [String: String]) -> Bool {
        DispatchQueue.main.sync {
            guard self.activeTasks.contains(id) else { return false }
            let resp = HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: headers)!
            task.didReceive(resp)
            return true
        }
    }

    private func sendData(_ task: WKURLSchemeTask, id: ObjectIdentifier, data: Data) -> Bool {
        DispatchQueue.main.sync {
            guard self.activeTasks.contains(id) else { return false }
            task.didReceive(data)
            return true
        }
    }

    private func finishTask(_ task: WKURLSchemeTask, id: ObjectIdentifier) {
        DispatchQueue.main.sync {
            guard self.activeTasks.remove(id) != nil else { return }
            task.didFinish()
        }
    }

    private func sendSimple(_ task: WKURLSchemeTask, id: ObjectIdentifier, url: URL, status: Int, contentType: String, body: Data, extraHeaders: [String: String] = [:]) {
        var headers = extraHeaders
        headers["Content-Type"] = contentType
        headers["Content-Length"] = String(body.count)
        headers["Cache-Control"] = "no-store"
        guard sendResponse(task, id: id, url: url, status: status, headers: headers) else { return }
        if !body.isEmpty {
            guard sendData(task, id: id, data: body) else { return }
        }
        finishTask(task, id: id)
    }

    private func sendJSON(_ task: WKURLSchemeTask, id: ObjectIdentifier, url: URL, status: Int, object: [String: Any]) {
        let data = (try? JSONSerialization.data(withJSONObject: object)) ?? Data("{\"ok\":false,\"code\":\"EIO\"}".utf8)
        sendSimple(task, id: id, url: url, status: status, contentType: "application/json; charset=utf-8", body: data)
    }

    private func handle(task: WKURLSchemeTask, id: ObjectIdentifier, request: URLRequest) {
        guard let url = request.url else {
            return
        }
        let method = (request.httpMethod ?? "GET").uppercased()
        guard method == "GET" || method == "HEAD" else {
            sendSimple(task, id: id, url: url, status: 405, contentType: "text/plain", body: Data("Method Not Allowed".utf8))
            return
        }

        let rawPath = URLComponents(url: url, resolvingAgainstBaseURL: false)?.percentEncodedPath ?? url.path

        if rawPath.hasPrefix("/@file/") {
            guard let filePath = Self.decodeLocalPath(String(rawPath.dropFirst("/@file".count))) else {
                sendSimple(task, id: id, url: url, status: 400, contentType: "text/plain", body: Data("Bad Request".utf8))
                return
            }
            serveFile(filePath, request: request, url: url, method: method, task: task, id: id)
            return
        }

        if rawPath.hasPrefix("/@read/") {
            guard let filePath = Self.decodeLocalPath(String(rawPath.dropFirst("/@read".count))) else {
                sendJSON(task, id: id, url: url, status: 400, object: ["ok": false, "code": "EINVAL"])
                return
            }
            serveRead(filePath, url: url, method: method, task: task, id: id)
            return
        }

        // Bundled renderer assets
        var rel = Self.decodeEncodedPath(rawPath)
        while rel.hasPrefix("/") { rel.removeFirst() }
        if rel.isEmpty { rel = "index.html" }
        let candidate = rendererDir.appendingPathComponent(rel).standardizedFileURL
        let rootPath = rendererDir.path
        guard candidate.path == rootPath || candidate.path.hasPrefix(rootPath + "/") else {
            sendSimple(task, id: id, url: url, status: 404, contentType: "text/plain", body: Data("Not Found".utf8))
            return
        }
        serveFile(candidate.path, request: request, url: url, method: method, task: task, id: id)
    }

    private func serveRead(_ filePath: String, url: URL, method: String, task: WKURLSchemeTask, id: ObjectIdentifier) {
        var st = Darwin.stat()
        if stat(filePath, &st) != 0 {
            let err = errno
            let code = FileOps.mapErrno(err)
            let status = code == "ENOENT" ? 404 : (code == "EACCES" ? 403 : 500)
            let msg = String(cString: strerror(err))
            sendJSON(task, id: id, url: url, status: status, object: ["ok": false, "code": code, "message": msg])
            return
        }
        if (st.st_mode & S_IFMT) == S_IFDIR {
            sendJSON(task, id: id, url: url, status: 400, object: ["ok": false, "code": "EISDIR"])
            return
        }
        let size = Int64(st.st_size)
        if size > Self.maxReadBytes {
            sendJSON(task, id: id, url: url, status: 413, object: ["ok": false, "code": "ETOOBIG", "size": size])
            return
        }
        let data: Data
        do {
            data = try Data(contentsOf: URL(fileURLWithPath: filePath))
        } catch {
            let code = FileOps.mapError(error)
            let status = code == "ENOENT" ? 404 : (code == "EACCES" ? 403 : 500)
            sendJSON(task, id: id, url: url, status: status, object: ["ok": false, "code": code, "message": error.localizedDescription])
            return
        }
        let hash = TextFile.sha256Hex(data)
        let mtimeMs = FileOps.mtimeMs(from: st)
        let headers: [String: String] = [
            "Content-Type": "application/octet-stream",
            "Content-Length": String(data.count),
            "X-Mdv-Mtime": String(mtimeMs),
            "X-Mdv-Size": String(data.count),
            "X-Mdv-Hash": hash,
            "Cache-Control": "no-store",
        ]
        guard sendResponse(task, id: id, url: url, status: 200, headers: headers) else { return }
        if method != "HEAD" && !data.isEmpty {
            guard sendData(task, id: id, data: data) else { return }
        }
        finishTask(task, id: id)
    }

    static func parseRange(_ header: String, size: Int64) -> (start: Int64, end: Int64)? {
        let trimmed = header.trimmingCharacters(in: .whitespaces)
        guard trimmed.lowercased().hasPrefix("bytes=") else { return nil }
        let spec = String(trimmed.dropFirst(6)).split(separator: ",", maxSplits: 1).first.map(String.init) ?? ""
        let parts = spec.split(separator: "-", maxSplits: 1, omittingEmptySubsequences: false)
        guard parts.count == 2 else { return nil }
        let s1 = parts[0].trimmingCharacters(in: .whitespaces)
        let s2 = parts[1].trimmingCharacters(in: .whitespaces)
        if s1.isEmpty && s2.isEmpty { return nil }

        let start: Int64
        let end: Int64
        if s1.isEmpty {
            guard let suffix = Int64(s2), suffix > 0 else { return nil }
            start = max(0, size - suffix)
            end = size - 1
        } else if s2.isEmpty {
            guard let s = Int64(s1), s >= 0, s < size else { return nil }
            start = s
            // Cap open-ended ranges (a-) at 8 MB so media seeking doesn't read entire files.
            // start < size keeps the addition from overflowing (an overflow traps in Swift).
            end = min(size - 1, start + Self.maxOpenRangeBytes - 1)
        } else {
            guard let s = Int64(s1), let e = Int64(s2), s >= 0 else { return nil }
            start = s
            end = min(size - 1, e)
        }
        if start > end || start >= size { return nil }
        return (start, end)
    }

    private func serveFile(_ filePath: String, request: URLRequest, url: URL, method: String, task: WKURLSchemeTask, id: ObjectIdentifier) {
        var st = Darwin.stat()
        if stat(filePath, &st) != 0 || (st.st_mode & S_IFMT) != S_IFREG {
            sendSimple(task, id: id, url: url, status: 404, contentType: "text/plain", body: Data("Not Found".utf8))
            return
        }

        let size = Int64(st.st_size)
        let mime = Self.mimeOf(filePath)
        var headers: [String: String] = [
            "Content-Type": mime,
            "Accept-Ranges": "bytes",
            "Cache-Control": "no-store",
        ]

        var status = 200
        var start: Int64 = 0
        var end: Int64 = size - 1

        if let rangeHeader = request.value(forHTTPHeaderField: "Range"), !rangeHeader.isEmpty {
            if size == 0 {
                headers["Content-Range"] = "bytes */0"
                headers["Content-Length"] = "0"
                _ = sendResponse(task, id: id, url: url, status: 416, headers: headers)
                finishTask(task, id: id)
                return
            }
            guard let parsed = Self.parseRange(rangeHeader, size: size) else {
                headers["Content-Range"] = "bytes */\(size)"
                headers["Content-Length"] = "0"
                _ = sendResponse(task, id: id, url: url, status: 416, headers: headers)
                finishTask(task, id: id)
                return
            }
            start = parsed.start
            end = parsed.end
            status = 206
            headers["Content-Range"] = "bytes \(start)-\(end)/\(size)"
        }

        let length: Int64 = size == 0 ? 0 : (end - start + 1)
        headers["Content-Length"] = String(length)

        guard sendResponse(task, id: id, url: url, status: status, headers: headers) else { return }
        if method == "HEAD" || length == 0 {
            finishTask(task, id: id)
            return
        }

        guard let fh = FileHandle(forReadingAtPath: filePath) else {
            finishTask(task, id: id)
            return
        }
        defer { try? fh.close() }

        do {
            if start > 0 {
                try fh.seek(toOffset: UInt64(start))
            }
            var remaining = length
            while remaining > 0 {
                if !isAlive(id) { return }
                let toRead = Int(min(remaining, Int64(Self.streamChunkSize)))
                guard let chunk = try fh.read(upToCount: toRead), !chunk.isEmpty else { break }
                if !sendData(task, id: id, data: chunk) { return }
                remaining -= Int64(chunk.count)
            }
        } catch {
            // Best effort finish
        }
        finishTask(task, id: id)
    }
}
