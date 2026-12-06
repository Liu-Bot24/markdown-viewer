use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub path: String,
    pub anchor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedArgs {
    pub targets: Vec<Target>,
    pub folder: Option<String>,
    pub new_tab: bool,
    pub selftest: Option<String>,
}

fn to_win(p: &str) -> String {
    p.replace('/', "\\")
}

fn is_absolute_win_path(p: &str) -> bool {
    let b = p.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
    {
        return true;
    }
    if (p.starts_with("\\\\") && p.len() > 2 && !p[2..].starts_with('\\'))
        || (p.starts_with("//") && p.len() > 2 && !p[2..].starts_with('/'))
    {
        return true;
    }
    false
}

pub fn join_win(cwd: &str, p: &str) -> String {
    if is_absolute_win_path(p) {
        let w = to_win(p);
        if let Some(rest) = w.strip_prefix("\\\\") {
            let mut parts: Vec<&str> = Vec::new();
            for seg in rest.split('\\') {
                if seg.is_empty() || seg == "." { continue; }
                if seg == ".." { if parts.len() > 2 { parts.pop(); } }
                else { parts.push(seg); }
            }
            return format!("\\\\{}", parts.join("\\"));
        }
        let mut parts: Vec<&str> = Vec::new();
        for seg in w.split('\\') {
            if seg.is_empty() || seg == "." { continue; }
            if seg == ".." { if parts.len() > 1 { parts.pop(); } }
            else { parts.push(seg); }
        }
        return if parts.len() == 1 { format!("{}\\", parts[0]) } else { parts.join("\\") };
    }
    let cwd_win = to_win(cwd);
    let trimmed = cwd_win.trim_end_matches('\\');
    let mut parts: Vec<String> = trimmed.split('\\').map(|s| s.to_string()).collect();
    for seg in to_win(p).split('\\') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if parts.len() > 1 {
                parts.pop();
            }
        } else {
            parts.push(seg.to_string());
        }
    }
    parts.join("\\")
}

fn safe_decode(s: &str) -> String {
    percent_decode_str(s)
        .decode_utf8()
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| s.to_string())
}

fn hash_split_candidates(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (idx, _) in raw.match_indices('#') {
        out.push((raw[..idx].to_string(), raw[idx + 1..].to_string()));
    }
    out.push((raw.to_string(), String::new()));
    out
}

/// Convert a `file:` URL string (without fragment) to a Windows path.
fn file_url_to_path(raw: &str) -> Option<String> {
    // Strip scheme "file:" (case-insensitive)
    if !raw
        .as_bytes()
        .get(..5)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"file:"))
    {
        return None;
    }
    let rest = &raw[5..];
    if let Some(after_slashes) = rest.strip_prefix("//") {
        // file://host/path  OR  file:///D:/path
        if after_slashes.starts_with('/') {
            let pathname = safe_decode(after_slashes);
            if pathname.len() >= 3
                && pathname.as_bytes()[0] == b'/'
                && pathname.as_bytes()[1].is_ascii_alphabetic()
                && pathname.as_bytes()[2] == b':'
            {
                return Some(to_win(&pathname[1..]));
            }
            if pathname.starts_with("//") {
                return Some(to_win(&pathname));
            }
            return Some(pathname);
        }
        // UNC host: file://host/share/file
        let slash = after_slashes.find('/')?;
        let host = safe_decode(&after_slashes[..slash]);
        let pathname = safe_decode(&after_slashes[slash..]);
        if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
            if pathname.len() >= 3
                && pathname.as_bytes()[0] == b'/'
                && pathname.as_bytes()[1].is_ascii_alphabetic()
                && pathname.as_bytes()[2] == b':'
            {
                return Some(to_win(&pathname[1..]));
            }
            return Some(pathname);
        }
        return Some(format!("\\\\{}{}", host, to_win(&pathname)));
    }
    None
}

pub fn resolve_target<F>(arg: &str, cwd: &str, mut exists: F) -> Target
where
    F: FnMut(&str) -> bool,
{
    let mut raw = arg.trim();
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        raw = &raw[1..raw.len() - 1];
    }

    if raw
        .as_bytes()
        .get(..5)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"file:"))
    {
        let cands = hash_split_candidates(raw);
        for (p_part, a_part) in &cands {
            if let Some(p) = file_url_to_path(p_part) {
                if exists(&p) {
                    return Target {
                        path: p,
                        anchor: safe_decode(a_part),
                        missing: None,
                    };
                }
            }
        }
        if let Some((p_part, a_part)) = cands.first() {
            if let Some(p) = file_url_to_path(p_part) {
                return Target {
                    path: p,
                    anchor: safe_decode(a_part),
                    missing: Some(true),
                };
            }
        }
        return Target {
            path: raw.to_string(),
            anchor: String::new(),
            missing: Some(true),
        };
    }

    let whole = join_win(cwd, raw);
    if exists(&whole) {
        return Target {
            path: whole,
            anchor: String::new(),
            missing: None,
        };
    }

    // Prefer the LAST '#' as separator: anchors never contain '#', paths may.
    let mut cands = hash_split_candidates(raw);
    cands.pop(); // drop whole
    cands.reverse();
    for (p_part, a_part) in &cands {
        let p = join_win(cwd, p_part);
        if exists(&p) {
            return Target {
                path: p,
                anchor: safe_decode(a_part),
                missing: None,
            };
        }
    }
    if let Some((p_part, a_part)) = cands.first() {
        return Target {
            path: join_win(cwd, p_part),
            anchor: safe_decode(a_part),
            missing: Some(true),
        };
    }

    Target {
        path: whole,
        anchor: String::new(),
        missing: Some(true),
    }
}

