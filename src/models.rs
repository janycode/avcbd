use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// 并发下载数下限
pub const CONCURRENCY_MIN: u32 = 1;
/// 并发下载数上限
pub const CONCURRENCY_MAX: u32 = 10;

fn default_download_dir() -> String {
    let base = dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| std::env::temp_dir());
    base.join("AnyVideo").to_string_lossy().to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub download_dir: String,
    /// "none" | "edge" | "chrome" | "firefox"
    pub browser: String,
    pub cookies_paste: String,
    pub concurrency: u32,
    pub proxy: String,
    pub yt_dlp_path: String,
    pub ffmpeg_dir: String,
    /// 上次成功检查 Application Update 的 Unix 时间戳（秒）
    pub last_update_check: i64,
    /// 上次发起 Application Update 检查的 Unix 时间戳（秒），失败后据此做短间隔重试
    pub last_update_attempt: i64,
    /// 已在后台下载完成、等待重启生效的版本号（空表示无）
    pub pending_update_version: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            download_dir: default_download_dir(),
            browser: "none".into(),
            cookies_paste: String::new(),
            concurrency: 2,
            proxy: String::new(),
            yt_dlp_path: String::new(),
            ffmpeg_dir: String::new(),
            last_update_check: 0,
            last_update_attempt: 0,
            pending_update_version: String::new(),
        }
    }
}

impl Settings {
    /// 生效的并发下载数：配置文件里越界或非法（0）的值收拢到允许范围
    pub fn effective_concurrency(&self) -> u32 {
        self.concurrency.clamp(CONCURRENCY_MIN, CONCURRENCY_MAX)
    }

    pub fn has_login_state(&self) -> bool {
        !self.cookies_paste.trim().is_empty()
            || (self.browser != "none" && !self.browser.is_empty())
    }

