import CoreServices
import Foundation

final class FileWatcher {
    private let onChange: (String, String) -> Void
    private var counts: [String: Int] = [:]          // resolvedPath -> ref count
    private var originals: [String: Set<String>] = [:] // resolvedPath -> original paths
    private var parentDirs: Set<String> = []
    private var debounceTimers: [String: DispatchWorkItem] = [:]
    private var stream: FSEventStreamRef?
    private let queue = DispatchQueue(label: "local.mdview.watcher")

    init(onChange: @escaping (String, String) -> Void) {
        self.onChange = onChange
    }

    deinit {
        clear()
    }

    private func resolve(_ path: String) -> String {
        URL(fileURLWithPath: path).resolvingSymlinksInPath().path
    }

    func add(_ path: String) {
        queue.async { [weak self] in
            guard let self = self else { return }
            let resolved = self.resolve(path)
            self.counts[resolved, default: 0] += 1
            self.originals[resolved, default: []].insert(path)
            self.rebuildStreamIfNeeded()
        }
    }

    func remove(_ path: String) {
        queue.async { [weak self] in
            guard let self = self else { return }
            let resolved = self.resolve(path)
            guard let c = self.counts[resolved] else { return }
            if c <= 1 {
                self.counts.removeValue(forKey: resolved)
                self.originals.removeValue(forKey: resolved)
                self.debounceTimers.removeValue(forKey: resolved)?.cancel()
                self.rebuildStreamIfNeeded()
            } else {
                self.counts[resolved] = c - 1
            }
        }
    }

    func clear() {
        queue.sync {
            for t in debounceTimers.values { t.cancel() }
            debounceTimers.removeAll()
            counts.removeAll()
            originals.removeAll()
            parentDirs.removeAll()
            stopStream()
        }
    }

    private func rebuildStreamIfNeeded() {
        var needed = Set<String>()
        for resolved in counts.keys {
            let parent = URL(fileURLWithPath: resolved).deletingLastPathComponent().path
            if !parent.isEmpty { needed.insert(parent) }
        }
        if needed == parentDirs { return }
        parentDirs = needed
        stopStream()
        guard !needed.isEmpty else { return }

        var ctx = FSEventStreamContext(
            version: 0,
            info: Unmanaged.passUnretained(self).toOpaque(),
            retain: nil,
            release: nil,
            copyDescription: nil
        )
        let paths = Array(needed) as CFArray
        let flags = FSEventStreamCreateFlags(
            kFSEventStreamCreateFlagUseCFTypes |
            kFSEventStreamCreateFlagFileEvents |
            kFSEventStreamCreateFlagNoDefer
        )
        let callback: FSEventStreamCallback = { _, info, numEvents, eventPaths, _, _ in
            guard let info = info else { return }
            let watcher = Unmanaged<FileWatcher>.fromOpaque(info).takeUnretainedValue()
            let cfArr = Unmanaged<CFArray>.fromOpaque(eventPaths).takeUnretainedValue()
            guard let list = cfArr as? [String] else { return }
            watcher.handleEvents(Array(list.prefix(numEvents)))
        }
        if let s = FSEventStreamCreate(
            kCFAllocatorDefault,
            callback,
            &ctx,
            paths,
            FSEventStreamEventId(kFSEventStreamEventIdSinceNow),
            0.1,
            flags
        ) {
            FSEventStreamSetDispatchQueue(s, queue)
            FSEventStreamStart(s)
            stream = s
        }
    }

    private func stopStream() {
        if let s = stream {
            FSEventStreamStop(s)
            FSEventStreamInvalidate(s)
            FSEventStreamRelease(s)
            stream = nil
        }
    }

    private func handleEvents(_ paths: [String]) {
        var matched = Set<String>()
        for raw in paths {
            let resolved = resolve(raw)
            if counts[resolved] != nil {
                matched.insert(resolved)
            }
        }
        for resolved in matched {
            debounceTimers[resolved]?.cancel()
            let item = DispatchWorkItem { [weak self] in
                guard let self = self else { return }
                self.debounceTimers.removeValue(forKey: resolved)
                guard let origPaths = self.originals[resolved], !origPaths.isEmpty else { return }
                let exists = FileManager.default.fileExists(atPath: resolved)
                let eventType = exists ? "change" : "unlink"
                let handler = self.onChange
                DispatchQueue.main.async {
                    for orig in origPaths {
                        handler(orig, eventType)
                    }
                }
            }
            debounceTimers[resolved] = item
            queue.asyncAfter(deadline: .now() + 0.15, execute: item)
        }
    }
}
