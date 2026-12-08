//! A small HTTP/1.1 server on std: keep-alive, a worker pool, bounded
//! request sizes, form and multipart parsing, cookies, and hardened responses.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::util::{format_http_date, now, url_decode};

pub const MAX_HEADER_BYTES: usize = 16 * 1024;
pub const MAX_FORM_BYTES: usize = 1024 * 1024;
pub const MAX_UPLOAD_BYTES: usize = 9 * 1024 * 1024;
const HEADER_DEADLINE: Duration = Duration::from_secs(10);
const BODY_DEADLINE: Duration = Duration::from_secs(120);
const KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_CONN_LIFETIME: Duration = Duration::from_secs(120);
const MAX_REQUESTS_PER_CONN: usize = 100;

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub version: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub peer: SocketAddr,
}

#[derive(Default)]
pub struct FormData {
    pub fields: HashMap<String, String>,
    pub files: Vec<UploadedFile>,
}

pub struct UploadedFile {
    pub field: String,
    pub filename: String,
    pub data: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn cookie(&self, name: &str) -> Option<String> {
        for (_, raw) in self.headers.iter().filter(|(k, _)| k == "cookie") {
            for pair in raw.split(';') {
                let pair = pair.trim();
                if let Some((k, v)) = pair.split_once('=') {
                    if k == name {
                        return Some(v.to_string());
                    }
                }
            }
        }
        None
    }

    pub fn param(&self, name: &str) -> Option<&str> {
        self.query.get(name).map(|s| s.as_str())
    }

    pub fn host(&self) -> String {
        let raw = self.header("host").unwrap_or("127.0.0.1:8080");
        // Host goes into RSS links and redirects: keep it to a hostname[:port].
        let clean: String = raw
            .chars()
            .filter(|c| {
                c.is_ascii_alphanumeric()
                    || *c == '.'
                    || *c == '-'
                    || *c == ':'
                    || *c == '['
                    || *c == ']'
            })
            .take(120)
            .collect();
        if clean.is_empty() {
            "127.0.0.1:8080".to_string()
        } else {
            clean
        }
    }

    pub fn scheme(&self) -> &'static str {
        match self.header("x-forwarded-proto") {
            Some(p) if p.eq_ignore_ascii_case("https") => "https",
            _ => "http",
        }
    }

    pub fn base_url(&self) -> String {
        format!("{}://{}", self.scheme(), self.host())
    }

    pub fn is_secure(&self) -> bool {
        self.scheme() == "https"
    }

    pub fn form(&self) -> FormData {
        let ct = self.header("content-type").unwrap_or("").to_string();
        let mut form = FormData::default();
        if ct.starts_with("application/x-www-form-urlencoded") {
            let body = String::from_utf8_lossy(&self.body);
            for pair in body.split('&') {
                if pair.is_empty() {
                    continue;
                }
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                form.fields.insert(url_decode(k, true), url_decode(v, true));
            }
            // repeated keys: keep the last, matching the map's contract
        } else if ct.starts_with("multipart/form-data") {
            let boundary = ct
                .split(';')
                .skip(1)
                .find_map(|p| p.trim().strip_prefix("boundary="))
                .map(|b| b.trim_matches('"').to_string());
            if let Some(boundary) = boundary {
                parse_multipart(&self.body, &boundary, &mut form);
            }
        }
        form
    }
}

pub enum Body {
    Empty,
    Bytes(Vec<u8>),
    Static(&'static [u8]),
    File(std::fs::File, u64),
}

impl Body {
    pub fn len(&self) -> u64 {
        match self {
            Body::Empty => 0,
            Body::Bytes(b) => b.len() as u64,
            Body::Static(b) => b.len() as u64,
            Body::File(_, len) => *len,
        }
    }
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Body,
}

impl Response {
    pub fn new(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Body::Empty,
        }
    }

    pub fn html(body: String) -> Self {
        Self::from_bytes(200, "text/html; charset=utf-8", body.into_bytes())
    }

