//! Build Version（`x.y.zz`）解析、比较与当前构建版本信息。
//!
//! `x.y` 来自仓库根目录 `VERSION` 文件，`zz` 由 CI 按已有 tag 推导；
//! 展示版本与 exe 元信息由 `build.rs` 注入，`Cargo.toml` 保持合法 semver。

/// build.rs 注入的展示版本：正式构建形如 `0.1.01`，本地开发构建形如 `0.1.00-dev`
pub const BUILD_VERSION: &str = env!("ANYVIDEO_BUILD_VERSION");

/// 是否为 CI 注入版本的正式构建（仅用于界面上的版本标识；开发构建同样支持自动检查与一键更新）
pub const IS_RELEASE_BUILD: bool = option_env!("ANYVIDEO_RELEASE_BUILD").is_some();

pub const USER_AGENT: &str = concat!("AnyVideo/", env!("ANYVIDEO_BUILD_VERSION"), " (Windows; Rust)");

/// Build Version 的数值形态，用于逐段比较
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BuildVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl BuildVersion {
    /// 解析 `x.y.zz`、`vx.y.zz`；忽略 `-dev` / `-rc1` / `+meta` 等后缀
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        let s = s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s);
        let numeric = s
            .split(['-', '+', ' '])
            .next()
            .unwrap_or(s)
            .trim();
        let parts: Vec<&str> = numeric.split('.').collect();
        if parts.len() != 3 {
            return None;
        }
        let parse = |p: &str| -> Option<u32> {
            if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            p.parse::<u32>().ok()
        };
        Some(Self {
            major: parse(parts[0])?,
            minor: parse(parts[1])?,
            patch: parse(parts[2])?,
        })
    }

    /// 标准展示形态：zz 两位补零，超过 99 自然变三位
    pub fn display(self) -> String {
        format!("{}.{}.{:02}", self.major, self.minor, self.patch)
    }
}

/// 远端版本是否比当前版本新；任一无法解析都视为不更新
pub fn is_newer_available(current: &str, latest: &str) -> bool {
    match (BuildVersion::parse(current), BuildVersion::parse(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

/// 解析 `x.y.zz` / `vx.y.zz` 为 BuildVersion
pub fn parse_build_version(raw: &str) -> Option<BuildVersion> {
    BuildVersion::parse(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_version_parse_and_format() {
        assert_eq!(parse_build_version("v0.1.01").unwrap().display(), "0.1.01");
        assert_eq!(parse_build_version("0.1.100").unwrap().display(), "0.1.100");
        assert_eq!(
            parse_build_version("0.1.00-dev").unwrap(),
            BuildVersion {
                major: 0,
                minor: 1,
                patch: 0
            }
        );
        assert_eq!(
            parse_build_version("V0.1.01-rc1").unwrap(),
            BuildVersion {
                major: 0,
                minor: 1,
                patch: 1
            }
        );
        assert!(parse_build_version("0.1").is_none());
        assert!(parse_build_version("v0.1.x").is_none());
        assert!(parse_build_version("").is_none());
    }

    #[test]
    fn build_version_numeric_ordering() {
        let v = |s: &str| parse_build_version(s).unwrap();
        assert!(v("v0.1.10") > v("v0.1.02"));
        assert!(v("v0.1.100") > v("v0.1.99"));
        assert!(v("v0.2.00") > v("v0.1.99"));
        assert!(v("v1.0.00") > v("v0.9.99"));
    }

    #[test]
    fn newer_available_rules() {
        assert!(is_newer_available("0.1.01", "v0.1.02"));
        assert!(is_newer_available("0.1.99", "v0.1.100"));
        assert!(is_newer_available("0.1.00-dev", "0.1.01"));
        assert!(!is_newer_available("0.1.02", "v0.1.02"));
        assert!(!is_newer_available("0.1.02", "v0.1.01"));
        assert!(!is_newer_available("garbage", "v0.1.02"));
        assert!(!is_newer_available("0.1.01", "garbage"));
    }
}