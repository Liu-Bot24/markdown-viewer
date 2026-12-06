use encoding_rs::GB18030;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::UNIX_EPOCH;

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

/// Mirror of `packages/core/src/shared/textformat.js#decodeText`.
pub fn decode_text(bytes: &[u8]) -> (String, &'static str) {
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let body = &bytes[2..];
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let mut text = String::from_utf16_lossy(&units);
        if body.len() % 2 == 1 {
            text.push('\u{FFFD}');
        }
        return (text, "UTF-16 LE");
    }
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let body = &bytes[2..];
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        let mut text = String::from_utf16_lossy(&units);
        if body.len() % 2 == 1 {
            text.push('\u{FFFD}');
        }
        return (text, "UTF-16 BE");
    }
    let has_utf8_bom = bytes.len() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF;
    let slice = if has_utf8_bom { &bytes[3..] } else { bytes };
    if let Ok(s) = std::str::from_utf8(slice) {
        return (s.to_string(), if has_utf8_bom { "UTF-8 BOM" } else { "UTF-8" });
    }
    let (decoded, _, _) = GB18030.decode(bytes);
    (decoded.into_owned(), "GB18030")
}

/// Mirror of `packages/core/src/node/textfile.js#encodeText`.
pub fn encode_text(text: &str, encoding: &str) -> Result<Vec<u8>, String> {
    match encoding {
        "UTF-8" => Ok(text.as_bytes().to_vec()),
        "UTF-8 BOM" => {
            let mut out = Vec::with_capacity(3 + text.len());
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            out.extend_from_slice(text.as_bytes());
            Ok(out)
        }
        "UTF-16 LE" => {
            let mut out = Vec::with_capacity(2 + text.len() * 2);
            out.extend_from_slice(&[0xFF, 0xFE]);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            Ok(out)
        }
        "UTF-16 BE" => {
            let mut out = Vec::with_capacity(2 + text.len() * 2);
            out.extend_from_slice(&[0xFE, 0xFF]);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            Ok(out)
        }
        "GB18030" => {
            let (cow, _, unmappable) = GB18030.encode(text);
            if unmappable {
                return Err("unmappable character for GB18030".to_string());
            }
            Ok(cow.into_owned())
        }
        other => Err(format!("unsupported encoding {}", other)),
    }
}

pub fn map_io_code(err: &std::io::Error) -> &'static str {
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::NotFound => "ENOENT",
        ErrorKind::PermissionDenied => "EACCES",
        _ => "EIO",
    }
}

pub fn mtime_ms(meta: &fs::Metadata) -> f64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

pub struct WriteOptions<'a> {
    pub text: &'a str,
    pub encoding: &'a str,
    pub expect_hash: Option<&'a str>,
    pub allow_conflict: bool,
    pub allow_lossy: bool,
}

