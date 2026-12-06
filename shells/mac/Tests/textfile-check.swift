import Foundation

@main
struct TextFileCheck {
    static func check(_ cond: Bool, _ msg: String) {
        if !cond {
            fputs("FAIL: \(msg)\n", stderr)
            exit(1)
        }
    }

    static func main() throws {
        let tmpDir = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent("mdv-textfile-check-\(ProcessInfo.processInfo.processIdentifier)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let sample = "# 月报 2026-10\r\n\r\n- 第一条：苹果🍎\r\n- 第二条 `code`\r\n"
        let encodings = ["UTF-8", "UTF-8 BOM", "UTF-16 LE", "UTF-16 BE", "GB18030"]

        for enc in encodings {
            guard let encoded = TextFile.encodeText(sample, encoding: enc) else {
                check(false, "\(enc): encodeText returned nil")
                exit(1)
            }
            let decoded = TextFile.decodeText(encoded)
            check(decoded.encoding == enc, "\(enc): detected '\(decoded.encoding)'")
            check(decoded.text == sample, "\(enc): decoded text mismatch")
            let reencoded = TextFile.encodeText(decoded.text!, encoding: enc)
            check(reencoded == encoded, "\(enc): round-trip bytes differ")

            if enc == "UTF-8 BOM" {
                check(encoded.prefix(3) == Data([0xEF, 0xBB, 0xBF]), "UTF-8 BOM prefix")
            } else if enc == "UTF-16 LE" {
                check(encoded.prefix(2) == Data([0xFF, 0xFE]), "UTF-16 LE BOM prefix")
            } else if enc == "UTF-16 BE" {
                check(encoded.prefix(2) == Data([0xFE, 0xFF]), "UTF-16 BE BOM prefix")
            }

            // Write round-trip preserving encoding, BOM, and CRLF
            let p = tmpDir.appendingPathComponent("edit-\(enc.replacingOccurrences(of: " ", with: "_")).md").path
            try encoded.write(to: URL(fileURLWithPath: p))
            let edited = sample.replacingOccurrences(of: "第二条", with: "第二条（已修改）") + "- 新增\r\n"
            let r = TextFile.write(
                path: p,
                text: edited,
                encoding: enc,
                expectHash: TextFile.sha256Hex(encoded),
                allowConflict: false,
                allowLossy: false
            )
            check((r["ok"] as? Bool) == true, "\(enc): write failed: \(r)")
            let got = try Data(contentsOf: URL(fileURLWithPath: p))
            let want = TextFile.encodeText(edited, encoding: enc)!
            check(got == want, "\(enc): written bytes mismatch")
            check(TextFile.decodeText(got).encoding == enc, "\(enc): post-write encoding mismatch")
            check((r["hash"] as? String) == TextFile.sha256Hex(got), "\(enc): returned hash mismatch")
            print("PASS: \(enc) round-trip + CRLF")
        }

        // ECONFLICT + allowConflict
        do {
            let p = tmpDir.appendingPathComponent("conflict.md").path
            let orig = Data("原文\n".utf8)
            try orig.write(to: URL(fileURLWithPath: p))
            try Data("别人改过\n".utf8).write(to: URL(fileURLWithPath: p))

            let r1 = TextFile.write(path: p, text: "我的修改\n", encoding: "UTF-8", expectHash: TextFile.sha256Hex(orig), allowConflict: false, allowLossy: false)
            check((r1["ok"] as? Bool) == false && (r1["code"] as? String) == "ECONFLICT", "expected ECONFLICT, got \(r1)")
            check(try Data(contentsOf: URL(fileURLWithPath: p)) == Data("别人改过\n".utf8), "conflict file should be untouched")

            let r2 = TextFile.write(path: p, text: "我的修改\n", encoding: "UTF-8", expectHash: TextFile.sha256Hex(orig), allowConflict: true, allowLossy: false)
            check((r2["ok"] as? Bool) == true, "allowConflict should succeed, got \(r2)")
            let got = try Data(contentsOf: URL(fileURLWithPath: p))
            check(got == Data("我的修改\n".utf8), "forced write content mismatch")
            check((r2["hash"] as? String) == TextFile.sha256Hex(got), "forced write hash mismatch")
            print("PASS: ECONFLICT & allowConflict")
        }

        // EGONE + allowConflict
        do {
            let p = tmpDir.appendingPathComponent("gone.md").path
            let orig = Data("x\n".utf8)
            try orig.write(to: URL(fileURLWithPath: p))
            try FileManager.default.removeItem(atPath: p)

            let r1 = TextFile.write(path: p, text: "y\n", encoding: "UTF-8", expectHash: TextFile.sha256Hex(orig), allowConflict: false, allowLossy: false)
            check((r1["ok"] as? Bool) == false && (r1["code"] as? String) == "EGONE", "expected EGONE, got \(r1)")
            check(!FileManager.default.fileExists(atPath: p), "gone file should stay absent")

            let r2 = TextFile.write(path: p, text: "y\n", encoding: "UTF-8", expectHash: TextFile.sha256Hex(orig), allowConflict: true, allowLossy: false)
            check((r2["ok"] as? Bool) == true, "allowConflict on EGONE should succeed, got \(r2)")
            check(try Data(contentsOf: URL(fileURLWithPath: p)) == Data("y\n".utf8), "recreated content mismatch")
            print("PASS: EGONE & allowConflict")
        }

        // ELOSSY_ORIG (invalid GB18030 byte) + allowLossy
        do {
            let p = tmpDir.appendingPathComponent("lossy.md").path
            var bytes = TextFile.encodeText("中文", encoding: "GB18030")!
            bytes.append(0x80) // invalid GB18030 sequence
            try bytes.write(to: URL(fileURLWithPath: p))

            let d = TextFile.decodeText(bytes)
            check(d.encoding == "GB18030", "invalid UTF-8/GB18030 should detect GB18030, got \(d.encoding)")
            let r1 = TextFile.write(path: p, text: "中文!", encoding: "GB18030", expectHash: TextFile.sha256Hex(bytes), allowConflict: false, allowLossy: false)
            check((r1["ok"] as? Bool) == false && (r1["code"] as? String) == "ELOSSY_ORIG", "expected ELOSSY_ORIG, got \(r1)")
            check(try Data(contentsOf: URL(fileURLWithPath: p)) == bytes, "lossy file should be untouched")

            let r2 = TextFile.write(path: p, text: "中文!", encoding: "GB18030", expectHash: TextFile.sha256Hex(bytes), allowConflict: false, allowLossy: true)
            check((r2["ok"] as? Bool) == true, "allowLossy should succeed, got \(r2)")
            print("PASS: ELOSSY_ORIG & allowLossy")
        }

        print("ALL TEXTFILE CHECKS PASSED")
    }
}
