use crate::icons::{self, Icon};
use eframe::egui::epaint::{Mesh, Shadow};
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, InnerResponse, Margin, Pos2, Rect, Response,
    RichText, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
};
use std::sync::Arc;
use std::sync::OnceLock;

// ============ 调色板（深色单主题；对比度按 WCAG AA 4.5:1 校验） ============

/// 编译期 rgba 辅助：Color32 为预乘 alpha，这里按像素语义给出 r/g/b/a
pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    let pr = (r as u16 * a as u16 / 255) as u8;
    let pg = (g as u16 * a as u16 / 255) as u8;
    let pb = (b as u16 * a as u16 / 255) as u8;
    Color32::from_rgba_premultiplied(pr, pg, pb, a)
}

pub const WINDOW_TOP: Color32 = Color32::from_rgb(0x0A, 0x0F, 0x1A);
pub const WINDOW_BOTTOM: Color32 = Color32::from_rgb(0x07, 0x0A, 0x12);
pub const BG: Color32 = Color32::from_rgb(0x07, 0x0A, 0x12);
pub const AURORA_CYAN: Color32 = rgba(45, 165, 255, 33);
pub const AURORA_VIOLET: Color32 = rgba(112, 88, 255, 33);
pub const AURORA_BLUE: Color32 = rgba(44, 118, 255, 23);

pub const CARD_TOP: Color32 = rgba(24, 31, 49, 204);
pub const CARD_BOTTOM: Color32 = rgba(16, 21, 34, 214);
/// 不支持渐变的帧回退用色（约等于 CARD_TOP 与 CARD_BOTTOM 合成后的中值）
pub const CARD: Color32 = Color32::from_rgb(0x17, 0x1E, 0x30);
pub const CARD_2: Color32 = Color32::from_rgb(0x1B, 0x22, 0x32);
pub const INPUT_TOP: Color32 = Color32::from_rgb(0x09, 0x0D, 0x16);
pub const INPUT_BOTTOM: Color32 = Color32::from_rgb(0x0B, 0x0F, 0x19);
pub const INPUT_BG: Color32 = Color32::from_rgb(0x0A, 0x0E, 0x18);
pub const HOVER: Color32 = Color32::from_rgb(0x23, 0x2C, 0x40);
/// 控件 / 输入框描边
pub const BORDER: Color32 = Color32::from_rgb(0x2A, 0x34, 0x48);
pub const CARD_BORDER: Color32 = rgba(146, 170, 222, 32);
pub const CARD_SHEEN: Color32 = rgba(165, 208, 255, 128);
pub const CARD_ACTIVE_TOP: Color32 = rgba(66, 120, 255, 28);
pub const CARD_ACTIVE_BOTTOM: Color32 = rgba(86, 90, 255, 13);
pub const CARD_ACTIVE_BORDER: Color32 = rgba(98, 146, 255, 69);
pub const ROW_BG: Color32 = rgba(255, 255, 255, 8);
pub const ROW_BORDER: Color32 = rgba(255, 255, 255, 17);
pub const ROW_BORDER_HOVER: Color32 = rgba(255, 255, 255, 31);
pub const BORDER_HOVER: Color32 = Color32::from_rgb(0x3E, 0x4C, 0x68);
pub const INPUT_IDLE_BORDER: Color32 = rgba(146, 170, 222, 51);
pub const INPUT_BORDER: Color32 = rgba(94, 158, 255, 128);
pub const INPUT_RING: Color32 = rgba(78, 142, 255, 26);
pub const DIVIDER: Color32 = rgba(255, 255, 255, 14);

pub const TEXT: Color32 = Color32::from_rgb(0xF3, 0xF6, 0xFD);
pub const TEXT_STRONG: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub const SUBTEXT: Color32 = Color32::from_rgb(0xC3, 0xCF, 0xE6);
pub const SUBTEXT_2: Color32 = Color32::from_rgb(0xD2, 0xDC, 0xEF);
pub const MUTED: Color32 = Color32::from_rgb(0x8D, 0x9B, 0xB6);
/// 弱提示字；在卡片上对比度 4.65:1
pub const FAINT: Color32 = Color32::from_rgb(0x7A, 0x88, 0xA4);
pub const PLACEHOLDER: Color32 = Color32::from_rgb(0x7A, 0x88, 0xA4);
pub const ACCENT: Color32 = Color32::from_rgb(0x69, 0xA6, 0xFF);
pub const ACCENT_SOFT: Color32 = rgba(86, 150, 255, 26);
pub const ACCENT_BORDER: Color32 = rgba(92, 153, 255, 56);
pub const SUCCESS: Color32 = Color32::from_rgb(0x3D, 0xDF, 0x9B);
pub const SUCCESS_TEXT: Color32 = Color32::from_rgb(0x7F, 0xE6, 0xC0);
pub const SUCCESS_SOFT: Color32 = rgba(61, 220, 151, 22);
pub const SUCCESS_BORDER: Color32 = rgba(61, 220, 151, 51);
pub const WARN: Color32 = Color32::from_rgb(0xF4, 0xBC, 0x55);
pub const WARN_TEXT: Color32 = Color32::from_rgb(0xEC, 0xCB, 0x87);
pub const WARN_STRONG: Color32 = Color32::from_rgb(0xFF, 0xDA, 0x9C);
pub const WARN_SOFT: Color32 = rgba(246, 185, 76, 18);
pub const WARN_BORDER: Color32 = rgba(246, 185, 76, 48);
pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x7B, 0x7B);
pub const DANGER_SOFT: Color32 = Color32::from_rgb(0x3D, 0x1F, 0x24);
pub const PRIMARY_FILL: Color32 = Color32::from_rgb(0x16, 0x72, 0xD0);
pub const PRIMARY_HOVER: Color32 = Color32::from_rgb(0x1F, 0x7B, 0xDD);
pub const PRIMARY_PRESS: Color32 = Color32::from_rgb(0x13, 0x66, 0xBE);
pub const GLASS_BTN_BG: Color32 = rgba(255, 255, 255, 11);
pub const GLASS_BTN_BG_HOVER: Color32 = rgba(255, 255, 255, 20);
pub const GLASS_BTN_BG_PRESS: Color32 = rgba(255, 255, 255, 26);
pub const GLASS_BTN_BORDER: Color32 = rgba(255, 255, 255, 23);
pub const GLASS_BTN_BORDER_HOVER: Color32 = rgba(255, 255, 255, 41);
pub const GLASS_BTN_ICON: Color32 = Color32::from_rgb(0x93, 0xA4, 0xC4);
pub const VIP_GOLD: Color32 = Color32::from_rgb(0xF6, 0xCE, 0x86);
/// 顶栏品牌副标题色（#7D8BA7）
pub const BRAND_SUB: Color32 = Color32::from_rgb(0x7D, 0x8B, 0xA7);

// ============ 渐变（停靠点 0..1） ============

