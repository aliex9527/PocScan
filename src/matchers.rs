//! 匹配器与提取器引擎。
//!
//! 语义对齐主流 POC 引擎：
//! * 单个 matcher 内多个模式由 `condition` 控制，默认 or
//! * 一条请求内多个 matcher 由 `matchers-condition` 控制，默认 or
//! * `negative` 先反转自身结果再参与组合
//! * `internal` 照常参与判断，只是不出现在展示里

use crate::dsl::{self, Context, Value};
use crate::http::HttpResponse;
use crate::model::{Extractor, Matcher};
use regex::RegexBuilder;

#[derive(Clone, Debug, Default)]
pub struct MatchResult {
    pub matched: bool,
    pub matcher_name: String,
    pub detail: String,
}

fn split_url(url: &str) -> (String, String, String, String) {
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (s.to_lowercase(), r),
        None => ("http".to_string(), url),
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.to_string()),
        None => (
            hostport.to_string(),
            if scheme == "https" { "443".into() } else { "80".into() },
        ),
    };
    (scheme, host, port, path)
}

/// 构造供 DSL matcher / extractor 使用的求值上下文。
pub fn build_response_context(
    response: &HttpResponse,
    request_text: &str,
    extra: &Context,
) -> Context {
    let mut ctx = Context::new();
    ctx.insert_str("status_code", response.status.to_string());
    ctx.insert_str("body", response.body_text());
    ctx.insert_str("all_headers", response.header_text());
    ctx.insert_str("header", response.header_text());
    ctx.insert_num("content_length", response.content_length() as f64);
    ctx.insert_num("duration", (response.elapsed_ms / 1000.0 * 1000.0).round() / 1000.0);
    ctx.insert_str("content_type", response.content_type());
    ctx.insert_str("raw", response.raw_text());
    ctx.insert_str("response", response.raw_text());
    ctx.insert_str("request", request_text.to_string());
    let (scheme, host, port, path) = split_url(&response.url);
    ctx.insert_str("host", host.clone());
    ctx.insert_str("hostname", host.clone());
    ctx.insert_str("scheme", scheme.clone());
    ctx.insert_str("port", port);
    ctx.insert("https", Value::Bool(scheme == "https"));
    ctx.insert_str("path", path);
    ctx.insert_str("url", response.url.clone());
    ctx.insert("matched", Value::Bool(false));
    ctx.insert_str("interactsh_protocol", "");
    ctx.insert_str("interactsh_request", "");
    ctx.extend(extra);
    ctx
}

fn combine(results: &[bool], condition: &str) -> bool {
    match condition.trim().to_lowercase().as_str() {
        "and" => results.iter().all(|b| *b),
        _ => results.iter().any(|b| *b),
    }
}

fn pattern_text(pattern: &str) -> String {
    pattern.replace("\\r", "\r").replace("\\n", "\n").replace("\\t", "\t")
}

fn match_word(m: &Matcher, text: &str) -> (bool, Vec<String>) {
    let haystack = if m.case_insensitive { text.to_lowercase() } else { text.to_string() };
    let mut results = Vec::new();
    let mut hits = Vec::new();
    for word in &m.words {
        let needle = pattern_text(word);
        let needle = if m.case_insensitive { needle.to_lowercase() } else { needle };
        let ok = haystack.contains(&needle);
        if ok {
            hits.push(word.clone());
        }
        results.push(ok);
    }
    (combine(&results, &m.condition), hits)
}

fn match_regex(m: &Matcher, text: &str) -> (bool, Vec<String>) {
    let mut results = Vec::new();
    let mut hits = Vec::new();
    for pattern in &m.regex {
        let re = RegexBuilder::new(pattern)
            .case_insensitive(m.case_insensitive)
            .size_limit(2 * 1024 * 1024)
            .build();
        let ok = match re {
            Ok(re) => {
                let found = re.find(text).map(|m| m.as_str().to_string());
                if let Some(s) = &found {
                    hits.push(s.clone());
                }
                found.is_some()
            }
            Err(_) => false,
        };
        results.push(ok);
    }
    (combine(&results, &m.condition), hits)
}

