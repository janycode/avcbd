use std::fs;

/// 读取仓库根的 VERSION 文件（格式 `x.y`），返回 (x, y)
fn read_version_file() -> (u64, u64) {
    let raw = fs::read_to_string("VERSION").unwrap_or_else(|e| panic!("无法读取 VERSION 文件：{e}"));
    let xy = raw.trim();
    let parts: Vec<&str> = xy.split('.').collect();
    if parts.len() != 2 || parts.iter().any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) {
        panic!("VERSION 文件必须形如 x.y（纯数字）：{xy:?}");
    }
    let x = parts[0].parse::<u64>().unwrap_or_else(|_| panic!("VERSION 的 x 无法解析：{xy:?}"));
    let y = parts[1].parse::<u64>().unwrap_or_else(|_| panic!("VERSION 的 y 无法解析：{xy:?}"));
    (x, y)
}

/// 校验 CI 注入的 Build Version：x.y.zz 纯数字（zz 允许超过两位）
fn validate_release_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=VERSION");
    println!("cargo:rerun-if-env-changed=ANYVIDEO_VERSION");

    let (x, y) = read_version_file();
    let release = std::env::var("ANYVIDEO_VERSION")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let display_version = match &release {
        Some(v) => {
            if !validate_release_version(v) {
                panic!("ANYVIDEO_VERSION 必须形如 x.y.zz（纯数字）：{v:?}");
            }
            v.clone()
        }
        None => format!("{x}.{y}.00-dev"),
    };
    println!("cargo:rustc-env=ANYVIDEO_BUILD_VERSION={display_version}");
    if release.is_some() {
        println!("cargo:rustc-env=ANYVIDEO_RELEASE_BUILD=1");
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Windows 资源版本号必须形如 a.b.c.d（无前导零）
        let numeric = display_version.split('-').next().unwrap_or(&display_version);
        let nums: Vec<&str> = numeric.split('.').collect();
        let pick = |i: usize| -> u64 { nums.get(i).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0) };
        let file_version = format!("{}.{}.{}.0", pick(0), pick(1), pick(2));

        let mut res = winresource::WindowsResource::new();
        // 多尺寸图标：16/24/32/48/64/128/256，供任务栏、任务管理器、资源管理器使用
        res.set_icon("assets/icon.ico");
        res.set_language(0x0409);
        res.set("ProductName", "AnyVideo");
        res.set("FileDescription", "AnyVideo - Any video can be downloaded");
        res.set("OriginalFilename", "AnyVideo.exe");
        res.set("FileVersion", file_version.as_str());
        res.set("ProductVersion", display_version.as_str());
        res.set(
            "LegalCopyright",
            "For personal learning and backup use only",
        );
        if let Err(e) = res.compile() {
            panic!("failed to compile Windows resources (icon): {e}");
        }
    }
}