    pub fn text(status: u16, body: impl Into<String>) -> Self {
        Self::from_bytes(
            status,
            "text/plain; charset=utf-8",
            body.into().into_bytes(),
        )
    }

    pub fn from_bytes(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        let mut r = Self::new(status);
        r.headers.push(("Content-Type".into(), content_type.into()));
        r.body = Body::Bytes(body);
        r
    }

    pub fn from_static(status: u16, content_type: &str, body: &'static [u8]) -> Self {
        let mut r = Self::new(status);
        r.headers.push(("Content-Type".into(), content_type.into()));
        r.body = Body::Static(body);
        r
    }

    pub fn from_file(status: u16, content_type: &str, file: std::fs::File, len: u64) -> Self {
        let mut r = Self::new(status);
        r.headers.push(("Content-Type".into(), content_type.into()));
        r.body = Body::File(file, len);
        r
    }

    pub fn redirect(location: &str) -> Self {
        let mut r = Self::new(303);
        let clean: String = location.chars().filter(|c| !c.is_control()).collect();
        r.headers.push(("Location".into(), clean));
        r
    }

    pub fn empty(status: u16) -> Self {
        Self::new(status)
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        let name: String = name
            .chars()
            .filter(|c| !c.is_control() && *c != ':')
            .collect();
        let value: String = value.chars().filter(|c| !c.is_control()).collect();
        self.headers.push((name, value));
        self
    }

    pub fn cookie(mut self, cookie: &str) -> Self {
        self.headers.push(("Set-Cookie".into(), cookie.into()));
        self
    }

    pub fn cache(self, value: &str) -> Self {
        self.with_header("Cache-Control", value)
    }
}

pub fn cookie_header(name: &str, value: &str, max_age: Option<i64>, secure: bool) -> String {
    let mut s = format!("{name}={value}; Path=/; HttpOnly; SameSite=Lax");
    if let Some(age) = max_age {
        s.push_str(&format!("; Max-Age={age}"));
    }
    if secure {
        s.push_str("; Secure");
    }
    s
}

pub fn status_text(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Payload Too Large",
        414 => "URI Too Long",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

pub fn error_page(status: u16) -> Response {
    let title = status_text(status);
    let body = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{status} {title}</title></head><body><h1>{status} {title}</h1><p><a href=\"/\">Back to the front page</a></p></body></html>"
    );
    let mut r = Response::html(body);
    r.status = status;
    r
}

fn security_headers(resp: &mut Response) {
    let has = |name: &str| {
        resp.headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case(name))
    };
    let has_nosniff = has("X-Content-Type-Options");
    let has_referrer = has("Referrer-Policy");
    let has_csp = has("Content-Security-Policy");
    let has_frame = has("X-Frame-Options");
    if !has_nosniff {
        resp.headers
            .push(("X-Content-Type-Options".into(), "nosniff".into()));
    }
    if !has_referrer {
        resp.headers
            .push(("Referrer-Policy".into(), "same-origin".into()));
    }
    if !has_csp {
        resp.headers.push((
            "Content-Security-Policy".into(),
            "default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; font-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'; object-src 'none'".into(),
        ));
    }
    if !has_frame {
        resp.headers.push(("X-Frame-Options".into(), "DENY".into()));
    }
}

pub fn serve<F>(addr: &str, handler: F) -> std::io::Result<()>
where
    F: Fn(&mut Request) -> Response + Send + Sync + 'static,
{
    let listener = TcpListener::bind(addr)?;
    let handler = Arc::new(handler);
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .saturating_mul(2)
        .clamp(4, 16);
    let (tx, rx) = mpsc::sync_channel::<TcpStream>(128);
    let rx = Arc::new(Mutex::new(rx));

    for _ in 0..workers {
        let rx = Arc::clone(&rx);
        let handler = Arc::clone(&handler);
        thread::Builder::new()
            .name("inkrun-http".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                loop {
                    let stream = {
                        let guard = rx.lock().unwrap_or_else(|e| e.into_inner());
                        match guard.recv() {
                            Ok(s) => s,
                            Err(_) => return,
                        }
                    };
                    handle_connection(stream, &*handler);
                }
            })?;
    }

    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                if tx.send(s).is_err() {
                    break;
                }
            }
            Err(_) => continue,
        }
    }
    Ok(())
}

