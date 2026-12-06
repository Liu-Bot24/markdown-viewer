import Foundation

struct OpenTarget: Codable, Equatable {
    var path: String
    var anchor: String
}

struct OpenRequest: Codable, Equatable {
    var targets: [OpenTarget]
    var folder: String?
    var newTab: Bool

    var isEmpty: Bool {
        targets.isEmpty && (folder == nil || folder!.isEmpty)
    }

    func toPayload() -> [String: Any] {
        [
            "targets": targets.map { ["path": $0.path, "anchor": $0.anchor] },
            "folder": folder as Any? ?? NSNull(),
            "newTab": newTab,
        ]
    }
}

enum CLI {
    static func hashSplitCandidates(_ s: String) -> [(path: String, anchor: String)] {
        var out: [(String, String)] = []
        var idx = s.startIndex
        while let hash = s[idx...].firstIndex(of: "#") {
            let p = String(s[..<hash])
            let a = String(s[s.index(after: hash)...])
            out.append((p, a))
            idx = s.index(after: hash)
        }
        out.append((s, ""))
        return out
    }

    static func decodeAnchor(_ a: String) -> String {
        a.removingPercentEncoding ?? a
    }

    static func normalizePath(_ p: String, cwd: String) -> String {
        var raw = p
        if raw == "~" {
            raw = NSHomeDirectory()
        } else if raw.hasPrefix("~/") {
            raw = NSHomeDirectory() + String(raw.dropFirst(1))
        }
        let combined = raw.hasPrefix("/") ? raw : (cwd.hasSuffix("/") ? cwd + raw : cwd + "/" + raw)
        var parts: [String] = []
        for seg in combined.split(separator: "/", omittingEmptySubsequences: true) {
            if seg == "." { continue }
            if seg == ".." {
                if !parts.isEmpty { parts.removeLast() }
            } else {
                parts.append(String(seg))
            }
        }
        return "/" + parts.joined(separator: "/")
    }

    private static func fileUrlPath(_ raw: String) -> String? {
        let escapedHash = raw.replacingOccurrences(of: "#", with: "%23")
        if let u = URL(string: escapedHash), u.isFileURL {
            return u.path
        }
        var allowed = CharacterSet.urlPathAllowed
        allowed.insert(charactersIn: ":%")
        if let enc = escapedHash.addingPercentEncoding(withAllowedCharacters: allowed),
           let u = URL(string: enc), u.isFileURL {
            return u.path
        }
        return nil
    }

    static func resolveTarget(_ arg: String, cwd: String, exists: (String) -> Bool) -> OpenTarget {
        var raw = arg.trimmingCharacters(in: .whitespacesAndNewlines)
        if raw.count >= 2 && raw.hasPrefix("\"") && raw.hasSuffix("\"") {
            raw = String(raw.dropFirst().dropLast())
        }
        if raw.lowercased().hasPrefix("file:") {
            let cands = hashSplitCandidates(raw)
            for c in cands {
                if let p = fileUrlPath(c.path), exists(p) {
                    return OpenTarget(path: p, anchor: decodeAnchor(c.anchor))
                }
            }
            if let first = cands.first, let p = fileUrlPath(first.path) {
                return OpenTarget(path: p, anchor: decodeAnchor(first.anchor))
            }
            return OpenTarget(path: raw, anchor: "")
        }

        let whole = normalizePath(raw, cwd: cwd)
        if exists(whole) {
            return OpenTarget(path: whole, anchor: "")
        }
        // Prefer the LAST '#' as separator: anchors never contain '#', paths may.
        let cands = Array(hashSplitCandidates(raw).dropLast().reversed())
        for c in cands {
            let p = normalizePath(c.path, cwd: cwd)
            if exists(p) {
                return OpenTarget(path: p, anchor: decodeAnchor(c.anchor))
            }
        }
        if let first = cands.first {
            return OpenTarget(path: normalizePath(first.path, cwd: cwd), anchor: decodeAnchor(first.anchor))
        }
        return OpenTarget(path: whole, anchor: "")
    }

    static func parseArgs(
        _ args: [String],
        cwd: String = FileManager.default.currentDirectoryPath,
        exists: (String) -> Bool = { FileOps.statKind($0) != nil }
    ) -> OpenRequest {
        var targets: [OpenTarget] = []
        var folder: String? = nil
        var newTab = false
        var i = 0
        while i < args.count {
            let a = args[i]
            if a == "--anchor", i + 1 < args.count {
                i += 1
                var id = args[i]
                if id.hasPrefix("#") { id.removeFirst() }
                if !targets.isEmpty {
                    targets[targets.count - 1].anchor = decodeAnchor(id)
                }
            } else if a.hasPrefix("--anchor=") {
                var id = String(a.dropFirst(9))
                if id.hasPrefix("#") { id.removeFirst() }
                if !targets.isEmpty {
                    targets[targets.count - 1].anchor = decodeAnchor(id)
                }
            } else if a == "--folder", i + 1 < args.count {
                i += 1
                folder = normalizePath(args[i], cwd: cwd)
            } else if a.hasPrefix("--folder=") {
                folder = normalizePath(String(a.dropFirst(9)), cwd: cwd)
            } else if a == "--new-tab" {
                newTab = true
            } else if a.hasPrefix("-psn_") || a.hasPrefix("--mdv-open=") {
                // System or internal argument
            } else if a.hasPrefix("-NS") || a.hasPrefix("-Apple") {
                // Cocoa defaults argument (-NSFoo value); skip following value if non-flag
                if i + 1 < args.count && !args[i + 1].hasPrefix("-") {
                    i += 1
                }
            } else if a.hasPrefix("-") {
                // Ignore unknown switches
            } else {
                targets.append(resolveTarget(a, cwd: cwd, exists: exists))
            }
            i += 1
        }
        return OpenRequest(targets: targets, folder: folder, newTab: newTab)
    }

    static func encodeJSON(_ req: OpenRequest) -> String? {
        guard let data = try? JSONEncoder().encode(req) else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func decodeJSON(_ json: String) -> OpenRequest? {
        guard let data = json.data(using: .utf8) else { return nil }
        return try? JSONDecoder().decode(OpenRequest.self, from: data)
    }

    static func encodeBase64(_ req: OpenRequest) -> String? {
        guard let data = try? JSONEncoder().encode(req) else { return nil }
        return data.base64EncodedString()
    }

    static func decodeBase64(_ b64: String) -> OpenRequest? {
        guard let data = Data(base64Encoded: b64) else { return nil }
        return try? JSONDecoder().decode(OpenRequest.self, from: data)
    }
}
