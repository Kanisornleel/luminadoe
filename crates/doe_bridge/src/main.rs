use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use doe_bridge::api::dispatch_command;
use doe_bridge::serialize::err_envelope;

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 20 * 1024 * 1024; // 20 MB
const IO_TIMEOUT_SECS: u64 = 30;

struct ServerConfig {
    host: String,
    port: u16,
    ui_dir: PathBuf,
}

fn parse_args() -> Result<ServerConfig, String> {
    let mut host = "127.0.0.1".to_string();
    let mut port: u16 = 18420;
    let mut ui_dir = PathBuf::from("./ui");

    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "-h" || arg == "--help" {
            println!(
                "LuminaDOE pure-Rust local HTTP/1.1 bridge\n\
                 Usage: doe_bridge [--host 127.0.0.1] [--port 18420] [--ui-dir ./ui]"
            );
            std::process::exit(0);
        } else if let Some(val) = arg.strip_prefix("--host=") {
            host = val.to_string();
        } else if arg == "--host" {
            i += 1;
            host = args
                .get(i)
                .ok_or_else(|| "Missing value for --host".to_string())?
                .clone();
        } else if let Some(val) = arg.strip_prefix("--port=") {
            port = val
                .parse::<u16>()
                .map_err(|_| format!("Invalid port '{}'", val))?;
        } else if arg == "--port" {
            i += 1;
            let raw = args
                .get(i)
                .ok_or_else(|| "Missing value for --port".to_string())?;
            port = raw
                .parse::<u16>()
                .map_err(|_| format!("Invalid port '{}'", raw))?;
        } else if let Some(val) = arg.strip_prefix("--ui-dir=") {
            ui_dir = PathBuf::from(val);
        } else if arg == "--ui-dir" {
            i += 1;
            ui_dir = PathBuf::from(
                args.get(i)
                    .ok_or_else(|| "Missing value for --ui-dir".to_string())?,
            );
        } else {
            return Err(format!("Unknown argument '{}'", arg));
        }
        i += 1;
    }

    Ok(ServerConfig { host, port, ui_dir })
}

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error: {}", e);
            std::process::exit(2);
        }
    };

    let bind_addr = format!("{}:{}", cfg.host, cfg.port);
    let listener = match TcpListener::bind(&bind_addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Failed to bind {}: {}", bind_addr, e);
            std::process::exit(1);
        }
    };

    let actual_port = listener
        .local_addr()
        .map(|a| a.port())
        .unwrap_or(cfg.port);
    println!("LuminaDOE bridge listening on http://{}:{}", cfg.host, actual_port);
    let _ = io::stdout().flush();

    let ui_dir = Arc::new(cfg.ui_dir);

    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let ui_root = Arc::clone(&ui_dir);
                thread::spawn(move || {
                    handle_connection(stream, &ui_root);
                });
            }
            Err(e) => {
                eprintln!("Accept error: {}", e);
            }
        }
    }
}

struct HttpRequest {
    method: String,
    path: String,
    body: Vec<u8>,
}

