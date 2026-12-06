use crate::paths_url::decode_local_route;
use crate::textfile::{map_io_code, mtime_ms, sha256_hex};
use serde_json::json;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use tauri::http::{header, Method, Request, Response, StatusCode};

const MAX_READ_BYTES: u64 = 64 * 1024 * 1024;
const MAX_OPEN_RANGE_BYTES: u64 = 8 * 1024 * 1024;
const ALLOWED_ORIGIN: &str = "http://tauri.localhost";

pub fn mime_of(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("png") => "image/png",
        Some("jpg" | "jpeg" | "jfif") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        Some("ico") => "image/x-icon",
        Some("svg") => "image/svg+xml",
        Some("avif") => "image/avif",
        Some("mp4" | "m4v") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        Some("ogv") => "video/ogg",
        Some("mp3") => "audio/mpeg",
        Some("m4a") => "audio/mp4",
        Some("aac") => "audio/aac",
        Some("wav") => "audio/wav",
        Some("ogg" | "oga" | "opus") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("pdf") => "application/pdf",
        Some("txt" | "md") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub fn parse_range(header_val: &str, size: u64) -> Option<(u64, u64)> {
    let trimmed = header_val.trim();
    let rest = if trimmed.len() >= 6 && trimmed[..6].eq_ignore_ascii_case("bytes=") {
        &trimmed[6..]
    } else {
        return None;
    };
    let spec = rest.split(',').next()?.trim();
    let (s1, s2) = spec.split_once('-')?;
    let s1 = s1.trim();
    let s2 = s2.trim();
    if s1.is_empty() && s2.is_empty() {
        return None;
    }
    if size == 0 {
        return None;
    }

    let (start, end) = if s1.is_empty() {
        let suffix: u64 = s2.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        (size.saturating_sub(suffix), size - 1)
    } else if s2.is_empty() {
        let s: u64 = s1.parse().ok()?;
        (s, size - 1)
    } else {
        let s: u64 = s1.parse().ok()?;
        let e: u64 = s2.parse().ok()?;
        (s, e.min(size - 1))
    };

    if start > end || start >= size {
        return None;
    }
    // Tauri protocol responses are buffered whole, so no range may ask for more than 8 MiB;
    // a 206 may carry less than requested, and Content-Range tells the player what it got.
    Some((start, end.min(start.saturating_add(MAX_OPEN_RANGE_BYTES - 1))))
}

fn cors_builder(status: StatusCode) -> tauri::http::response::Builder {
    Response::builder()
        .status(status)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, ALLOWED_ORIGIN)
        .header(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            "X-Mdv-Mtime, X-Mdv-Size, X-Mdv-Hash, Content-Range, Accept-Ranges",
        )
        .header(header::CACHE_CONTROL, "no-store")
}

fn json_error(status: StatusCode, body: serde_json::Value) -> Response<Vec<u8>> {
    let bytes = serde_json::to_vec(&body).unwrap_or_else(|_| b"{\"ok\":false}".to_vec());
    cors_builder(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CONTENT_LENGTH, bytes.len().to_string())
        .body(bytes)
        .unwrap()
}

fn simple_text(status: StatusCode, msg: &str) -> Response<Vec<u8>> {
    let bytes = msg.as_bytes().to_vec();
    cors_builder(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CONTENT_LENGTH, bytes.len().to_string())
        .body(bytes)
        .unwrap()
}

pub fn handle_request(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let method = request.method();
    if method == Method::OPTIONS {
        return cors_builder(StatusCode::NO_CONTENT)
            .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, OPTIONS")
            .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "Range, Cache-Control")
            .body(Vec::new())
            .unwrap();
    }
    if method != Method::GET && method != Method::HEAD {
        return simple_text(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed");
    }

    let raw_path = request.uri().path();
    let is_head = method == Method::HEAD;

    if let Some(file_path) = decode_local_route("/@read", raw_path) {
        return serve_read(&file_path, is_head);
    }
    if let Some(file_path) = decode_local_route("/@file", raw_path) {
        let range_header = request
            .headers()
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok());
        return serve_file(&file_path, range_header, is_head);
    }

    simple_text(StatusCode::NOT_FOUND, "Not Found")
}

