//! 扫描报告导出。
//!
//! xlsx 用 rust_xlsxwriter，docx 手写最小 OOXML（zip + XML），csv 直接写
//! UTF-8 BOM。三种格式共用同一套表头与抬头信息。

use crate::store::ResultRow;
use std::io::Write;

pub const PRODUCT: &str = "PocScan";
pub const VERSION: &str = "1.0.1";

pub const HEADERS: [&str; 12] = [
    "序号",
    "时间",
    "严重级别",
    "POC ID",
    "POC 名称",
    "目标",
    "命中地址",
    "状态码",
    "响应长度",
    "耗时(ms)",
    "触发匹配器",
    "提取结果",
];

pub const SEVERITY_ORDER: [&str; 5] = ["critical", "high", "medium", "low", "unknown"];

pub fn severity_label(value: &str) -> &'static str {
    match value.to_lowercase().as_str() {
        "critical" => "严重",
        "high" => "高危",
        "medium" => "中危",
        "low" => "低危",
        "info" => "信息",
        _ => "未知",
    }
}

pub fn report_footer() -> String {
    format!("{PRODUCT} v{VERSION}")
}

fn clean(value: &str) -> String {
    value
        .chars()
        .filter(|c| {
            let v = *c as u32;
            !(v <= 0x08 || v == 0x0b || v == 0x0c || (0x0e..=0x1f).contains(&v))
        })
        .collect()
}

/// 把结果转成表格行。
pub fn build_rows(results: &[ResultRow]) -> Vec<Vec<String>> {
    results
        .iter()
        .enumerate()
        .map(|(i, r)| {
            vec![
                (i + 1).to_string(),
                r.time_text(),
                severity_label(&r.severity).to_string(),
                clean(&r.template_id),
                clean(&r.template_name),
                clean(&r.target),
                clean(&r.url),
                r.status_code.to_string(),
                r.content_length.to_string(),
                format!("{:.0}", r.elapsed_ms),
                clean(&r.matcher),
                clean(&r.extracted),
            ]
        })
        .collect()
}

fn ensure_parent(path: &std::path::Path) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
}

pub fn export_csv(path: &std::path::Path, results: &[ResultRow]) -> Result<String, String> {
    ensure_parent(path);
    let rows = build_rows(results);
    let mut text = String::new();
    text.push_str(&HEADERS.join(","));
    text.push('\n');
    for row in rows {
        let cells: Vec<String> = row
            .iter()
            .map(|c| {
                if c.contains(',') || c.contains('"') || c.contains('\n') {
                    format!("\"{}\"", c.replace('"', "\"\""))
                } else {
                    c.clone()
                }
            })
            .collect();
        text.push_str(&cells.join(","));
        text.push('\n');
    }
    // UTF-8 BOM，Excel 双击不乱码
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(text.as_bytes());
    std::fs::write(path, bytes).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

pub fn export_xlsx(
    path: &std::path::Path,
    results: &[ResultRow],
    title: &str,
) -> Result<String, String> {
    ensure_parent(path);
    let mut workbook = rust_xlsxwriter::Workbook::new();
    let ws = workbook.add_worksheet();
    ws.set_name("扫描结果").map_err(|e| e.to_string())?;

    let header_fmt = rust_xlsxwriter::Format::new()
        .set_bold()
        .set_background_color(0xDCE6F1)
        .set_border(rust_xlsxwriter::FormatBorder::Thin);
    let cell_fmt = rust_xlsxwriter::Format::new()
        .set_border(rust_xlsxwriter::FormatBorder::Thin);

    // 抬头两行
    ws.write_string(0, 0, title).map_err(|e| e.to_string())?;
    ws.write_string(
        1,
        0,
        &format!(
            "{}　生成时间：{}",
            report_footer(),
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        ),
    )
    .map_err(|e| e.to_string())?;

    let head_row = 3u32;
    for (c, h) in HEADERS.iter().enumerate() {
        ws.write_string_with_format(head_row, c as u16, *h, &header_fmt)
            .map_err(|e| e.to_string())?;
    }
    let rows = build_rows(results);
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            ws.write_string_with_format(
                head_row + 1 + r as u32,
                c as u16,
                cell,
                &cell_fmt,
            )
            .map_err(|e| e.to_string())?;
        }
    }
    for (c, width) in [6.0, 20.0, 10.0, 30.0, 34.0, 28.0, 40.0, 8.0, 10.0, 10.0, 26.0, 34.0]
        .iter()
        .enumerate()
    {
        ws.set_column_width(c as u16, *width).map_err(|e| e.to_string())?;
    }
    ws.set_freeze_panes(head_row + 1, 0).map_err(|e| e.to_string())?;

    workbook.save(path).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

fn xml_escape(text: &str) -> String {
    clean(text)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn docx_paragraph(text: &str, bold: bool, size: u32, color: &str) -> String {
    let mut run_props = String::from("<w:rPr>");
    if bold {
        run_props.push_str("<w:b/>");
    }
    if !color.is_empty() {
        run_props.push_str(&format!("<w:color w:val=\"{color}\"/>"));
    }
    if size > 0 {
        run_props.push_str(&format!("<w:sz w:val=\"{size}\"/>"));
    }
    run_props.push_str("</w:rPr>");
    let mut out = String::from("<w:p><w:r>");
    out.push_str(&run_props);
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push_str("<w:br/>");
        }
        out.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", xml_escape(line)));
    }
    out.push_str("</w:r></w:p>");
    out
}

