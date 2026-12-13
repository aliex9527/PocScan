//! 关于页：版本信息、能力清单与免责声明。

use eframe::egui;
use egui::RichText;

use super::{card, muted, palette_of, section_title, App};
use crate::report::{PRODUCT, VERSION};

const CAPABILITIES: &[(&str, &str)] = &[
    ("POC 模板库", "导入目录 / 单个 YAML，按 ID 与严重级别去重入库，支持搜索与筛选"),
    ("模板编辑器", "等宽编辑、YAML 校验、语法检查与保存入库"),
    ("多协议扫描", "raw HTTP 请求、请求路径与变量渲染，https/http 自动展开"),
    ("匹配器", "word / regex / binary / size / status / dsl，支持 condition 组合与取反"),
    ("提取器", "regex / kval / json / dsl，多结果落表"),
    ("DSL 求值", "58 个内置函数，含哈希、编解码、字符串与集合操作，不使用 eval"),
    ("带外检测", "本机监听与自建 DNSLog 两种模式，回连记录随结果落库"),
    ("限速与并发", "全局令牌桶限速、按线程并发、超时与失败重试"),
    ("代理", "HTTP / SOCKS5 代理，跟随跳转与 Cookie 复用可配"),
    ("结果导出", "CSV（UTF-8 BOM）/ XLSX / DOCX，字段与原版一致"),
    (
        "配套工具",
        "子网计算 / 主机存活探测 / 路径追踪 / 编解码已拆分为独立程序「工具箱」",
    ),
];

impl App {
    pub(super) fn page_about(&mut self, ui: &mut egui::Ui) {
        let p = palette_of(ui);
        egui::ScrollArea::vertical().show(ui, |ui| {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(PRODUCT)
                            .size(22.0)
                            .strong()
                            .color(p.text),
                    );
                    ui.add_space(6.0);
                    egui::Frame::NONE
                        .fill(p.accent.gamma_multiply(0.18))
                        .stroke(egui::Stroke::new(1.0, p.accent.gamma_multiply(0.6)))
                        .corner_radius(egui::CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(7, 2))
                        .show(ui, |ui| {
                            ui.label(RichText::new(format!("v{VERSION}")).size(12.0).color(p.accent));
                        });
                });
                muted(ui, "PocScan · Rust 重写版");
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "本地化的 POC 模板管理与批量扫描工具。所有模板、任务和结果都存在本机，不上传任何数据。",
                    )
                    .size(13.0),
                );
            });

            ui.add_space(8.0);

            card(ui, |ui| {
                section_title(ui, "能力清单");
                egui::Grid::new("about-cap")
                    .num_columns(2)
                    .spacing([18.0, 8.0])
                    .striped(false)
                    .show(ui, |ui| {
                        for (name, desc) in CAPABILITIES {
                            ui.label(RichText::new(*name).size(12.5).strong().color(p.text));
                            ui.label(RichText::new(*desc).size(12.0).color(p.muted));
                            ui.end_row();
                        }
                    });
            });

            ui.add_space(8.0);

            card(ui, |ui| {
                section_title(ui, "运行信息");
                egui::Grid::new("about-runtime")
                    .num_columns(2)
                    .spacing([18.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("构建配置");
                        muted(ui, if cfg!(debug_assertions) { "debug" } else { "release" });
                        ui.end_row();

                        ui.label("界面后端");
                        muted(ui, "egui / eframe（glow）");
                        ui.end_row();

                        ui.label("数据目录");
                        muted(ui, &self.data_dir_text);
                        ui.end_row();

                        ui.label("本机回连地址");
                        muted(
                            ui,
                            &format!(
                                "{}:{}",
                                crate::dnslog::local_ip(),
                                self.oob_port.trim()
                            ),
                        );
                        ui.end_row();

                        ui.label("公网出口地址");
                        muted(
                            ui,
                            &match (&self.public_ip, self.public_ip_failed) {
                                (Some(ip), _) => ip.clone(),
                                (None, true) => "未获取到（无网络或被拦截）".to_string(),
                                _ => "查询中…".to_string(),
                            },
                        );
                        ui.end_row();
                    });
            });

            ui.add_space(8.0);

            card(ui, |ui| {
                section_title(ui, "免责声明");
                ui.label(
                    RichText::new(
                        "本工具仅用于已获得授权的安全测试、资产自查与教学演示。使用者应自行确保对目标拥有合法测试授权，\
                         并遵守所在地法律法规。因未经授权使用本工具造成的任何后果，由使用者自行承担。",
                    )
                    .size(12.0)
                    .color(p.muted),
                );
            });
            ui.add_space(12.0);
        });
    }
}