fn serve_read(file_path: &str, is_head: bool) -> Response<Vec<u8>> {
    let meta = match fs::metadata(file_path) {
        Ok(m) => m,
        Err(e) => {
            let code = map_io_code(&e);
            let status = match code {
                "ENOENT" => StatusCode::NOT_FOUND,
                "EACCES" => StatusCode::FORBIDDEN,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            return json_error(status, json!({ "ok": false, "code": code, "message": e.to_string() }));
        }
    };
    if meta.is_dir() {
        return json_error(StatusCode::BAD_REQUEST, json!({ "ok": false, "code": "EISDIR" }));
    }
    let size = meta.len();
    if size > MAX_READ_BYTES {
        return json_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            json!({ "ok": false, "code": "ETOOBIG", "size": size }),
        );
    }
    let data = match fs::read(file_path) {
        Ok(b) => b,
        Err(e) => {
            let code = map_io_code(&e);
            let status = match code {
                "ENOENT" => StatusCode::NOT_FOUND,
                "EACCES" => StatusCode::FORBIDDEN,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            return json_error(status, json!({ "ok": false, "code": code, "message": e.to_string() }));
        }
    };
    let hash = sha256_hex(&data);
    let mt = mtime_ms(&meta);
    let len = data.len();

    cors_builder(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_LENGTH, len.to_string())
        .header("X-Mdv-Mtime", mt.to_string())
        .header("X-Mdv-Size", len.to_string())
        .header("X-Mdv-Hash", hash)
        .body(if is_head { Vec::new() } else { data })
        .unwrap()
}

fn serve_file(file_path: &str, range_header: Option<&str>, is_head: bool) -> Response<Vec<u8>> {
    let meta = match fs::metadata(file_path) {
        Ok(m) if m.is_file() => m,
        _ => return simple_text(StatusCode::NOT_FOUND, "Not Found"),
    };

    let size = meta.len();
    let mime = mime_of(file_path);

    let (status, start, end) = if let Some(rh) = range_header {
        if let Some((s, e)) = parse_range(rh, size) {
            (StatusCode::PARTIAL_CONTENT, s, e)
        } else {
            return cors_builder(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_TYPE, mime)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CONTENT_RANGE, format!("bytes */{}", size))
                .header(header::CONTENT_LENGTH, "0")
                .body(Vec::new())
                .unwrap();
        }
    } else if size > MAX_OPEN_RANGE_BYTES && (mime.starts_with("video/") || mime.starts_with("audio/")) {
        // Large media without explicit Range: serve initial 8 MiB chunk with 206 so player immediately seeks via Range.
        (StatusCode::PARTIAL_CONTENT, 0, MAX_OPEN_RANGE_BYTES - 1)
    } else {
        (StatusCode::OK, 0, size.saturating_sub(1))
    };

    let length = if size == 0 { 0 } else { end - start + 1 };
    let mut builder = cors_builder(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, length.to_string());

    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(
            header::CONTENT_RANGE,
            format!("bytes {}-{}/{}", start, end, size),
        );
    }

    if is_head || length == 0 {
        return builder.body(Vec::new()).unwrap();
    }

    let mut file = match File::open(file_path) {
        Ok(f) => f,
        Err(_) => return simple_text(StatusCode::NOT_FOUND, "Not Found"),
    };
    if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        return simple_text(StatusCode::INTERNAL_SERVER_ERROR, "Seek failed");
    }

    let mut buf = vec![0u8; length as usize];
    let mut read_total = 0usize;
    while read_total < buf.len() {
        match file.read(&mut buf[read_total..]) {
            Ok(0) => break,
            Ok(n) => read_total += n,
            Err(_) => return simple_text(StatusCode::INTERNAL_SERVER_ERROR, "Read failed"),
        }
    }
    buf.truncate(read_total);
    builder.body(buf).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_ranges_and_caps_open_range() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-2000", 1000), Some((500, 999)));
        assert_eq!(parse_range("bytes=-200", 1000), Some((800, 999)));
        assert_eq!(parse_range("bytes=0-", 1000), Some((0, 999)));
        // Open range on a 2 GB file is capped at 8 MiB
        let big = 2u64 * 1024 * 1024 * 1024;
        assert_eq!(parse_range("bytes=0-", big), Some((0, MAX_OPEN_RANGE_BYTES - 1)));
        assert_eq!(
            parse_range("bytes=1000-", big),
            Some((1000, 1000 + MAX_OPEN_RANGE_BYTES - 1))
        );
        // Closed and suffix ranges are capped the same way.
        assert_eq!(parse_range("bytes=0-2000000000", big), Some((0, MAX_OPEN_RANGE_BYTES - 1)));
        assert_eq!(parse_range("bytes=-2000000000", big), Some((big - 2000000000, big - 2000000000 + MAX_OPEN_RANGE_BYTES - 1)));
        assert_eq!(parse_range("bytes=1000-1005", 1000), None);
        assert_eq!(parse_range("bytes=0-0", 0), None);
    }
}
