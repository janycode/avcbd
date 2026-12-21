use crate::engine::{self, DownloadJob};
use crate::extractor::{ExtractContext, ExtractorRegistry};
use crate::models::*;
use crate::settings as settings_mod;
use crate::store::TaskStore;
use crate::theme::{self, *};
use crate::thunder;
use crate::tools as tools_mod;
use crate::update as update_mod;
use crate::util::*;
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
        };
        update_mod::cleanup_leftovers();
        app.spawn_init_tools(&cc.egui_ctx);
        app.maybe_auto_check_update(&cc.egui_ctx);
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
                Event::ToolsChanged => {}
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
            let data_dir = self.data_dir.clone();
            let tx = self.tx.clone();
            let ctx2 = ctx.clone();
            thread::spawn(move || {
                let registry = ExtractorRegistry::default_registry();
                let ectx = ExtractContext {
                    tools: &tools,
                    settings: &settings,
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
            let data_dir = self.data_dir.clone();
            let tx = self.tx.clone();
            let ctx2 = ctx.clone();
            thread::spawn(move || {
                let registry = ExtractorRegistry::default_registry();
                for (index, url) in urls.into_iter().enumerate() {
                    let ectx = ExtractContext {
                        tools: &tools,
                        settings: &settings,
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
        let max = settings.concurrency.clamp(1, 4) as usize;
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
            let settings2 = settings.clone();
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
                ui.label(
                    RichText::new("AnyVideo")
                        .font(bold(25.0))
                        .color(Color32::WHITE),
                );
                ui.add_space(-3.0);
                ui.label(
                    RichText::new("任意视频链接 · 一键下载最高画质")
                        .size(12.5)
                        .color(MUTED),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::nav_button(ui, "设置", self.page == Page::Settings).clicked() {
                    self.page = Page::Settings;
                }
                if theme::nav_button(ui, "下载", self.page == Page::Download).clicked() {
                    self.page = Page::Download;
                }
                let tools = self.tools.lock().unwrap().clone();
                if tools.ready {
                    let ver = tools.yt_dlp_version.clone().unwrap_or_default();
                    theme::pill(
                        ui,
                        &format!("引擎就绪 · yt-dlp {ver}"),
                        SUCCESS,
                        SUCCESS_SOFT,
                    );
                } else if !tools.status.is_empty() {
                    ui.spinner();
                    theme::pill(ui, &truncate(&tools.status, 30), WARN, WARN_SOFT);
                } else {
                    ui.spinner();
                    theme::pill(ui, "引擎初始化中…", WARN, WARN_SOFT);
                }
            });
        });
    }

    // ====================== 下载页 ======================

    fn download_page(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let ctrl_enter = ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter));
        let mut do_parse = false;
        let mut do_clipboard = false;

        // ---- 1. URL 输入卡片 ----
        theme::card(ui, |ui| {
            ui.label(RichText::new("视频链接").size(13.0).color(MUTED));
            ui.add_space(2.0);
            egui::Frame::new()
                .fill(INPUT_BG)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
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
                                .color(Color32::from_rgb(0x5E, 0x67, 0x7C)),
                            )
                            .font(egui::FontId::proportional(14.5)),
                    );
                });
            ui.add_space(8.0);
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
                            .size(13.0)
                            .color(MUTED),
                        );
                    } else if self.analyzing {
                        ui.spinner();
                        ui.label(RichText::new("正在解析视频信息…").size(13.0).color(MUTED));
                    } else if theme::primary_button(ui, "解析链接", true).clicked() {
                        do_parse = true;
                    }
                });
            });
            ui.add_space(2.0);
            ui.label(
                RichText::new("支持哔哩哔哩、YouTube、抖音等数千个站点与直链  ·  一次粘贴多行可批量解析  ·  Ctrl + Enter 快速解析")
                    .size(12.0)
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
                let selected = self.preview_selected.min(a.variants.len() - 1);
                self.preview_selected = selected;
                ui.add_space(14.0);
                let mut clicked_download = false;
                let mut clicked_copy = false;
                let mut clicked_open_thunder = false;
                let mut clicked_export = false;
                let mut goto_settings = false;

                theme::card(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(224.0, 126.0), egui::Sense::hover());
                        let has_tex = self.thumb_tex.is_some() && self.thumb_key == a.thumbnail_url;
                        if has_tex {
                            let tex = self.thumb_tex.as_ref().unwrap();
                            let img = egui::Image::new(egui::load::SizedTexture::new(
                                tex.id(),
                                egui::vec2(224.0, 126.0),
                            ))
                            .corner_radius(CornerRadius::same(10));
                            ui.put(rect, img);
                        } else {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::same(10), CARD_2);
                            ui.painter().text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                if a.thumbnail_url.is_some() {
                                    "封面加载中…"
                                } else {
                                    "暂无封面"
                                },
                                egui::FontId::proportional(13.0),
                                MUTED,
                            );
                        }
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&a.title)
                                        .font(bold(18.0))
                                        .color(Color32::WHITE),
                                )
                                .wrap(),
                            );
                            ui.add_space(4.0);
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
                                    RichText::new(meta.join("  ·  ")).size(13.0).color(MUTED),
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
                                ui.add_space(2.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(stats.join("  ·  ")).size(12.5).color(FAINT),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                    });

                    if a.is_bilibili && !self.settings.has_login_state() {
                        ui.add_space(10.0);
                        egui::Frame::new()
                            .fill(WARN_SOFT)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new("当前未配置登录态：B 站匿名一般最高到 1080P；1080P 高码率 / 4K / HDR / 杜比视界等档位需导入登录态（部分还需大会员）。")
                                                .size(12.5)
                                                .color(WARN),
                                        )
                                        .wrap(),
                                    );
                                    if theme::small_button(ui, "去设置", true).clicked() {
                                        goto_settings = true;
                                    }
                                });
                            });
                    }

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(6.0);

                    let v = &a.variants[selected];
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("画质档位").size(14.0).color(TEXT));
                        let mut new_sel = selected;
                        egui::ComboBox::from_id_salt("variant_combo")
                            .width(470.0)
                            .selected_text(RichText::new(&v.label).size(13.5).color(TEXT))
                            .show_ui(ui, |ui| {
                                for (i, vv) in a.variants.iter().enumerate() {
                                    ui.selectable_value(
                                        &mut new_sel,
                                        i,
                                        RichText::new(&vv.label).size(13.5),
                                    );
                                }
                            });
                        if new_sel != selected {
                            self.preview_selected = new_sel;
                        }
                        if selected == 0 {
                            theme::pill(ui, "默认最高画质", ACCENT, ACCENT_SOFT);
                        }
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(RichText::new(&v.detail).size(12.8).color(MUTED)).wrap(),
                    );

                    if !v.progressive {
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new("音视频分离流：一键下载会自动合并为完整成片；迅雷只能收到「视频流 + 音频流」两条链接，且平台校验请求头时可能返回 403。")
                                    .size(12.5)
                                    .color(WARN),
                            )
                            .wrap(),
                        );
                    } else if v.requires_headers {
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new("该档位链接需要平台校验请求头：迅雷下载可能返回 403，建议使用「一键下载」。")
                                    .size(12.5)
                                    .color(WARN),
                            )
                            .wrap(),
                        );
                    }

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "一键下载", true).clicked() {
                            clicked_download = true;
                        }
                        ui.add_space(2.0);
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
                                    .size(12.0)
                                    .color(FAINT),
                                )
                                .truncate(),
                            );
                        });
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
                    self.page = Page::Settings;
                }
            }
        }

        // ---- 3. 批量解析队列 ----
        if !self.batch.is_empty() {
            ui.add_space(16.0);
            let mut actions: Vec<BatchAction> = Vec::new();
            let ready = self
                .batch
                .iter()
                .filter(|b| matches!(b.state, BatchState::Ready(_)))
                .count();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("批量解析队列（{}）", self.batch.len()))
                        .font(bold(16.0))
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
            ui.add_space(6.0);
            for item in self.batch.iter_mut() {
                theme::subcard(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    match &mut item.state {
                        BatchState::Analyzing => {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("正在解析：{}", item.url))
                                            .size(13.0)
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
                                        .size(13.0)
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
                                egui::Label::new(RichText::new(e.clone()).size(12.5).color(DANGER))
                                    .wrap(),
                            );
                        }
                        BatchState::Ready(a) => {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&a.title).font(bold(14.0)).color(TEXT),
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
                                    ui.label(RichText::new(meta).size(12.0).color(MUTED));
                                });
                                let sel = a.selected.min(a.variants.len().saturating_sub(1));
                                let mut new_sel = sel;
                                egui::ComboBox::from_id_salt(("batch_variant", item.index))
                                    .width(340.0)
                                    .selected_text(
                                        RichText::new(&a.variants[sel].label)
                                            .size(12.5)
                                            .color(TEXT),
                                    )
                                    .show_ui(ui, |ui| {
                                        for (i, vv) in a.variants.iter().enumerate() {
                                            ui.selectable_value(
                                                &mut new_sel,
                                                i,
                                                RichText::new(&vv.label).size(12.5),
                                            );
                                        }
                                    });
                                a.selected = new_sel;
                                if theme::small_button(ui, "下载", true).clicked() {
                                    actions.push(BatchAction::Download(item.index));
                                }
                                if theme::small_button(ui, "移除", true).clicked() {
                                    actions.push(BatchAction::Remove(item.index));
                                }
                            });
                        }
                    }
                });
                ui.add_space(6.0);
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
        ui.add_space(18.0);
        let tasks_snapshot: Vec<Task> = self.store.lock().unwrap().tasks.clone();
        let mut actions: Vec<TaskAction> = Vec::new();
        let mut clear_terminal = false;
        let terminal = tasks_snapshot.iter().filter(|t| t.is_terminal()).count();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("下载任务")
                    .font(bold(16.0))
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
        ui.add_space(4.0);

        if tasks_snapshot.is_empty() {
            theme::card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new("三步开始下载").font(bold(15.0)).color(TEXT));
                ui.add_space(4.0);
                for line in [
                    "1   在上方粘贴视频链接（或直接点「读取剪贴板」），点击「解析链接」",
                    "2   确认视频信息并选择画质档位（默认已选中最高画质）",
                    "3   点「一键下载」保存到本地；需要交给迅雷时点「复制迅雷链接」或「导出 .txt」",
                ] {
                    ui.add(egui::Label::new(RichText::new(line).size(13.0).color(MUTED)).wrap());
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
                            .font(bold(14.5))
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
                ui.add(egui::Label::new(RichText::new(sub).size(12.0).color(MUTED)).wrap());

                match t.status {
                    TaskStatus::Running | TaskStatus::Merging => {
                        ui.add_space(6.0);
                        let frac = t.progress.clamp(0.0, 1.0);
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_height(8.0)
                                .fill(ACCENT)
                                .corner_radius(CornerRadius::same(4)),
                        );
                        ui.add_space(4.0);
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
                        ui.label(RichText::new(parts.join("  ·  ")).size(12.5).color(MUTED));
                    }
                    TaskStatus::Failed => {
                        if let Some(e) = &t.error {
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("失败原因：{e}"))
                                        .size(12.5)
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
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(info.join("  ·  ")).size(12.0).color(MUTED),
                            )
                            .truncate(),
                        );
                    }
                    TaskStatus::Canceled => {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("任务已取消，可点击「重试」断点续传")
                                .size(12.0)
                                .color(MUTED),
                        );
                    }
                    TaskStatus::Queued => {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("排队中，等待空闲下载位…")
                                .size(12.0)
                                .color(MUTED),
                        );
                    }
                }

                ui.add_space(8.0);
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
                            ui.label(RichText::new("文件已被移动或删除").size(12.0).color(WARN));
                        }
                    }
                });
            });
            ui.add_space(6.0);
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

        // 下载位置
        theme::card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("下载位置")
                    .font(bold(16.0))
                    .color(Color32::WHITE),
            );
            ui.label(
                RichText::new("完成的视频默认保存到这个文件夹；文件名格式：标题 [1080P].mp4，重名自动加序号。")
                    .size(12.5)
                    .color(MUTED),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.settings.download_dir)
                        .desired_width(520.0)
                        .font(egui::FontId::proportional(13.5)),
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
        ui.add_space(12.0);

        // 登录态
        theme::card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("登录态（解锁更高画质）")
                    .font(bold(16.0))
                    .color(Color32::WHITE),
            );
            ui.add(
                egui::Label::new(
                    RichText::new("B 站等平台对未登录用户只开放部分档位：匿名通常最高 1080P，1080P 高码率 / 4K / HDR / 杜比视界等需要登录态（部分还需大会员）。")
                        .size(12.5)
                        .color(MUTED),
                )
                .wrap(),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("从浏览器读取").size(13.5).color(TEXT));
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
                        .size(12.0)
                        .color(FAINT),
                );
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new("粘贴 Cookie（优先于浏览器读取）")
                    .size(13.5)
                    .color(TEXT),
            );
            egui::Frame::new()
                .fill(INPUT_BG)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut self.settings.cookies_paste)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .frame(false)
                            .hint_text(
                                RichText::new("粘贴 Cookie 字符串（如 SESSDATA=xxx; bili_jct=xxx），也支持 Netscape 格式的 cookies.txt 全文")
                                    .color(Color32::from_rgb(0x5E, 0x67, 0x7C)),
                            )
                            .font(egui::FontId::proportional(13.0)),
                    );
                    if resp.changed() {
                        changed = true;
                    }
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("当前生效：{}", self.settings.login_mode_text()))
                        .size(12.5)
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
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new("· Chrome 新版在 Windows 上可能因系统加密导致读取失败，此时请改用「粘贴 Cookie」。\n· 凭据只保存在本机 %LOCALAPPDATA%\\AnyVideo\\settings.json，不会上传到任何服务器。")
                        .size(12.0)
                        .color(FAINT),
                )
                .wrap(),
            );
        });
        ui.add_space(12.0);

        // 下载与网络
        theme::card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("下载与网络")
                    .font(bold(16.0))
                    .color(Color32::WHITE),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("并发下载数").size(13.5).color(TEXT));
                let mut conc = self.settings.concurrency.clamp(1, 4);
                egui::ComboBox::from_id_salt("conc_combo")
                    .width(90.0)
                    .selected_text(format!("{conc} 个"))
                    .show_ui(ui, |ui| {
                        for n in 1..=4u32 {
                            ui.selectable_value(&mut conc, n, format!("{n} 个"));
                        }
                    });
                if conc != self.settings.concurrency {
                    self.settings.concurrency = conc;
                    changed = true;
                }
                ui.label(
                    RichText::new("同时进行的下载任务数量（批量下载时生效）")
                        .size(12.0)
                        .color(FAINT),
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("代理").size(13.5).color(TEXT));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.settings.proxy)
                        .desired_width(360.0)
                        .hint_text("如 http://127.0.0.1:7890 或 socks5://127.0.0.1:1080")
                        .font(egui::FontId::proportional(13.5)),
                );
                if resp.changed() {
                    changed = true;
                }
                ui.label(RichText::new("留空为直连").size(12.0).color(FAINT));
            });
        });
        ui.add_space(12.0);

        // 下载引擎
        let tools = self.tools.lock().unwrap().clone();
        let busy = !tools.status.is_empty();
        let mut reinit = false;
        let mut update = false;
        theme::card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("下载引擎（yt-dlp + FFmpeg）")
                    .font(bold(16.0))
                    .color(Color32::WHITE),
            );
            ui.add(
                egui::Label::new(
                    RichText::new("解析与音视频合并由程序托管的 yt-dlp.exe 与 ffmpeg.exe 完成，无需自行安装；缺失时自动补下载，yt-dlp 可一键更新以适配站点变化。")
                        .size(12.5)
                        .color(MUTED),
                )
                .wrap(),
            );
            ui.add_space(8.0);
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
                        .size(13.0)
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
                        .size(12.0)
                        .color(FAINT),
                    )
                    .truncate(),
                );
            });
            ui.add_space(4.0);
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
                        .size(12.0)
                        .color(FAINT),
                    )
                    .truncate(),
                );
            });
            if busy {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(&tools.status).size(12.5).color(WARN));
                });
            }
            ui.add_space(8.0);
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
            ui.add_space(6.0);
            egui::CollapsingHeader::new(
                RichText::new("高级：手动指定引擎路径（留空使用自带 bin 目录）")
                    .size(13.0)
                    .color(MUTED),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("yt-dlp.exe").size(13.0).color(MUTED));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.settings.yt_dlp_path)
                            .desired_width(480.0)
                            .hint_text("例如 D:\\Tools\\yt-dlp.exe")
                            .font(egui::FontId::proportional(13.0)),
                    );
                    if resp.changed() {
                        changed = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("FFmpeg 目录").size(13.0).color(MUTED));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.settings.ffmpeg_dir)
                            .desired_width(480.0)
                            .hint_text("包含 ffmpeg.exe 的目录，例如 D:\\Tools\\ffmpeg\\bin")
                            .font(egui::FontId::proportional(13.0)),
                    );
                    if resp.changed() {
                        changed = true;
                    }
                });
                ui.label(
                    RichText::new("修改后点击上方「重新检测引擎」生效")
                        .size(12.0)
                        .color(FAINT),
                );
            });
        });
        ui.add_space(12.0);

        // 支持的视频网站（小字展示）
        theme::card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("支持的视频网站")
                    .font(bold(16.0))
                    .color(Color32::WHITE),
            );
            ui.add(
                egui::Label::new(
                    RichText::new("软件不维护固定白名单，解析能力来自托管引擎 yt-dlp；以下为当前随包引擎内置的常见平台。")
                        .size(11.5)
                        .color(FAINT),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            site_line(ui, "国内", crate::sites::DOMESTIC_SITES);
            site_line(ui, "海外", crate::sites::OVERSEAS_SITES);
            site_line(ui, "通用", crate::sites::GENERIC_SITES);
            ui.add_space(2.0);
            ui.add(
                egui::Label::new(
                    RichText::new(crate::sites::SUPPORT_NOTE)
                        .size(10.8)
                        .color(FAINT),
                )
                .wrap(),
            );
        });
        ui.add_space(12.0);

        // 软件更新（Application Update）
        ui.add_space(12.0);
        let update_phase = self.update_phase.clone();
        let update_busy = matches!(
            update_phase,
            UpdatePhase::Checking | UpdatePhase::Downloading
        );
        theme::card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("软件更新")
                    .font(bold(16.0))
                    .color(Color32::WHITE),
            );
            ui.add(
                egui::Label::new(
                    RichText::new("本体更新（Application Update）只替换 AnyVideo.exe，不触碰 bin 引擎、使用说明与下载数据；引擎更新请使用上方「下载引擎」。")
                        .size(12.5)
                        .color(MUTED),
                )
                .wrap(),
            );
            ui.add_space(8.0);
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
                            .size(13.0)
                            .color(TEXT),
                    );
                }
                match &update_phase {
                    UpdatePhase::Idle => {
                        ui.label(RichText::new("尚未检查更新").size(12.5).color(MUTED));
                    }
                    UpdatePhase::Checking => {
                        ui.spinner();
                        ui.label(RichText::new("正在检查更新…").size(12.5).color(WARN));
                    }
                    UpdatePhase::UpToDate => {
                        ui.label(
                            RichText::new("当前已是最新版本")
                                .size(12.5)
                                .color(SUCCESS),
                        );
                    }
                    UpdatePhase::Available => {
                        if let Some(rel) = &self.update_release {
                            ui.label(
                                RichText::new(format!("发现新版本 v{}", rel.version))
                                    .size(13.0)
                                    .color(ACCENT),
                            );
                        }
                    }
                    UpdatePhase::Downloading => {
                        ui.spinner();
                        ui.label(RichText::new("正在下载新版本…").size(12.5).color(WARN));
                    }
                    UpdatePhase::Failed(e) => {
                        ui.label(
                            RichText::new(format!("检查失败：{e}"))
                                .size(12.5)
                                .color(DANGER),
                        );
                    }
                }
            });

            if update_phase == UpdatePhase::Available {
                if let Some(rel) = self.update_release.clone() {
                    if let Some(err) = &self.update_error {
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(err).size(12.5).color(DANGER),
                            )
                            .wrap(),
                        );
                    }
                    if !rel.notes.trim().is_empty() {
                        ui.add_space(6.0);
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
                                                    .size(12.0)
                                                    .color(MUTED),
                                            )
                                            .wrap(),
                                        );
                                    });
                            });
                    }
                    ui.add_space(6.0);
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
                                    .size(12.0)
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
                    ui.add_space(6.0);
                    ui.label(RichText::new(detail).size(12.5).color(WARN));
                    ui.add_space(2.0);
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .desired_width(420.0)
                            .show_percentage(),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("下载完成后会自动退出、替换 AnyVideo.exe 并重新启动。")
                            .size(12.0)
                            .color(FAINT),
                    );
                }
            }

            ui.add_space(8.0);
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
                            .size(12.5)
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
                            .size(11.5)
                            .color(FAINT),
                    );
                }
            });
        });
        ui.add_space(12.0);

        // 关于
        theme::card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new("关于").font(bold(16.0)).color(Color32::WHITE));
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "AnyVideo {}  ·  基于 Rust + egui  ·  托管引擎 yt-dlp / FFmpeg",
                    version::BUILD_VERSION
                ))
                .size(13.0)
                .color(TEXT),
            );
            ui.add(
                egui::Label::new(
                    RichText::new("本工具仅供个人学习与备份已获授权访问的内容，请遵守各平台服务条款与版权法规，勿用于侵权用途。")
                        .size(12.5)
                        .color(MUTED),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("数据目录：{}", self.data_dir.display()))
                        .size(12.0)
                        .color(FAINT),
                );
                if theme::small_button(ui, "打开数据目录", true).clicked() {
                    open_folder(&self.data_dir.to_string_lossy());
                }
            });
        });

        if changed {
            self.persist_settings();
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
                        egui::Frame::new()
                            .fill(bg)
                            .stroke(Stroke::new(1.0_f32, border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.set_max_width(460.0);
                                let mut rt = RichText::new(&t.text).size(13.0);
                                rt = if t.kind == NoticeKind::Info {
                                    rt.color(fg)
                                } else {
                                    rt.color(fg)
                                };
                                ui.add(egui::Label::new(rt).wrap());
                            });
                        ui.add_space(6.0);
                    }
                });
            });
    }
}

