//! 扫描调度引擎。
//!
//! 把「目标 × 模板 × 请求 × payload 组合」展开成作业队列，按并发度分给
//! 工作线程；带全局限速、超时与重试；对每条响应跑 matcher / extractor，
//! 命中即产出 `ScanHit`；全程可中断，并通过事件通道推给界面。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::dsl::{self, Context, Value};
use crate::dnslog::OutOfBandCatcher;
use crate::http::{prepare_request, parse_raw_request, HttpOptions, HttpRequestSpec, HttpClient, HttpResponse};
use crate::matchers::{build_response_context, evaluate_matchers, run_extractors};
use crate::model::{PocTemplate, RequestDef};
use chrono::TimeZone;

pub const MAX_JOBS: usize = 200_000;

#[derive(Clone, Debug)]
pub struct ScanOptions {
    pub concurrency: usize,
    /// 同一主机的同时在途请求数上限，0 表示不限
    pub host_concurrency: usize,
    pub rate_limit: usize,
    pub timeout: f64,
    pub retries: usize,
    pub follow_redirects: bool,
    pub max_redirects: i64,
    pub verify_ssl: bool,
    pub proxy: String,
    pub global_headers: Vec<(String, String)>,
    pub cookie_reuse: bool,
    pub expand_scheme: bool,
    pub stop_at_first_match: bool,
    pub oob_enabled: bool,
    pub oob_mode: String,
    pub oob_port: u16,
    pub oob_wait: f64,
    pub oob_base_url: String,
    pub oob_poll_url: String,
    pub max_result_body: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            concurrency: 25,
            host_concurrency: 0,
            rate_limit: 150,
            timeout: 10.0,
            retries: 1,
            follow_redirects: false,
            max_redirects: 10,
            verify_ssl: false,
            proxy: String::new(),
            global_headers: Vec::new(),
            cookie_reuse: true,
            expand_scheme: true,
            stop_at_first_match: false,
            oob_enabled: true,
            oob_mode: "local".into(),
            oob_port: crate::dnslog::DEFAULT_OOB_PORT,
            oob_wait: 3.0,
            oob_base_url: String::new(),
            oob_poll_url: String::new(),
            max_result_body: 262_144,
        }
    }
}

impl ScanOptions {
    pub fn to_http_options(&self) -> HttpOptions {
        HttpOptions {
            timeout: self.timeout,
            follow_redirects: self.follow_redirects,
            max_redirects: self.max_redirects,
            verify_ssl: self.verify_ssl,
            proxy: self.proxy.clone(),
            global_headers: self.global_headers.clone(),
            max_body_size: self.max_result_body.max(4096),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScanHit {
    pub template_id: String,
    pub template_name: String,
    pub severity: String,
    pub tags: String,
    pub target: String,
    pub url: String,
    pub request_index: i64,
    pub matcher_name: String,
    pub detail: String,
    pub status_code: i64,
    pub content_length: i64,
    pub elapsed_ms: f64,
    pub extracted: Vec<(String, Vec<String>)>,
    pub request_raw: String,
    pub response_raw: String,
    pub oob_records: Vec<String>,
    pub timestamp: f64,
}

impl ScanHit {
    pub fn time_text(&self) -> String {
        chrono::Local
            .timestamp_opt(self.timestamp as i64, 0)
            .single()
            .map(|d| d.format("%H:%M:%S").to_string())
            .unwrap_or_default()
    }
    pub fn extracted_text(&self) -> String {
        self.extracted
            .iter()
            .map(|(k, v)| format!("{k} = {}", v.join(", ")))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScanSummary {
    pub total_jobs: usize,
    pub finished_jobs: usize,
    pub request_count: usize,
    pub hit_count: usize,
    pub error_count: usize,
    pub elapsed: f64,
    pub stopped: bool,
    pub errors: Vec<String>,
}

impl ScanSummary {
    pub fn requests_per_second(&self) -> f64 {
        if self.elapsed <= 0.0 {
            0.0
        } else {
            self.request_count as f64 / self.elapsed
        }
    }
}

pub enum ScanEvent {
    Started(usize),
    Progress(usize, usize),
    Hit(Box<ScanHit>),
    Log(String),
    Finished(Box<ScanSummary>),
}

#[derive(Clone, Debug)]
struct Job {
    target: String,
    template: PocTemplate,
    request_index: usize,
    payload: Vec<(String, String)>,
}

/// 单主机并发闸门：同一 host 同时在途的请求不超过 `limit`，`limit = 0` 表示不限。
struct HostLimiter {
    limit: usize,
    counts: Mutex<HashMap<String, usize>>,
    cv: Condvar,
}

struct HostGuard<'a> {
    limiter: &'a HostLimiter,
    host: String,
}

impl HostLimiter {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            counts: Mutex::new(HashMap::new()),
            cv: Condvar::new(),
        }
    }

    fn acquire(&self, host: &str) -> Option<HostGuard<'_>> {
        if self.limit == 0 {
            return None;
        }
        let mut counts = self.counts.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let running = *counts.get(host).unwrap_or(&0);
            if running < self.limit {
                break;
            }
            let (guard, _timeout) = self
                .cv
                .wait_timeout(counts, Duration::from_millis(120))
                .unwrap_or_else(|e| e.into_inner());
            counts = guard;
        }
        *counts.entry(host.to_string()).or_insert(0) += 1;
        Some(HostGuard {
            limiter: self,
            host: host.to_string(),
        })
    }
}

