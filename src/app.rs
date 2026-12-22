use crate::engine::{self, DownloadJob};
use crate::extractor::{ExtractContext, ExtractorRegistry};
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
    self, Align, Align2, Color32, CornerRadius, Layout, Margin, RichText, Stroke, Ui,
};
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
    Available,
    Downloading,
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
    /// 设置页各栏的折叠状态（默认全部折叠；每次进入设置页时重置）
    settings_open: [bool; 8],
}

impl AnyVideoApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::setup(&cc.egui_ctx);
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
            settings_open: [false; 8],
        };
        update_mod::cleanup_leftovers();
        app.spawn_init_tools(&cc.egui_ctx);
        app.maybe_auto_check_update(&cc.egui_ctx);
        app.spawn_session_check(&cc.egui_ctx);
        app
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
    fn url_quick_status(&self) -> Option<Vec<(String, Color32, Color32)>> {
        let (urls, _) = split_url_lines(&self.url_input);
        let url = urls.first()?;
        let site_label = session_mod::site_label_for_url(url)?;
        let is_bili = site_label == "哔哩哔哩";
        let (login_text, login_fg, login_bg) = if is_bili {
            if let Some(a) = &self.auto_login {
                (
                    format!("登录态：已自动获取（{}）", a.browser.label()),
                    SUCCESS,
                    SUCCESS_SOFT,
                )
            } else if self.auto_probe_running {
                ("登录态：正在探测浏览器…".to_string(), ACCENT, ACCENT_SOFT)
            } else {
                match &self.session.bilibili.login {
                    LoginState::Checking => ("登录态：检测中…".to_string(), MUTED, CARD_2),
                    LoginState::LoggedIn { uname } => {
                        let who = if uname.is_empty() {
                            String::new()
                        } else {
                            format!("（{}）", truncate(uname, 12))
                        };
                        (format!("登录态：已登录{who}"), SUCCESS, SUCCESS_SOFT)
                    }
                    LoginState::NotLoggedIn => ("登录态：未登录（匿名）".to_string(), MUTED, CARD_2),
                    LoginState::Unknown(_) => ("登录态：无法检测".to_string(), WARN, WARN_SOFT),
                }
            }
        } else if !self.settings.cookies_paste.trim().is_empty() {
            (
                "登录态：已粘贴 Cookie（未验证）".to_string(),
                ACCENT,
                ACCENT_SOFT,
            )
        } else if let Some(kind) = session_mod::BrowserKind::from_id(&self.settings.browser) {
            (
                format!("登录态：从浏览器读取（{}）", kind.label()),
                ACCENT,
                ACCENT_SOFT,
            )
        } else {
            ("登录态：未配置（匿名）".to_string(), MUTED, CARD_2)
        };
        let (vip_text, vip_fg, vip_bg) = if is_bili {
            if let Some(a) = &self.auto_login {
                match &a.vip_label {
                    Some(v) => (format!("会员：{v}"), SUCCESS, SUCCESS_SOFT),
                    None => ("会员：非大会员".to_string(), MUTED, CARD_2),
                }
            } else if self.auto_probe_running {
                ("会员：检测中…".to_string(), MUTED, CARD_2)
            } else {
                match &self.session.bilibili.login {
                    LoginState::LoggedIn { .. } => match &self.session.bilibili.vip_label {
                        Some(v) => (format!("会员：{v}"), SUCCESS, SUCCESS_SOFT),
                        None => ("会员：非大会员".to_string(), MUTED, CARD_2),
                    },
                    LoginState::Checking => ("会员：检测中…".to_string(), MUTED, CARD_2),
                    _ => ("会员：未检测".to_string(), MUTED, CARD_2),
                }
            }
        } else {
            ("会员：暂不支持检测".to_string(), MUTED, CARD_2)
        };
        Some(vec![
            (format!("网站：{site_label}"), ACCENT, ACCENT_SOFT),
            (login_text, login_fg, login_bg),
            (vip_text, vip_fg, vip_bg),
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

    /// 启动时后台静默检查：仅正式构建、开启自动检查且距上次检查满 24 小时
    fn maybe_auto_check_update(&mut self, ctx: &egui::Context) {
        if !version::IS_RELEASE_BUILD || !self.settings.auto_check_update {
            return;
        }
        if now_ts() - self.settings.last_update_check < update_mod::DAILY_CHECK_SECS {
            return;
        }
        self.spawn_update_check(ctx, true);
    }

    fn spawn_update_check(&mut self, ctx: &egui::Context, silent: bool) {
        if matches!(
            self.update_phase,
            UpdatePhase::Checking | UpdatePhase::Downloading
        ) {
            return;
        }
        self.update_phase = UpdatePhase::Checking;
        self.update_error = None;
        self.settings.last_update_check = now_ts();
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

    fn spawn_update_download(&mut self, ctx: &egui::Context) {
        let Some(release) = self.update_release.clone() else {
            return;
        };
        if !version::IS_RELEASE_BUILD {
            self.toast(
                "开发构建不提供一键安装，请前往 Release 页面手动下载",
                NoticeKind::Info,
            );
            return;
        }
        if matches!(
            self.update_phase,
            UpdatePhase::Checking | UpdatePhase::Downloading
        ) {
            return;
        }
        let active = self.store.lock().map(|s| s.active_count()).unwrap_or(0);
        if active > 0 {
            self.toast(
                format!("有 {active} 个下载任务正在进行，请等待完成或取消后再更新"),
                NoticeKind::Error,
            );
            return;
        }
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
            .map(|_| ());
            let _ = tx.send(Event::UpdateDownloaded { result });
            ctx2.request_repaint();
        });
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
                    if self.thumb_key.as_deref() == Some(key.as_str()) && width > 0 && height > 0 {
                        let img = egui::ColorImage::from_rgba_unmultiplied(
                            [width as usize, height as usize],
                            &rgba,
                        );
                        let tex =
                            ctx.load_texture("anyvideo-thumb", img, egui::TextureOptions::LINEAR);
                        self.thumb_tex = Some(tex);
                    }
                }
                Event::ThumbFailed { .. } => {}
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
                        if version::is_newer_available(version::BUILD_VERSION, &rel.version) {
                            self.update_phase = UpdatePhase::Available;
                            self.update_error = None;
                            self.update_release = Some(rel.clone());
                            self.toast(
                                format!(
                                    "发现新版本 v{}，请到「设置 → 软件更新」更新",
                                    rel.version
                                ),
                                NoticeKind::Info,
                            );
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
                    Ok(_) => match update_mod::launch_installer() {
                        Ok(()) => std::process::exit(0),
                        Err(e) => {
                            self.update_phase = UpdatePhase::Available;
                            self.update_error = Some(e.clone());
                            self.toast(format!("安装更新失败：{e}"), NoticeKind::Error);
                        }
                    },
                    Err(e) => {
                        self.update_phase = UpdatePhase::Available;
                        self.update_error = Some(e.clone());
                        self.toast(e, NoticeKind::Error);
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
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(
                    RichText::new("AnyVideo")
                        .font(bold(FS_BRAND))
                        .color(Color32::WHITE),
                );
                ui.label(
                    RichText::new("任意视频链接 · 一键下载最高画质")
                        .size(FS_CAPTION)
                        .color(MUTED),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let cur = match self.page {
                    Page::Download => 0,
                    Page::Settings => 1,
                };
                if let Some(idx) = theme::segmented(ui, &["下载", "设置"], cur, 76.0, 34.0) {
                    let next = if idx == 0 {
                        Page::Download
                    } else {
                        Page::Settings
                    };
                    if next != self.page {
                        if next == Page::Settings {
                            self.settings_open = [false; 8];
                        }
                        self.page = next;
                    }
                }
                ui.add_space(SP_2);
                // 引擎 pill 只在初始化中 / 异常时出现；就绪后版本号在「设置 → 下载引擎」查看
                let tools = self.tools.lock().unwrap().clone();
                if !tools.ready {
                    ui.spinner();
                    let text = if tools.status.is_empty() {
                        "引擎初始化中…".to_string()
                    } else {
                        truncate(&tools.status, 30)
                    };
                    let resp = theme::pill(ui, &text, WARN, WARN_SOFT);
                    if !tools.status.is_empty() {
                        resp.on_hover_text(
                            RichText::new(&tools.status).size(FS_CAPTION).color(TEXT),
                        );
                    }
                }
                let (s_text, s_fg, s_bg, s_tip) = self.session_pill();
                let resp = theme::pill(ui, &s_text, s_fg, s_bg);
                if let Some(tip) = s_tip {
                    resp.on_hover_text(RichText::new(tip).size(FS_CAPTION).color(TEXT));
                }
                let running = self.store.lock().unwrap().running_count();
                let (dl_fg, dl_bg) = if running > 0 {
                    (ACCENT, ACCENT_SOFT)
                } else {
                    (MUTED, CARD_2)
                };
                let dl_text = format!(
                    "正在下载({}/{})",
                    running,
                    self.settings.effective_concurrency()
                );
                theme::pill(ui, &dl_text, dl_fg, dl_bg).on_hover_text(
                    RichText::new("进行中的下载任务数 / 并发下载上限（可在设置中调整）")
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
        theme::card(ui, |ui| {
            ui.label(RichText::new("视频链接").size(FS_CAPTION).color(MUTED));
            ui.add_space(SP_1);
            egui::Frame::new()
                .fill(INPUT_BG)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(CornerRadius::same(R_CONTROL))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.url_input)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .frame(false)
                            .hint_text(
                                RichText::new(
                                    "粘贴视频页面链接或直接媒体链接，支持一次粘贴多行批量解析（如 https://www.bilibili.com/video/BV...）",
                                )
                                .color(PLACEHOLDER),
                            )
                            .font(egui::FontId::proportional(FS_BODY)),
                    );
                });
            if let Some(pills) = self.url_quick_status() {
                ui.add_space(SP_2);
                let steps_extra = self.url_steps_extra();
                ui.horizontal_wrapped(|ui| {
                    for (text, fg, bg) in pills {
                        theme::pill(ui, &text, fg, bg);
                    }
                    if let Some(extra) = &steps_extra {
                        info_icon(ui, "url_status", extra.as_deref());
                    }
                });
            }
            if let Some(summary) = self.auto_probe_summary_line() {
                ui.add_space(SP_1);
                ui.add(
                    egui::Label::new(RichText::new(summary).size(FS_CAPTION).color(FAINT)).wrap(),
                );
            }
            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                if theme::secondary_button(ui, "读取剪贴板", true).clicked() {
                    do_clipboard = true;
                }
                if theme::secondary_button(ui, "清空", !self.url_input.is_empty()).clicked() {
                    self.url_input.clear();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.batch_analyzing {
                        ui.spinner();
                        ui.label(
                            RichText::new(format!(
                                "正在批量解析 {}/{}…",
                                self.batch_done, self.batch_total
                            ))
                            .size(FS_BODY)
                            .color(MUTED),
                        );
                    } else if self.analyzing {
                        ui.spinner();
                        ui.label(RichText::new("正在解析视频信息…").size(FS_BODY).color(MUTED));
                    } else if theme::primary_button(ui, "解析链接", true).clicked() {
                        do_parse = true;
                    }
                });
            });
            ui.add_space(SP_1);
            ui.label(
                RichText::new("数千站点与直链（哔哩哔哩、YouTube、抖音等）· 多行批量解析 · Ctrl + Enter 快速解析")
                    .size(FS_CAPTION)
                    .color(FAINT),
            );
        });

        if ctrl_enter {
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
                ui.add_space(SP_4);
                let mut clicked_download = false;
                let mut clicked_copy = false;
                let mut clicked_open_thunder = false;
                let mut clicked_export = false;
                let mut goto_settings = false;

                // 预览卡出现淡入（以视频 URL 作为动画 id，换一条链接重新淡入）
                let appear = theme::anim_bool(
                    ctx,
                    egui::Id::new(("preview_appear", a.webpage_url.as_str())),
                    true,
                    theme::T_PAGE,
                );
                ui.scope(|ui| {
                    ui.multiply_opacity(appear);
                    theme::card(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(224.0, 126.0), egui::Sense::hover());
                        let has_tex = self.thumb_tex.is_some() && self.thumb_key == a.thumbnail_url;
                        if has_tex {
                            let tex = self.thumb_tex.as_ref().unwrap();
                            // 1. 固定 224×126 的封面区域：圆角底 + 按原图宽高比等比缩放并居中的封面（如 270×393 竖版不变形）。
                            // 用 paint_at 直接绘制而不走 ui.put：put 会分配子区域并推进父级横向排版游标，
                            // 封面等比缩小后游标被拉回封面内部，导致右侧标题/信息文字与封面背景重叠错位。
                            ui.painter().rect_filled(rect, CornerRadius::same(R_SUBCARD), CARD_2);
                            let src = tex.size_vec2();
                            let fit = if src.x > 0.0 && src.y > 0.0 {
                                (rect.width() / src.x).min(rect.height() / src.y)
                            } else {
                                1.0
                            };
                            let img_size = egui::vec2(src.x * fit, src.y * fit);
                            let img_rect = egui::Rect::from_center_size(rect.center(), img_size);
                            egui::Image::new(egui::load::SizedTexture::new(tex.id(), img_size))
                                .corner_radius(CornerRadius::same(R_CONTROL))
                                .paint_at(ui, img_rect);
                        } else {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::same(R_SUBCARD), CARD_2);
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
                        ui.add_space(SP_3);
                        ui.vertical(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&a.title)
                                        .font(bold(FS_TITLE))
                                        .color(Color32::WHITE),
                                )
                                .wrap(),
                            );
                            ui.add_space(SP_1);
                            let mut meta: Vec<String> = Vec::new();
                            meta.push(format!("站点：{}", a.site));
                            if !a.uploader.is_empty() {
                                meta.push(format!("作者：{}", a.uploader));
                            }
                            if let Some(d) = a.duration {
                                meta.push(format!("时长：{}", human_duration(d)));
                            }
                            if let (Some(w), Some(h)) = (a.width, a.height) {
                                meta.push(format!("分辨率：{w}×{h}"));
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(meta.join("  ·  ")).size(FS_BODY).color(MUTED),
                                )
                                .wrap(),
                            );
                            let mut stats: Vec<String> = Vec::new();
                            if let Some(v) = a.view_count {
                                stats.push(format!("播放 {}", human_count(v)));
                            }
                            if let Some(d) = &a.upload_date {
                                stats.push(format!("发布 {d}"));
                            }
                            if !a.video_id.is_empty() {
                                stats.push(format!("ID {}", a.video_id));
                            }
                            if !stats.is_empty() {
                                ui.add_space(SP_1);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(stats.join("  ·  ")).size(FS_CAPTION).color(FAINT),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                    });

                    // ---- 提示条：常驻一句结论，细则收进「详情」 ----
                    if let Some(notice) = &a.notice {
                        ui.add_space(SP_3);
                        egui::Frame::new()
                            .fill(WARN_SOFT)
                            .corner_radius(CornerRadius::same(R_CONTROL))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(notice).size(FS_CAPTION).color(WARN),
                                        )
                                        .wrap(),
                                    );
                                    if theme::small_button(ui, "去设置", true).clicked() {
                                        goto_settings = true;
                                    }
                                });
                            });
                    }

                    if a.is_bilibili && !self.settings.has_login_state() {
                        ui.add_space(SP_2);
                        egui::Frame::new()
                            .fill(WARN_SOFT)
                            .corner_radius(CornerRadius::same(R_CONTROL))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new("未配置登录态：B 站匿名最高 1080P；4K / HDR / 杜比视界等需登录（部分需大会员）。")
                                                .size(FS_CAPTION)
                                                .color(WARN),
                                        )
                                        .wrap(),
                                    );
                                    if theme::small_button(ui, "去设置", true).clicked() {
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

                    ui.add_space(SP_3);
                    ui.separator();
                    ui.add_space(SP_2);

                    // ---- 默认层级：清晰度下拉 + 已选档位一行摘要 ----
                    let mut res_sel = selected;
                    let dims = variants::param_dimensions(&a.variants, res_sel);
                    ui.horizontal_wrapped(|ui| {
                        if let Some(res_dim) = dims.iter().find(|d| d.id == "res") {
                            if param_combo_one(ui, res_dim, &a.variants, &mut res_sel, "preview") {
                                selected = res_sel;
                                self.preview_selected = res_sel;
                            }
                        }
                        if selected == 0 {
                            theme::pill(ui, "默认最高画质", ACCENT, ACCENT_SOFT);
                        }
                    });
                    let v = &a.variants[selected];
                    ui.add_space(SP_1);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("已选档位：{}", v.label))
                                .size(FS_BODY)
                                .color(TEXT),
                        )
                        .wrap(),
                    );

                    // ---- 高级参数与解析详情：默认收起；批量条目同规则 ----
                    let adv_sel = selected;
                    if let Some((changed, sel)) = theme::disclosure(
                        ui,
                        ("preview_advanced", a.webpage_url.as_str()),
                        "高级参数与解析详情",
                        |ui| {
                            let mut sel = adv_sel;
                            let changed = advanced_params_body(ui, &a, &mut sel, "preview_adv");
                            (changed, sel)
                        },
                    ) {
                        if changed {
                            selected = sel;
                            self.preview_selected = sel;
                        }
                    }

                    if !v.progressive {
                        ui.add_space(SP_2);
                        ui.add(
                            egui::Label::new(
                                RichText::new("音视频分离流：一键下载会自动合并为完整成片；迅雷只能收到视频流 + 音频流两条链接，平台校验请求头时可能返回 403。")
                                    .size(FS_CAPTION)
                                    .color(WARN),
                            )
                            .wrap(),
                        );
                    } else if v.requires_headers {
                        ui.add_space(SP_2);
                        ui.add(
                            egui::Label::new(
                                RichText::new("该档位链接需要平台校验请求头：迅雷下载可能返回 403，建议使用「一键下载」。")
                                    .size(FS_CAPTION)
                                    .color(WARN),
                            )
                            .wrap(),
                        );
                    }

                    ui.add_space(SP_3);
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "一键下载", true).clicked() {
                            clicked_download = true;
                        }
                        ui.add_space(SP_1);
                        if theme::secondary_button(ui, "复制迅雷链接", true).clicked() {
                            clicked_copy = true;
                        }
                        if theme::secondary_button(ui, "用迅雷打开", true).clicked() {
                            clicked_open_thunder = true;
                        }
                        if theme::secondary_button(ui, "导出 .txt", true).clicked() {
                            clicked_export = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "保存到 {}",
                                        truncate(&self.settings.download_dir, 34)
                                    ))
                                    .size(FS_CAPTION)
                                    .color(FAINT),
                                )
                                .truncate(),
                            );
                        });
                    });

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
                        ui.add_space(SP_2);
                        ui.separator();
                        ui.add_space(SP_1);
                        theme::disclosure(
                            ui,
                            ("preview_login_hint", a.webpage_url.as_str()),
                            "登录凭据说明",
                            |ui| {
                                egui::Frame::new()
                                    .fill(ACCENT_SOFT)
                                    .corner_radius(CornerRadius::same(R_CONTROL))
                                    .inner_margin(Margin::symmetric(12, 8))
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
                    });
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
                    self.settings_open = [false; 8];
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
        ui.add_space(SP_4);
        let tasks_snapshot: Vec<Task> = self.store.lock().unwrap().tasks.clone();
        let mut actions: Vec<TaskAction> = Vec::new();
        let mut clear_terminal = false;
        let terminal = tasks_snapshot.iter().filter(|t| t.is_terminal()).count();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("下载任务")
                    .font(bold(FS_HEADING))
                    .color(Color32::WHITE),
            );
            if !tasks_snapshot.is_empty() {
                theme::pill(
                    ui,
                    &format!("共 {} 条", tasks_snapshot.len()),
                    MUTED,
                    CARD_2,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if terminal > 0 && theme::secondary_button(ui, "清空已完成", true).clicked() {
                    clear_terminal = true;
                }
            });
        });
        ui.add_space(SP_1);

        if tasks_snapshot.is_empty() {
            theme::card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new("三步开始下载").font(bold(FS_HEADING)).color(TEXT));
                ui.add_space(SP_1);
                for line in [
                    "1   在上方粘贴视频链接（或直接点「读取剪贴板」），点击「解析链接」",
                    "2   确认视频信息并选择画质档位（默认已选中最高画质）",
                    "3   点「一键下载」保存到本地；需要交给迅雷时点「复制迅雷链接」或「导出 .txt」",
                ] {
                    ui.add(egui::Label::new(RichText::new(line).size(FS_BODY).color(MUTED)).wrap());
                }
            });
        }

        for t in tasks_snapshot {
            theme::subcard(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(if t.title.is_empty() {
                                t.url.clone()
                            } else {
                                t.title.clone()
                            })
                            .font(bold(FS_BODY))
                            .color(TEXT),
                        )
                        .wrap(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (fg, bg) = status_colors(t.status);
                        theme::pill(ui, t.status.label(), fg, bg);
                    });
                });
                let mut sub = format!("{}  ·  {}", t.variant_label, t.site);
                if !t.uploader.is_empty() {
                    sub.push_str(&format!("  ·  {}", t.uploader));
                }
                ui.add(egui::Label::new(RichText::new(sub).size(FS_CAPTION).color(MUTED)).wrap());

                match t.status {
                    TaskStatus::Running | TaskStatus::Merging => {
                        ui.add_space(SP_2);
                        let frac = t.progress.clamp(0.0, 1.0);
                        // 进度条数值平滑过渡（减少动效时直接跳到目标值）
                        let frac_anim = theme::anim_value(
                            ctx,
                            egui::Id::new(("task_progress", t.id)),
                            frac,
                            theme::T_CONTENT,
                        );
                        ui.add(
                            egui::ProgressBar::new(frac_anim)
                                .desired_height(8.0)
                                .fill(ACCENT)
                                .corner_radius(CornerRadius::same(4)),
                        );
                        ui.add_space(SP_1);
                        let mut parts: Vec<String> = Vec::new();
                        parts.push(format!("{:.1}%", frac * 100.0));
                        if !t.stage_text.is_empty() {
                            parts.push(t.stage_text.clone());
                        }
                        if let Some(sp) = t.speed_bps {
                            parts.push(format!("{}/s", human_bytes(sp)));
                        }
                        if t.total > 0 {
                            parts.push(format!(
                                "{} / {}",
                                human_bytes(t.downloaded as f64),
                                human_bytes(t.total as f64)
                            ));
                        }
                        if let Some(eta) = t.eta_secs {
                            parts.push(format!("剩余 {}", human_duration(eta)));
                        }
                        ui.label(RichText::new(parts.join("  ·  ")).size(FS_BODY).color(MUTED));
                    }
                    TaskStatus::Failed => {
                        if let Some(e) = &t.error {
                            ui.add_space(SP_1);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("失败原因：{e}"))
                                        .size(FS_BODY)
                                        .color(DANGER),
                                )
                                .wrap(),
                            );
                        }
                    }
                    TaskStatus::Done => {
                        let mut info: Vec<String> = Vec::new();
                        if let Some(sz) = t.file_size {
                            info.push(human_bytes(sz as f64));
                        }
                        if let Some(ts) = t.finished_at {
                            info.push(format!("完成于 {}", format_ts(ts)));
                        }
                        if let Some(p) = &t.file_path {
                            info.push(p.clone());
                        }
                        ui.add_space(SP_1);
                        ui.add(
                            egui::Label::new(
                                RichText::new(info.join("  ·  ")).size(FS_CAPTION).color(MUTED),
                            )
                            .truncate(),
                        );
                    }
                    TaskStatus::Canceled => {
                        ui.add_space(SP_1);
                        ui.label(
                            RichText::new("任务已取消，可点击「重试」断点续传")
                                .size(FS_CAPTION)
                                .color(MUTED),
                        );
                    }
                    TaskStatus::Queued => {
                        ui.add_space(SP_1);
                        ui.label(
                            RichText::new("排队中，等待空闲下载位…")
                                .size(FS_CAPTION)
                                .color(MUTED),
                        );
                    }
                }

                ui.add_space(SP_2);
                ui.horizontal(|ui| match t.status {
                    TaskStatus::Queued | TaskStatus::Running | TaskStatus::Merging => {
                        if theme::small_button(ui, "取消", true).clicked() {
                            actions.push(TaskAction::Cancel(t.id));
                        }
                    }
                    TaskStatus::Failed | TaskStatus::Canceled => {
                        if theme::small_button(ui, "重试", true).clicked() {
                            actions.push(TaskAction::Retry(t.id));
                        }
                        if theme::small_button(ui, "移除", true).clicked() {
                            actions.push(TaskAction::Remove(t.id));
                        }
                    }
                    TaskStatus::Done => {
                        let file_exists = t
                            .file_path
                            .as_ref()
                            .map(|p| Path::new(p).is_file())
                            .unwrap_or(false);
                        if theme::small_button(ui, "打开文件", file_exists).clicked() {
                            if let Some(p) = &t.file_path {
                                actions.push(TaskAction::OpenFile(p.clone()));
                            }
                        }
                        if theme::small_button(ui, "打开文件夹", true).clicked() {
                            actions.push(TaskAction::OpenFolder(t.out_dir.clone()));
                        }
                        if theme::small_button(ui, "移除", true).clicked() {
                            actions.push(TaskAction::Remove(t.id));
                        }
                        if !file_exists {
                            ui.label(RichText::new("文件已被移动或删除").size(FS_CAPTION).color(WARN));
                        }
                    }
                });
            });
            ui.add_space(SP_2);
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
        let mut changed = false;
        let mut check_update = false;
        let mut install_update = false;
        let mut recheck = false;

        // 登录态（置顶，默认折叠）
        let mut open = self.settings_open[0];
        setting_section(ui, &mut open, "登录态（解锁更高画质）", |ui| {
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
        });
        self.settings_open[0] = open;
        ui.add_space(SP_3);

        // 下载位置（默认折叠）
        let mut open = self.settings_open[1];
        setting_section(ui, &mut open, "下载位置", |ui| {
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
        });
        self.settings_open[1] = open;
        ui.add_space(SP_3);

        // 各站点登录字段（默认折叠）
        let mut open = self.settings_open[2];
        setting_section(ui, &mut open, "各站点登录字段说明", |ui| {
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
        });
        self.settings_open[2] = open;
        ui.add_space(SP_3);

        // 下载与网络（默认折叠）
        let mut open = self.settings_open[3];
        setting_section(ui, &mut open, "下载与网络", |ui| {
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
        });
        self.settings_open[3] = open;
        ui.add_space(SP_3);

        // 下载引擎（默认折叠）
        let tools = self.tools.lock().unwrap().clone();
        let busy = !tools.status.is_empty();
        let mut reinit = false;
        let mut update = false;
        let mut open = self.settings_open[4];
        setting_section(ui, &mut open, "下载引擎（yt-dlp + FFmpeg）", |ui| {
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
        });
        self.settings_open[4] = open;
        ui.add_space(SP_3);

        // 支持的视频网站（默认折叠）
        let mut open = self.settings_open[5];
        setting_section(ui, &mut open, "支持的视频网站", |ui| {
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
        });
        self.settings_open[5] = open;
        ui.add_space(SP_3);

        // 软件更新（默认折叠）
        let update_phase = self.update_phase.clone();
        let update_busy = matches!(
            update_phase,
            UpdatePhase::Checking | UpdatePhase::Downloading
        );
        let mut open = self.settings_open[6];
        setting_section(ui, &mut open, "软件更新", |ui| {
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
                    UpdatePhase::Available => {
                        if let Some(rel) = &self.update_release {
                            ui.label(
                                RichText::new(format!("发现新版本 v{}", rel.version))
                                    .size(FS_BODY)
                                    .color(ACCENT),
                            );
                        }
                    }
                    UpdatePhase::Downloading => {
                        ui.spinner();
                        ui.label(RichText::new("正在下载新版本…").size(FS_BODY).color(WARN));
                    }
                    UpdatePhase::Failed(e) => {
                        ui.label(
                            RichText::new(format!("检查失败：{e}"))
                                .size(FS_BODY)
                                .color(DANGER),
                        );
                    }
                }
            });

            if update_phase == UpdatePhase::Available {
                if let Some(rel) = self.update_release.clone() {
                    if let Some(err) = &self.update_error {
                        ui.add_space(SP_1);
                        ui.add(
                            egui::Label::new(
                                RichText::new(err).size(FS_BODY).color(DANGER),
                            )
                            .wrap(),
                        );
                    }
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
                    ui.add_space(SP_2);
                    ui.horizontal(|ui| {
                        if theme::primary_button(
                            ui,
                            &format!("下载并安装 v{}", rel.version),
                            version::IS_RELEASE_BUILD,
                        )
                        .clicked()
                        {
                            install_update = true;
                        }
                        if !version::IS_RELEASE_BUILD {
                            ui.label(
                                RichText::new("开发构建不提供一键安装，请前往 Release 页面手动下载")
                                    .size(FS_CAPTION)
                                    .color(FAINT),
                            );
                        }
                    });
                }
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
                            "正在下载 v{}：{} / {}",
                            rel.version,
                            human_bytes(done as f64),
                            human_bytes(t as f64)
                        ),
                        None => format!("正在下载 v{}：{}", rel.version, human_bytes(done as f64)),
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
                        RichText::new("下载完成后会自动退出、替换 AnyVideo.exe 并重新启动。")
                            .size(FS_CAPTION)
                            .color(FAINT),
                    );
                }
            }

            ui.add_space(SP_2);
            ui.horizontal(|ui| {
                if theme::secondary_button(ui, "检查更新", !update_busy).clicked() {
                    check_update = true;
                }
                let mut auto = self.settings.auto_check_update;
                let resp = ui.add_enabled(
                    version::IS_RELEASE_BUILD,
                    egui::Checkbox::new(
                        &mut auto,
                        RichText::new("启动时自动检查更新（每天最多一次）")
                            .size(FS_BODY)
                            .color(MUTED),
                    ),
                );
                if resp.changed() {
                    self.settings.auto_check_update = auto;
                    changed = true;
                }
                if !version::IS_RELEASE_BUILD {
                    ui.label(
                        RichText::new("仅正式发布构建启用自动检查与一键安装")
                            .size(FS_CAPTION)
                            .color(FAINT),
                    );
                }
            });
        });
        self.settings_open[6] = open;
        ui.add_space(SP_3);

        // 关于（默认折叠）
        let mut open = self.settings_open[7];
        setting_section(ui, &mut open, "关于", |ui| {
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
        });
        self.settings_open[7] = open;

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
        if install_update {
            self.spawn_update_download(ctx);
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
        egui::Area::new(egui::Id::new("anyvideo_toasts"))
            .order(egui::Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, [-20.0, -18.0])
            .interactable(false)
            .show(ctx, |ui| {
                ui.with_layout(Layout::top_down(Align::RIGHT), |ui| {
                    for t in &self.toasts {
                        let (fg, bg, border) = match t.kind {
                            NoticeKind::Info => (TEXT, Color32::from_rgb(0x22, 0x28, 0x36), BORDER),
                            NoticeKind::Success => (SUCCESS, SUCCESS_SOFT, SUCCESS),
                            NoticeKind::Error => (DANGER, DANGER_SOFT, DANGER),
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
                                .corner_radius(CornerRadius::same(R_SUBCARD))
                                .inner_margin(Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_max_width(460.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&t.text).size(FS_BODY).color(fg),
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
}

impl eframe::App for AnyVideoApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);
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

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin {
                left: 24,
                right: 24,
                top: 16,
                bottom: 12,
            }))
            .show(ctx, |ui| {
                self.top_bar(ui);
                ui.add_space(SP_3);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match self.page {
                            Page::Download => {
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
                        ui.add_space(SP_4);
                    });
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
    }
}

// ====================== 辅助函数 ======================

/// 浏览器远程调试开关地址（ⓘ 点击弹出面板中可一键复制）
const CHROME_DEBUG_URL: &str = "chrome://inspect/#remote-debugging";
const EDGE_DEBUG_URL: &str = "edge://inspect/#remote-debugging";

/// ⓘ 信息图标：点击后在图标下方弹出“获取 B 站登录态的操作步骤”面板（再次点击图标、点击面板外或按 Esc 关闭）；
/// 面板内 Chrome / Edge 的配置地址后带复制小图标，点击即可复制。extra 为可选附加行（如当前浏览器探测结果）。
fn info_icon(ui: &mut Ui, owner: &str, extra: Option<&str>) {
    let owner_key = egui::Id::new("info_icon_open_owner");
    let is_open = |ui: &Ui| -> bool {
        ui.memory(|m| m.data.get_temp::<String>(owner_key).unwrap_or_default()) == owner
    };
    let was_open = is_open(ui);
    // 16px 的图标配 22×22 的点击热区，便于鼠标点中
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
    let col = if was_open || resp.hovered() { ACCENT } else { MUTED };
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.circle_stroke(rect.center(), 7.5, Stroke::new(1.2_f32, col));
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "i",
            egui::FontId::proportional(FS_CAPTION),
            col,
        );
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

/// 设置页的可折叠分栏：标题行整行可点击展开 / 收起，默认折叠（open = false）；
/// 展开 / 收起带高度过渡（由 egui CollapsingState 缓存高度驱动，受 style.animation_time 与减少动效控制）
fn setting_section(ui: &mut Ui, open: &mut bool, title: &str, add_contents: impl FnOnce(&mut Ui)) {
    let id = ui.make_persistent_id(("settings_section", title));
    let resp = theme::card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let mut state =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
        state.set_open(*open);
        let openness = state.openness(ui.ctx());
        let row = ui
            .horizontal(|ui| {
                // 自绘折叠三角（随展开角度旋转），避免依赖字体里的箭头字形
                let (tri_rect, _) =
                    ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                let c = tri_rect.center();
                let rot = egui::emath::Rot2::from_angle(openness * std::f32::consts::FRAC_PI_2);
                let pts: Vec<egui::Pos2> = [
                    egui::vec2(-2.5, -5.0),
                    egui::vec2(-2.5, 5.0),
                    egui::vec2(3.5, 0.0),
                ]
                .iter()
                .map(|p| c + rot * *p)
                .collect();
                ui.painter()
                    .add(egui::Shape::convex_polygon(pts, MUTED, Stroke::NONE));
                ui.label(RichText::new(title).font(bold(FS_HEADING)).color(Color32::WHITE));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(if openness > 0.5 { "点击收起" } else { "点击展开" })
                            .size(FS_CAPTION)
                            .color(FAINT),
                    );
                });
            })
            .response;
        let click = ui.interact(
            row.rect.expand2(egui::vec2(0.0, 6.0)),
            id.with("toggle"),
            egui::Sense::click(),
        );
        if click.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if click.clicked() {
            *open = !*open;
            state.set_open(*open);
        }
        state.show_body_unindented(ui, |ui| {
            ui.add_space(SP_2);
            add_contents(ui);
        });
    });
    // 悬停 / 聚焦时强调卡片描边：平时为弱描边，靠底色明度差分层
    let rect = resp.response.rect;
    let hovered = ui.rect_contains_pointer(rect);
    let hover = theme::anim_bool(ui.ctx(), id.with("hover"), hovered, theme::T_MICRO);
    if hover > 0.01 {
        let sc = theme::lerp_color(theme::CARD_BORDER, theme::ACCENT, hover * 0.55);
        ui.painter().rect(
            rect,
            CornerRadius::same(theme::R_CARD),
            Color32::TRANSPARENT,
            Stroke::new(1.0_f32, sc),
            egui::StrokeKind::Inside,
        );
    }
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
        .corner_radius(CornerRadius::same(R_CONTROL))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(&spec_line).size(FS_CAPTION).color(SUCCESS),
                )
                .wrap(),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(&extra_line).size(FS_CAPTION).color(SUCCESS),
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

fn status_colors(s: TaskStatus) -> (Color32, Color32) {
    match s {
        TaskStatus::Queued => (MUTED, CARD_2),
        TaskStatus::Running | TaskStatus::Merging => (ACCENT, ACCENT_SOFT),
        TaskStatus::Done => (SUCCESS, SUCCESS_SOFT),
        TaskStatus::Failed => (DANGER, DANGER_SOFT),
        TaskStatus::Canceled => (MUTED, CARD_2),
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