pub const GRAD_PRIMARY: [(f32, Color32); 3] = [
    (0.0, Color32::from_rgb(0x16, 0x72, 0xD0)),
    (0.48, Color32::from_rgb(0x2B, 0x6B, 0xEA)),
    (1.0, Color32::from_rgb(0x56, 0x52, 0xE6)),
];
pub const GRAD_SEGMENT: [(f32, Color32); 2] = [
    (0.0, Color32::from_rgb(0x2C, 0x69, 0xE0)),
    (1.0, Color32::from_rgb(0x3E, 0x6F, 0xE0)),
];
pub const GRAD_BADGE: [(f32, Color32); 2] = [
    (0.0, Color32::from_rgb(0x18, 0x76, 0xCC)),
    (1.0, Color32::from_rgb(0x55, 0x52, 0xE8)),
];
pub const GRAD_PROGRESS: [(f32, Color32); 3] = [
    (0.0, Color32::from_rgb(0x3F, 0xE0, 0xE0)),
    (0.55, Color32::from_rgb(0x4D, 0x8D, 0xFF)),
    (1.0, Color32::from_rgb(0x8C, 0x7B, 0xFF)),
];
pub const GRAD_BEST_BORDER: [(f32, Color32); 3] = [
    (0.0, Color32::from_rgb(0x56, 0xE1, 0xE8)),
    (0.5, Color32::from_rgb(0x5C, 0x99, 0xFF)),
    (1.0, Color32::from_rgb(0x8B, 0x7C, 0xFF)),
];
pub const GRAD_ACCENT_BAR: [(f32, Color32); 2] = [
    (0.0, Color32::from_rgb(0x5F, 0xE0, 0xE8)),
    (1.0, Color32::from_rgb(0x5C, 0x8C, 0xFF)),
];
pub const GRAD_AVATAR: [(f32, Color32); 3] = [
    (0.0, Color32::from_rgb(0xF6, 0xA0, 0x5E)),
    (0.55, Color32::from_rgb(0xE6, 0x69, 0x8E)),
    (1.0, Color32::from_rgb(0x8C, 0x6C, 0xFF)),
];

// ============ 字号 ============

pub const FS_BRAND: f32 = 24.0;
pub const FS_BRAND_SUB: f32 = 12.0;
pub const FS_TITLE: f32 = 19.5;
pub const FS_SELECT_MAIN: f32 = 16.0;
pub const FS_HEADING: f32 = 15.0;
pub const FS_BODY: f32 = 13.0;
pub const FS_SMALL: f32 = 12.5;
pub const FS_CAPTION: f32 = 12.0;
pub const FS_TINY: f32 = 11.5;
pub const FS_BADGE: f32 = 11.0;
pub const FS_MICRO: f32 = 10.5;
pub const FS_SEGMENT: f32 = 13.5;
pub const FS_URL: f32 = 15.0;
pub const FS_BTN_PRIMARY: f32 = 14.0;

// ============ 间距（4 的倍数） ============

pub const SP_1: f32 = 4.0;
pub const SP_2: f32 = 8.0;
pub const SP_3: f32 = 12.0;
pub const SP_4: f32 = 16.0;
pub const SP_5: f32 = 20.0;
pub const SP_6: f32 = 24.0;
pub const SP_7: f32 = 28.0;

// ============ 圆角 ============

pub const R_CONTROL: u8 = 12;
pub const R_SUBCARD: u8 = 14;
pub const R_CARD: u8 = 20;
pub const R_SMALL: u8 = 11;
pub const R_TINY: u8 = 9;

// ============ 动效时长（秒） ============

