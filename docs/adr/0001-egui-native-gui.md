# 0001 使用纯 Rust 原生 GUI（egui/eframe）

界面需要单 exe、零 WebView2/Node 依赖，且方便用纯 Rust 维护与扩展。我们选择 `egui/eframe` 立即模式 GUI 而不是 Tauri 或 Slint：Tauri 更漂亮但引入 WebView2 与前端构建链，Slint 需要额外的 DSL 层；egui 的即时模式最贴合“每帧从共享状态渲染”的下载器界面，并且中文可通过加载系统微软雅黑字体直接解决。