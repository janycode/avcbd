use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Response, RichText, Stroke, Ui,
};
use std::sync::Arc;

// ============ 调色板（深色现代风格） ============
pub const BG: Color32 = Color32::from_rgb(0x0D, 0x10, 0x16);
pub const CARD: Color32 = Color32::from_rgb(0x16, 0x1A, 0x23);
pub const CARD_2: Color32 = Color32::from_rgb(0x1E, 0x23, 0x30);
pub const INPUT_BG: Color32 = Color32::from_rgb(0x10, 0x13, 0x1A);
pub const HOVER: Color32 = Color32::from_rgb(0x26, 0x2D, 0x3D);
pub const BORDER: Color32 = Color32::from_rgb(0x2A, 0x31, 0x42);
pub const TEXT: Color32 = Color32::from_rgb(0xE9, 0xED, 0xF5);
pub const MUTED: Color32 = Color32::from_rgb(0x8C, 0x95, 0xAA);
pub const FAINT: Color32 = Color32::from_rgb(0x6B, 0x74, 0x8A);
pub const ACCENT: Color32 = Color32::from_rgb(0x4C, 0x8D, 0xFF);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0x1B, 0x2B, 0x4D);
pub const SUCCESS: Color32 = Color32::from_rgb(0x3D, 0xDC, 0x97);
pub const SUCCESS_SOFT: Color32 = Color32::from_rgb(0x12, 0x35, 0x2B);
pub const WARN: Color32 = Color32::from_rgb(0xF6, 0xB9, 0x4C);
pub const WARN_SOFT: Color32 = Color32::from_rgb(0x3A, 0x2E, 0x15);
pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x7B, 0x7B);
pub const DANGER_SOFT: Color32 = Color32::from_rgb(0x3D, 0x1F, 0x24);

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn setup(ctx: &egui::Context) {
    setup_fonts(ctx);
    setup_style(ctx);
}

fn setup_fonts(ctx: &egui::Context) {
    let dir = std::path::Path::new("C:\\Windows\\Fonts");
    let read = |names: &[&str]| -> Option<Vec<u8>> {
        for n in names {
            if let Ok(b) = std::fs::read(dir.join(n)) {
                if !b.is_empty() {
                    return Some(b);
                }
            }
        }
        None
    };
    let regular = read(&[
        "msyh.ttc",
        "msyh.ttf",
        "simhei.ttf",
        "Deng.ttf",
        "simsun.ttc",
    ]);
    let bold_bytes = read(&["msyhbd.ttc", "msyhbd.ttf"]);

    let mut fonts = egui::FontDefinitions::default();
    let default_prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let default_mono = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    let mut bold_list: Vec<String> = Vec::new();

    if let Some(bytes) = regular {
        fonts
            .font_data
            .insert("cjk".into(), Arc::new(egui::FontData::from_owned(bytes)));
        let mut prop = vec!["cjk".to_string()];
        prop.extend(default_prop.iter().cloned());
        fonts.families.insert(FontFamily::Proportional, prop);
        let mut mono = vec!["cjk".to_string()];
        mono.extend(default_mono.iter().cloned());
        fonts.families.insert(FontFamily::Monospace, mono);
        bold_list.push("cjk".to_string());
    } else {
        bold_list.extend(default_prop.iter().cloned());
    }
    if let Some(bytes) = bold_bytes {
        fonts.font_data.insert(
            "cjk_bold".into(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        bold_list.insert(0, "cjk_bold".to_string());
    }
    if !bold_list.is_empty() {
        fonts
            .families
            .insert(FontFamily::Name("bold".into()), bold_list);
    }
    ctx.set_fonts(fonts);
}

fn custom_visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.extreme_bg_color = INPUT_BG;
    v.faint_bg_color = CARD_2;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.selection.bg_fill = Color32::from_rgb(0x2B, 0x45, 0x7A);
    v.selection.stroke = Stroke::new(1.0_f32, TEXT);
    v.hyperlink_color = ACCENT;

    v.widgets.noninteractive.bg_fill = CARD;
    v.widgets.noninteractive.weak_bg_fill = CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    v.widgets.inactive.bg_fill = CARD_2;
    v.widgets.inactive.weak_bg_fill = CARD_2;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(8);

    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.corner_radius = CornerRadius::same(8);

    v.widgets.active.bg_fill = ACCENT_SOFT;
    v.widgets.active.weak_bg_fill = ACCENT_SOFT;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.active.corner_radius = CornerRadius::same(8);

    v.widgets.open.bg_fill = HOVER;
    v.widgets.open.weak_bg_fill = HOVER;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.open.corner_radius = CornerRadius::same(8);
    v
}

fn setup_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = custom_visuals();
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.interact_size = egui::vec2(44.0, 34.0);
    style.spacing.combo_width = 200.0;
    style.spacing.window_margin = Margin::same(14);
    // egui 0.31 区分 dark/light 两套样式，并按系统主题选择；这里两套都设为同一套深色样式并固定 Dark，
    // 避免系统是浅色主题时 ComboBox / 进度条等默认控件落回 egui 的浅色样式。
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.set_theme(egui::ThemePreference::Dark);
}

