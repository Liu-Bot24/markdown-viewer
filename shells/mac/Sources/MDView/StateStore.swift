import Foundation

final class StateStore {
    static let defaultSettings: [String: Any] = [
        "theme": "system",
        "zoom": 1.0,
        "sidebar": true,
        "outline": true,
        "sidebarWidth": 260,
        "outlineWidth": 240,
        "peekWidth": 440,
        "readingWidth": "normal",
        "inlineMedia": true,
        "chatView": true,
        "refClick": "peek",
        "peekContext": 4,
        "showAllFiles": false,
        "selfIds": [String](),
        "editLayout": "split",
        "editSplit": 0.5,
    ]

    let dir: URL
    let file: URL
    private var data: [String: Any]
    private var saveWorkItem: DispatchWorkItem?

    init() {
        if let envDir = ProcessInfo.processInfo.environment["MDV_USER_DATA"], !envDir.isEmpty {
            self.dir = URL(fileURLWithPath: envDir, isDirectory: true)
        } else {
            let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
                ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Library/Application Support", isDirectory: true)
            self.dir = appSupport.appendingPathComponent("MD Viewer", isDirectory: true)
        }
        self.file = dir.appendingPathComponent("state.json")
        self.data = [
            "version": 1,
            "settings": StateStore.defaultSettings,
            "recent": [String](),
            "rootFolder": NSNull(),
            "session": [[String: Any]](),
        ]
        load()
    }

    private func load() {
        guard let raw = try? Data(contentsOf: file),
              let parsed = try? JSONSerialization.jsonObject(with: raw) as? [String: Any] else {
            return
        }
        for (k, v) in parsed where k != "settings" {
            data[k] = v
        }
        var merged = StateStore.defaultSettings
        if let savedSettings = parsed["settings"] as? [String: Any] {
            for (k, v) in savedSettings {
                merged[k] = v
            }
        }
        data["settings"] = merged
    }

    var settings: [String: Any] {
        (data["settings"] as? [String: Any]) ?? StateStore.defaultSettings
    }

    var recent: [String] {
        (data["recent"] as? [String]) ?? []
    }

    var rootFolder: Any {
        data["rootFolder"] ?? NSNull()
    }

    var session: [[String: Any]] {
        (data["session"] as? [[String: Any]]) ?? []
    }

    var theme: String {
        (settings["theme"] as? String) ?? "system"
    }

    var zoom: Double {
        if let n = settings["zoom"] as? NSNumber { return n.doubleValue }
        return 1.0
    }

    func patch(_ partial: [String: Any]) {
        if let partialSettings = partial["settings"] as? [String: Any] {
            var cur = settings
            for (k, v) in partialSettings {
                cur[k] = v
            }
            data["settings"] = cur
        }
        for (k, v) in partial where k != "settings" {
            data[k] = v
        }
        scheduleSave()
    }

    @discardableResult
    func addRecent(_ path: String) -> [String] {
        var list = recent.filter { $0 != path }
        list.insert(path, at: 0)
        if list.count > 30 { list = Array(list.prefix(30)) }
        data["recent"] = list
        scheduleSave()
        return list
    }

    @discardableResult
    func removeRecent(_ path: String) -> [String] {
        let list = recent.filter { $0 != path }
        data["recent"] = list
        scheduleSave()
        return list
    }

    func clearRecent() {
        data["recent"] = [String]()
        scheduleSave()
    }

    private func scheduleSave() {
        saveWorkItem?.cancel()
        let item = DispatchWorkItem { [weak self] in
            self?.saveNow()
        }
        saveWorkItem = item
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4, execute: item)
    }

    func saveNow() {
        saveWorkItem?.cancel()
        saveWorkItem = nil
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let bytes = try JSONSerialization.data(withJSONObject: data, options: [.prettyPrinted, .sortedKeys])
            let tmp = dir.appendingPathComponent("state.json.tmp")
            try bytes.write(to: tmp, options: .atomic)
            _ = try FileManager.default.replaceItemAt(file, withItemAt: tmp)
        } catch {
            // Fallback atomic rename if replaceItemAt failed (e.g. file didn't exist yet)
            do {
                let bytes = try JSONSerialization.data(withJSONObject: data, options: [.prettyPrinted, .sortedKeys])
                let tmp = dir.appendingPathComponent("state.json.tmp")
                try bytes.write(to: tmp)
                if FileManager.default.fileExists(atPath: file.path) {
                    try FileManager.default.removeItem(at: file)
                }
                try FileManager.default.moveItem(at: tmp, to: file)
            } catch {
                fputs("state save failed: \(error)\n", stderr)
            }
        }
    }
}
