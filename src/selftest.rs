//! 内置自检：`PocScan.exe --selftest`
//!
//! 起一个本地 HTTP 服务，导入内置示例模板并跑一次真实扫描，
//! 覆盖 YAML 解析、DSL 求值、HTTP 请求、matcher / extractor、结果落库。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc};

use crate::engine::{ScanEvent, ScanOptions};
use crate::store::PocStore;

const BODY: &str = "hello selftest secret-token-42 /admin/ panel";

fn sample(id: &str, sev: &str, matcher_yaml: &str) -> String {
    format!(
        r#"id: {id}
info:
  name: Selftest {id}
  author: selftest
  severity: {sev}
  description: 自检用模板
  tags: selftest,demo
http:
  - method: GET
    path:
      - "{{{{BaseURL}}}}/"
    matchers:
{matcher_yaml}
"#
    )
}

fn handle(mut stream: TcpStream) {
    let mut buf = [0u8; 4096];
    let _ = stream.read(&mut buf);
    let head = format!(
        "HTTP/1.1 200 OK\r\nServer: selftest/1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\
         X-Selftest: yes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        BODY.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(BODY.as_bytes());
    let _ = stream.flush();
}

/// 导入性能基准：`PocScan.exe --bench-import <目录>`。
pub fn bench_import(dir: &str, db_override: Option<&str>) -> i32 {
    use std::time::Instant;
    let path = PathBuf::from(dir);
    if !path.is_dir() {
        println!("目录不存在：{dir}");
        return 1;
    }
    let store_path = match db_override {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p.trim()),
        _ => std::env::temp_dir().join("pocscan-bench.db"),
    };
    let _ = std::fs::remove_file(&store_path);
    let store = match PocStore::open(&store_path) {
        Ok(s) => s,
        Err(e) => {
            println!("打开基准数据库失败：{e}");
            return 1;
        }
    };
    let known = store.known_ids();
    let t0 = Instant::now();
    let preview = match crate::model::scan_dir_for_import(&path, &known, true, |_d, _t| {}) {
        Ok(p) => p,
        Err(e) => {
            println!("扫描目录失败：{e}");
            return 1;
        }
    };
    let parse_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!("准备写入 {} 条到 {}", preview.templates.len(), store_path.display());
    let t1 = Instant::now();
    let (new_count, updated) = store.upsert_templates(&preview.templates);
    println!("模板写入完成 {:.0} ms", t1.elapsed().as_secs_f64() * 1000.0);
    store.save_file_cache(&preview.fingerprints);
    println!("指纹写入完成 {:.0} ms", t1.elapsed().as_secs_f64() * 1000.0);
    let store_ms = t1.elapsed().as_secs_f64() * 1000.0;

    // 第二次导入（应全部命中指纹缓存）
    let cache = store.file_cache();
    let t2 = Instant::now();
    let reparse = crate::model::scan_dir_for_import_cached(
        &path,
        &store.known_ids(),
        true,
        Some(&cache),
        |_d, _t| {},
    );
    let reimport_ms = t2.elapsed().as_secs_f64() * 1000.0;
    let reimport_skipped = reparse.as_ref().map(|p| p.skipped_unchanged).unwrap_or(0);
    println!("== 导入基准 ==");
    println!("目录：{dir}");
    println!(
        "文件 {} 个 / 解析成功 {} / 批次内重复 {} / 失败 {}",
        preview.yaml_files,
        preview.unique_count(),
        preview.duplicate_in_batch,
        preview.failures.len()
    );
    println!("新增 {new_count}，覆盖 {updated}");
    println!("解析耗时 {parse_ms:.0} ms，入库耗时 {store_ms:.0} ms，合计 {:.2} s", (parse_ms + store_ms) / 1000.0);
    println!(
        "吞吐 {:.0} 文件/秒",
        preview.yaml_files as f64 / ((parse_ms + store_ms) / 1000.0).max(0.001)
    );
    println!(
        "二次导入（指纹缓存）：跳过 {reimport_skipped} 个文件，耗时 {reimport_ms:.0} ms（{:.1}x 加速）",
        if reimport_ms > 0.0 { (parse_ms + store_ms) / reimport_ms } else { 0.0 }
    );
    for (file, err) in preview.failures.iter().take(5) {
        println!("失败样例：{file} — {err}");
    }
    0
}

