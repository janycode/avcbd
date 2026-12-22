//! 启动自检：本机浏览器安装 / 运行状态，以及视频站点登录态与会员标记（首期：哔哩哔哩）。
//!
//! 登录态来源与 `cookies::cookie_args` 的优先级一致：粘贴的 Cookie > 浏览器读取；
//! 浏览器读取复用托管 yt-dlp 的 `--cookies-from-browser`，通过临时 cookies 文件导出后只取 SESSDATA。

use crate::cdp;
use crate::models::{Settings, Tools};
use crate::util::{hide_console, now_ts, truncate, url_host};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// 探测/导出临时文件序号，避免同一进程内并发探测互相覆盖
static PROBE_SEQ: AtomicU64 = AtomicU64::new(0);

const BILI_NAV_URL: &str = "https://api.bilibili.com/x/web-interface/nav";
const BILI_REFERER: &str = "https://www.bilibili.com/";
const BILI_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/156.0.0.0 Safari/537.36";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserKind {
    Edge,
    Chrome,
    Firefox,
}

impl BrowserKind {
    pub const ALL: [BrowserKind; 3] = [BrowserKind::Edge, BrowserKind::Chrome, BrowserKind::Firefox];

    pub fn id(self) -> &'static str {
        match self {
            BrowserKind::Edge => "edge",
            BrowserKind::Chrome => "chrome",
            BrowserKind::Firefox => "firefox",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BrowserKind::Edge => "Microsoft Edge",
            BrowserKind::Chrome => "Google Chrome",
            BrowserKind::Firefox => "Mozilla Firefox",
        }
    }

    fn process_name(self) -> &'static str {
        match self {
            BrowserKind::Edge => "msedge.exe",
            BrowserKind::Chrome => "chrome.exe",
            BrowserKind::Firefox => "firefox.exe",
        }
    }

    /// Chromium 内核（Chrome / Edge）运行时独占锁定 Cookie 数据库；Firefox 运行中仍可读取
    pub fn is_chromium(self) -> bool {
        !matches!(self, BrowserKind::Firefox)
    }

    pub fn from_id(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "edge" => Some(BrowserKind::Edge),
            "chrome" => Some(BrowserKind::Chrome),
            "firefox" => Some(BrowserKind::Firefox),
            _ => None,
        }
    }

    /// 各浏览器在 Windows 上的默认安装路径
    fn install_candidates(self) -> Vec<PathBuf> {
        let rel: &str = match self {
            BrowserKind::Edge => r"Microsoft\Edge\Application\msedge.exe",
            BrowserKind::Chrome => r"Google\Chrome\Application\chrome.exe",
            BrowserKind::Firefox => r"Mozilla Firefox\firefox.exe",
        };
        let mut out = Vec::new();
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                let p = PathBuf::from(base).join(rel);
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        out
    }

    fn installed(self) -> bool {
        self.install_candidates().iter().any(|p| p.is_file())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserState {
    pub kind: BrowserKind,
    pub label: &'static str,
    pub installed: bool,
    pub running: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum LoginState {
    #[default]
    Checking,
    LoggedIn {
        uname: String,
    },
    NotLoggedIn,
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SiteAccount {
    pub site: String,
    pub login: LoginState,
    pub vip_label: Option<String>,
    pub source: String,
    pub detail: String,
}

impl SiteAccount {
    pub fn checking() -> Self {
        Self {
            site: "哔哩哔哩".into(),
            login: LoginState::Checking,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SessionStatus {
    pub checking: bool,
    pub browsers: Vec<BrowserState>,
    pub bilibili: SiteAccount,
    pub checked_at: i64,
}

/// B 站 nav 接口返回的账号信息
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiliAccount {
    pub login: LoginState,
    pub vip_label: Option<String>,
}

/// 检测三款浏览器的安装与运行状态（不启动任何浏览器）
pub fn detect_browsers() -> Vec<BrowserState> {
    let running = running_process_names();
    BrowserKind::ALL
        .iter()
        .map(|k| BrowserState {
            kind: *k,
            label: k.label(),
            installed: k.installed(),
            running: running.iter().any(|n| n == k.process_name()),
        })
        .collect()
}

#[cfg(windows)]
fn running_process_names() -> Vec<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut names: Vec<String> = Vec::new();
    // 进程快照失败（权限不足或系统异常）时返回空列表，界面按“未检测到运行”展示
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap.is_null() || snap == INVALID_HANDLE_VALUE {
        return names;
    }
    unsafe {
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
                if !name.is_empty() {
                    names.push(name);
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    names
}

#[cfg(not(windows))]
fn running_process_names() -> Vec<String> {
    Vec::new()
}

/// 从 Cookie 字符串或 Netscape cookies.txt 文本中取出 SESSDATA
pub fn extract_sessdata(text: &str) -> Option<String> {
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        // 1. Netscape cookies.txt：domain flag path secure expiry name value 七列
        let cols: Vec<&str> = l.split('\t').collect();
        if cols.len() >= 7 {
            if cols[5].trim() == "SESSDATA" {
                let v = cols[6].trim();
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
            continue;
        }
    }
    // 2. 普通 Cookie 字符串：SESSDATA=xxx; bili_jct=yyy
    for part in text.split(';') {
        let p = part.trim();
        let p = p
            .strip_prefix("Cookie:")
            .or_else(|| p.strip_prefix("cookie:"))
            .unwrap_or(p)
            .trim();
        if let Some((k, v)) = p.split_once('=') {
            if k.trim() == "SESSDATA" {
                let v = v.trim();
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// 解析 B 站 nav 接口响应
pub fn parse_nav(body: &str) -> Result<BiliAccount, String> {
    let v: Value =
        serde_json::from_str(body).map_err(|e| format!("解析 B 站接口返回失败：{e}"))?;
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
    let data = v.get("data").cloned().unwrap_or(Value::Null);
    // code=0 且 isLogin=true 才算已登录；-101 或 isLogin=false 按未登录处理
    if code == 0 && data.get("isLogin").and_then(|x| x.as_bool()).unwrap_or(false) {
        let uname = data
            .get("uname")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let vip_status = data.get("vipStatus").and_then(|x| x.as_i64()).unwrap_or(0);
        let vip_label = if vip_status == 1 {
            data.get("vip_label")
                .and_then(|x| x.get("text"))
                .and_then(|x| x.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| Some("大会员".to_string()))
        } else {
            None
        };
        return Ok(BiliAccount {
            login: LoginState::LoggedIn { uname },
            vip_label,
        });
    }
    if code == 0 || code == -101 {
        return Ok(BiliAccount {
            login: LoginState::NotLoggedIn,
            vip_label: None,
        });
    }
    let msg = v
        .get("message")
        .and_then(|x| x.as_str())
        .unwrap_or("未知错误");
    Err(format!("B 站接口返回错误（{code}）：{msg}"))
}

/// 用 SESSDATA 调 B 站 nav 接口查询登录态与会员标记
pub fn query_bilibili_nav(sessdata: &str, proxy: &str) -> Result<BiliAccount, String> {
    query_bilibili_nav_cookie(&format!("SESSDATA={sessdata}"), proxy)
}

/// 用完整 Cookie 请求头串（如 SESSDATA=...; bili_jct=...）调 B 站 nav 接口
pub fn query_bilibili_nav_cookie(cookie: &str, proxy: &str) -> Result<BiliAccount, String> {
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(10))
        .user_agent(BILI_UA);
    let p = proxy.trim();
    if !p.is_empty() {
        let parsed = ureq::Proxy::new(p).map_err(|e| format!("代理地址无效（{p}）：{e}"))?;
        builder = builder.proxy(parsed);
    }
    let agent = builder.build();
    let resp = agent
        .get(BILI_NAV_URL)
        .set("Referer", BILI_REFERER)
        .set("Cookie", cookie)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("B 站接口返回 HTTP {code}"),
            ureq::Error::Transport(t) => format!("网络请求失败：{t}"),
        })?;
    let body = resp
        .into_string()
        .map_err(|e| format!("读取 B 站接口响应失败：{e}"))?;
    parse_nav(&body)
}

/// 借助 yt-dlp 把指定浏览器的 Cookie 导出为 Netscape 文本（临时文件用完即删）
pub fn export_browser_cookies(
    yt_dlp: &Path,
    browser: &str,
    data_dir: &Path,
) -> Result<String, String> {
    let probe_info = data_dir.join(format!(
        "session_probe_{}_{}.json",
        std::process::id(),
        PROBE_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let tmp_cookies = data_dir.join(format!(
        "session_cookies_{}_{}.txt",
        std::process::id(),
        PROBE_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let info = r#"{"id":"anyvideo-probe","title":"anyvideo-probe","ext":"mp4","url":"https://example.com/probe.mp4","protocol":"https","formats":[{"format_id":"1","url":"https://example.com/probe.mp4","ext":"mp4"}]}"#;
    fs::write(&probe_info, info).map_err(|e| format!("写入探针文件失败：{e}"))?;
    let _ = fs::remove_file(&tmp_cookies);

    let mut cmd = Command::new(yt_dlp);
    hide_console(&mut cmd);
    let out = cmd
        .args([
            "--ignore-config",
            "--no-warnings",
            "--simulate",
            "--load-info-json",
            &probe_info.to_string_lossy(),
            "--cookies-from-browser",
            browser,
            "--cookies",
            &tmp_cookies.to_string_lossy(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("无法启动 yt-dlp：{e}"))?;
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let text = fs::read_to_string(&tmp_cookies).unwrap_or_default();
    let _ = fs::remove_file(&tmp_cookies);
    let _ = fs::remove_file(&probe_info);

    if !text.trim().is_empty() {
        return Ok(text);
    }
    let low = stderr.to_ascii_lowercase();
    if low.contains("could not copy") && low.contains("cookie") {
        Err("浏览器 Cookie 数据库被占用，无法读取（请关闭浏览器后重试）".into())
    } else if low.contains("could not be decrypted")
        || low.contains("failed to decrypt")
        || low.contains("dpapi")
    {
        Err("浏览器 Cookie 采用新版应用绑定加密，当前引擎无法解密（请改用粘贴 Cookie）".into())
    } else if low.contains("could not find") {
        Err("未找到浏览器 Cookie 数据库".into())
    } else {
        let last = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("未知错误");
        Err(format!("读取浏览器 Cookie 失败：{}", truncate(last, 120)))
    }
}

fn apply_nav_result(account: &mut SiteAccount, res: Result<BiliAccount, String>) {
    match res {
        Ok(b) => {
            account.login = b.login;
            account.vip_label = b.vip_label;
            if matches!(account.login, LoginState::NotLoggedIn) {
                account.detail = "当前登录态未登录或已失效，B 站按匿名限制返回档位".into();
            } else if account.vip_label.is_none() {
                account.detail = "未开通大会员：大会员专享档位与会员抢先看剧集不可用".into();
            }
        }
        Err(e) => account.login = LoginState::Unknown(e),
    }
}

/// 单个浏览器的 B 站登录态探测结果
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeState {
    /// 未安装该浏览器
    NotInstalled,
    /// 浏览器正在运行，Chromium 独占锁住 Cookie 数据库，无法读取
    Locked,
    /// Cookie 可读但没有 SESSDATA，或 nav 接口返回未登录
    NotLoggedIn,
    /// 读到已登录账号
    LoggedIn {
        uname: String,
        vip_label: Option<String>,
    },
    /// 其他失败原因（如应用绑定加密无法解密）
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserProbe {
    pub kind: BrowserKind,
    pub label: &'static str,
    pub state: ProbeState,
}

impl BrowserProbe {
    pub fn text(&self) -> String {
        match &self.state {
            ProbeState::NotInstalled => format!("{}：未安装", self.label),
            ProbeState::Locked => format!("{}：正在运行，Cookie 数据库被占用", self.label),
            ProbeState::NotLoggedIn => format!("{}：未登录 B 站", self.label),
            ProbeState::LoggedIn { uname, vip_label } => {
                let who = if uname.is_empty() {
                    String::new()
                } else {
                    format!("（{uname}）")
                };
                let vip = vip_label.as_deref().unwrap_or("非大会员");
                format!("{}：已登录{who} · {vip}", self.label)
            }
            ProbeState::Failed(e) => format!("{}：{e}", self.label),
        }
    }
}

/// 自动探测到的可用 B 站登录态（Cookie 串只保存在内存，不落盘、不展示）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveLogin {
    pub browser: BrowserKind,
    /// 可直接作为 Cookie 请求头使用的串，如 SESSDATA=...; bili_jct=...
    pub cookie_line: String,
    pub uname: String,
    pub vip_label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ProbeReport {
    pub probes: Vec<BrowserProbe>,
    pub active: Option<ActiveLogin>,
}

impl ProbeReport {
    pub fn summary(&self) -> String {
        self.probes
            .iter()
            .map(|p| p.text())
            .collect::<Vec<_>>()
            .join("；")
    }
}

/// 当前系统是否有指定浏览器的进程在运行
pub fn is_running(kind: BrowserKind) -> bool {
    running_process_names()
        .iter()
        .any(|n| n == kind.process_name())
}

/// 链接是否属于哔哩哔哩（含番剧与 b23.tv 短链）
pub fn is_bilibili_url(url: &str) -> bool {
    url_host(url)
        .map(|h| host_matches(&h, "bilibili.com") || host_matches(&h, "b23.tv"))
        .unwrap_or(false)
}

/// 通过浏览器本地远程调试接口拿到的 B 站 Cookie 探测结果
enum CdpLookup {
    /// 未开启远程调试或端口不可用
    NotAvailable,
    /// 连上了但没有 B 站 SESSDATA
    NoSessdata,
    Cookie(String),
}

fn chromium_user_data_dirs(kind: BrowserKind) -> Vec<PathBuf> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return Vec::new();
    };
    match kind {
        BrowserKind::Chrome => vec![
            local.join(r"Google\Chrome\User Data"),
            local.join(r"Google\Chrome Beta\User Data"),
            local.join(r"Google\Chrome SxS\User Data"),
        ],
        BrowserKind::Edge => vec![local.join(r"Microsoft\Edge\User Data")],
        BrowserKind::Firefox => Vec::new(),
    }
}

/// 经浏览器本地远程调试端口（chrome://inspect/#remote-debugging 开启）读取全部 Cookie，筛出 B 站请求头串
fn cdp_lookup(kind: BrowserKind) -> Result<CdpLookup, String> {
    for dir in chromium_user_data_dirs(kind) {
        let Some(ep) = cdp::read_active_port(&dir) else {
            continue;
        };
        match cdp::fetch_all_cookies(&ep) {
            Ok(cookies) => {
                return Ok(match bilibili_cookie_line(&cookies) {
                    Some(line) => CdpLookup::Cookie(line),
                    None => CdpLookup::NoSessdata,
                });
            }
            Err(cdp::CdpError::Connect(_)) => continue,
            Err(cdp::CdpError::Other(e)) => return Err(e),
        }
    }
    Ok(CdpLookup::NotAvailable)
}

/// 把浏览器 Cookie 列表筛成 B 站 Cookie 请求头串（必须包含 SESSDATA，同名只保留第一个）
pub fn bilibili_cookie_line(cookies: &[cdp::CookieEntry]) -> Option<String> {
    let mut pairs: Vec<String> = Vec::new();
    let mut names: Vec<&str> = Vec::new();
    for c in cookies {
        let domain = c.domain.trim_start_matches('.').to_ascii_lowercase();
        if !(domain == "bilibili.com" || domain.ends_with(".bilibili.com")) {
            continue;
        }
        if c.name.is_empty() || c.value.is_empty() || names.contains(&c.name.as_str()) {
            continue;
        }
        names.push(c.name.as_str());
        pairs.push(format!("{}={}", c.name, c.value));
    }
    if names.contains(&"SESSDATA") {
        Some(pairs.join("; "))
    } else {
        None
    }
}

fn account_from_cookie_line(
    kind: BrowserKind,
    cookie_line: String,
    proxy: &str,
    active: &mut Option<ActiveLogin>,
) -> ProbeState {
    match query_bilibili_nav_cookie(&cookie_line, proxy) {
        Ok(b) => match b.login {
            LoginState::LoggedIn { uname } => {
                if active.is_none() {
                    *active = Some(ActiveLogin {
                        browser: kind,
                        cookie_line,
                        uname: uname.clone(),
                        vip_label: b.vip_label.clone(),
                    });
                }
                ProbeState::LoggedIn {
                    uname,
                    vip_label: b.vip_label,
                }
            }
            _ => ProbeState::NotLoggedIn,
        },
        Err(e) => ProbeState::Failed(e),
    }
}

fn probe_with_browsers(
    browsers: &[BrowserState],
    settings: &Settings,
    tools: &Tools,
    data_dir: &Path,
) -> ProbeReport {
    // 1. 配置的浏览器优先，其余按 Edge / Chrome / Firefox 顺序逐个探测
    let mut order: Vec<BrowserKind> = Vec::new();
    if let Some(k) = BrowserKind::from_id(&settings.browser) {
        order.push(k);
    }
    for k in BrowserKind::ALL {
        if !order.contains(&k) {
            order.push(k);
        }
    }

    let mut probes: Vec<BrowserProbe> = Vec::new();
    let mut active: Option<ActiveLogin> = None;
    for kind in order {
        let bs = browsers.iter().find(|b| b.kind == kind);
        let installed = bs.map(|b| b.installed).unwrap_or(false);
        let running = bs.map(|b| b.running).unwrap_or(false);
        let state = if !installed && !running {
            ProbeState::NotInstalled
        } else if running && kind.is_chromium() {
            // 2. 运行中的 Chrome / Edge：优先走浏览器自带的本地远程调试接口（需在 inspect 页开启允许远程调试）
            match cdp_lookup(kind) {
                Ok(CdpLookup::Cookie(line)) => {
                    account_from_cookie_line(kind, line, &settings.proxy, &mut active)
                }
                Ok(CdpLookup::NoSessdata) => ProbeState::NotLoggedIn,
                Ok(CdpLookup::NotAvailable) => ProbeState::Locked,
                Err(e) => ProbeState::Failed(e),
            }
        } else {
            // 3. 未运行的 Chromium 或运行中的 Firefox：借用 yt-dlp 导出 Cookie 再校验
            let Some(yt) = tools.yt_dlp.as_ref() else {
                probes.push(BrowserProbe {
                    kind,
                    label: kind.label(),
                    state: ProbeState::Failed("下载引擎未就绪".into()),
                });
                continue;
            };
            match export_browser_cookies(yt, kind.id(), data_dir) {
                Ok(text) => match extract_sessdata(&text) {
                    Some(sessdata) => account_from_cookie_line(
                        kind,
                        format!("SESSDATA={sessdata}"),
                        &settings.proxy,
                        &mut active,
                    ),
                    None => ProbeState::NotLoggedIn,
                },
                Err(e) => ProbeState::Failed(e),
            }
        };
        probes.push(BrowserProbe {
            kind,
            label: kind.label(),
            state,
        });
    }
    ProbeReport { probes, active }
}

/// 遍历本机所有已安装浏览器，找出可用于 B 站解析/下载的登录态
pub fn probe_browsers_for_bilibili(
    settings: &Settings,
    tools: &Tools,
    data_dir: &Path,
) -> ProbeReport {
    let browsers = detect_browsers();
    probe_with_browsers(&browsers, settings, tools, data_dir)
}

/// 生成解析/下载实际使用的设置（不改动用户保存的设置）：
/// 粘贴的 Cookie 优先；否则 B 站链接优先使用自动探测到的浏览器登录态；
/// 配置的 Chromium 浏览器正在运行时回退匿名，避免 yt-dlp 因 Cookie 数据库被占用直接报错
pub fn effective_settings(base: &Settings, url: &str, auto_login: Option<&ActiveLogin>) -> Settings {
    let mut s = base.clone();
    if !s.cookies_paste.trim().is_empty() {
        return s;
    }
    if is_bilibili_url(url) {
        if let Some(a) = auto_login {
            s.cookies_paste = a.cookie_line.clone();
            s.browser = "none".into();
            return s;
        }
    }
    if let Some(kind) = BrowserKind::from_id(&s.browser) {
        if kind.is_chromium() && is_running(kind) {
            s.browser = "none".into();
        }
    }
    s
}

/// 执行一次自检：浏览器安装 / 运行状态 + B 站登录态与会员标记
pub fn run_check(settings: &Settings, tools: &Tools, data_dir: &Path) -> SessionStatus {
    let browsers = detect_browsers();
    let mut account = SiteAccount {
        site: "哔哩哔哩".into(),
        login: LoginState::Checking,
        ..Default::default()
    };
    let paste = settings.cookies_paste.trim();
    if !paste.is_empty() {
        account.source = "粘贴的 Cookie".into();
        match extract_sessdata(paste) {
            Some(sessdata) => {
                let res = query_bilibili_nav(&sessdata, &settings.proxy);
                apply_nav_result(&mut account, res);
            }
            None => account.login = LoginState::Unknown("粘贴的 Cookie 中没有 SESSDATA".into()),
        }
    } else {
        // 1. 遍历本机所有已安装浏览器，找到第一个已登录 B 站的账号
        let report = probe_with_browsers(&browsers, settings, tools, data_dir);
        if let Some(active) = &report.active {
            account.source = format!("自动探测（{}）", active.browser.label());
            account.login = LoginState::LoggedIn {
                uname: active.uname.clone(),
            };
            account.vip_label = active.vip_label.clone();
            if account.vip_label.is_none() {
                account.detail = "未开通大会员：大会员专享档位与会员抢先看剧集不可用".into();
            }
        } else {
            account.source = "浏览器自动探测".into();
            let summary = report.summary();
            if report
                .probes
                .iter()
                .any(|p| matches!(p.state, ProbeState::NotLoggedIn))
            {
                account.login = LoginState::NotLoggedIn;
                account.detail = format!("浏览器中未找到已登录的 B 站账号：{summary}");
            } else if report
                .probes
                .iter()
                .any(|p| matches!(p.state, ProbeState::Locked))
            {
                account.login = LoginState::Unknown("浏览器正在运行，Cookie 数据库被占用".into());
                account.detail = format!(
                    "{summary}；可关闭浏览器后点“重新检测”，或在浏览器打开 chrome://inspect/#remote-debugging（Edge 为 edge://inspect/#remote-debugging）勾选允许远程调试后重试，或直接粘贴 SESSDATA"
                );
            } else if report
                .probes
                .iter()
                .any(|p| matches!(p.state, ProbeState::Failed(_)))
            {
                account.login = LoginState::Unknown("浏览器 Cookie 读取失败".into());
                account.detail = summary;
            } else {
                account.login = LoginState::NotLoggedIn;
                account.detail = format!("未配置登录态（匿名）；浏览器探测：{summary}");
            }
        }
    }

    SessionStatus {
        checking: false,
        browsers,
        bilibili: account,
        checked_at: now_ts(),
    }
}

/// 单个站点的登录凭据字段说明
pub struct SiteTokenHint {
    pub site_label: &'static str,
    extractor_prefixes: &'static [&'static str],
    host_keywords: &'static [&'static str],
    /// 可粘贴的字段及角色，如 “SESSDATA（必需）”
    pub fields: &'static [&'static str],
    pub note: &'static str,
    pub how_to: &'static str,
}

/// 各视频网站需要粘贴的登录字段（解析后按站点单独说明，设置页列出完整清单）
pub const SITE_TOKEN_HINTS: &[SiteTokenHint] = &[
    SiteTokenHint {
        site_label: "哔哩哔哩",
        extractor_prefixes: &["bilibili", "bililive"],
        host_keywords: &["bilibili.com", "b23.tv"],
        fields: &["SESSDATA（必需）", "bili_jct（可选）", "DedeUserID（可选）"],
        note: "yt-dlp 通过 SESSDATA 判断登录态；大会员专属档位与番剧完整正片也依赖它。",
        how_to: "浏览器登录 bilibili.com → F12 → 应用（Application）→ Cookie → 复制 SESSDATA 的值，粘贴为 SESSDATA=值 即可。",
    },
    SiteTokenHint {
        site_label: "YouTube",
        extractor_prefixes: &["youtube"],
        host_keywords: &["youtube.com", "youtu.be"],
        fields: &["整份 cookies.txt（含 SID / HSID / SSID / APISID / SAPISID 等）"],
        note: "没有类似 SESSDATA 的单一字段，需整份 Cookie 才能识别登录态（年龄限制、会员视频）。",
        how_to: "用浏览器扩展导出 youtube.com 的 cookies.txt 全文粘贴，或在设置里改用“从浏览器读取”。",
    },
    SiteTokenHint {
        site_label: "X（Twitter）",
        extractor_prefixes: &["twitter"],
        host_keywords: &["twitter.com", "x.com"],
        fields: &["auth_token（必需）", "ct0（必需）"],
        note: "yt-dlp 用 auth_token 判断登录态，用 ct0 生成 x-csrf-token。",
        how_to: "浏览器登录 x.com → F12 → 应用 → Cookie → 分别复制 auth_token 与 ct0，粘贴为 auth_token=...; ct0=...。",
    },
    SiteTokenHint {
        site_label: "Instagram",
        extractor_prefixes: &["instagram"],
        host_keywords: &["instagram.com"],
        fields: &["sessionid（必需）", "csrftoken（可选）"],
        note: "yt-dlp 通过 sessionid 判断登录态。",
        how_to: "浏览器登录 instagram.com → F12 → 应用 → Cookie → 复制 sessionid，粘贴为 sessionid=...。",
    },
    SiteTokenHint {
        site_label: "TikTok",
        extractor_prefixes: &["tiktok"],
        host_keywords: &["tiktok.com"],
        fields: &["sid_tt（必需）", "s_v_web_id（可选）"],
        note: "yt-dlp 通过 sid_tt 判断登录态。",
        how_to: "浏览器登录 tiktok.com → F12 → 应用 → Cookie → 复制 sid_tt，粘贴为 sid_tt=...。",
    },
    SiteTokenHint {
        site_label: "抖音",
        extractor_prefixes: &["douyin"],
        host_keywords: &["douyin.com", "iesdouyin.com"],
        fields: &["整份 Cookie（常见 sessionid / sessionid_ss / ttwid）"],
        note: "yt-dlp 没有抖音单一必需字段；遇到登录或风控限制时请粘贴 douyin.com 的整份 Cookie。",
        how_to: "浏览器登录 douyin.com → F12 → 网络 → 复制任意请求的 Cookie 请求头整段粘贴。",
    },
    SiteTokenHint {
        site_label: "小红书",
        extractor_prefixes: &["xiaohongshu"],
        host_keywords: &["xiaohongshu.com", "xhslink.com"],
        fields: &["web_session（常见登录字段）"],
        note: "yt-dlp 未固定校验单字段；遇到登录受限时粘贴 web_session 或整份 Cookie。",
        how_to: "浏览器登录 xiaohongshu.com → F12 → 应用 → Cookie → 复制 web_session，粘贴为 web_session=...。",
    },
    SiteTokenHint {
        site_label: "微博",
        extractor_prefixes: &["weibo"],
        host_keywords: &["weibo.com", "weibo.cn"],
        fields: &["SUB（常见登录字段）", "SUBP（可选）"],
        note: "yt-dlp 会自动获取访客 Cookie；如需登录态可粘贴 SUB。",
        how_to: "浏览器登录 weibo.com → F12 → 应用 → Cookie → 复制 SUB，粘贴为 SUB=...。",
    },
];

fn host_matches(host: &str, keyword: &str) -> bool {
    host == keyword || host.ends_with(&format!(".{keyword}"))
}

/// 按提取器名或链接域名查找站点登录字段说明
pub fn token_hint_for(webpage_url: &str, extractor_key: &str) -> Option<&'static SiteTokenHint> {
    let key = extractor_key.trim().to_ascii_lowercase();
    let host = url_host(webpage_url).unwrap_or_default();
    SITE_TOKEN_HINTS.iter().find(|h| {
        h.extractor_prefixes
            .iter()
            .any(|p| !key.is_empty() && key.starts_with(p))
            || (!host.is_empty() && h.host_keywords.iter().any(|k| host_matches(&host, k)))
    })
}

/// 常见站点域名与名称（粘贴 URL 后即时展示站点名，不触发解析）
const COMMON_SITE_DOMAINS: &[(&str, &str)] = &[
    ("acfun.cn", "AcFun"),
    ("ixigua.com", "西瓜视频"),
    ("iqiyi.com", "爱奇艺"),
    ("youku.com", "优酷"),
    ("v.qq.com", "腾讯视频"),
    ("mgtv.com", "芒果TV"),
    ("zhihu.com", "知乎"),
    ("huya.com", "虎牙"),
    ("douyu.com", "斗鱼"),
    ("cctv.com", "央视网"),
    ("music.163.com", "网易云音乐"),
    ("y.qq.com", "QQ 音乐"),
    ("ximalaya.com", "喜马拉雅"),
    ("vimeo.com", "Vimeo"),
    ("twitch.tv", "Twitch"),
    ("reddit.com", "Reddit"),
    ("facebook.com", "Facebook"),
    ("dailymotion.com", "Dailymotion"),
    ("pinterest.com", "Pinterest"),
    ("snapchat.com", "Snapchat"),
    ("linkedin.com", "LinkedIn"),
    ("ted.com", "TED"),
    ("soundcloud.com", "SoundCloud"),
    ("bandcamp.com", "Bandcamp"),
    ("nicovideo.jp", "NicoNico"),
];

/// 按链接域名识别站点名称；未收录的域名回退为域名本身，直接媒体直链返回“直接媒体链接”
pub fn site_label_for_url(url: &str) -> Option<String> {
    let u = url.trim();
    let host = url_host(u)?;
    if let Some(h) = token_hint_for(u, "") {
        return Some(h.site_label.to_string());
    }
    if let Some((_, label)) = COMMON_SITE_DOMAINS
        .iter()
        .find(|(domain, _)| host_matches(&host, domain))
    {
        return Some((*label).to_string());
    }
    let path = u
        .split(|c| c == '?' || c == '#')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if [
        ".mp4", ".webm", ".m3u8", ".mpd", ".flv", ".mkv", ".mov", ".m4a", ".mp3",
    ]
    .iter()
    .any(|ext| path.ends_with(ext))
    {
        return Some("直接媒体链接".to_string());
    }
    Some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessdata_from_plain_cookie_string() {
        let s = "SESSDATA=abc%2C123; bili_jct=xyz; DedeUserID=1";
        assert_eq!(extract_sessdata(s).as_deref(), Some("abc%2C123"));
        let with_prefix = "Cookie: bili_jct=xyz; SESSDATA=def";
        assert_eq!(extract_sessdata(with_prefix).as_deref(), Some("def"));
        assert!(extract_sessdata("bili_jct=xyz").is_none());
        assert!(extract_sessdata("").is_none());
    }

    #[test]
    fn sessdata_from_netscape_cookies_txt() {
        let raw = "# Netscape HTTP Cookie File\n.bilibili.com\tTRUE\t/\tFALSE\t2147483647\tSESSDATA\tval_123\n.bilibili.com\tTRUE\t/\tTRUE\t2147483647\tbili_jct\tabc\n";
        assert_eq!(extract_sessdata(raw).as_deref(), Some("val_123"));
    }

    #[test]
    fn nav_parse_logged_in_with_vip() {
        let body = r#"{"code":0,"message":"0","data":{"isLogin":true,"uname":"测试用户","mid":123,"vipStatus":1,"vip_label":{"text":"年度大会员"}}}"#;
        let acc = parse_nav(body).unwrap();
        assert_eq!(
            acc.login,
            LoginState::LoggedIn {
                uname: "测试用户".into()
            }
        );
        assert_eq!(acc.vip_label.as_deref(), Some("年度大会员"));
    }

    #[test]
    fn nav_parse_logged_in_without_vip() {
        let body = r#"{"code":0,"message":"0","data":{"isLogin":true,"uname":"普通用户","vipStatus":0}}"#;
        let acc = parse_nav(body).unwrap();
        assert!(matches!(acc.login, LoginState::LoggedIn { .. }));
        assert!(acc.vip_label.is_none());
    }

    #[test]
    fn nav_parse_not_logged_in() {
        let body = r#"{"code":-101,"message":"账号未登录","data":{"isLogin":false}}"#;
        let acc = parse_nav(body).unwrap();
        assert_eq!(acc.login, LoginState::NotLoggedIn);
        assert!(acc.vip_label.is_none());
        let other = r#"{"code":-400,"message":"请求错误"}"#;
        assert!(parse_nav(other).is_err());
        assert!(parse_nav("not json").is_err());
    }

    #[test]
    fn browser_kind_mapping() {
        assert_eq!(BrowserKind::from_id("edge"), Some(BrowserKind::Edge));
        assert_eq!(BrowserKind::from_id("Chrome"), Some(BrowserKind::Chrome));
        assert_eq!(BrowserKind::from_id("firefox"), Some(BrowserKind::Firefox));
        assert_eq!(BrowserKind::from_id("none"), None);
        assert_eq!(detect_browsers().len(), 3);
    }

    #[test]
    fn token_hint_matches_site() {
        let h = token_hint_for(
            "https://www.bilibili.com/bangumi/play/ep3854829",
            "BiliBiliBangumi",
        )
        .unwrap();
        assert_eq!(h.site_label, "哔哩哔哩");
        assert!(h.fields[0].contains("SESSDATA"));
        assert_eq!(
            token_hint_for("https://www.bilibili.com/video/BV1VxU8zmEXE/", "BiliBili")
                .unwrap()
                .site_label,
            "哔哩哔哩"
        );
        assert_eq!(
            token_hint_for("https://www.youtube.com/watch?v=1", "Youtube")
                .unwrap()
                .site_label,
            "YouTube"
        );
        assert_eq!(
            token_hint_for("https://x.com/u/status/1", "Twitter")
                .unwrap()
                .site_label,
            "X（Twitter）"
        );
        assert_eq!(
            token_hint_for("https://www.douyin.com/video/123", "Douyin")
                .unwrap()
                .site_label,
            "抖音"
        );
        // 1. netflix.com 末尾的 x.com 不能误命中 X（Twitter）
        assert!(token_hint_for("https://www.netflix.com/watch/1", "Generic").is_none());
        assert!(token_hint_for("https://example.com/v", "Generic").is_none());
        // 2. 提取器名为空时按域名匹配
        assert_eq!(
            token_hint_for("https://www.bilibili.com/video/BV1/", "")
                .unwrap()
                .site_label,
            "哔哩哔哩"
        );
    }

    #[test]
    fn site_label_for_url_by_host() {
        assert_eq!(
            site_label_for_url("https://www.bilibili.com/bangumi/play/ep3854829").as_deref(),
            Some("哔哩哔哩")
        );
        assert_eq!(
            site_label_for_url("https://www.youtube.com/watch?v=1").as_deref(),
            Some("YouTube")
        );
        assert_eq!(
            site_label_for_url("https://x.com/u/status/1").as_deref(),
            Some("X（Twitter）")
        );
        assert_eq!(
            site_label_for_url("https://www.acfun.cn/v/ac1").as_deref(),
            Some("AcFun")
        );
        assert_eq!(
            site_label_for_url("https://cdn.example.com/a/video.mp4?token=1").as_deref(),
            Some("直接媒体链接")
        );
        assert_eq!(
            site_label_for_url("https://www.some-unknown-site.com/v/1").as_deref(),
            Some("www.some-unknown-site.com")
        );
        assert!(site_label_for_url("not a url").is_none());
    }

    #[test]
    fn bilibili_url_detection() {
        assert!(is_bilibili_url(
            "https://www.bilibili.com/bangumi/play/ep3854829"
        ));
        assert!(is_bilibili_url("https://b23.tv/abc"));
        assert!(!is_bilibili_url("https://www.youtube.com/watch?v=1"));
        assert!(!is_bilibili_url("not a url"));
        assert!(!is_bilibili_url("https://evilbilibili.com/v/1"));
    }

    #[test]
    fn effective_settings_injects_auto_login_for_bilibili() {
        let base = Settings::default();
        let active = ActiveLogin {
            browser: BrowserKind::Chrome,
            cookie_line: "SESSDATA=abc%2C123; bili_jct=xyz".into(),
            uname: "测试用户".into(),
            vip_label: Some("年度大会员".into()),
        };
        let eff = effective_settings(
            &base,
            "https://www.bilibili.com/bangumi/play/ep3854829",
            Some(&active),
        );
        assert_eq!(eff.cookies_paste, "SESSDATA=abc%2C123; bili_jct=xyz");
        assert_eq!(eff.browser, "none");
        let eff2 = effective_settings(&base, "https://www.youtube.com/watch?v=1", Some(&active));
        assert!(eff2.cookies_paste.is_empty());
        let mut pasted = base.clone();
        pasted.cookies_paste = "SESSDATA=explicit".into();
        let eff3 = effective_settings(
            &pasted,
            "https://www.bilibili.com/video/BV1/",
            Some(&active),
        );
        assert_eq!(eff3.cookies_paste, "SESSDATA=explicit");
    }

    #[test]
    fn effective_settings_avoids_locked_chromium_browser() {
        let mut base = Settings::default();
        base.browser = "chrome".into();
        let eff = effective_settings(&base, "https://example.com/v", None);
        if is_running(BrowserKind::Chrome) {
            assert_eq!(eff.browser, "none");
        } else {
            assert_eq!(eff.browser, "chrome");
        }
    }

    #[test]
    fn probe_report_summary_text() {
        let report = ProbeReport {
            probes: vec![
                BrowserProbe {
                    kind: BrowserKind::Edge,
                    label: "Microsoft Edge",
                    state: ProbeState::Locked,
                },
                BrowserProbe {
                    kind: BrowserKind::Chrome,
                    label: "Google Chrome",
                    state: ProbeState::NotLoggedIn,
                },
                BrowserProbe {
                    kind: BrowserKind::Firefox,
                    label: "Mozilla Firefox",
                    state: ProbeState::NotInstalled,
                },
            ],
            active: None,
        };
        let s = report.summary();
        assert!(s.contains("Microsoft Edge：正在运行，Cookie 数据库被占用"));
        assert!(s.contains("Google Chrome：未登录 B 站"));
        assert!(s.contains("Mozilla Firefox：未安装"));
        let logged = BrowserProbe {
            kind: BrowserKind::Chrome,
            label: "Google Chrome",
            state: ProbeState::LoggedIn {
                uname: "测试用户".into(),
                vip_label: Some("年度大会员".into()),
            },
        };
        assert!(logged.text().contains("已登录（测试用户） · 年度大会员"));
    }

    #[test]
    fn bilibili_cookie_line_collects_sessdata_and_jct() {
        let cookies = vec![
            cdp::CookieEntry {
                domain: ".bilibili.com".into(),
                name: "SESSDATA".into(),
                value: "s1".into(),
            },
            cdp::CookieEntry {
                domain: ".bilibili.com".into(),
                name: "bili_jct".into(),
                value: "j1".into(),
            },
            cdp::CookieEntry {
                domain: ".bilibili.com".into(),
                name: "buvid3".into(),
                value: "b3".into(),
            },
            cdp::CookieEntry {
                domain: "www.example.com".into(),
                name: "other".into(),
                value: "o".into(),
            },
            cdp::CookieEntry {
                domain: ".bilibili.com".into(),
                name: "SESSDATA".into(),
                value: "dup".into(),
            },
        ];
        let line = bilibili_cookie_line(&cookies).unwrap();
        assert_eq!(line, "SESSDATA=s1; bili_jct=j1; buvid3=b3");
        let none = bilibili_cookie_line(&[cdp::CookieEntry {
            domain: ".bilibili.com".into(),
            name: "bili_jct".into(),
            value: "j".into(),
        }]);
        assert!(none.is_none());
    }
}