fn docx_table(headers: &[&str], rows: &[Vec<String>], widths: &[u32]) -> String {
    let mut out = String::from(
        "<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"9360\" w:type=\"dxa\"/>\
         <w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/>\
         <w:left w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/>\
         <w:bottom w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/>\
         <w:right w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/>\
         <w:insideH w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/>\
         <w:insideV w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/></w:tblBorders></w:tblPr><w:tblGrid>",
    );
    for w in widths {
        out.push_str(&format!("<w:gridCol w:w=\"{w}\"/>"));
    }
    out.push_str("</w:tblGrid>");

    out.push_str("<w:tr>");
    for (i, h) in headers.iter().enumerate() {
        out.push_str(&docx_cell(h, true, widths.get(i).copied().unwrap_or(900)));
    }
    out.push_str("</w:tr>");
    for row in rows {
        out.push_str("<w:tr>");
        for (i, cell) in row.iter().enumerate() {
            out.push_str(&docx_cell(cell, false, widths.get(i).copied().unwrap_or(900)));
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl>");
    out
}

fn docx_cell(text: &str, header: bool, width: u32) -> String {
    let mut props = format!("<w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/>");
    if header {
        props.push_str("<w:shd w:val=\"clear\" w:fill=\"DCE6F1\"/>");
    }
    props.push_str("</w:tcPr><w:p><w:r><w:rPr>");
    if header {
        props.push_str("<w:b/>");
    }
    props.push_str("<w:sz w:val=\"18\"/></w:rPr>");
    props.push_str(&format!(
        "<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:tc>",
        xml_escape(text)
    ));
    props
}

pub fn export_docx(
    path: &std::path::Path,
    results: &[ResultRow],
    title: &str,
    include_payloads: bool,
) -> Result<String, String> {
    ensure_parent(path);
    let rows = build_rows(results);

    let mut body = String::new();
    body.push_str(&format!(
        "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/>\
         <w:sz w:val=\"44\"/><w:color w:val=\"1F4E79\"/></w:rPr>\
         <w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
        xml_escape(title)
    ));
    body.push_str(&docx_paragraph(
        &format!(
            "{}　生成时间：{}",
            report_footer(),
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        ),
        false,
        18,
        "808080",
    ));

    // 一、扫描概览
    body.push_str(&docx_paragraph("一、扫描概览", true, 28, "2E74B5"));
    let targets: std::collections::BTreeSet<&str> =
        results.iter().map(|r| r.target.as_str()).collect();
    let templates: std::collections::BTreeSet<&str> =
        results.iter().map(|r| r.template_id.as_str()).collect();
    let mut overview = vec![
        vec!["命中总数".to_string(), results.len().to_string()],
        vec!["涉及目标数".to_string(), targets.len().to_string()],
        vec!["涉及 POC 数".to_string(), templates.len().to_string()],
    ];
    for sev in SEVERITY_ORDER {
        let count = results.iter().filter(|r| r.severity == sev).count();
        if count > 0 {
            overview.push(vec![severity_label(sev).to_string(), count.to_string()]);
        }
    }
    body.push_str(&docx_table(&["项目", "数值"], &overview, &[3000, 3000]));

    // 二、漏洞明细
    body.push_str(&docx_paragraph("二、漏洞明细", true, 28, "2E74B5"));
    if results.is_empty() {
        body.push_str(&docx_paragraph("本次扫描没有命中任何结果。", false, 20, ""));
    } else {
        let limit = rows.len().min(500);
        if rows.len() > 500 {
            body.push_str(&docx_paragraph(
                "（此处仅展示前 500 条，完整数据请导出 xlsx）",
                false,
                18,
                "808080",
            ));
        }
        body.push_str(&docx_table(
            &HEADERS,
            &rows[..limit],
            &[500, 1000, 700, 1500, 1800, 1400, 1900, 600, 700, 700, 1200, 1500],
        ));
    }

    // 三、请求与响应报文
    if include_payloads && !results.is_empty() {
        body.push_str(&docx_paragraph("三、请求与响应报文", true, 28, "2E74B5"));
        for (i, r) in results.iter().take(200).enumerate() {
            body.push_str(&docx_paragraph(
                &format!(
                    "[{}] {} @ {}",
                    i + 1,
                    r.template_id.as_str(),
                    r.url.as_str()
                ),
                true,
                20,
                "",
            ));
            body.push_str(&docx_paragraph(
                &format!("请求：\n{}", r.request_raw),
                false,
                16,
                "404040",
            ));
            body.push_str(&docx_paragraph(
                &format!("响应：\n{}", r.response_raw),
                false,
                16,
                "404040",
            ));
        }
    }

    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\"/></w:sectPr>\
         </w:body></w:document>",
    );

    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
        <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
        <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
        <Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
        </Types>";
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
        </Relationships>";
    let document_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
        </Relationships>";
    let styles = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:style w:type=\"table\" w:styleId=\"TableGrid\"><w:name w:val=\"Table Grid\"/>\
        <w:tblPr><w:tblBorders>\
        <w:top w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/>\
        <w:left w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/>\
        <w:bottom w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/>\
        <w:right w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/>\
        <w:insideH w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/>\
        <w:insideV w:val=\"single\" w:sz=\"4\" w:color=\"BFBFBF\"/>\
        </w:tblBorders></w:tblPr></w:style></w:styles>";

    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in [
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("word/document.xml", document.as_str()),
        ("word/_rels/document.xml.rels", document_rels),
        ("word/styles.xml", styles),
    ] {
        zip.start_file(name, opts).map_err(|e| e.to_string())?;
        zip.write_all(content.as_bytes()).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}
