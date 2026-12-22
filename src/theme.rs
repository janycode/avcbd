use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, InnerResponse, Margin, Response, RichText,
    Stroke, Ui,
};
use std::sync::Arc;
use std::sync::OnceLock;

// ============ 调色板（深色单主题；对比度按 WCAG AA 4.5:1 校验） ============
pub const BG: Color32 = Color32::from_rgb(0x0B, 0x0E, 0x14);
pub const CARD: Color32 = Color32::from_rgb(0x16, 0x1A, 0x23);
pub const CARD_2: Color32 = Color32::from_rgb(0x1E, 0x23, 0x30);
pub const INPUT_BG: Color32 = Color32::from_rgb(0x10, 0x13, 0x1A);
pub const HOVER: Color32 = Color32::from_rgb(0x26, 0x2D, 0x3D);
/// 控件 / 输入框的描边
pub const BORDER: Color32 = Color32::from_rgb(0x2A, 0x31, 0x42);
/// 卡片 / 子卡的弱描边：平时几乎不可见，悬停 / 聚焦时再强调
pub const CARD_BORDER: Color32 = Color32::from_rgb(0x1F, 0x26, 0x34);
/// 次级控件悬停描边
pub const BORDER_HOVER: Color32 = Color32::from_rgb(0x3E, 0x4C, 0x68);
pub const TEXT: Color32 = Color32::from_rgb(0xE9, 0xED, 0xF5);
pub const MUTED: Color32 = Color32::from_rgb(0x8C, 0x95, 0xAA);
/// 比 MUTED 更淡的说明文字；在 CARD_2 上对比度 4.52:1
pub const FAINT: Color32 = Color32::from_rgb(0x80, 0x8A, 0x9F);
/// 输入框占位文字；在 INPUT_BG 上对比度 4.75:1
pub const PLACEHOLDER: Color32 = Color32::from_rgb(0x77, 0x81, 0x96);
pub const ACCENT: Color32 = Color32::from_rgb(0x5C, 0x99, 0xFF);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0x1B, 0x2B, 0x4D);
pub const SUCCESS: Color32 = Color32::from_rgb(0x3D, 0xDC, 0x97);
pub const SUCCESS_SOFT: Color32 = Color32::from_rgb(0x12, 0x35, 0x2B);
pub const WARN: Color32 = Color32::from_rgb(0xF6, 0xB9, 0x4C);
pub const WARN_SOFT: Color32 = Color32::from_rgb(0x3A, 0x2E, 0x15);
pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x7B, 0x7B);
pub const DANGER_SOFT: Color32 = Color32::from_rgb(0x3D, 0x1F, 0x24);
/// 主按钮底色：白字对比度 4.92:1（ACCENT 太亮，只用作描边 / 文字强调色）
pub const PRIMARY_FILL: Color32 = Color32::from_rgb(0x2F, 0x6C, 0xD9);
pub const PRIMARY_HOVER: Color32 = Color32::from_rgb(0x34, 0x72, 0xDF);
pub const PRIMARY_PRESS: Color32 = Color32::from_rgb(0x25, 0x63, 0xC9);

// ============ 字号（5 档） ============
pub const FS_BRAND: f32 = 24.0;
pub const FS_TITLE: f32 = 18.0;
pub const FS_HEADING: f32 = 15.0;
pub const FS_BODY: f32 = 13.5;
pub const FS_CAPTION: f32 = 12.0;

// ============ 间距（4 的倍数） ============
pub const SP_1: f32 = 4.0;
pub const SP_2: f32 = 8.0;
pub const SP_3: f32 = 12.0;
pub const SP_4: f32 = 16.0;
pub const SP_6: f32 = 24.0;

// ============ 圆角（控件 / 子卡 / 主卡） ============
pub const R_CONTROL: u8 = 8;
pub const R_SUBCARD: u8 = 10;
pub const R_CARD: u8 = 14;

// ============ 动效时长（秒） ============
/// 按压反馈
pub const T_PRESS: f32 = 0.08;
/// 悬停等微交互
pub const T_MICRO: f32 = 0.12;
/// 页面切换
pub const T_PAGE: f32 = 0.16;
/// 内容出现 / 折叠 / Toast
pub const T_CONTENT: f32 = 0.18;
pub const T_TOAST: f32 = 0.18;
pub const TOAST_LIFETIME: f32 = 6.0;

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// 是否启用动效：跟随 Windows「动画效果」设置（SPI_GETCLIENTAREAANIMATION），关闭时全部即时切换
pub fn motion_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
            };
            let mut enabled: i32 = 1;
            let ok = SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut enabled as *mut i32).cast(),
                0,
            );
            if ok == 0 {
                true
            } else {
                enabled != 0
            }
        }
        #[cfg(not(windows))]
        {
            true
        }
    })
}

