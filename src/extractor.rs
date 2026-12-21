use crate::engine;
use crate::models::{Analysis, Settings, Tools};
use std::path::Path;

/// 解析上下文：Extractor 需要的全部外部输入
pub struct ExtractContext<'a> {
    pub tools: &'a Tools,
    pub settings: &'a Settings,
    pub data_dir: &'a Path,
}

/// 站点解析扩展点。
/// 默认实现是托管 yt-dlp 驱动的 `YtDlpExtractor`（匹配一切 http/https 链接）；
/// 未来想给某个站点写原生 Rust 解析器：实现本 trait，并在 `ExtractorRegistry::default_registry`
/// 里 `register`，注册的 Extractor 会优先于 yt-dlp 匹配。
pub trait Extractor: Send + Sync {
    fn name(&self) -> &'static str;
    fn matches(&self, url: &str) -> bool;
    fn extract(&self, url: &str, ctx: &ExtractContext<'_>) -> Result<Analysis, String>;
}

pub struct YtDlpExtractor;

impl Extractor for YtDlpExtractor {
    fn name(&self) -> &'static str {
        "yt-dlp"
    }

    fn matches(&self, url: &str) -> bool {
        let u = url.trim();
        u.starts_with("http://") || u.starts_with("https://")
    }

    fn extract(&self, url: &str, ctx: &ExtractContext<'_>) -> Result<Analysis, String> {
        engine::analyze(url, ctx.tools, ctx.settings, ctx.data_dir)
    }
}

pub struct ExtractorRegistry {
    extractors: Vec<Box<dyn Extractor>>,
}

impl ExtractorRegistry {
    pub fn default_registry() -> Self {
        Self {
            extractors: vec![Box::new(YtDlpExtractor)],
        }
    }

    /// 新注册的 Extractor 优先匹配
    pub fn register(&mut self, extractor: Box<dyn Extractor>) {
        self.extractors.insert(0, extractor);
    }

    pub fn extract(&self, url: &str, ctx: &ExtractContext<'_>) -> Result<Analysis, String> {
        let u = url.trim();
        if !u.starts_with("http://") && !u.starts_with("https://") {
            return Err("无法识别该链接：请输入以 http:// 或 https:// 开头的视频链接".into());
        }
        for e in &self.extractors {
            if e.matches(u) {
                return e.extract(u, ctx);
            }
        }
        Err("没有可用的解析器能处理这个链接".into())
    }
}
