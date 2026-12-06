use percent_encoding::percent_decode_str;

fn is_drive_seg(seg: &str) -> bool {
    let b = seg.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// Decode a `/@file/...` or `/@read/...` URL pathname back to a native file path.
/// Mirrors `packages/bridge/src/paths-url.js#decodeLocalRoute`.
pub fn decode_local_route(prefix: &str, raw_path: &str) -> Option<String> {
    let rest = raw_path.strip_prefix(prefix)?.strip_prefix('/')?;
    if rest.is_empty() {
        return None;
    }

    let mut segs: Vec<String> = Vec::new();
    for raw in rest.split('/') {
        let dec = percent_decode_str(raw).decode_utf8().ok()?.into_owned();
        if dec == ".." || dec.contains('/') || dec.contains('\\') || dec.contains('\0') {
            return None;
        }
        segs.push(dec);
    }

    if segs.is_empty() {
        return None;
    }

    if segs[0] == "@unc" {
        if segs.len() < 3 || segs[1].is_empty() || segs[2].is_empty() {
            return None;
        }
        return Some(format!("\\\\{}", segs[1..].join("\\")));
    }

    if is_drive_seg(&segs[0]) {
        if segs.len() == 1 {
            return Some(format!("{}\\", segs[0]));
        }
        return Some(segs.join("\\"));
    }

    Some(format!("/{}", segs.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_drive_unc_and_posix() {
        assert_eq!(
            decode_local_route("/@file", "/@file/D%3A/a%20b/%23/%F0%9F%8D%8E%20note.md").as_deref(),
            Some("D:\\a b\\#\\🍎 note.md")
        );
        assert_eq!(
            decode_local_route("/@file", "/@file/@unc/nas/share/%E5%9B%BE%E7%89%87/a%20b.jpg").as_deref(),
            Some("\\\\nas\\share\\图片\\a b.jpg")
        );
        assert_eq!(
            decode_local_route("/@read", "/@read/Users/alice/%E4%B8%AD%E6%96%87/a.md").as_deref(),
            Some("/Users/alice/中文/a.md")
        );
        assert_eq!(
            decode_local_route("/@file", "/@file/C%3A/dir/100%25%20%2B%20a'b.png").as_deref(),
            Some("C:\\dir\\100% + a'b.png")
        );
    }

    #[test]
    fn rejects_traversal_and_malformed() {
        assert_eq!(decode_local_route("/@file", "/@file/D%3A/../secret"), None);
        assert_eq!(decode_local_route("/@file", "/@file/D%3A/%2e%2e/secret"), None);
        assert_eq!(decode_local_route("/@file", "/@file/@unc/onlyhost"), None);
        assert_eq!(decode_local_route("/@file", "/@other/D%3A/a.md"), None);
        assert_eq!(decode_local_route("/@file", "/@file/D%3A/foo/..%5C..%5Csecret.txt"), None);
        assert_eq!(decode_local_route("/@file", "/@file/D%3A/foo/a%2Fb"), None);
        assert_eq!(decode_local_route("/@file", "/@file/D%3A/foo/%00bar"), None);
    }
}