pub fn parse_args<F>(args: &[String], cwd: &str, mut exists: F) -> ParsedArgs
where
    F: FnMut(&str) -> bool,
{
    let mut out = ParsedArgs {
        targets: Vec::new(),
        folder: None,
        new_tab: false,
        selftest: None,
    };

    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--anchor" && i + 1 < args.len() {
            i += 1;
            let id = args[i].strip_prefix('#').unwrap_or(&args[i]).to_string();
            if let Some(last) = out.targets.last_mut() {
                last.anchor = id;
            }
            i += 1;
            continue;
        }
        if let Some(rest) = a.strip_prefix("--anchor=") {
            let id = rest.strip_prefix('#').unwrap_or(rest).to_string();
            if let Some(last) = out.targets.last_mut() {
                last.anchor = id;
            }
            i += 1;
            continue;
        }
        if a == "--folder" && i + 1 < args.len() {
            i += 1;
            out.folder = Some(join_win(cwd, &args[i]));
            i += 1;
            continue;
        }
        if a == "--new-tab" {
            out.new_tab = true;
            i += 1;
            continue;
        }
        if a == "--selftest" && i + 1 < args.len() {
            i += 1;
            out.selftest = Some(join_win(cwd, &args[i]));
            i += 1;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        out.targets.push(resolve_target(a, cwd, &mut exists));
        i += 1;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn resolves_hash_folders_and_anchors() {
        let existing: HashSet<&str> = [
            "X:\\归档\\01_私聊\\#\\聊天记录\\2026-09_001.md",
            "X:\\gfm\\sub#dir\\inner file.md",
            "X:\\月报\\2026-09\\月报.md",
        ]
        .into_iter()
        .collect();

        let r1 = parse_args(
            &["X:\\归档\\01_私聊\\#\\聊天记录\\2026-09_001.md#msg-1".into()],
            "X:\\",
            |p| existing.contains(p),
        );
        assert_eq!(r1.targets.len(), 1);
        assert_eq!(r1.targets[0].path, "X:\\归档\\01_私聊\\#\\聊天记录\\2026-09_001.md");
        assert_eq!(r1.targets[0].anchor, "msg-1");
        assert_eq!(r1.targets[0].missing, None);

        let r2 = parse_args(&["sub#dir\\inner file.md".into()], "X:\\gfm", |p| {
            existing.contains(p)
        });
        assert_eq!(r2.targets[0].path, "X:\\gfm\\sub#dir\\inner file.md");
        assert_eq!(r2.targets[0].anchor, "");

        let r3 = parse_args(
            &[
                "..\\月报\\2026-09\\月报.md#%E4%B8%80%E9%A1%B5%E9%80%9F%E8%A7%88".into(),
                "--new-tab".into(),
            ],
            "X:\\归档",
            |p| existing.contains(p),
        );
        assert_eq!(r3.targets[0].path, "X:\\月报\\2026-09\\月报.md");
        assert_eq!(r3.targets[0].anchor, "一页速览");
        assert!(r3.new_tab);
    }

    #[test]
    fn passes_shared_cli_vectors() {
        let vec_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("spec")
            .join("vectors")
            .join("cli.json");
        let raw = std::fs::read_to_string(&vec_path).expect("read spec/vectors/cli.json");
        let vectors: Vec<serde_json::Value> = serde_json::from_str(&raw).expect("parse vectors");
        for v in &vectors {
            let name = v["name"].as_str().unwrap();
            let cwd = v["cwd"].as_str().unwrap();
            let existing: HashSet<String> = v["existing"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_str().unwrap().to_lowercase())
                .collect();
            let args: Vec<String> = v["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_str().unwrap().to_string())
                .collect();
            let got = parse_args(&args, cwd, |p| existing.contains(&p.to_lowercase()));
            let expected: ParsedArgs =
                serde_json::from_value(v["expected"].clone()).expect("parse expected");
            assert_eq!(got, expected, "vector {}", name);
        }
    }
}
