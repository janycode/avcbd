#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyvideo::app::AnyVideoApp;
use eframe::egui;

/// 运行时窗口图标（窗口左上角 / 任务栏 / Alt-Tab），与 exe 内嵌图标同源
fn load_window_icon() -> egui::IconData {
    let bytes = include_bytes!("../assets/icon-256.png");
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (width, height) = rgba.dimensions();
            egui::IconData {
                rgba: rgba.into_raw(),
                width,
                height,
            }
        }
        Err(_) => egui::IconData {
            rgba: vec![0, 0, 0, 0],
            width: 1,
            height: 1,
        },
    }
}

fn main() -> eframe::Result<()> {
    let icon = load_window_icon();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AnyVideo · 任意视频下载器")
            .with_inner_size([1440.0, 980.0])
            .with_min_inner_size([1180.0, 760.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "AnyVideo",
        options,
        Box::new(|cc| Ok(Box::new(AnyVideoApp::new(cc)))),
    )
}