enum ParseError {
    EmptyConnection,
    BadRequest(String),
    PayloadTooLarge,
    Io(#[allow(dead_code)] io::Error),
}

fn handle_connection(mut stream: TcpStream, ui_dir: &Path) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(IO_TIMEOUT_SECS)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(IO_TIMEOUT_SECS)));

    let req = match read_http_request(&mut stream) {
        Ok(r) => r,
        Err(ParseError::EmptyConnection) => return,
        Err(ParseError::PayloadTooLarge) => {
            let body = err_envelope("Request body exceeds 20 MB limit");
            let _ = write_response(
                &mut stream,
                413,
                "Payload Too Large",
                "application/json; charset=utf-8",
                body.as_bytes(),
                true,
                true,
            );
            return;
        }
        Err(ParseError::BadRequest(msg)) => {
            let body = err_envelope(&msg);
            let _ = write_response(
                &mut stream,
                400,
                "Bad Request",
                "application/json; charset=utf-8",
                body.as_bytes(),
                true,
                true,
            );
            return;
        }
        Err(ParseError::Io(_)) => return,
    };

    route_request(&mut stream, &req, ui_dir);
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn read_http_request(stream: &mut TcpStream) -> Result<HttpRequest, ParseError> {
    let mut buf: Vec<u8> = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];

    // 1. Read until `\r\n\r\n` header delimiter
    let header_end = loop {
        if let Some(pos) = find_subsequence(&buf, b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(ParseError::BadRequest(
                "HTTP header section exceeds 64 KB limit".into(),
            ));
        }
        match stream.read(&mut chunk) {
            Ok(0) => {
                if buf.is_empty() {
                    return Err(ParseError::EmptyConnection);
                }
                return Err(ParseError::BadRequest("Incomplete HTTP request".into()));
            }
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) => return Err(ParseError::Io(e)),
        }
    };

    let header_text = std::str::from_utf8(&buf[..header_end])
        .map_err(|_| ParseError::BadRequest("Invalid UTF-8 in HTTP headers".into()))?;
    let mut lines = header_text.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| ParseError::BadRequest("Missing HTTP request line".into()))?;

    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| ParseError::BadRequest("Missing HTTP method".into()))?
        .to_ascii_uppercase();
    let raw_target = parts
        .next()
        .ok_or_else(|| ParseError::BadRequest("Missing HTTP target".into()))?;
    let _version = parts
        .next()
        .ok_or_else(|| ParseError::BadRequest("Missing HTTP version".into()))?;

    let path = raw_target.split('?').next().unwrap_or("/").to_string();

    let mut headers: HashMap<String, String> = HashMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            headers
                .entry(key)
                .and_modify(|existing| {
                    existing.push_str(", ");
                    existing.push_str(&val);
                })
                .or_insert(val);
        }
    }

    // Support `Expect: 100-continue` for clients posting large payloads
    if headers
        .get("expect")
        .map(|v| v.to_ascii_lowercase().contains("100-continue"))
        .unwrap_or(false)
    {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        let _ = stream.flush();
    }

    let mut leftover = buf[header_end + 4..].to_vec();

    let is_chunked = headers
        .get("transfer-encoding")
        .map(|v| v.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false);

    let body = if is_chunked {
        read_chunked_body(stream, leftover)?
    } else if let Some(cl_raw) = headers.get("content-length") {
        let cl = cl_raw
            .trim()
            .parse::<usize>()
            .map_err(|_| ParseError::BadRequest("Invalid Content-Length header".into()))?;
        if cl > MAX_BODY_BYTES {
            return Err(ParseError::PayloadTooLarge);
        }
        if leftover.len() > cl {
            leftover.truncate(cl);
        } else {
            leftover.reserve(cl - leftover.len());
            while leftover.len() < cl {
                let remaining = cl - leftover.len();
                let to_read = remaining.min(chunk.len());
                match stream.read(&mut chunk[..to_read]) {
                    Ok(0) => {
                        return Err(ParseError::BadRequest(
                            "Unexpected EOF while reading request body".into(),
                        ));
                    }
                    Ok(n) => leftover.extend_from_slice(&chunk[..n]),
                    Err(e) => return Err(ParseError::Io(e)),
                }
            }
        }
        leftover
    } else {
        Vec::new()
    };

    Ok(HttpRequest { method, path, body })
}

fn read_chunked_body(stream: &mut TcpStream, mut pending: Vec<u8>) -> Result<Vec<u8>, ParseError> {
    let mut decoded = Vec::new();
    let mut tmp = [0u8; 4096];

    let read_more = |stream: &mut TcpStream, pending: &mut Vec<u8>, tmp: &mut [u8; 4096]| -> Result<(), ParseError> {
        match stream.read(tmp) {
            Ok(0) => Err(ParseError::BadRequest(
                "Unexpected EOF in chunked request body".into(),
            )),
            Ok(n) => {
                pending.extend_from_slice(&tmp[..n]);
                Ok(())
            }
            Err(e) => Err(ParseError::Io(e)),
        }
    };

    loop {
        // Find chunk size line ending in `\r\n`
        let line_end = loop {
            if let Some(pos) = find_subsequence(&pending, b"\r\n") {
                break pos;
            }
            if pending.len() > 8192 {
                return Err(ParseError::BadRequest("Chunk header line too long".into()));
            }
            read_more(stream, &mut pending, &mut tmp)?;
        };

        let size_line = std::str::from_utf8(&pending[..line_end])
            .map_err(|_| ParseError::BadRequest("Invalid UTF-8 in chunk size".into()))?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| ParseError::BadRequest("Invalid hex chunk size".into()))?;

        // Drop chunk header line + `\r\n`
        pending.drain(..line_end + 2);

        if chunk_size == 0 {
            break;
        }
        if decoded.len().saturating_add(chunk_size) > MAX_BODY_BYTES {
            return Err(ParseError::PayloadTooLarge);
        }

        // Ensure chunk payload + trailing `\r\n` are buffered
        let needed = chunk_size + 2;
        while pending.len() < needed {
            read_more(stream, &mut pending, &mut tmp)?;
        }

        decoded.extend_from_slice(&pending[..chunk_size]);
        if &pending[chunk_size..needed] != b"\r\n" {
            return Err(ParseError::BadRequest(
                "Malformed chunk terminator (expected CRLF)".into(),
            ));
        }
        pending.drain(..needed);
    }

    Ok(decoded)
}

