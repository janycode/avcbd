//! 支持站点清单（面向设置界面小字与 README 的简表）。
//!
//! 软件本身不维护站点白名单：解析能力来自托管的 yt-dlp 引擎，
//! 下列清单对应随包分发的 yt-dlp 2026.12.12（`--list-extractors` 共 1756 个提取器）。
//! 更新 yt-dlp 后支持范围会随引擎扩展。

/// 国内常见平台（引擎内置提取器）
pub const DOMESTIC_SITES: &str = "哔哩哔哩（含番剧 / 音频） · 抖音 · 小红书 · 微博 · AcFun · 西瓜视频 · 百度视频 · 搜狐视频 · 知乎 · 爱奇艺 · 优酷 · 虎牙 · 斗鱼 · 央视网 · 网易云音乐 · QQ 音乐 · 喜马拉雅";

/// 海外常见平台（引擎内置提取器）
pub const OVERSEAS_SITES: &str = "YouTube · TikTok · X（Twitter） · Instagram · Facebook · Reddit · Vimeo · Twitch · Dailymotion · Pinterest · Snapchat · LinkedIn · TED · SoundCloud · Bandcamp · NicoNico · TwitCasting · 17live";

/// 通用兜底能力
pub const GENERIC_SITES: &str =
    "任意直接媒体直链（mp4 / webm / m3u8 / mpd / flv 等 HLS / DASH 清单）以及含内嵌视频的普通网页";

/// 说明性小字（数量与边界）
pub const SUPPORT_NOTE: &str = "由托管引擎 yt-dlp 2026.12.12 驱动，共 1756 个提取器（其中 134 条在当前版本标注为暂不可用）。腾讯视频（v.qq）、芒果 TV、快手、酷狗、PPTV、咪咕暂无内置提取器；会员 DRM 正片无法下载；当前版本每次只解析单条视频链接。在「下载引擎」点「检查 yt-dlp 更新」即可获得最新站点支持，完整清单可运行 bin\\yt-dlp.exe --list-extractors 查看。";