impl Drop for HostGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut counts) = self.limiter.counts.lock() {
            if let Some(slot) = counts.get_mut(&self.host) {
                *slot = slot.saturating_sub(1);
            }
        }
        self.limiter.cv.notify_all();
    }
}

struct RateLimiter {
    interval: Duration,
    next_slot: Mutex<Instant>,
}

impl RateLimiter {
    fn new(rate_per_second: usize) -> Self {
        let interval = if rate_per_second == 0 {
            Duration::from_micros(1)
        } else {
            Duration::from_secs_f64(1.0 / rate_per_second as f64)
        };
        Self {
            interval,
            next_slot: Mutex::new(Instant::now()),
        }
    }

    fn acquire(&self, cancel: &AtomicBool) {
        let wait = {
            let mut slot = match self.next_slot.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let now = Instant::now();
            let start = if *slot > now { *slot } else { now };
            let next = start + self.interval;
            *slot = next;
            next.saturating_duration_since(now)
        };
        if !wait.is_zero() && !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(wait);
        }
    }
}

/// 归一化目标：去重、补协议、去尾部斜杠。
pub fn normalize_targets(raw_targets: &[String], expand_scheme: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for raw in raw_targets {
        for line in raw.split(['\n', ',', ' ']) {
            let item = line.trim();
            if item.is_empty() || item.starts_with('#') {
                continue;
            }
            let candidates: Vec<String> = if item.starts_with("http://") || item.starts_with("https://") {
                vec![item.to_string()]
            } else if expand_scheme {
                vec![format!("https://{item}"), format!("http://{item}")]
            } else {
                vec![format!("http://{item}")]
            };
            for c in candidates {
                let trimmed = c.trim_end_matches('/').to_string();
                if seen.insert(trimmed.clone()) {
                    out.push(trimmed);
                }
            }
        }
    }
    out
}

/// 按 `attack` 类型展开 payload 组合。
pub fn payload_combinations(req: &RequestDef) -> Vec<Vec<(String, String)>> {
    let entries: Vec<(String, Vec<String>)> = req
        .payloads
        .values
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .cloned()
        .collect();
    if entries.is_empty() {
        return vec![Vec::new()];
    }
    match req.attack.trim().to_lowercase().as_str() {
        "clusterbomb" => {
            let mut combos: Vec<Vec<(String, String)>> = vec![Vec::new()];
            for (name, values) in &entries {
                let mut next = Vec::new();
                for base in &combos {
                    for v in values {
                        let mut combo = base.clone();
                        combo.push((name.clone(), v.clone()));
                        next.push(combo);
                    }
                }
                combos = next;
            }
            combos
        }
        "pitchfork" => {
            let longest = entries.iter().map(|(_, v)| v.len()).max().unwrap_or(1);
            let mut out = Vec::new();
            for i in 0..longest {
                let mut combo = Vec::new();
                for (name, values) in &entries {
                    combo.push((name.clone(), values[i % values.len()].clone()));
                }
                out.push(combo);
            }
            out
        }
        _ => {
            // batteringram：所有占位符取同一个值
            let mut out = Vec::new();
            for (_, values) in entries.iter().take(1) {
                for v in values {
                    out.push(
                        entries
                            .iter()
                            .map(|(name, _)| (name.clone(), v.clone()))
                            .collect::<Vec<_>>(),
                    );
                }
            }
            if out.is_empty() {
                out.push(Vec::new());
            }
            out
        }
    }
}