/// 把基准时长按「减少动效」折算：关闭动效时返回 0（egui 立即到达目标值）
pub fn anim_time(seconds: f32) -> f32 {
    if motion_enabled() {
        seconds
    } else {
        0.0
    }
}

/// ease-out（cubic）布尔过渡，可中断：被打断时从当前展示值继续，不跳回目标值
pub fn anim_bool(ctx: &egui::Context, id: egui::Id, value: bool, seconds: f32) -> f32 {
    ctx.animate_bool_with_time_and_easing(
        id,
        value,
        anim_time(seconds),
        egui::emath::easing::cubic_out,
    )
}

/// 数值平滑（线性插值），同样遵循减少动效
pub fn anim_value(ctx: &egui::Context, id: egui::Id, value: f32, seconds: f32) -> f32 {
    ctx.animate_value_with_time(id, value, anim_time(seconds))
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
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
    v.window_stroke = Stroke::new(1.0_f32, CARD_BORDER);
    v.selection.bg_fill = Color32::from_rgb(0x2B, 0x45, 0x7A);
    v.selection.stroke = Stroke::new(1.0_f32, TEXT);
    v.hyperlink_color = ACCENT;

    v.widgets.noninteractive.bg_fill = CARD;
    v.widgets.noninteractive.weak_bg_fill = CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, CARD_BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(R_CONTROL);

    v.widgets.inactive.bg_fill = CARD_2;
    v.widgets.inactive.weak_bg_fill = CARD_2;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(R_CONTROL);

    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_HOVER);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.corner_radius = CornerRadius::same(R_CONTROL);

    v.widgets.active.bg_fill = ACCENT_SOFT;
    v.widgets.active.weak_bg_fill = ACCENT_SOFT;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.active.corner_radius = CornerRadius::same(R_CONTROL);

    v.widgets.open.bg_fill = HOVER;
    v.widgets.open.weak_bg_fill = HOVER;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.open.corner_radius = CornerRadius::same(R_CONTROL);
    v
}

fn setup_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = custom_visuals();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.interact_size = egui::vec2(44.0, 34.0);
    style.spacing.combo_width = 200.0;
    style.spacing.window_margin = Margin::same(12);
    // 折叠 / 展开等 egui 内置过渡统一用内容时长；系统关闭动画时为 0（即时切换）
    style.animation_time = anim_time(T_CONTENT);
    // egui 0.31 区分 dark/light 两套样式，并按系统主题选择；这里两套都设为同一套深色样式并固定 Dark，
    // 避免系统是浅色主题时 ComboBox / 进度条等默认控件落回 egui 的浅色样式。
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.set_theme(egui::ThemePreference::Dark);
}

// ============ 容器辅助 ============

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, CARD_BORDER))
        .corner_radius(CornerRadius::same(R_CARD))
        .inner_margin(Margin::same(16))
        .show(ui, add)
}

pub fn subcard<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    egui::Frame::new()
        .fill(CARD_2)
        .stroke(Stroke::new(1.0_f32, CARD_BORDER))
        .corner_radius(CornerRadius::same(R_SUBCARD))
        .inner_margin(Margin::same(12))
        .show(ui, add)
}

// ============ 动效按钮 ============

struct ButtonLook {
    fill: Color32,
    hover: Color32,
    press: Color32,
    stroke: Stroke,
    stroke_hover: Stroke,
    stroke_press: Stroke,
    disabled_fill: Color32,
    disabled_stroke: Stroke,
    fg: Color32,
    fg_disabled: Color32,
}