pub const T_PRESS: f32 = 0.08;
pub const T_MICRO: f32 = 0.12;
pub const T_PAGE: f32 = 0.16;
pub const T_CONTENT: f32 = 0.18;
pub const T_TOAST: f32 = 0.18;
pub const TOAST_LIFETIME: f32 = 6.0;

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// 600 与 700 字重共用加粗族（egui 只有常规与粗体两族）
pub fn semibold(size: f32) -> FontId {
    bold(size)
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

/// 预乘 alpha 颜色线性插值（Color32 各通道均为预乘值，直接按通道混合即为正确合成结果）
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// 给任意颜色叠加透明度（按像素语义）
pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

pub fn setup(ctx: &egui::Context) {
    setup_fonts(ctx);
    setup_style(ctx);
}

fn read_system_font(names: &[&str]) -> Option<Vec<u8>> {
    let dir = std::path::Path::new("C:\\Windows\\Fonts");
    for n in names {
        if let Ok(b) = std::fs::read(dir.join(n)) {
            if !b.is_empty() {
                return Some(b);
            }
        }
    }
    None
}

fn setup_fonts(ctx: &egui::Context) {
    let regular = read_system_font(&[
        "msyh.ttc",
        "msyh.ttf",
        "simhei.ttf",
        "Deng.ttf",
        "simsun.ttc",
    ]);
    let bold_bytes = read_system_font(&["msyhbd.ttc", "msyhbd.ttf"]);
    let latin = read_system_font(&["segoeui.ttf"]);
    let latin_bold = read_system_font(&["segoeuib.ttf"]);
    let mono = read_system_font(&["JetBrainsMono-Regular.ttf", "CascadiaMono.ttf", "consola.ttf"]);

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

    // ---- 比例族：Segoe UI 拉丁优先，微软雅黑兜底中文 ----
    let mut prop: Vec<String> = Vec::new();
    if let Some(bytes) = latin {
        fonts
            .font_data
            .insert("latin".into(), Arc::new(egui::FontData::from_owned(bytes)));
        prop.push("latin".to_string());
    }
    let has_cjk = regular.is_some();
    if let Some(bytes) = regular {
        fonts
            .font_data
            .insert("cjk".into(), Arc::new(egui::FontData::from_owned(bytes)));
        prop.push("cjk".to_string());
    }
    prop.extend(default_prop.iter().cloned());
    fonts.families.insert(FontFamily::Proportional, prop);

    // ---- 加粗族：Segoe UI Bold 与微软雅黑 Bold 组合 ----
    let mut bold_list: Vec<String> = Vec::new();
    if let Some(bytes) = latin_bold {
        fonts.font_data.insert(
            "latin_bold".into(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        bold_list.push("latin_bold".to_string());
    }
    if let Some(bytes) = bold_bytes {
        fonts.font_data.insert(
            "cjk_bold".into(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        bold_list.push("cjk_bold".to_string());
    }
    if has_cjk {
        // 粗体缺字时回退到常规中文字体
        bold_list.push("cjk".to_string());
    }
    bold_list.extend(default_prop.iter().cloned());
    if !bold_list.is_empty() {
        fonts
            .families
            .insert(FontFamily::Name("bold".into()), bold_list);
    }

    // ---- 等宽族：路径、视频 ID 等 ----
    let mut mono_list: Vec<String> = Vec::new();
    if let Some(bytes) = mono {
        fonts
            .font_data
            .insert("mono_ui".into(), Arc::new(egui::FontData::from_owned(bytes)));
        mono_list.push("mono_ui".to_string());
    }
    mono_list.extend(default_mono.iter().cloned());
    fonts.families.insert(FontFamily::Monospace, mono_list);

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
    style.spacing.interact_size = egui::vec2(44.0, 22.0);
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

// ============ 背景：极光纹理与 Logo 纹理 ============

/// 生成窗口极光背景纹理（一次生成，之后按窗口整幅坐标贴图；UV 由调用方换算）
pub fn make_aurora_texture(ctx: &egui::Context) -> TextureHandle {
    let (w, h) = (720usize, 490usize);
    let mut pixels = Vec::with_capacity(w * h);
    let wf = (w - 1) as f32;
    let hf = (h - 1) as f32;
    for y in 0..h {
        let v = y as f32 / hf;
        for x in 0..w {
            let u = x as f32 / wf;
            let mut c = lerp_color(WINDOW_TOP, WINDOW_BOTTOM, v);
            // 三团径向光斑：左上青、右上紫、底部蓝；透明半径 70% 线性衰减
            let blobs: [(f32, f32, f32, f32, Color32, f32); 3] = [
                (0.22, 0.00, 0.54, 0.31, Color32::from_rgb(45, 165, 255), 0.13),
                (0.88, 0.04, 0.45, 0.31, Color32::from_rgb(112, 88, 255), 0.13),
                (0.50, 1.10, 0.62, 0.43, Color32::from_rgb(44, 118, 255), 0.09),
            ];
            for (cx, cy, rx, ry, col, peak) in blobs {
                let dx = (u - cx) / rx;
                let dy = (v - cy) / ry;
                let d = (dx * dx + dy * dy).sqrt();
                let f = (1.0 - d / 0.70).clamp(0.0, 1.0);
                if f > 0.0 {
                    let t = (peak * f.powf(1.15)).clamp(0.0, 1.0);
                    c = lerp_color(c, col, t);
                }
            }
            pixels.push(c);
        }
    }
    let img = egui::ColorImage {
        size: [w, h],
        pixels,
    };
    ctx.load_texture("anyvideo-aurora-bg", img, TextureOptions::LINEAR)
}

/// 应用 Logo 纹理（46px 顶栏显示用，取自资产 icon-256.png）
pub fn load_logo_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../assets/icon-256.png");
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
    Some(ctx.load_texture("anyvideo-logo", color, TextureOptions::LINEAR))
}

/// 在 `update` 开头把极光背景贴到窗口背景层（面板帧需保持透明才能透出）
pub fn paint_window_background(ctx: &egui::Context, tex: &TextureHandle) {
    let screen = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.image(
        tex.id(),
        screen,
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

// ============ 圆角渐变与阴影原语 ============

#[derive(Clone, Copy, Debug)]
pub enum GradientAxis {
    Horizontal,
    Vertical,
    Diagonal,
}

fn sample_stops(stops: &[(f32, Color32)], t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    if stops.is_empty() {
        return Color32::TRANSPARENT;
    }
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if t <= t1 {
            let span = (t1 - t0).max(1e-6);
            return lerp_color(c0, c1, (t - t0) / span);
        }
    }
    stops.last().unwrap().1
}

/// 圆角矩形线性渐变：圆角边界采样成环 + 中心扇形三角化，顶点色按主轴插值
pub fn gradient_round_rect(
    rect: Rect,
    radius: f32,
    axis: GradientAxis,
    stops: &[(f32, Color32)],
) -> Shape {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return Shape::Noop;
    }
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    if r <= 0.5 {
        let c0 = sample_stops(stops, 0.0);
        let c1 = sample_stops(stops, 1.0);
        let mut mesh = Mesh::default();
        let (a, b, c, d) = (
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        );
        let (ta, tb, tc, td) = match axis {
            GradientAxis::Horizontal => (0.0, 0.0, 1.0, 1.0),
            GradientAxis::Vertical => (0.0, 1.0, 1.0, 0.0),
            GradientAxis::Diagonal => (0.0, 0.5, 1.0, 0.5),
        };
        let _ = (c0, c1);
        mesh.colored_vertex(a, sample_stops(stops, ta));
        mesh.colored_vertex(b, sample_stops(stops, tb));
        mesh.colored_vertex(c, sample_stops(stops, tc));
        mesh.colored_vertex(d, sample_stops(stops, td));
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        return Shape::mesh(mesh);
    }
    let pill = r >= rect.height() * 0.49 || r >= rect.width() * 0.49;
    let seg = if pill { 8 } else { 4 };
    let mut ring: Vec<Pos2> = Vec::with_capacity(4 * (seg + 1));
    let corners = [
        (egui::pos2(rect.right() - r, rect.top() + r), -90.0_f32),
        (egui::pos2(rect.right() - r, rect.bottom() - r), 0.0_f32),
        (egui::pos2(rect.left() + r, rect.bottom() - r), 90.0_f32),
        (egui::pos2(rect.left() + r, rect.top() + r), 180.0_f32),
    ];
    for (center, start_deg) in corners {
        for i in 0..=seg {
            let a = (start_deg + 90.0 * i as f32 / seg as f32).to_radians();
            ring.push(egui::pos2(center.x + r * a.cos(), center.y + r * a.sin()));
        }
    }
    let t_of = |p: Pos2| -> f32 {
        let u = (p.x - rect.left()) / rect.width();
        let v = (p.y - rect.top()) / rect.height();
        match axis {
            GradientAxis::Horizontal => u,
            GradientAxis::Vertical => v,
            GradientAxis::Diagonal => (u + v) * 0.5,
        }
    };
    let center = rect.center();
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, sample_stops(stops, t_of(center)));
    for p in &ring {
        mesh.colored_vertex(*p, sample_stops(stops, t_of(*p)));
    }
    let n = ring.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    Shape::mesh(mesh)
}

/// 柔和阴影 / 外发光形状（epaint Shadow 的 RectShape）
pub fn shadow_shape(
    rect: Rect,
    radius: f32,
    offset: [i8; 2],
    blur: u8,
    spread: u8,
    color: Color32,
) -> Shape {
    let r = radius.round().clamp(0.0, 255.0) as u8;
    Shape::Rect(
        Shadow {
            offset,
            blur,
            spread,
            color,
        }
        .as_shape(rect, CornerRadius::same(r)),
    )
}

// ============ 容器 ============

/// 统一玻璃卡片：外投影 + 蓝光 + 纵向渐变底 + 1px 描边 + 顶部高光线
pub fn glass_card_with<R>(
    ui: &mut Ui,
    margin: Margin,
    radius: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let idx = ui.painter().add(Shape::Noop);
    let resp = egui::Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8))
        .inner_margin(margin)
        .show(ui, add);
    let rect = resp.response.rect;
    let mut shapes: Vec<Shape> = Vec::with_capacity(6);
    shapes.push(shadow_shape(
        rect,
        radius,
        [0, 14],
        40,
        0,
        rgba(0, 0, 0, 140),
    ));
    shapes.push(shadow_shape(
        rect,
        radius,
        [0, 24],
        60,
        0,
        rgba(46, 122, 255, 24),
    ));
    shapes.push(gradient_round_rect(
        rect,
        radius,
        GradientAxis::Vertical,
        &[(0.0, CARD_TOP), (1.0, CARD_BOTTOM)],
    ));
    shapes.push(Shape::rect_stroke(
        rect,
        CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8),
        Stroke::new(1.0_f32, CARD_BORDER),
        StrokeKind::Inside,
    ));
    if rect.width() > 80.0 {
        let sheen = Rect::from_min_size(
            rect.left_top() + egui::vec2(26.0, 0.0),
            egui::vec2(rect.width() - 52.0, 1.2),
        );
        shapes.push(gradient_round_rect(
            sheen,
            0.6,
            GradientAxis::Horizontal,
            &[
                (0.0, Color32::TRANSPARENT),
                (0.5, CARD_SHEEN),
                (1.0, Color32::TRANSPARENT),
            ],
        ));
    }
    ui.painter().set(idx, Shape::Vec(shapes));
    resp
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    glass_card_with(
        ui,
        Margin {
            left: 20,
            right: 20,
            top: 17,
            bottom: 17,
        },
        R_CARD as f32,
        add,
    )
}

pub fn subcard<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    egui::Frame::new()
        .fill(ROW_BG)
        .stroke(Stroke::new(1.0_f32, ROW_BORDER))
        .corner_radius(CornerRadius::same(R_SUBCARD))
        .inner_margin(Margin::same(12))
        .show(ui, add)
}

