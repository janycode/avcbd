use crate::engine::{self, DownloadJob};
use crate::extractor::{ExtractContext, ExtractorRegistry};
use crate::icons::{self, Icon};
use crate::models::*;
use crate::session::{self as session_mod, LoginState, SessionStatus, SiteAccount};
use crate::settings as settings_mod;
use crate::store::TaskStore;
use crate::theme::{self, *};
use crate::thunder;
use crate::tools as tools_mod;
use crate::update as update_mod;
use crate::util::*;
use crate::variants;
use crate::version;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Layout, Margin, Pos2, Rect, RichText, Stroke, Ui,
};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Download,
    Settings,
}

#[derive(Clone, PartialEq, Eq)]
enum UpdatePhase {
    Idle,
    Checking,
    UpToDate,
    Downloading,
    Downloaded,
    Failed(String),
}

struct Toast {
    text: String,
    kind: NoticeKind,
    created: Instant,
}

enum BatchState {
    Analyzing,
    Ready(Box<Analysis>),
    Failed(String),
}

struct BatchItem {
    /// 原始批次内序号（事件回传、控件 id 都用它，列表增删不影响对应关系）
    index: usize,
    url: String,
    state: BatchState,
}

enum BatchAction {
    Remove(usize),
    Download(usize),
}

enum TaskAction {
    Cancel(u64),
    Retry(u64),
    Remove(u64),
    OpenFile(String),
    OpenFolder(String),
}

/// URL 输入框非空时的即时状态胶囊：图标、键名、值、色组
struct QuickChip {
    icon: Icon,
    key: &'static str,
    value: String,
    style: theme::ChipStyle,
}

pub struct AnyVideoApp {
    settings: Settings,
    store: Arc<Mutex<TaskStore>>,
    tools: Arc<Mutex<Tools>>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    data_dir: PathBuf,
    page: Page,

    url_input: String,
    preview: Option<Analysis>,
    preview_selected: usize,
    analyzing: bool,
    analyze_seq: u64,

    batch: Vec<BatchItem>,
    batch_id: u64,
    batch_total: usize,
    batch_done: usize,
    batch_analyzing: bool,

    thumb_tex: Option<egui::TextureHandle>,
    thumb_key: Option<String>,
    toasts: Vec<Toast>,
    /// 长期持有的剪贴板句柄：arboard 在 Windows 上使用延迟渲染，必须保持实例存活剪贴板内容才有效
    clipboard: Option<arboard::Clipboard>,

    update_phase: UpdatePhase,
    update_release: Option<ReleaseInfo>,
    update_progress: (u64, Option<u64>),
    update_error: Option<String>,
    /// 重启提醒弹窗是否正在显示
    update_dialog_open: bool,
    /// 用户点“稍后提醒”后的静默截止时间（秒）；重启后归零，下次启动会再次弹窗
    update_snooze_until: i64,
    /// 弹窗是否处于“有下载任务进行中，二次确认重启”状态
    update_restart_confirm: bool,
    /// 是否启用自动检查更新（仅调试界面截图模式关闭）
    auto_update_enabled: bool,

    session: SessionStatus,
    session_recheck_pending: bool,
    /// 设置页改动登录态相关配置后的防抖计时
    session_dirty_at: Option<Instant>,

    /// 遍历本机浏览器自动探测到的 B 站登录态（SESSDATA 只保存在内存）
    auto_login: Option<session_mod::ActiveLogin>,
    auto_probe: Option<session_mod::ProbeReport>,
    auto_probe_running: bool,
    /// 最近一次触发探测的 B 站链接，避免输入框每次重绘都重复探测
    url_probe_key: String,
    url_probe_dirty_at: Option<Instant>,
    /// 设置页当前选中的分类下标（默认 0：登录态）
    settings_tab: usize,
    /// 底部任务面板是否展开（默认收起；新任务入列时自动展开一次）
    task_panel_open: bool,
    /// 当前帧底部任务面板高度，供 Toast 避让
    task_panel_h: f32,
    /// 顶栏 Logo 纹理
    logo_tex: Option<egui::TextureHandle>,
    /// 窗口极光背景纹理
    bg_tex: Option<egui::TextureHandle>,
    /// 任务行小缩略图缓存（key 为 thumb_url，最多 16 张）
    task_thumbs: HashMap<String, egui::TextureHandle>,
    task_thumbs_pending: HashSet<String>,
    task_thumbs_order: Vec<String>,
    #[cfg(debug_assertions)]
    snapshot_frames: u32,
}