fn match_binary(m: &Matcher, haystack: &[u8]) -> (bool, Vec<String>) {
    let mut results = Vec::new();
    let mut hits = Vec::new();
    for pattern in &m.binary {
        let needle = if m.encoding == "base64" {
            base64_decode(pattern)
        } else {
            hex_decode(pattern)
        };
        let ok = !needle.is_empty() && contains_bytes(haystack, &needle);
        if ok {
            hits.push(pattern.clone());
        }
        results.push(ok);
    }
    (combine(&results, &m.condition), hits)
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn hex_decode(s: &str) -> Vec<u8> {
    let cleaned: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    (0..cleaned.len() / 2)
        .filter_map(|i| u8::from_str_radix(&cleaned[i * 2..i * 2 + 2], 16).ok())
        .collect()
}

fn base64_decode(s: &str) -> Vec<u8> {
    let cleaned: Vec<u8> = s.bytes().filter(|b| !b"= \r\n\t".contains(b)).collect();
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits = 0;
    for c in cleaned {
        let idx = match T.iter().position(|x| *x == c) {
            Some(i) => i as u32,
            None => continue,
        };
        buf = (buf << 6) | idx;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    out
}

fn match_size(m: &Matcher, text: &str) -> (bool, Vec<String>) {
    let len = text.len() as i64;
    let results: Vec<bool> = m.size.iter().map(|s| len == *s).collect();
    let hits = m
        .size
        .iter()
        .filter(|s| len == **s)
        .map(|s| format!("size={s}"))
        .collect();
    (combine(&results, &m.condition), hits)
}

fn match_status(m: &Matcher, response: &HttpResponse) -> (bool, Vec<String>) {
    let code = response.status as i64;
    let results: Vec<bool> = m.status.iter().map(|s| code == *s).collect();
    let hits = m
        .status
        .iter()
        .filter(|s| code == **s)
        .map(|s| s.to_string())
        .collect();
    (combine(&results, &m.condition), hits)
}

fn match_dsl(m: &Matcher, ctx: &Context) -> (bool, Vec<String>) {
    let mut results = Vec::new();
    let mut hits = Vec::new();
    for expr in &m.dsl {
        let ok = dsl::evaluate(expr, ctx);
        if ok {
            hits.push(expr.clone());
        }
        results.push(ok);
    }
    (combine(&results, &m.condition), hits)
}

/// 求值单个 matcher。
pub fn evaluate_matcher(m: &Matcher, response: &HttpResponse, ctx: &Context) -> (bool, Vec<String>) {
    let part = m.part.trim().to_lowercase();
    let (mut ok, hits) = match m.kind.trim().to_lowercase().as_str() {
        "status" => match_status(m, response),
        "word" => match_word(m, &String::from_utf8_lossy(&response.part(&part))),
        "regex" => match_regex(m, &String::from_utf8_lossy(&response.part(&part))),
        "binary" => match_binary(m, &response.part(&part)),
        "size" => match_size(m, &String::from_utf8_lossy(&response.part(&part))),
        "dsl" => match_dsl(m, ctx),
        _ => (false, Vec::new()),
    };
    if m.negative {
        ok = !ok;
    }
    (ok, hits)
}

/// 对一条响应执行全部 matcher，按 matchers-condition 组合。
pub fn evaluate_matchers(
    matchers: &[Matcher],
    condition: &str,
    response: &HttpResponse,
    ctx: &Context,
) -> MatchResult {
    if matchers.is_empty() {
        return MatchResult {
            matched: false,
            detail: "模板未定义 matcher".into(),
            ..Default::default()
        };
    }
    let mut booleans = Vec::new();
    let mut hits = Vec::new();
    let mut labels = Vec::new();
    let mut errors = Vec::new();
    for m in matchers {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            evaluate_matcher(m, response, ctx)
        })) {
            Ok((ok, h)) => {
                booleans.push(ok);
                if ok {
                    labels.push(m.label());
                    if !h.is_empty() {
                        hits.push((m.label(), h));
                    }
                }
            }
            Err(_) => {
                booleans.push(false);
                errors.push(m.label());
            }
        }
    }
    let matched = combine(&booleans, condition);
    let all_internal = matchers.iter().all(|m| m.internal);
    let mut detail = if matched {
        if all_internal {
            "命中（全部为 internal matcher）".into()
        } else {
            format!("命中：{}", labels.join(", "))
        }
    } else if errors.is_empty() {
        if condition.eq_ignore_ascii_case("and") {
            "未命中：条件不满足".to_string()
        } else {
            "未命中".to_string()
        }
    } else {
        format!("求值异常：{}", errors.join(", "))
    };
    if matched && detail.starts_with("命中：") && !hits.is_empty() {
        let parts: Vec<String> = hits.iter().map(|(k, v)| format!("{k} → {}", v.join(", "))).collect();
        detail = format!("命中：{}", parts.join("; "));
    }
    MatchResult {
        matched,
        // 把组合策略写进标签，结果页能看出这条命中是 and 还是 or 组合出来的
        matcher_name: if labels.is_empty() {
            String::new()
        } else if condition.eq_ignore_ascii_case("and") {
            format!("{} (and)", labels.join(", "))
        } else {
            labels.join(", ")
        },
        detail,
    }
}

