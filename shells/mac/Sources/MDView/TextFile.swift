import CryptoKit
import Darwin
import Foundation

// Self-contained text encoding & safe file writing (mirrors packages/core/src/node/textfile.js).
enum TextFile {
    static let gb18030Encoding: String.Encoding = {
        let cfEnc = CFStringEncoding(CFStringEncodings.GB_18030_2000.rawValue)
        return String.Encoding(rawValue: CFStringConvertEncodingToNSStringEncoding(cfEnc))
    }()

    static func sha256Hex(_ data: Data) -> String {
        let digest = SHA256.hash(data: data)
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    static func decodeText(_ data: Data) -> (text: String?, encoding: String) {
        let start = data.startIndex
        if data.count >= 2 && data[start] == 0xFF && data[start + 1] == 0xFE {
            let body = Data(data.dropFirst(2))
            return (String(data: body, encoding: .utf16LittleEndian), "UTF-16 LE")
        }
        if data.count >= 2 && data[start] == 0xFE && data[start + 1] == 0xFF {
            let body = Data(data.dropFirst(2))
            return (String(data: body, encoding: .utf16BigEndian), "UTF-16 BE")
        }
        let hasUtf8Bom = data.count >= 3 && data[start] == 0xEF && data[start + 1] == 0xBB && data[start + 2] == 0xBF
        let utf8Slice = hasUtf8Bom ? Data(data.dropFirst(3)) : data
        if let str = String(data: utf8Slice, encoding: .utf8) {
            return (str, hasUtf8Bom ? "UTF-8 BOM" : "UTF-8")
        }
        let str = String(data: data, encoding: gb18030Encoding)
        return (str, "GB18030")
    }

    static func encodeText(_ text: String, encoding: String) -> Data? {
        switch encoding {
        case "UTF-8":
            return text.data(using: .utf8, allowLossyConversion: false)
        case "UTF-8 BOM":
            guard let body = text.data(using: .utf8, allowLossyConversion: false) else { return nil }
            var out = Data([0xEF, 0xBB, 0xBF])
            out.append(body)
            return out
        case "UTF-16 LE":
            guard let body = text.data(using: .utf16LittleEndian, allowLossyConversion: false) else { return nil }
            var out = Data([0xFF, 0xFE])
            out.append(body)
            return out
        case "UTF-16 BE":
            guard let body = text.data(using: .utf16BigEndian, allowLossyConversion: false) else { return nil }
            var out = Data([0xFE, 0xFF])
            out.append(body)
            return out
        case "GB18030":
            return (text as NSString).data(using: gb18030Encoding.rawValue, allowLossyConversion: false)
        default:
            return nil
        }
    }

    private static func mapFsError(_ error: Error) -> String {
        let ns = error as NSError
        if ns.domain == NSPOSIXErrorDomain {
            switch Int32(ns.code) {
            case ENOENT, ENOTDIR: return "ENOENT"
            case EACCES, EPERM: return "EACCES"
            default: return "EIO"
            }
        }
        if ns.domain == NSCocoaErrorDomain {
            switch ns.code {
            case NSFileReadNoSuchFileError, NSFileNoSuchFileError: return "ENOENT"
            case NSFileReadNoPermissionError, NSFileWriteNoPermissionError: return "EACCES"
            default: return "EIO"
            }
        }
        return "EIO"
    }

    static func write(
        path: String,
        text: String,
        encoding: String,
        expectHash: String?,
        allowConflict: Bool,
        allowLossy: Bool
    ) -> [String: Any] {
        let url = URL(fileURLWithPath: path)
        var current: Data? = nil
        do {
            current = try Data(contentsOf: url)
        } catch {
            let code = mapFsError(error)
            if code != "ENOENT" {
                return ["ok": false, "code": code, "message": error.localizedDescription]
            }
        }

        if !allowConflict {
            if let exp = expectHash, !exp.isEmpty, current == nil {
                return ["ok": false, "code": "EGONE"]
            }
            if let cur = current, sha256Hex(cur) != expectHash {
                return ["ok": false, "code": "ECONFLICT"]
            }
        }

        guard let bytes = encodeText(text, encoding: encoding) else {
            return ["ok": false, "code": "ELOSSY"]
        }
        if decodeText(bytes).text != text {
            return ["ok": false, "code": "ELOSSY"]
        }

        if !allowLossy, let cur = current, sha256Hex(cur) == expectHash {
            let orig = decodeText(cur)
            let again = orig.text.flatMap { encodeText($0, encoding: encoding) }
            if again == nil || again != cur {
                return ["ok": false, "code": "ELOSSY_ORIG"]
            }
        }

        do {
            // In place (no .atomic) to preserve inode, ACLs, and hard links.
            try bytes.write(to: url)
            var st = Darwin.stat()
            var mtimeMs: Double = Date().timeIntervalSince1970 * 1000.0
            var size: Int64 = Int64(bytes.count)
            if stat(path, &st) == 0 {
                let ts = st.st_mtimespec
                mtimeMs = Double(ts.tv_sec) * 1000.0 + Double(ts.tv_nsec) / 1_000_000.0
                size = Int64(st.st_size)
            }
            return [
                "ok": true,
                "hash": sha256Hex(bytes),
                "mtimeMs": mtimeMs,
                "size": size,
            ]
        } catch {
            return ["ok": false, "code": mapFsError(error), "message": error.localizedDescription]
        }
    }
}
