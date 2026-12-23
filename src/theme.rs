//! 主题：调色板与全局样式，配色与原版 `ui.theme` 完全一致。

use egui::{Color32, CornerRadius, Stroke};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub struct Palette {
    pub name: &'static str,
    pub label: &'static str,
    pub window: Color32,
    pub panel: Color32,
    pub panel_alt: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_text: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub selection: Color32,
    pub input_bg: Color32,
    pub code_bg: Color32,
    pub sidebar: Color32,
    pub sidebar_active: Color32,
}

pub const DARK: Palette = Palette {
    name: "dark",
    label: "深色",
    window: Color32::from_rgb(0x1b, 0x1c, 0x1f),
    panel: Color32::from_rgb(0x23, 0x25, 0x29),
    panel_alt: Color32::from_rgb(0x2a, 0x2d, 0x32),
    border: Color32::from_rgb(0x3a, 0x3e, 0x45),
    text: Color32::from_rgb(0xe8, 0xea, 0xed),
    muted: Color32::from_rgb(0x9a, 0xa3, 0xae),
    accent: Color32::from_rgb(0x4c, 0x8d, 0xff),
    accent_hover: Color32::from_rgb(0x6b, 0xa0, 0xff),
    accent_text: Color32::WHITE,
    success: Color32::from_rgb(0x3f, 0xb9, 0x50),
    warning: Color32::from_rgb(0xd9, 0xa4, 0x41),
    danger: Color32::from_rgb(0xf2, 0x56, 0x4c),
    selection: Color32::from_rgb(0x2f, 0x4f, 0x8f),
    input_bg: Color32::from_rgb(0x1f, 0x21, 0x26),
    code_bg: Color32::from_rgb(0x16, 0x18, 0x1c),
    sidebar: Color32::from_rgb(0x1f, 0x21, 0x26),
    sidebar_active: Color32::from_rgb(0x2f, 0x4f, 0x8f),
};

pub const LIGHT: Palette = Palette {
    name: "light",
    label: "浅色",
    window: Color32::from_rgb(0xee, 0xf0, 0xf4),
    panel: Color32::from_rgb(0xff, 0xff, 0xff),
    panel_alt: Color32::from_rgb(0xf6, 0xf7, 0xf9),
    border: Color32::from_rgb(0xd7, 0xdb, 0xe2),
    text: Color32::from_rgb(0x1f, 0x23, 0x28),
    muted: Color32::from_rgb(0x6b, 0x72, 0x80),
    accent: Color32::from_rgb(0x25, 0x63, 0xeb),
    accent_hover: Color32::from_rgb(0x1d, 0x4e, 0xd8),
    accent_text: Color32::WHITE,
    success: Color32::from_rgb(0x15, 0x80, 0x3d),
    warning: Color32::from_rgb(0xb4, 0x53, 0x09),
    danger: Color32::from_rgb(0xdc, 0x26, 0x26),
    selection: Color32::from_rgb(0xbf, 0xdb, 0xfe),
    input_bg: Color32::WHITE,
    code_bg: Color32::from_rgb(0xf7, 0xf8, 0xfa),
    sidebar: Color32::from_rgb(0xf2, 0xf4, 0xf7),
    sidebar_active: Color32::from_rgb(0xdb, 0xea, 0xfe),
};

pub fn palette(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Dark => DARK,
        ThemeMode::Light => LIGHT,
    }
}