impl AnyVideoApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::setup(&cc.egui_ctx);
        icons::init(&cc.egui_ctx);
        // 原生标题栏切换为暗色，与示意图顶部深色标题栏一致
        cc.egui_ctx
            .send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
        let logo_tex = theme::load_logo_texture(&cc.egui_ctx);
        let bg_tex = Some(theme::make_aurora_texture(&cc.egui_ctx));
        let settings = settings_mod::load_settings();
        let (tx, rx) = mpsc::channel();
        let store = Arc::new(Mutex::new(TaskStore::load()));
        store.lock().unwrap().save_history();
        let tools = Arc::new(Mutex::new(Tools::default()));
        let data_dir = settings_mod::data_dir();
        let mut app = Self {
            settings,
            store,
            tools,
            tx,
            rx,
            data_dir,
            page: Page::Download,
            url_input: String::new(),
            preview: None,
            preview_selected: 0,
            analyzing: false,
            analyze_seq: 0,
            batch: Vec::new(),
            batch_id: 0,
            batch_total: 0,
            batch_done: 0,
            batch_analyzing: false,
            thumb_tex: None,
            thumb_key: None,
            toasts: Vec::new(),
            clipboard: arboard::Clipboard::new().ok(),
            update_phase: UpdatePhase::Idle,
            update_release: None,
            update_progress: (0, None),
            update_error: None,
            update_dialog_open: false,
            update_snooze_until: 0,
            update_restart_confirm: false,
            auto_update_enabled: true,
            session: SessionStatus {
                checking: false,
                browsers: Vec::new(),
                bilibili: SiteAccount::checking(),
                checked_at: 0,
            },
            session_recheck_pending: false,
            session_dirty_at: None,
            auto_login: None,
            auto_probe: None,
            auto_probe_running: false,
            url_probe_key: String::new(),
            url_probe_dirty_at: None,
            settings_tab: 0,
            task_panel_open: false,
            task_panel_h: 0.0,
            logo_tex,
            bg_tex,
            task_thumbs: HashMap::new(),
            task_thumbs_pending: HashSet::new(),
            task_thumbs_order: Vec::new(),
            #[cfg(debug_assertions)]
            snapshot_frames: 0,
        };
        // 仅调试构建：本地界面核对模式（注入与设计示意图一致的样例状态并自动截图后退出，不写盘）
        #[cfg(debug_assertions)]
        if let Ok(mode) = std::env::var("ANYVIDEO_UI_SNAPSHOT") {
            app.tools.lock().unwrap().ready = true;
            app.auto_update_enabled = false;
            if mode != "empty" {
                app.apply_ui_snapshot_fixture(&cc.egui_ctx);
            }
            return app;
        }
        // 启动清理：保留校验有效的 .new；待重启版本已生效或失效时清掉残留
        let has_valid_new = update_mod::cleanup_leftovers();
        let pending_version = app.settings.pending_update_version.trim().to_string();
        let pending_valid = has_valid_new
            && !pending_version.is_empty()
            && version::is_newer_available(version::BUILD_VERSION, &pending_version);
        if pending_valid {
            app.update_phase = UpdatePhase::Downloaded;
            app.update_dialog_open = true;
        } else {
            if has_valid_new {
                update_mod::remove_pending_exe();
            }
            if !app.settings.pending_update_version.is_empty() {
                app.settings.pending_update_version.clear();
                app.persist_settings();
            }
        }
        app.spawn_init_tools(&cc.egui_ctx);
        app.maybe_auto_check_update(&cc.egui_ctx);
        app.spawn_session_check(&cc.egui_ctx);
        app
    }

    /// 仅调试构建：注入界面核对样例状态（全部在内存中，不落盘）
    #[cfg(debug_assertions)]
    fn apply_ui_snapshot_fixture(&mut self, ctx: &egui::Context) {
        self.settings.concurrency = 2;
        let url = "https://www.bilibili.com/video/BV1VxU8zmEXE/".to_string();
        self.url_input = url.clone();
        let cover_url = "snapshot://cover".to_string();

        let mut v0 = snapshot_variant("v0", "1080P · HEVC · 768 kbps · 约 79.6 MB", 1080, "HEVC", 2, 768.0, 162.0, false);
        v0.video_bytes = Some(71_300_000);
        v0.audio_bytes = Some(12_100_000);
        v0.est_bytes = Some(83_470_000);
        let mut v1 = snapshot_variant("v1", "1080P · H.264 · 1200 kbps · 约 86.0 MB", 1080, "H.264", 1, 1200.0, 128.0, false);
        v1.video_bytes = Some(77_000_000);
        v1.audio_bytes = Some(13_000_000);
        v1.est_bytes = Some(90_180_000);
        let v2 = snapshot_variant("v2", "720P · H.264 · 600 kbps · 约 43.0 MB", 720, "H.264", 1, 600.0, 0.0, true);
        let mut v3 = snapshot_variant("v3", "480P · H.264 · 320 kbps · 约 23.0 MB", 480, "H.264", 1, 320.0, 0.0, true);
        v3.est_bytes = Some(24_100_000);
        let mut v2m = v2;
        v2m.est_bytes = Some(45_100_000);

        let analysis = Analysis {
            url: url.clone(),
            webpage_url: url.clone(),
            video_id: "BV1VxU8zmEXE".into(),
            title: "GPT6.3 Astra回答“人应该怎样度过一生？”竟然如此感性和通透！".into(),
            uploader: "大咖视野".into(),
            duration: Some(719.0),
            extractor_key: "BiliBili".into(),
            site: "哔哩哔哩".into(),
            thumbnail_url: Some(cover_url.clone()),
            view_count: Some(1_204_000),
            upload_date: Some("2026-12-18".into()),
            width: Some(1920),
            height: Some(1080),
            variants: vec![v0, v1, v2m, v3],
            selected: 0,
            is_bilibili: true,
            best_height: Some(1080),
            notice: None,
        };
        self.preview = Some(analysis);
        self.preview_selected = 0;

        self.session.bilibili.login = LoginState::LoggedIn {
            uname: "布衣不藏锋".into(),
        };
        self.session.bilibili.vip_label = Some("年度大会员".into());
        self.auto_login = Some(session_mod::ActiveLogin {
            browser: session_mod::BrowserKind::Chrome,
            cookie_line: String::new(),
            uname: "布衣不藏锋".into(),
            vip_label: Some("年度大会员".into()),
        });

        if let Ok(bytes) =
            std::fs::read(r"D:\code\any-video-can-be-down\docs\design\assets\cover-hd.jpg")
        {
            if let Ok(img) = image::load_from_memory(&bytes) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let make = || {
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba)
                };
                let cover =
                    ctx.load_texture("snapshot-cover", make(), egui::TextureOptions::LINEAR);
                let thumb =
                    ctx.load_texture("snapshot-cover-thumb", make(), egui::TextureOptions::LINEAR);
                self.thumb_key = Some(cover_url.clone());
                self.thumb_tex = Some(cover);
                self.task_thumbs.insert(cover_url.clone(), thumb);
            }
        }

        let dl_dir = std::env::temp_dir()
            .join("anyvideo-design-scratch")
            .join("Downloads")
            .join("AnyVideo");
        let _ = std::fs::create_dir_all(&dl_dir);
        let fname = "深圳湾日落延时摄影 [1080P].mp4";
        let fpath = dl_dir.join(fname);
        if !fpath.exists() {
            let _ = std::fs::write(&fpath, b"snapshot");
        }

        let mut store = self.store.lock().unwrap();
        store.tasks.clear();
        let mut active = Task::default();
        active.id = 9001;
        active.title = "GPT6.3 Astra回答“人应该怎样度过一生？”竟然如此感性和通透！".into();
        active.url = url.clone();
        active.site = "哔哩哔哩".into();
        active.uploader = "大咖视野".into();
        active.variant_label = "1080P · HEVC · 768 kbps · 约 79.6 MB".into();
        active.spec_chip = "1080P · HEVC · FFmpeg 合并".into();
        active.height = Some(1080);
        active.is_progressive = false;
        active.status = TaskStatus::Running;
        active.progress = 0.64;
        active.speed_bps = Some(4_400_000.0);
        active.eta_secs = Some(7.0);
        active.downloaded = 53_370_000;
        active.total = 83_470_000;
        active.stage_text = "下载中".into();
        active.thumb_url = Some(cover_url.clone());
        active.created_at = 1_790_000_000;

        let mut done = Task::default();
        done.id = 9000;
        done.title = "深圳湾日落延时摄影｜城市与海".into();
        done.url = "https://www.bilibili.com/video/BV1snapshot/".into();
        done.site = "哔哩哔哩".into();
        done.status = TaskStatus::Done;
        done.is_progressive = true;
        done.spec_chip = "1080P · H.264".into();
        done.height = Some(1080);
        done.file_size = Some(40_055_000);
        done.out_dir = dl_dir.to_string_lossy().to_string();
        done.out_base = "深圳湾日落延时摄影 [1080P]".into();
        done.file_path = Some(fpath.to_string_lossy().to_string());
        done.created_at = 1_789_900_000;
        done.finished_at = Some(1_789_900_000);
        store.tasks.push(active);
        store.tasks.push(done);
        self.task_panel_open = true;
    }

    /// 仅调试构建：界面核对模式逐帧驱动，第 8 帧请求截图，收到后保存 PNG 并关闭窗口
    #[cfg(debug_assertions)]
    fn snapshot_tick(&mut self, ctx: &egui::Context) {
        if std::env::var("ANYVIDEO_UI_SNAPSHOT").is_err() {
            return;
        }
        let mut shot: Option<std::sync::Arc<egui::ColorImage>> = None;
        ctx.input(|i| {
            for ev in &i.events {
                if let egui::Event::Screenshot { image, .. } = ev {
                    shot = Some(image.clone());
                }
            }
        });
        if let Some(img) = shot {
            let out = std::env::var("ANYVIDEO_UI_SNAPSHOT_OUT").unwrap_or_else(|_| {
                std::env::temp_dir()
                    .join("anyvideo_ui_snapshot.png")
                    .to_string_lossy()
                    .to_string()
            });
            let mut rgba = Vec::with_capacity(img.size[0] * img.size[1] * 4);
            for p in &img.pixels {
                let [r, g, b, a] = p.to_srgba_unmultiplied();
                rgba.extend_from_slice(&[r, g, b, a]);
            }
            let _ = image::save_buffer(
                out,
                &rgba,
                img.size[0] as u32,
                img.size[1] as u32,
                image::ColorType::Rgba8,
            );
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.snapshot_frames += 1;
        if self.snapshot_frames == 40 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        ctx.request_repaint();
    }

    fn toast(&mut self, text: impl Into<String>, kind: NoticeKind) {
        self.toasts.push(Toast {
            text: text.into(),
            kind,
            created: Instant::now(),
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    fn persist_settings(&self) {
        settings_mod::save_settings(&self.settings);
    }

    fn spawn_init_tools(&mut self, ctx: &egui::Context) {
        let shared = self.tools.clone();
        let settings = self.settings.clone();
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        thread::spawn(move || {
            let on_change: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx2.request_repaint());
            tools_mod::init_tools(shared, settings, tx, on_change);
        });
    }

    fn spawn_update_ytdlp(&mut self, ctx: &egui::Context) {
        let shared = self.tools.clone();
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        thread::spawn(move || {
            let on_change: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx2.request_repaint());
            tools_mod::update_yt_dlp(shared, tx, on_change);
        });
    }

    /// 后台执行一次自检（浏览器安装 / 运行状态 + 站点登录态与会员标记）
    fn spawn_session_check(&mut self, ctx: &egui::Context) {
        if self.session.checking {
            self.session_recheck_pending = true;
            return;
        }
        self.session.checking = true;
        let settings = self.settings.clone();
        let tools = self.tools.lock().unwrap().clone();
        let data_dir = self.data_dir.clone();
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        thread::spawn(move || {
            let status = session_mod::run_check(&settings, &tools, &data_dir);
            let _ = tx.send(Event::SessionChecked(Box::new(status)));
            ctx2.request_repaint();
        });
    }

    /// 后台遍历本机浏览器，探测可用于 B 站解析/下载的登录态
    fn spawn_browser_probe(&mut self, ctx: &egui::Context) {
        if self.auto_probe_running {
            return;
        }
        self.auto_probe_running = true;
        let settings = self.settings.clone();
        let tools = self.tools.lock().unwrap().clone();
        let data_dir = self.data_dir.clone();
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        thread::spawn(move || {
            let report = session_mod::probe_browsers_for_bilibili(&settings, &tools, &data_dir);
            let _ = tx.send(Event::AutoProbeDone(Box::new(report)));
            ctx2.request_repaint();
        });
    }

    /// 顶栏账号状态 pill 文案与配色；悬停提示放完整信息（用户名 / 无法检测的原因）
    fn session_pill(&self) -> (String, Color32, Color32, Option<String>) {
        let acc = &self.session.bilibili;
        match &acc.login {
            LoginState::Checking => ("B站 登录检测中…".to_string(), MUTED, CARD_2, None),
            LoginState::LoggedIn { uname } => {
                let vip = acc.vip_label.clone().unwrap_or_else(|| "已登录".into());
                let tip = if uname.is_empty() {
                    format!("B站已登录 · {vip}")
                } else {
                    format!("B站已登录：{uname} · {vip}")
                };
                (
                    format!("B站 · {vip}"),
                    SUCCESS,
                    SUCCESS_SOFT,
                    Some(tip),
                )
            }
            LoginState::NotLoggedIn => (
                "B站 未登录（匿名）".to_string(),
                MUTED,
                CARD_2,
                Some("未配置登录态：B 站匿名一般最高 1080P，番剧 / 大会员内容只能获取试看片段".into()),
            ),
            LoginState::Unknown(reason) => (
                "B站 登录态不可用".to_string(),
                WARN,
                WARN_SOFT,
                Some(format!("无法检测 B 站登录态：{reason}")),
            ),
        }
    }

    /// URL 输入框非空时即时展示：网站名称、登录态、会员状态（不触发解析）
    fn url_quick_status(&self) -> Option<Vec<QuickChip>> {
        let (urls, _) = split_url_lines(&self.url_input);
        let url = urls.first()?;
        let site_label = session_mod::site_label_for_url(url)?;
        let is_bili = site_label == "哔哩哔哩";
        let (login_value, login_style) = if is_bili {
            if let Some(a) = &self.auto_login {
                (
                    format!("已自动获取 · {}", a.browser.label()),
                    theme::CHIP_SUCCESS,
                )
            } else if self.auto_probe_running {
                ("正在探测浏览器…".to_string(), theme::CHIP_ACCENT)
            } else {
                match &self.session.bilibili.login {
                    LoginState::Checking => ("检测中…".to_string(), theme::CHIP_MUTED),
                    LoginState::LoggedIn { uname } => {
                        let who = if uname.is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", truncate(uname, 12))
                        };
                        (format!("已登录{who}"), theme::CHIP_SUCCESS)
                    }
                    LoginState::NotLoggedIn => ("未登录（匿名）".to_string(), theme::CHIP_MUTED),
                    LoginState::Unknown(_) => ("无法检测".to_string(), theme::CHIP_WARN),
                }
            }
        } else if !self.settings.cookies_paste.trim().is_empty() {
            ("已粘贴 Cookie（未验证）".to_string(), theme::CHIP_ACCENT)
        } else if let Some(kind) = session_mod::BrowserKind::from_id(&self.settings.browser) {
            (
                format!("从浏览器读取 · {}", kind.label()),
                theme::CHIP_ACCENT,
            )
        } else {
            ("未配置（匿名）".to_string(), theme::CHIP_MUTED)
        };
        let (vip_value, vip_style) = if is_bili {
            if let Some(a) = &self.auto_login {
                match &a.vip_label {
                    Some(v) => (v.clone(), theme::CHIP_GOLD),
                    None => ("非大会员".to_string(), theme::CHIP_MUTED),
                }
            } else if self.auto_probe_running {
                ("检测中…".to_string(), theme::CHIP_MUTED)
            } else {
                match &self.session.bilibili.login {
                    LoginState::LoggedIn { .. } => match &self.session.bilibili.vip_label {
                        Some(v) => (v.clone(), theme::CHIP_GOLD),
                        None => ("非大会员".to_string(), theme::CHIP_MUTED),
                    },
                    LoginState::Checking => ("检测中…".to_string(), theme::CHIP_MUTED),
                    _ => ("未检测".to_string(), theme::CHIP_MUTED),
                }
            }
        } else {
            ("暂不支持检测".to_string(), theme::CHIP_MUTED)
        };
        Some(vec![
            QuickChip {
                icon: Icon::Tv,
                key: "网站：",
                value: site_label,
                style: theme::CHIP_SITE,
            },
            QuickChip {
                icon: Icon::CheckCircle,
                key: "登录态：",
                value: login_value,
                style: login_style,
            },
            QuickChip {
                icon: Icon::Crown,
                key: "会员：",
                value: vip_value,
                style: vip_style,
            },
        ])
    }

    /// URL 输入框为 B 站链接且未拿到可用自动登录态时，给出各浏览器的探测结果
    fn auto_probe_summary_line(&self) -> Option<String> {
        let (urls, _) = split_url_lines(&self.url_input);
        let url = urls.first()?;
        if !session_mod::is_bilibili_url(url) || !self.settings.cookies_paste.trim().is_empty() {
            return None;
        }
        if self.auto_login.is_some() {
            return None;
        }
        if self.auto_probe_running {
            return Some(
                "正在探测本机浏览器登录态…如浏览器弹出“允许远程调试”提示请点“允许”。".into(),
            );
        }
        let report = self.auto_probe.as_ref()?;
        if report.probes.is_empty() {
            return None;
        }
        Some(format!("浏览器探测：{}", report.summary()))
    }

    /// B 站链接未自动拿到登录态时，是否在状态 pill 旁显示 ⓘ 图标；Some(extra) 中 extra 为弹出面板里附加的当前探测结果
    fn url_steps_extra(&self) -> Option<Option<String>> {
        let (urls, _) = split_url_lines(&self.url_input);
        let url = urls.first()?;
        if !session_mod::is_bilibili_url(url) {
            return None;
        }
        if self.auto_login.is_some() || !self.settings.cookies_paste.trim().is_empty() {
            return None;
        }
        if matches!(self.session.bilibili.login, LoginState::LoggedIn { .. }) {
            return None;
        }
        if self.auto_probe.is_none() && !self.auto_probe_running {
            return None;
        }
        let extra = if self.auto_probe_running {
            None
        } else {
            self.auto_probe
                .as_ref()
                .filter(|report| !report.probes.is_empty())
                .map(|report| format!("当前探测：{}", report.summary()))
        };
        Some(extra)
    }

    // ====================== Application Update ======================

    /// 启动时与运行期间定时检查：成功检查后每隔 24 小时再查，失败按 30 分钟重试
    fn maybe_auto_check_update(&mut self, ctx: &egui::Context) {
        if matches!(
            self.update_phase,
            UpdatePhase::Checking | UpdatePhase::Downloading | UpdatePhase::Downloaded
        ) {
            return;
        }
        let now = now_ts();
        if now - self.settings.last_update_check < update_mod::DAILY_CHECK_SECS {
            return;
        }
        if now - self.settings.last_update_attempt < update_mod::RETRY_CHECK_SECS {
            return;
        }
        self.spawn_update_check(ctx, true);
    }

    fn spawn_update_check(&mut self, ctx: &egui::Context, silent: bool) {
        if matches!(
            self.update_phase,
            UpdatePhase::Checking | UpdatePhase::Downloading | UpdatePhase::Downloaded
        ) {
            return;
        }
        self.update_phase = UpdatePhase::Checking;
        self.update_error = None;
        self.settings.last_update_attempt = now_ts();
        self.persist_settings();
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        let proxy = self.settings.proxy.clone();
        thread::spawn(move || {
            let result = update_mod::fetch_latest_release(&proxy);
            let _ = tx.send(Event::UpdateCheck { silent, result });
            ctx2.request_repaint();
        });
    }

    /// 后台限速下载新版本（自动触发，不要求当前没有视频下载任务）
    fn start_update_download(&mut self, ctx: &egui::Context, release: ReleaseInfo) {
        if matches!(
            self.update_phase,
            UpdatePhase::Downloading | UpdatePhase::Downloaded
        ) {
            return;
        }
        self.update_release = Some(release.clone());
        self.update_phase = UpdatePhase::Downloading;
        self.update_error = None;
        self.update_progress = (0, None);
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        let proxy = self.settings.proxy.clone();
        thread::spawn(move || {
            let result = update_mod::download_update_asset(&proxy, &release, &|done, total| {
                let _ = tx.send(Event::UpdateDownloadProgress { done, total });
                ctx2.request_repaint();
            })
            .map(|_| release);
            let _ = tx.send(Event::UpdateDownloaded { result });
            ctx2.request_repaint();
        });
    }

    /// 用户请求立即重启更新：有进行中的下载任务时弹出二次确认
    fn request_update_restart(&mut self) {
        let active = self.store.lock().map(|s| s.active_count()).unwrap_or(0);
        if active > 0 {
            self.update_dialog_open = true;
            self.update_restart_confirm = true;
            return;
        }
        self.perform_update_restart();
    }

    /// 启动外部脚本完成自替换并退出当前进程
    fn perform_update_restart(&mut self) {
        match update_mod::launch_installer() {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                self.update_error = Some(e.clone());
                self.update_restart_confirm = false;
                self.toast(format!("启动更新失败：{e}"), NoticeKind::Error);
            }
        }
    }

    /// 用户把重启提醒推迟到 24 小时后
    fn snooze_update_reminder(&mut self) {
        self.update_dialog_open = false;
        self.update_restart_confirm = false;
        self.update_snooze_until = now_ts() + update_mod::DAILY_CHECK_SECS;
    }

    // ====================== 事件处理 ======================

    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Event::SingleAnalyzed { seq, result } => {
                    if seq != self.analyze_seq {
                        continue;
                    }
                    self.analyzing = false;
                    match result {
                        Ok(a) => {
                            self.preview_selected = 0;
                            self.start_thumb(ctx, &a);
                            self.preview = Some(a);
                        }
                        Err(e) => self.toast(format!("解析失败：{e}"), NoticeKind::Error),
                    }
                }
                Event::BatchItem {
                    batch_id,
                    index,
                    result,
                } => {
                    if batch_id != self.batch_id {
                        continue;
                    }
                    if let Some(item) = self.batch.iter_mut().find(|b| b.index == index) {
                        item.state = match result {
                            Ok(mut a) => {
                                a.selected = 0;
                                BatchState::Ready(Box::new(a))
                            }
                            Err(e) => BatchState::Failed(e),
                        };
                    }
                    self.batch_done += 1;
                }
                Event::BatchFinished { batch_id } => {
                    if batch_id != self.batch_id {
                        continue;
                    }
                    self.batch_analyzing = false;
                    let ok = self
                        .batch
                        .iter()
                        .filter(|b| matches!(b.state, BatchState::Ready(_)))
                        .count();
                    let fail = self.batch.len().saturating_sub(ok);
                    if fail > 0 {
                        self.toast(
                            format!("批量解析完成：成功 {ok} 个，失败 {fail} 个"),
                            NoticeKind::Info,
                        );
                    }
                }
                Event::Thumb {
                    key,
                    rgba,
                    width,
                    height,
                } => {
                    if width > 0 && height > 0 {
                        if self.thumb_key.as_deref() == Some(key.as_str()) {
                            let img = egui::ColorImage::from_rgba_unmultiplied(
                                [width as usize, height as usize],
                                &rgba,
                            );
                            let tex = ctx.load_texture(
                                "anyvideo-thumb",
                                img,
                                egui::TextureOptions::LINEAR,
                            );
                            self.thumb_tex = Some(tex);
                        }
                        // 任务行小缩略图缓存（最多 16 张，超出按最旧淘汰）
                        if !self.task_thumbs.contains_key(&key) {
                            let img = egui::ColorImage::from_rgba_unmultiplied(
                                [width as usize, height as usize],
                                &rgba,
                            );
                            let tex = ctx.load_texture(
                                "anyvideo-task-thumb",
                                img,
                                egui::TextureOptions::LINEAR,
                            );
                            self.task_thumbs.insert(key.clone(), tex);
                            self.task_thumbs_order.push(key.clone());
                            while self.task_thumbs_order.len() > 16 {
                                let old = self.task_thumbs_order.remove(0);
                                self.task_thumbs.remove(&old);
                            }
                        }
                    }
                    self.task_thumbs_pending.remove(&key);
                }
                Event::ThumbFailed { key } => {
                    self.task_thumbs_pending.remove(&key);
                }
                Event::ToolsChanged => {
                    // 引擎就绪（或更新）后补做一次自检，首次自检时 yt-dlp 可能还没初始化完
                    self.spawn_session_check(ctx);
                }
                Event::SessionChecked(status) => {
                    self.session = *status;
                    if self.session_recheck_pending {
                        self.session_recheck_pending = false;
                        self.spawn_session_check(ctx);
                    }
                }
                Event::AutoProbeDone(report) => {
                    self.auto_probe_running = false;
                    self.auto_login = report.active.clone();
                    if let Some(a) = &self.auto_login {
                        self.session.bilibili.login = LoginState::LoggedIn {
                            uname: a.uname.clone(),
                        };
                        self.session.bilibili.vip_label = a.vip_label.clone();
                        self.session.bilibili.source =
                            format!("自动探测（{}）", a.browser.label());
                        self.session.bilibili.detail.clear();
                    }
                    self.auto_probe = Some(*report);
                }
                Event::EngineNotice { text, kind } => self.toast(text, kind),
                Event::TaskFinished {
                    title,
                    status,
                    detail,
                    ..
                } => match status {
                    TaskStatus::Done => self.toast(
                        format!("下载完成：{title}（{detail}）"),
                        NoticeKind::Success,
                    ),
                    TaskStatus::Failed => {
                        self.toast(format!("下载失败：{title} —— {detail}"), NoticeKind::Error)
                    }
                    TaskStatus::Canceled => {
                        self.toast(format!("已取消：{title}"), NoticeKind::Info)
                    }
                    _ => {}
                },
                Event::UpdateCheck { silent, result } => match result {
                    Ok(rel) => {
                        // 只有成功拿到 Release 结果才记入每日检查间隔；失败不占次数
                        self.settings.last_update_check = now_ts();
                        self.settings.last_update_attempt = self.settings.last_update_check;
                        self.persist_settings();
                        if version::is_newer_available(version::BUILD_VERSION, &rel.version) {
                            self.update_error = None;
                            self.update_release = Some(rel.clone());
                            self.toast(
                                format!("发现新版本 v{}，已在后台下载更新", rel.version),
                                NoticeKind::Info,
                            );
                            self.start_update_download(ctx, rel);
                        } else {
                            self.update_phase = UpdatePhase::UpToDate;
                            if !silent {
                                self.toast(
                                    format!("当前已是最新版本 v{}", version::BUILD_VERSION),
                                    NoticeKind::Success,
                                );
                            }
                        }
                    }
                    Err(e) => {
                        if silent {
                            self.update_phase = UpdatePhase::Idle;
                        } else {
                            self.toast(format!("检查更新失败：{e}"), NoticeKind::Error);
                            self.update_phase = UpdatePhase::Failed(e);
                        }
                    }
                },
                Event::UpdateDownloadProgress { done, total } => {
                    self.update_progress = (done, total);
                }
                Event::UpdateDownloaded { result } => match result {
                    Ok(rel) => {
                        self.settings.pending_update_version = rel.version.clone();
                        self.settings.last_update_check = now_ts();
                        self.settings.last_update_attempt = self.settings.last_update_check;
                        self.persist_settings();
                        self.update_release = Some(rel);
                        self.update_phase = UpdatePhase::Downloaded;
                        self.update_error = None;
                        self.update_dialog_open = true;
                        self.update_snooze_until = 0;
                        self.update_restart_confirm = false;
                    }
                    Err(e) => {
                        // 下载失败不打扰，清掉成功检查时间，30 分钟后重新检查并自动重试
                        let now = now_ts();
                        self.settings.last_update_check = 0;
                        self.settings.last_update_attempt = now;
                        self.persist_settings();
                        self.update_phase = UpdatePhase::Failed(e);
                        self.update_restart_confirm = false;
                    }
                },
            }
        }
    }

    fn start_thumb(&mut self, ctx: &egui::Context, a: &Analysis) {
        let Some(url) = a.thumbnail_url.clone() else {
            self.thumb_key = None;
            self.thumb_tex = None;
            return;
        };
        if self.thumb_key.as_deref() == Some(url.as_str()) && self.thumb_tex.is_some() {
            return;
        }
        self.thumb_key = Some(url.clone());
        self.thumb_tex = None;
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        let referer = if a.is_bilibili {
            Some("https://www.bilibili.com/".to_string())
        } else {
            Some(a.webpage_url.clone())
        };
        thread::spawn(move || {
            match fetch_thumb(&url, referer.as_deref()) {
                Ok((rgba, w, h)) => {
                    let _ = tx.send(Event::Thumb {
                        key: url,
                        rgba,
                        width: w,
                        height: h,
                    });
                }
                Err(_) => {
                    let _ = tx.send(Event::ThumbFailed { key: url });
                }
            }
            ctx2.request_repaint();
        });
    }

    /// 任务行小缩略图：缺图且未在途时后台拉取（复用封面抓取与 Event::Thumb 通道）
    fn ensure_task_thumbs(&mut self, ctx: &egui::Context, tasks: &[Task]) {
        for t in tasks {
            let Some(url) = t.thumb_url.clone() else {
                continue;
            };
            if url.is_empty()
                || self.task_thumbs.contains_key(&url)
                || self.task_thumbs_pending.contains(&url)
            {
                continue;
            }
            self.task_thumbs_pending.insert(url.clone());
            let tx = self.tx.clone();
            let ctx2 = ctx.clone();
            let referer = if t.site.contains("哔哩哔哩") {
                Some("https://www.bilibili.com/".to_string())
            } else if !t.url.is_empty() {
                Some(t.url.clone())
            } else {
                None
            };
            thread::spawn(move || {
                match fetch_thumb(&url, referer.as_deref()) {
                    Ok((rgba, w, h)) => {
                        let _ = tx.send(Event::Thumb {
                            key: url,
                            rgba,
                            width: w,
                            height: h,
                        });
                    }
                    Err(_) => {
                        let _ = tx.send(Event::ThumbFailed { key: url });
                    }
                }
                ctx2.request_repaint();
            });
        }
    }

    /// 预览卡封面：投影 + 圆角裁切（16:9 及横幅 cover 居中裁切，竖版 contain 不变形）+ 两个角标
    fn paint_preview_cover(
        &self,
        ui: &mut Ui,
        rect: egui::Rect,
        a: &Analysis,
        v: &Variant,
    ) {
        ui.painter().add(theme::shadow_shape(
            rect,
            14.0,
            [0, 14],
            26,
            0,
            theme::rgba(0, 0, 0, 178),
        ));
        ui.painter()
            .rect_filled(rect, CornerRadius::same(14), CARD_2);
        let has_tex = self.thumb_tex.is_some() && self.thumb_key == a.thumbnail_url;
        if has_tex {
            let tex = self.thumb_tex.as_ref().unwrap();
            let src = tex.size_vec2();
            if src.x > 0.0 && src.y > 0.0 {
                let aspect = src.x / src.y;
                if aspect >= 16.0 / 9.0 - 0.08 {
                    // 16:9 及横幅：cover 居中裁切铺满
                    let scale = (rect.width() / src.x).max(rect.height() / src.y);
                    let crop = egui::vec2(
                        rect.width() / scale / src.x,
                        rect.height() / scale / src.y,
                    );
                    let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), crop);
                    egui::Image::new(egui::load::SizedTexture::new(tex.id(), rect.size()))
                        .uv(uv)
                        .corner_radius(CornerRadius::same(14))
                        .paint_at(ui, rect);
                } else {
                    // 竖版：等比 contain 居中，不裁切不变形
                    let fit = (rect.width() / src.x).min(rect.height() / src.y);
                    let img_size = egui::vec2(src.x * fit, src.y * fit);
                    let img_rect = egui::Rect::from_center_size(rect.center(), img_size);
                    egui::Image::new(egui::load::SizedTexture::new(tex.id(), img_size))
                        .corner_radius(CornerRadius::same(10))
                        .paint_at(ui, img_rect);
                }
            }
        } else {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                if a.thumbnail_url.is_some() {
                    "封面加载中…"
                } else {
                    "暂无封面"
                },
                egui::FontId::proportional(FS_BODY),
                MUTED,
            );
        }
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(14),
            Stroke::new(1.0_f32, theme::rgba(255, 255, 255, 28)),
            egui::StrokeKind::Inside,
        );
        // 角标：左上清晰度，右下时长
        if let Some(tag) = v.res_tag() {
            draw_cover_badge(ui.painter(), rect.left_top() + egui::vec2(8.0, 8.0), &tag, true);
        }
        if let Some(d) = a.duration {
            let text = human_duration(d);
            let size = cover_badge_size(ui.painter(), &text);
            let pos = egui::pos2(
                rect.right() - 8.0 - size.x,
                rect.bottom() - 8.0 - size.y,
            );
            draw_cover_badge(ui.painter(), pos, &text, false);
        }
    }

    // ====================== 解析入口 ======================

    fn parse_urls(&mut self, ctx: &egui::Context) {
        if self.analyzing || self.batch_analyzing {
            return;
        }
        let (all_urls, invalid) = split_url_lines(&self.url_input);
        if all_urls.is_empty() {
            if invalid.is_empty() {
                self.toast("请先粘贴视频链接", NoticeKind::Info);
            } else {
                self.toast(
                    format!(
                        "无法识别：{}（链接需以 http:// 或 https:// 开头）",
                        truncate(&invalid[0], 60)
                    ),
                    NoticeKind::Error,
                );
            }
            return;
        }
        if !invalid.is_empty() {
            self.toast(
                format!("已忽略 {} 行无法识别的链接", invalid.len()),
                NoticeKind::Info,
            );
        }
        let tools = self.tools.lock().unwrap().clone();
        if tools.yt_dlp.is_none() {
            self.toast(
                "下载引擎尚未就绪，请稍候片刻或到「设置」检查下载引擎",
                NoticeKind::Error,
            );
            return;
        }

        if all_urls.len() == 1 {
            self.preview = None;
            self.thumb_tex = None;
            self.thumb_key = None;
            self.analyzing = true;
            self.analyze_seq += 1;
            let seq = self.analyze_seq;
            let url = all_urls[0].clone();
            let settings = self.settings.clone();
            let auto_login = self.auto_login.clone();
            let data_dir = self.data_dir.clone();
            let tx = self.tx.clone();
            let ctx2 = ctx.clone();
            thread::spawn(move || {
                let registry = ExtractorRegistry::default_registry();
                let mut eff = session_mod::effective_settings(&settings, &url, auto_login.as_ref());
                // 尚未探测到自动登录态时，解析前现探一次本机浏览器，拿到可用 SESSDATA 就注入
                if session_mod::is_bilibili_url(&url)
                    && settings.cookies_paste.trim().is_empty()
                    && auto_login.is_none()
                {
                    let report =
                        session_mod::probe_browsers_for_bilibili(&settings, &tools, &data_dir);
                    if let Some(active) = &report.active {
                        eff = session_mod::effective_settings(&settings, &url, Some(active));
                    }
                    let _ = tx.send(Event::AutoProbeDone(Box::new(report)));
                    ctx2.request_repaint();
                }
                let ectx = ExtractContext {
                    tools: &tools,
                    settings: &eff,
                    data_dir: &data_dir,
                };
                let result = registry.extract(&url, &ectx);
                let _ = tx.send(Event::SingleAnalyzed { seq, result });
                ctx2.request_repaint();
            });
        } else {
            let truncated = all_urls.len() > 30;
            let urls: Vec<String> = all_urls.into_iter().take(30).collect();
            if truncated {
                self.toast("一次最多批量解析 30 个链接，多余的已忽略", NoticeKind::Info);
            }
            self.batch_id += 1;
            let bid = self.batch_id;
            self.batch_total = urls.len();
            self.batch_done = 0;
            self.batch_analyzing = true;
            self.batch = urls
                .iter()
                .enumerate()
                .map(|(i, u)| BatchItem {
                    index: i,
                    url: u.clone(),
                    state: BatchState::Analyzing,
                })
                .collect();
            let settings = self.settings.clone();
            let auto_login = self.auto_login.clone();
            let data_dir = self.data_dir.clone();
            let tx = self.tx.clone();
            let ctx2 = ctx.clone();
            thread::spawn(move || {
                let registry = ExtractorRegistry::default_registry();
                let mut probe_done = false;
                let mut probed_active: Option<session_mod::ActiveLogin> = None;
                for (index, url) in urls.into_iter().enumerate() {
                    if !probe_done
                        && session_mod::is_bilibili_url(&url)
                        && settings.cookies_paste.trim().is_empty()
                        && auto_login.is_none()
                    {
                        // 批量里首次遇到 B 站链接时遍历本机浏览器探测登录态
                        let report =
                            session_mod::probe_browsers_for_bilibili(&settings, &tools, &data_dir);
                        probed_active = report.active.clone();
                        let _ = tx.send(Event::AutoProbeDone(Box::new(report)));
                        ctx2.request_repaint();
                        probe_done = true;
                    }
                    let auto = auto_login.as_ref().or(probed_active.as_ref());
                    let eff = session_mod::effective_settings(&settings, &url, auto);
                    let ectx = ExtractContext {
                        tools: &tools,
                        settings: &eff,
                        data_dir: &data_dir,
                    };
                    let result = registry.extract(&url, &ectx);
                    let _ = tx.send(Event::BatchItem {
                        batch_id: bid,
                        index,
                        result,
                    });
                    ctx2.request_repaint();
                }
                let _ = tx.send(Event::BatchFinished { batch_id: bid });
                ctx2.request_repaint();
            });
        }
    }

    fn read_clipboard_and_parse(&mut self, ctx: &egui::Context) {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        let res = match self.clipboard.as_mut() {
            Some(c) => c.get_text().map_err(|e| e.to_string()),
            None => Err("无法访问系统剪贴板".to_string()),
        };
        match res {
            Ok(text) if !text.trim().is_empty() => {
                self.url_input = text.trim().to_string();
                self.parse_urls(ctx);
            }
            Ok(_) => self.toast("剪贴板里没有文本", NoticeKind::Info),
            Err(e) => self.toast(format!("读取剪贴板失败：{e}"), NoticeKind::Error),
        }
    }

    // ====================== 下载队列 ======================

    fn enqueue_task(
        &mut self,
        analysis: &Analysis,
        variant_idx: usize,
        _ctx: &egui::Context,
    ) -> bool {
        let Some(v) = analysis.variants.get(variant_idx).cloned() else {
            return false;
        };
        let dir = PathBuf::from(self.settings.download_dir.trim());
        if dir.as_os_str().is_empty() {
            self.toast("下载目录为空，请到「设置」选择下载目录", NoticeKind::Error);
            return false;
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.toast(format!("无法创建下载目录：{e}"), NoticeKind::Error);
            return false;
        }
        let clean_title = sanitize_filename(&analysis.title);
        let base_raw = match v.res_tag() {
            Some(tag) => format!("{clean_title} [{tag}]"),
            None => clean_title,
        };
        let out_base = make_unique_base(&dir, &base_raw);
        let streams = v.streams();
        let est_total: u64 = streams.iter().filter_map(|s| s.est_bytes).sum();
        let mut store = self.store.lock().unwrap();
        let id = store.alloc_id();
        let mut t = Task::default();
        t.id = id;
        t.url = analysis.url.clone();
        t.title = analysis.title.clone();
        t.uploader = analysis.uploader.clone();
        t.site = analysis.site.clone();
        t.thumb_url = analysis.thumbnail_url.clone();
        t.spec_chip = task_spec_chip(&v);
        t.variant_label = v.label.clone();
        t.format_selector = v.format_selector.clone();
        t.height = v.height;
        t.is_progressive = v.progressive;
        t.status = TaskStatus::Queued;
        t.stage_text = "排队中".into();
        t.total = est_total;
        t.out_dir = dir.to_string_lossy().to_string();
        t.out_base = out_base;
        t.created_at = now_ts();
        t.streams = streams;
        store.add_front(t);
        // 新任务入列时自动展开底部任务面板一次，方便立即看到下载进度
        drop(store);
        self.task_panel_open = true;
        true
    }

    fn pump_queue(&mut self, ctx: &egui::Context) {
        let tools = self.tools.lock().unwrap().clone();
        if tools.yt_dlp.is_none() || tools.ffmpeg.is_none() {
            return;
        }
        let settings = self.settings.clone();
        let max = settings.effective_concurrency() as usize;
        let mut jobs: Vec<DownloadJob> = Vec::new();
        {
            let mut store = self.store.lock().unwrap();
            let running = store.running_count();
            if running >= max {
                return;
            }
            let need = max - running;
            let ids: Vec<u64> = {
                let mut v = Vec::new();
                for t in store.tasks.iter().rev() {
                    if t.status == TaskStatus::Queued {
                        v.push(t.id);
                        if v.len() >= need {
                            break;
                        }
                    }
                }
                v
            };
            for id in ids {
                let Some(t) = store.get_mut(id) else { continue };
                t.status = TaskStatus::Running;
                t.stage_text = "正在启动下载…".into();
                t.progress = 0.0;
                t.downloaded = 0;
                if t.total == 0 {
                    t.total = t.streams.iter().filter_map(|s| s.est_bytes).sum();
                }
                t.speed_bps = None;
                t.eta_secs = None;
                t.error = None;
                t.finished_at = None;
                t.file_path = None;
                t.file_size = None;
                t.cancel_flag = Some(Arc::new(AtomicBool::new(false)));
                t.pid = None;
                jobs.push(DownloadJob {
                    task_id: id,
                    url: t.url.clone(),
                    format_selector: t.format_selector.clone(),
                    out_dir: PathBuf::from(&t.out_dir),
                    out_base: t.out_base.clone(),
                    streams: t.streams.clone(),
                });
            }
        }
        for job in jobs {
            let store = self.store.clone();
            let tx = self.tx.clone();
            let tools2 = tools.clone();
            // 1. 下载使用当前生效设置：粘贴 Cookie > 自动探测到的浏览器登录态 > 匿名回退
            let settings2 =
                session_mod::effective_settings(&self.settings, &job.url, self.auto_login.as_ref());
            let data_dir = self.data_dir.clone();
            let ctx2 = ctx.clone();
            let on_change: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx2.request_repaint());
            thread::spawn(move || {
                engine::run_download(
                    job,
                    tools2,
                    settings2,
                    data_dir,
                    store,
                    Some(tx),
                    Some(on_change),
                );
            });
        }
    }

    fn apply_actions(&mut self, actions: Vec<TaskAction>, ctx: &egui::Context) {
        for act in actions {
            match act {
                TaskAction::Cancel(id) => {
                    let mut save = false;
                    let mut kill_pid: Option<u32> = None;
                    {
                        let mut s = self.store.lock().unwrap();
                        let mut queued_canceled = false;
                        if let Some(t) = s.get_mut(id) {
                            if t.status == TaskStatus::Queued {
                                t.status = TaskStatus::Canceled;
                                t.stage_text = "已取消".into();
                                t.finished_at = Some(now_ts());
                                t.error = None;
                                queued_canceled = true;
                                save = true;
                            }
                            if let Some(flag) = &t.cancel_flag {
                                flag.store(true, Ordering::SeqCst);
                            }
                            if !queued_canceled {
                                kill_pid = t.pid;
                            }
                        }
                        if save {
                            s.save_history();
                        }
                    }
                    if let Some(p) = kill_pid {
                        engine::kill_process_tree(p);
                    }
                }
                TaskAction::Retry(id) => {
                    let mut s = self.store.lock().unwrap();
                    if let Some(t) = s.get_mut(id) {
                        if matches!(t.status, TaskStatus::Failed | TaskStatus::Canceled) {
                            t.status = TaskStatus::Queued;
                            t.progress = 0.0;
                            t.downloaded = 0;
                            t.speed_bps = None;
                            t.eta_secs = None;
                            t.error = None;
                            t.stage_text = "排队中".into();
                            t.finished_at = None;
                            t.cancel_flag = None;
                            t.pid = None;
                            s.save_history();
                        }
                    }
                }
                TaskAction::Remove(id) => {
                    let mut s = self.store.lock().unwrap();
                    let removable = s
                        .tasks
                        .iter()
                        .find(|t| t.id == id)
                        .map(|t| t.is_terminal())
                        .unwrap_or(false);
                    if removable {
                        s.remove(id);
                        s.save_history();
                    }
                }
                TaskAction::OpenFile(p) => open_with_default(&p),
                TaskAction::OpenFolder(p) => open_folder(&p),
            }
        }
        self.pump_queue(ctx);
    }

    // ====================== 迅雷交接 ======================

    fn selected_variant(&self) -> Option<(Analysis, Variant)> {
        let a = self.preview.as_ref()?;
        let v = a.variants.get(self.preview_selected)?;
        Some((a.clone(), v.clone()))
    }

    fn copy_thunder(&mut self, ctx: &egui::Context, open_in_thunder: bool) {
        let Some((a, v)) = self.selected_variant() else {
            return;
        };
        match thunder::links_for_variant(&v) {
            thunder::ThunderLinks::Links(links) => {
                let text = links.join("\n");
                let copied = self
                    .clipboard
                    .as_mut()
                    .map(|c| c.set_text(text.clone()).is_ok())
                    .unwrap_or(false);
                if !copied {
                    ctx.copy_text(text.clone());
                }
                if open_in_thunder {
                    open_with_default(&links[0]);
                }
                let mut msg = if links.len() > 1 {
                    format!(
                        "已复制 {} 条迅雷链接（视频流 + 音频流）{}",
                        links.len(),
                        if open_in_thunder {
                            "，并已调用迅雷协议打开视频流"
                        } else {
                            ""
                        }
                    )
                } else {
                    format!(
                        "已复制迅雷链接{}",
                        if open_in_thunder {
                            "，并已尝试唤起本机迅雷"
                        } else {
                            ""
                        }
                    )
                };
                if let Some(risk) = thunder::risk_note(&v, &links) {
                    msg.push_str(&format!("。注意：{risk}"));
                }
                let kind = if v.requires_headers || links.len() > 1 {
                    NoticeKind::Info
                } else {
                    NoticeKind::Success
                };
                self.toast(msg, kind);
            }
            thunder::ThunderLinks::Blocked(m) => self.toast(m, NoticeKind::Error),
        }
        let _ = a;
    }

    fn export_thunder(&mut self) {
        let Some((a, v)) = self.selected_variant() else {
            return;
        };
        match thunder::links_for_variant(&v) {
            thunder::ThunderLinks::Links(links) => {
                let default_name = format!(
                    "{} [{}].thunder.txt",
                    sanitize_filename(&a.title),
                    v.res_tag().unwrap_or_else(|| "video".into())
                );
                let dir = self.settings.download_dir.clone();
                let _ = std::fs::create_dir_all(&dir);
                let path = rfd::FileDialog::new()
                    .set_directory(&dir)
                    .set_file_name(&default_name)
                    .add_filter("文本文件", &["txt"])
                    .save_file();
                if let Some(p) = path {
                    let text = thunder::export_text(&a, &v, &links);
                    match std::fs::write(&p, text) {
                        Ok(_) => self.toast(
                            format!("已导出迅雷链接：{}", p.display()),
                            NoticeKind::Success,
                        ),
                        Err(e) => self.toast(format!("导出失败：{e}"), NoticeKind::Error),
                    }
                }
            }
            thunder::ThunderLinks::Blocked(m) => self.toast(m, NoticeKind::Error),
        }
    }

    // ====================== 顶栏 ======================

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            // 左：Logo + 品牌名
            if let Some(tex) = &self.logo_tex {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(46.0, 46.0), egui::Sense::hover());
                ui.painter().add(theme::shadow_shape(
                    rect,
                    12.0,
                    [0, 8],
                    18,
                    0,
                    theme::rgba(48, 145, 255, 115),
                ));
                egui::Image::new(egui::load::SizedTexture::new(
                    tex.id(),
                    egui::vec2(46.0, 46.0),
                ))
                .corner_radius(CornerRadius::same(12))
                .paint_at(ui, rect);
            }
            ui.add_space(13.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(
                    RichText::new("AnyVideo")
                        .font(bold(FS_BRAND))
                        .color(Color32::from_rgb(0xF4, 0xF8, 0xFF)),
                );
                ui.label(
                    RichText::new("任意视频链接 · 一键下载最高画质")
                        .size(FS_BRAND_SUB)
                        .color(theme::BRAND_SUB),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let cur = match self.page {
                    Page::Download => 0,
                    Page::Settings => 1,
                };
                if let Some(idx) = theme::segmented(ui, &["下载", "设置"], cur, 0.0, 36.0) {
                    let next = if idx == 0 {
                        Page::Download
                    } else {
                        Page::Settings
                    };
                    if next != self.page {
                        self.page = next;
                    }
                }
                ui.add_space(10.0);
                // 引擎 pill：仅初始化中 / 异常时出现
                let tools = self.tools.lock().unwrap().clone();
                if !tools.ready {
                    let text = if tools.status.is_empty() {
                        "引擎初始化中…".to_string()
                    } else {
                        truncate(&tools.status, 30)
                    };
                    let spans = [theme::PillSpan {
                        text,
                        size: FS_SMALL,
                        bold: false,
                        color: theme::WARN_TEXT,
                    }];
                    let resp = theme::rich_pill(
                        ui,
                        WARN_SOFT,
                        theme::WARN_BORDER,
                        Some(WARN),
                        None,
                        &spans,
                        false,
                    );
                    if !tools.status.is_empty() {
                        resp.on_hover_text(RichText::new(&tools.status).size(FS_CAPTION).color(TEXT));
                    }
                    ui.add_space(10.0);
                }
                // 会员 pill
                let (s_text, _s_fg, _s_bg, s_tip) = self.session_pill();
                let logged = matches!(self.session.bilibili.login, LoginState::LoggedIn { .. });
                let unknown = matches!(self.session.bilibili.login, LoginState::Unknown(_));
                let (m_bg, m_border, m_dot, m_fg, m_icon) = if logged {
                    (
                        theme::SUCCESS_SOFT,
                        theme::SUCCESS_BORDER,
                        theme::SUCCESS,
                        theme::SUCCESS_TEXT,
                        Some((Icon::Crown, 13.0, theme::VIP_GOLD)),
                    )
                } else if unknown {
                    (WARN_SOFT, theme::WARN_BORDER, WARN, theme::WARN_TEXT, None)
                } else {
                    (
                        theme::rgba(255, 255, 255, 10),
                        theme::rgba(255, 255, 255, 22),
                        MUTED,
                        MUTED,
                        None,
                    )
                };
                let spans = [theme::PillSpan {
                    text: s_text,
                    size: FS_SMALL,
                    bold: false,
                    color: m_fg,
                }];
                let resp =
                    theme::rich_pill(ui, m_bg, m_border, Some(m_dot), m_icon, &spans, false);
                if let Some(tip) = s_tip {
                    resp.on_hover_text(RichText::new(tip).size(FS_CAPTION).color(TEXT));
                }
                ui.add_space(10.0);
                // 正在下载 pill（可点击切换底部任务面板）
                let running = self.store.lock().unwrap().running_count();
                let limit = self.settings.effective_concurrency();
                let active = running > 0;
                let (d_bg, d_border, d_dot, d_text, d_num) = if active {
                    (
                        theme::rgba(84, 146, 255, 26),
                        theme::rgba(102, 164, 255, 69),
                        Color32::from_rgb(0x6F, 0xB4, 0xFF),
                        Color32::from_rgb(0xA8, 0xC8, 0xFF),
                        Color32::from_rgb(0xF0, 0xF5, 0xFF),
                    )
                } else {
                    (
                        theme::rgba(255, 255, 255, 10),
                        theme::rgba(255, 255, 255, 20),
                        MUTED,
                        MUTED,
                        MUTED,
                    )
                };
                let spans = [
                    theme::PillSpan {
                        text: "正在下载".to_string(),
                        size: FS_SMALL,
                        bold: false,
                        color: d_text,
                    },
                    theme::PillSpan {
                        text: format!("{running} / {limit}"),
                        size: FS_SMALL,
                        bold: true,
                        color: d_num,
                    },
                ];
                let pill = theme::rich_pill(
                    ui, d_bg, d_border, Some(d_dot), None, &spans, true,
                );
                if pill.clicked() {
                    if self.page == Page::Download {
                        self.task_panel_open = !self.task_panel_open;
                    } else {
                        self.page = Page::Download;
                        self.task_panel_open = true;
                    }
                }
                pill.on_hover_text(
                    RichText::new("点击展开或收起底部下载任务面板 · 进行中的下载任务数 / 并发下载上限（可在设置中调整）")
                        .size(FS_CAPTION)
                        .color(TEXT),
                );
            });
        });
    }

    // ====================== 下载页 ======================

    fn download_page(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let ctrl_enter = ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter));
        let mut do_parse = false;
        let mut do_clipboard = false;

        // ---- 1. 链接卡 ----
        let mut parse_clicked = false;
        let mut clipboard_clicked = false;
        let mut clear_clicked = false;
        theme::glass_card_with(
            ui,
            Margin {
                left: 20,
                right: 20,
                top: 17,
                bottom: 17,
            },
            R_CARD as f32,
            |ui| {
                ui.set_min_width(ui.available_width());
                // 标签 + 右侧提示（定高 17 的手绘行，避免嵌套布局撑高行距）
                let (label_row_rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 17.0),
                    egui::Sense::hover(),
                );
                {
                    let p = ui.painter();
                    let label_fg = Color32::from_rgb(0xAF, 0xBD, 0xD8);
                    let hint_fg = Color32::from_rgb(0x6B, 0x79, 0x96);
                    let bar_rect = egui::Rect::from_min_size(
                        egui::pos2(label_row_rect.left(), label_row_rect.center().y - 6.0),
                        egui::vec2(3.0, 12.0),
                    );
                    p.add(theme::gradient_round_rect(
                        bar_rect,
                        1.5,
                        theme::GradientAxis::Vertical,
                        &theme::GRAD_ACCENT_BAR,
                    ));
                    let lg = p.layout_no_wrap(
                        "视频链接".to_owned(),
                        semibold(FS_BODY),
                        label_fg,
                    );
                    p.galley(
                        egui::pos2(
                            bar_rect.right() + 8.0,
                            label_row_rect.center().y - lg.size().y / 2.0,
                        ),
                        lg,
                        label_fg,
                    );
                    let hg = p.layout_no_wrap(
                        "支持 1000+ 站点 · 多行批量解析 · Ctrl + Enter 快速解析".to_owned(),
                        egui::FontId::proportional(FS_CAPTION),
                        hint_fg,
                    );
                    p.galley(
                        egui::pos2(
                            label_row_rect.right() - hg.size().x,
                            label_row_rect.center().y - hg.size().y / 2.0,
                        ),
                        hg,
                        hint_fg,
                    );
                }
                ui.add_space(11.0);

                // 输入条：聚焦时描边变亮并出现 4px 光圈
                let bg_idx = ui.painter().add(egui::Shape::Noop);
                let mut url_focused = false;
                let shell = egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin {
                        left: 16,
                        right: 8,
                        top: 9,
                        bottom: 9,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (ic_rect, _) = ui
                                .allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                            icons::paint(ui.painter(), ic_rect, Icon::Link, ACCENT);
                            let url_rows = self.url_input.lines().count().max(1).clamp(1, 3);
                            let te_resp = ui.add(
                                egui::TextEdit::multiline(&mut self.url_input)
                                    .desired_rows(url_rows)
                                    .desired_width(f32::INFINITY)
                                    .frame(false)
                                    .hint_text(
                                        RichText::new(
                                            "粘贴视频页面链接或直接媒体链接，支持一次粘贴多行批量解析（如 https://www.bilibili.com/video/BV...）",
                                        )
                                        .size(FS_SMALL)
                                        .color(PLACEHOLDER),
                                    )
                                    .font(egui::FontId::proportional(FS_URL))
                                    .text_color(Color32::from_rgb(0xF0, 0xF4, 0xFD)),
                            );
                            url_focused = te_resp.has_focus();
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self.batch_analyzing {
                                    ui.label(
                                        RichText::new(format!(
                                            "正在批量解析 {}/{}…",
                                            self.batch_done, self.batch_total
                                        ))
                                        .size(FS_BODY)
                                        .color(MUTED),
                                    );
                                    ui.spinner();
                                } else if self.analyzing {
                                    ui.label(
                                        RichText::new("正在解析视频信息…").size(FS_BODY).color(MUTED),
                                    );
                                    ui.spinner();
                                } else if theme::primary_button_icon(
                                    ui,
                                    "解析链接",
                                    Some(Icon::Sparkles),
                                    true,
                                )
                                .clicked()
                                {
                                    parse_clicked = true;
                                }
                                if theme::icon_button_sized(
                                    ui,
                                    Icon::Close,
                                    38.0,
                                    40.0,
                                    R_SMALL,
                                    15.0,
                                    !self.url_input.is_empty(),
                                )
                                .clicked()
                                {
                                    clear_clicked = true;
                                }
                                if theme::ghost_button(ui, "读取剪贴板", Some(Icon::Clipboard), true)
                                    .clicked()
                                {
                                    clipboard_clicked = true;
                                }
                            });
                        });
                    });
                let rect = shell.response.rect;
                let mut shapes: Vec<egui::Shape> = Vec::with_capacity(4);
                if url_focused {
                    shapes.push(egui::Shape::rect_filled(
                        rect.expand(4.0),
                        CornerRadius::same(18),
                        theme::INPUT_RING,
                    ));
                }
                shapes.push(theme::gradient_round_rect(
                    rect,
                    14.0,
                    theme::GradientAxis::Vertical,
                    &[(0.0, theme::INPUT_TOP), (1.0, theme::INPUT_BOTTOM)],
                ));
                let border = if url_focused {
                    theme::INPUT_BORDER
                } else {
                    theme::INPUT_IDLE_BORDER
                };
                shapes.push(egui::Shape::rect_stroke(
                    rect,
                    CornerRadius::same(14),
                    Stroke::new(1.0_f32, border),
                    egui::StrokeKind::Inside,
                ));
                ui.painter().set(bg_idx, egui::Shape::Vec(shapes));

                // 状态胶囊行
                if let Some(chips) = self.url_quick_status() {
                    ui.add_space(12.0);
                    let steps_extra = self.url_steps_extra().flatten();
                    ui.horizontal(|ui| {
                        for c in &chips {
                            theme::chip(ui, Some(c.icon), c.key, &c.value, &c.style);
                        }
                        // 与示意图一致：只要有链接状态胶囊，就显示登录态获取步骤的 ⓘ 入口
                        info_icon(ui, "url_status", steps_extra.as_deref());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.available_width() > 220.0 {
                                ui.label(
                                    RichText::new("粘贴即识别 · 登录态字段自动匹配")
                                        .size(FS_CAPTION)
                                        .color(Color32::from_rgb(0x64, 0x72, 0x8E)),
                                );
                            }
                        });
                    });
                }
                if let Some(summary) = self.auto_probe_summary_line() {
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(summary).size(FS_CAPTION).color(FAINT),
                        )
                        .wrap(),
                    );
                }
            },
        );

        if clear_clicked {
            self.url_input.clear();
        }
        if ctrl_enter {
            do_parse = true;
        }
        if clipboard_clicked {
            do_clipboard = true;
        }
        if parse_clicked {
            do_parse = true;
        }
        if do_clipboard {
            self.read_clipboard_and_parse(ctx);
        } else if do_parse {
            self.parse_urls(ctx);
        }

        // ---- 2. 视频信息 + 画质 + 操作 ----
        if let Some(a) = self.preview.clone() {
            if a.variants.is_empty() {
                self.preview = None;
            } else {
                let mut selected = self.preview_selected.min(a.variants.len() - 1);
                self.preview_selected = selected;
                ui.add_space(15.5);
                let mut clicked_download = false;
                let mut clicked_copy = false;
                let mut clicked_open_thunder = false;
                let mut clicked_export = false;
                let mut goto_settings = false;

                let appear = theme::anim_bool(
                    ctx,
                    egui::Id::new(("preview_appear", a.webpage_url.as_str())),
                    true,
                    theme::T_PAGE,
                );
                ui.scope(|ui| {
                    ui.multiply_opacity(appear);
                    theme::glass_card_with(
                        ui,
                        Margin {
                            left: 22,
                            right: 22,
                            top: 20,
                            bottom: 16,
                        },
                        R_CARD as f32,
                        |ui| {
                            ui.set_min_width(ui.available_width());

                            // ---- 头部：封面 + 信息列 ----
                            ui.horizontal_top(|ui| {
                                let (cover_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(272.0, 153.0),
                                    egui::Sense::hover(),
                                );
                                self.paint_preview_cover(ui, cover_rect, &a, &a.variants[selected]);
                                ui.add_space(20.0);
                                let avail_w = ui.available_width().max(200.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(avail_w, 153.0),
                                    Layout::top_down(Align::LEFT),
                                    |ui| {
                                        ui.set_width(avail_w);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&a.title)
                                                    .font(bold(FS_TITLE))
                                                    .color(TEXT),
                                            )
                                            .wrap(),
                                        );
                                        ui.add_space(9.0);
                                        // 作者行：首字头像 + 作者名 + 站点
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 8.0;
                                            if !a.uploader.is_empty() {
                                                let (av, _) = ui.allocate_exact_size(
                                                    egui::vec2(22.0, 22.0),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter().add(theme::gradient_round_rect(
                                                    av,
                                                    11.0,
                                                    theme::GradientAxis::Diagonal,
                                                    &theme::GRAD_AVATAR,
                                                ));
                                                ui.painter().circle_stroke(
                                                    av.center(),
                                                    11.0,
                                                    Stroke::new(1.0_f32, theme::rgba(255, 255, 255, 56)),
                                                );
                                                let ch = a
                                                    .uploader
                                                    .chars()
                                                    .next()
                                                    .map(|c| c.to_string())
                                                    .unwrap_or_default();
                                                ui.painter().text(
                                                    av.center(),
                                                    Align2::CENTER_CENTER,
                                                    ch,
                                                    bold(11.0),
                                                    Color32::WHITE,
                                                );
                                                ui.label(
                                                    RichText::new(&a.uploader)
                                                        .font(semibold(FS_BODY))
                                                        .color(Color32::from_rgb(0xD6, 0xDF, 0xF1)),
                                                );
                                                ui.label(
                                                    RichText::new("·")
                                                        .size(FS_BODY)
                                                        .color(Color32::from_rgb(0x48, 0x55, 0x72)),
                                                );
                                            }
                                            if !a.site.is_empty() {
                                                ui.label(
                                                    RichText::new(&a.site)
                                                        .size(FS_BODY)
                                                        .color(Color32::from_rgb(0x9E, 0xAB, 0xC6)),
                                                );
                                            }
                                        });
                                        // 元信息行：沉底对齐封面底边
                                        let meta_h = 22.0_f32;
                                        let gap =
                                            (ui.max_rect().bottom() - meta_h - ui.cursor().top())
                                                .max(0.0);
                                        ui.add_space(gap);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = egui::vec2(17.0, 6.0);
                                            if let Some(d) = a.duration {
                                                meta_item(ui, Icon::Clock, &human_duration(d), None);
                                            }
                                            if let (Some(w), Some(h)) = (a.width, a.height) {
                                                meta_item(ui, Icon::Monitor, &format!("{w}×{h}"), None);
                                            }
                                            if let Some(vc) = a.view_count {
                                                meta_item(ui, Icon::Play, &human_count(vc), Some("播放"));
                                            }
                                            if let Some(d) = &a.upload_date {
                                                meta_item(ui, Icon::Calendar, d, None);
                                            }
                                            if !a.video_id.is_empty() {
                                                meta_item(ui, Icon::Hash, &a.video_id, None);
                                            }
                                        });
                                    },
                                );
                            });

                            ui.add_space(16.0);
                            theme::hairline(ui, ui.available_width());
                            ui.add_space(13.0);

                            // ---- 清晰度行 ----
                            let dims = variants::param_dimensions(&a.variants, selected);
                            let res_dim = dims.iter().find(|d| d.id == "res");
                            let v_sel = &a.variants[selected];
                            let main_text = res_dim
                                .map(|d| d.selected.clone())
                                .or_else(|| v_sel.res_tag())
                                .unwrap_or_else(|| "清晰度".to_string());
                            let res_options: Vec<String> = res_dim
                                .map(|d| d.options.clone())
                                .unwrap_or_else(|| vec![main_text.clone()]);
                            let res_idx = res_dim
                                .and_then(|d| d.options.iter().position(|o| o == &d.selected))
                                .unwrap_or(0);
                            let mut sub_parts: Vec<theme::SelectPart> = Vec::new();
                            if !v_sel.codec_label.trim().is_empty() {
                                sub_parts.push(theme::SelectPart::Text(v_sel.codec_label.clone()));
                            }
                            if let Some(kbps) = v_sel.video_kbps {
                                sub_parts
                                    .push(theme::SelectPart::Strong(format!("{:.0} kbps", kbps)));
                            }
                            if let Some(est) = v_sel.est_bytes {
                                sub_parts.push(theme::SelectPart::Strong(format!(
                                    "约 {}",
                                    human_bytes(est as f64)
                                )));
                            }
                            let mut picked_res: Option<String> = None;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                ui.label(RichText::new("清晰度").size(FS_SMALL).color(MUTED));
                                if let Some(idx) = theme::rich_select(
                                    ui,
                                    ("preview_res", a.webpage_url.as_str()),
                                    &main_text,
                                    &sub_parts,
                                    &res_options,
                                    res_idx,
                                ) {
                                    picked_res = Some(res_options[idx].clone());
                                }
                                if selected == 0 {
                                    theme::best_badge(ui, "默认最高画质");
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let note = if selected == 0 {
                                        format!("共 {} 个可选档位 · 已选最高", a.variants.len())
                                    } else {
                                        format!("共 {} 个可选档位", a.variants.len())
                                    };
                                    ui.label(RichText::new(note).size(FS_CAPTION).color(FAINT));
                                });
                            });
                            if let Some(opt) = picked_res {
                                if let Some(idx) =
                                    variants::pick_variant_with(&a.variants, selected, "res", &opt)
                                {
                                    selected = idx;
                                    self.preview_selected = idx;
                                }
                            }

                            // ---- 高级参数与解析详情（默认收起） ----
                            ui.add_space(12.0);
                            let adv_sel = selected;
                            if let Some((changed, sel)) = theme::disclosure(
                                ui,
                                ("preview_advanced", a.webpage_url.as_str()),
                                "高级参数与解析详情",
                                |ui| {
                                    let mut sel = adv_sel;
                                    let changed =
                                        advanced_params_body(ui, &a, &mut sel, "preview_adv");
                                    (changed, sel)
                                },
                            ) {
                                if changed {
                                    selected = sel;
                                    self.preview_selected = sel;
                                }
                            }

                            let v = &a.variants[selected];

                            // ---- 提示条 ----
                            if let Some(notice) = &a.notice {
                                ui.add_space(12.0);
                                notice_box(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.add(egui::Label::new(notice_job(notice)).wrap());
                                        if theme::accent_text_button(ui, "去设置", true).clicked() {
                                            goto_settings = true;
                                        }
                                    });
                                });
                            }

                            if a.is_bilibili && !self.settings.has_login_state() {
                                if a.notice.is_none() {
                                    ui.add_space(12.0);
                                } else {
                                    ui.add_space(8.0);
                                }
                                notice_box(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.add(
                                            egui::Label::new(notice_job(
                                                "未配置登录态：B 站匿名最高 1080P；4K / HDR / 杜比视界等需登录（部分需大会员）。",
                                            ))
                                            .wrap(),
                                        );
                                        if theme::accent_text_button(ui, "去设置", true).clicked() {
                                            goto_settings = true;
                                        }
                                    });
                                    theme::disclosure(ui, "preview_anon_limit", "详情", |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new("B 站匿名一般最高到 1080P，番剧 / 大会员内容只能获取试看片段；1080P 高码率 / 4K / HDR / 杜比视界等档位需导入登录态（部分还需大会员）。")
                                                    .size(FS_CAPTION)
                                                    .color(MUTED),
                                            )
                                            .wrap(),
                                        );
                                    });
                                });
                            }

                            if !v.progressive {
                                ui.add_space(12.0);
                                warning_banner(
                                    ui,
                                    "音视频分离流：一键下载会自动合并为完整成片；迅雷只能收到视频流 + 音频流两条链接，平台校验请求头时可能返回 403。",
                                );
                            } else if v.requires_headers {
                                ui.add_space(12.0);
                                warning_banner(
                                    ui,
                                    "该档位链接需要平台校验请求头：迅雷下载可能返回 403，建议使用「一键下载」。",
                                );
                            }

                            // ---- 操作行 ----
                            ui.add_space(15.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                if theme::download_button(ui, "一键下载", true).clicked() {
                                    clicked_download = true;
                                }
                                if theme::action_button(ui, "复制迅雷链接", Some(Icon::Copy), true)
                                    .clicked()
                                {
                                    clicked_copy = true;
                                }
                                if theme::action_button(ui, "用迅雷打开", Some(Icon::Zap), true)
                                    .clicked()
                                {
                                    clicked_open_thunder = true;
                                }
                                if theme::action_button(ui, "导出 .txt", Some(Icon::FileText), true)
                                    .clicked()
                                {
                                    clicked_export = true;
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    save_path_pill(ui, &self.settings.download_dir);
                                });
                            });

                            // ---- 登录凭据说明（默认收起） ----
                            if let Some(hint) =
                                session_mod::token_hint_for(&a.webpage_url, &a.extractor_key)
                            {
                                let status_text = if hint.site_label == "哔哩哔哩" {
                                    match &self.session.bilibili.login {
                                        LoginState::Checking => "检测中…".to_string(),
                                        LoginState::LoggedIn { uname } => {
                                            let who = if uname.is_empty() {
                                                String::new()
                                            } else {
                                                format!("（{uname}）")
                                            };
                                            let vip = self
                                                .session
                                                .bilibili
                                                .vip_label
                                                .clone()
                                                .unwrap_or_else(|| "非大会员".into());
                                            format!("已登录{who} · {vip}")
                                        }
                                        LoginState::NotLoggedIn => "未登录（匿名）".to_string(),
                                        LoginState::Unknown(reason) => format!("无法检测：{reason}"),
                                    }
                                } else if !self.settings.cookies_paste.trim().is_empty() {
                                    "已粘贴 Cookie".to_string()
                                } else if !self.settings.browser.is_empty()
                                    && self.settings.browser != "none"
                                {
                                    format!("使用浏览器读取（{}）", self.settings.login_mode_text())
                                } else {
                                    "未配置登录态（匿名）".to_string()
                                };
                                ui.add_space(13.0);
                                theme::hairline(ui, ui.available_width());
                                ui.add_space(6.5);
                                theme::disclosure_icon(
                                    ui,
                                    ("preview_login_hint", a.webpage_url.as_str()),
                                    Icon::Shield,
                                    "登录凭据说明",
                                    |ui| {
                                        egui::Frame::new()
                                            .fill(ACCENT_SOFT)
                                            .stroke(Stroke::new(1.0_f32, ACCENT_BORDER))
                                            .corner_radius(CornerRadius::same(R_CONTROL))
                                            .inner_margin(Margin::symmetric(12, 9))
                                            .show(ui, |ui| {
                                                ui.set_min_width(ui.available_width());
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} · 当前：{status_text}",
                                                            hint.site_label
                                                        ))
                                                        .size(FS_CAPTION)
                                                        .color(ACCENT),
                                                    );
                                                    if theme::small_button(ui, "去设置", true).clicked()
                                                    {
                                                        goto_settings = true;
                                                    }
                                                });
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "需要粘贴的字段：{}",
                                                            hint.fields.join("、")
                                                        ))
                                                        .size(FS_CAPTION)
                                                        .color(TEXT),
                                                    )
                                                    .wrap(),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "获取方式：{}说明：{}",
                                                            hint.how_to, hint.note
                                                        ))
                                                        .size(FS_CAPTION)
                                                        .color(MUTED),
                                                    )
                                                    .wrap(),
                                                );
                                            });
                                    },
                                );
                            }
                        },
                    );
                });

                if clicked_download {
                    if self.enqueue_task(&a, self.preview_selected, ctx) {
                        let title = truncate(&a.title, 42);
                        self.toast(format!("已加入下载队列：{title}"), NoticeKind::Success);
                        self.pump_queue(ctx);
                    }
                }
                if clicked_copy {
                    self.copy_thunder(ctx, false);
                }
                if clicked_open_thunder {
                    self.copy_thunder(ctx, true);
                }
                if clicked_export {
                    self.export_thunder();
                }
                if goto_settings {
                    self.page = Page::Settings;
                }
            }
        }

        // ---- 3. 批量解析队列 ----
        if !self.batch.is_empty() {
            ui.add_space(SP_4);
            let mut actions: Vec<BatchAction> = Vec::new();
            let ready = self
                .batch
                .iter()
                .filter(|b| matches!(b.state, BatchState::Ready(_)))
                .count();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("批量解析队列（{}）", self.batch.len()))
                        .font(bold(FS_HEADING))
                        .color(Color32::WHITE),
                );
                if ready > 0 {
                    theme::pill(ui, &format!("可下载 {ready}"), ACCENT, ACCENT_SOFT);
                }
                if self.batch_analyzing {
                    theme::pill(
                        ui,
                        &format!("解析中 {}/{}", self.batch_done, self.batch_total),
                        WARN,
                        WARN_SOFT,
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let clear_enabled = !self.batch_analyzing;
                    if theme::secondary_button(ui, "清空", clear_enabled).clicked() {
                        self.batch.clear();
                    }
                    if theme::primary_button(ui, "全部开始下载", ready > 0).clicked() {
                        for item in &self.batch {
                            if matches!(item.state, BatchState::Ready(_)) {
                                actions.push(BatchAction::Download(item.index));
                            }
                        }
                    }
                });
            });
            ui.add_space(SP_2);
            for item in self.batch.iter_mut() {
                let idx = item.index;
                theme::subcard(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    match &mut item.state {
                        BatchState::Analyzing => {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("正在解析：{}", item.url))
                                            .size(FS_BODY)
                                            .color(MUTED),
                                    )
                                    .truncate(),
                                );
                            });
                        }
                        BatchState::Failed(e) => {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "解析失败：{}",
                                            truncate(&item.url, 64)
                                        ))
                                        .size(FS_BODY)
                                        .color(TEXT),
                                    )
                                    .truncate(),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if theme::small_button(ui, "移除", true).clicked() {
                                        actions.push(BatchAction::Remove(item.index));
                                    }
                                });
                            });
                            ui.add(
                                egui::Label::new(RichText::new(e.clone()).size(FS_BODY).color(DANGER))
                                    .wrap(),
                            );
                        }
                        BatchState::Ready(a) => {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&a.title).font(bold(FS_BODY)).color(TEXT),
                                        )
                                        .truncate(),
                                    );
                                    let mut meta = format!("{}", a.site);
                                    if !a.uploader.is_empty() {
                                        meta.push_str(&format!(" · {}", a.uploader));
                                    }
                                    if let Some(d) = a.duration {
                                        meta.push_str(&format!(" · {}", human_duration(d)));
                                    }
                                    ui.label(RichText::new(meta).size(FS_CAPTION).color(MUTED));
                                });
                                if theme::small_button(ui, "下载", true).clicked() {
                                    actions.push(BatchAction::Download(item.index));
                                }
                                if theme::small_button(ui, "移除", true).clicked() {
                                    actions.push(BatchAction::Remove(item.index));
                                }
                            });
                            let sel = a.selected.min(a.variants.len().saturating_sub(1));
                            let mut new_sel = sel;
                            let dims = variants::param_dimensions(&a.variants, new_sel);
                            ui.horizontal_wrapped(|ui| {
                                if let Some(res_dim) = dims.iter().find(|d| d.id == "res") {
                                    param_combo_one(
                                        ui,
                                        res_dim,
                                        &a.variants,
                                        &mut new_sel,
                                        &format!("batch_{}", idx),
                                    );
                                }
                                if new_sel == 0 {
                                    theme::pill(ui, "默认最高画质", ACCENT, ACCENT_SOFT);
                                }
                            });
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "已选档位：{}",
                                        a.variants[new_sel].label
                                    ))
                                    .size(FS_CAPTION)
                                    .color(MUTED),
                                )
                                .wrap(),
                            );
                            // 与预览卡同一套折叠规则：其余联动参数、解析摘要、流明细收进「高级参数与解析详情」
                            let adv_sel = new_sel;
                            if let Some((changed, sel2)) = theme::disclosure(
                                ui,
                                ("batch_advanced", idx),
                                "高级参数与解析详情",
                                |ui| {
                                    let mut sel = adv_sel;
                                    let changed = advanced_params_body(
                                        ui,
                                        a,
                                        &mut sel,
                                        &format!("batch_{idx}_adv"),
                                    );
                                    (changed, sel)
                                },
                            ) {
                                if changed {
                                    new_sel = sel2;
                                }
                            }
                            a.selected = new_sel;
                        }
                    }
                });
                ui.add_space(SP_2);
            }
            let mut remove_indexes: Vec<usize> = Vec::new();
            for act in actions {
                match act {
                    BatchAction::Remove(idx) => remove_indexes.push(idx),
                    BatchAction::Download(idx) => {
                        let to_enqueue = self.batch.iter().find(|b| b.index == idx).and_then(|b| {
                            match &b.state {
                                BatchState::Ready(a) => Some(((**a).clone(), a.selected)),
                                _ => None,
                            }
                        });
                        if let Some((a, sel)) = to_enqueue {
                            if self.enqueue_task(&a, sel, ctx) {
                                remove_indexes.push(idx);
                                self.pump_queue(ctx);
                            }
                        }
                    }
                }
            }
            remove_indexes.sort_unstable();
            remove_indexes.dedup();
            self.batch.retain(|b| !remove_indexes.contains(&b.index));
        }

        // ---- 4. 下载任务 / 历史 ----
        let tasks_snapshot: Vec<Task> = self.store.lock().unwrap().tasks.clone();
        let limit = self.settings.effective_concurrency();
        self.ensure_task_thumbs(ctx, &tasks_snapshot);
        // 与示意图一致：内容不足一屏时任务面板吸底（等价于 margin-top: auto）
        let card_h = if self.task_panel_h > 1.0 {
            self.task_panel_h - 18.0
        } else {
            57.0
        };
        let cur_y = ui.cursor().top();
        let push = (ctx.screen_rect().bottom() - 16.5 - card_h - cur_y).max(15.5);
        ui.add_space(push);
        self.task_panel(ui, ctx, &tasks_snapshot, limit);
    }

    // ====================== 底部任务面板 ======================

    fn task_panel(&mut self, ui: &mut Ui, ctx: &egui::Context, tasks: &[Task], limit: u32) {
        // 任务为空时常开“三步开始下载”引导；有任务时按用户折叠状态显示
        let open = self.task_panel_open || tasks.is_empty();
        let mut toggle = false;
        let mut clear_terminal = false;
        let mut actions: Vec<TaskAction> = Vec::new();

        let active: Vec<&Task> = tasks
            .iter()
            .filter(|t| matches!(t.status, TaskStatus::Running | TaskStatus::Merging))
            .collect();
        let running = active.len();
        let done = tasks.iter().filter(|t| t.status == TaskStatus::Done).count();
        let failed = tasks.iter().filter(|t| t.status == TaskStatus::Failed).count();
        let speed: f64 = active.iter().filter_map(|t| t.speed_bps).sum();
        let badge_text = task_counts_badge(running, done, failed);
        let thumbs = self.task_thumbs.clone();
        let has_terminal = tasks.iter().any(|t| t.is_terminal());
        let _ = limit;
        ui.spacing_mut().item_spacing.y = 0.0;

        let card = theme::glass_card_with(
            ui,
            Margin {
                left: 20,
                right: 20,
                top: 17,
                bottom: 18,
            },
            R_CARD as f32,
            |ui| {
                ui.set_min_width(ui.available_width());
                let mut left_rect = egui::Rect::NOTHING;
                ui.horizontal(|ui| {
                    let title_resp = ui.label(
                        RichText::new("下载任务")
                            .font(bold(FS_HEADING))
                            .color(Color32::from_rgb(0xED, 0xF2, 0xFB)),
                    );
                    ui.add_space(2.0);
                    let mut right_end = title_resp.rect;
                    if let Some(bt) = &badge_text {
                        let br = theme::mini_badge(ui, bt, Some(Color32::from_rgb(0x6F, 0xB4, 0xFF)));
                        right_end = br.rect;
                    }
                    left_rect = title_resp.rect.union(right_end);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if header_toggle(ui, open).clicked() {
                            toggle = true;
                        }
                        if has_terminal && theme::ghost_text_button(ui, "清空已完成", true).clicked() {
                            clear_terminal = true;
                        }
                        if speed > 0.0 {
                            ui.add_space(4.0);
                            // RTL 布局下按“值、标签、图标”的顺序追加，视觉上为 图标 总速度 数值
                            ui.label(
                                RichText::new(format!("{}/s", human_bytes(speed)))
                                    .font(semibold(FS_SMALL))
                                    .color(Color32::from_rgb(0xCF, 0xE0, 0xFA)),
                            );
                            ui.label(
                                RichText::new("总速度")
                                    .size(FS_SMALL)
                                    .color(Color32::from_rgb(0x84, 0x93, 0xB0)),
                            );
                            let (ir, _) = ui.allocate_exact_size(
                                egui::vec2(13.0, 13.0),
                                egui::Sense::hover(),
                            );
                            icons::paint(
                                ui.painter(),
                                ir,
                                Icon::Activity,
                                Color32::from_rgb(0x45, 0xE0, 0xB4),
                            );
                        }
                        // 收起时的一行摘要：补上总进度（进行中数量见标题旁计数徽标、速度见上方）
                        if !open && running > 0 {
                            let (mut sum_done, mut sum_total) = (0.0_f64, 0.0_f64);
                            for t in &active {
                                if t.total > 0 {
                                    sum_done += t.downloaded as f64;
                                    sum_total += t.total as f64;
                                }
                            }
                            let pct = if sum_total > 0.0 {
                                (sum_done / sum_total * 100.0).round() as u32
                            } else {
                                let avg = active
                                    .iter()
                                    .map(|t| t.progress.clamp(0.0, 1.0))
                                    .sum::<f32>()
                                    / active.len() as f32;
                                (avg * 100.0).round() as u32
                            };
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("{pct}%"))
                                    .font(semibold(FS_SMALL))
                                    .color(Color32::from_rgb(0xCF, 0xE0, 0xFA)),
                            );
                            ui.label(
                                RichText::new("总进度")
                                    .size(FS_SMALL)
                                    .color(Color32::from_rgb(0x84, 0x93, 0xB0)),
                            );
                        }
                    });
                });
                // 标题与徽标整块可点击切换展开 / 收起（避开右侧按钮）
                if left_rect.width() > 0.0 {
                    let left_click = ui.interact(
                        left_rect.expand2(egui::vec2(8.0, 12.0)),
                        ui.make_persistent_id("task_panel_header_left"),
                        egui::Sense::click(),
                    );
                    if left_click.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if left_click.clicked() {
                        toggle = true;
                    }
                }

                if open {
                    ui.add_space(10.0);
                    egui::ScrollArea::vertical()
                        .id_salt("task_panel_scroll")
                        .max_height(200.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if tasks.is_empty() {
                                ui.label(
                                    RichText::new("三步开始下载")
                                        .font(bold(FS_HEADING))
                                        .color(TEXT),
                                );
                                ui.add_space(4.0);
                                for line in [
                                    "1   在上方粘贴视频链接（或直接点“读取剪贴板”），点击“解析链接”",
                                    "2   确认视频信息并选择画质档位（默认已选中最高画质）",
                                    "3   点“一键下载”保存到本地；需要交给迅雷时点“复制迅雷链接”或“导出 .txt”",
                                ] {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(line).size(FS_BODY).color(MUTED),
                                        )
                                        .wrap(),
                                    );
                                }
                            }
                            for (i, t) in tasks.iter().enumerate() {
                                if i > 0 {
                                    ui.add_space(9.0);
                                }
                                task_row(ui, t, ctx, &mut actions, &thumbs);
                            }
                        });
                }
            },
        );
        self.task_panel_h = card.response.rect.height() + 18.0;

        if toggle {
            self.task_panel_open = !self.task_panel_open;
        }
        if clear_terminal {
            self.store.lock().unwrap().clear_terminal();
        }
        if !actions.is_empty() {
            self.apply_actions(actions, ctx);
        }
    }

    // ====================== 设置页 ======================

    fn settings_page(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.spacing_mut().item_spacing.y = 8.0;
        let mut changed = false;
        let mut check_update = false;
        let mut restart_update = false;
        let mut recheck = false;
        let mut reinit = false;
        let mut update = false;
        let tab = self.settings_tab;

        // 左侧设置分类常驻可见，右侧只显示当前分类内容
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(SETTINGS_NAV_W, ui.available_height()),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(SETTINGS_NAV_W);
                    settings_nav(ui, &mut self.settings_tab);
                },
            );
            ui.add_space(SP_4);
            ui.vertical(|ui| {
                egui::ScrollArea::vertical()
                    .id_salt("settings_content_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        theme::card(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(
                                RichText::new(SETTINGS_TITLES[tab])
                                    .font(bold(FS_TITLE))
                                    .color(Color32::WHITE),
                            );
                            ui.add_space(SP_3);
                            match tab {
                                // 登录态
                                0 => {
            ui.add(
                egui::Label::new(
                    RichText::new("B 站等平台对未登录用户只开放部分档位：匿名通常最高 1080P，1080P 高码率 / 4K / HDR / 杜比视界等需要登录态（部分还需大会员）。")
                        .size(FS_BODY)
                        .color(MUTED),
                )
                .wrap(),
            );
            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                ui.label(RichText::new("从浏览器读取").size(FS_BODY).color(TEXT));
                let mut browser = self.settings.browser.clone();
                let label = match browser.as_str() {
                    "edge" => "Microsoft Edge",
                    "chrome" => "Google Chrome",
                    "firefox" => "Mozilla Firefox",
                    _ => "不使用（匿名）",
                };
                egui::ComboBox::from_id_salt("browser_combo")
                    .width(190.0)
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for (v, l) in [
                            ("none", "不使用（匿名）"),
                            ("edge", "Microsoft Edge"),
                            ("chrome", "Google Chrome"),
                            ("firefox", "Mozilla Firefox"),
                        ] {
                            ui.selectable_value(&mut browser, v.to_string(), l);
                        }
                    });
                if browser != self.settings.browser {
                    self.settings.browser = browser;
                    changed = true;
                }
                ui.label(
                    RichText::new("由 yt-dlp 直接读取本机浏览器 Cookie")
                        .size(FS_CAPTION)
                        .color(FAINT),
                );
            });
            ui.add_space(SP_2);
            ui.label(
                RichText::new("粘贴 Cookie（优先于浏览器读取）")
                    .size(FS_BODY)
                    .color(TEXT),
            );
            egui::Frame::new()
                .fill(INPUT_BG)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(CornerRadius::same(R_CONTROL))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut self.settings.cookies_paste)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .frame(false)
                            .hint_text(
                                RichText::new("粘贴 Cookie 字符串（如 SESSDATA=xxx; bili_jct=xxx）或 Netscape cookies.txt 全文")
                                    .color(PLACEHOLDER),
                            )
                            .font(egui::FontId::proportional(FS_BODY)),
                    );
                    if resp.changed() {
                        changed = true;
                    }
                });
            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("当前生效：{}", self.settings.login_mode_text()))
                        .size(FS_BODY)
                        .color(if self.settings.has_login_state() {
                            SUCCESS
                        } else {
                            MUTED
                        }),
                );
                if !self.settings.cookies_paste.is_empty()
                    && theme::small_button(ui, "清除粘贴的 Cookie", true).clicked()
                {
                    self.settings.cookies_paste.clear();
                    changed = true;
                }
            });
            ui.add_space(SP_2);
            ui.separator();
            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                ui.label(RichText::new("启动自检").size(FS_BODY).color(TEXT));
                info_icon(ui, "settings_session", None);
                if self.session.checking {
                    ui.spinner();
                    ui.label(RichText::new("检测中…").size(FS_CAPTION).color(MUTED));
                } else if theme::small_button(ui, "重新检测", true).clicked() {
                    recheck = true;
                }
                if !self.session.checking && self.session.checked_at > 0 {
                    ui.label(
                        RichText::new(format!("上次检测：{}", format_ts(self.session.checked_at)))
                            .size(FS_CAPTION)
                            .color(FAINT),
                    );
                }
            });
            let mut browser_parts: Vec<String> = Vec::new();
            for b in &self.session.browsers {
                let st = if b.running {
                    "运行中"
                } else if b.installed {
                    "未运行"
                } else {
                    "未安装"
                };
                browser_parts.push(format!("{} {}", b.label, st));
            }
            if !browser_parts.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("浏览器：{}", browser_parts.join(" · ")))
                            .size(FS_BODY)
                            .color(MUTED),
                    )
                    .wrap(),
                );
            }
            let acc = &self.session.bilibili;
            let (acc_text, acc_color) = match &acc.login {
                LoginState::Checking => ("哔哩哔哩：检测中…".to_string(), MUTED),
                LoginState::LoggedIn { uname } => {
                    let who = if uname.is_empty() {
                        String::new()
                    } else {
                        format!("（{uname}）")
                    };
                    let vip = acc.vip_label.clone().unwrap_or_else(|| "非大会员".into());
                    (format!("哔哩哔哩：已登录{who} · {vip}"), SUCCESS)
                }
                LoginState::NotLoggedIn => ("哔哩哔哩：未登录（匿名）".to_string(), MUTED),
                LoginState::Unknown(_) => ("哔哩哔哩：无法检测登录态".to_string(), WARN),
            };
            ui.add(
                egui::Label::new(RichText::new(acc_text).size(FS_BODY).color(acc_color)).wrap(),
            );
            let mut extra: Vec<String> = Vec::new();
            if !acc.source.is_empty() {
                extra.push(format!("来源：{}", acc.source));
            }
            if let LoginState::Unknown(reason) = &acc.login {
                extra.push(reason.clone());
            }
            if !acc.detail.is_empty() {
                extra.push(acc.detail.clone());
            }
            if !extra.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(extra.join("；")).size(FS_CAPTION).color(FAINT),
                    )
                    .wrap(),
                );
            }
            ui.add_space(SP_1);
            ui.add(
                egui::Label::new(
                    RichText::new("· 运行中的 Chrome / Edge 开启“允许远程调试”后可自动读取 B 站登录态，操作步骤点击“启动自检”旁的信息图标查看。\n· 凭据只保存在本机 %LOCALAPPDATA%\\AnyVideo\\settings.json，不会上传到任何服务器。")
                        .size(FS_CAPTION)
                        .color(FAINT),
                )
                .wrap(),
            );
                                }
                                // 下载位置
                                1 => {
            ui.label(
                RichText::new("完成的视频默认保存到这个文件夹；文件名格式：标题 [1080P].mp4，重名自动加序号。")
                    .size(FS_BODY)
                    .color(MUTED),
            );
            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.settings.download_dir)
                        .desired_width(520.0)
                        .font(egui::FontId::proportional(FS_BODY)),
                );
                if resp.changed() {
                    changed = true;
                }
                if theme::secondary_button(ui, "选择文件夹", true).clicked() {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        self.settings.download_dir = dir.to_string_lossy().to_string();
                        changed = true;
                    }
                }
                if theme::secondary_button(ui, "打开文件夹", true).clicked() {
                    let _ = std::fs::create_dir_all(&self.settings.download_dir);
                    open_folder(&self.settings.download_dir);
                }
            });
                                }
                                // 各站点登录字段说明
                                2 => {
            ui.add(
                egui::Label::new(
                    RichText::new("“粘贴 Cookie”可以只粘某个站点的字段（如 SESSDATA=值; bili_jct=值），也可以粘贴 Netscape cookies.txt 全文；遇到需要登录或会员的内容时按下面列出的字段粘贴，解析后预览卡也会单独说明当前站点要贴什么。")
                        .size(FS_BODY)
                        .color(MUTED),
                )
                .wrap(),
            );
            ui.add_space(SP_1);
            for hint in session_mod::SITE_TOKEN_HINTS {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "· {}：{}　{}",
                            hint.site_label,
                            hint.fields.join("、"),
                            hint.note
                        ))
                        .size(FS_CAPTION)
                        .color(TEXT),
                    )
                    .wrap(),
                );
            }
                                }
                                // 下载与网络
                                3 => {
            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                ui.label(RichText::new("并发下载数").size(FS_BODY).color(TEXT));
                let mut conc = self.settings.effective_concurrency();
                egui::ComboBox::from_id_salt("conc_combo")
                    .width(90.0)
                    .selected_text(format!("{conc} 个"))
                    .show_ui(ui, |ui| {
                        for n in CONCURRENCY_MIN..=CONCURRENCY_MAX {
                            ui.selectable_value(&mut conc, n, format!("{n} 个"));
                        }
                    });
                if conc != self.settings.concurrency {
                    self.settings.concurrency = conc;
                    changed = true;
                }
                ui.label(
                    RichText::new("同时进行的下载任务数量（1–10，批量下载时生效）")
                        .size(FS_CAPTION)
                        .color(FAINT),
                );
            });
            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                ui.label(RichText::new("代理").size(FS_BODY).color(TEXT));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.settings.proxy)
                        .desired_width(360.0)
                        .hint_text("如 http://127.0.0.1:7890 或 socks5://127.0.0.1:1080")
                        .font(egui::FontId::proportional(FS_BODY)),
                );
                if resp.changed() {
                    changed = true;
                }
                ui.label(RichText::new("留空为直连").size(FS_CAPTION).color(FAINT));
            });
                                }
                                // 下载引擎
                                4 => {
            let tools = self.tools.lock().unwrap().clone();
            let busy = !tools.status.is_empty();
            ui.add(
                egui::Label::new(
                    RichText::new("解析与音视频合并由程序托管的 yt-dlp.exe 与 ffmpeg.exe 完成，无需自行安装；缺失时自动补下载，yt-dlp 可一键更新以适配站点变化。")
                        .size(FS_BODY)
                        .color(MUTED),
                )
                .wrap(),
            );
            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                theme::pill(
                    ui,
                    if tools.yt_dlp.is_some() {
                        "yt-dlp 已就绪"
                    } else {
                        "yt-dlp 缺失"
                    },
                    if tools.yt_dlp.is_some() {
                        SUCCESS
                    } else {
                        DANGER
                    },
                    if tools.yt_dlp.is_some() {
                        SUCCESS_SOFT
                    } else {
                        DANGER_SOFT
                    },
                );
                ui.label(
                    RichText::new(tools.yt_dlp_version.clone().unwrap_or_default())
                        .size(FS_BODY)
                        .color(TEXT),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            tools
                                .yt_dlp
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_default(),
                        )
                        .size(FS_CAPTION)
                        .color(FAINT),
                    )
                    .truncate(),
                );
            });
            ui.add_space(SP_1);
            ui.horizontal(|ui| {
                theme::pill(
                    ui,
                    if tools.ffmpeg.is_some() {
                        "FFmpeg 已就绪"
                    } else {
                        "FFmpeg 缺失"
                    },
                    if tools.ffmpeg.is_some() {
                        SUCCESS
                    } else {
                        DANGER
                    },
                    if tools.ffmpeg.is_some() {
                        SUCCESS_SOFT
                    } else {
                        DANGER_SOFT
                    },
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            tools
                                .ffmpeg
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_default(),
                        )
                        .size(FS_CAPTION)
                        .color(FAINT),
                    )
                    .truncate(),
                );
            });
            if busy {
                ui.add_space(SP_2);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(&tools.status).size(FS_BODY).color(WARN));
                });
            }
            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                if theme::secondary_button(ui, "检查 yt-dlp 更新", !busy).clicked() {
                    update = true;
                }
                if theme::secondary_button(ui, "重新检测引擎", !busy).clicked() {
                    reinit = true;
                }
                if theme::secondary_button(ui, "打开工具目录", true).clicked() {
                    let dir = self.data_dir.join("bin");
                    let _ = std::fs::create_dir_all(&dir);
                    open_folder(&dir.to_string_lossy());
                }
            });
            ui.add_space(SP_2);
            egui::CollapsingHeader::new(
                RichText::new("高级：手动指定引擎路径（留空使用自带 bin 目录）")
                    .size(FS_BODY)
                    .color(MUTED),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("yt-dlp.exe").size(FS_BODY).color(MUTED));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.settings.yt_dlp_path)
                            .desired_width(480.0)
                            .hint_text("例如 D:\\Tools\\yt-dlp.exe")
                            .font(egui::FontId::proportional(FS_BODY)),
                    );
                    if resp.changed() {
                        changed = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("FFmpeg 目录").size(FS_BODY).color(MUTED));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.settings.ffmpeg_dir)
                            .desired_width(480.0)
                            .hint_text("包含 ffmpeg.exe 的目录，例如 D:\\Tools\\ffmpeg\\bin")
                            .font(egui::FontId::proportional(FS_BODY)),
                    );
                    if resp.changed() {
                        changed = true;
                    }
                });
                ui.label(
                    RichText::new("修改后点击上方「重新检测引擎」生效")
                        .size(FS_CAPTION)
                        .color(FAINT),
                );
            });
                                }
                                // 支持的视频网站
                                5 => {
            ui.add(
                egui::Label::new(
                    RichText::new("软件不维护固定白名单，解析能力来自托管引擎 yt-dlp；以下为当前随包引擎内置的常见平台。")
                        .size(FS_CAPTION)
                        .color(FAINT),
                )
                .wrap(),
            );
            ui.add_space(SP_1);
            site_line(ui, "国内", crate::sites::DOMESTIC_SITES);
            site_line(ui, "海外", crate::sites::OVERSEAS_SITES);
            site_line(ui, "通用", crate::sites::GENERIC_SITES);
            ui.add_space(SP_1);
            ui.add(
                egui::Label::new(
                    RichText::new(crate::sites::SUPPORT_NOTE)
                        .size(FS_CAPTION)
                        .color(FAINT),
                )
                .wrap(),
            );
                                }
                                // 软件更新
                                6 => {
            let update_phase = self.update_phase.clone();
            let update_busy = matches!(
                update_phase,
                UpdatePhase::Checking | UpdatePhase::Downloading
            );
            ui.add(
                egui::Label::new(
                    RichText::new("本体更新（Application Update）只替换 AnyVideo.exe，不触碰 bin 引擎、使用说明与下载数据；引擎更新请使用上方「下载引擎」。")
                        .size(FS_BODY)
                        .color(MUTED),
                )
                .wrap(),
            );
            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                if version::IS_RELEASE_BUILD {
                    theme::pill(
                        ui,
                        &format!("当前版本 v{}", version::BUILD_VERSION),
                        ACCENT,
                        ACCENT_SOFT,
                    );
                } else {
                    theme::pill(ui, "开发构建", WARN, WARN_SOFT);
                    ui.label(
                        RichText::new(version::BUILD_VERSION)
                            .size(FS_BODY)
                            .color(TEXT),
                    );
                }
                match &update_phase {
                    UpdatePhase::Idle => {
                        ui.label(RichText::new("尚未检查更新").size(FS_BODY).color(MUTED));
                    }
                    UpdatePhase::Checking => {
                        ui.spinner();
                        ui.label(RichText::new("正在检查更新…").size(FS_BODY).color(WARN));
                    }
                    UpdatePhase::UpToDate => {
                        ui.label(
                            RichText::new("当前已是最新版本")
                                .size(FS_BODY)
                                .color(SUCCESS),
                        );
                    }
                    UpdatePhase::Downloading => {
                        ui.spinner();
                        ui.label(
                            RichText::new("正在后台下载新版本…")
                                .size(FS_BODY)
                                .color(WARN),
                        );
                    }
                    UpdatePhase::Downloaded => {
                        let ver = self.settings.pending_update_version.trim();
                        let text = if ver.is_empty() {
                            "新版本已下载完成，等待重启".to_string()
                        } else {
                            format!("新版本 v{ver} 已下载完成，等待重启")
                        };
                        ui.label(RichText::new(text).size(FS_BODY).color(SUCCESS));
                    }
                    UpdatePhase::Failed(e) => {
                        ui.label(
                            RichText::new(format!("更新失败：{e}"))
                                .size(FS_BODY)
                                .color(DANGER),
                        );
                    }
                }
            });

            if update_phase == UpdatePhase::Downloaded {
                if let Some(err) = &self.update_error {
                    ui.add_space(SP_1);
                    ui.add(
                        egui::Label::new(RichText::new(err).size(FS_BODY).color(DANGER)).wrap(),
                    );
                }
                if let Some(rel) = self.update_release.clone() {
                    if !rel.notes.trim().is_empty() {
                        ui.add_space(SP_2);
                        egui::Frame::new()
                            .fill(INPUT_BG)
                            .stroke(Stroke::new(1.0_f32, BORDER))
                            .corner_radius(8)
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical()
                                    .id_salt("update_notes_scroll")
                                    .max_height(140.0)
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(rel.notes.trim())
                                                    .size(FS_CAPTION)
                                                    .color(MUTED),
                                            )
                                            .wrap(),
                                        );
                                    });
                            });
                    }
                }
                ui.add_space(SP_2);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "立即重启更新", true).clicked() {
                        restart_update = true;
                    }
                });
                ui.add_space(SP_1);
                ui.label(
                    RichText::new("暂不重启可继续使用；关闭后下次启动或满 24 小时会再次提醒。")
                        .size(FS_CAPTION)
                        .color(FAINT),
                );
            } else if update_phase == UpdatePhase::Downloading {
                if let Some(rel) = &self.update_release {
                    let (done, total) = self.update_progress;
                    let frac = total
                        .map(|t| {
                            if t > 0 {
                                (done as f32 / t as f32).clamp(0.0, 1.0)
                            } else {
                                0.0
                            }
                        })
                        .unwrap_or(0.0);
                    let detail = match total {
                        Some(t) => format!(
                            "正在后台下载 v{}：{} / {}",
                            rel.version,
                            human_bytes(done as f64),
                            human_bytes(t as f64)
                        ),
                        None => format!(
                            "正在后台下载 v{}：{}",
                            rel.version,
                            human_bytes(done as f64)
                        ),
                    };
                    ui.add_space(SP_2);
                    ui.label(RichText::new(detail).size(FS_BODY).color(WARN));
                    ui.add_space(SP_1);
                    let frac_anim = theme::anim_value(
                        ctx,
                        egui::Id::new("update_download_progress"),
                        frac,
                        theme::T_CONTENT,
                    );
                    ui.add(
                        egui::ProgressBar::new(frac_anim)
                            .desired_width(420.0)
                            .show_percentage(),
                    );
                    ui.add_space(SP_1);
                    ui.label(
                        RichText::new("限速下载不会影响正常使用，下载完成后会弹窗提醒重启。")
                            .size(FS_CAPTION)
                            .color(FAINT),
                    );
                }
            }

            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                let can_check = !update_busy && update_phase != UpdatePhase::Downloaded;
                if theme::secondary_button(ui, "检查更新", can_check).clicked() {
                    check_update = true;
                }
                ui.label(
                    RichText::new("自动检查并后台下载新版本（每天最多检查一次），下载完成后提醒重启")
                        .size(FS_BODY)
                        .color(MUTED),
                );
            });
                                }
                                // 关于
                                7 => {
            ui.label(
                RichText::new(format!(
                    "AnyVideo {}  ·  基于 Rust + egui  ·  托管引擎 yt-dlp / FFmpeg",
                    version::BUILD_VERSION
                ))
                .size(FS_BODY)
                .color(TEXT),
            );
            ui.add(
                egui::Label::new(
                    RichText::new("本工具仅供个人学习与备份已获授权访问的内容，请遵守各平台服务条款与版权法规，勿用于侵权用途。")
                        .size(FS_BODY)
                        .color(MUTED),
                )
                .wrap(),
            );
            ui.add_space(SP_1);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("数据目录：{}", self.data_dir.display()))
                        .size(FS_CAPTION)
                        .color(FAINT),
                );
                if theme::small_button(ui, "打开数据目录", true).clicked() {
                    open_folder(&self.data_dir.to_string_lossy());
                }
            });
                                }
                                _ => {}
                            }
                        });
                        ui.add_space(SP_4);
                    });
            });
        });

        if changed {
            self.persist_settings();
            // 登录态相关配置改动后延迟重检，避免输入 Cookie 时每个字符都触发
            self.session_dirty_at = Some(Instant::now());
        }
        if reinit {
            self.spawn_init_tools(ctx);
        }
        if update {
            self.spawn_update_ytdlp(ctx);
        }
        if check_update {
            self.spawn_update_check(ctx, false);
        }
        if restart_update {
            self.request_update_restart();
        }
        if recheck {
            self.spawn_session_check(ctx);
        }
    }

    // ====================== Toast ======================

    fn show_toasts(&mut self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        // Toast 浮在底部任务面板上方，避免遮挡
        let bottom_inset = if self.task_panel_h > 0.5 {
            self.task_panel_h + 12.0
        } else {
            18.0
        };
        egui::Area::new(egui::Id::new("anyvideo_toasts"))
            .order(egui::Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, [-20.0, -bottom_inset])
            .interactable(false)
            .show(ctx, |ui| {
                ui.with_layout(Layout::top_down(Align::RIGHT), |ui| {
                    for t in &self.toasts {
                        let (fg, bg, border) = match t.kind {
                            NoticeKind::Info => (
                                Color32::from_rgb(0xA8, 0xC8, 0xFF),
                                Color32::from_rgb(0x1C, 0x23, 0x33),
                                theme::rgba(146, 170, 222, 41),
                            ),
                            NoticeKind::Success => (SUCCESS_TEXT, SUCCESS_SOFT, SUCCESS_BORDER),
                            NoticeKind::Error => {
                                (Color32::from_rgb(0xFF, 0x9B, 0x9B), DANGER_SOFT, DANGER)
                            }
                        };
                        // 进出淡入淡出（ease-out）；系统关闭动画时保持常亮
                        let age = t.created.elapsed().as_secs_f32();
                        let alpha = if theme::motion_enabled() {
                            let ease = |x: f32| {
                                let x = x.clamp(0.0, 1.0);
                                1.0 - (1.0 - x).powi(3)
                            };
                            ease(age / theme::T_TOAST)
                                * ease((theme::TOAST_LIFETIME - age) / theme::T_TOAST)
                        } else {
                            1.0
                        };
                        ui.scope(|ui| {
                            ui.multiply_opacity(alpha);
                            egui::Frame::new()
                                .fill(bg)
                                .stroke(Stroke::new(1.0_f32, border))
                                .corner_radius(CornerRadius::same(R_CONTROL))
                                .inner_margin(Margin::symmetric(12, 9))
                                .show(ui, |ui| {
                                    ui.set_max_width(460.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&t.text).size(FS_SMALL).color(fg),
                                        )
                                        .wrap(),
                                    );
                                });
                        });
                        ui.add_space(SP_2);
                    }
                });
            });
    }

    /// 下载完成后的重启提醒弹窗；有进行中的下载任务时点击立即重启先二次确认
    fn show_update_restart_dialog(&mut self, ctx: &egui::Context) {
        enum DialogAction {
            None,
            Restart,
            Snooze,
            CancelConfirm,
        }
        let version_text = if self.settings.pending_update_version.trim().is_empty() {
            self.update_release
                .as_ref()
                .map(|r| r.version.clone())
                .unwrap_or_default()
        } else {
            self.settings.pending_update_version.clone()
        };
        let active = self.store.lock().map(|s| s.active_count()).unwrap_or(0);
        let confirm = self.update_restart_confirm && active > 0;
        let mut action = DialogAction::None;

        let frame = egui::Frame::new()
            .fill(theme::CARD)
            .stroke(Stroke::new(1.0_f32, theme::CARD_BORDER))
            .corner_radius(CornerRadius::same(R_CARD))
            .inner_margin(Margin::same(22));
        egui::Modal::new(egui::Id::new("update_restart_modal"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(430.0);
                ui.label(
                    RichText::new("新版本已下载完成")
                        .font(bold(FS_TITLE))
                        .color(Color32::WHITE),
                );
                ui.add_space(SP_2);
                let body = if version_text.is_empty() {
                    "新版本已在后台下载完成，重启后将自动替换并生效。".to_string()
                } else {
                    format!("新版本 v{version_text} 已在后台下载完成，重启后将自动替换并生效。")
                };
                ui.add(egui::Label::new(RichText::new(body).size(FS_BODY).color(SUBTEXT)).wrap());
                if confirm {
                    ui.add_space(SP_2);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "当前还有 {active} 个下载任务未完成，立即重启会中断这些任务。"
                            ))
                            .size(FS_BODY)
                            .color(WARN_TEXT),
                        )
                        .wrap(),
                    );
                }
                if let Some(err) = &self.update_error {
                    ui.add_space(SP_2);
                    ui.add(
                        egui::Label::new(RichText::new(err).size(FS_BODY).color(DANGER)).wrap(),
                    );
                }
                ui.add_space(SP_4);
                ui.horizontal(|ui| {
                    if confirm {
                        if theme::primary_button(ui, "仍然重启", true).clicked() {
                            action = DialogAction::Restart;
                        }
                        if theme::secondary_button(ui, "取消", true).clicked() {
                            action = DialogAction::CancelConfirm;
                        }
                    } else {
                        if theme::primary_button(ui, "立即重启更新", true).clicked() {
                            action = DialogAction::Restart;
                        }
                        if theme::secondary_button(ui, "稍后提醒", true).clicked() {
                            action = DialogAction::Snooze;
                        }
                    }
                });
            });

        match action {
            DialogAction::None => {}
            DialogAction::Restart => {
                if confirm {
                    // 二次确认通过，直接重启
                    self.perform_update_restart();
                } else {
                    self.request_update_restart();
                }
            }
            DialogAction::Snooze => self.snooze_update_reminder(),
            DialogAction::CancelConfirm => self.update_restart_confirm = false,
        }
    }
}