/// 细水平分隔线（中央略亮、两端渐隐）
pub fn hairline(ui: &mut Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
    if rect.width() > 0.0 {
        ui.painter().add(gradient_round_rect(
            rect,
            0.5,
            GradientAxis::Horizontal,
            &[
                (0.0, rgba(255, 255, 255, 26)),
                (0.55, rgba(255, 255, 255, 9)),
                (1.0, Color32::TRANSPARENT),
            ],
        ));
    }
}

// ============ 按钮 ============

#[derive(Clone)]
struct BtnStyle {
    height: f32,
    radius: u8,
    pad_x: f32,
    gap: f32,
    font: f32,
    bold: bool,
    icon: Option<Icon>,
    icon_size: f32,
    icon_color: Color32,
    fg: Color32,
    fg_disabled: Color32,
    bg: Color32,
    bg_hover: Color32,
    bg_press: Color32,
    border: Color32,
    border_hover: Color32,
    border_press: Color32,
    disabled_bg: Color32,
    disabled_border: Color32,
    gradient: Option<&'static [(f32, Color32)]>,
    glow: Option<Color32>,
    sheen: bool,
    /// 图标按钮：不排文字、宽高由 width_override 或 height 决定
    icon_only: bool,
    width_override: Option<f32>,
}

impl BtnStyle {
    fn glass() -> Self {
        Self {
            height: 40.0,
            radius: R_SMALL,
            pad_x: 14.0,
            gap: 7.0,
            font: FS_SMALL,
            bold: false,
            icon: None,
            icon_size: 15.0,
            icon_color: GLASS_BTN_ICON,
            fg: SUBTEXT,
            fg_disabled: Color32::from_rgb(0x5C, 0x68, 0x80),
            bg: GLASS_BTN_BG,
            bg_hover: GLASS_BTN_BG_HOVER,
            bg_press: GLASS_BTN_BG_PRESS,
            border: GLASS_BTN_BORDER,
            border_hover: GLASS_BTN_BORDER_HOVER,
            border_press: ACCENT_BORDER,
            disabled_bg: rgba(255, 255, 255, 5),
            disabled_border: rgba(255, 255, 255, 12),
            gradient: None,
            glow: None,
            sheen: false,
            icon_only: false,
            width_override: None,
        }
    }
}

fn draw_styled_button(ui: &mut Ui, text: &str, enabled: bool, st: &BtnStyle) -> Response {
    let font = if st.bold {
        bold(st.font)
    } else {
        FontId::proportional(st.font)
    };
    let fg = if enabled { st.fg } else { st.fg_disabled };
    let text_galley = if text.is_empty() {
        None
    } else {
        Some(ui.painter().layout_no_wrap(text.to_owned(), font, fg))
    };
    let text_w = text_galley.as_ref().map_or(0.0, |g| g.size().x);
    let content_w = match (st.icon, text.is_empty()) {
        (Some(_), false) if !st.icon_only => st.icon_size + st.gap + text_w,
        (Some(_), _) => st.icon_size,
        (None, _) => text_w,
    };
    let size = egui::vec2(
        st.width_override
            .unwrap_or_else(|| (content_w + st.pad_x * 2.0).max(st.height)),
        st.height,
    );
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let id = resp.id;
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
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let radius = CornerRadius::same(st.radius);
    let painter = ui.painter();
    if !enabled {
        painter.rect(
            rect,
            radius,
            st.disabled_bg,
            Stroke::new(1.0_f32, st.disabled_border),
            StrokeKind::Inside,
        );
    } else {
        if let Some(glow) = st.glow {
            let g = lerp_color(glow, Color32::TRANSPARENT, press * 0.35);
            painter.add(shadow_shape(rect, st.radius as f32, [0, 10], 22, 0, g));
        }
        if let Some(stops) = st.gradient {
            let adjusted: Vec<(f32, Color32)> = stops
                .iter()
                .map(|(t, c)| {
                    let c = lerp_color(*c, Color32::WHITE, hover * 0.07);
                    let c = lerp_color(c, Color32::BLACK, press * 0.06);
                    (*t, c)
                })
                .collect();
            painter.add(gradient_round_rect(
                rect,
                st.radius as f32,
                GradientAxis::Diagonal,
                &adjusted,
            ));
            if st.sheen {
                let hl = egui::Rect::from_min_max(
                    egui::pos2(rect.left() + rect.width() * 0.18, rect.top() + 1.0),
                    egui::pos2(rect.right() - rect.width() * 0.18, rect.top() + 2.0),
                );
                painter.add(gradient_round_rect(
                    hl,
                    0.5,
                    GradientAxis::Horizontal,
                    &[
                        (0.0, Color32::TRANSPARENT),
                        (0.5, rgba(255, 255, 255, 70)),
                        (1.0, Color32::TRANSPARENT),
                    ],
                ));
            }
        } else {
            let fill = lerp_color(lerp_color(st.bg, st.bg_hover, hover), st.bg_press, press);
            painter.rect_filled(rect, radius, fill);
        }
        let bc = lerp_color(lerp_color(st.border, st.border_hover, hover), st.border_press, press);
        if bc.a() > 0 {
            painter.rect_stroke(rect, radius, Stroke::new(1.0_f32, bc), StrokeKind::Inside);
        }
    }
    // 内容：图标 + 文本
    let mut x = rect.center().x - content_w / 2.0;
    if let Some(icon) = st.icon {
        let icon_col = if enabled { st.icon_color } else { st.fg_disabled };
        let ir = Rect::from_min_size(
            egui::pos2(x, rect.center().y - st.icon_size / 2.0),
            egui::vec2(st.icon_size, st.icon_size),
        );
        icons::paint(painter, ir, icon, icon_col);
        x += st.icon_size + if st.icon_only { 0.0 } else { st.gap };
    }
    if let Some(g) = text_galley {
        let pos = egui::pos2(x, rect.center().y - g.size().y / 2.0);
        painter.galley(pos, g, fg);
    }
    resp
}

pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    primary_button_icon(ui, text, None, enabled)
}

/// 主按钮（渐变底 + 蓝光 + 顶部高光）；可选前置图标
pub fn primary_button_icon(ui: &mut Ui, text: &str, icon: Option<Icon>, enabled: bool) -> Response {
    let mut st = BtnStyle::glass();
    st.height = 42.0;
    st.radius = R_SMALL;
    st.pad_x = 17.0;
    st.gap = 7.0;
    st.font = FS_BTN_PRIMARY;
    st.bold = true;
    st.icon = icon;
    st.icon_size = 16.0;
    st.icon_color = Color32::WHITE;
    st.fg = Color32::WHITE;
    st.fg_disabled = MUTED;
    st.gradient = Some(&GRAD_PRIMARY);
    st.glow = Some(rgba(53, 126, 255, 153));
    st.sheen = true;
    st.disabled_bg = CARD_2;
    st.disabled_border = CARD_BORDER;
    draw_styled_button(ui, text, enabled, &st)
}

/// 一键下载主按钮：高 50、圆角 14、15 号加粗、18 号下载图标
pub fn download_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let mut st = BtnStyle::glass();
    st.height = 50.0;
    st.radius = R_SUBCARD;
    st.pad_x = 22.0;
    st.gap = 9.0;
    st.font = FS_HEADING;
    st.bold = true;
    st.icon = Some(Icon::Download);
    st.icon_size = 18.0;
    st.icon_color = Color32::WHITE;
    st.fg = Color32::WHITE;
    st.fg_disabled = MUTED;
    st.gradient = Some(&GRAD_PRIMARY);
    st.glow = Some(rgba(53, 126, 255, 170));
    st.sheen = true;
    st.disabled_bg = CARD_2;
    st.disabled_border = CARD_BORDER;
    draw_styled_button(ui, text, enabled, &st)
}

/// 次按钮（玻璃底，高 40，设置页与通用场景）
pub fn secondary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let mut st = BtnStyle::glass();
    st.height = 40.0;
    st.pad_x = 14.0;
    draw_styled_button(ui, text, enabled, &st)
}

/// 玻璃按钮（可选图标，高 40，链接卡用）
pub fn ghost_button(ui: &mut Ui, text: &str, icon: Option<Icon>, enabled: bool) -> Response {
    let mut st = BtnStyle::glass();
    st.height = 40.0;
    st.radius = R_SMALL;
    st.pad_x = 13.0;
    st.icon = icon;
    st.icon_size = 15.0;
    draw_styled_button(ui, text, enabled, &st)
}

/// 操作行玻璃按钮（高 46、圆角 12、13 号字、可选图标）
pub fn action_button(ui: &mut Ui, text: &str, icon: Option<Icon>, enabled: bool) -> Response {
    let mut st = BtnStyle::glass();
    st.height = 46.0;
    st.radius = R_CONTROL;
    st.pad_x = 15.0;
    st.font = FS_BODY;
    st.icon = icon;
    st.icon_size = 15.0;
    draw_styled_button(ui, text, enabled, &st)
}

/// 小按钮（设置页与批量队列，高 28、圆角 8、12 号字）
pub fn small_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let mut st = BtnStyle::glass();
    st.height = 28.0;
    st.radius = 8;
    st.pad_x = 10.0;
    st.font = FS_CAPTION;
    st.icon_size = 13.0;
    st.bg = rgba(255, 255, 255, 8);
    st.border = rgba(255, 255, 255, 18);
    draw_styled_button(ui, text, enabled, &st)
}

/// 文字按钮（任务行“打开文件 / 打开文件夹 / 重试”，高 30、圆角 8、11.5 号字）
pub fn text_button(ui: &mut Ui, text: &str, icon: Option<Icon>, enabled: bool) -> Response {
    let mut st = BtnStyle::glass();
    st.height = 30.0;
    st.radius = 8;
    st.pad_x = 10.0;
    st.gap = 5.0;
    st.font = FS_TINY;
    st.icon = icon;
    st.icon_size = 12.5;
    st.icon_color = Color32::from_rgb(0x8F, 0xA2, 0xC4);
    st.fg = Color32::from_rgb(0xB6, 0xC4, 0xDD);
    st.bg = rgba(255, 255, 255, 10);
    st.border = rgba(255, 255, 255, 19);
    draw_styled_button(ui, text, enabled, &st)
}

/// 图标按钮（32×32、圆角 9、玻璃底）
pub fn icon_button(ui: &mut Ui, icon: Icon, enabled: bool) -> Response {
    icon_button_sized(ui, icon, 32.0, 32.0, R_TINY, 14.0, enabled)
}

/// 自定义尺寸图标按钮（链接卡“清空” 38×40、圆角 11、图标 15）
pub fn icon_button_sized(
    ui: &mut Ui,
    icon: Icon,
    w: f32,
    h: f32,
    radius: u8,
    icon_size: f32,
    enabled: bool,
) -> Response {
    let mut st = BtnStyle::glass();
    st.height = h;
    st.width_override = Some(w);
    st.radius = radius;
    st.pad_x = 0.0;
    st.icon = Some(icon);
    st.icon_size = icon_size;
    st.icon_only = true;
    draw_styled_button(ui, "", enabled, &st)
}

/// 纯文字强调按钮（折叠区里的“去设置”等），无底色，悬停提亮
pub fn accent_text_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let font = bold(FS_CAPTION);
    let probe = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), ACCENT);
    let size = egui::vec2(probe.size().x + 8.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let hover = anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), T_MICRO);
    let col = if !enabled {
        MUTED
    } else {
        lerp_color(ACCENT, Color32::WHITE, hover * 0.25)
    };
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, col);
    ui.painter()
        .galley(rect.center() - g.size() / 2.0, g, col);
    resp
}