/// Mirror of `packages/core/src/node/textfile.js#writeTextFile`.
pub fn write_text_file(path: &Path, opts: WriteOptions<'_>) -> Value {
    let current = match fs::read(path) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            return json!({ "ok": false, "code": map_io_code(&e), "message": e.to_string() });
        }
    };

    if !opts.allow_conflict {
        if let Some(exp) = opts.expect_hash {
            if !exp.is_empty() && current.is_none() {
                return json!({ "ok": false, "code": "EGONE" });
            }
        }
        if let Some(ref cur) = current {
            let cur_hash = sha256_hex(cur);
            if opts.expect_hash != Some(cur_hash.as_str()) {
                return json!({ "ok": false, "code": "ECONFLICT" });
            }
        }
    }

    let bytes = match encode_text(opts.text, opts.encoding) {
        Ok(b) => b,
        Err(msg) => return json!({ "ok": false, "code": "ELOSSY", "message": msg }),
    };

    if decode_text(&bytes).0 != opts.text {
        return json!({ "ok": false, "code": "ELOSSY" });
    }

    if !opts.allow_lossy {
        if let Some(ref cur) = current {
            if opts.expect_hash == Some(sha256_hex(cur).as_str()) {
                let (orig_text, _) = decode_text(cur);
                let again = encode_text(&orig_text, opts.encoding).ok();
                if again.as_deref() != Some(cur.as_slice()) {
                    return json!({ "ok": false, "code": "ELOSSY_ORIG" });
                }
            }
        }
    }

    // Write in place to preserve file identity, ACLs, and hard links.
    let write_res = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .and_then(|mut f| f.write_all(&bytes));

    if let Err(e) = write_res {
        return json!({ "ok": false, "code": map_io_code(&e), "message": e.to_string() });
    }

    let (mt, sz) = match fs::metadata(path) {
        Ok(m) => (mtime_ms(&m), m.len()),
        Err(_) => (0.0, bytes.len() as u64),
    };

    json!({
        "ok": true,
        "hash": sha256_hex(&bytes),
        "mtimeMs": mt,
        "size": sz,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_all_five_encodings() {
        let sample = "# 月报 2026-10\r\n\r\n- 第一条：苹果🍎\r\n- 第二条 `code`\r\n";
        for enc in ["UTF-8", "UTF-8 BOM", "UTF-16 LE", "UTF-16 BE", "GB18030"] {
            let bytes = encode_text(sample, enc).expect("encode");
            let (decoded, detected) = decode_text(&bytes);
            assert_eq!(detected, enc);
            assert_eq!(decoded, sample);
            assert_eq!(encode_text(&decoded, enc).unwrap(), bytes);
        }
    }

    #[test]
    fn detects_conflict_gone_and_lossy_orig() {
        let dir = std::env::temp_dir().join(format!("mdv-tf-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);

        // ECONFLICT
        let p1 = dir.join("conflict.md");
        fs::write(&p1, b"orig\n").unwrap();
        let h_orig = sha256_hex(b"orig\n");
        fs::write(&p1, b"changed\n").unwrap();
        let r = write_text_file(
            &p1,
            WriteOptions {
                text: "mine\n",
                encoding: "UTF-8",
                expect_hash: Some(&h_orig),
                allow_conflict: false,
                allow_lossy: false,
            },
        );
        assert_eq!(r["code"], "ECONFLICT");

        // EGONE
        let p2 = dir.join("gone.md");
        let _ = fs::remove_file(&p2);
        let r2 = write_text_file(
            &p2,
            WriteOptions {
                text: "y\n",
                encoding: "UTF-8",
                expect_hash: Some(&h_orig),
                allow_conflict: false,
                allow_lossy: false,
            },
        );
        assert_eq!(r2["code"], "EGONE");

        // ELOSSY_ORIG
        let p3 = dir.join("lossy.md");
        let mut bad = encode_text("中文", "GB18030").unwrap();
        bad.push(0x80);
        fs::write(&p3, &bad).unwrap();
        let h_bad = sha256_hex(&bad);
        let r3 = write_text_file(
            &p3,
            WriteOptions {
                text: "中文!",
                encoding: "GB18030",
                expect_hash: Some(&h_bad),
                allow_conflict: false,
                allow_lossy: false,
            },
        );
        assert_eq!(r3["code"], "ELOSSY_ORIG");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn passes_shared_textfile_vectors() {
        use base64::Engine;
        let vec_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("spec")
            .join("vectors")
            .join("textfile.json");
        let raw = fs::read_to_string(&vec_path).expect("read spec/vectors/textfile.json");
        let vectors: Vec<Value> = serde_json::from_str(&raw).expect("parse vectors");
        let dir = std::env::temp_dir().join(format!("mdv-vec-tf-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);

        for v in &vectors {
            let name = v["name"].as_str().unwrap();
            let b64 = v["bytesB64"].as_str().unwrap();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .unwrap();
            assert_eq!(sha256_hex(&bytes), v["sha256"].as_str().unwrap(), "{}: sha256", name);
            let (text, enc) = decode_text(&bytes);
            assert_eq!(enc, v["decode"]["encoding"].as_str().unwrap(), "{}: encoding", name);
            assert_eq!(text, v["decode"]["text"].as_str().unwrap(), "{}: text", name);

            if let Some(writes) = v["writes"].as_array() {
                for (i, w) in writes.iter().enumerate() {
                    let p = dir.join(format!("{}-{}.md", name, i));
                    fs::write(&p, &bytes).unwrap();
                    let r = write_text_file(
                        &p,
                        WriteOptions {
                            text: w["text"].as_str().unwrap(),
                            encoding: w["encoding"].as_str().unwrap(),
                            expect_hash: Some(v["sha256"].as_str().unwrap()),
                            allow_conflict: false,
                            allow_lossy: w["allowLossy"].as_bool().unwrap_or(false),
                        },
                    );
                    let want = w["expect"].as_str().unwrap();
                    if want == "ok" {
                        assert_eq!(r["ok"], true, "{}[{}]: {:?}", name, i, r);
                        if let Some(wb64) = w["bytesB64"].as_str() {
                            let want_bytes = base64::engine::general_purpose::STANDARD
                                .decode(wb64)
                                .unwrap();
                            assert_eq!(fs::read(&p).unwrap(), want_bytes, "{}[{}]: bytes", name, i);
                        }
                    } else {
                        assert_eq!(r["ok"], false, "{}[{}] should fail", name, i);
                        assert_eq!(r["code"].as_str(), Some(want), "{}[{}]: code", name, i);
                    }
                }
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
