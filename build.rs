fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        // 多尺寸图标：16/24/32/48/64/128/256，供任务栏、任务管理器、资源管理器使用
        res.set_icon("assets/icon.ico");
        res.set_language(0x0409);
        res.set("ProductName", "AnyVideo");
        res.set("FileDescription", "AnyVideo - Any video can be downloaded");
        res.set("OriginalFilename", "AnyVideo.exe");
        res.set("FileVersion", "0.1.0.0");
        res.set("ProductVersion", "0.1.0");
        res.set(
            "LegalCopyright",
            "For personal learning and backup use only",
        );
        if let Err(e) = res.compile() {
            panic!("failed to compile Windows resources (icon): {e}");
        }
    }
}