/// 弱强调文字按钮（任务面板“清空已完成”）：无底色、12 号字、悬停提亮
pub fn ghost_text_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let font = FontId::proportional(FS_CAPTION);
    let probe = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), FAINT);
    let size = egui::vec2(probe.size().x + 8.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let hover = anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), T_MICRO);
    let col = if !enabled {
        Color32::from_rgb(0x5C, 0x68, 0x80)
    } else {
        lerp_color(FAINT, TEXT, hover)
    };
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, col);
    ui.painter()
        .galley(rect.center() - g.size() / 2.0, g, col);
    resp
}

// ============ 胶囊与标签 ============

/// 通用软底胶囊（设置页、批量队列沿用旧签名）：高约 26、12 号字、1px 同色系描边
pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> Response {
    let border = with_alpha(fg, 46);
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(11, 5))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(FS_CAPTION).color(fg));
        })
        .response
}

/// 状态胶囊行的状态色组
#[derive(Clone, Copy)]
pub struct ChipStyle {
    pub fg: Color32,
    pub bg: Color32,
    pub border: Color32,
}

pub const CHIP_SITE: ChipStyle = ChipStyle {
    fg: Color32::from_rgb(0xA3, 0xC8, 0xFF),
    bg: rgba(86, 150, 255, 26),
    border: rgba(92, 153, 255, 56),
};
pub const CHIP_SUCCESS: ChipStyle = ChipStyle {
    fg: SUCCESS_TEXT,
    bg: SUCCESS_SOFT,
    border: SUCCESS_BORDER,
};
pub const CHIP_GOLD: ChipStyle = ChipStyle {
    fg: VIP_GOLD,
    bg: rgba(246, 185, 76, 23),
    border: rgba(246, 185, 76, 56),
};
pub const CHIP_ACCENT: ChipStyle = ChipStyle {
    fg: Color32::from_rgb(0x9C, 0xC4, 0xFF),
    bg: ACCENT_SOFT,
    border: ACCENT_BORDER,
};
pub const CHIP_WARN: ChipStyle = ChipStyle {
    fg: WARN_TEXT,
    bg: WARN_SOFT,
    border: WARN_BORDER,
};
pub const CHIP_MUTED: ChipStyle = ChipStyle {
    fg: MUTED,
    bg: rgba(255, 255, 255, 10),
    border: rgba(255, 255, 255, 22),
};

/// 带图标与键值分色的状态胶囊（高 28、胶囊圆角、12 号字）
pub fn chip(ui: &mut Ui, icon: Option<Icon>, key: &str, value: &str, style: &ChipStyle) -> Response {
    let key_font = FontId::proportional(FS_CAPTION);
    let val_font = FontId::proportional(FS_CAPTION);
    let key_col = with_alpha(style.fg, 184);
    let key_g = if key.is_empty() {
        None
    } else {
        Some(ui.painter().layout_no_wrap(key.to_owned(), key_font, key_col))
    };
    let val_g = ui
        .painter()
        .layout_no_wrap(value.to_owned(), val_font, style.fg);
    let icon_w = if icon.is_some() { 13.0 + 6.0 } else { 0.0 };
    let key_w = key_g.as_ref().map_or(0.0, |g| g.size().x);
    let total_w = 11.0 * 2.0 + icon_w + key_w + val_g.size().x;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(total_w.max(40.0), 28.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(255),
        style.bg,
        Stroke::new(1.0_f32, style.border),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + 11.0;
    if let Some(ic) = icon {
        let ir = Rect::from_min_size(egui::pos2(x, rect.center().y - 6.5), egui::vec2(13.0, 13.0));
        icons::paint(painter, ir, ic, style.fg);
        x += 19.0;
    }
    if let Some(g) = key_g {
        let pos = egui::pos2(x, rect.center().y - g.size().y / 2.0);
        let w = g.size().x;
        painter.galley(pos, g, key_col);
        x += w;
    }
    let vg = val_g;
    let pos = egui::pos2(x, rect.center().y - vg.size().y / 2.0);
    let h = vg.size().y;
    painter.galley(pos, vg, style.fg);
    let _ = h;
    resp
}

/// 顶栏状态胶囊的内容片段：文字、字号、是否加粗、颜色
pub struct PillSpan {
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub color: Color32,
}

/// 顶栏状态胶囊（高 40、胶囊圆角、16 号内边距、可选圆点与图标、可点击）
pub fn rich_pill(
    ui: &mut Ui,
    bg: Color32,
    border: Color32,
    dot: Option<Color32>,
    icon: Option<(Icon, f32, Color32)>,
    spans: &[PillSpan],
    clickable: bool,
) -> Response {
    let pad_x = 15.0_f32;
    let gap = 8.0_f32;
    let galleys: Vec<_> = spans
        .iter()
        .map(|s| {
            let font = if s.bold {
                bold(s.size)
            } else {
                FontId::proportional(s.size)
            };
            (
                ui.painter().layout_no_wrap(s.text.clone(), font, s.color),
                s.color,
            )
        })
        .collect();
    let mut parts_w = 0.0_f32;
    let mut count: usize = 0;
    if dot.is_some() {
        parts_w += 8.0;
        count += 1;
    }
    if let Some((_, isz, _)) = icon {
        parts_w += isz;
        count += 1;
    }
    for (g, _) in &galleys {
        parts_w += g.size().x;
        count += 1;
    }
    let content_w = parts_w + gap * (count.saturating_sub(1) as f32);
    let total_w = content_w + pad_x * 2.0;
    let sense = if clickable {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(total_w, 40.0), sense);
    if clickable && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(255),
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + pad_x;
    if let Some(c) = dot {
        let cpt = egui::pos2(x + 4.0, rect.center().y);
        painter.circle_filled(cpt, 7.0, with_alpha(c, 36));
        painter.circle_filled(cpt, 4.0, c);
        x += 8.0 + gap;
    }
    if let Some((ic, isz, icol)) = icon {
        let ir = Rect::from_min_size(egui::pos2(x, rect.center().y - isz / 2.0), egui::vec2(isz, isz));
        icons::paint(painter, ir, ic, icol);
        x += isz + gap;
    }
    for (g, col) in galleys {
        let pos = egui::pos2(x, rect.center().y - g.size().y / 2.0);
        let w = g.size().x;
        painter.galley(pos, g, col);
        x += w + gap;
    }
    resp
}

/// 任务面板标题右侧的小徽标（高 22、11 号字、可选脉冲圆点）
pub fn mini_badge(ui: &mut Ui, text: &str, dot: Option<Color32>) -> Response {
    let font = bold(FS_BADGE);
    let fg = Color32::from_rgb(0x9C, 0xC4, 0xFF);
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, fg);
    let dot_w = if dot.is_some() { 6.0 + 5.0 } else { 0.0 };
    let w = 9.0 * 2.0 + dot_w + g.size().x;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 22.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(255),
        ACCENT_SOFT,
        Stroke::new(1.0_f32, ACCENT_BORDER),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + 9.0;
    if let Some(c) = dot {
        let cpt = egui::pos2(x + 3.0, rect.center().y);
        painter.circle_filled(cpt, 5.5, with_alpha(c, 46));
        painter.circle_filled(cpt, 3.0, c);
        x += 11.0;
    }
    let gw = g.size().x;
    painter.galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
    let _ = gw;
    resp
}

