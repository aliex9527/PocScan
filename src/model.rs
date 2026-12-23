//! 模板模型与 YAML 解析。
//!
//! 对齐原版 `pocscan.core.template`：解析 YAML POC 的 `id` / `info` /
//! `variables` / `http`（旧写法 `requests`），以及 matchers / extractors /
//! payloads。不支持的协议会被记录而不是静默丢弃。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use yaml_rust2::{Yaml, YamlLoader};

/// 文件指纹：修改时间（纳秒）+ 大小，用来判断是否需要重新解析。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileFingerprint {
    pub mtime_ns: i64,
    pub size: i64,
}

pub fn fingerprint_of(path: &std::path::Path) -> Option<FileFingerprint> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let nanos = modified
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0);
    Some(FileFingerprint {
        mtime_ns: nanos,
        size: meta.len() as i64,
    })
}

pub const SEVERITIES: [&str; 6] = ["critical", "high", "medium", "low", "info", "unknown"];
pub const EXEC_BLOCKS: [&str; 2] = ["http", "requests"];
pub const UNSUPPORTED_BLOCKS: [&str; 9] = [
    "dns", "network", "headless", "file", "websocket", "tcp", "ssl", "javascript", "code",
];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Info {
    pub name: String,
    pub author: Vec<String>,
    pub severity: String,
    pub description: String,
    pub tags: Vec<String>,
    pub reference: Vec<String>,
}

