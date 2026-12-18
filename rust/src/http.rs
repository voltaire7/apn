// HTTP requests, as lib/std/http.apn's fetch makes them (src/http.ts): a
// data: URL is read here, http:// spoken over a socket (HTTP/1.1, following
// redirects), and https:// handed to the host's curl, since TLS is not in
// Rust's standard library.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub struct Request {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    // Milliseconds; 0 for none.
    pub timeout: u64,
}

pub struct Response {
    pub status: u16,
    pub status_text: String,
    pub url: String,
    // By lowercase name, in the order sent.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

fn interrupted() -> bool {
    crate::engine::INTERRUPTED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn send(request: &Request) -> Result<Response, String> {
    let mut url = request.url.clone();
    let mut method = request.method.clone();
    let mut body = request.body.clone();
    for _ in 0..20 {
        let response = if let Some(rest) = url.strip_prefix("data:") {
            return data_url(&url, rest);
        } else if url.starts_with("http://") {
            plain(&url, &method, &request.headers, body.as_deref(), request.timeout)?
        } else if url.starts_with("https://") {
            return curl(&url, &method, &request.headers, body.as_deref(), request.timeout);
        } else {
            return Err(format!("unsupported URL scheme in '{url}'"));
        };
        // (A redirect is followed, as fetch does: 303, and 301 or 302 after
        // a POST, become a GET without a body.)
        if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            if let Some((_, to)) = response.headers.iter().find(|(k, _)| k == "location") {
                url = resolve(&url, to);
                if response.status == 303 || (matches!(response.status, 301 | 302) && method == "POST") {
                    method = "GET".into();
                    body = None;
                }
                continue;
            }
        }
        return Ok(response);
    }
    Err("too many redirects".into())
}

// A redirect's target, relative to the URL that sent it.
fn resolve(base: &str, to: &str) -> String {
    if to.contains("://") {
        return to.to_string();
    }
    let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
    let host_end = base[scheme_end..].find('/').map(|i| scheme_end + i).unwrap_or(base.len());
    if to.starts_with('/') {
        return format!("{}{}", &base[..host_end], to);
    }
    let dir_end = base.rfind('/').filter(|i| *i >= host_end).map(|i| i + 1).unwrap_or(base.len());
    format!("{}{}{}", &base[..dir_end], if dir_end == base.len() && !base.ends_with('/') { "/" } else { "" }, to)
}

fn data_url(url: &str, rest: &str) -> Result<Response, String> {
    let (meta, data) = rest.split_once(',').ok_or_else(|| "a data: URL needs a comma before its data".to_string())?;
    let base64 = meta.ends_with(";base64");
    let media = meta.trim_end_matches(";base64");
    let media = if media.is_empty() { "text/plain;charset=US-ASCII" } else { media };
    let bytes = if base64 { decode_base64(&percent_decode(data))? } else { percent_decode(data) };
    Ok(Response {
        status: 200,
        status_text: "OK".into(),
        url: url.to_string(),
        headers: vec![("content-type".into(), media.to_string())],
        body: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(x) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn decode_base64(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = vec![];
    let (mut acc, mut bits) = (0u32, 0);
    for &c in bytes {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        let v = value(c).ok_or_else(|| "a data: URL's base64 is not valid".to_string())?;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

fn plain(url: &str, method: &str, headers: &[(String, String)], body: Option<&str>, timeout: u64) -> Result<Response, String> {
    let rest = &url["http://".len()..];
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(i) if rest.as_bytes()[i] == b'/' => (&rest[..i], rest[i..].split('#').next().unwrap_or("/").to_string()),
        Some(i) => (&rest[..i], format!("/{}", rest[i..].split('#').next().unwrap_or(""))),
        None => (rest, "/".to_string()),
    };
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let address = if authority.rsplit(':').next().is_some_and(|p| p.chars().all(|c| c.is_ascii_digit()) && authority.contains(':') && !authority.ends_with(']')) { authority.to_string() } else { format!("{authority}:80") };
    let limit = (timeout > 0).then(|| Duration::from_millis(timeout));
    let addrs: Vec<_> = address.to_socket_addrs().map_err(|e| e.to_string())?.collect();
    let mut stream = None;
    let mut last = String::from("no address");
    for a in addrs {
        let s = match limit {
            Some(t) => TcpStream::connect_timeout(&a, t),
            None => TcpStream::connect(a),
        };
        match s {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = e.to_string(),
        }
    }
    let mut stream = stream.ok_or(last)?;
    stream.set_read_timeout(limit).map_err(|e| e.to_string())?;
    stream.set_write_timeout(limit).map_err(|e| e.to_string())?;
    let mut text = format!("{method} {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n");
    let named = |n: &str| headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(n));
    if !named("user-agent") {
        text.push_str("User-Agent: apn\r\n");
    }
    if !named("accept") {
        text.push_str("Accept: */*\r\n");
    }
    for (k, v) in headers {
        text.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        text.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    text.push_str("\r\n");
    if let Some(b) = body {
        text.push_str(b);
    }
    stream.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    // (Read in short waits, so that Ctrl+C stops a slow answer.)
    let deadline = limit.map(|t| std::time::Instant::now() + t);
    stream.set_read_timeout(Some(Duration::from_millis(50))).map_err(|e| e.to_string())?;
    let mut raw = vec![];
    let mut buffer = [0u8; 65536];
    loop {
        if interrupted() {
            return Err("interrupted".into());
        }
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buffer[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {
                if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                    return Err(format!("timed out after {timeout} ms"));
                }
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("the response has no headers")?;
    let head = String::from_utf8_lossy(&raw[..end]).into_owned();
    let mut rest = raw[end + 4..].to_vec();
    let mut lines = head.split("\r\n");
    let (status, status_text) = status_line(lines.next().unwrap_or(""))?;
    let headers = header_lines(lines);
    if headers.iter().any(|(k, v)| k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked")) {
        rest = unchunk(&rest);
    } else if let Some(n) = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.trim().parse::<usize>().ok()) {
        rest.truncate(n);
    }
    Ok(Response { status, status_text, url: url.to_string(), headers, body: String::from_utf8_lossy(&rest).into_owned() })
}

fn status_line(line: &str) -> Result<(u16, String), String> {
    let mut parts = line.splitn(3, ' ');
    let _version = parts.next();
    let status = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| format!("not an HTTP status line: {line}"))?;
    Ok((status, parts.next().unwrap_or("").to_string()))
}

fn header_lines<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<(String, String)> {
    lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect()
}

fn unchunk(mut b: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    loop {
        let Some(line_end) = b.windows(2).position(|w| w == b"\r\n") else { break };
        let size = String::from_utf8_lossy(&b[..line_end]);
        let Ok(n) = usize::from_str_radix(size.split(';').next().unwrap_or("").trim(), 16) else { break };
        if n == 0 {
            break;
        }
        let start = line_end + 2;
        if start + n > b.len() {
            out.extend_from_slice(&b[start..]);
            break;
        }
        out.extend_from_slice(&b[start..start + n]);
        b = &b[(start + n + 2).min(b.len())..];
    }
    out
}

// https:// through the host's curl, which follows redirects itself: its
// header blocks, one per response, the last the answer's.
fn curl(url: &str, method: &str, headers: &[(String, String)], body: Option<&str>, timeout: u64) -> Result<Response, String> {
    let dir = std::env::temp_dir().join(format!("apn-fetch-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let body_file = dir.join("body");
    let mut command = std::process::Command::new("curl");
    command.args(["-sS", "-L", "-D", "-", "-o"]).arg(&body_file).args(["-w", "\n%{url_effective}", "-X", method]);
    for (k, v) in headers {
        command.arg("-H").arg(format!("{k}: {v}"));
    }
    if body.is_some() {
        command.args(["--data-binary", "@-"]);
    }
    if timeout > 0 {
        command.arg("--max-time").arg(format!("{}", timeout as f64 / 1000.0));
    }
    command.arg("--").arg(url);
    command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = command.spawn().map_err(|_| "HTTPS needs curl on this host (Rust's standard library has no TLS)".to_string())?;
    if let (Some(b), Some(mut input)) = (body, child.stdin.take()) {
        input.write_all(b.as_bytes()).map_err(|e| e.to_string())?;
    }
    // (Waited for in short steps, so that Ctrl+C stops it.)
    loop {
        if interrupted() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_dir_all(&dir);
            return Err("interrupted".into());
        }
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let received = std::fs::read(&body_file).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().trim_start_matches("curl: ").to_string();
        return Err(if message.is_empty() { "the request failed".into() } else { message });
    }
    let out = String::from_utf8_lossy(&output.stdout).into_owned();
    let (blocks, effective) = out.rsplit_once('\n').unwrap_or((&out, url));
    let last = blocks.split("\r\n\r\n").filter(|b| b.trim_start().starts_with("HTTP/")).last().unwrap_or("");
    let mut lines = last.trim_start().split("\r\n");
    let (status, status_text) = status_line(lines.next().unwrap_or(""))?;
    Ok(Response { status, status_text, url: effective.to_string(), headers: header_lines(lines), body: String::from_utf8_lossy(&received).into_owned() })
}
