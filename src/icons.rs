use eframe::egui::{
    self, Color32, Painter, Rect, TextureFilter, TextureHandle, TextureOptions, TextureWrapMode,
};

/// 主界面线性图标（与 `assets/ui-icons.png` 图集单元格一一对应，顺序不可改）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Link,
    Clipboard,
    Close,
    Sparkles,
    ChevronDown,
    ChevronRight,
    Download,
    Copy,
    Zap,
    FileText,
    Folder,
    Clock,
    Monitor,
    Play,
    Calendar,
    Hash,
    Tv,
    Crown,
    CheckCircle,
    Check,
    Info,
    AlertTriangle,
    Shield,
    Pause,
    Activity,
}

const ATLAS_BYTES: &[u8] = include_bytes!("../assets/ui-icons.png");
const ATLAS_COLS: usize = 8;
const ATLAS_ROWS: usize = 4;
const ATLAS_CELL: f32 = 64.0;
const ATLAS_W: f32 = ATLAS_COLS as f32 * ATLAS_CELL;
const ATLAS_H: f32 = ATLAS_ROWS as f32 * ATLAS_CELL;

fn atlas_id() -> egui::Id {
    egui::Id::new("anyvideo_ui_icon_atlas")
}

/// 把 25 个白色线性图标图集上传为纹理并缓存在 ctx 临时数据里；重复调用安全。
pub fn init(ctx: &egui::Context) {
    let exists = ctx
        .data(|d| d.get_temp::<TextureHandle>(atlas_id()))
        .is_some();
    if exists {
        return;
    }
    let Ok(img) = image::load_from_memory(ATLAS_BYTES) else {
        return;
    };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
    let options = TextureOptions {
        magnification: TextureFilter::Linear,
        minification: TextureFilter::Linear,
        wrap_mode: TextureWrapMode::ClampToEdge,
        mipmap_mode: Some(TextureFilter::Linear),
    };
    let tex = ctx.load_texture("anyvideo-ui-icons", color, options);
    ctx.data_mut(|d| d.insert_temp(atlas_id(), tex));
}

fn atlas_handle(ctx: &egui::Context) -> Option<TextureHandle> {
    ctx.data(|d| d.get_temp::<TextureHandle>(atlas_id()))
}

/// 图标在图集中的 UV 区间（按单元格内缩 0.5texel，避免相邻单元渗色）
fn atlas_uv(icon: Icon) -> Rect {
    let idx = icon as usize;
    let col = (idx % ATLAS_COLS) as f32;
    let row = (idx / ATLAS_COLS) as f32;
    let pad = 0.5_f32;
    Rect::from_min_max(
        egui::pos2((col * ATLAS_CELL + pad) / ATLAS_W, (row * ATLAS_CELL + pad) / ATLAS_H),
        egui::pos2(
            ((col + 1.0) * ATLAS_CELL - pad) / ATLAS_W,
            ((row + 1.0) * ATLAS_CELL - pad) / ATLAS_H,
        ),
    )
}

/// 在 rect 内按给定颜色绘制图标（白色图集按 color 着色）；图集尚未初始化时返回 false 且不绘制。
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) -> bool {
    let Some(tex) = atlas_handle(painter.ctx()) else {
        return false;
    };
    painter.image(tex.id(), rect, atlas_uv(icon), color);
    true
}

/// 便于按钮内部取图标：在指定中心位置画 size 边长的图标
pub fn paint_centered(painter: &Painter, center: egui::Pos2, size: f32, icon: Icon, color: Color32) {
    paint(
        painter,
        Rect::from_center_size(center, egui::vec2(size, size)),
        icon,
        color,
    );
}