/// “默认最高画质”渐变描边徽章
pub fn best_badge(ui: &mut Ui, text: &str) -> Response {
    let font = semibold(FS_CAPTION);
    let fg = Color32::from_rgb(0xCF, 0xE6, 0xFF);
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, fg);
    let w = 12.0 * 2.0 + 13.0 + 6.0 + g.size().x;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 30.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.add(gradient_round_rect(
        rect,
        15.0,
        GradientAxis::Diagonal,
        &GRAD_BEST_BORDER,
    ));
    let inner = rect.shrink(1.0);
    painter.rect_filled(inner, CornerRadius::same(14), Color32::from_rgb(0x12, 0x1A, 0x2C));
    let ic = Rect::from_min_size(
        egui::pos2(rect.left() + 12.0, rect.center().y - 6.5),
        egui::vec2(13.0, 13.0),
    );
    icons::paint(painter, ic, Icon::Sparkles, Color32::from_rgb(0x7F, 0xE0, 0xFF));
    let tx = rect.left() + 12.0 + 13.0 + 6.0;
    painter.galley(
        egui::pos2(tx, rect.center().y - g.size().y / 2.0),
        g,
        fg,
    );
    resp
}

// ============ 分段控件 ============

/// 一体式分段控件（顶栏「下载 / 设置」）：选中段渐变胶囊 + 投影，未选中悬停提亮。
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
                .layout_no_wrap((*t).to_owned(), semibold(FS_SEGMENT), TEXT);
            (g.size().x + 46.0).max(min_w)
        })
        .collect();
    let total_w: f32 = widths.iter().sum::<f32>() + pad * 2.0;
    let container_h = height + pad * 2.0;
    let (rect, base) =
        ui.allocate_exact_size(egui::vec2(total_w, container_h), egui::Sense::hover());
    let base_id = base.id;
    ui.painter().rect(
        rect,
        CornerRadius::same(255),
        rgba(255, 255, 255, 13),
        Stroke::new(1.0_f32, rgba(255, 255, 255, 19)),
        StrokeKind::Inside,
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
        // 悬停软底（未选中时）
        let hb = (1.0 - sel) * hover;
        if hb > 0.01 {
            ui.painter().rect_filled(
                seg,
                CornerRadius::same((height / 2.0).round() as u8),
                rgba(255, 255, 255, (hb * 12.0) as u8),
            );
        }
        // 选中渐变胶囊（按过渡系数淡入，叠加投影）
        if sel > 0.01 {
            let cx = sel;
            let p = seg.center();
            let shrunk = Rect::from_min_max(
                p + (seg.min - p) * cx,
                p + (seg.max - p) * cx,
            );
            ui.painter().add(shadow_shape(
                shrunk,
                height / 2.0,
                [0, 6],
                14,
                0,
                rgba(62, 120, 245, (0.55 * cx * 255.0) as u8),
            ));
            ui.painter().add(gradient_round_rect(
                shrunk,
                height / 2.0,
                GradientAxis::Diagonal,
                &[(0.0, GRAD_SEGMENT[0].1), (1.0, GRAD_SEGMENT[1].1)],
            ));
        }
        let idle_col = lerp_color(MUTED, Color32::from_rgb(0xC7, 0xD2, 0xE6), hover * (1.0 - sel));
        let text_color = lerp_color(idle_col, Color32::WHITE, sel);
        let font = if is_sel {
            semibold(FS_SEGMENT)
        } else {
            FontId::proportional(FS_SEGMENT)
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

// ============ 折叠区 ============

/// 卡内折叠区（如「高级参数」「登录凭据说明」）：标题行整行可点击，展开 / 收起带高度与透明度过渡。
/// 返回展开时 body 的返回值。
pub fn disclosure<R>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    title: &str,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    disclosure_inner(ui, id_salt, None, title, add_body)
}

/// 带前置图标的折叠区（如「登录凭据说明」左侧盾牌）；有图标时不再画折叠箭头
pub fn disclosure_icon<R>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    icon: Icon,
    title: &str,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    disclosure_inner(ui, id_salt, Some(icon), title, add_body)
}

