import Foundation

// Checks SchemeHandler's route decoding and Range parsing.
// From the repository root:
//   swiftc shells/mac/Sources/MDView/{SchemeHandler,FileOps,TextFile}.swift shells/mac/Tests/scheme-check.swift -o /tmp/schk && /tmp/schk
@main
struct SchemeCheck {
    static var failed = false
    static func check(_ cond: Bool, _ msg: String) {
        if !cond { fputs("FAIL: \(msg)\n", stderr); failed = true }
    }

    static func main() {
        // /@file and /@read routes: segments are percent-decoded one by one.
        check(SchemeHandler.decodeLocalPath("/Users/a/%E6%96%87%20%231.md") == "/Users/a/文 #1.md", "decodes segments")
        check(SchemeHandler.decodeLocalPath("/Users/a/x%5Cy.md") == "/Users/a/x\\y.md", "backslash is a file-name character")
        check(SchemeHandler.decodeLocalPath("/Users/a/../etc/passwd") == nil, "rejects ..")
        check(SchemeHandler.decodeLocalPath("/Users/a/%2E%2E/etc") == nil, "rejects encoded ..")
        check(SchemeHandler.decodeLocalPath("/Users/a%2F..%2Fetc") == nil, "rejects encoded /")
        check(SchemeHandler.decodeLocalPath("/Users/a/%00x") == nil, "rejects NUL")
        check(SchemeHandler.decodeLocalPath("/Users/a/..x.md") == "/Users/a/..x.md", "keeps names that only start with ..")

        // Range parsing: (start, end) inclusive, open ranges capped at 8 MiB, nil means 416.
        let mib: Int64 = 1024 * 1024
        check(SchemeHandler.parseRange("bytes=0-99", size: 1000)! == (0, 99), "closed range")
        check(SchemeHandler.parseRange("bytes=900-", size: 1000)! == (900, 999), "open range to EOF")
        check(SchemeHandler.parseRange("bytes=0-", size: 100 * mib)! == (0, 8 * mib - 1), "open range capped at 8 MiB")
        check(SchemeHandler.parseRange("bytes=-100", size: 1000)! == (900, 999), "suffix range")
        check(SchemeHandler.parseRange("bytes=0-5000", size: 1000)! == (0, 999), "end clamped to size")
        check(SchemeHandler.parseRange("bytes=1000-", size: 1000) == nil, "start at EOF is unsatisfiable")
        check(SchemeHandler.parseRange("bytes=9223372036854775807-", size: 1000) == nil, "huge start does not trap")
        check(SchemeHandler.parseRange("bytes=5-1", size: 1000) == nil, "reversed range")
        check(SchemeHandler.parseRange("items=0-1", size: 1000) == nil, "other units")

        if failed { exit(1) }
        print("ALL SCHEME CHECKS PASSED")
    }
}