fn build_jobs(targets: &[String], templates: &[PocTemplate]) -> Vec<Job> {
    let mut jobs = Vec::new();
    for target in targets {
        for template in templates {
            for (idx, req) in template.requests.iter().enumerate() {
                for payload in payload_combinations(req) {
                    jobs.push(Job {
                        target: target.clone(),
                        template: template.clone(),
                        request_index: idx,
                        payload,
                    });
                    if jobs.len() >= MAX_JOBS {
                        return jobs;
                    }
                }
            }
        }
    }
    jobs
}

fn base_context(target: &str, template: &PocTemplate) -> Context {
    let mut ctx = Context::new();
    let (scheme, rest) = match target.split_once("://") {
        Some((s, r)) => (s.to_string(), r.to_string()),
        None => ("http".to_string(), target.to_string()),
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (rest[..i].to_string(), rest[i..].to_string()),
        None => (rest.clone(), "/".to_string()),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.to_string()),
        None => (
            hostport.clone(),
            if scheme == "https" { "443".into() } else { "80".into() },
        ),
    };
    ctx.insert_str("Hostname", host.clone());
    ctx.insert_str("Scheme", scheme.clone());
    ctx.insert_str("Host", host.clone());
    ctx.insert_str("Port", port);
    ctx.insert_str("Path", path.clone());
    ctx.insert_str("BaseURL", format!("{scheme}://{hostport}"));
    ctx.insert_str("RootURL", format!("{scheme}://{hostport}"));
    ctx.insert_str("Target", target.to_string());
    ctx.insert_str("target", target.to_string());
    for (k, v) in &template.variables {
        ctx.insert_str(k, dsl::render(v, &ctx));
    }
    ctx
}