// ---------- extractors ----------

fn dedupe(values: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for v in values {
        if seen.insert(v.clone()) {
            out.push(v);
        }
    }
    out
}

fn extract_regex(e: &Extractor, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for pattern in &e.regex {
        let re = match RegexBuilder::new(pattern).case_insensitive(e.case_insensitive).build() {
            Ok(re) => re,
            Err(_) => continue,
        };
        for caps in re.captures_iter(text) {
            let group = e.group.max(0) as usize;
            if let Some(m) = caps.get(group) {
                out.push(m.as_str().to_string());
            }
        }
    }
    dedupe(out)
}

fn extract_kval(e: &Extractor, response: &HttpResponse) -> Vec<String> {
    let mut out = Vec::new();
    for key in &e.kval {
        let key_lower = key.trim().to_lowercase();
        for (k, v) in &response.headers {
            if k.to_lowercase() == key_lower || k.to_lowercase().contains(&key_lower) {
                out.push(v.clone());
            }
        }
        let target = if e.part.eq_ignore_ascii_case("header") {
            response.header_text()
        } else {
            response.body_text()
        };
        for line in target.lines() {
            let lower = line.to_lowercase();
            if let Some(idx) = lower.find(&key_lower) {
                let rest = &line[idx + key_lower.len()..];
                let trimmed = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ':' || c == '=');
                if !trimmed.trim().is_empty() && trimmed.len() < rest.len() {
                    out.push(trimmed.trim().to_string());
                }
            }
        }
    }
    dedupe(out)
}

fn split_top_level(expr: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for c in expr.chars() {
        match c {
            '[' | '(' => {
                depth += 1;
                cur.push(c);
            }
            ']' | ')' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn json_walk(data: &serde_json::Value, path: &str) -> Vec<serde_json::Value> {
    let mut current = vec![data.clone()];
    let trimmed = path.trim();
    let trimmed = if trimmed == "." { "" } else { trimmed };
    for token in trimmed.split('.').filter(|t| !t.is_empty()) {
        let mut next = Vec::new();
        let (name, is_array, index) = parse_json_token(token);
        for item in &current {
            let base = if name.is_empty() {
                Some(item.clone())
            } else {
                item.get(&name).cloned()
            };
            if let Some(base) = base {
                if is_array {
                    match index {
                        Some(i) => {
                            if let Some(v) = base.get(i) {
                                next.push(v.clone());
                            }
                        }
                        None => match &base {
                            serde_json::Value::Array(items) => next.extend(items.clone()),
                            other => next.push(other.clone()),
                        },
                    }
                } else {
                    next.push(base);
                }
            }
        }
        current = next;
    }
    current
}

fn parse_json_token(token: &str) -> (String, bool, Option<usize>) {
    let mut name = token.to_string();
    let mut is_array = false;
    let mut index = None;
    if let Some(pos) = token.find('[') {
        name = token[..pos].to_string();
        is_array = true;
        let inside = token[pos + 1..].trim_end_matches(']').trim();
        if !inside.is_empty() {
            index = inside.parse::<usize>().ok();
        }
    }
    if name == "$" {
        name.clear();
    }
    (name, is_array, index)
}

fn extract_json(e: &Extractor, text: &str) -> Vec<String> {
    let data: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    for expr in &e.json {
        for part in split_top_level(expr) {
            for v in json_walk(&data, &part) {
                out.push(match v {
                    serde_json::Value::String(s) => s,
                    other => other.to_string(),
                });
            }
        }
    }
    dedupe(out)
}

fn extract_dsl(e: &Extractor, ctx: &Context) -> Vec<String> {
    let mut out = Vec::new();
    for expr in &e.dsl {
        if let Ok(v) = dsl::evaluate_safe(expr, ctx) {
            out.push(v.text());
        }
    }
    dedupe(out)
}

/// 执行全部 extractor，返回 `{名称: [值, ...]}`。
pub fn run_extractors(
    extractors: &[Extractor],
    response: &HttpResponse,
    ctx: &Context,
) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for e in extractors {
        let values = match e.kind.trim().to_lowercase().as_str() {
            "regex" => extract_regex(e, &String::from_utf8_lossy(&response.part(&e.part))),
            "kval" => extract_kval(e, response),
            "json" => extract_json(e, &response.body_text()),
            "dsl" => extract_dsl(e, ctx),
            _ => Vec::new(),
        };
        if values.is_empty() {
            continue;
        }
        let label = e.label();
        if let Some(slot) = out.iter_mut().find(|(k, _)| k == &label) {
            slot.1.extend(values);
        } else {
            out.push((label, values));
        }
    }
    out
}