pub fn severity_color(severity: &str, mode: ThemeMode) -> Color32 {
    let dark = mode == ThemeMode::Dark;
    match severity.to_lowercase().as_str() {
        "critical" => {
            if dark { Color32::from_rgb(0xff, 0x6b, 0x6b) } else { Color32::from_rgb(0xb9, 0x1c, 0x1c) }
        }
        "high" => {
            if dark { Color32::from_rgb(0xf2, 0x56, 0x4c) } else { Color32::from_rgb(0xdc, 0x26, 0x26) }
        }
        "medium" => {
            if dark { Color32::from_rgb(0xd9, 0xa4, 0x41) } else { Color32::from_rgb(0xb4, 0x53, 0x09) }
        }
        "low" => {
            if dark { Color32::from_rgb(0x4c, 0x8d, 0xff) } else { Color32::from_rgb(0x25, 0x63, 0xeb) }
        }
        "info" => {
            if dark { Color32::from_rgb(0x8d, 0x96, 0xa3) } else { Color32::from_rgb(0x4b, 0x55, 0x63) }
        }
        _ => {
            if dark { Color32::from_rgb(0x4c, 0x8d, 0xff) } else { Color32::from_rgb(0x25, 0x63, 0xeb) }
        }
    }
}

pub fn status_color(status: &str, mode: ThemeMode) -> Color32 {
    let p = palette(mode);
    match status {
        "已完成" => p.success,
        "运行中" => p.accent,
        "已停止" | "中断" => p.warning,
        _ => p.muted,
    }
}

/// 按调色板生成一套 egui 视觉样式。
fn build_visuals(mode: ThemeMode, p: Palette) -> egui::Visuals {
    let mut visuals = if mode == ThemeMode::Dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    visuals.override_text_color = Some(p.text);
    visuals.window_fill = p.panel;
    visuals.panel_fill = p.window;
    visuals.extreme_bg_color = p.input_bg;
    // 输入框底色单独给，浅色主题下也需要与白色卡片区分
    visuals.text_edit_bg_color = Some(if mode == ThemeMode::Dark {
        Color32::from_rgb(0x1a, 0x1c, 0x20)
    } else {
        Color32::from_rgb(0xf3, 0xf5, 0xf8)
    });
    visuals.faint_bg_color = p.panel_alt;
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.selection.bg_fill = p.selection;
    visuals.selection.stroke = Stroke::new(1.0, p.accent);
    visuals.hyperlink_color = p.accent;

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = p.panel;
    widgets.noninteractive.weak_bg_fill = p.panel;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    widgets.inactive.bg_fill = p.panel_alt;
    widgets.inactive.weak_bg_fill = p.panel_alt;
    widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    widgets.hovered.bg_fill = p.panel_alt;
    widgets.hovered.weak_bg_fill = p.panel_alt;
    widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    widgets.active.bg_fill = p.accent;
    widgets.active.weak_bg_fill = p.accent;
    widgets.active.bg_stroke = Stroke::new(1.0, p.accent_hover);
    widgets.active.fg_stroke = Stroke::new(1.0, p.accent_text);
    for w in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(6);
    }
    visuals
}

/// 把调色板套到 egui 全局样式上。
pub fn apply(ctx: &egui::Context, mode: ThemeMode) {
    // 两套主题都写一遍，避免系统主题和代码里选的主题不一致时样式串味
    ctx.set_visuals_of(
        egui::Theme::Dark,
        build_visuals(ThemeMode::Dark, DARK),
    );
    ctx.set_visuals_of(
        egui::Theme::Light,
        build_visuals(ThemeMode::Light, LIGHT),
    );
    ctx.set_theme(match mode {
        ThemeMode::Dark => egui::ThemePreference::Dark,
        ThemeMode::Light => egui::ThemePreference::Light,
    });
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
    });
    let _ = palette(mode);
}

/// 载入中文字体（egui 内置字体没有 CJK，必须挂系统字体）。
pub fn install_fonts(ctx: &egui::Context) {
    for candidate in [
        // macOS
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
        "/Library/Fonts/Arial Unicode.ttf",
        // Windows
        "C:/Windows/Fonts/simhei.ttf",
        "C:/Windows/Fonts/Deng.ttf",
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/simsun.ttc",
    ] {
        if let Ok(bytes) = std::fs::read(candidate) {
            let mut fonts = egui::FontDefinitions::default();
            let name = "cjk".to_owned();
            fonts
                .font_data
                .insert(name.clone(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .push(name.clone());
            }
            ctx.set_fonts(fonts);
            return;
        }
    }
}