fn route_request(stream: &mut TcpStream, req: &HttpRequest, ui_dir: &Path) {
    // 1. CORS preflight
    if req.method == "OPTIONS" {
        let _ = write_response(stream, 204, "No Content", "text/plain; charset=utf-8", b"", true, false);
        return;
    }

    // 2. API endpoints: `/api/<cmd>`
    if let Some(rest) = req.path.strip_prefix("/api/") {
        let cmd = rest.trim_end_matches('/');
        if cmd.is_empty() || cmd.contains('/') {
            let body = err_envelope("Invalid API endpoint path");
            let _ = write_response(
                stream,
                404,
                "Not Found",
                "application/json; charset=utf-8",
                body.as_bytes(),
                true,
                true,
            );
            return;
        }

        if req.method == "GET" && cmd == "health" {
            let resp = dispatch_command("health", "{}");
            let _ = write_response(
                stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                resp.as_bytes(),
                true,
                true,
            );
            return;
        }

        if req.method != "POST" {
            let body = err_envelope("API commands require HTTP POST");
            let _ = write_response(
                stream,
                405,
                "Method Not Allowed",
                "application/json; charset=utf-8",
                body.as_bytes(),
                true,
                true,
            );
            return;
        }

        let body_str = match std::str::from_utf8(&req.body) {
            Ok(s) => s,
            Err(_) => {
                let body = err_envelope("API request body must be valid UTF-8 JSON");
                let _ = write_response(
                    stream,
                    400,
                    "Bad Request",
                    "application/json; charset=utf-8",
                    body.as_bytes(),
                    true,
                    true,
                );
                return;
            }
        };

        let resp_json = dispatch_command(cmd, body_str);
        let _ = write_response(
            stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            resp_json.as_bytes(),
            true,
            true,
        );
        return;
    }

    // 3. Static files from `--ui-dir`
    if req.method != "GET" && req.method != "HEAD" {
        let _ = write_response(
            stream,
            405,
            "Method Not Allowed",
            "text/plain; charset=utf-8",
            b"Method Not Allowed",
            false,
            true,
        );
        return;
    }

    let send_body = req.method == "GET";
    serve_static_file(stream, &req.path, ui_dir, send_body);
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let h1 = (bytes[i + 1] as char).to_digit(16)?;
            let h2 = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((h1 << 4) | h2) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Resolve a request URL path safely within `ui_dir`, rejecting traversal (`..`),
/// backslashes, null bytes, and symlinks escaping `ui_dir`.
fn resolve_safe_static_path(ui_dir: &Path, req_path: &str) -> Result<PathBuf, u16> {
    let decoded = percent_decode(req_path).ok_or(400u16)?;
    if decoded.contains('\0') || decoded.contains('\\') {
        return Err(403);
    }

    let rel_str = decoded.trim_start_matches('/');
    let rel_str = if rel_str.is_empty() {
        "index.html"
    } else {
        rel_str
    };

    let rel_path = Path::new(rel_str);
    let mut clean_rel = PathBuf::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(seg) => clean_rel.push(seg),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return Err(403),
            Component::CurDir => {}
        }
    }

    let canon_root = fs::canonicalize(ui_dir).map_err(|_| 404u16)?;
    let mut candidate = canon_root.join(&clean_rel);
    if candidate.is_dir() {
        candidate = candidate.join("index.html");
    }
    let canon_target = fs::canonicalize(&candidate).map_err(|_| 404u16)?;
    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return Err(403);
    }
    Ok(canon_target)
}

