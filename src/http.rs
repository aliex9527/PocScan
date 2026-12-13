//! HTTP 客户端。
//!
//! 基于 ureq（Windows 上走 schannel 做 TLS），提供 POC 扫描需要的控制：
//! 任意方法、原始请求解析、手动跟随跳转、全局请求头、按会话复用 Cookie、
//! 代理。

use std::time::{Duration, Instant};

pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";
const BODY_LIMIT: usize = 4 * 1024 * 1024;
const REDIRECT_CODES: [u16; 5] = [301, 302, 303, 307, 308];

#[derive(Clone, Debug)]
pub struct HttpOptions {
    pub timeout: f64,
    pub follow_redirects: bool,
    pub max_redirects: i64,
    pub verify_ssl: bool,
    pub proxy: String,
    pub global_headers: Vec<(String, String)>,
    pub max_body_size: usize,
}

impl Default for HttpOptions {
    fn default() -> Self {
        Self {
            timeout: 10.0,
            follow_redirects: false,
            max_redirects: 10,
            verify_ssl: false,
            proxy: String::new(),
            global_headers: Vec::new(),
            max_body_size: BODY_LIMIT,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HttpRequestSpec {
    pub url: String,
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct HttpResponse {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub raw: Vec<u8>,
    pub url: String,
    pub elapsed_ms: f64,
    pub error: String,
    pub truncated: bool,
    pub redirect_chain: Vec<String>,
}

impl HttpResponse {
    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
    pub fn raw_text(&self) -> String {
        String::from_utf8_lossy(&self.raw).to_string()
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        let lower = name.to_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| k.to_lowercase() == lower)
            .map(|(_, v)| v.as_str())
    }
    pub fn header_text(&self) -> String {
        self.headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("\r\n")
    }
    pub fn content_type(&self) -> String {
        self.header("Content-Type").unwrap_or("").to_string()
    }
    pub fn content_length(&self) -> usize {
        self.body.len()
    }
    /// 按 part 名取出用于匹配的字节片段。
    pub fn part(&self, name: &str) -> Vec<u8> {
        match name.trim().to_lowercase().as_str() {
            "body" => self.body.clone(),
            "header" | "headers" => self.header_text().into_bytes(),
            "status" => self.status.to_string().into_bytes(),
            "raw" | "all" => self.raw.clone(),
            _ => self.body.clone(),
        }
    }
}

fn split_url(url: &str) -> (String, String, String) {
    // 返回 (scheme, host, path_and_query)
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (s.to_lowercase(), r),
        None => ("http".to_string(), url),
    };
    let (host, path) = match rest.find('/') {
        Some(i) => (rest[..i].to_string(), rest[i..].to_string()),
        None => (rest.to_string(), "/".to_string()),
    };
    (scheme, host, path)
}

/// 解析 Raw 请求文本（请求行 + 头 + 体）。
pub fn parse_raw_request(raw: &str, fallback_host: &str, fallback_scheme: &str) -> Result<HttpRequestSpec, String> {
    let text = raw.replace("\r\n", "\n");
    let mut lines = text.splitn(2, '\n');
    let request_line = lines.next().unwrap_or("").trim();
    if request_line.is_empty() {
        return Err("Raw 请求缺少请求行".into());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_uppercase();
    let target = parts.next().unwrap_or("/").to_string();

    let mut headers: Vec<(String, String)> = Vec::new();
    let rest = lines.next().unwrap_or("");
    let mut body = String::new();
    let mut in_body = false;
    for line in rest.split('\n') {
        if in_body {
            body.push_str(line);
            body.push('\n');
            continue;
        }
        if line.trim().is_empty() {
            in_body = true;
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let body = body.trim_end_matches('\n').to_string();

    let host_header = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("Host"))
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| fallback_host.to_string());

    let url = if target.starts_with("http://") || target.starts_with("https://") {
        target.clone()
    } else {
        let path = if target.starts_with('/') { target.clone() } else { format!("/{target}") };
        format!("{fallback_scheme}://{host_header}{path}")
    };

    Ok(HttpRequestSpec {
        url,
        method,
        path: target,
        headers,
        body: body.into_bytes(),
    })
}

/// 按 URL 拼装请求，叠加全局请求头与 Cookie。
pub fn prepare_request(
    url: &str,
    method: &str,
    headers: &[(String, String)],
    body: &[u8],
    options: &HttpOptions,
    cookies: &str,
) -> HttpRequestSpec {
    let (scheme, host, path) = split_url(url);
    let mut out: Vec<(String, String)> = Vec::new();

    // 先放全局头，再放模板头（模板优先）
    for (k, v) in &options.global_headers {
        out.push((k.clone(), v.clone()));
    }
    for (k, v) in headers {
        if let Some(slot) = out.iter_mut().find(|(ek, _)| ek.eq_ignore_ascii_case(k)) {
            slot.1 = v.clone();
        } else {
            out.push((k.clone(), v.clone()));
        }
    }

    let has = |name: &str, list: &[(String, String)]| {
        list.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
    };
    if !has("User-Agent", &out) {
        out.push(("User-Agent".into(), DEFAULT_USER_AGENT.to_string()));
    }
    if !has("Accept", &out) {
        out.push(("Accept".into(), "*/*".into()));
    }
    if !has("Accept-Encoding", &out) {
        out.push(("Accept-Encoding".into(), "gzip".into()));
    }
    if !cookies.is_empty() && !has("Cookie", &out) {
        out.push(("Cookie".into(), cookies.to_string()));
    }
    if !body.is_empty() && !has("Content-Length", &out) {
        out.push(("Content-Length".into(), body.len().to_string()));
    }
    if !has("Host", &out) {
        out.push(("Host".into(), host.clone()));
    }

    HttpRequestSpec {
        url: format!("{scheme}://{host}{path}"),
        method: method.to_uppercase(),
        path,
        headers: out,
        body: body.to_vec(),
    }
}

pub struct HttpClient {
    agent: ureq::Agent,
    options: HttpOptions,
}

impl HttpClient {
    pub fn new(options: &HttpOptions) -> Self {
        let mut tls = ureq::tls::TlsConfig::builder()
            // 我们用系统 schannel（native-tls），不引入 rustls/aws-lc 这类需要 C 编译的后端
            .provider(ureq::tls::TlsProvider::NativeTls);
        if !options.verify_ssl {
            tls = tls.disable_verification(true);
        }
        let mut builder = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs_f64(options.timeout.max(0.5))))
            .max_redirects(0)
            .http_status_as_error(false)
            .tls_config(tls.build());
        if !options.proxy.trim().is_empty() {
            match ureq::Proxy::new(options.proxy.trim()) {
                Ok(p) => builder = builder.proxy(Some(p)),
                Err(_) => {}
            }
        }
        Self {
            agent: ureq::Agent::new_with_config(builder.build()),
            options: options.clone(),
        }
    }

    fn send_once(&self, spec: &HttpRequestSpec) -> HttpResponse {
        let mut req = ureq::http::Request::builder()
            .method(spec.method.as_str())
            .uri(spec.url.as_str());
        for (k, v) in &spec.headers {
            if k.eq_ignore_ascii_case("Host") || k.eq_ignore_ascii_case("Content-Length") {
                continue;
            }
            req = req.header(k.as_str(), v.as_str());
        }
        let req = match req.body(spec.body.clone()) {
            Ok(r) => r,
            Err(e) => {
                return HttpResponse {
                    url: spec.url.clone(),
                    error: format!("请求构造失败：{e}"),
                    ..Default::default()
                }
            }
        };
        match self.agent.run(req) {
            Ok(mut resp) => {
                let status = resp.status().as_u16();
                let reason = resp.status().canonical_reason().unwrap_or("").to_string();
                let mut headers = Vec::new();
                for (k, v) in resp.headers().iter() {
                    headers.push((k.to_string(), v.to_str().unwrap_or("").to_string()));
                }
                let limit = self.options.max_body_size;
                let body = match resp.body_mut().with_config().limit(limit as u64).read_to_vec() {
                    Ok(b) => b,
                    Err(_) => Vec::new(),
                };
                let mut out = HttpResponse {
                    status,
                    reason,
                    headers,
                    body,
                    url: spec.url.clone(),
                    ..Default::default()
                };
                if out.body.len() >= limit {
                    out.truncated = true;
                }
                out.raw = build_raw_response(&out);
                out
            }
            Err(e) => HttpResponse {
                url: spec.url.clone(),
                error: format!("{e}"),
                ..Default::default()
            },
        }
    }

    pub fn send(&self, spec: &HttpRequestSpec) -> HttpResponse {
        let started = Instant::now();
        let mut current = spec.clone();
        let mut response = self.send_once(&current);
        let mut chain = Vec::new();
        let max = self.options.max_redirects.max(1) as usize;
        let follow = self.options.follow_redirects;
        while follow
            && response.error.is_empty()
            && REDIRECT_CODES.contains(&response.status)
            && chain.len() < max
        {
            let location = match response.header("Location") {
                Some(l) if !l.is_empty() => l.to_string(),
                _ => break,
            };
            let next = if location.starts_with("http://") || location.starts_with("https://") {
                location
            } else {
                join_url(&current.url, &location)
            };
            chain.push(next.clone());
            let method = if response.status == 303 || response.status == 302 || response.status == 301 {
                if current.method.eq_ignore_ascii_case("HEAD") {
                    "HEAD".to_string()
                } else {
                    "GET".to_string()
                }
            } else {
                current.method.clone()
            };
            let body = if method == "GET" { Vec::new() } else { current.body.clone() };
            let (scheme, host, path) = split_url(&next);
            let mut headers = current.headers.clone();
            headers.retain(|(k, _)| !k.eq_ignore_ascii_case("Host"));
            headers.push(("Host".into(), host.clone()));
            current = HttpRequestSpec {
                url: format!("{scheme}://{host}{path}"),
                method,
                path,
                headers,
                body,
            };
            response = self.send_once(&current);
        }
        response.elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        response.redirect_chain = chain;
        response
    }
}

fn join_url(base: &str, location: &str) -> String {
    if location.starts_with('/') {
        let (scheme, host, _) = split_url(base);
        format!("{scheme}://{host}{location}")
    } else {
        let (scheme, host, path) = split_url(base);
        let dir = match path.rfind('/') {
            Some(i) => &path[..=i],
            None => "/",
        };
        format!("{scheme}://{host}{dir}{location}")
    }
}

fn build_raw_response(resp: &HttpResponse) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {} {}\r\n", resp.status, resp.reason);
    for (k, v) in &resp.headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(&resp.body);
    bytes
}

/// 从 Set-Cookie 里拆出 `name=value`。
pub fn cookies_from_response(response: &HttpResponse) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (k, v) in &response.headers {
        if !k.eq_ignore_ascii_case("Set-Cookie") {
            continue;
        }
        // 多个 Set-Cookie 可能被折叠在一行
        for piece in v.split(',') {
            let first = piece.split(';').next().unwrap_or("").trim();
            if let Some((name, value)) = first.split_once('=') {
                let name = name.trim();
                if !name.is_empty() {
                    out.push((name.to_string(), value.trim().to_string()));
                }
            }
        }
    }
    out
}