// ============ 组件辅助 ============

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(16))
        .show(ui, add)
        .inner
}

pub fn subcard<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD_2)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, add)
        .inner
}

fn hand(ui: &Ui, resp: &Response, enabled: bool, _text: &str) {
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let btn = egui::Button::new(
        RichText::new(text)
            .size(15.0)
            .font(bold(15.0))
            .color(if enabled { Color32::WHITE } else { MUTED }),
    )
    .fill(if enabled { ACCENT } else { CARD_2 })
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(10))
    .min_size(egui::vec2(0.0, 40.0));
    let resp = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(20.0, 8.0);
            ui.add_enabled(enabled, btn)
        })
        .inner;
    hand(ui, &resp, enabled, text);
    resp
}

pub fn secondary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let btn =
        egui::Button::new(
            RichText::new(text)
                .size(14.0)
                .color(if enabled { TEXT } else { MUTED }),
        )
        .fill(CARD_2)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(10))
        .min_size(egui::vec2(0.0, 40.0));
    let resp = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(14.0, 7.0);
            ui.add_enabled(enabled, btn)
        })
        .inner;
    hand(ui, &resp, enabled, text);
    resp
}

pub fn small_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let btn =
        egui::Button::new(
            RichText::new(text)
                .size(12.8)
                .color(if enabled { TEXT } else { MUTED }),
        )
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(0.0, 30.0));
    let resp = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(12.0, 4.0);
            ui.add_enabled(enabled, btn)
        })
        .inner;
    hand(ui, &resp, enabled, text);
    resp
}

pub fn nav_button(ui: &mut Ui, text: &str, selected: bool) -> Response {
    let btn = egui::Button::new(
        RichText::new(text)
            .size(14.5)
            .font(if selected {
                bold(14.5)
            } else {
                FontId::proportional(14.5)
            })
            .color(if selected { Color32::WHITE } else { MUTED }),
    )
    .fill(if selected {
        ACCENT_SOFT
    } else {
        Color32::TRANSPARENT
    })
    .stroke(if selected {
        Stroke::new(1.0_f32, ACCENT)
    } else {
        Stroke::new(1.0_f32, BORDER)
    })
    .corner_radius(CornerRadius::same(18))
    .min_size(egui::vec2(72.0, 34.0));
    let resp = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(16.0, 6.0);
            ui.add(btn)
        })
        .inner;
    hand(ui, &resp, true, text);
    resp
}

pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(99))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(12.0).color(fg));
        });
}

pub fn muted_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(MUTED));
}

pub fn wrap_label(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(size).color(color)).wrap());
}