impl eframe::App for AnyVideoApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);
        if self.auto_update_enabled {
            // 运行期间定时检查：程序连续开着跨天也能触发每日检查
            self.maybe_auto_check_update(ctx);
            // 下载完成后弹窗提醒重启；点“稍后提醒”后满 24 小时或下次启动再提醒
            if self.update_phase == UpdatePhase::Downloaded
                && !self.update_dialog_open
                && now_ts() >= self.update_snooze_until
            {
                self.update_dialog_open = true;
                self.update_restart_confirm = false;
            }
        }
        // 1. URL 输入框出现 B 站链接且未粘贴 Cookie 时，防抖后遍历本机浏览器探测可用登录态
        let (urls_now, _) = split_url_lines(&self.url_input);
        let bili_url = urls_now
            .iter()
            .find(|u| session_mod::is_bilibili_url(u))
            .cloned()
            .unwrap_or_default();
        if bili_url != self.url_probe_key {
            self.url_probe_key = bili_url;
            if !self.url_probe_key.is_empty() && self.settings.cookies_paste.trim().is_empty() {
                self.url_probe_dirty_at = Some(Instant::now());
            } else {
                self.url_probe_dirty_at = None;
                if self.url_probe_key.is_empty() {
                    self.auto_login = None;
                    self.auto_probe = None;
                }
            }
        }
        if let Some(t) = self.url_probe_dirty_at {
            if t.elapsed() >= Duration::from_millis(450) {
                self.url_probe_dirty_at = None;
                self.spawn_browser_probe(ctx);
            } else {
                ctx.request_repaint_after(Duration::from_millis(150));
            }
        }
        if let Some(t) = self.session_dirty_at {
            if t.elapsed() >= Duration::from_millis(900) {
                self.session_dirty_at = None;
                self.spawn_session_check(ctx);
                if !self.url_probe_key.is_empty() && self.settings.cookies_paste.trim().is_empty() {
                    self.spawn_browser_probe(ctx);
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        self.pump_queue(ctx);
        self.toasts
            .retain(|t| t.created.elapsed().as_secs_f32() < theme::TOAST_LIFETIME);

        // 先画窗口极光背景（面板帧保持透明，背景透出到全部区域）
        if let Some(bg) = &self.bg_tex {
            theme::paint_window_background(ctx, bg);
        }

        // 任务面板高度（供 Toast 避让与吸底留白计算）；非下载页清零
        if self.page != Page::Download {
            self.task_panel_h = 0.0;
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin {
                left: 28,
                right: 28,
                top: 0,
                bottom: 0,
            }))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                self.top_bar(ui);
                ui.add_space(20.0);
                match self.page {
                    Page::Download => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                // 页面切换淡入（160ms ease-out；减少动效时即时显示）
                                let t = theme::anim_bool(
                                    ctx,
                                    egui::Id::new("page_fade_download"),
                                    true,
                                    theme::T_PAGE,
                                );
                                ui.scope(|ui| {
                                    ui.multiply_opacity(t);
                                    self.download_page(ui, ctx);
                                });
                                ui.add_space(15.0);
                            });
                    }
                    Page::Settings => {
                        let t = theme::anim_bool(
                            ctx,
                            egui::Id::new("page_fade_settings"),
                            true,
                            theme::T_PAGE,
                        );
                        ui.scope(|ui| {
                            ui.multiply_opacity(t);
                            self.settings_page(ui, ctx);
                        });
                    }
                }
            });

        self.show_toasts(ctx);
        if !self.toasts.is_empty() {
            // Toast 进出淡入淡出期间按帧刷新；其余时间低频刷新以清理过期 Toast
            let animating = theme::motion_enabled()
                && self.toasts.iter().any(|t| {
                    let age = t.created.elapsed().as_secs_f32();
                    age < theme::T_TOAST || age > theme::TOAST_LIFETIME - theme::T_TOAST
                });
            ctx.request_repaint_after(Duration::from_millis(if animating { 16 } else { 200 }));
        }
        if self.auto_update_enabled
            && self.update_dialog_open
            && self.update_phase == UpdatePhase::Downloaded
        {
            self.show_update_restart_dialog(ctx);
        }
        // 低频唤醒主循环，保证跨天自动检查与“稍后提醒”到点重弹
        ctx.request_repaint_after(Duration::from_secs(60));
        #[cfg(debug_assertions)]
        self.snapshot_tick(ctx);
    }
}