impl eframe::App for AnyVideoApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);
        self.pump_queue(ctx);
        self.toasts
            .retain(|t| t.created.elapsed().as_secs_f32() < 6.0);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin {
                left: 24,
                right: 24,
                top: 16,
                bottom: 10,
            }))
            .show(ctx, |ui| {
                self.top_bar(ui);
                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match self.page {
                            Page::Download => self.download_page(ui, ctx),
                            Page::Settings => self.settings_page(ui, ctx),
                        }
                        ui.add_space(20.0);
                    });
            });

        self.show_toasts(ctx);
        if !self.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
}

// ====================== 辅助函数 ======================

/// 设置页「支持的视频网站」小字段落：左侧小标签 + 右侧自动换行的小字清单
fn site_line(ui: &mut Ui, tag: &str, text: &str) {
    ui.horizontal_top(|ui| {
        ui.add_space(0.0);
        ui.label(RichText::new(tag).size(11.0).color(ACCENT));
        ui.add_space(2.0);
        let avail = (ui.available_width() - 4.0).max(120.0);
        ui.allocate_ui_with_layout(
            egui::vec2(avail, 0.0),
            Layout::top_down(Align::LEFT),
            |ui| {
                ui.add(egui::Label::new(RichText::new(text).size(11.5).color(MUTED)).wrap());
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
