//! 数据层。
//!
//! 原版用 SQLite；这里换成纯 Rust 的 redb（无需 C 编译器，同样具备事务与
//! 索引），表与字段语义保持一致：
//!   * `templates`  POC 模板库（以 template id 为唯一键，导入自动去重）
//!   * `runs`       扫描任务记录
//!   * `results`    命中结果（含完整请求/响应报文）
//!   * `settings`   键值配置

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::TimeZone;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

use crate::model::PocTemplate;

const TEMPLATES: TableDefinition<&str, &str> = TableDefinition::new("templates");
const TEMPLATE_META: TableDefinition<&str, &str> = TableDefinition::new("template_meta");
const RUNS: TableDefinition<u64, &str> = TableDefinition::new("runs");
const RESULTS: TableDefinition<u64, &str> = TableDefinition::new("results");
const SETTINGS: TableDefinition<&str, &str> = TableDefinition::new("settings");
const COUNTERS: TableDefinition<&str, u64> = TableDefinition::new("counters");
const FILE_CACHE: TableDefinition<&str, &str> = TableDefinition::new("file_cache");

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TemplateRow {
    pub id: String,
    pub name: String,
    pub severity: String,
    pub author: String,
    pub tags: String,
    pub description: String,
    pub reference: String,
    pub source: String,
    pub requests: i64,
    pub matchers: i64,
    pub extractors: i64,
    pub runnable: bool,
    pub updated_at: f64,
}