// ====================== 辅助函数 ======================

/// 浏览器远程调试开关地址（ⓘ 点击弹出面板中可一键复制）
const CHROME_DEBUG_URL: &str = "chrome://inspect/#remote-debugging";
const EDGE_DEBUG_URL: &str = "edge://inspect/#remote-debugging";

/// 设置页左侧分类导航宽度与分类名称（顺序即右侧展示顺序，默认选中第 0 项“登录态”）
const SETTINGS_NAV_W: f32 = 200.0;
const SETTINGS_CATS: [&str; 8] = [
    "登录态",
    "下载位置",
    "各站点登录字段说明",
    "下载与网络",
    "下载引擎",
    "支持的视频网站",
    "软件更新",
    "关于",
];
/// 设置页右侧内容卡片标题（与左侧分类一一对应）
const SETTINGS_TITLES: [&str; 8] = [
    "登录态（解锁更高画质）",
    "下载位置",
    "各站点登录字段说明",
    "下载与网络",
    "下载引擎（yt-dlp + FFmpeg）",
    "支持的视频网站",
    "软件更新",
    "关于",
];

/// ⓘ 信息图标：点击后在图标下方弹出“获取 B 站登录态的操作步骤”面板（再次点击图标、点击面板外或按 Esc 关闭）；
/// 面板内 Chrome / Edge 的配置地址后带复制小图标，点击即可复制。extra 为可选附加行（如当前浏览器探测结果）。
fn info_icon(ui: &mut Ui, owner: &str, extra: Option<&str>) {
    let owner_key = egui::Id::new("info_icon_open_owner");
    let is_open = |ui: &Ui| -> bool {
        ui.memory(|m| m.data.get_temp::<String>(owner_key).unwrap_or_default()) == owner
    };
    let was_open = is_open(ui);
    // 15px 线性信息图标配 24×24 的点击热区，便于鼠标点中
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
    let col = if was_open || resp.hovered() {
        ACCENT
    } else {
        Color32::from_rgb(0x7C, 0x8C, 0xAA)
    };
    if ui.is_rect_visible(rect) {
        let ir = Rect::from_center_size(rect.center(), egui::vec2(15.0, 15.0));
        icons::paint(ui.painter(), ir, Icon::Info, col);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        let next = if was_open { String::new() } else { owner.to_string() };
        ui.memory_mut(|m| m.data.insert_temp(owner_key, next));
    }
    if !is_open(ui) {
        return;
    }

    // 弹出面板：贴在图标下方；靠右会超出窗口时自动左移
    let popup_w = 440.0;
    let screen = ui.ctx().screen_rect();
    let mut pos = rect.left_bottom() + egui::vec2(0.0, 8.0);
    if pos.x + popup_w + 14.0 > screen.right() {
        pos.x = (screen.right() - popup_w - 14.0).max(8.0);
    }
    let area = egui::Area::new(egui::Id::new("info_icon_popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .constrain_to(screen.shrink(6.0))
        .show(ui.ctx(), |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            egui::Frame::new()
                .fill(CARD)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(CornerRadius::same(R_CARD))
                .inner_margin(Margin::same(16))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 4],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(140),
                })
                .show(ui, |ui| {
                    ui.set_width(popup_w);
                    ui.label(
                        RichText::new("获取 B 站登录态的操作步骤")
                            .font(bold(FS_BODY))
                            .color(Color32::WHITE),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new("1. 在浏览器地址栏打开以下地址，勾选“Allow remote debugging for this browser instance”（立即生效，重启后保留）：")
                                .size(FS_BODY)
                                .color(TEXT),
                        )
                        .wrap(),
                    );
                    debug_url_row(ui, "Chrome", CHROME_DEBUG_URL);
                    debug_url_row(ui, "Edge", EDGE_DEBUG_URL);
                    ui.add(
                        egui::Label::new(
                            RichText::new("2. 回到 AnyVideo 重新粘贴 B 站链接；浏览器弹出“允许远程调试”提示时点“允许”。")
                                .size(FS_BODY)
                                .color(TEXT),
                        )
                        .wrap(),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new("备选：设置 → 登录态 → 粘贴 Cookie，粘贴 F12 → 应用 → Cookie 中的 SESSDATA=值; bili_jct=值；或关闭浏览器后点“重新检测”。")
                                .size(FS_CAPTION)
                                .color(MUTED),
                        )
                        .wrap(),
                    );
                    if let Some(line) = extra {
                        ui.add(
                            egui::Label::new(RichText::new(line).size(FS_CAPTION).color(FAINT)).wrap(),
                        );
                    }
                });
        });

    // 点击面板与图标以外的区域、或按 Esc 关闭
    let (any_click, pointer, esc) = ui.ctx().input(|i| {
        (
            i.pointer.any_click(),
            i.pointer.interact_pos(),
            i.key_pressed(egui::Key::Escape),
        )
    });
    let in_popup = pointer.map_or(false, |p| area.response.rect.contains(p));
    let in_icon = pointer.map_or(false, |p| rect.contains(p));
    if esc || (any_click && !in_popup && !in_icon) {
        ui.memory_mut(|m| m.data.insert_temp(owner_key, String::new()));
    }
}