impl Info {
    pub fn author_text(&self) -> String {
        self.author.join(", ")
    }
    pub fn tag_text(&self) -> String {
        self.tags.join(", ")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Matcher {
    pub kind: String,
    pub part: String,
    pub condition: String,
    pub name: String,
    pub negative: bool,
    pub internal: bool,
    pub case_insensitive: bool,
    pub words: Vec<String>,
    pub regex: Vec<String>,
    pub binary: Vec<String>,
    pub size: Vec<i64>,
    pub status: Vec<i64>,
    pub dsl: Vec<String>,
    pub encoding: String,
}

impl Matcher {
    pub fn label(&self) -> String {
        if !self.name.is_empty() {
            return format!("{}:{}", self.kind, self.name);
        }
        if self.part.is_empty() || self.part == "body" {
            self.kind.clone()
        } else {
            format!("{}:{}", self.kind, self.part)
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Extractor {
    pub kind: String,
    pub part: String,
    pub name: String,
    pub group: i64,
    pub internal: bool,
    pub case_insensitive: bool,
    pub regex: Vec<String>,
    pub kval: Vec<String>,
    pub json: Vec<String>,
    pub dsl: Vec<String>,
}

impl Extractor {
    pub fn label(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        if self.part.is_empty() || self.part == "body" {
            self.kind.clone()
        } else {
            format!("{}:{}", self.kind, self.part)
        }
    }
}

/// payloads 块：变量名 -> 取值列表（保留书写顺序）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PayloadSet {
    pub values: Vec<(String, Vec<String>)>,
}

impl PayloadSet {
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.values.iter().all(|(_, v)| v.is_empty())
    }
    #[allow(dead_code)]
    pub fn total_combinations(&self) -> i64 {
        self.values
            .iter()
            .map(|(_, v)| v.len() as i64)
            .max()
            .unwrap_or(0)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RequestDef {
    pub index: i64,
    pub method: String,
    pub path: Vec<String>,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub raw: Vec<String>,
    pub matchers: Vec<Matcher>,
    pub extractors: Vec<Extractor>,
    pub payloads: PayloadSet,
    pub attack: String,
    pub matchers_condition: String,
    pub redirects: bool,
    pub max_redirects: i64,
    pub cookie_reuse: bool,
    pub stop_at_first_match: bool,
}

impl RequestDef {
    pub fn is_raw(&self) -> bool {
        !self.raw.is_empty()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PocTemplate {
    pub id: String,
    pub info: Info,
    pub requests: Vec<RequestDef>,
    pub variables: Vec<(String, String)>,
    pub unsupported: Vec<String>,
    pub source_path: String,
    pub yaml_text: String,
    pub yaml_error: String,
}

impl PocTemplate {
    pub fn name(&self) -> String {
        if self.info.name.is_empty() {
            self.id.clone()
        } else {
            self.info.name.clone()
        }
    }
    pub fn severity(&self) -> String {
        if self.info.severity.is_empty() {
            "unknown".into()
        } else {
            self.info.severity.clone()
        }
    }
    pub fn matcher_count(&self) -> usize {
        self.requests.iter().map(|r| r.matchers.len()).sum()
    }
    pub fn extractor_count(&self) -> usize {
        self.requests.iter().map(|r| r.extractors.len()).sum()
    }
    pub fn is_runnable(&self) -> bool {
        !self.requests.is_empty() && self.unsupported.is_empty()
    }
    #[allow(dead_code)]
    pub fn display_name(&self) -> String {
        if !self.info.name.is_empty() {
            format!("{} - {}", self.id, self.info.name)
        } else {
            self.id.clone()
        }
    }
}

// ---------- 字段归一化 ----------

/// 把 str / list 归一化成字符串列表。
///
/// **不做逗号切分**：`dsl`、`path`、`words` 天然可能带逗号，
/// 一旦按逗号切开表达式就会被截断。
pub fn as_str_list(v: &Yaml) -> Vec<String> {
    match v {
        Yaml::Array(items) => items.iter().flat_map(as_str_list).collect(),
        Yaml::Integer(i) => vec![i.to_string()],
        Yaml::Real(r) => vec![r.clone()],
        Yaml::Boolean(b) => vec![b.to_string()],
        Yaml::String(s) => vec![s.clone()],
        Yaml::Null | Yaml::BadValue => vec![],
        _ => vec![],
    }
}

/// 逗号 / 换行分隔的短标签列表，仅用于 tags / author。
pub fn as_csv_list(v: &Yaml) -> Vec<String> {
    let mut out = Vec::new();
    for s in as_str_list(v) {
        for part in s.split([',', '\n']) {
            let t = part.trim();
            if !t.is_empty() {
                out.push(t.to_string());
            }
        }
    }
    out
}

/// 按行拆分，用于 reference。
pub fn as_lines_list(v: &Yaml) -> Vec<String> {
    let mut out = Vec::new();
    for s in as_str_list(v) {
        for part in s.lines() {
            let t = part.trim();
            if !t.is_empty() {
                out.push(t.to_string());
            }
        }
    }
    out
}

pub fn as_int_list(v: &Yaml) -> Vec<i64> {
    match v {
        Yaml::Array(items) => items.iter().flat_map(as_int_list).collect(),
        Yaml::Integer(i) => vec![*i],
        Yaml::String(s) => s.trim().parse().ok().into_iter().collect(),
        Yaml::Real(r) => r.trim().parse::<f64>().ok().map(|f| f as i64).into_iter().collect(),
        _ => vec![],
    }
}

pub fn as_dict(v: &Yaml) -> Vec<(String, String)> {
    match v {
        Yaml::Hash(h) => h
            .iter()
            .map(|(k, val)| {
                let key = as_str_list(k).join("");
                let text = as_str_list(val).join(", ");
                (key, text)
            })
            .collect(),
        _ => vec![],
    }
}

fn normalize_headers(v: &Yaml) -> Vec<(String, String)> {
    as_dict(v)
}

fn truthy(v: &Yaml) -> bool {
    match v {
        Yaml::Boolean(b) => *b,
        Yaml::Integer(i) => *i != 0,
        Yaml::String(s) => {
            let t = s.trim().to_lowercase();
            t == "true" || t == "yes" || t == "on" || t == "1"
        }
        _ => false,
    }
}

fn get<'a>(node: &'a Yaml, key: &str) -> Option<&'a Yaml> {
    match node {
        Yaml::Hash(h) => h.get(&Yaml::String(key.to_string())),
        _ => None,
    }
}

fn get_str(node: &Yaml, key: &str) -> String {
    get(node, key).map(|v| as_str_list(v).join("")).unwrap_or_default()
}

fn get_bool(node: &Yaml, key: &str) -> bool {
    get(node, key).map(truthy).unwrap_or(false)
}

fn get_int(node: &Yaml, key: &str, fallback: i64) -> i64 {
    get(node, key)
        .and_then(|v| as_int_list(v).first().copied())
        .unwrap_or(fallback)
}

fn parse_matchers(v: &Yaml) -> Vec<Matcher> {
    let items = match v {
        Yaml::Array(a) => a.clone(),
        Yaml::Hash(_) => vec![v.clone()],
        _ => vec![],
    };
    let mut out = Vec::new();
    for item in &items {
        let kind = get_str(item, "type").trim().to_lowercase();
        if kind.is_empty() {
            continue;
        }
        let mut m = Matcher {
            kind: kind.clone(),
            part: {
                let p = get_str(item, "part").trim().to_lowercase();
                if p.is_empty() { "body".into() } else { p }
            },
            condition: {
                let c = get_str(item, "condition").trim().to_lowercase();
                if c.is_empty() { "or".into() } else { c }
            },
            name: get_str(item, "name"),
            negative: get_bool(item, "negative"),
            internal: get_bool(item, "internal"),
            encoding: get_str(item, "encoding").trim().to_lowercase(),
            ..Default::default()
        };
        m.case_insensitive = get_bool(item, "case-insensitive") || get_bool(item, "case_insensitive");
        m.words = get(item, "words").map(as_str_list).unwrap_or_default();
        m.regex = get(item, "regex").map(as_str_list).unwrap_or_default();
        m.binary = get(item, "binary").map(as_str_list).unwrap_or_default();
        m.size = get(item, "size").map(as_int_list).unwrap_or_default();
        m.status = get(item, "status").map(as_int_list).unwrap_or_default();
        m.dsl = get(item, "dsl").map(as_str_list).unwrap_or_default();
        out.push(m);
    }
    out
}

fn parse_extractors(v: &Yaml) -> Vec<Extractor> {
    let items = match v {
        Yaml::Array(a) => a.clone(),
        Yaml::Hash(_) => vec![v.clone()],
        _ => vec![],
    };
    let mut out = Vec::new();
    for item in &items {
        let kind = get_str(item, "type").trim().to_lowercase();
        if kind.is_empty() {
            continue;
        }
        let mut e = Extractor {
            kind,
            part: {
                let p = get_str(item, "part").trim().to_lowercase();
                if p.is_empty() { "body".into() } else { p }
            },
            name: get_str(item, "name"),
            group: get_int(item, "group", 0),
            internal: get_bool(item, "internal"),
            case_insensitive: get_bool(item, "case-insensitive")
                || get_bool(item, "case_insensitive"),
            ..Default::default()
        };
        e.regex = get(item, "regex").map(as_str_list).unwrap_or_default();
        e.kval = get(item, "kval").map(as_str_list).unwrap_or_default();
        e.json = get(item, "json").map(as_str_list).unwrap_or_default();
        e.dsl = get(item, "dsl").map(as_str_list).unwrap_or_default();
        out.push(e);
    }
    out
}

fn parse_payloads(v: &Yaml) -> PayloadSet {
    let mut values = Vec::new();
    if let Yaml::Hash(h) = v {
        for (k, val) in h.iter() {
            let key = as_str_list(k).join("");
            if key.is_empty() {
                continue;
            }
            values.push((key, as_str_list(val)));
        }
    }
    PayloadSet { values }
}

fn parse_request(entry: &Yaml, index: i64) -> RequestDef {
    let mut req = RequestDef {
        index,
        method: {
            let m = get_str(entry, "method").trim().to_uppercase();
            if m.is_empty() { "GET".into() } else { m }
        },
        matchers_condition: {
            let c = get_str(entry, "matchers-condition");
            let c = if c.is_empty() { get_str(entry, "matchers_condition") } else { c };
            let c = c.trim().to_lowercase();
            if c.is_empty() { "or".into() } else { c }
        },
        attack: {
            let a = get_str(entry, "attack").trim().to_lowercase();
            if a.is_empty() { "batteringram".into() } else { a }
        },
        redirects: get_bool(entry, "redirects"),
        max_redirects: get_int(entry, "max-redirects", 10),
        cookie_reuse: get_bool(entry, "cookie-reuse"),
        stop_at_first_match: get_bool(entry, "stop-at-first-match"),
        ..Default::default()
    };
    req.headers = get(entry, "headers").map(normalize_headers).unwrap_or_default();
    req.body = get_str(entry, "body");
    req.matchers = get(entry, "matchers").map(parse_matchers).unwrap_or_default();
    req.extractors = get(entry, "extractors").map(parse_extractors).unwrap_or_default();
    if let Some(p) = get(entry, "payloads") {
        req.payloads = parse_payloads(p);
    }
    if let Some(raw) = get(entry, "raw") {
        req.raw = as_str_list(raw);
    }
    if let Some(p) = get(entry, "path") {
        req.path = as_str_list(p);
    }
    req
}

fn detect_severity(info: &Yaml) -> String {
    let s = get_str(info, "severity").trim().to_lowercase();
    if s.is_empty() {
        "low".into()
    } else {
        s
    }
}

/// 把 YAML 文本解析成 `PocTemplate`。
pub fn parse_template(yaml_text: &str, source_path: &str) -> Result<PocTemplate, (String, Option<usize>)> {
    let text = yaml_text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Err(("模板内容为空".into(), None));
    }
    let docs = YamlLoader::load_from_str(text).map_err(|e| {
        let mark = Some(e.marker().line());
        (format!("YAML 语法错误：{e}"), mark)
    })?;
    let doc = docs.first().ok_or(("模板内容为空".to_string(), None))?;
    if !matches!(doc, Yaml::Hash(_)) {
        return Err(("模板根节点必须是映射（key: value）结构".into(), None));
    }
    let id = get_str(doc, "id").trim().to_string();
    if id.is_empty() {
        // 允许从纯 YAML 片段导入：没有 id 时退回文件名
        let fallback = std::path::Path::new(source_path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if fallback.is_empty() {
            return Err(("缺少必填字段 id".into(), None));
        }
        return build_template(doc, fallback, source_path, text);
    }
    build_template(doc, id, source_path, text)
}

fn build_template(
    doc: &Yaml,
    id: String,
    source_path: &str,
    text: &str,
) -> Result<PocTemplate, (String, Option<usize>)> {
    let info_node = get(doc, "info").cloned().unwrap_or(Yaml::Null);
    let info = Info {
        name: get_str(&info_node, "name"),
        author: get(&info_node, "author").map(as_csv_list).unwrap_or_default(),
        severity: detect_severity(&info_node),
        description: get_str(&info_node, "description"),
        tags: get(&info_node, "tags").map(as_csv_list).unwrap_or_default(),
        reference: get(&info_node, "reference").map(as_lines_list).unwrap_or_default(),
    };

    let mut requests = Vec::new();
    for block in EXEC_BLOCKS {
        if let Some(v) = get(doc, block) {
            match v {
                Yaml::Array(items) => {
                    for (i, item) in items.iter().enumerate() {
                        requests.push(parse_request(item, i as i64));
                    }
                }
                Yaml::Hash(_) => requests.push(parse_request(v, 0)),
                _ => {}
            }
        }
    }
    if requests.is_empty() {
        return Err(("模板中没有可执行的 http/requests 块".into(), None));
    }

    let mut unsupported = Vec::new();
    for block in UNSUPPORTED_BLOCKS {
        if get(doc, block).is_some() {
            unsupported.push(block.to_string());
        }
    }

    let mut variables = Vec::new();
    if let Some(v) = get(doc, "variables") {
        for (k, val) in as_dict(v) {
            variables.push((k, val));
        }
    }

    Ok(PocTemplate {
        id,
        info,
        requests,
        variables,
        unsupported,
        source_path: source_path.to_string(),
        yaml_text: text.to_string(),
        yaml_error: String::new(),
    })
}

/// 从文件读取并解析模板。
pub fn parse_template_file(path: &std::path::Path) -> Result<PocTemplate, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("无法读取文件：{e}"))?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    match parse_template(&text, &path.to_string_lossy()) {
        Ok(t) => Ok(t),
        Err((msg, line)) => Err(match line {
            Some(l) => format!("第 {l} 行：{msg}"),
            None => msg,
        }),
    }
}

/// 收集目录下所有 yaml/yml 文件，全局排序（进度有分母、并行顺序可复现）。
pub fn collect_yaml_paths(directory: &std::path::Path, recursive: bool) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if recursive {
        for entry in walkdir::WalkDir::new(directory).into_iter().flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(ext) = p.extension() {
                    let e = ext.to_string_lossy().to_lowercase();
                    if e == "yaml" || e == "yml" {
                        out.push(p.to_path_buf());
                    }
                }
            }
        }
    } else if let Ok(rd) = std::fs::read_dir(directory) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(ext) = p.extension() {
                    let e = ext.to_string_lossy().to_lowercase();
                    if e == "yaml" || e == "yml" {
                        out.push(p);
                    }
                }
            }
        }
    }
    out.sort();
    out
}