    pub fn login_mode_text(&self) -> String {
        if !self.cookies_paste.trim().is_empty() {
            "粘贴的 Cookie".to_string()
        } else {
            match self.browser.as_str() {
                "edge" => "Microsoft Edge 浏览器登录态".to_string(),
                "chrome" => "Google Chrome 浏览器登录态".to_string(),
                "firefox" => "Mozilla Firefox 浏览器登录态".to_string(),
                _ => "未配置（匿名访问）".to_string(),
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Tools {
    pub yt_dlp: Option<PathBuf>,
    pub yt_dlp_version: Option<String>,
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    /// 包含 ffmpeg.exe 的目录，用于传给 yt-dlp 的 --ffmpeg-location
    pub bin_dir: Option<PathBuf>,
    pub ready: bool,
    pub status: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum TaskStatus {
    Queued,
    Running,
    Merging,
    Done,
    Failed,
    Canceled,
}

impl TaskStatus {
    pub fn terminal(self) -> bool {
        matches!(
            self,
            TaskStatus::Done | TaskStatus::Failed | TaskStatus::Canceled
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            TaskStatus::Queued => "排队中",
            TaskStatus::Running => "下载中",
            TaskStatus::Merging => "合并中",
            TaskStatus::Done => "已完成",
            TaskStatus::Failed => "失败",
            TaskStatus::Canceled => "已取消",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StreamPlan {
    pub format_id: String,
    /// "video" | "audio" | "single"
    pub role: String,
    pub est_bytes: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub uploader: String,
    pub site: String,
    /// 任务缩略图地址（来自 Analysis.thumbnail_url，任务行 64×36 小图用）
    pub thumb_url: Option<String>,
    /// 任务行规格标签（如 “1080P · HEVC · FFmpeg 合并”），入列时由 Variant 生成
    pub spec_chip: String,
    pub variant_label: String,
    pub format_selector: String,
    pub height: Option<u32>,
    pub is_progressive: bool,
    pub status: TaskStatus,
    pub progress: f32,
    pub speed_bps: Option<f64>,
    pub eta_secs: Option<f64>,
    pub downloaded: u64,
    pub total: u64,
    pub stage_text: String,
    pub error: Option<String>,
    pub file_path: Option<String>,
    pub file_size: Option<u64>,
    pub out_dir: String,
    pub out_base: String,
    pub created_at: i64,
    pub finished_at: Option<i64>,
    pub streams: Vec<StreamPlan>,
    #[serde(skip)]
    pub cancel_flag: Option<Arc<AtomicBool>>,
    #[serde(skip)]
    pub pid: Option<u32>,
}

impl Default for Task {
    fn default() -> Self {
        Self {
            id: 0,
            url: String::new(),
            title: String::new(),
            uploader: String::new(),
            site: String::new(),
            thumb_url: None,
            spec_chip: String::new(),
            variant_label: String::new(),
            format_selector: String::new(),
            height: None,
            is_progressive: false,
            status: TaskStatus::Queued,
            progress: 0.0,
            speed_bps: None,
            eta_secs: None,
            downloaded: 0,
            total: 0,
            stage_text: String::new(),
            error: None,
            file_path: None,
            file_size: None,
            out_dir: String::new(),
            out_base: String::new(),
            created_at: 0,
            finished_at: None,
            streams: Vec::new(),
            cancel_flag: None,
            pid: None,
        }
    }
}

impl Task {
    pub fn is_terminal(&self) -> bool {
        self.status.terminal()
    }
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub id: String,
    pub label: String,
    pub detail: String,
    /// yt-dlp 的 -f 选择器，例如 "30080+30280" 或 "22"
    pub format_selector: String,
    pub video_format_id: Option<String>,
    pub audio_format_id: Option<String>,
    pub progressive: bool,
    pub height: Option<u32>,
    pub width: Option<u32>,
    pub fps: Option<f64>,
    pub codec_label: String,
    pub codec_rank: u8,
    pub dr_rank: u8,
    pub video_kbps: Option<f64>,
    pub audio_kbps: Option<f64>,
    /// 最佳音频流的编码标签（如 AAC / Opus），Progressive Variant 为 None
    pub audio_codec_label: Option<String>,
    pub video_bytes: Option<u64>,
    pub audio_bytes: Option<u64>,
    pub est_bytes: Option<u64>,
    pub ext: String,
    pub video_url: Option<String>,
    pub audio_url: Option<String>,
    pub video_protocol: Option<String>,
    pub audio_protocol: Option<String>,
    pub requires_headers: bool,
    pub is_manifest: bool,
}

impl Variant {
    pub fn res_tag(&self) -> Option<String> {
        self.height.map(|h| format!("{h}P"))
    }

    pub fn streams(&self) -> Vec<StreamPlan> {
        let mut out = Vec::new();
        if self.progressive {
            out.push(StreamPlan {
                format_id: self.video_format_id.clone().unwrap_or_default(),
                role: "single".into(),
                est_bytes: self.est_bytes,
            });
        } else {
            if let Some(v) = &self.video_format_id {
                out.push(StreamPlan {
                    format_id: v.clone(),
                    role: "video".into(),
                    est_bytes: self.video_bytes,
                });
            }
            if let Some(a) = &self.audio_format_id {
                out.push(StreamPlan {
                    format_id: a.clone(),
                    role: "audio".into(),
                    est_bytes: self.audio_bytes,
                });
            }
        }
        out
    }
}

#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub url: String,
    pub webpage_url: String,
    pub video_id: String,
    pub title: String,
    pub uploader: String,
    pub duration: Option<f64>,
    pub extractor_key: String,
    pub site: String,
    pub thumbnail_url: Option<String>,
    pub view_count: Option<u64>,
    pub upload_date: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub variants: Vec<Variant>,
    pub selected: usize,
    pub is_bilibili: bool,
    pub best_height: Option<u32>,
    /// 解析成功时仍需提示给用户的补充说明（如 B 站番剧仅拿到试看片段）
    pub notice: Option<String>,
}

/// GitHub 最新正式 Release 的元信息（Application Update 用）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// 规范化后的 Build Version，如 `0.1.05`
    pub version: String,
    /// Release tag，如 `v0.1.05`
    pub tag: String,
    pub title: String,
    pub notes: String,
    /// 名为 `AnyVideo.exe` 的独立资产下载地址
    pub exe_url: String,
    pub exe_size: Option<u64>,
    pub html_url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Success,
    Error,
}

#[derive(Debug)]
pub enum Event {
    SingleAnalyzed {
        seq: u64,
        result: Result<Analysis, String>,
    },
    BatchItem {
        batch_id: u64,
        index: usize,
        result: Result<Analysis, String>,
    },
    BatchFinished {
        batch_id: u64,
    },
    Thumb {
        key: String,
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    },
    ThumbFailed {
        key: String,
    },
    ToolsChanged,
    SessionChecked(Box<crate::session::SessionStatus>),
    AutoProbeDone(Box<crate::session::ProbeReport>),
    EngineNotice {
        text: String,
        kind: NoticeKind,
    },
    TaskFinished {
        id: u64,
        title: String,
        status: TaskStatus,
        detail: String,
    },
    UpdateCheck {
        silent: bool,
        result: Result<ReleaseInfo, String>,
    },
    UpdateDownloadProgress {
        done: u64,
        total: Option<u64>,
    },
    UpdateDownloaded {
        result: Result<ReleaseInfo, String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_concurrency_defaults_and_clamps() {
        let mut s = Settings::default();
        assert_eq!(s.effective_concurrency(), 2);
        for n in CONCURRENCY_MIN..=CONCURRENCY_MAX {
            s.concurrency = n;
            assert_eq!(s.effective_concurrency(), n);
        }
        s.concurrency = 0;
        assert_eq!(s.effective_concurrency(), CONCURRENCY_MIN);
        s.concurrency = CONCURRENCY_MAX + 5;
        assert_eq!(s.effective_concurrency(), CONCURRENCY_MAX);
    }

    #[test]
    fn settings_deserialize_old_json_keeps_new_update_defaults() {
        let json = r#"{"auto_check_update": true, "last_update_check": 123, "concurrency": 3}"#;
        let s: Settings = serde_json::from_str(json).unwrap();
        assert_eq!(s.concurrency, 3);
        assert_eq!(s.last_update_check, 123);
        assert_eq!(s.last_update_attempt, 0);
        assert!(s.pending_update_version.is_empty());
    }
}