/// 弹出面板里的一行：浏览器名 + 配置地址 + 复制小图标（点击复制，随后显示“已复制”）
fn debug_url_row(ui: &mut Ui, label: &str, url: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(FS_CAPTION).color(MUTED));
        egui::Frame::new()
            .fill(INPUT_BG)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(CornerRadius::same(R_CONTROL))
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.label(RichText::new(url).size(FS_CAPTION).color(TEXT).monospace());
            });
        let copy_key = egui::Id::new("info_popup_copied_url");
        if copy_icon_button(ui).clicked() {
            ui.ctx().copy_text(url.to_string());
            ui.memory_mut(|m| {
                m.data.insert_temp(
                    copy_key,
                    (url.to_string(), std::time::Instant::now()),
                )
            });
        }
        let copied = ui.memory(|m| m.data.get_temp::<(String, std::time::Instant)>(copy_key));
        if let Some((u, t)) = copied {
            if u == url && t.elapsed().as_secs_f32() < 1.6 {
                ui.label(RichText::new("已复制").size(FS_CAPTION).color(SUCCESS));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
    });
}

/// 复制小图标按钮（两张重叠的文档），悬停提示“复制”
fn copy_icon_button(ui: &mut Ui) -> egui::Response {
    let size = 18.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let col = if resp.hovered() { ACCENT } else { MUTED };
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let back =
            egui::Rect::from_min_size(rect.min + egui::vec2(7.0, 2.0), egui::vec2(8.0, 10.5));
        let front =
            egui::Rect::from_min_size(rect.min + egui::vec2(3.0, 5.0), egui::vec2(8.0, 10.5));
        painter.rect_stroke(
            back,
            CornerRadius::same(2),
            Stroke::new(1.1_f32, col),
            egui::StrokeKind::Inside,
        );
        painter.rect_filled(front, CornerRadius::same(2), CARD);
        painter.rect_stroke(
            front,
            CornerRadius::same(2),
            Stroke::new(1.1_f32, col),
            egui::StrokeKind::Inside,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(RichText::new("复制").size(FS_CAPTION).color(TEXT))
}

/// 圆弧采样点（角度制，起点到终点按 steps 段均匀取点），用于自绘图标
fn arc_points(
    center: egui::Pos2,
    rx: f32,
    ry: f32,
    start_deg: f32,
    end_deg: f32,
    steps: usize,
) -> Vec<egui::Pos2> {
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let a = (start_deg + (end_deg - start_deg) * t).to_radians();
            egui::pos2(center.x + rx * a.cos(), center.y + ry * a.sin())
        })
        .collect()
}

