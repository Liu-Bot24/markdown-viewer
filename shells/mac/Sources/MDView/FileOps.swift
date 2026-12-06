import Darwin
import Foundation

private func posixStat(_ path: String, _ buf: UnsafeMutablePointer<Darwin.stat>) -> Int32 {
    stat(path, buf)
}

enum FileOps {
    static func mapErrno(_ err: Int32) -> String {
        switch err {
        case ENOENT, ENOTDIR:
            return "ENOENT"
        case EACCES, EPERM:
            return "EACCES"
        case EISDIR:
            return "EISDIR"
        default:
            return "EIO"
        }
    }

    static func mapError(_ error: Error) -> String {
        let ns = error as NSError
        if ns.domain == NSPOSIXErrorDomain {
            return mapErrno(Int32(ns.code))
        }
        if ns.domain == NSCocoaErrorDomain {
            switch ns.code {
            case NSFileReadNoSuchFileError, NSFileNoSuchFileError:
                return "ENOENT"
            case NSFileReadNoPermissionError, NSFileWriteNoPermissionError:
                return "EACCES"
            default:
                return "EIO"
            }
        }
        return "EIO"
    }

    static func mtimeMs(from st: Darwin.stat) -> Double {
        let ts = st.st_mtimespec
        return Double(ts.tv_sec) * 1000.0 + Double(ts.tv_nsec) / 1_000_000.0
    }

    static func statKind(_ path: String) -> String? {
        var st = Darwin.stat()
        guard posixStat(path, &st) == 0 else { return nil }
        let mode = st.st_mode & S_IFMT
        if mode == S_IFREG { return "file" }
        if mode == S_IFDIR { return "dir" }
        return nil
    }

    static func stat(_ path: String) -> [String: Any] {
        var st = Darwin.stat()
        if posixStat(path, &st) != 0 {
            return ["ok": false, "code": mapErrno(errno)]
        }
        let mode = st.st_mode & S_IFMT
        return [
            "ok": true,
            "isFile": mode == S_IFREG,
            "isDir": mode == S_IFDIR,
            "size": Int64(st.st_size),
            "mtimeMs": mtimeMs(from: st),
        ]
    }

    static func listDir(_ dir: String, details: Bool) -> [String: Any] {
        let names: [String]
        do {
            names = try FileManager.default.contentsOfDirectory(atPath: dir)
        } catch {
            return ["ok": false, "code": mapError(error), "entries": []]
        }

        let prefix = dir.hasSuffix("/") ? dir : dir + "/"
        var entries: [[String: Any]] = []
        entries.reserveCapacity(names.count)

        for name in names {
            if name.hasPrefix(".") { continue }
            let full = prefix + name
            var lst = Darwin.stat()
            if Darwin.lstat(full, &lst) != 0 { continue }
            let lmode = lst.st_mode & S_IFMT
            var st = lst
            var isDir = (lmode == S_IFDIR)
            if lmode == S_IFLNK {
                var target = Darwin.stat()
                if posixStat(full, &target) == 0 {
                    st = target
                    isDir = (target.st_mode & S_IFMT) == S_IFDIR
                }
            }
            var item: [String: Any] = ["name": name, "isDir": isDir]
            if details && !isDir {
                item["size"] = Int64(st.st_size)
                item["mtimeMs"] = mtimeMs(from: st)
            }
            entries.append(item)
        }
        return ["ok": true, "entries": entries]
    }
}