fn draw_button(
    ui: &mut Ui,
    text: &str,
    enabled: bool,
    size: f32,
    bold_text: bool,
    pad: egui::Vec2,
    min_size: egui::Vec2,
    radius: u8,
    look: &ButtonLook,
) -> Response {
    let font = if bold_text {
        bold(size)
    } else {
        FontId::proportional(size)
    };
    let text_color = if enabled { look.fg } else { look.fg_disabled };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, text_color);
    let size_vec = egui::vec2(
        (galley.size().x + pad.x * 2.0).max(min_size.x),
        (galley.size().y + pad.y * 2.0).max(min_size.y),
    );
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size_vec, sense);
    let id = resp.id;
    // 悬停 120ms、按压 80ms：按下瞬间即变色（不等松开），松手 / 移出再平滑回到原位
    let hover = if enabled {
        anim_bool(ui.ctx(), id.with("h"), resp.hovered(), T_MICRO)
    } else {
        0.0
    };
    let press = if enabled {
        anim_bool(
            ui.ctx(),
            id.with("p"),
            resp.is_pointer_button_down_on(),
            T_PRESS,
        )
    } else {
        0.0
    };
    let (fill, stroke) = if enabled {
        let fill = lerp_color(lerp_color(look.fill, look.hover, hover), look.press, press);
        let sc = lerp_color(look.stroke.color, look.stroke_hover.color, hover);
        let sc = lerp_color(sc, look.stroke_press.color, press);
        (fill, Stroke::new(1.0_f32, sc))
    } else {
        (look.disabled_fill, look.disabled_stroke)
    };
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    if stroke.width > 0.0 && stroke.color.a() > 0 {
        painter.rect(
            rect,
            CornerRadius::same(radius),
            fill,
            stroke,
            egui::StrokeKind::Inside,
        );
    } else {
        painter.rect_filled(rect, CornerRadius::same(radius), fill);
    }
    let text_pos = rect.center() - galley.size() / 2.0;
    painter.galley(text_pos, galley, text_color);
    resp
}

pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let look = ButtonLook {
        fill: PRIMARY_FILL,
        hover: PRIMARY_HOVER,
        press: PRIMARY_PRESS,
        stroke: Stroke::NONE,
        stroke_hover: Stroke::NONE,
        stroke_press: Stroke::NONE,
        disabled_fill: CARD_2,
        disabled_stroke: Stroke::new(1.0_f32, CARD_BORDER),
        fg: Color32::WHITE,
        fg_disabled: MUTED,
    };
    draw_button(
        ui,
        text,
        enabled,
        FS_HEADING,
        true,
        egui::vec2(20.0, 8.0),
        egui::vec2(0.0, 40.0),
        R_CONTROL,
        &look,
    )
}

pub fn secondary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let look = ButtonLook {
        fill: CARD_2,
        hover: HOVER,
        press: ACCENT_SOFT,
        stroke: Stroke::new(1.0_f32, BORDER),
        stroke_hover: Stroke::new(1.0_f32, BORDER_HOVER),
        stroke_press: Stroke::new(1.0_f32, ACCENT),
        disabled_fill: CARD_2,
        disabled_stroke: Stroke::new(1.0_f32, CARD_BORDER),
        fg: TEXT,
        fg_disabled: MUTED,
    };
    draw_button(
        ui,
        text,
        enabled,
        FS_BODY,
        false,
        egui::vec2(14.0, 7.0),
        egui::vec2(0.0, 40.0),
        R_CONTROL,
        &look,
    )
}

pub fn small_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let look = ButtonLook {
        fill: CARD,
        hover: HOVER,
        press: ACCENT_SOFT,
        stroke: Stroke::new(1.0_f32, BORDER),
        stroke_hover: Stroke::new(1.0_f32, BORDER_HOVER),
        stroke_press: Stroke::new(1.0_f32, ACCENT),
        disabled_fill: CARD,
        disabled_stroke: Stroke::new(1.0_f32, CARD_BORDER),
        fg: TEXT,
        fg_disabled: MUTED,
    };
    draw_button(
        ui,
        text,
        enabled,
        FS_CAPTION,
        false,
        egui::vec2(12.0, 4.0),
        egui::vec2(0.0, 30.0),
        R_CONTROL,
        &look,
    )
}