/// 设置页左侧分类导航：条目常驻可见，选中项带蓝色软底与左侧竖条，点击即切换右侧内容
fn settings_nav(ui: &mut Ui, selected: &mut usize) {
    for (i, label) in SETTINGS_CATS.iter().enumerate() {
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::hover());
        let resp = ui.interact(
            rect,
            ui.make_persistent_id(("settings_nav", i)),
            egui::Sense::click(),
        );
        let is_sel = i == *selected;
        let hover = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), theme::T_MICRO);
        let sel = theme::anim_bool(ui.ctx(), resp.id.with("s"), is_sel, theme::T_PAGE);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // 选中软底（ACCENT_SOFT）与悬停底色（HOVER）按过渡系数混合
        let fill = theme::lerp_color(
            theme::lerp_color(Color32::TRANSPARENT, HOVER, hover * (1.0 - sel)),
            ACCENT_SOFT,
            sel,
        );
        if fill.a() > 0 {
            ui.painter().rect_filled(
                rect.shrink2(egui::vec2(0.0, 2.0)),
                CornerRadius::same(R_CONTROL),
                fill,
            );
        }
        if sel > 0.01 {
            let bar = egui::Rect::from_min_size(
                egui::pos2(rect.left() + 2.0, rect.center().y - 10.0),
                egui::vec2(3.0, 20.0),
            );
            ui.painter().rect_filled(
                bar,
                CornerRadius::same(2),
                theme::lerp_color(Color32::TRANSPARENT, ACCENT, sel),
            );
        }
        let color = theme::lerp_color(
            theme::lerp_color(MUTED, TEXT, hover * (1.0 - sel)),
            Color32::WHITE,
            sel,
        );
        let icon_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 16.0, rect.center().y - 8.0),
            egui::vec2(16.0, 16.0),
        );
        settings_nav_icon(ui.painter(), icon_rect, i, color);
        let font = if is_sel {
            bold(FS_BODY)
        } else {
            egui::FontId::proportional(FS_BODY)
        };
        ui.painter().text(
            egui::pos2(rect.left() + 42.0, rect.center().y),
            Align2::LEFT_CENTER,
            *label,
            font,
            color,
        );
        if resp.clicked() && !is_sel {
            *selected = i;
        }
    }
}