pub fn run(port: u16) -> i32 {
    // 以 windows 子系统编译时没有控制台，所以同时把结果写进文件
    let mut lines: Vec<String> = Vec::new();
    macro_rules! say {
        ($($arg:tt)*) => {{
            let text = format!($($arg)*);
            println!("{}", text);
            lines.push(text);
        }};
    }
    let mut checks: Vec<(String, bool, String)> = Vec::new();
    let push = |name: &str, ok: bool, detail: String, checks: &mut Vec<(String, bool, String)>| {
        checks.push((name.to_string(), ok, detail));
    };

    // 1) 本地服务
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            say!("自检失败：无法监听 127.0.0.1:{port}（{e}）");
            return 1;
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = stop.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            if stop_srv.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            if let Ok(s) = conn {
                std::thread::spawn(move || handle(s));
            }
        }
    });
    push("本地 HTTP 服务", true, format!("127.0.0.1:{port}"), &mut checks);

    // 2) 写模板文件
    let dir: PathBuf = std::env::temp_dir().join(format!("pocscan-selftest-{port}"));
    let _ = std::fs::remove_dir_all(&dir);
    if std::fs::create_dir_all(&dir).is_err() {
        say!("自检失败：无法创建临时目录 {dir:?}");
        return 1;
    }
    let files = [
        (
            "selftest-word.yaml",
            sample(
                "selftest-word",
                "high",
                "      - type: word\n        words:\n          - \"secret-token-42\"",
            ),
        ),
        (
            "selftest-status.yaml",
            sample(
                "selftest-status",
                "low",
                "      - type: status\n        status:\n          - 200",
            ),
        ),
        (
            "selftest-dsl.yaml",
            sample(
                "selftest-dsl",
                "medium",
                "      - type: dsl\n        dsl:\n          - \"contains(body, 'selftest') && status_code == 200\"",
            ),
        ),
    ];
    for (name, text) in &files {
        let _ = std::fs::write(dir.join(name), text);
    }
    push("写入示例模板", true, format!("{} 个文件", files.len()), &mut checks);

    // 3) 解析入库
    let mut parsed = Vec::new();
    let mut parse_errs = Vec::new();
    for (name, _) in &files {
        match crate::model::parse_template_file(&dir.join(name)) {
            Ok(t) => parsed.push(t),
            Err(e) => parse_errs.push(format!("{name}: {e}")),
        }
    }
    push(
        "YAML 解析",
        parse_errs.is_empty() && parsed.len() == files.len(),
        if parse_errs.is_empty() {
            format!("{} 个模板通过", parsed.len())
        } else {
            parse_errs.join("; ")
        },
        &mut checks,
    );
    let runnable = parsed.iter().filter(|t| t.is_runnable()).count();
    push("模板可执行性", runnable == parsed.len(), format!("{runnable}/{} 可执行", parsed.len()), &mut checks);

    let db_path = dir.join("selftest.db");
    let store = match PocStore::open(&db_path) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            say!("自检失败：{e}");
            return 1;
        }
    };
    let (new_count, _updated) = store.upsert_templates(&parsed);
    let roundtrip = store
        .get_template("selftest-word")
        .map(|t| t.requests.len())
        .unwrap_or(0);
    push(
        "入库与回读",
        new_count == parsed.len() && roundtrip == 1,
        format!("新增 {new_count}，回读请求数 {roundtrip}"),
        &mut checks,
    );

    // 4) 扫描
    let mut options = ScanOptions::default();
    options.concurrency = 4;
    options.rate_limit = 0;
    options.timeout = 5.0;
    options.retries = 0;
    options.oob_enabled = false;
    options.expand_scheme = true;

    let templates = store.templates_by_ids(
        &parsed.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
    );
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let handle = crate::engine::start_scan(
        vec![format!("http://127.0.0.1:{port}")],
        templates,
        options,
        None,
        tx,
        cancel,
    );
    let mut hits = 0usize;
    let mut hit_list: Vec<crate::engine::ScanHit> = Vec::new();
    let mut summary = None;
    while let Ok(ev) = rx.recv() {
        match ev {
            ScanEvent::Hit(h) => {
                hits += 1;
                hit_list.push(*h);
            }
            ScanEvent::Finished(s) => {
                summary = Some(*s);
                break;
            }
            _ => {}
        }
    }
    let summary = match summary {
        Some(s) => s,
        None => {
            let _ = handle.join();
            say!("自检失败：扫描未返回结果");
            return 1;
        }
    };
    push(
        "扫描命中",
        summary.hit_count >= 2,
        format!(
            "命中 {} 条 / 请求 {} 次 / 耗时 {:.2}s",
            summary.hit_count, summary.request_count, summary.elapsed
        ),
        &mut checks,
    );
    push(
        "事件流",
        hits == summary.hit_count,
        format!("实时事件 {hits} 条"),
        &mut checks,
    );

    // 4b) 命中落库
    let run_id = store.create_run(&crate::store::RunRow {
        id: 0,
        name: "自检任务".into(),
        targets: format!("127.0.0.1:{port}"),
        template_ids: String::new(),
        status: "已完成".into(),
        total: summary.total_jobs as i64,
        done: summary.finished_jobs as i64,
        hits: summary.hit_count as i64,
        requests: summary.request_count as i64,
        errors: summary.error_count as i64,
        elapsed: summary.elapsed,
        started_at: 0.0,
        finished_at: 0.0,
    });
    for h in &hit_list {
        store.add_result(
            run_id,
            crate::store::ResultRow {
                id: 0,
                run_id,
                template_id: h.template_id.clone(),
                template_name: h.template_name.clone(),
                severity: h.severity.clone(),
                target: h.target.clone(),
                url: h.url.clone(),
                matcher: h.matcher_name.clone(),
                detail: h.detail.clone(),
                status_code: h.status_code,
                content_length: h.content_length,
                elapsed_ms: h.elapsed_ms,
                extracted: h.extracted_text(),
                request_raw: h.request_raw.clone(),
                response_raw: h.response_raw.clone(),
                oob: h.oob_records.join("\n"),
                created_at: h.timestamp,
            },
        );
    }
    let saved = store.list_results(Some(run_id));
    push(
        "命中落库",
        saved.len() == hit_list.len() && !saved.is_empty(),
        format!("写入 {} 条，读回 {} 条", hit_list.len(), saved.len()),
        &mut checks,
    );

    // 4c) 三种导出
    let csv_path = dir.join("selftest.csv");
    let xlsx_path = dir.join("selftest.xlsx");
    let docx_path = dir.join("selftest.docx");
    let csv_ok = crate::report::export_csv(&csv_path, &saved).is_ok()
        && std::fs::metadata(&csv_path).map(|m| m.len() > 100).unwrap_or(false);
    let xlsx_ok = crate::report::export_xlsx(&xlsx_path, &saved, "自检结果").is_ok()
        && std::fs::metadata(&xlsx_path).map(|m| m.len() > 1000).unwrap_or(false);
    let docx_ok = crate::report::export_docx(&docx_path, &saved, "自检结果", true).is_ok()
        && std::fs::metadata(&docx_path).map(|m| m.len() > 1000).unwrap_or(false);
    push(
        "报告导出",
        csv_ok && xlsx_ok && docx_ok,
        format!(
            "CSV {} / XLSX {} / DOCX {}",
            if csv_ok { "OK" } else { "失败" },
            if xlsx_ok { "OK" } else { "失败" },
            if docx_ok { "OK" } else { "失败" }
        ),
        &mut checks,
    );

    // 5) DSL 单独校验
    let mut ctx = crate::dsl::Context::new();
    ctx.insert_str("body", BODY.to_string());
    ctx.insert_str("host", "127.0.0.1".to_string());
    let dsl_ok = crate::dsl::evaluate_safe(
        "contains(body,'secret') && md5('a') == '0cc175b9c0f1b6a831c399e269772661'",
        &ctx,
    )
    .map(|v| v.truthy())
    .unwrap_or(false);
    push("DSL 求值", dsl_ok, "contains / md5".to_string(), &mut checks);

    // 5b) 带外回连（local 模式）：模板主动请求本地监听端口
    let oob_port = port + 10;
    match crate::dnslog::OutOfBandCatcher::start(oob_port) {
        Ok(catcher) => {
            let oob_tpl = r#"id: selftest-oob
info:
  name: OOB selftest
  author: selftest
  severity: critical
http:
  - method: GET
    path:
      - "http://{{interactsh-url}}/"
    matchers:
      - type: word
        words:
          - "never-match-this"
"#;
            let tmp = dir.join("oob.yaml");
            let _ = std::fs::write(&tmp, oob_tpl);
            let tpl = crate::model::parse_template_file(&tmp).ok();
            let mut oob_hits = 0usize;
            let mut oob_records = 0usize;
            let mut oob_requests = 0usize;
            let mut oob_errors = 0usize;
            let mut oob_err_list: Vec<String> = Vec::new();
            let probe = std::sync::Arc::new(catcher);
            let probe_watch = probe.clone();
            if let Some(tpl) = tpl {
                let mut o = ScanOptions::default();
                o.concurrency = 2;
                o.rate_limit = 0;
                o.timeout = 3.0;
                o.retries = 0;
                o.oob_enabled = true;
                o.oob_mode = "local".into();
                o.oob_wait = 3.0;
                let (otx, orx) = mpsc::channel();
                let ocancel = Arc::new(AtomicBool::new(false));
                let _h = crate::engine::start_scan(
                    vec![format!("http://127.0.0.1:{port}")],
                    vec![tpl],
                    o,
                    Some(probe.clone()),
                    otx,
                    ocancel,
                );
                while let Ok(ev) = orx.recv() {
                    match ev {
                        ScanEvent::Hit(h) => {
                            oob_hits += 1;
                            oob_records += h.oob_records.len();
                        }
                        ScanEvent::Finished(sum) => {
                            oob_requests = sum.request_count;
                            oob_errors = sum.error_count;
                            oob_err_list = sum.errors.clone();
                            break;
                        }
                        _ => {}
                    }
                }
            }
            let seen = probe_watch.hits();
            push(
                "带外回连（local）",
                oob_hits >= 1 && oob_records >= 1,
                format!(
                    "命中 {oob_hits} 条 / 回连记录 {oob_records} 条 / 请求 {oob_requests} / 错误 {oob_errors} / 监听收到 {} 次；错误样例：{}",
                    seen.len(),
                    oob_err_list.first().cloned().unwrap_or_default()
                ),
                &mut checks,
            );
        }
        Err(e) => push("带外回连（local）", false, e, &mut checks),
    }

    // 6) 导出
    let rows = crate::report::build_rows(&[]);
    let export_ok = rows.is_empty();
    push("报告结构", export_ok, "build_rows 可用".to_string(), &mut checks);

    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = TcpStream::connect(("127.0.0.1", port));

    say!("== PocScan 自检 ==");
    let mut passed = 0;
    for (name, ok, detail) in &checks {
        if *ok {
            passed += 1;
        }
        say!("{} {} — {}", if *ok { "[通过]" } else { "[失败]" }, name, detail);
    }
    say!("结果：{passed}/{} 项通过", checks.len());
    let report = lines.join("\n");
    let out = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("selftest_report.txt");
    let _ = std::fs::write(&out, &report);
    if passed == checks.len() {
        0
    } else {
        1
    }
}