fn handle_connection<F>(mut stream: TcpStream, handler: &F)
where
    F: Fn(&mut Request) -> Response,
{
    let peer = match stream.peer_addr() {
        Ok(p) => p,
        Err(_) => return,
    };
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(KEEP_ALIVE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let mut buf: Vec<u8> = Vec::with_capacity(8 * 1024);
    let conn_started = Instant::now();

    for _ in 0..MAX_REQUESTS_PER_CONN {
        if conn_started.elapsed() > MAX_CONN_LIFETIME {
            break;
        }
        let started = Instant::now();
        let request = match read_request(&mut stream, &mut buf, peer) {
            Ok(Some(r)) => r,
            Ok(None) => break,
            Err(status) => {
                let mut resp = error_page(status);
                security_headers(&mut resp);
                let _ = write_response(&mut stream, &resp, false, false);
                break;
            }
        };
        let is_head = request.method == "HEAD";
        let method = request.method.clone();
        let path = request.path.clone();
        let mut request = request;
        let mut resp = handler(&mut request);
        security_headers(&mut resp);
        if resp.status == 304 {
            resp.body = Body::Empty;
        }
        let keep_alive =
            if resp.headers.iter().any(|(k, v)| {
                k.eq_ignore_ascii_case("connection") && v.eq_ignore_ascii_case("close")
            }) {
                false
            } else {
                request_keep_alive(&request)
            };
        if !write_response(&mut stream, &resp, is_head, keep_alive) {
            break;
        }
        if !path.starts_with("/static/") && !path.starts_with("/media/") {
            let shown: String = path
                .chars()
                .map(|c| if c.is_control() { '?' } else { c })
                .take(200)
                .collect();
            eprintln!(
                "{method} {shown} {} {}ms",
                resp.status,
                started.elapsed().as_millis()
            );
        }
        if !keep_alive {
            break;
        }
    }
}

fn request_keep_alive(req: &Request) -> bool {
    let mut close = false;
    let mut keep = false;
    for (_, v) in req.headers.iter().filter(|(k, _)| k == "connection") {
        for token in v.split(',') {
            let token = token.trim();
            if token.eq_ignore_ascii_case("close") {
                close = true;
            }
            if token.eq_ignore_ascii_case("keep-alive") {
                keep = true;
            }
        }
    }
    if close {
        return false;
    }
    if req.version == "HTTP/1.0" {
        keep
    } else {
        true
    }
}

fn write_response(
    stream: &mut TcpStream,
    resp: &Response,
    head_only: bool,
    keep_alive: bool,
) -> bool {
    let mut out = Vec::with_capacity(512);
    out.extend_from_slice(
        format!("HTTP/1.1 {} {}\r\n", resp.status, status_text(resp.status)).as_bytes(),
    );
    let mut has_date = false;
    let mut has_length = false;
    let mut has_conn = false;
    for (k, v) in &resp.headers {
        if k.eq_ignore_ascii_case("date") {
            has_date = true;
        }
        if k.eq_ignore_ascii_case("content-length") {
            has_length = true;
        }
        if k.eq_ignore_ascii_case("connection") {
            has_conn = true;
        }
        out.extend_from_slice(k.as_bytes());
        out.extend_from_slice(b": ");
        out.extend_from_slice(v.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    if !has_date {
        out.extend_from_slice(format!("Date: {}\r\n", format_http_date(now())).as_bytes());
    }
    if !has_length {
        out.extend_from_slice(format!("Content-Length: {}\r\n", resp.body.len()).as_bytes());
    }
    if !has_conn {
        out.extend_from_slice(if keep_alive {
            b"Connection: keep-alive\r\n" as &[u8]
        } else {
            b"Connection: close\r\n"
        });
    }
    out.extend_from_slice(b"\r\n");
    if stream.write_all(&out).is_err() {
        return false;
    }
    if head_only {
        return true;
    }
    match &resp.body {
        Body::Empty => true,
        Body::Bytes(b) => stream.write_all(b).is_ok(),
        Body::Static(b) => stream.write_all(b).is_ok(),
        Body::File(file, len) => {
            let mut file = file;
            let mut remaining = *len;
            let mut buf = [0u8; 64 * 1024];
            while remaining > 0 {
                let want = remaining.min(buf.len() as u64) as usize;
                match file.read(&mut buf[..want]) {
                    Ok(0) => return false,
                    Ok(n) => {
                        if stream.write_all(&buf[..n]).is_err() {
                            return false;
                        }
                        remaining -= n as u64;
                    }
                    Err(_) => return false,
                }
            }
            true
        }
    }
}

fn read_request(
    stream: &mut TcpStream,
    buf: &mut Vec<u8>,
    peer: SocketAddr,
) -> Result<Option<Request>, u16> {
    let deadline = Instant::now() + HEADER_DEADLINE;
    // read until the header terminator
    let head_end = loop {
        if let Some(pos) = find_bytes(buf, b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(431);
        }
        if Instant::now() > deadline {
            return Err(408);
        }
        let mut chunk = [0u8; 8192];
        match stream.read(&mut chunk) {
            Ok(0) => {
                if buf.is_empty() {
                    return Ok(None);
                }
                return Err(400);
            }
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                if buf.is_empty() {
                    return Ok(None);
                }
                return Err(408);
            }
            Err(_) => return Err(400),
        }
    };

    let head = buf[..head_end].to_vec();
    if head_end > MAX_HEADER_BYTES {
        return Err(431);
    }
    let rest = buf.split_off(head_end);
    *buf = rest;

    let head_str = String::from_utf8_lossy(&head);
    let mut lines = head_str.split("\r\n");
    let request_line = lines.next().ok_or(400u16)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().ok_or(400u16)?.to_string();
    let target = parts.next().ok_or(400u16)?;
    let version = parts.next().ok_or(400u16)?.to_string();
    if parts.next().is_some()
        || !(version == "HTTP/1.1" || version == "HTTP/1.0")
        || target.len() > 8192
    {
        return Err(400);
    }
    if !(method == "GET" || method == "HEAD" || method == "POST") {
        return Err(405);
    }
    let (raw_path, raw_query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };
    if !raw_path.starts_with('/') {
        return Err(400);
    }
    let path = url_decode(raw_path, false);
    if path.contains('\0') {
        return Err(400);
    }
    let mut query = HashMap::new();
    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        query.insert(url_decode(k, true), url_decode(v, true));
    }

    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (k, v) = line.split_once(':').ok_or(400u16)?;
        if k.is_empty() || k.ends_with(' ') || k.ends_with('\t') {
            return Err(400);
        }
        let k = k.to_ascii_lowercase();
        if k.len() > 100 || k.bytes().any(|b| !(0x21..=0x7e).contains(&b)) {
            return Err(400);
        }
        if v.bytes().any(|b| b < 0x20 && b != b'\t') {
            return Err(400);
        }
        headers.push((k, v.trim().to_string()));
        if headers.len() > 100 {
            return Err(431);
        }
    }
    if headers.iter().any(|(k, _)| k == "transfer-encoding") {
        return Err(501);
    }
    let hosts = headers.iter().filter(|(k, _)| k == "host").count();
    if hosts > 1 || (version == "HTTP/1.1" && hosts != 1) {
        return Err(400);
    }
    if let Some((_, host)) = headers.iter().find(|(k, _)| k == "host") {
        if host.is_empty() || host.len() > 255 {
            return Err(400);
        }
    }
    let mut content_length: Option<usize> = None;
    for (_, v) in headers.iter().filter(|(k, _)| k == "content-length") {
        let n = v.parse::<usize>().map_err(|_| 400u16)?;
        if content_length.is_some_and(|old| old != n) {
            return Err(400);
        }
        content_length = Some(n);
    }
    let content_length = content_length.unwrap_or(0);
    // A media upload may be large; every other route gets a small bound.
    let normalized = path.trim_end_matches('/');
    let body_cap = if normalized == "/admin/media" {
        MAX_UPLOAD_BYTES
    } else {
        MAX_FORM_BYTES
    };
    if content_length > body_cap {
        return Err(413);
    }
    if method == "POST" && !headers.iter().any(|(k, _)| k == "content-length") {
        return Err(411);
    }
    if headers
        .iter()
        .any(|(k, v)| k == "expect" && v.eq_ignore_ascii_case("100-continue"))
    {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
    }

    let body_deadline = Instant::now() + BODY_DEADLINE;
    while buf.len() < content_length {
        if Instant::now() > body_deadline {
            return Err(408);
        }
        let mut chunk = [0u8; 8192];
        match stream.read(&mut chunk) {
            Ok(0) => return Err(400),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(_) => return Err(400),
        }
    }
    let body = buf.drain(..content_length).collect();

    Ok(Some(Request {
        method,
        path,
        query,
        version,
        headers,
        body,
        peer,
    }))
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    // Boyer-Moore-Horspool: skip whole runs on a mismatch, so a 70-byte
    // multipart boundary over a multi-megabyte body stays linear-ish.
    let mut skip = [needle.len(); 256];
    for (i, b) in needle[..needle.len() - 1].iter().enumerate() {
        skip[*b as usize] = needle.len() - 1 - i;
    }
    let last = needle[needle.len() - 1];
    let mut i = 0;
    while i + needle.len() <= haystack.len() {
        let candidate = haystack[i + needle.len() - 1];
        if candidate == last && &haystack[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += skip[candidate as usize];
    }
    None
}

fn parse_multipart(body: &[u8], boundary: &str, form: &mut FormData) {
    // RFC 2046 caps the boundary at 70 characters; a longer one is not a
    // boundary, and scanning for it over a large body is the whole cost.
    if boundary.is_empty() || boundary.len() > 70 {
        return;
    }
    let delim = format!("--{boundary}");
    let next_delim = format!("\r\n--{boundary}");
    let Some(first) = find_bytes(body, delim.as_bytes()) else {
        return;
    };
    let mut cursor = first + delim.len();
    let mut parts = 0;
    while parts < 32 {
        if body[cursor..].starts_with(b"--") {
            break;
        }
        if body[cursor..].starts_with(b"\r\n") {
            cursor += 2;
        }
        let Some(head_rel) = find_bytes(&body[cursor..], b"\r\n\r\n") else {
            break;
        };
        let head = String::from_utf8_lossy(&body[cursor..cursor + head_rel]).to_string();
        let data_start = cursor + head_rel + 4;
        // A boundary inside a file is only a boundary when a CRLF precedes it.
        let Some(next_rel) = find_bytes(&body[data_start..], next_delim.as_bytes()) else {
            break;
        };
        let data = &body[data_start..data_start + next_rel];
        parts += 1;
        let mut name = String::new();
        let mut filename = String::new();
        for line in head.split("\r\n") {
            if line
                .to_ascii_lowercase()
                .starts_with("content-disposition:")
            {
                for (k, v) in disposition_params(line) {
                    match k.as_str() {
                        "name" => name = v,
                        "filename" => filename = v,
                        _ => {}
                    }
                }
            }
        }
        if !name.is_empty() {
            if filename.is_empty() {
                form.fields
                    .insert(name, String::from_utf8_lossy(data).into_owned());
            } else {
                form.files.push(UploadedFile {
                    field: name,
                    filename,
                    data: data.to_vec(),
                });
            }
        }
        cursor = data_start + next_rel + 2 + delim.len();
    }
}

fn disposition_params(line: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for part in line.split(';').skip(1) {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        out.push((
            k.trim().to_ascii_lowercase(),
            v.trim().trim_matches('"').to_string(),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(raw: &str, body: &[u8]) -> Request {
        let peer: SocketAddr = "127.0.0.1:1234".parse().unwrap();
        let mut lines = raw.split("\r\n");
        let line = lines.next().unwrap();
        let mut parts = line.split_whitespace();
        let method = parts.next().unwrap().to_string();
        let target = parts.next().unwrap();
        let version = parts.next().unwrap().to_string();
        let (raw_path, raw_query) = target.split_once('?').unwrap_or((target, ""));
        let mut query = HashMap::new();
        for pair in raw_query.split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            query.insert(url_decode(k, true), url_decode(v, true));
        }
        let headers = lines
            .filter(|l| !l.is_empty())
            .map(|l| {
                let (k, v) = l.split_once(':').unwrap();
                (k.trim().to_ascii_lowercase(), v.trim().to_string())
            })
            .collect();
        Request {
            method,
            path: url_decode(raw_path, false),
            query,
            version,
            headers,
            body: body.to_vec(),
            peer,
        }
    }

    #[test]
    fn urlencoded_forms_parse() {
        let r = req(
            "POST /x HTTP/1.1\r\nHost: a\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 9\r\n\r\n",
            b"a=1&b=hi",
        );
        let f = r.form();
        assert_eq!(f.fields.get("a").map(String::as_str), Some("1"));
        assert_eq!(f.fields.get("b").map(String::as_str), Some("hi"));
    }

    #[test]
    fn multipart_forms_parse() {
        let body = b"--X\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nHello\r\n--X\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.txt\"\r\nContent-Type: text/plain\r\n\r\nfile bytes\r\n--X--\r\n";
        let r = req(
            "POST /x HTTP/1.1\r\nHost: a\r\nContent-Type: multipart/form-data; boundary=X\r\nContent-Length: 10\r\n\r\n",
            body,
        );
        let f = r.form();
        assert_eq!(f.fields.get("title").map(String::as_str), Some("Hello"));
        assert_eq!(f.files.len(), 1);
        assert_eq!(f.files[0].filename, "a.txt");
        assert_eq!(f.files[0].data, b"file bytes");
    }

    #[test]
    fn multipart_edges_do_not_panic() {
        let head = "POST /x HTTP/1.1\r\nHost: a\r\nContent-Type: multipart/form-data; boundary=X\r\nContent-Length: 10\r\n\r\n";
        // an empty part: the data starts exactly on the closing boundary
        let r = req(
            head,
            b"--X\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n--X--\r\n",
        );
        let _ = r.form();
        // a boundary-looking run inside the data is data
        let r = req(
            head,
            b"--X\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.bin\"\r\n\r\nabc--Xdef\r\n--X--\r\n",
        );
        let f = r.form();
        assert_eq!(f.files.len(), 1);
        assert_eq!(f.files[0].data, b"abc--Xdef");
        // unquoted disposition parameters are accepted
        let r = req(
            head,
            b"--X\r\nContent-Disposition: form-data; name=plain\r\n\r\nvalue\r\n--X--\r\n",
        );
        assert_eq!(
            r.form().fields.get("plain").map(String::as_str),
            Some("value")
        );
    }

    #[test]
    fn cookies_parse() {
        let r = req(
            "GET / HTTP/1.1\r\nHost: a\r\nCookie: a=1; session=abc\r\n\r\n",
            b"",
        );
        assert_eq!(r.cookie("session").as_deref(), Some("abc"));
        assert_eq!(r.cookie("nope"), None);
        assert_eq!(r.host(), "a");
    }
}