/// 设置分类左侧的线性小图标（16×16 画布，用线段与圆弧自绘，避免依赖字体图标）
fn settings_nav_icon(p: &egui::Painter, r: egui::Rect, idx: usize, color: Color32) {
    let s = Stroke::new(1.4_f32, color);
    let c = r.center();
    match idx {
        0 => {
            // 人像：头 + 肩
            p.circle_stroke(egui::pos2(c.x, r.top() + 5.2), 2.6, s);
            p.add(egui::Shape::line(
                arc_points(
                    egui::pos2(c.x, r.bottom() - 0.5),
                    5.0,
                    4.4,
                    200.0,
                    340.0,
                    12,
                ),
                s,
            ));
        }
        1 => {
            // 文件夹
            p.add(egui::Shape::line(
                vec![
                    egui::pos2(r.left() + 1.5, r.top() + 4.2),
                    egui::pos2(r.left() + 6.0, r.top() + 4.2),
                    egui::pos2(r.left() + 7.6, r.top() + 6.0),
                    egui::pos2(r.right() - 1.5, r.top() + 6.0),
                    egui::pos2(r.right() - 1.5, r.bottom() - 2.6),
                    egui::pos2(r.left() + 1.5, r.bottom() - 2.6),
                    egui::pos2(r.left() + 1.5, r.top() + 4.2),
                ],
                s,
            ));
        }
        2 => {
            // 列表：外框 + 三条横线
            p.rect_stroke(
                egui::Rect::from_min_max(
                    egui::pos2(r.left() + 2.0, r.top() + 2.4),
                    egui::pos2(r.right() - 2.0, r.bottom() - 2.4),
                ),
                CornerRadius::same(2),
                s,
                egui::StrokeKind::Inside,
            );
            for y in [6.2_f32, 8.6, 11.0] {
                p.line_segment(
                    [
                        egui::pos2(r.left() + 5.0, r.top() + y),
                        egui::pos2(r.right() - 5.0, r.top() + y),
                    ],
                    s,
                );
            }
        }
        3 => {
            // 下载：向下箭头 + 底座
            p.line_segment(
                [
                    egui::pos2(c.x, r.top() + 2.0),
                    egui::pos2(c.x, r.top() + 9.4),
                ],
                s,
            );
            p.add(egui::Shape::line(
                vec![
                    egui::pos2(c.x - 3.4, r.top() + 6.4),
                    egui::pos2(c.x, r.top() + 9.8),
                    egui::pos2(c.x + 3.4, r.top() + 6.4),
                ],
                s,
            ));
            p.line_segment(
                [
                    egui::pos2(r.left() + 3.0, r.bottom() - 2.4),
                    egui::pos2(r.right() - 3.0, r.bottom() - 2.4),
                ],
                s,
            );
        }
        4 => {
            // 引擎：圆 + 辐条
            p.circle_stroke(c, 3.2, s);
            for k in 0..6 {
                let a = k as f32 * std::f32::consts::FRAC_PI_3;
                p.line_segment(
                    [
                        egui::pos2(c.x + a.cos() * 4.6, c.y + a.sin() * 4.6),
                        egui::pos2(c.x + a.cos() * 6.4, c.y + a.sin() * 6.4),
                    ],
                    s,
                );
            }
        }
        5 => {
            // 网站：地球（外圆 + 经线 + 赤道）
            p.circle_stroke(c, 6.0, s);
            p.add(egui::Shape::line(
                arc_points(c, 2.6, 6.0, 0.0, 360.0, 28),
                s,
            ));
            p.line_segment(
                [egui::pos2(c.x - 6.0, c.y), egui::pos2(c.x + 6.0, c.y)],
                s,
            );
        }
        6 => {
            // 软件更新：开口圆环 + 箭头
            p.add(egui::Shape::line(
                arc_points(c, 5.4, 5.4, -60.0, 240.0, 22),
                s,
            ));
            let a = 240.0_f32.to_radians();
            let tip = egui::pos2(c.x + 5.4 * a.cos(), c.y + 5.4 * a.sin());
            let tangent = egui::vec2(-a.sin(), a.cos());
            let normal = egui::vec2(a.cos(), a.sin());
            let back = tip - tangent * 3.4;
            p.add(egui::Shape::line(
                vec![back + normal * 2.2, tip, back - normal * 2.2],
                s,
            ));
        }
        _ => {
            // 关于：圆圈 + i
            p.circle_stroke(c, 6.0, s);
            p.circle_filled(egui::pos2(c.x, c.y - 3.0), 0.9, color);
            p.line_segment(
                [egui::pos2(c.x, c.y - 0.6), egui::pos2(c.x, c.y + 3.4)],
                s,
            );
        }
    }
}

/// 任务面板右侧的展开 / 收起控件：文字 + 尖角箭头（展开时朝下，收起时朝上）
fn header_toggle(ui: &mut Ui, open: bool) -> egui::Response {
    let text = if open { "收起" } else { "展开" };
    let probe = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(FS_CAPTION),
        MUTED,
    );
    let w = probe.size().x + 4.0 + 12.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 24.0), egui::Sense::click());
    let hover = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), theme::T_MICRO);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let color = theme::lerp_color(Color32::from_rgb(0x7F, 0x8E, 0xAA), TEXT, hover);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), egui::FontId::proportional(FS_CAPTION), color);
    ui.painter().galley(
        egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    // 收起（展开态）箭头朝下；展开（收起态）箭头朝上
    let cx = rect.right() - 5.0;
    let cy = rect.center().y;
    let pts = if open {
        vec![
            egui::pos2(cx - 4.0, cy - 2.0),
            egui::pos2(cx, cy + 2.0),
            egui::pos2(cx + 4.0, cy - 2.0),
        ]
    } else {
        vec![
            egui::pos2(cx - 4.0, cy + 2.0),
            egui::pos2(cx, cy - 2.0),
            egui::pos2(cx + 4.0, cy + 2.0),
        ]
    };
    ui.painter()
        .add(egui::Shape::line(pts, Stroke::new(1.6_f32, color)));
    resp
}

/// 预览卡内的黄色提示条（琥珀玻璃底 + 警示图标 + 加粗前缀）
fn warning_banner(ui: &mut Ui, text: &str) {
    notice_box(ui, |ui| {
        ui.add(egui::Label::new(notice_job(text)).wrap());
    });
}

/// 任务行缩略图：64×36 圆角封面（cover 居中裁切），无图时显示渐变占位 + 播放图标
fn paint_task_thumb(ui: &mut Ui, rect: Rect, tex: Option<&egui::TextureHandle>) {
    let painter = ui.painter();
    painter.add(theme::shadow_shape(
        rect,
        8.0,
        [0, 5],
        12,
        0,
        theme::rgba(0, 0, 0, 140),
    ));
    painter.rect_filled(rect, CornerRadius::same(8), CARD_2);
    if let Some(tex) = tex {
        let src = tex.size_vec2();
        if src.x > 0.0 && src.y > 0.0 {
            let scale = (rect.width() / src.x).max(rect.height() / src.y);
            let crop = egui::vec2(
                rect.width() / scale / src.x,
                rect.height() / scale / src.y,
            );
            let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), crop);
            egui::Image::new(egui::load::SizedTexture::new(tex.id(), rect.size()))
                .uv(uv)
                .corner_radius(CornerRadius::same(8))
                .paint_at(ui, rect);
        }
    } else {
        let (ir, _) = (Rect::from_center_size(rect.center(), egui::vec2(14.0, 14.0)), ());
        icons::paint(ui.painter(), ir, Icon::Play, Color32::from_rgb(0x5C, 0x6C, 0x88));
    }
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, theme::rgba(255, 255, 255, 31)),
        egui::StrokeKind::Inside,
    );
}

/// 任务行规格标签（高 20、圆角 6、10.5 号加粗）
fn draw_spec_chip(ui: &mut Ui, text: &str) {
    let fg = Color32::from_rgb(0x9D, 0xB9, 0xE8);
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), semibold(FS_MICRO), fg);
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(g.size().x + 14.0, 20.0),
        egui::Sense::hover(),
    );
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        theme::rgba(255, 255, 255, 15),
        Stroke::new(1.0_f32, theme::rgba(255, 255, 255, 19)),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 7.0, rect.center().y - g.size().y / 2.0),
        g,
        fg,
    );
}

/// 已完成徽标（高 20、胶囊、11px 勾号 + 10.5 号薄荷字）
fn draw_done_chip(ui: &mut Ui, text: &str) {
    let fg = Color32::from_rgb(0x74, 0xE3, 0xBD);
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), semibold(FS_MICRO), fg);
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(g.size().x + 11.0 + 4.0 + 16.0, 20.0),
        egui::Sense::hover(),
    );
    ui.painter().rect(
        rect,
        CornerRadius::same(255),
        SUCCESS_SOFT,
        Stroke::new(1.0_f32, SUCCESS_BORDER),
        egui::StrokeKind::Inside,
    );
    let ir = Rect::from_min_size(
        egui::pos2(rect.left() + 8.0, rect.center().y - 5.5),
        egui::vec2(11.0, 11.0),
    );
    icons::paint(ui.painter(), ir, Icon::Check, fg);
    ui.painter().galley(
        egui::pos2(rect.left() + 8.0 + 11.0 + 4.0, rect.center().y - g.size().y / 2.0),
        g,
        fg,
    );
}

/// 任务行统计行：多段文字以 “ · ” 分隔，超宽单行省略
fn stats_line(ui: &mut Ui, parts: &[(String, Color32, bool)], max_w: f32) {
    if parts.is_empty() {
        return;
    }
    let mut job = egui::text::LayoutJob::default();
    for (i, (text, color, strong)) in parts.iter().enumerate() {
        if i > 0 {
            job.append(
                " · ",
                0.0,
                egui::TextFormat {
                    font_id: egui::FontId::proportional(FS_TINY),
                    color: Color32::from_rgb(0x4E, 0x5B, 0x76),
                    ..Default::default()
                },
            );
        }
        let font = if *strong {
            semibold(FS_TINY)
        } else {
            egui::FontId::proportional(FS_TINY)
        };
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: font,
                color: *color,
                ..Default::default()
            },
        );
    }
    job.wrap.max_width = max_w;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    ui.add(egui::Label::new(job));
}

/// 已完成徽标文案：分离流任务带“已合并为 MP4”，单文件任务只写“已完成”
fn done_chip_text(t: &Task) -> Option<String> {
    if t.status != TaskStatus::Done {
        return None;
    }
    Some(if t.is_progressive {
        "已完成".to_string()
    } else {
        "已完成 · 已合并为 MP4".to_string()
    })
}

/// 已完成任务的保存位置（取文件路径最后两级）
fn task_location_text(t: &Task) -> String {
    if let Some(fp) = t.file_path.as_ref().filter(|p| !p.is_empty()) {
        let p = Path::new(fp);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let dir = p
            .parent()
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if !dir.is_empty() && !name.is_empty() {
            return format!("{dir}\\{name}");
        }
        if !name.is_empty() {
            return name;
        }
    }
    if !t.out_base.is_empty() {
        let dir = Path::new(&t.out_dir)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if !dir.is_empty() {
            return format!("{dir}\\{}", t.out_base);
        }
        return t.out_base.clone();
    }
    String::new()
}

/// 任务行右侧按钮组的总宽（与实际绘制同口径，供主体列预留宽度）
fn task_buttons_width(ui: &Ui, t: &Task) -> f32 {
    let text_w = |text: &str, icon: bool| -> f32 {
        let g = ui
            .painter()
            .layout_no_wrap(text.to_owned(), egui::FontId::proportional(FS_TINY), TEXT);
        let icon_w = if icon { 12.5 + 5.0 } else { 0.0 };
        20.0 + icon_w + g.size().x
    };
    let gap = 6.0_f32;
    let icon = 32.0_f32;
    match t.status {
        TaskStatus::Done => text_w("打开文件", true) + gap + text_w("打开文件夹", true) + gap + icon,
        TaskStatus::Failed | TaskStatus::Canceled => text_w("重试", false) + gap + icon,
        _ => icon,
    }
}

