//! 带外（Out-of-Band）回连捕获。
//!
//! `local`：内置 HTTP 回连捕获服务，生成关联 ID 后把
//! `http://<可达IP>:<端口>/<ID>` 作为 `{{interactsh-url}}` 注入请求。
//! `custom`：接入自建 DNSLog / Interactsh，按 `查询接口?id=<ID>` 轮询。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use chrono::TimeZone;

pub const DEFAULT_OOB_PORT: u16 = 8899;

/// 带外关联 ID 的进程内序号，配合时间戳降低撞号概率。
static OOB_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 生成一个带外关联 ID（小写十六进制，可直接作为子域）。
pub fn new_correlation_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = OOB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as u64;
    let mix = nanos
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(seq.wrapping_mul(0xc2b2_ae3d_27d4_eb4f));
    format!("wv{:012x}", mix & 0xffff_ffff_ffff)
}

#[derive(Clone, Debug, Default)]
pub struct OutOfBandRecord {
    pub correlation_id: String,
    pub timestamp: f64,
    pub method: String,
    pub path: String,
    pub query: String,
    pub client: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl OutOfBandRecord {
    pub fn time_text(&self) -> String {
        chrono::Local
            .timestamp_opt(self.timestamp as i64, 0)
            .single()
            .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default()
    }
    pub fn summary(&self) -> String {
        let target = if self.query.is_empty() {
            self.path.clone()
        } else {
            format!("{}?{}", self.path, self.query)
        };
        format!(
            "{} ← {} {} {}",
            self.time_text(),
            self.method,
            target,
            self.client
        )
    }

    /// 回连请求的细节（请求头 + 体），供结果页展开查看。
    pub fn detail_text(&self) -> String {
        let mut out = Vec::new();
        for (k, v) in &self.headers {
            out.push(format!("  {k}: {v}"));
        }
        if !self.body.trim().is_empty() {
            let body: String = self.body.chars().take(400).collect();
            out.push(format!("  body: {body}"));
        }
        out.join("\n")
    }
}

/// 取本机在主路由上的地址；失败退回 127.0.0.1。
pub fn local_ip() -> String {
    let sock = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(_) => return "127.0.0.1".into(),
    };
    match sock.connect("8.8.8.8:80") {
        Ok(_) => sock
            .local_addr()
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|_| "127.0.0.1".into()),
        Err(_) => "127.0.0.1".into(),
    }
}

pub struct OutOfBandCatcher {
    pub port: u16,
    pub addr: String,
    records: Arc<Mutex<Vec<OutOfBandRecord>>>,
    stop: Arc<AtomicBool>,
    started: bool,
}

impl OutOfBandCatcher {
    pub fn start(port: u16) -> Result<Self, String> {
        let listener = TcpListener::bind(("0.0.0.0", port))
            .map_err(|e| format!("带外捕获服务启动失败：{e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("带外捕获服务启动失败：{e}"))?;
        let records: Arc<Mutex<Vec<OutOfBandRecord>>> = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let recs = records.clone();
        let flag = stop.clone();
        std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        let recs = recs.clone();
                        std::thread::spawn(move || handle_connection(stream, peer.ip().to_string(), recs));
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            port,
            addr: local_ip(),
            records,
            stop,
            started: true,
        })
    }

    /// 注入到 `{{interactsh-url}}` 的主机部分（不带协议），
    /// 模板里通常写成 `http://{{interactsh-url}}/`，拼起来就是回连地址。
    pub fn oob_host(&self) -> String {
        format!("{}:{}/{}", self.addr, self.port, "").trim_end_matches('/').to_string()
    }

    pub fn new_correlation_id(&self) -> String {
        new_correlation_id()
    }

    pub fn hits(&self) -> Vec<OutOfBandRecord> {
        self.records.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

impl Drop for OutOfBandCatcher {
    fn drop(&mut self) {
        // 捕获线程持有 stop 的克隆；对象销毁时置位让线程退出并释放端口
        if self.started {
            self.stop.store(true, Ordering::Relaxed);
        }
    }
}

fn handle_connection(
    mut stream: TcpStream,
    client: String,
    records: Arc<Mutex<Vec<OutOfBandRecord>>>,
) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
    let mut buf = vec![0u8; 8192];
    let n = match stream.read(&mut buf) {
        Ok(n) => n,
        Err(_) => 0,
    };
    let text = String::from_utf8_lossy(&buf[..n]).to_string();
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.clone(), String::new()),
    };
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let correlation_id = path.trim_matches('/').split('/').next().unwrap_or("").to_string();
    let timestamp = chrono::Local::now().timestamp_millis() as f64 / 1000.0;
    if let Ok(mut recs) = records.lock() {
        recs.push(OutOfBandRecord {
            correlation_id,
            timestamp,
            method,
            path,
            query,
            client,
            headers,
            body: String::new(),
        });
    }
    let body = "ok";
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// 自建 DNSLog 服务的一次命中（仅有关联 ID）。
#[derive(Clone, Debug, Default)]
pub struct CustomOobRecord {
    pub correlation_id: String,
    pub timestamp: f64,
    pub raw: String,
}

impl CustomOobRecord {
    pub fn time_text(&self) -> String {
        chrono::Local
            .timestamp_opt(self.timestamp as i64, 0)
            .single()
            .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default()
    }
    pub fn summary(&self) -> String {
        format!("{} 收到回连（自建 DNSLog，ID={}）", self.time_text(), self.correlation_id)
    }
}

pub struct CustomDnslogClient {
    poll_url: String,
}

impl CustomDnslogClient {
    pub fn new(poll_url: &str) -> Self {
        Self {
            poll_url: poll_url.to_string(),
        }
    }

    pub fn build_url(&self, correlation_id: &str) -> String {
        let base = self.poll_url.trim();
        if base.is_empty() {
            return String::new();
        }
        let sep = if base.contains('?') { '&' } else { '?' };
        format!("{base}{sep}id={correlation_id}")
    }

    /// 轮询查询接口，返回是否收到回连。
    pub fn check(&self, correlation_id: &str) -> Option<CustomOobRecord> {
        let url = self.build_url(correlation_id);
        if url.is_empty() {
            return None;
        }
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(5)))
            .build();
        let agent = ureq::Agent::new_with_config(agent);
        let mut resp = agent.get(&url).call().ok()?;
        let body = resp.body_mut().read_to_string().ok()?;
        let trimmed = body.trim();
        if trimmed.is_empty() || trimmed == "[]" || trimmed == "false" || trimmed == "null" {
            return None;
        }
        Some(CustomOobRecord {
            correlation_id: correlation_id.to_string(),
            timestamp: chrono::Local::now().timestamp_millis() as f64 / 1000.0,
            raw: body,
        })
    }
}