/// 目录扫描预览结果（只读，不写库）。
pub struct DirScanPreview {
    pub directory: String,
    pub yaml_files: usize,
    pub templates: Vec<PocTemplate>,
    pub failures: Vec<(String, String)>,
    pub duplicate_in_batch: usize,
    pub duplicate_in_store: usize,
    /// 解析结果里库中不存在的模板数（实际写入以 upsert 返回值为准）
    #[allow(dead_code)]
    pub new_count: usize,
    /// 命中文件指纹缓存、与上次导入完全一致而被跳过的文件数
    pub skipped_unchanged: usize,
    /// 本次新解析文件的指纹，供调用方写回缓存
    pub fingerprints: Vec<(String, i64, i64)>,
}

impl DirScanPreview {
    pub fn total_parsed(&self) -> usize {
        self.templates.len()
    }
    pub fn unique_count(&self) -> usize {
        let mut ids: Vec<&str> = self.templates.iter().map(|t| t.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    }
}

/// 扫描目录并解析，不写任何数据（不使用文件指纹缓存）。
pub fn scan_dir_for_import<F>(
    directory: &std::path::Path,
    known_ids: &std::collections::HashSet<String>,
    recursive: bool,
    progress: F,
) -> Result<DirScanPreview, String>
where
    F: FnMut(usize, usize),
{
    scan_dir_for_import_cached(directory, known_ids, recursive, None, progress)
}

/// 带文件指纹缓存的版本：缓存里 `mtime_ns + size` 完全一致的文件直接跳过，
/// 只解析新增或改动过的文件。
pub fn scan_dir_for_import_cached<F>(
    directory: &std::path::Path,
    known_ids: &std::collections::HashSet<String>,
    recursive: bool,
    cache: Option<&HashMap<String, (i64, i64)>>,
    mut progress: F,
) -> Result<DirScanPreview, String>
where
    F: FnMut(usize, usize),
{
    if !directory.is_dir() {
        return Err("目录不存在".into());
    }
    let files = collect_yaml_paths(directory, recursive);
    let total = files.len();
    let mut templates: Vec<PocTemplate> = Vec::with_capacity(total);
    let mut failures = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut duplicate_in_batch = 0usize;
    let mut skipped_unchanged = 0usize;
    let mut fresh_fingerprints: Vec<(String, i64, i64)> = Vec::new();

    // 解析是 CPU 密集的，按 4 线程分块处理（与原版一致）
    let workers = std::thread::available_parallelism()
        .map(|n| n.get().min(4))
        .unwrap_or(1)
        .max(1);
    let chunk = 500;
    let mut done = 0usize;
    let tick_every = (total / 200).max(1);
    let cache_arc: std::sync::Arc<HashMap<String, (i64, i64)>> =
        std::sync::Arc::new(cache.cloned().unwrap_or_default());

    for group in files.chunks(chunk * workers) {
        let mut handles = Vec::new();
        for part in group.chunks(chunk) {
            let part: Vec<std::path::PathBuf> = part.to_vec();
            let cache_ref = cache_arc.clone();
            handles.push(std::thread::spawn(move || {
                let cache_ref = cache_ref.as_ref();
                let mut ok = Vec::new();
                let mut bad = Vec::new();
                let mut untouched = Vec::new();
                for p in part {
                    let key = p.to_string_lossy().to_string();
                    let fp = fingerprint_of(&p);
                    if let (Some(fp), Some((m, sz))) = (fp, cache_ref.get(&key)) {
                        if fp.mtime_ns == *m && fp.size == *sz {
                            // 文件没动过，库里已有对应模板，直接跳过
                            untouched.push(key);
                            continue;
                        }
                    }
                    match parse_template_file(&p) {
                        Ok(t) => {
                            let path_key = key.clone();
                            if let Some(fp) = fp {
                                ok.push((t, Some((path_key, fp.mtime_ns, fp.size))));
                            } else {
                                ok.push((t, None));
                            }
                        }
                        Err(e) => bad.push((key, e)),
                    }
                }
                (ok, bad, untouched)
            }));
        }
        for h in handles {
            if let Ok((ok, bad, untouched)) = h.join() {
                skipped_unchanged += untouched.len();
                for (t, fp) in ok {
                    if !seen.insert(t.id.clone()) {
                        duplicate_in_batch += 1;
                    }
                    if let Some(fp) = fp {
                        fresh_fingerprints.push(fp);
                    }
                    templates.push(t);
                }
                failures.extend(bad);
            }
            done += chunk.min(total.saturating_sub(done));
            if done % tick_every == 0 || done >= total {
                progress(done.min(total), total);
            }
        }
    }
    progress(total, total);

    let duplicate_in_store = templates
        .iter()
        .filter(|t| known_ids.contains(&t.id))
        .count();
    let new_count = templates.len().saturating_sub(duplicate_in_store);

    Ok(DirScanPreview {
        directory: directory.to_string_lossy().to_string(),
        yaml_files: total,
        templates,
        failures,
        duplicate_in_batch,
        duplicate_in_store,
        new_count,
        skipped_unchanged,
        fingerprints: fresh_fingerprints,
    })
}

/// 校验 YAML 语法与必填字段，返回 (是否通过, 信息, 行号)。
pub fn validate_yaml(yaml_text: &str) -> (bool, String, Option<usize>) {
    match parse_template(yaml_text, "") {
        Ok(t) => {
            let mut notes = Vec::new();
            if !t.unsupported.is_empty() {
                notes.push(format!("当前引擎不支持协议：{}", t.unsupported.join("、")));
            }
            if t.requests.is_empty() {
                notes.push("模板中没有可执行的请求".to_string());
            }
            for (i, r) in t.requests.iter().enumerate() {
                if r.matchers.is_empty() {
                    notes.push(format!("请求 #{} 没有 matcher，永远不会命中", i + 1));
                }
                for m in &r.matchers {
                    if m.kind == "dsl" {
                        for expr in &m.dsl {
                            if let Err(e) = crate::dsl::evaluate_safe(expr, &crate::dsl::Context::new())
                            {
                                notes.push(format!("DSL 表达式有误：{expr}（{e}）"));
                            }
                        }
                    }
                }
            }
            if notes.is_empty() {
                (true, "校验通过".into(), None)
            } else {
                (true, format!("校验通过，但有 {} 条提示：\n{}", notes.len(), notes.join("\n")), None)
            }
        }
        Err((msg, line)) => (false, msg, line),
    }
}