fn mime_type_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("ico") => "image/x-icon",
        Some("json") => "application/json; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("wasm") => "application/wasm",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn serve_static_file(stream: &mut TcpStream, req_path: &str, ui_dir: &Path, send_body: bool) {
    match resolve_safe_static_path(ui_dir, req_path) {
        Ok(file_path) => match fs::read(&file_path) {
            Ok(bytes) => {
                let mime = mime_type_for_path(&file_path);
                let _ = write_response(stream, 200, "OK", mime, &bytes, false, send_body);
            }
            Err(_) => {
                let _ = write_response(
                    stream,
                    500,
                    "Internal Server Error",
                    "text/plain; charset=utf-8",
                    b"Failed to read static file",
                    false,
                    send_body,
                );
            }
        },
        Err(403) => {
            let _ = write_response(
                stream,
                403,
                "Forbidden",
                "text/plain; charset=utf-8",
                b"Forbidden",
                false,
                send_body,
            );
        }
        Err(400) => {
            let _ = write_response(
                stream,
                400,
                "Bad Request",
                "text/plain; charset=utf-8",
                b"Bad Request",
                false,
                send_body,
            );
        }
        Err(_) => {
            let _ = write_response(
                stream,
                404,
                "Not Found",
                "text/plain; charset=utf-8",
                b"Not Found",
                false,
                send_body,
            );
        }
    }
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
    is_api: bool,
    send_body: bool,
) -> io::Result<()> {
    let mut header = format!(
        "HTTP/1.1 {} {}\r\n\
         Content-Type: {}\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n",
        status,
        reason,
        content_type,
        body.len()
    );
    if is_api {
        header.push_str(
            "Access-Control-Allow-Origin: *\r\n\
             Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
             Access-Control-Allow-Headers: Content-Type, Accept\r\n\
             Access-Control-Max-Age: 86400\r\n\
             Cache-Control: no-store\r\n",
        );
    } else {
        header.push_str("Cache-Control: no-cache\r\n");
    }
    header.push_str("\r\n");

    stream.write_all(header.as_bytes())?;
    if send_body && !body.is_empty() {
        stream.write_all(body)?;
    }
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;

    fn send_raw_http(port: u16, raw_req: &[u8]) -> String {
        let mut client = TcpStream::connect(format!("127.0.0.1:{}", port)).unwrap();
        client.write_all(raw_req).unwrap();
        let mut resp = String::new();
        client.read_to_string(&mut resp).unwrap();
        resp
    }

    #[test]
    fn mime_and_path_traversal_checks() {
        assert_eq!(
            mime_type_for_path(Path::new("app.mjs")),
            "application/javascript; charset=utf-8"
        );
        assert_eq!(mime_type_for_path(Path::new("style.css")), "text/css; charset=utf-8");
        assert_eq!(mime_type_for_path(Path::new("font.woff2")), "font/woff2");
        assert_eq!(mime_type_for_path(Path::new("icon.svg")), "image/svg+xml");

        let tmp = env::temp_dir().join(format!("luminadoe_bridge_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp);
        fs::write(tmp.join("index.html"), "<h1>LuminaDOE</h1>").unwrap();

        assert!(resolve_safe_static_path(&tmp, "/").is_ok());
        assert_eq!(resolve_safe_static_path(&tmp, "/../etc/passwd"), Err(403));
        assert_eq!(resolve_safe_static_path(&tmp, "/%2e%2e/Cargo.toml"), Err(403));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn http_server_post_options_chunked_and_static() {
        let tmp = env::temp_dir().join(format!("luminadoe_srv_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp);
        fs::write(tmp.join("index.html"), "<!doctype html><title>LuminaDOE</title>").unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let ui_dir = Arc::new(tmp.clone());

        // Handle 5 test requests on a background thread
        let handle = thread::spawn(move || {
            for _ in 0..5 {
                if let Ok((stream, _)) = listener.accept() {
                    handle_connection(stream, &ui_dir);
                }
            }
        });

        // 1. OPTIONS CORS preflight
        let r1 = send_raw_http(
            port,
            b"OPTIONS /api/health HTTP/1.1\r\nHost: localhost\r\n\r\n",
        );
        assert!(r1.starts_with("HTTP/1.1 204 No Content"));
        assert!(r1.contains("Access-Control-Allow-Origin: *"));

        // 2. POST /api/health with lowercase content-length
        let body = b"{}";
        let req2 = format!(
            "POST /api/health HTTP/1.1\r\nHost: localhost\r\ncontent-length: {}\r\n\r\n{}",
            body.len(),
            "{}"
        );
        let r2 = send_raw_http(port, req2.as_bytes());
        assert!(r2.starts_with("HTTP/1.1 200 OK"));
        assert!(r2.contains("\"ok\":true"));
        assert!(r2.contains("\"mode\":\"bridge\""));

        // 3. Chunked POST /api/load_sample
        let payload = "{\"sample_id\":\"one_way_etch_rate\"}";
        let req3 = format!(
            "POST /api/load_sample HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            payload.len(),
            payload
        );
        let r3 = send_raw_http(port, req3.as_bytes());
        assert!(r3.starts_with("HTTP/1.1 200 OK"));
        assert!(r3.contains("Plasma Etch Rate"));

        // 4. Static index.html
        let r4 = send_raw_http(port, b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(r4.starts_with("HTTP/1.1 200 OK"));
        assert!(r4.contains("text/html; charset=utf-8"));
        assert!(r4.contains("<title>LuminaDOE</title>"));

        // 5. Path traversal blocked
        let r5 = send_raw_http(port, b"GET /../etc/passwd HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(r5.starts_with("HTTP/1.1 403 Forbidden"));

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }
}