fn disclosure_inner<R>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    icon: Option<Icon>,
    title: &str,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let id = ui.make_persistent_id(("disclosure", id_salt));
    let mut state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
    let openness = state.openness(ui.ctx());
    let full_w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(full_w, 22.0), egui::Sense::hover());
    let click = ui.interact(rect, id.with("hdr"), egui::Sense::click());
    if click.clicked() {
        state.toggle(ui);
    }
    if click.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hover = anim_bool(ui.ctx(), id.with("h"), click.hovered(), T_MICRO);
    let title_color = lerp_color(Color32::from_rgb(0xA7, 0xB5, 0xD0), TEXT, hover);
    let icon_color = lerp_color(Color32::from_rgb(0x7C, 0x8D, 0xAE), TEXT, hover);
    let mut x = rect.left() + 1.0;
    if let Some(ic) = icon {
        let ir = Rect::from_min_size(
            egui::pos2(x, rect.center().y - 7.0),
            egui::vec2(14.0, 14.0),
        );
        icons::paint(ui.painter(), ir, ic, icon_color);
        x += 14.0 + 8.0;
    } else {
        let ic = if openness > 0.4 {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let ic_col = lerp_color(Color32::from_rgb(0x7B, 0x8B, 0xA9), ACCENT, hover);
        let ir = Rect::from_min_size(
            egui::pos2(x, rect.center().y - 6.5),
            egui::vec2(13.0, 13.0),
        );
        icons::paint(ui.painter(), ir, ic, ic_col);
        x += 13.0 + 8.0;
    }
    ui.painter().text(
        egui::pos2(x, rect.center().y),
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

// ============ 富下拉（清晰度选择器） ============

pub enum SelectPart {
    /// 常规副值片段（如 “HEVC”）
    Text(String),
    /// 加粗副值片段（如 “768 kbps”“约 79.6 MB”）
    Strong(String),
}

/// 清晰度富下拉：主值 + 分隔线 + 副值片段 + 箭头；点击展开选项列表。
/// 返回本次被点选的选项下标。
pub fn rich_select(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    main_text: &str,
    sub_parts: &[SelectPart],
    options: &[String],
    selected: usize,
) -> Option<usize> {
    let open_id = ui.make_persistent_id(("rich_select_open", &id_salt));
    let mut is_open = ui.ctx().data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));

    let main_font = bold(FS_SELECT_MAIN);
    let main_fg = Color32::from_rgb(0xF2, 0xF6, 0xFF);
    let main_g = ui
        .painter()
        .layout_no_wrap(main_text.to_owned(), main_font, main_fg);

    // 组装副值片段
    let mut sub_job = egui::text::LayoutJob::default();
    for (i, part) in sub_parts.iter().enumerate() {
        if i > 0 {
            sub_job.append(
                " · ",
                0.0,
                egui::TextFormat {
                    font_id: FontId::proportional(FS_SMALL),
                    color: Color32::from_rgb(0x96, 0xA6, 0xC3),
                    ..Default::default()
                },
            );
        }
        match part {
            SelectPart::Text(t) => sub_job.append(
                t,
                0.0,
                egui::TextFormat {
                    font_id: FontId::proportional(FS_SMALL),
                    color: Color32::from_rgb(0x96, 0xA6, 0xC3),
                    ..Default::default()
                },
            ),
            SelectPart::Strong(t) => sub_job.append(
                t,
                0.0,
                egui::TextFormat {
                    font_id: semibold(FS_SMALL),
                    color: Color32::from_rgb(0xC9, 0xD5, 0xEB),
                    ..Default::default()
                },
            ),
        }
    }
    let sub_g = if sub_parts.is_empty() {
        None
    } else {
        Some(ui.painter().layout_job(sub_job))
    };

    let pad_l = 16.0_f32;
    let pad_r = 13.0_f32;
    let gap = 10.0_f32;
    let sep_w = 1.0_f32;
    let chev_w = 15.0_f32;
    let sub_w = sub_g.as_ref().map_or(0.0, |g| g.size().x);
    let total_w = pad_l
        + main_g.size().x
        + gap
        + sep_w
        + gap
        + sub_w
        + gap
        + chev_w
        + pad_r;
    let total_w = total_w.max(200.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(total_w, 48.0), egui::Sense::click());
    let id = resp.id;
    let hover = anim_bool(ui.ctx(), id.with("h"), resp.hovered(), T_MICRO);
    let press = anim_bool(ui.ctx(), id.with("p"), resp.is_pointer_button_down_on(), T_PRESS);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    // 外圈 3px 光圈
    painter.rect_filled(rect.expand(3.0), CornerRadius::same(15), INPUT_RING);
    // 底：上下渐变
    let bg = gradient_round_rect(
        rect,
        12.0,
        GradientAxis::Vertical,
        &[(0.0, INPUT_TOP), (1.0, INPUT_BOTTOM)],
    );
    let _ = bg;
    painter.add(gradient_round_rect(
        rect,
        12.0,
        GradientAxis::Vertical,
        &[(0.0, INPUT_TOP), (1.0, INPUT_BOTTOM)],
    ));
    if press > 0.01 {
        painter.rect_filled(rect, CornerRadius::same(12), rgba(0, 0, 0, (press * 14.0) as u8));
    }
    let border = lerp_color(
        rgba(92, 153, 255, 92),
        rgba(92, 153, 255, 150),
        hover.max(if is_open { 1.0 } else { 0.0 }),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(12),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    // 内容
    let cy = rect.center().y;
    painter.galley(
        egui::pos2(rect.left() + pad_l, cy - main_g.size().y / 2.0),
        main_g.clone(),
        main_fg,
    );
    let mut x = rect.left() + pad_l + main_g.size().x + gap;
    painter.rect_filled(
        Rect::from_min_size(egui::pos2(x, cy - 8.0), egui::vec2(sep_w, 16.0)),
        CornerRadius::same(1),
        rgba(255, 255, 255, 31),
    );
    x += sep_w + gap;
    if let Some(g) = sub_g {
        let h = g.size().y;
        painter.galley(egui::pos2(x, cy - h / 2.0), g, Color32::WHITE);
    }
    let chev_rect = Rect::from_min_size(
        egui::pos2(rect.right() - pad_r - chev_w, cy - 7.5),
        egui::vec2(15.0, 15.0),
    );
    icons::paint(painter, chev_rect, Icon::ChevronDown, Color32::from_rgb(0x7F, 0xA2, 0xDC));

    if resp.clicked() {
        is_open = !is_open;
        ui.ctx().data_mut(|d| d.insert_temp(open_id, is_open));
    }

    let mut picked: Option<usize> = None;
    if is_open {
        let popup_id = ui.make_persistent_id(("rich_select_popup", &id_salt));
        let area = egui::Area::new(popup_id)
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(rect.left(), rect.bottom() + 6.0))
            .constrain_to(ui.ctx().screen_rect().shrink(4.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgb(0x1A, 0x21, 0x33))
                    .stroke(Stroke::new(1.0_f32, CARD_BORDER))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(6))
                    .shadow(Shadow {
                        offset: [0, 10],
                        blur: 30,
                        spread: 0,
                        color: rgba(0, 0, 0, 150),
                    })
                    .show(ui, |ui| {
                        ui.set_width((rect.width().max(220.0) - 12.0).max(200.0));
                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 2.0);
                        for (i, opt) in options.iter().enumerate() {
                            let (r, rresp) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 32.0),
                                egui::Sense::click(),
                            );
                            let is_sel = i == selected;
                            if rresp.hovered() {
                                ui.painter()
                                    .rect_filled(r, CornerRadius::same(8), ACCENT_SOFT);
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            let col = if is_sel {
                                ACCENT
                            } else if rresp.hovered() {
                                TEXT
                            } else {
                                SUBTEXT
                            };
                            let font = if is_sel {
                                semibold(FS_BODY)
                            } else {
                                FontId::proportional(FS_BODY)
                            };
                            let g = ui.painter().layout_no_wrap(opt.clone(), font, col);
                            let gh = g.size().y;
                            ui.painter()
                                .galley(egui::pos2(r.left() + 10.0, r.center().y - gh / 2.0), g, col);
                            if is_sel {
                                let ir = Rect::from_center_size(
                                    egui::pos2(r.right() - 16.0, r.center().y),
                                    egui::vec2(13.0, 13.0),
                                );
                                icons::paint(ui.painter(), ir, Icon::Check, ACCENT);
                            }
                            if rresp.clicked() {
                                picked = Some(i);
                            }
                        }
                    });
            });
        let (any_click, pointer, esc) = ui.ctx().input(|i| {
            (
                i.pointer.any_click(),
                i.pointer.interact_pos(),
                i.key_pressed(egui::Key::Escape),
            )
        });
        let in_popup = pointer.map_or(false, |p| area.response.rect.contains(p));
        let in_button = pointer.map_or(false, |p| rect.contains(p));
        if let Some(i) = picked {
            ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
            return Some(i);
        }
        if esc || (any_click && !in_popup && !in_button && !resp.clicked()) {
            ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
        }
    }
    None
}

// ============ 其他辅助 ============

pub fn muted_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(FS_CAPTION).color(MUTED));
}

pub fn wrap_label(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(size).color(color)).wrap());
}