/// 一体式分段控件（顶栏「下载 / 设置」页签）：选中段以强调色软底 + 加粗白字标识，切换与悬停都有过渡。
/// 返回被点击的段下标。
pub fn segmented(
    ui: &mut Ui,
    options: &[&str],
    selected: usize,
    min_w: f32,
    height: f32,
) -> Option<usize> {
    let pad = 4.0_f32;
    let widths: Vec<f32> = options
        .iter()
        .map(|t| {
            let g = ui
                .painter()
                .layout_no_wrap((*t).to_owned(), bold(FS_BODY), TEXT);
            (g.size().x + 24.0).max(min_w)
        })
        .collect();
    let total_w: f32 = widths.iter().sum::<f32>() + pad * 2.0;
    let container_h = height + pad * 2.0;
    let (rect, base) =
        ui.allocate_exact_size(egui::vec2(total_w, container_h), egui::Sense::hover());
    let base_id = base.id;
    ui.painter().rect(
        rect,
        CornerRadius::same((container_h / 2.0).round() as u8),
        CARD,
        Stroke::new(1.0_f32, CARD_BORDER),
        egui::StrokeKind::Inside,
    );
    let mut clicked = None;
    let mut x = rect.left() + pad;
    for (i, label) in options.iter().enumerate() {
        let w = widths[i];
        let seg =
            egui::Rect::from_min_size(egui::pos2(x, rect.top() + pad), egui::vec2(w, height));
        x += w;
        let resp = ui.interact(seg, base_id.with(i), egui::Sense::click());
        let is_sel = i == selected;
        let hover = anim_bool(ui.ctx(), base_id.with((i, "h")), resp.hovered(), T_MICRO);
        let sel = anim_bool(ui.ctx(), base_id.with((i, "s")), is_sel, T_PAGE);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let fill = lerp_color(
            lerp_color(Color32::TRANSPARENT, HOVER, hover * (1.0 - sel)),
            ACCENT_SOFT,
            sel,
        );
        if fill.a() > 0 {
            ui.painter().rect_filled(
                seg,
                CornerRadius::same((height / 2.0).round() as u8),
                fill,
            );
        }
        let text_color = lerp_color(
            lerp_color(MUTED, TEXT, hover * (1.0 - sel)),
            Color32::WHITE,
            sel,
        );
        let font = if is_sel {
            bold(FS_BODY)
        } else {
            FontId::proportional(FS_BODY)
        };
        let galley = ui
            .painter()
            .layout_no_wrap((*label).to_owned(), font, text_color);
        ui.painter()
            .galley(seg.center() - galley.size() / 2.0, galley, text_color);
        if resp.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

// ============ 其他组件辅助 ============

pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> Response {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(99))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(FS_CAPTION).color(fg));
        })
        .response
}

/// 卡内折叠区（如「高级参数」「解析详情」）：标题行整行可点击，展开 / 收起带高度与透明度过渡（由 egui 的
/// `CollapsingState` 缓存的展开高度驱动）。返回展开时 body 的返回值。
pub fn disclosure<R>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    title: &str,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let id = ui.make_persistent_id(("disclosure", id_salt));
    let mut state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
    let openness = state.openness(ui.ctx());
    let full_w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(full_w, 28.0), egui::Sense::hover());
    let click = ui.interact(rect, id.with("hdr"), egui::Sense::click());
    if click.clicked() {
        state.toggle(ui);
    }
    if click.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hover = anim_bool(ui.ctx(), id.with("h"), click.hovered(), T_MICRO);
    let tri_color = lerp_color(MUTED, ACCENT, hover);
    let title_color = lerp_color(MUTED, TEXT, hover);
    let c = egui::pos2(rect.left() + 8.0, rect.center().y);
    let rot = egui::emath::Rot2::from_angle(openness * std::f32::consts::FRAC_PI_2);
    let pts: Vec<egui::Pos2> = [
        egui::vec2(-2.5, -5.0),
        egui::vec2(-2.5, 5.0),
        egui::vec2(3.5, 0.0),
    ]
    .iter()
    .map(|p| c + rot * *p)
    .collect();
    ui.painter()
        .add(egui::Shape::convex_polygon(pts, tri_color, Stroke::NONE));
    ui.painter().text(
        egui::pos2(rect.left() + 22.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(FS_BODY),
        title_color,
    );
    ui.painter().text(
        egui::pos2(rect.right(), rect.center().y),
        egui::Align2::RIGHT_CENTER,
        if openness > 0.5 { "收起" } else { "展开" },
        FontId::proportional(FS_CAPTION),
        FAINT,
    );
    state
        .show_body_unindented(ui, |ui| {
            ui.add_space(SP_2);
            add_body(ui)
        })
        .map(|r| r.inner)
}

pub fn muted_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(FS_CAPTION).color(MUTED));
}

pub fn wrap_label(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(size).color(color)).wrap());
}