/// 任务面板中的单行任务：缩略图 + 标题/规格/进度 + 右侧操作按钮
fn task_row(
    ui: &mut Ui,
    t: &Task,
    ctx: &egui::Context,
    actions: &mut Vec<TaskAction>,
    thumbs: &HashMap<String, egui::TextureHandle>,
) {
    let is_active = matches!(t.status, TaskStatus::Running | TaskStatus::Merging);
    let title = if t.title.is_empty() {
        t.url.clone()
    } else {
        t.title.clone()
    };
    let spec = if t.spec_chip.is_empty() {
        match t.height {
            Some(h) => format!("{h}P"),
            None => t.variant_label.clone(),
        }
    } else {
        t.spec_chip.clone()
    };
    let mut tip = t.variant_label.clone();
    if !t.site.is_empty() {
        tip.push_str(&format!("  ·  {}", t.site));
    }
    if !t.uploader.is_empty() {
        tip.push_str(&format!("  ·  {}", t.uploader));
    }
    let done_text = done_chip_text(t);
    let file_exists = t
        .file_path
        .as_ref()
        .map(|p| Path::new(p).is_file())
        .unwrap_or(false);

    let bg_idx = ui.painter().add(egui::Shape::Noop);
    let frame = egui::Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(R_SUBCARD))
        .inner_margin(Margin {
            left: 13,
            right: 13,
            top: if is_active { 13 } else { 12 },
            bottom: if is_active { 13 } else { 12 },
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 13.0;
                let (thumb_rect, _) =
                    ui.allocate_exact_size(egui::vec2(64.0, 36.0), egui::Sense::hover());
                let tex = t
                    .thumb_url
                    .as_deref()
                    .and_then(|u| thumbs.get(u));
                paint_task_thumb(ui, thumb_rect, tex);

                let btn_w = task_buttons_width(ui, t);
                let main_w = (ui.available_width() - btn_w - 13.0).max(140.0);
                // 预估主体列高度（请求略大于实际即可按内容收缩；避免 0 高度在水平居中布局里被下移）
                let main_h = match t.status {
                    TaskStatus::Running | TaskStatus::Merging => 58.0,
                    TaskStatus::Done => 44.0,
                    _ => 45.0,
                };
                ui.allocate_ui_with_layout(
                    egui::vec2(main_w, main_h),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        ui.set_width(main_w);
                        // 第一行：任务名 + 规格标签 + 完成徽标 + 右对齐百分比
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let percent_txt = if is_active {
                                format!("{:.0}%", t.progress.clamp(0.0, 1.0) * 100.0)
                            } else {
                                String::new()
                            };
                            let percent_w = if is_active { 42.0 } else { 0.0 };
                            let spec_item_w = if spec.is_empty() {
                                0.0
                            } else {
                                let g = ui.painter().layout_no_wrap(
                                    spec.clone(),
                                    semibold(FS_MICRO),
                                    Color32::WHITE,
                                );
                                g.size().x + 14.0
                            };
                            let done_item_w = done_text
                                .as_ref()
                                .map(|dt| {
                                    let g = ui.painter().layout_no_wrap(
                                        dt.clone(),
                                        semibold(FS_MICRO),
                                        Color32::WHITE,
                                    );
                                    g.size().x + 11.0 + 4.0 + 16.0
                                })
                                .unwrap_or(0.0);
                            let mut gaps = 0.0_f32;
                            if percent_w > 0.0 {
                                gaps += 8.0;
                            }
                            if spec_item_w > 0.0 {
                                gaps += 8.0;
                            }
                            if done_item_w > 0.0 {
                                gaps += 8.0;
                            }
                            let name_w =
                                (main_w - percent_w - spec_item_w - done_item_w - gaps).max(60.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(name_w, 20.0),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.set_max_width(name_w);
                                    let resp = ui.add(
                                        egui::Label::new(
                                            RichText::new(&title)
                                                .font(semibold(FS_BODY))
                                                .color(Color32::from_rgb(0xE9, 0xEF, 0xFA)),
                                        )
                                        .truncate(),
                                    );
                                    if !tip.is_empty() {
                                        resp.on_hover_text(
                                            RichText::new(&tip).size(FS_CAPTION).color(TEXT),
                                        );
                                    }
                                },
                            );
                            if !spec.is_empty() {
                                draw_spec_chip(ui, &spec);
                            }
                            if let Some(dt) = &done_text {
                                draw_done_chip(ui, dt);
                            }
                            if is_active {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(percent_txt)
                                            .font(bold(FS_HEADING))
                                            .color(Color32::from_rgb(0x9B, 0xDD, 0xFF)),
                                    );
                                });
                            }
                        });

                        // 进度条（仅进行中 / 合并中）
                        if is_active {
                            ui.add_space(7.0);
                            let frac = t.progress.clamp(0.0, 1.0);
                            let frac_anim = theme::anim_value(
                                ctx,
                                egui::Id::new(("task_progress", t.id)),
                                frac,
                                theme::T_CONTENT,
                            );
                            let (bar_rect, _) = ui.allocate_exact_size(
                                egui::vec2(main_w, 6.0),
                                egui::Sense::hover(),
                            );
                            let p = ui.painter();
                            p.rect_filled(bar_rect, CornerRadius::same(3), theme::rgba(255, 255, 255, 19));
                            if frac_anim > 0.001 {
                                let fill_w = (bar_rect.width() * frac_anim)
                                    .max(6.0)
                                    .min(bar_rect.width());
                                let fill_rect = Rect::from_min_size(
                                    bar_rect.left_top(),
                                    egui::vec2(fill_w, 6.0),
                                );
                                p.add(theme::shadow_shape(
                                    fill_rect,
                                    3.0,
                                    [0, 0],
                                    12,
                                    0,
                                    theme::rgba(77, 141, 255, 204),
                                ));
                                p.add(theme::gradient_round_rect(
                                    fill_rect,
                                    3.0,
                                    theme::GradientAxis::Horizontal,
                                    &theme::GRAD_PROGRESS,
                                ));
                                let hl_w = 26.0_f32.min(fill_rect.width() * 0.4);
                                if hl_w > 1.0 {
                                    let hl = Rect::from_min_max(
                                        egui::pos2(
                                            fill_rect.right() - hl_w,
                                            fill_rect.top() + 1.0,
                                        ),
                                        egui::pos2(fill_rect.right(), fill_rect.bottom() - 1.0),
                                    );
                                    p.add(theme::gradient_round_rect(
                                        hl,
                                        2.0,
                                        theme::GradientAxis::Horizontal,
                                        &[
                                            (0.0, Color32::TRANSPARENT),
                                            (1.0, theme::rgba(255, 255, 255, 140)),
                                        ],
                                    ));
                                }
                            }
                        }

                        // 统计行 / 状态说明行
                        match t.status {
                            TaskStatus::Running | TaskStatus::Merging => {
                                ui.add_space(6.0);
                                let mut parts: Vec<(String, Color32, bool)> = Vec::new();
                                let num = Color32::from_rgb(0xBF, 0xCC, 0xE4);
                                let dim = Color32::from_rgb(0x85, 0x94, 0xB2);
                                if t.total > 0 {
                                    parts.push((
                                        format!(
                                            "{} / {}",
                                            human_bytes(t.downloaded as f64),
                                            human_bytes(t.total as f64)
                                        ),
                                        num,
                                        true,
                                    ));
                                } else if t.downloaded > 0 {
                                    parts.push((human_bytes(t.downloaded as f64), num, true));
                                }
                                if let Some(sp) = t.speed_bps {
                                    parts.push((format!("{}/s", human_bytes(sp)), num, true));
                                }
                                if let Some(eta) = t.eta_secs {
                                    let eta_text = if eta < 60.0 {
                                        format!("{:.0} 秒", eta)
                                    } else {
                                        human_duration(eta)
                                    };
                                    parts.push((format!("剩余约 {eta_text}"), dim, false));
                                }
                                if !t.stage_text.is_empty() {
                                    parts.push((t.stage_text.clone(), dim, false));
                                }
                                stats_line(ui, &parts, main_w);
                            }
                            TaskStatus::Done => {
                                ui.add_space(5.0);
                                let mut parts: Vec<(String, Color32, bool)> = Vec::new();
                                if let Some(sz) = t.file_size {
                                    parts.push((
                                        human_bytes(sz as f64),
                                        Color32::from_rgb(0x9F, 0xB0, 0xCD),
                                        true,
                                    ));
                                }
                                let loc = task_location_text(t);
                                if !loc.is_empty() {
                                    parts.push((
                                        format!("保存至 {loc}"),
                                        Color32::from_rgb(0x85, 0x94, 0xB2),
                                        false,
                                    ));
                                }
                                if !file_exists {
                                    parts.push((
                                        "文件已被移动或删除".to_string(),
                                        WARN,
                                        false,
                                    ));
                                }
                                stats_line(ui, &parts, main_w);
                            }
                            TaskStatus::Queued => {
                                ui.add_space(6.0);
                                stats_line(
                                    ui,
                                    &[(
                                        "排队中，等待空闲下载位…".to_string(),
                                        MUTED,
                                        false,
                                    )],
                                    main_w,
                                );
                            }
                            TaskStatus::Canceled => {
                                ui.add_space(6.0);
                                stats_line(
                                    ui,
                                    &[(
                                        "已取消，可点“重试”断点续传".to_string(),
                                        MUTED,
                                        false,
                                    )],
                                    main_w,
                                );
                            }
                            TaskStatus::Failed => {
                                ui.add_space(6.0);
                                let e = t.error.clone().unwrap_or_else(|| "失败".to_string());
                                stats_line(ui, &[(format!("失败：{e}"), DANGER, false)], main_w);
                            }
                        }
                    },
                );

                // 右侧操作按钮（right_to_left：先加的在最右）
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    match t.status {
                        TaskStatus::Queued | TaskStatus::Running | TaskStatus::Merging => {
                            if theme::icon_button(ui, Icon::Close, true).clicked() {
                                actions.push(TaskAction::Cancel(t.id));
                            }
                        }
                        TaskStatus::Done => {
                            if theme::icon_button(ui, Icon::Close, true).clicked() {
                                actions.push(TaskAction::Remove(t.id));
                            }
                            if theme::text_button(ui, "打开文件夹", Some(Icon::Folder), true).clicked()
                            {
                                actions.push(TaskAction::OpenFolder(t.out_dir.clone()));
                            }
                            if theme::text_button(ui, "打开文件", Some(Icon::Play), file_exists)
                                .clicked()
                            {
                                if let Some(p) = &t.file_path {
                                    actions.push(TaskAction::OpenFile(p.clone()));
                                }
                            }
                        }
                        TaskStatus::Failed | TaskStatus::Canceled => {
                            if theme::icon_button(ui, Icon::Close, true).clicked() {
                                actions.push(TaskAction::Remove(t.id));
                            }
                            if theme::text_button(ui, "重试", None, true).clicked() {
                                actions.push(TaskAction::Retry(t.id));
                            }
                        }
                    }
                });
            });
        });

    let row_rect = frame.response.rect;
    let hovered = ctx
        .pointer_hover_pos()
        .map_or(false, |p| row_rect.contains(p));
    let mut shapes: Vec<egui::Shape> = Vec::with_capacity(4);
    if is_active {
        shapes.push(theme::shadow_shape(
            row_rect,
            R_SUBCARD as f32,
            [0, 10],
            26,
            0,
            theme::rgba(60, 120, 255, 90),
        ));
        shapes.push(theme::gradient_round_rect(
            row_rect,
            R_SUBCARD as f32,
            theme::GradientAxis::Vertical,
            &[(0.0, theme::CARD_ACTIVE_TOP), (1.0, theme::CARD_ACTIVE_BOTTOM)],
        ));
        shapes.push(egui::Shape::rect_stroke(
            row_rect,
            CornerRadius::same(R_SUBCARD),
            Stroke::new(1.0_f32, theme::CARD_ACTIVE_BORDER),
            egui::StrokeKind::Inside,
        ));
    } else {
        shapes.push(egui::Shape::rect_filled(
            row_rect,
            CornerRadius::same(R_SUBCARD),
            theme::rgba(255, 255, 255, if hovered { 15 } else { 8 }),
        ));
        shapes.push(egui::Shape::rect_stroke(
            row_rect,
            CornerRadius::same(R_SUBCARD),
            Stroke::new(
                1.0_f32,
                if hovered {
                    theme::ROW_BORDER_HOVER
                } else {
                    theme::ROW_BORDER
                },
            ),
            egui::StrokeKind::Inside,
        ));
    }
    ui.painter().set(bg_idx, egui::Shape::Vec(shapes));
}

/// 渲染单个参数维度的下拉框（清晰度 / 视频编码 / 视频格式 / 帧率 / 动态范围 / 下载形态）；
/// 选择变化时写回 selected 并返回 true
fn param_combo_one(
    ui: &mut Ui,
    d: &variants::ParamDim,
    variants: &[Variant],
    selected: &mut usize,
    id_salt: &str,
) -> bool {
    let mut changed = false;
    ui.label(RichText::new(d.title).size(FS_CAPTION).color(MUTED));
    let width = match d.id {
        "res" => 82.0,
        "form" => 176.0,
        _ => 104.0,
    };
    egui::ComboBox::from_id_salt(format!("{id_salt}_param_{}", d.id))
        .width(width)
        .selected_text(RichText::new(&d.selected).size(FS_BODY).color(TEXT))
        .show_ui(ui, |ui| {
            for opt in &d.options {
                let is_cur = opt == &d.selected;
                if ui
                    .selectable_label(is_cur, RichText::new(opt).size(FS_BODY))
                    .clicked()
                    && !is_cur
                {
                    if let Some(idx) =
                        variants::pick_variant_with(variants, *selected, d.id, opt)
                    {
                        *selected = idx;
                        changed = true;
                    }
                }
            }
        });
    changed
}

/// 「高级参数与解析详情」折叠区内容（预览卡与批量条目共用）：
/// 其余联动参数下拉 + 两行绿色解析摘要 + 当前档位流明细
fn advanced_params_body(ui: &mut Ui, a: &Analysis, selected: &mut usize, id_salt: &str) -> bool {
    let mut changed = false;
    let dims = variants::param_dimensions(&a.variants, *selected);
    ui.horizontal_wrapped(|ui| {
        for d in dims.iter().filter(|d| d.id != "res") {
            if param_combo_one(ui, d, &a.variants, selected, id_salt) {
                changed = true;
            }
        }
    });
    ui.add_space(SP_2);
    let (spec_line, extra_line) = variants::summary_lines(a);
    egui::Frame::new()
        .fill(SUCCESS_SOFT)
        .stroke(Stroke::new(1.0_f32, SUCCESS_BORDER))
        .corner_radius(CornerRadius::same(R_CONTROL))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(&spec_line).size(FS_CAPTION).color(SUCCESS_TEXT),
                )
                .wrap(),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(&extra_line).size(FS_CAPTION).color(SUCCESS_TEXT),
                )
                .wrap(),
            );
        });
    ui.add_space(SP_1);
    if let Some(v) = a.variants.get(*selected) {
        ui.add(
            egui::Label::new(RichText::new(&v.detail).size(FS_CAPTION).color(MUTED))
                .wrap(),
        );
    }
    changed
}

/// 设置页「支持的视频网站」小字段落：左侧小标签 + 右侧自动换行的小字清单
fn site_line(ui: &mut Ui, tag: &str, text: &str) {
    ui.horizontal_top(|ui| {
        ui.add_space(0.0);
        ui.label(RichText::new(tag).size(FS_CAPTION).color(ACCENT));
        ui.add_space(SP_1);
        let avail = (ui.available_width() - 4.0).max(120.0);
        ui.allocate_ui_with_layout(
            egui::vec2(avail, 0.0),
            Layout::top_down(Align::LEFT),
            |ui| {
                ui.add(egui::Label::new(RichText::new(text).size(FS_CAPTION).color(MUTED)).wrap());
            },
        );
    });
}

/// 仅调试构建：界面核对用的样例 Variant
#[cfg(debug_assertions)]
fn snapshot_variant(
    id: &str,
    label: &str,
    height: u32,
    codec: &str,
    codec_rank: u8,
    video_kbps: f64,
    audio_kbps: f64,
    progressive: bool,
) -> Variant {
    Variant {
        id: id.to_string(),
        label: label.to_string(),
        detail: format!(
            "视频流：{codec} {height}P · {video_kbps:.0} kbps；音频流：AAC · {audio_kbps:.0} kbps；FFmpeg 自动合并保存"
        ),
        format_selector: if progressive {
            "22".to_string()
        } else {
            "30080+30280".to_string()
        },
        video_format_id: Some("30080".into()),
        audio_format_id: if progressive { None } else { Some("30280".into()) },
        progressive,
        height: Some(height),
        width: Some(height * 16 / 9),
        fps: Some(30.0),
        codec_label: codec.to_string(),
        codec_rank,
        dr_rank: 0,
        video_kbps: Some(video_kbps),
        audio_kbps: if audio_kbps > 0.0 { Some(audio_kbps) } else { None },
        audio_codec_label: if progressive { None } else { Some("AAC".into()) },
        video_bytes: None,
        audio_bytes: None,
        est_bytes: None,
        ext: "mp4".into(),
        video_url: None,
        audio_url: None,
        video_protocol: None,
        audio_protocol: None,
        requires_headers: false,
        is_manifest: false,
    }
}

/// 任务行规格标签拼装：分辨率 · 编码 （ · FFmpeg 合并）
fn build_spec_chip(res_tag: Option<String>, codec: &str, progressive: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(tag) = res_tag {
        parts.push(tag);
    }
    if !codec.trim().is_empty() {
        parts.push(codec.to_string());
    }
    if !progressive {
        parts.push("FFmpeg 合并".into());
    }
    parts.join(" · ")
}

/// 任务行规格标签：由 Variant 生成
fn task_spec_chip(v: &Variant) -> String {
    build_spec_chip(v.res_tag(), &v.codec_label, v.progressive)
}

/// 任务面板计数徽标文案：按真实计数拼接，全 0 时返回 None（不画徽标）
fn task_counts_badge(running: usize, done: usize, failed: usize) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if running > 0 {
        parts.push(format!("{running} 进行中"));
    }
    if done > 0 {
        parts.push(format!("{done} 已完成"));
    }
    if failed > 0 {
        parts.push(format!("{failed} 失败"));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

fn make_unique_base(dir: &Path, base: &str) -> String {
    let exists = |candidate: &str| -> bool {
        let prefix = format!("{candidate}.");
        std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten().any(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    n.starts_with(&prefix)
                })
            })
            .unwrap_or(false)
    };
    if !exists(base) {
        return base.to_string();
    }
    for n in 2..200 {
        let c = format!("{base} ({n})");
        if !exists(&c) {
            return c;
        }
    }
    format!("{base} ({})", now_ts())
}

// ====================== 主界面绘制辅助 ======================

/// 预览卡元信息项：14px 图标 + 加粗数值 + 可选后缀
fn meta_item(ui: &mut Ui, icon: Icon, value: &str, suffix: Option<&str>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (ir, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        icons::paint(ui.painter(), ir, icon, Color32::from_rgb(0x6B, 0x7D, 0xA2));
        ui.label(
            RichText::new(value)
                .font(semibold(FS_SMALL))
                .color(Color32::from_rgb(0xBC, 0xC9, 0xE0)),
        );
        if let Some(sx) = suffix {
            ui.label(
                RichText::new(sx)
                    .size(FS_SMALL)
                    .color(Color32::from_rgb(0x8D, 0x9B, 0xB6)),
            );
        }
    });
}

/// 封面角标宽度
fn cover_badge_size(painter: &egui::Painter, text: &str) -> egui::Vec2 {
    let g = painter.layout_no_wrap(text.to_owned(), semibold(FS_BADGE), Color32::WHITE);
    egui::vec2(g.size().x + 16.0, 24.0)
}

/// 封面角标：清晰度用渐变底，时长用深色玻璃底
fn draw_cover_badge(painter: &egui::Painter, pos: Pos2, text: &str, is_res: bool) {
    let g = painter.layout_no_wrap(text.to_owned(), semibold(FS_BADGE), Color32::WHITE);
    let w = g.size().x + 16.0;
    let rect = Rect::from_min_size(pos, egui::vec2(w, 24.0));
    if is_res {
        painter.add(theme::gradient_round_rect(
            rect,
            7.0,
            theme::GradientAxis::Diagonal,
            &theme::GRAD_BADGE,
        ));
    } else {
        painter.rect(
            rect,
            CornerRadius::same(7),
            theme::rgba(7, 10, 17, 158),
            Stroke::new(1.0_f32, theme::rgba(255, 255, 255, 41)),
            egui::StrokeKind::Inside,
        );
    }
    painter.galley(
        egui::pos2(rect.left() + 8.0, rect.center().y - g.size().y / 2.0),
        g,
        Color32::WHITE,
    );
}

/// 琥珀色提示条容器：图标顶对齐 + 内容列
fn notice_box(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(WARN_SOFT)
        .stroke(Stroke::new(1.0_f32, WARN_BORDER))
        .corner_radius(CornerRadius::same(R_CONTROL))
        .inner_margin(Margin::symmetric(13, 12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                let (ir, _) = ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                icons::paint(ui.painter(), ir, Icon::AlertTriangle, WARN);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    add(ui)
                });
            });
        });
}

/// 提示条文案：第一个中文冒号前加粗为亮琥珀色，其余为常规琥珀色
fn notice_job(text: &str) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let rest_fmt = egui::TextFormat {
        font_id: egui::FontId::proportional(FS_SMALL),
        color: WARN_TEXT,
        ..Default::default()
    };
    if let Some((prefix, rest)) = text.split_once('：') {
        job.append(
            &format!("{prefix}："),
            0.0,
            egui::TextFormat {
                font_id: semibold(FS_SMALL),
                color: WARN_STRONG,
                ..Default::default()
            },
        );
        job.append(rest, 0.0, rest_fmt);
    } else {
        job.append(text, 0.0, rest_fmt);
    }
    job
}

/// 操作行右侧“保存到 …”路径胶囊：路径按可用宽度省略，悬停显示完整路径
fn save_path_pill(ui: &mut Ui, path: &str) -> egui::Response {
    let painter = ui.painter();
    let label_fg = Color32::from_rgb(0x8C, 0x9B, 0xB6);
    let label_g = painter.layout_no_wrap(
        "保存到".to_owned(),
        egui::FontId::proportional(FS_CAPTION),
        label_fg,
    );
    let icon_w = 14.0_f32;
    let gap = 8.0_f32;
    let pad = 12.0_f32;
    let fixed = pad * 2.0 + icon_w + gap + label_g.size().x + gap;
    let avail = ui.available_width();
    let max_w = (avail - 4.0).max(160.0);
    let path_max = (max_w - fixed).max(60.0);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        path,
        0.0,
        egui::TextFormat {
            font_id: egui::FontId::new(FS_TINY, egui::FontFamily::Monospace),
            color: Color32::from_rgb(0xB9, 0xC6, 0xDD),
            ..Default::default()
        },
    );
    job.wrap.max_width = path_max;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let path_g = ui.painter().layout_job(job);
    let total_w = (fixed + path_g.size().x).min(max_w).max(120.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(total_w, 38.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(10),
        theme::rgba(255, 255, 255, 8),
        Stroke::new(1.0_f32, theme::rgba(255, 255, 255, 17)),
        egui::StrokeKind::Inside,
    );
    let mut x = rect.left() + pad;
    let ir = Rect::from_min_size(egui::pos2(x, rect.center().y - 7.0), egui::vec2(14.0, 14.0));
    icons::paint(p, ir, Icon::Folder, Color32::from_rgb(0x7D, 0x90, 0xB3));
    x += icon_w + gap;
    let lh = label_g.size().y;
    p.galley(
        egui::pos2(x, rect.center().y - lh / 2.0),
        label_g.clone(),
        label_fg,
    );
    x += label_g.size().x + gap;
    let ph = path_g.size().y;
    p.galley(
        egui::pos2(x, rect.center().y - ph / 2.0),
        path_g,
        Color32::from_rgb(0xB9, 0xC6, 0xDD),
    );
    resp.on_hover_text(RichText::new(path.to_owned()).size(FS_CAPTION).color(TEXT))
}

fn fetch_thumb(url: &str, referer: Option<&str>) -> Result<(Vec<u8>, u32, u32), String> {
    let url = url.replacen("http://", "https://", 1);
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(15))
        .redirects(5)
        .build();
    let mut req = agent
        .get(&url)
        .set(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36",
        );
    if let Some(r) = referer {
        req = req.set("Referer", r);
    }
    let resp = req.call().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    resp.into_reader()
        .take(12 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((rgba.into_raw(), w, h))
}

#[cfg(test)]
mod ui_tests {
    use super::*;

    #[test]
    fn spec_chip_joins_res_codec_and_merge() {
        assert_eq!(
            build_spec_chip(Some("1080P".into()), "HEVC", false),
            "1080P · HEVC · FFmpeg 合并"
        );
        assert_eq!(
            build_spec_chip(Some("1080P".into()), "H.264", true),
            "1080P · H.264"
        );
        assert_eq!(build_spec_chip(None, "  ", true), "");
    }

    #[test]
    fn task_counts_badge_texts() {
        assert_eq!(task_counts_badge(0, 0, 0), None);
        assert_eq!(
            task_counts_badge(1, 1, 0),
            Some("1 进行中 · 1 已完成".to_string())
        );
        assert_eq!(
            task_counts_badge(0, 2, 1),
            Some("2 已完成 · 1 失败".to_string())
        );
    }

    #[test]
    fn done_chip_text_depends_on_progressive() {
        let mut t = Task::default();
        t.status = TaskStatus::Done;
        t.is_progressive = false;
        assert_eq!(done_chip_text(&t).as_deref(), Some("已完成 · 已合并为 MP4"));
        t.is_progressive = true;
        assert_eq!(done_chip_text(&t).as_deref(), Some("已完成"));
        t.status = TaskStatus::Running;
        assert_eq!(done_chip_text(&t), None);
    }
}