impl TemplateRow {
    pub fn updated_text(&self) -> String {
        chrono::Local
            .timestamp_opt(self.updated_at as i64, 0)
            .single()
            .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ResultRow {
    pub id: u64,
    pub run_id: u64,
    pub template_id: String,
    pub template_name: String,
    pub severity: String,
    pub target: String,
    pub url: String,
    pub matcher: String,
    pub detail: String,
    pub status_code: i64,
    pub content_length: i64,
    pub elapsed_ms: f64,
    pub extracted: String,
    pub request_raw: String,
    pub response_raw: String,
    pub oob: String,
    pub created_at: f64,
}

impl ResultRow {
    pub fn time_text(&self) -> String {
        chrono::Local
            .timestamp_opt(self.created_at as i64, 0)
            .single()
            .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RunRow {
    pub id: u64,
    pub name: String,
    pub targets: String,
    pub template_ids: String,
    pub status: String,
    pub total: i64,
    pub done: i64,
    pub hits: i64,
    pub requests: i64,
    pub errors: i64,
    pub elapsed: f64,
    pub started_at: f64,
    pub finished_at: f64,
}

impl RunRow {
    pub fn started_text(&self) -> String {
        chrono::Local
            .timestamp_opt(self.started_at as i64, 0)
            .single()
            .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default()
    }
}

pub struct PocStore {
    db: Arc<Database>,
}

impl PocStore {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let db = Database::create(path).map_err(|e| format!("打开数据库失败：{e}"))?;
        let store = Self { db: Arc::new(db) };
        store.ensure_tables()?;
        Ok(store)
    }

    fn ensure_tables(&self) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let _ = w.open_table(TEMPLATES).map_err(|e| e.to_string())?;
            let _ = w.open_table(TEMPLATE_META).map_err(|e| e.to_string())?;
            let _ = w.open_table(RUNS).map_err(|e| e.to_string())?;
            let _ = w.open_table(RESULTS).map_err(|e| e.to_string())?;
            let _ = w.open_table(SETTINGS).map_err(|e| e.to_string())?;
            let _ = w.open_table(COUNTERS).map_err(|e| e.to_string())?;
            let _ = w.open_table(FILE_CACHE).map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    fn bump(&self, key: &str) -> Result<u64, String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        let value = {
            let mut table = w.open_table(COUNTERS).map_err(|e| e.to_string())?;
            let current = table.get(key).ok().flatten().map(|v| v.value()).unwrap_or(0);
            let next = current + 1;
            table.insert(key, next).map_err(|e| e.to_string())?;
            next
        };
        w.commit().map_err(|e| e.to_string())?;
        Ok(value)
    }

    // ---------- 模板 ----------

    pub fn template_version(&self) -> u64 {
        let r = match self.db.begin_read() {
            Ok(r) => r,
            Err(_) => return 0,
        };
        match r.open_table(COUNTERS) {
            Ok(t) => t.get("template_version").ok().flatten().map(|v| v.value()).unwrap_or(0),
            Err(_) => 0,
        }
    }

    /// 写入模板，返回 true 表示新插入。
    pub fn upsert_template(&self, template: &PocTemplate) -> bool {
        self.upsert_templates(&[template.clone()]).0 == 1
    }

    /// 批量写入，返回 (新增数, 更新数)。
    pub fn upsert_templates(&self, templates: &[PocTemplate]) -> (usize, usize) {
        if templates.is_empty() {
            return (0, 0);
        }
        let now = chrono::Local::now().timestamp_millis() as f64 / 1000.0;
        let mut new_count = 0usize;
        let mut updated = 0usize;
        let w = match self.db.begin_write() {
            Ok(w) => w,
            Err(_) => return (0, 0),
        };
        {
            let mut full = match w.open_table(TEMPLATES) {
                Ok(t) => t,
                Err(_) => return (0, 0),
            };
            let mut meta = match w.open_table(TEMPLATE_META) {
                Ok(t) => t,
                Err(_) => return (0, 0),
            };
            for t in templates {
                let existed = meta.get(t.id.as_str()).ok().flatten().is_some();
                let row = TemplateRow {
                    id: t.id.clone(),
                    name: t.name(),
                    severity: t.severity(),
                    author: t.info.author_text(),
                    tags: t.info.tag_text(),
                    description: t.info.description.clone(),
                    reference: t.info.reference.join("\n"),
                    source: t.source_path.clone(),
                    requests: t.requests.len() as i64,
                    matchers: t.matcher_count() as i64,
                    extractors: t.extractor_count() as i64,
                    runnable: t.is_runnable(),
                    updated_at: now,
                };
                if let (Ok(full_json), Ok(meta_json)) = (
                    serde_json::to_string(t),
                    serde_json::to_string(&row),
                ) {
                    if full.insert(t.id.as_str(), full_json.as_str()).is_ok() {
                        if meta.insert(t.id.as_str(), meta_json.as_str()).is_ok() {
                            if existed {
                                updated += 1;
                            } else {
                                new_count += 1;
                            }
                        }
                    }
                }
            }
        }
        if w.commit().is_err() {
            return (0, 0);
        }
        let _ = self.bump("template_version");
        (new_count, updated)
    }

    pub fn known_ids(&self) -> HashSet<String> {
        let mut out = HashSet::new();
        if let Ok(r) = self.db.begin_read() {
            if let Ok(t) = r.open_table(TEMPLATE_META) {
                for item in t.iter().into_iter().flatten().flatten() {
                    out.insert(item.0.value().to_string());
                }
            }
        }
        out
    }

    pub fn count(&self) -> usize {
        self.known_ids().len()
    }

    pub fn runnable_count(&self) -> usize {
        let mut n = 0;
        if let Ok(r) = self.db.begin_read() {
            if let Ok(t) = r.open_table(TEMPLATE_META) {
                for item in t.iter().into_iter().flatten().flatten() {
                    if let Ok(row) = serde_json::from_str::<TemplateRow>(item.1.value()) {
                        if row.runnable {
                            n += 1;
                        }
                    }
                }
            }
        }
        n
    }

    pub fn list_templates(
        &self,
        search: &str,
        severity: Option<&str>,
        limit: usize,
    ) -> Vec<TemplateRow> {
        let mut rows = Vec::new();
        let needle = search.trim().to_lowercase();
        if let Ok(r) = self.db.begin_read() {
            if let Ok(t) = r.open_table(TEMPLATE_META) {
                for item in t.iter().into_iter().flatten().flatten() {
                    let row: TemplateRow = match serde_json::from_str(item.1.value()) {
                        Ok(v) => v,
                        Err(_) => continue,
                    };
                    if let Some(sev) = severity {
                        if !sev.is_empty() && row.severity != sev {
                            continue;
                        }
                    }
                    if !needle.is_empty() {
                        let hay = format!(
                            "{} {} {} {} {}",
                            row.id, row.name, row.tags, row.author, row.description
                        )
                        .to_lowercase();
                        if !hay.contains(&needle) {
                            continue;
                        }
                    }
                    rows.push(row);
                }
            }
        }
        rows.sort_by(|a, b| b.updated_at.partial_cmp(&a.updated_at).unwrap_or(std::cmp::Ordering::Equal));
        rows.truncate(limit);
        rows
    }

    pub fn get_template(&self, id: &str) -> Option<PocTemplate> {
        let r = self.db.begin_read().ok()?;
        let t = r.open_table(TEMPLATES).ok()?;
        let guard = t.get(id).ok()??;
        serde_json::from_str(guard.value()).ok()
    }

    pub fn delete_template(&self, id: &str) {
        let w = match self.db.begin_write() {
            Ok(w) => w,
            Err(_) => return,
        };
        {
            if let Ok(mut t) = w.open_table(TEMPLATES) {
                let _ = t.remove(id);
            }
            if let Ok(mut t) = w.open_table(TEMPLATE_META) {
                let _ = t.remove(id);
            }
        }
        if w.commit().is_ok() {
            let _ = self.bump("template_version");
            // 删掉模板后指纹缓存必须失效，否则再导入同一目录会被当成“没变”
            self.clear_file_cache();
        }
    }

    /// 批量删除模板（只清一次指纹缓存）。
    pub fn delete_templates(&self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let w = match self.db.begin_write() {
            Ok(w) => w,
            Err(_) => return,
        };
        {
            if let Ok(mut t) = w.open_table(TEMPLATES) {
                for id in ids {
                    let _ = t.remove(id.as_str());
                }
            }
            if let Ok(mut t) = w.open_table(TEMPLATE_META) {
                for id in ids {
                    let _ = t.remove(id.as_str());
                }
            }
        }
        if w.commit().is_ok() {
            let _ = self.bump("template_version");
            self.clear_file_cache();
        }
    }

    pub fn clear_templates(&self) {
        let w = match self.db.begin_write() {
            Ok(w) => w,
            Err(_) => return,
        };
        {
            if let Ok(mut t) = w.open_table(TEMPLATES) {
                let mut keys: Vec<String> = Vec::new();
                if let Ok(it) = t.iter() {
                    for item in it.flatten() {
                        keys.push(item.0.value().to_string());
                    }
                }
                for k in keys {
                    let _ = t.remove(k.as_str());
                }
            }
            if let Ok(mut t) = w.open_table(TEMPLATE_META) {
                let mut keys: Vec<String> = Vec::new();
                if let Ok(it) = t.iter() {
                    for item in it.flatten() {
                        keys.push(item.0.value().to_string());
                    }
                }
                for k in keys {
                    let _ = t.remove(k.as_str());
                }
            }
        }
        if w.commit().is_ok() {
            let _ = self.bump("template_version");
            self.clear_file_cache();
        }
    }

    /// 按 id 取出一批模板（扫描时用）。
    pub fn templates_by_ids(&self, ids: &[String]) -> Vec<PocTemplate> {
        let mut out = Vec::new();
        if let Ok(r) = self.db.begin_read() {
            if let Ok(t) = r.open_table(TEMPLATES) {
                for id in ids {
                    if let Ok(Some(guard)) = t.get(id.as_str()) {
                        if let Ok(v) = serde_json::from_str::<PocTemplate>(guard.value()) {
                            out.push(v);
                        }
                    }
                }
            }
        }
        out
    }

    // ---------- 任务 ----------

    pub fn create_run(&self, run: &RunRow) -> u64 {
        let id = self.bump("run_seq").unwrap_or(1);
        let mut row = run.clone();
        row.id = id;
        if row.started_at == 0.0 {
            row.started_at = chrono::Local::now().timestamp_millis() as f64 / 1000.0;
        }
        self.save_run(&row);
        id
    }

    pub fn save_run(&self, run: &RunRow) {
        if let Ok(w) = self.db.begin_write() {
            if let Ok(json) = serde_json::to_string(run) {
                if let Ok(mut t) = w.open_table(RUNS) {
                    let _ = t.insert(run.id, json.as_str());
                }
            }
            let _ = w.commit();
        }
    }

    pub fn list_runs(&self) -> Vec<RunRow> {
        let mut out = Vec::new();
        if let Ok(r) = self.db.begin_read() {
            if let Ok(t) = r.open_table(RUNS) {
                for item in t.iter().into_iter().flatten().flatten() {
                    if let Ok(v) = serde_json::from_str::<RunRow>(item.1.value()) {
                        out.push(v);
                    }
                }
            }
        }
        out.sort_by(|a, b| b.id.cmp(&a.id));
        out
    }

    // ---------- 结果 ----------

    pub fn add_result(&self, run_id: u64, mut row: ResultRow) -> u64 {
        let id = self.bump("result_seq").unwrap_or(1);
        row.id = id;
        row.run_id = run_id;
        if row.created_at == 0.0 {
            row.created_at = chrono::Local::now().timestamp_millis() as f64 / 1000.0;
        }
        if let Ok(w) = self.db.begin_write() {
            if let Ok(json) = serde_json::to_string(&row) {
                if let Ok(mut t) = w.open_table(RESULTS) {
                    let _ = t.insert(id, json.as_str());
                }
            }
            let _ = w.commit();
        }
        id
    }

    pub fn list_results(&self, run_id: Option<u64>) -> Vec<ResultRow> {
        let mut out = Vec::new();
        if let Ok(r) = self.db.begin_read() {
            if let Ok(t) = r.open_table(RESULTS) {
                for item in t.iter().into_iter().flatten().flatten() {
                    if let Ok(v) = serde_json::from_str::<ResultRow>(item.1.value()) {
                        if let Some(want) = run_id {
                            if v.run_id != want {
                                continue;
                            }
                        }
                        out.push(v);
                    }
                }
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    pub fn clear_results(&self) {
        if let Ok(w) = self.db.begin_write() {
            if let Ok(mut t) = w.open_table(RESULTS) {
                let mut keys: Vec<u64> = Vec::new();
                if let Ok(it) = t.iter() {
                    for item in it.flatten() {
                        keys.push(item.0.value());
                    }
                }
                for k in keys {
                    let _ = t.remove(k);
                }
            }
            let _ = w.commit();
        }
    }

    // ---------- 文件指纹缓存 ----------

    /// 读取全部文件指纹（路径 -> (mtime_ns, size)）。
    pub fn file_cache(&self) -> std::collections::HashMap<String, (i64, i64)> {
        let mut out = std::collections::HashMap::new();
        if let Ok(r) = self.db.begin_read() {
            if let Ok(t) = r.open_table(FILE_CACHE) {
                for item in t.iter().into_iter().flatten().flatten() {
                    let key = item.0.value().to_string();
                    let raw = item.1.value();
                    let mut it = raw.split('|');
                    let mtime = it.next().and_then(|v| v.parse::<i64>().ok());
                    let size = it.next().and_then(|v| v.parse::<i64>().ok());
                    if let (Some(m), Some(sz)) = (mtime, size) {
                        out.insert(key, (m, sz));
                    }
                }
            }
        }
        out
    }

    /// 批量写回文件指纹（单事务）。
    pub fn save_file_cache(&self, entries: &[(String, i64, i64)]) {
        if entries.is_empty() {
            return;
        }
        if let Ok(w) = self.db.begin_write() {
            if let Ok(mut t) = w.open_table(FILE_CACHE) {
                for (path, mtime, size) in entries {
                    let value = format!("{mtime}|{size}");
                    let _ = t.insert(path.as_str(), value.as_str());
                }
            }
            let _ = w.commit();
        }
    }

    pub fn clear_file_cache(&self) {
        if let Ok(w) = self.db.begin_write() {
            if let Ok(mut t) = w.open_table(FILE_CACHE) {
                let mut keys: Vec<String> = Vec::new();
                if let Ok(it) = t.iter() {
                    for item in it.flatten() {
                        keys.push(item.0.value().to_string());
                    }
                }
                for k in keys {
                    let _ = t.remove(k.as_str());
                }
            }
            let _ = w.commit();
        }
    }

    // ---------- 设置 ----------

    #[allow(dead_code)]
    pub fn get_setting(&self, key: &str) -> Option<String> {
        let r = self.db.begin_read().ok()?;
        let t = r.open_table(SETTINGS).ok()?;
        let guard = t.get(key).ok()??;
        Some(guard.value().to_string())
    }

    pub fn set_setting(&self, key: &str, value: &str) {
        if let Ok(w) = self.db.begin_write() {
            if let Ok(mut t) = w.open_table(SETTINGS) {
                let _ = t.insert(key, value);
            }
            let _ = w.commit();
        }
    }

    pub fn all_settings(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if let Ok(r) = self.db.begin_read() {
            if let Ok(t) = r.open_table(SETTINGS) {
                for item in t.iter().into_iter().flatten().flatten() {
                    out.push((item.0.value().to_string(), item.1.value().to_string()));
                }
            }
        }
        out
    }
}

/// 数据目录：程序同级的 `data/`，与原版一致。
pub fn default_data_dir() -> PathBuf {
    // macOS：.app 里的可执行文件位于 Contents/MacOS/，数据写进 bundle 会被签名校验拦下，
    // 改放 ~/Library/Application Support/PocScan。
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join("Library/Application Support/PocScan");
    }
    let mut dir = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    dir.pop();
    dir.push("data");
    dir
}

pub fn default_db_path() -> PathBuf {
    default_data_dir().join("pocscan.db")
}