fn render_request_text(spec: &HttpRequestSpec) -> String {
    let (_, host, path) = {
        let (scheme, rest) = match spec.url.split_once("://") {
            Some((s, r)) => (s.to_string(), r.to_string()),
            None => ("http".to_string(), spec.url.clone()),
        };
        let (hostport, path) = match rest.find('/') {
            Some(i) => (rest[..i].to_string(), rest[i..].to_string()),
            None => (rest, "/".to_string()),
        };
        (scheme, hostport, path)
    };
    let mut out = format!("{} {} HTTP/1.1\r\n", spec.method, if spec.path.is_empty() { &path } else { &spec.path });
    let mut has_host = false;
    for (k, v) in &spec.headers {
        if k.eq_ignore_ascii_case("host") {
            has_host = true;
        }
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    if !has_host {
        out.push_str(&format!("Host: {host}\r\n"));
    }
    out.push_str("\r\n");
    if !spec.body.is_empty() {
        out.push_str(&String::from_utf8_lossy(&spec.body));
    }
    out
}

struct Cookies {
    map: Mutex<HashMap<String, Vec<(String, String)>>>,
}

impl Cookies {
    fn new() -> Self {
        Self { map: Mutex::new(HashMap::new()) }
    }
    fn header_for(&self, url: &str) -> String {
        let host = host_of(url);
        self.map
            .lock()
            .ok()
            .and_then(|m| m.get(&host).cloned())
            .map(|list| {
                list.iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_default()
    }
    fn store(&self, url: &str, response: &HttpResponse) {
        let host = host_of(url);
        let pairs = crate::http::cookies_from_response(response);
        if pairs.is_empty() {
            return;
        }
        if let Ok(mut m) = self.map.lock() {
            let entry = m.entry(host).or_default();
            for (k, v) in pairs {
                if let Some(slot) = entry.iter_mut().find(|(ek, _)| *ek == k) {
                    slot.1 = v;
                } else {
                    entry.push((k, v));
                }
            }
        }
    }
}

fn host_of(url: &str) -> String {
    let rest = match url.split_once("://") {
        Some((_, r)) => r,
        None => url,
    };
    match rest.find('/') {
        Some(i) => rest[..i].to_string(),
        None => rest.to_string(),
    }
}

/// 生成带外关联 ID（与 local / custom 两种模式共用同一套规则）。
fn new_oob_id() -> String {
    crate::dnslog::new_correlation_id()
}

fn template_uses_oob(template: &PocTemplate) -> bool {
    let mut hay = String::new();
    for req in &template.requests {
        hay.push_str(&req.body);
        hay.push_str(&req.path.join(" "));
        hay.push_str(&req.raw.join(" "));
        for (k, v) in &req.headers {
            hay.push_str(k);
            hay.push_str(v);
        }
        for m in &req.matchers {
            hay.push_str(&m.dsl.join(" "));
        }
    }
    hay.to_lowercase().contains("interactsh")
}

/// 起一次扫描（在后台线程里跑，立即返回）。
pub fn start_scan(
    targets: Vec<String>,
    templates: Vec<PocTemplate>,
    options: ScanOptions,
    catcher: Option<Arc<OutOfBandCatcher>>,
    tx: Sender<ScanEvent>,
    cancel: Arc<AtomicBool>,
) -> std::thread::JoinHandle<ScanSummary> {
    std::thread::spawn(move || run_scan(targets, templates, options, catcher, tx, cancel))
}

fn run_scan(
    raw_targets: Vec<String>,
    templates: Vec<PocTemplate>,
    options: ScanOptions,
    catcher: Option<Arc<OutOfBandCatcher>>,
    tx: Sender<ScanEvent>,
    cancel: Arc<AtomicBool>,
) -> ScanSummary {
    let started = Instant::now();
    let mut summary = ScanSummary::default();
    let targets = normalize_targets(&raw_targets, options.expand_scheme);
    if targets.is_empty() {
        let _ = tx.send(ScanEvent::Log("没有可用的目标，扫描已取消".into()));
        summary.stopped = true;
        let _ = tx.send(ScanEvent::Finished(Box::new(summary.clone())));
        return summary;
    }

    let mut usable: Vec<PocTemplate> = Vec::new();
    let mut skipped = 0usize;
    for t in &templates {
        if t.is_runnable() {
            usable.push(t.clone());
        } else {
            skipped += 1;
            if !t.unsupported.is_empty() {
                let _ = tx.send(ScanEvent::Log(format!(
                    "跳过 {}：包含引擎暂不支持的协议 {}",
                    t.id,
                    t.unsupported.join("/")
                )));
            }
        }
    }
    if usable.is_empty() {
        let _ = tx.send(ScanEvent::Log(
            "没有可执行的 POC（可能全部是引擎暂不支持的协议），扫描已取消".into(),
        ));
        summary.stopped = true;
        let _ = tx.send(ScanEvent::Finished(Box::new(summary.clone())));
        return summary;
    }
    if skipped > 0 {
        let _ = tx.send(ScanEvent::Log(format!("跳过 {skipped} 个不可执行的 POC")));
    }

    let jobs = build_jobs(&targets, &usable);
    if jobs.len() >= MAX_JOBS {
        let _ = tx.send(ScanEvent::Log(format!(
            "任务量过大（{}），已截断到 {}；请减少目标或收紧 payload 组合",
            jobs.len(),
            MAX_JOBS
        )));
    }
    summary.total_jobs = jobs.len();
    let _ = tx.send(ScanEvent::Log(format!(
        "开始扫描：{} 个目标 × {} 个 POC = {} 个作业",
        targets.len(),
        usable.len(),
        jobs.len()
    )));
    let _ = tx.send(ScanEvent::Started(jobs.len()));

    let http_options = options.to_http_options();
    let client = Arc::new(HttpClient::new(&http_options));
    let limiter = Arc::new(RateLimiter::new(options.rate_limit));
    let host_limiter = Arc::new(HostLimiter::new(options.host_concurrency));
    let cookies = Arc::new(Cookies::new());
    let jobs = Arc::new(jobs);
    let cursor = Arc::new(AtomicUsize::new(0));
    let hits = Arc::new(AtomicUsize::new(0));
    let requests = Arc::new(AtomicUsize::new(0));
    let errors = Arc::new(AtomicUsize::new(0));
    let finished = Arc::new(AtomicUsize::new(0));
    let error_log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    let workers = options.concurrency.max(1);
    let tick = (jobs.len() / 200).max(1);
    let mut handles = Vec::new();

    for _ in 0..workers {
        let jobs = jobs.clone();
        let cursor = cursor.clone();
        let client = client.clone();
        let limiter = limiter.clone();
        let host_limiter = host_limiter.clone();
        let cookies = cookies.clone();
        let hits_c = hits.clone();
        let requests_c = requests.clone();
        let errors_c = errors.clone();
        let finished_c = finished.clone();
        let error_log = error_log.clone();
        let tx = tx.clone();
        let cancel = cancel.clone();
        let options = options.clone();
        let catcher = catcher.clone();

        handles.push(std::thread::spawn(move || {
            loop {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let idx = cursor.fetch_add(1, Ordering::Relaxed);
                if idx >= jobs.len() {
                    break;
                }
                let job = &jobs[idx];
                match execute_job(
                    job,
                    &options,
                    &client,
                    &limiter,
                    &host_limiter,
                    &cookies,
                    &catcher,
                    &cancel,
                ) {
                    Ok(mut found) => {
                        requests_c.fetch_add(found.requests, Ordering::Relaxed);
                        if let Some(hit) = found.hit.take() {
                            if hit.template_id != job.template.id {
                                // 保险：命中必须归属当前模板
                            }
                            hits_c.fetch_add(1, Ordering::Relaxed);
                            if let Ok(mut snapshot) = tx.send(ScanEvent::Hit(Box::new(hit))) {
                                // 事件通道用不上返回值，这里只是让编译器满意
                                let _ = &mut snapshot;
                            }
                        }
                        if let Some(err) = found.error {
                            errors_c.fetch_add(1, Ordering::Relaxed);
                            if let Ok(mut log) = error_log.lock() {
                                if log.len() < 50 {
                                    log.push(err);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        errors_c.fetch_add(1, Ordering::Relaxed);
                        if let Ok(mut log) = error_log.lock() {
                            if log.len() < 50 {
                                log.push(format!("作业异常：{e}"));
                            }
                        }
                    }
                }
                let done = finished_c.fetch_add(1, Ordering::Relaxed) + 1;
                if done % tick == 0 || done == jobs.len() {
                    let _ = tx.send(ScanEvent::Progress(done, jobs.len()));
                }
            }
        }));
    }

    for h in handles {
        let _ = h.join();
    }

    summary.finished_jobs = finished.load(Ordering::Relaxed);
    summary.request_count = requests.load(Ordering::Relaxed);
    summary.hit_count = hits.load(Ordering::Relaxed);
    summary.error_count = errors.load(Ordering::Relaxed);
    summary.elapsed = started.elapsed().as_secs_f64();
    summary.stopped = cancel.load(Ordering::Relaxed);
    summary.errors = error_log.lock().map(|v| v.clone()).unwrap_or_default();

    let _ = tx.send(ScanEvent::Log(format!(
        "扫描结束：发起 {} 次请求，命中 {} 条，耗时 {:.1}s",
        summary.request_count, summary.hit_count, summary.elapsed
    )));
    let _ = tx.send(ScanEvent::Finished(Box::new(summary.clone())));
    summary
}

struct JobOutcome {
    requests: usize,
    hit: Option<ScanHit>,
    error: Option<String>,
}

fn execute_job(
    job: &Job,
    options: &ScanOptions,
    client: &HttpClient,
    limiter: &RateLimiter,
    host_limiter: &HostLimiter,
    cookies: &Cookies,
    catcher: &Option<Arc<OutOfBandCatcher>>,
    cancel: &AtomicBool,
) -> Result<JobOutcome, String> {
    let template = &job.template;
    let req = template
        .requests
        .get(job.request_index)
        .ok_or_else(|| "请求索引越界".to_string())?;

    let mut ctx = base_context(&job.target, template);
    for (k, v) in &job.payload {
        ctx.insert_str(k, v.clone());
    }

    // 带外：把 {{interactsh-url}} 注入上下文
    let mut oob_id = String::new();
    let mut custom_client: Option<crate::dnslog::CustomDnslogClient> = None;
    if options.oob_enabled && template_uses_oob(template) {
        if let Some(catcher) = catcher {
            oob_id = catcher.new_correlation_id();
            // nuclei 语义：{{interactsh-url}} 只给主机（+ 关联 ID），模板自己加 http://
            ctx.insert_str(
                "interactsh-url",
                format!("{}/{}", catcher.oob_host(), oob_id),
            );
        } else if !options.oob_base_url.trim().is_empty() {
            // 自建平台：随机子域拼到回连域名前，结果靠轮询查询接口拿
            oob_id = new_oob_id();
            let base = options.oob_base_url.trim().trim_end_matches('/');
            let host = base
                .trim_start_matches("http://")
                .trim_start_matches("https://");
            ctx.insert_str("interactsh-url", format!("{oob_id}.{host}"));
            custom_client = Some(crate::dnslog::CustomDnslogClient::new(&options.oob_poll_url));
        }
    }

    let mut specs: Vec<HttpRequestSpec> = Vec::new();
    if req.is_raw() {
        for raw in &req.raw {
            let text = dsl::render(raw, &ctx);
            match parse_raw_request(&text, &host_of(&job.target), "http") {
                Ok(mut spec) => {
                    let cookie = if options.cookie_reuse {
                        cookies.header_for(&spec.url)
                    } else {
                        String::new()
                    };
                    if !cookie.is_empty() && !spec.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Cookie")) {
                        spec.headers.push(("Cookie".into(), cookie));
                    }
                    specs.push(spec);
                }
                Err(e) => {
                    return Ok(JobOutcome {
                        requests: 0,
                        hit: None,
                        error: Some(format!("{} 的 Raw 请求解析失败：{e}", template.id)),
                    })
                }
            }
        }
    } else {
        let paths: Vec<String> = if req.path.is_empty() {
            vec!["/".to_string()]
        } else {
            req.path.iter().map(|p| dsl::render(p, &ctx)).collect()
        };
        let headers: Vec<(String, String)> = req
            .headers
            .iter()
            .map(|(k, v)| (dsl::render(k, &ctx), dsl::render(v, &ctx)))
            .collect();
        let body = dsl::render(&req.body, &ctx).into_bytes();
        for path in paths {
            let full = if path.starts_with("http://") || path.starts_with("https://") {
                path.clone()
            } else {
                let base = job.target.trim_end_matches('/');
                if path.starts_with('/') {
                    format!("{base}{path}")
                } else {
                    format!("{base}/{path}")
                }
            };
            let cookie = if options.cookie_reuse {
                cookies.header_for(&full)
            } else {
                String::new()
            };
            let mut spec = prepare_request(
                &full,
                &req.method,
                &headers,
                &body,
                &options.to_http_options(),
                &cookie,
            );
            // Host 头按目标补上（渲染后的 Hostname 可能被模板改写）
            if let Some((_, host_value)) = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("Host")) {
                if let Some(slot) = spec.headers.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case("Host")) {
                    slot.1 = host_value.clone();
                }
            }
            specs.push(spec);
        }
    }

    let mut requests = 0usize;
    let mut last_error = None;
    let mut hit: Option<ScanHit> = None;

    for spec in &specs {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        // 单主机并发闸门（0 表示不限，acquire 返回 None）
        let host = host_of(&job.target);
        let _host_slot = host_limiter.acquire(&host);
        let mut response = None;
        for attempt in 0..=options.retries {
            // 限速按“实际发出的请求”计数，重试也要计入
            limiter.acquire(cancel);
            let resp = client.send(spec);
            requests += 1;
            if resp.error.is_empty() {
                response = Some(resp);
                break;
            }
            last_error = Some(resp.error.clone());
            if attempt < options.retries {
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let response = match response {
            Some(r) => r,
            None => continue,
        };
        if options.cookie_reuse {
            cookies.store(&response.url, &response);
        }

        let request_text = render_request_text(spec);
        let ctx_resp = build_response_context(&response, &request_text, &ctx);
        let result = evaluate_matchers(&req.matchers, &req.matchers_condition, &response, &ctx_resp);
        if !result.matched {
            continue;
        }
        let extracted = run_extractors(&req.extractors, &response, &ctx_resp);
        hit = Some(ScanHit {
            template_id: template.id.clone(),
            template_name: template.name(),
            severity: template.severity(),
            tags: template.info.tag_text(),
            target: job.target.clone(),
            url: response.url.clone(),
            request_index: req.index,
            matcher_name: if result.matcher_name.is_empty() {
                "matcher".into()
            } else {
                result.matcher_name.clone()
            },
            detail: result.detail.clone(),
            status_code: response.status as i64,
            content_length: response.content_length() as i64,
            elapsed_ms: response.elapsed_ms,
            extracted,
            request_raw: truncate(&request_text, options.max_result_body),
            response_raw: truncate(&response.raw_text(), options.max_result_body),
            oob_records: Vec::new(),
            timestamp: chrono::Local::now().timestamp_millis() as f64 / 1000.0,
        });
        if req.stop_at_first_match || options.stop_at_first_match {
            break;
        }
    }

    // 带外回连判定
    if hit.is_none() && !oob_id.is_empty() {
        let deadline = Instant::now() + Duration::from_secs_f64(options.oob_wait.max(0.5));
        while Instant::now() < deadline && !cancel.load(Ordering::Relaxed) {
            if let Some(catcher) = catcher {
                let found = catcher
                    .hits()
                    .into_iter()
                    .find(|r| r.correlation_id == oob_id);
                if let Some(record) = found {
                    hit = Some(ScanHit {
                        template_id: template.id.clone(),
                        template_name: template.name(),
                        severity: template.severity(),
                        tags: template.info.tag_text(),
                        target: job.target.clone(),
                        url: job.target.clone(),
                        request_index: req.index,
                        matcher_name: "oob".into(),
                        detail: "命中：收到带外回连".into(),
                        status_code: 0,
                        content_length: 0,
                        elapsed_ms: 0.0,
                        extracted: Vec::new(),
                        request_raw: String::new(),
                        response_raw: String::new(),
                        oob_records: {
                            let mut rows = vec![record.summary()];
                            let d = record.detail_text();
                            if !d.trim().is_empty() {
                                rows.push(d);
                            }
                            rows
                        },
                        timestamp: chrono::Local::now().timestamp_millis() as f64 / 1000.0,
                    });
                    break;
                }
            } else if let Some(client) = &custom_client {
                if let Some(record) = client.check(&oob_id) {
                    hit = Some(ScanHit {
                        template_id: template.id.clone(),
                        template_name: template.name(),
                        severity: template.severity(),
                        tags: template.info.tag_text(),
                        target: job.target.clone(),
                        url: job.target.clone(),
                        request_index: req.index,
                        matcher_name: "oob".into(),
                        detail: "命中：自建 DNSLog 收到回连".into(),
                        status_code: 0,
                        content_length: 0,
                        elapsed_ms: 0.0,
                        extracted: Vec::new(),
                        request_raw: String::new(),
                        response_raw: record.raw.clone(),
                        oob_records: vec![record.summary()],
                        timestamp: chrono::Local::now().timestamp_millis() as f64 / 1000.0,
                    });
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    Ok(JobOutcome {
        requests,
        hit,
        error: last_error,
    })
}

fn truncate(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        text.to_string()
    } else {
        let mut out = String::new();
        for (i, ch) in text.char_indices() {
            if i >= limit {
                break;
            }
            out.push(ch);
        }
        out.push_str("\n…（已截断）");
        out
    }
}



/// 让编译器保留 Value 引用（部分分支仅用于调试打印）。
pub fn _touch(v: &Value) -> String {
    v.text()
}
