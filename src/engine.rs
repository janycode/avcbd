use crate::cookies;
use crate::models::{Analysis, Event, Settings, StreamPlan, Task, TaskStatus, Tools};
use crate::store::TaskStore;
use crate::util::*;
use crate::variants;
use serde_json::Value;
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const PROGRESS_TEMPLATE: &str = "download:AVPROG|%(info.format_id)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|%(progress.fragment_index)s|%(progress.fragment_count)s";

pub fn base_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    if std::env::var("ANYVIDEO_NO_HIDE").is_err() {
        hide_console(&mut cmd);
    }
    cmd.env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::null());
    cmd
}

fn push_cookie_proxy_args(
    args: &mut Vec<String>,
    settings: &Settings,
    url: &str,
    data_dir: &Path,
) -> Result<(), String> {
    args.extend(cookies::cookie_args(settings, url, data_dir)?);
    let proxy = settings.proxy.trim();
    if !proxy.is_empty() {
        args.push("--proxy".into());
        args.push(proxy.into());
    }
    Ok(())
}

pub fn wait_timeout(
    child: &mut std::process::Child,
    secs: u64,
) -> Result<std::process::ExitStatus, String> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Ok(st),
            Ok(None) => {
                if start.elapsed() > Duration::from_secs(secs) {
                    return Err(format!("操作超时（超过 {secs} 秒）"));
                }
                thread::sleep(Duration::from_millis(80));
            }
            Err(e) => return Err(format!("等待进程结束失败：{e}")),
        }
    }
}

pub fn site_name(extractor_key: &str) -> String {
    let k = extractor_key.to_ascii_lowercase();
    let name = match k.as_str() {
        "bilibili" | "bililive" | "bilibilibangumi" => "哔哩哔哩",
        "youtube" | "youtubetab" | "youtubemusic" => "YouTube",
        "douyin" => "抖音",
        "tiktok" => "TikTok",
        "twitter" => "X（Twitter）",
        "instagram" => "Instagram",
        "weibo" => "微博",
        "xiaohongshu" => "小红书",
        "kuaishou" => "快手",
        "youku" => "优酷",
        "iqiyi" => "爱奇艺",
        "tencent" | "wetv" => "腾讯视频",
        "mgtv" => "芒果TV",
        "vimeo" => "Vimeo",
        "twitch" | "twitchclips" | "twitchvod" => "Twitch",
        "facebook" => "Facebook",
        "reddit" => "Reddit",
        "generic" | "http" | "" => "直接链接",
        _ => return extractor_key.to_string(),
    };
    name.to_string()
}

/// 把 yt-dlp 的 stderr/stdout 转成用户能看懂的错误提示
pub fn friendly_error(stderr: &str, stdout: &str) -> String {
    let combined = format!("{stderr}\n{stdout}");
    let mut last_err: Option<String> = None;
    for line in combined.lines() {
        let l = line.trim();
        if let Some(pos) = l.find("ERROR:") {
            let msg = l[pos + 6..].trim();
            if !msg.is_empty() {
                last_err = Some(msg.to_string());
            }
        }
    }
    let raw = last_err.unwrap_or_else(|| {
        stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("未知错误")
            .trim()
            .to_string()
    });
    let low = raw.to_ascii_lowercase();
    if (low.contains("could not copy") && low.contains("cookie"))
        || low.contains("could not decrypt")
    {
        "无法读取浏览器登录态（Cookie 数据库被占用或受系统加密）：请关闭浏览器后重试，或改用「粘贴 Cookie」".into()
    } else if low.contains("unsupported url") {
        "无法识别该链接：当前引擎不支持这个站点或链接格式".into()
    } else if low.contains("sign in")
        || low.contains("log in")
        || low.contains("login required")
        || low.contains("use --cookies")
        || low.contains("members-only")
        || low.contains("premium")
        || (low.contains("cookie") && low.contains("authentication"))
    {
        "需要登录后才能获取该内容：请到「设置」导入浏览器登录态或粘贴 Cookie 后重试".into()
    } else if low.contains("requested format is not available") {
        "所选画质档位当前不可用（登录态可能已失效），请重新解析后选择其他档位".into()
    } else if low.contains("not available in your country")
        || low.contains("geo restrict")
        || low.contains("blocked it in your country")
    {
        "该视频在当前网络地区不可用".into()
    } else if low.contains("private video") || low.contains("this video is private") {
        "该视频为私密视频，无法访问".into()
    } else if low.contains("video unavailable")
        || low.contains("removed by")
        || low.contains("404")
        || low.contains("not found")
        || low.contains("have been deleted")
        || low.contains("does not exist")
    {
        "视频不存在或已被删除/下架".into()
    } else if low.contains("timed out")
        || low.contains("unable to download webpage")
        || low.contains("connection")
        || low.contains("network")
        || low.contains("getaddrinfo")
        || low.contains("ssl")
        || low.contains("proxy")
    {
        "网络请求失败：请检查网络连接，或在「设置」中配置可用的代理".into()
    } else if low.contains("drm") {
        "该视频受 DRM 保护，无法下载".into()
    } else if low.contains("playlist") {
        "该链接是播放列表/合集，当前版本只支持单个视频链接".into()
    } else {
        format!("引擎报错：{}", truncate(&raw, 220))
    }
}

/// B 站番剧合集（/bangumi/play/ss<季 id>）定位到的当前话与合集信息
#[derive(Clone, Debug, PartialEq)]
pub struct BiliSeason {
    pub season_id: String,
    pub title: String,
    pub total: usize,
    pub ep_id: String,
    pub ep_index: String,
    pub ep_title: String,
    pub ep_url: String,
}

impl BiliSeason {
    /// 解析合集链接时展示给用户的提示
    pub fn notice(&self) -> String {
        let series = if self.title.trim().is_empty() {
            "B 站番剧合集".to_string()
        } else {
            format!("B 站番剧合集《{}》", self.title.trim())
        };
        let idx = self.ep_index.trim();
        let t = self.ep_title.trim();
        let ep_label = match (idx.is_empty(), t.is_empty()) {
            (false, false) => format!("第 {idx} 话《{t}》"),
            (false, true) => format!("第 {idx} 话"),
            (true, false) => format!("《{t}》"),
            (true, true) => "最新一话".to_string(),
        };
        format!(
            "该链接是 {series}（共 {} 话），已自动定位到最新一话：{ep_label}（ep{}）；要看其他话请粘贴对应的单话链接（…/bangumi/play/ep…）。",
            self.total, self.ep_id
        )
    }
}

/// 番剧剧集条目（来自 B 站剧集接口的 episodes 数组）
#[derive(Clone, Debug, PartialEq)]
pub struct SeasonEpisodeInfo {
    pub id: String,
    /// 集数序号（接口字段 title，如 "205"）
    pub index: String,
    /// 长标题（接口字段 long_title，如 "慕兰之战29"）
    pub title: String,
    pub share_url: String,
}

/// 识别 B 站番剧合集链接（/bangumi/play/ss<季 id>），返回季 id
pub fn bilibili_season_id(url: &str) -> Option<String> {
    let lower = url.trim().to_ascii_lowercase();
    if !lower.contains("bilibili.com") {
        return None;
    }
    let marker = "/bangumi/play/ss";
    let idx = lower.find(marker)?;
    let rest = &lower[idx + marker.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        Some(digits)
    }
}

/// 构造单话链接：优先用接口返回的 share_url，不合法时用 ep id 拼
pub fn bilibili_ep_url(ep_id: &str, share_url: &str) -> String {
    let s = share_url.trim();
    if s.to_ascii_lowercase()
        .contains("bilibili.com/bangumi/play/ep")
    {
        s.to_string()
    } else {
        format!("https://www.bilibili.com/bangumi/play/ep{ep_id}")
    }
}

fn value_to_id(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn episode_from_value(v: &Value) -> Option<SeasonEpisodeInfo> {
    let id = value_to_id(v.get("id")?)?;
    let text = |key: &str| -> String {
        v.get(key)
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    Some(SeasonEpisodeInfo {
        id,
        index: text("title"),
        title: text("long_title"),
        share_url: text("share_url"),
    })
}

/// 解析 `pgc/web/season/section` 接口 JSON 的正片列表（main_section.episodes）
pub fn episodes_from_section_json(json: &str) -> Option<Vec<SeasonEpisodeInfo>> {
    let v: Value = serde_json::from_str(json).ok()?;
    let eps = v
        .get("result")?
        .get("main_section")?
        .get("episodes")?
        .as_array()?;
    let list: Vec<SeasonEpisodeInfo> = eps.iter().filter_map(episode_from_value).collect();
    if list.is_empty() {
        None
    } else {
        Some(list)
    }
}

/// 解析 `pgc/view/web/season` 接口 JSON 的 episodes 列表（含正片与预告等，用在 section 接口失败时的回退）
pub fn episodes_from_view_json(json: &str) -> Option<Vec<SeasonEpisodeInfo>> {
    let v: Value = serde_json::from_str(json).ok()?;
    let eps = v.get("result")?.get("episodes")?.as_array()?;
    let list: Vec<SeasonEpisodeInfo> = eps.iter().filter_map(episode_from_value).collect();
    if list.is_empty() {
        None
    } else {
        Some(list)
    }
}

/// 从 `pgc/view/web/season` 的 new_ep 字段取「当前最新一话」：(ep_id, 集数序号)。
/// B 站合集播放页默认打开的就是这一话（进行中的番剧会指到最新已播出的一话，而不是预告或第一话）。
pub fn new_ep_from_view_json(json: &str) -> Option<(String, String)> {
    let v: Value = serde_json::from_str(json).ok()?;
    let ne = v.get("result")?.get("new_ep")?;
    let id = value_to_id(ne.get("id")?)?;
    let index = match ne.get("title") {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    Some((id, index))
}

/// 从 `pgc/view/web/season` 接口 JSON 中取合集名
pub fn season_title_from_view_json(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    let t = v
        .get("result")?
        .get("season_title")?
        .as_str()?
        .trim()
        .to_string();
    if t.is_empty() {
        None
    } else {
        Some(t)
    }
}

/// 决定合集链接对应的是哪一话：
/// 1) 优先用接口的 new_ep（B 站页面默认打开的最新一话，如 ss28747 → 第 205 话 ep3854829）；
/// 2) 没有 new_ep 时取正片列表最后一话（最新一话）；
/// 3) 列表里能找到 new_ep 对应条目时用条目的集数 / 长标题 / share_url 补全，找不到则用 new_ep 自身字段。
pub fn pick_bilibili_season_episode(
    main_episodes: &[SeasonEpisodeInfo],
    new_ep: Option<&(String, String)>,
) -> Option<SeasonEpisodeInfo> {
    if let Some((nid, nindex)) = new_ep {
        if let Some(found) = main_episodes.iter().find(|e| &e.id == nid) {
            return Some(found.clone());
        }
        return Some(SeasonEpisodeInfo {
            id: nid.clone(),
            index: nindex.clone(),
            title: String::new(),
            share_url: String::new(),
        });
    }
    main_episodes.last().cloned()
}

fn http_get_json(url: &str, cookie_header: Option<&str>) -> Result<Value, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(15))
        .redirects(3)
        .build();
    let mut req = agent
        .get(url)
        .set(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .set("Referer", "https://www.bilibili.com/");
    if let Some(c) = cookie_header {
        req = req.set("Cookie", c);
    }
    let resp = req.call().map_err(|e| format!("请求失败：{e}"))?;
    let text = resp.into_string().map_err(|e| format!("读取响应失败：{e}"))?;
    serde_json::from_str::<Value>(&text).map_err(|e| format!("响应不是有效 JSON：{e}"))
}

/// 展开 b23.tv 短链，拿到最终跳转地址
fn expand_b23_link(url: &str) -> Option<String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(12))
        .redirects(5)
        .build();
    let resp = agent
        .get(url)
        .set(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .call()
        .ok()?;
    Some(resp.get_url().to_string())
}

/// 从设置里取接口用的短 Cookie 头：只保留 SESSDATA / bili_jct / DedeUserID 等关键项。
/// 浏览器导出的整串 Cookie 可能长达数 KB（上百个字段），直接放进请求头会被 B 站接口 400 拒绝。
fn cookie_header_from_settings(settings: &Settings) -> Option<String> {
    let p = settings.cookies_paste.trim();
    if p.is_empty() {
        return None;
    }
    let keep = ["SESSDATA", "bili_jct", "DedeUserID", "DedeUserID__ckMd5"];
    let mut out: Vec<String> = Vec::new();
    if p.contains('\t') {
        // Netscape cookies.txt 格式：domain\tflag\tpath\tsecure\texpiry\tname\tvalue
        for line in p.lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 7 && keep.contains(&cols[5]) {
                out.push(format!("{}={}", cols[5], cols[6]));
            }
        }
    } else {
        let p = p
            .strip_prefix("Cookie:")
            .or_else(|| p.strip_prefix("cookie:"))
            .unwrap_or(p);
        for seg in p.split(';') {
            if let Some((k, v)) = seg.trim().split_once('=') {
                let k = k.trim();
                if keep.contains(&k) {
                    out.push(format!("{k}={}", v.trim()));
                }
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out.join("; "))
    }
}

/// 把 B 站番剧合集（ss）解析为「当前最新一话」的 ep 链接与合集信息。
/// yt-dlp 2026.12.12 的 BiliBiliBangumiSeason 只从页面的 ld+json 块取信息：带 Cookie 时 B 站返回新版页面不含该块，
/// 会直接报 “Unable to extract info”；匿名请求虽然能过，但会把整季几百话逐话枚举，非常慢且不符合单视频模型。
/// 这里改为查官方剧集接口（section 取正片列表、view 取合集名与 new_ep），按 B 站合集页默认打开的最新一话定位 ep 链接，
/// 再按单话（ep）链接走正常的 yt-dlp 解析。
pub fn resolve_bilibili_season(
    season_id: &str,
    cookie_header: Option<&str>,
) -> Result<BiliSeason, String> {
    let section_url = format!(
        "https://api.bilibili.com/pgc/web/season/section?season_id={season_id}"
    );
    let view_url = format!("https://api.bilibili.com/pgc/view/web/season?season_id={season_id}");
    let main_episodes: Vec<SeasonEpisodeInfo> = match http_get_json(&section_url, cookie_header) {
        Ok(v) => episodes_from_section_json(&v.to_string()).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let mut season_title: Option<String> = None;
    let mut new_ep: Option<(String, String)> = None;
    let mut view_episodes: Vec<SeasonEpisodeInfo> = Vec::new();
    if let Ok(v) = http_get_json(&view_url, cookie_header) {
        let text = v.to_string();
        season_title = season_title_from_view_json(&text);
        new_ep = new_ep_from_view_json(&text);
        view_episodes = episodes_from_view_json(&text).unwrap_or_default();
    }
    let main_len = main_episodes.len();
    let list = if main_len > 0 {
        main_episodes
    } else {
        view_episodes
    };
    let Some(target) = pick_bilibili_season_episode(&list, new_ep.as_ref()) else {
        return Err(format!(
            "无法解析该 B 站番剧合集（ss{season_id}）：剧集列表接口没有返回可用的剧集"
        ));
    };
    // 正片总数：优先正片列表长度；拿不到正片列表时用最新一话的集数序号；再不行退为列表条数
    let total = if main_len > 0 {
        main_len
    } else {
        target
            .index
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .unwrap_or(list.len())
    };
    let ep_url = bilibili_ep_url(&target.id, &target.share_url);
    Ok(BiliSeason {
        season_id: season_id.to_string(),
        title: season_title.unwrap_or_default(),
        total,
        ep_id: target.id,
        ep_index: target.index,
        ep_title: target.title,
        ep_url,
    })
}

/// 调用 yt-dlp 解析 URL（metadata only）
pub fn analyze(
    url: &str,
    tools: &Tools,
    settings: &Settings,
    data_dir: &Path,
) -> Result<Analysis, String> {
    let yt = tools.yt_dlp.as_ref().ok_or_else(|| {
        "下载引擎尚未就绪（缺少 yt-dlp），请稍候或到「设置」检查下载引擎".to_string()
    })?;
    let url = url.trim();
    // 1. B 站番剧合集（ss…）链接：先定位到正片第一话再按单话解析（含 b23.tv 短链展开）
    let mut season_id = bilibili_season_id(url);
    if season_id.is_none() && url.to_ascii_lowercase().contains("b23.tv") {
        if let Some(expanded) = expand_b23_link(url) {
            season_id = bilibili_season_id(&expanded);
        }
    }
    if let Some(sid) = season_id {
        let cookie_header = cookie_header_from_settings(settings);
        let season = resolve_bilibili_season(&sid, cookie_header.as_deref())?;
        let mut analysis = analyze_with_yt(&season.ep_url, yt, settings, data_dir)?;
        let notice = season.notice();
        analysis.notice = Some(match analysis.notice.take() {
            Some(existing) if !existing.is_empty() => format!("{notice} {existing}"),
            _ => notice,
        });
        return Ok(analysis);
    }
    analyze_with_yt(url, yt, settings, data_dir)
}

fn analyze_with_yt(
    url: &str,
    yt: &Path,
    settings: &Settings,
    data_dir: &Path,
) -> Result<Analysis, String> {
    let mut args: Vec<String> = vec![
        "--ignore-config".into(),
        "--no-playlist".into(),
        "-J".into(),
        "--socket-timeout".into(),
        "20".into(),
        "--retries".into(),
        "2".into(),
    ];
    push_cookie_proxy_args(&mut args, settings, url, data_dir)?;
    args.push(url.to_string());

    let mut cmd = base_command(yt);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("无法启动 yt-dlp：{e}"))?;
    let mut stdout = child.stdout.take().ok_or("无法读取 yt-dlp 输出")?;
    let mut stderr = child.stderr.take().ok_or("无法读取 yt-dlp 错误输出")?;
    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).to_string()
    });
    let status = match wait_timeout(&mut child, 90) {
        Ok(s) => s,
        Err(e) => {
            let _ = child.kill();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err(e);
        }
    };
    let out_buf = out_handle.join().unwrap_or_default();
    let err_text = err_handle.join().unwrap_or_default();
    let out_text = String::from_utf8_lossy(&out_buf).to_string();
    if !status.success() {
        return Err(friendly_error(&err_text, &out_text));
    }
    let mut analysis = build_analysis(url, &out_text)?;
    // 保留 yt-dlp 的试看警告，成功解析时也要提示给界面
    analysis.notice = preview_notice_from_stderr(&err_text);
    Ok(analysis)
}

pub fn build_analysis(url: &str, json_text: &str) -> Result<Analysis, String> {
    let trimmed = json_text.trim();
    if trimmed.is_empty() {
        return Err("引擎没有返回任何数据，请稍后重试".into());
    }
    let mut root: Value =
        serde_json::from_str(trimmed).map_err(|e| format!("解析引擎返回数据失败：{e}"))?;
    let has_formats = root
        .get("formats")
        .and_then(|f| f.as_array())
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    if !has_formats {
        if let Some(entries) = root.get("entries").and_then(|e| e.as_array()) {
            match entries.iter().find(|x| x.get("formats").is_some()) {
                Some(first) => root = first.clone(),
                None => return Err("该链接是播放列表/合集，当前版本只支持单个视频链接".into()),
            }
        }
    }
    let variants = variants::build_variants(&root);
    if variants.is_empty() {
        return Err("未找到可下载的媒体格式（可能是直播、付费内容或需要登录）".into());
    }
    let extractor_key = root
        .get("extractor_key")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let webpage_url = root
        .get("webpage_url")
        .and_then(|v| v.as_str())
        .unwrap_or(url)
        .to_string();
    let is_bilibili = extractor_key.eq_ignore_ascii_case("bilibili")
        || webpage_url.to_ascii_lowercase().contains("bilibili.com");
    let site = site_name(&extractor_key);
    let title = root
        .get("title")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("未命名视频")
        .to_string();
    let uploader = ["uploader", "channel", "creator"]
        .iter()
        .find_map(|k| {
            root.get(*k)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("")
        .to_string();
    let duration = root.get("duration").and_then(|v| v.as_f64());
    let video_id = root
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let thumbnail_url = root
        .get("thumbnail")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| {
            root.get("thumbnails")
                .and_then(|t| t.as_array())
                .and_then(|a| a.last())
                .and_then(|t| t.get("url"))
                .and_then(|u| u.as_str())
                .map(|s| s.to_string())
        });
    let view_count = root.get("view_count").and_then(|v| v.as_u64());
    let upload_date = root
        .get("upload_date")
        .and_then(|v| v.as_str())
        .and_then(format_upload_date);
    let width = root
        .get("width")
        .and_then(|v| v.as_u64())
        .map(|x| x as u32)
        .or_else(|| variants.first().and_then(|v| v.width));
    let height = root
        .get("height")
        .and_then(|v| v.as_u64())
        .map(|x| x as u32)
        .or_else(|| variants.first().and_then(|v| v.height));
    let best_height = variants.first().and_then(|v| v.height);
    Ok(Analysis {
        url: url.to_string(),
        webpage_url,
        video_id,
        title,
        uploader,
        duration,
        extractor_key,
        site,
        thumbnail_url,
        view_count,
        upload_date,
        width,
        height,
        variants,
        selected: 0,
        is_bilibili,
        best_height,
        notice: None,
    })
}

/// 把 yt-dlp 的“仅试看片段”警告转成用户提示（成功解析路径使用）
pub fn preview_notice_from_stderr(stderr: &str) -> Option<String> {
    let hit = stderr
        .lines()
        .any(|l| l.contains("Only preview format is available"));
    if !hit {
        return None;
    }
    Some(
        "当前只解析到试看片段：完整正片与更高画质需要大会员登录态，请在“设置”导入浏览器登录态或粘贴 Cookie 后重新解析。"
            .into(),
    )
}

// ============================ 下载 ============================

#[derive(Clone, Debug)]
pub struct DownloadJob {
    pub task_id: u64,
    pub url: String,
    pub format_selector: String,
    pub out_dir: PathBuf,
    pub out_base: String,
    pub streams: Vec<StreamPlan>,
}

#[derive(Debug, PartialEq)]
pub struct ProgLine {
    pub fid: String,
    pub down: f64,
    pub total: Option<f64>,
    pub speed: Option<f64>,
    pub eta: Option<f64>,
}

pub fn parse_avprog(rest: &str) -> Option<ProgLine> {
    let parts: Vec<&str> = rest.split('|').collect();
    if parts.len() < 8 {
        return None;
    }
    let fid = parts[0].trim().to_string();
    if fid.is_empty() {
        return None;
    }
    let down = parse_progress_num(parts[1]).unwrap_or(0.0).max(0.0);
    let total = parse_progress_num(parts[2])
        .or_else(|| parse_progress_num(parts[3]))
        .filter(|t| *t > 0.0);
    let speed = parse_progress_num(parts[4]).filter(|x| *x > 0.0);
    let eta = parse_progress_num(parts[5]).filter(|x| *x >= 0.0);
    let frag_i = parse_progress_num(parts[6]);
    let frag_n = parse_progress_num(parts[7]);
    let (down_adj, total_adj) = match (total, frag_i, frag_n) {
        (Some(t), _, _) => (down, Some(t)),
        (None, Some(i), Some(n)) if n > 0.0 => (i, Some(n)),
        _ => (down, None),
    };
    Some(ProgLine {
        fid,
        down: down_adj,
        total: total_adj,
        speed,
        eta,
    })
}

fn extract_quoted_path(line: &str) -> Option<String> {
    let start = line.find('"')?;
    let end = line.rfind('"')?;
    if end <= start + 1 {
        return None;
    }
    Some(line[start + 1..end].to_string())
}

fn find_output_file(dir: &Path, base: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let prefix = format!("{base}.");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with(&prefix) {
            continue;
        }
        let rest = &name[prefix.len()..];
        if rest.contains(".part")
            || rest.ends_with(".ytdl")
            || rest.ends_with(".temp")
            || rest.ends_with(".tmp")
        {
            continue;
        }
        if let Ok(md) = e.metadata() {
            if md.is_file() && md.len() > 0 {
                let t = md.modified().unwrap_or(std::time::UNIX_EPOCH);
                if best.as_ref().map(|(bt, _)| t > *bt).unwrap_or(true) {
                    best = Some((t, e.path()));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

fn with_task(store: &Arc<Mutex<TaskStore>>, id: u64, f: impl FnOnce(&mut Task)) {
    if let Ok(mut s) = store.lock() {
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
            f(t);
        }
    }
}

struct StreamProg {
    id: String,
    done: f64,
    total: Option<f64>,
}

fn upsert_stream(list: &mut Vec<StreamProg>, id: &str, done: f64, total: Option<f64>) {
    if let Some(s) = list.iter_mut().find(|s| s.id == id) {
        s.done = done;
        if total.is_some() {
            s.total = total;
        }
    } else {
        // 新流开始时，上一条流视为已完成
        if let Some(prev) = list.last_mut() {
            if let Some(t) = prev.total {
                prev.done = t;
            }
        }
        list.push(StreamProg {
            id: id.to_string(),
            done,
            total,
        });
    }
}

fn finalize(
    store: &Arc<Mutex<TaskStore>>,
    tx: &Option<Sender<Event>>,
    notify: &(dyn Fn() + Send + Sync),
    id: u64,
    status: TaskStatus,
    error: Option<String>,
    file_path: Option<String>,
    file_size: Option<u64>,
) {
    let mut title = String::new();
    if let Ok(mut s) = store.lock() {
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
            t.status = status;
            t.error = error.clone();
            t.file_path = file_path.clone();
            t.file_size = file_size;
            t.finished_at = Some(now_ts());
            t.speed_bps = None;
            t.eta_secs = None;
            t.pid = None;
            match status {
                TaskStatus::Done => {
                    t.progress = 1.0;
                    t.stage_text = "已完成".into();
                    if let Some(sz) = file_size {
                        t.downloaded = sz;
                        t.total = sz;
                    }
                }
                TaskStatus::Failed => t.stage_text = "下载失败".into(),
                TaskStatus::Canceled => t.stage_text = "已取消".into(),
                _ => {}
            }
            title = t.title.clone();
            s.prune();
            s.save_history();
        }
    }
    if let Some(sender) = tx {
        let detail = match status {
            TaskStatus::Done => file_size.map(|b| human_bytes(b as f64)).unwrap_or_default(),
            TaskStatus::Failed => error.unwrap_or_default(),
            _ => String::new(),
        };
        let _ = sender.send(Event::TaskFinished {
            id,
            title,
            status,
            detail,
        });
    }
    notify();
}

/// 下载线程主函数：启动 yt-dlp、解析进度、落盘任务状态并写历史。
#[allow(clippy::too_many_arguments)]
pub fn run_download(
    job: DownloadJob,
    tools: Tools,
    settings: Settings,
    data_dir: PathBuf,
    store: Arc<Mutex<TaskStore>>,
    tx: Option<Sender<Event>>,
    on_change: Option<Arc<dyn Fn() + Send + Sync>>,
) {
    let notify_arc: Arc<dyn Fn() + Send + Sync> = on_change.unwrap_or_else(|| Arc::new(|| {}));
    let notify: &(dyn Fn() + Send + Sync) = notify_arc.as_ref();
    let _ = fs::create_dir_all(&job.out_dir);

    let Some(yt) = tools.yt_dlp.clone() else {
        finalize(
            &store,
            &tx,
            notify,
            job.task_id,
            TaskStatus::Failed,
            Some("下载引擎尚未就绪（缺少 yt-dlp）".into()),
            None,
            None,
        );
        return;
    };

    let cancel_flag: Arc<AtomicBool> = {
        let mut flag = None;
        with_task(&store, job.task_id, |t| flag = t.cancel_flag.clone());
        flag.unwrap_or_else(|| Arc::new(AtomicBool::new(false)))
    };
    if cancel_flag.load(Ordering::SeqCst) {
        finalize(
            &store,
            &tx,
            notify,
            job.task_id,
            TaskStatus::Canceled,
            None,
            None,
            None,
        );
        return;
    }

    let mut args: Vec<String> = vec![
        "--ignore-config".into(),
        "--no-playlist".into(),
        "--no-warnings".into(),
        "--newline".into(),
        "--no-simulate".into(),
        "--continue".into(),
        "--no-overwrites".into(),
        "--concurrent-fragments".into(),
        "4".into(),
        "--socket-timeout".into(),
        "25".into(),
        "--retries".into(),
        "10".into(),
        "--fragment-retries".into(),
        "10".into(),
        "--paths".into(),
        job.out_dir.to_string_lossy().to_string(),
        "-o".into(),
        format!("{}.%(ext)s", job.out_base.replace('%', "%%")),
        "-f".into(),
        job.format_selector.clone(),
        "--progress-template".into(),
        PROGRESS_TEMPLATE.into(),
    ];
    if let Some(dir) = &tools.bin_dir {
        args.push("--ffmpeg-location".into());
        args.push(dir.to_string_lossy().to_string());
    }
    if let Err(e) = push_cookie_proxy_args(&mut args, &settings, &job.url, &data_dir) {
        finalize(
            &store,
            &tx,
            notify,
            job.task_id,
            TaskStatus::Failed,
            Some(e),
            None,
            None,
        );
        return;
    }
    args.push(job.url.clone());

    let mut cmd = base_command(&yt);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if std::env::var("ANYVIDEO_DEBUG").is_ok() {
        eprintln!("[av-debug] yt-dlp args: {args:?}");
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            finalize(
                &store,
                &tx,
                notify,
                job.task_id,
                TaskStatus::Failed,
                Some(format!("无法启动 yt-dlp：{e}")),
                None,
                None,
            );
            return;
        }
    };
    let pid = child.id();
    with_task(&store, job.task_id, |t| {
        t.pid = Some(pid);
        t.stage_text = "正在连接视频源…".into();
    });
    notify();
    // 取消可能发生在子进程刚启动、pid 尚未写入任务的间隙
    if cancel_flag.load(Ordering::SeqCst) {
        kill_process_tree(pid);
    }

    let stderr = child.stderr.take();
    let stdout = child.stdout.take();
    let err_buf: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
    let err_handle = stderr.map(|se| {
        let eb = err_buf.clone();
        thread::spawn(move || {
            let reader = BufReader::new(se);
            for line in reader.lines().map_while(Result::ok) {
                let mut b = eb.lock().unwrap();
                if b.len() >= 80 {
                    b.pop_front();
                }
                b.push_back(line);
            }
        })
    });

    let mut streams: Vec<StreamProg> = Vec::new();
    let mut final_path: Option<String> = None;
    let mut merging = false;
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let mut last_speed: Option<f64> = None;
    let mut last_eta: Option<f64> = None;

    if let Some(so) = stdout {
        // 按字节逐行读取再做有损解码：yt-dlp 的 stdout 可能夹杂非 UTF-8 字节（本地编码的中文等），
        // 若用 lines() 遇到非法 UTF-8 会提前结束读取并关闭管道，导致子进程写入失败（Windows 上表现为 Errno 22）。
        let mut reader = BufReader::new(so);
        let mut buf: Vec<u8> = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(_) => break,
            }
            let line = String::from_utf8_lossy(&buf);
            let line = line.trim_end_matches(['\r', '\n']).to_string();
            if std::env::var("ANYVIDEO_DEBUG").is_ok() {
                eprintln!("[av-debug] out: {}", truncate(&line, 160));
            }
            if let Some(rest) = line.strip_prefix("AVPROG|") {
                if merging {
                    continue;
                }
                let Some(p) = parse_avprog(rest) else {
                    continue;
                };
                upsert_stream(&mut streams, &p.fid, p.down, p.total);
                last_speed = p.speed;
                last_eta = p.eta;

                let mut sum_done = 0.0f64;
                let mut sum_total = 0.0f64;
                for s in &streams {
                    sum_done += s.done;
                    match s.total {
                        Some(t) => sum_total += t,
                        None => {
                            if let Some(est) = job
                                .streams
                                .iter()
                                .find(|sp| sp.format_id == s.id)
                                .and_then(|sp| sp.est_bytes)
                            {
                                sum_total += est as f64;
                            }
                        }
                    }
                }
                let frac = if sum_total > 0.0 {
                    (sum_done / sum_total).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let role = job
                    .streams
                    .iter()
                    .find(|sp| sp.format_id == p.fid)
                    .map(|sp| sp.role.as_str())
                    .unwrap_or("video");
                let stage = match role {
                    "audio" => "正在下载音频流",
                    "single" => "正在下载",
                    _ => "正在下载视频流",
                };
                let now = Instant::now();
                if now.duration_since(last_emit) >= Duration::from_millis(120) {
                    last_emit = now;
                    let eta_calc = if sum_total > sum_done {
                        p.speed.map(|sp| (sum_total - sum_done) / sp)
                    } else {
                        None
                    };
                    let eta = eta_calc.or(p.eta);
                    let speed = p.speed;
                    with_task(&store, job.task_id, |t| {
                        t.status = TaskStatus::Running;
                        t.progress = frac as f32;
                        t.downloaded = sum_done.round() as u64;
                        t.total = sum_total.round() as u64;
                        t.speed_bps = speed;
                        t.eta_secs = eta;
                        t.stage_text = stage.to_string();
                    });
                    notify();
                }
            } else if line.starts_with("[Merger]")
                || line.starts_with("[VideoRemuxer]")
                || line.starts_with("[FixupM3u8]")
                || line.starts_with("[ExtractAudio]")
                || line.starts_with("[VideoConvertor]")
            {
                merging = true;
                if let Some(p) = extract_quoted_path(&line) {
                    final_path = Some(p);
                }
                with_task(&store, job.task_id, |t| {
                    t.status = TaskStatus::Merging;
                    t.stage_text = "正在合并音视频…".into();
                    t.progress = t.progress.max(0.98);
                    t.speed_bps = None;
                    t.eta_secs = None;
                });
                notify();
            } else if line.contains("has already been downloaded") {
                let s = line
                    .trim_start_matches("[download] ")
                    .trim()
                    .trim_end_matches(" has already been downloaded")
                    .trim()
                    .trim_matches('"')
                    .to_string();
                if !s.is_empty() {
                    final_path = Some(s);
                }
            }
        }
    }
    if let Some(h) = err_handle {
        let _ = h.join();
    }
    let status = match wait_timeout(&mut child, 6 * 3600) {
        Ok(s) => s,
        Err(e) => {
            let _ = child.kill();
            finalize(
                &store,
                &tx,
                notify,
                job.task_id,
                TaskStatus::Failed,
                Some(e),
                None,
                None,
            );
            return;
        }
    };
    let err_text: String = {
        let b = err_buf.lock().unwrap();
        b.iter().cloned().collect::<Vec<_>>().join("\n")
    };
    if cancel_flag.load(Ordering::SeqCst) {
        finalize(
            &store,
            &tx,
            notify,
            job.task_id,
            TaskStatus::Canceled,
            None,
            None,
            None,
        );
        return;
    }
    if !status.success() {
        if std::env::var("ANYVIDEO_DEBUG").is_ok() {
            eprintln!("[av-debug] yt-dlp stderr:\n{err_text}");
        }
        let msg = friendly_error(&err_text, "");
        finalize(
            &store,
            &tx,
            notify,
            job.task_id,
            TaskStatus::Failed,
            Some(msg),
            None,
            None,
        );
        return;
    }
    let path = final_path
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| find_output_file(&job.out_dir, &job.out_base));
    match path {
        Some(p) => {
            let size = fs::metadata(&p).ok().map(|m| m.len());
            finalize(
                &store,
                &tx,
                notify,
                job.task_id,
                TaskStatus::Done,
                None,
                Some(p.to_string_lossy().to_string()),
                size,
            );
        }
        None => finalize(
            &store,
            &tx,
            notify,
            job.task_id,
            TaskStatus::Failed,
            Some("下载进程已结束，但未找到输出文件（可能被安全软件拦截或保存目录不可写）".into()),
            None,
            None,
        ),
    }
    let _ = (last_speed, last_eta);
}

/// 强杀进程树（用于取消下载）
pub fn kill_process_tree(pid: u32) {
    let mut cmd = Command::new("taskkill");
    hide_console(&mut cmd);
    let _ = cmd.args(["/F", "/T", "/PID", &pid.to_string()]).output();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avprog_parse() {
        let p = parse_avprog("30280|10585200|14528346|NA|7309582.404944171|0|NA|NA").unwrap();
        assert_eq!(p.fid, "30280");
        assert_eq!(p.down, 10585200.0);
        assert_eq!(p.total, Some(14528346.0));
        assert_eq!(p.speed, Some(7309582.404944171));
        assert_eq!(p.eta, Some(0.0));
    }

    #[test]
    fn avprog_fragment_fallback() {
        let p = parse_avprog("hls-1080|NA|NA|NA|NA|NA|12|60").unwrap();
        assert_eq!(p.down, 12.0);
        assert_eq!(p.total, Some(60.0));
        assert!(parse_avprog("broken").is_none());
    }

    #[test]
    fn quoted_path() {
        let line = r#"[Merger] Merging formats into "D:\videos\测试 [1080P].mp4""#;
        assert_eq!(
            extract_quoted_path(line).as_deref(),
            Some(r"D:\videos\测试 [1080P].mp4")
        );
    }

    #[test]
    fn error_mapping() {
        assert!(
            friendly_error("[bilibili] ERROR: Unsupported URL: https://x", "").contains("无法识别")
        );
        assert!(friendly_error("ERROR: Sign in to confirm you're not a bot", "").contains("登录"));
        assert!(
            friendly_error("ERROR: Requested format is not available", "").contains("重新解析")
        );
        assert!(
            friendly_error("ERROR: Unable to download webpage: timed out", "").contains("网络")
        );
        assert!(
            friendly_error("[bili] ERROR: [BiliBili] 123: Video unavailable", "").contains("下架")
        );
    }

    #[test]
    fn preview_warning_maps_to_notice() {
        let stderr = "WARNING: [BiliBiliBangumi] Only preview format is available, you have to become a premium member to access full video. Use --cookies-from-browser or --cookies for the authentication.";
        let notice = preview_notice_from_stderr(stderr).expect("试看警告应转成提示");
        assert!(notice.contains("试看"));
        assert!(preview_notice_from_stderr("WARNING: [youtube] something else").is_none());
        assert!(preview_notice_from_stderr("").is_none());
    }

    #[test]
    fn bilibili_season_id_matching() {
        assert_eq!(
            bilibili_season_id("https://www.bilibili.com/bangumi/play/ss28747").as_deref(),
            Some("28747")
        );
        assert_eq!(
            bilibili_season_id("https://www.bilibili.com/bangumi/play/ss28747?spm_id_from=333.1")
                .as_deref(),
            Some("28747")
        );
        assert_eq!(
            bilibili_season_id("https://m.bilibili.com/bangumi/play/ss123/").as_deref(),
            Some("123")
        );
        assert_eq!(
            bilibili_season_id("https://www.bilibili.com/bangumi/play/ep3854829"),
            None
        );
        assert_eq!(
            bilibili_season_id("https://www.bilibili.com/video/BV1VxU8zmEXE/"),
            None
        );
        assert_eq!(bilibili_season_id("https://www.bilibili.com/bangumi/play/ss"), None);
    }

    #[test]
    fn season_json_parsing_and_latest_episode_pick() {
        let section = r#"{"code":0,"message":"success","result":{"main_section":{"episodes":[
            {"id":733316,"title":"1","long_title":"凡人风起天南1重制版","share_url":"https://www.bilibili.com/bangumi/play/ep733316"},
            {"id":3854829,"title":"205","long_title":"慕兰之战29","share_url":"https://www.bilibili.com/bangumi/play/ep3854829"}]}}}"#;
        let main = episodes_from_section_json(section).unwrap();
        assert_eq!(main.len(), 2);
        assert_eq!(main[1].id, "3854829");
        assert_eq!(main[1].index, "205");
        assert_eq!(main[1].title, "慕兰之战29");

        let view = r#"{"code":0,"result":{"season_title":"凡人修仙传","new_ep":{"id":3854829,"is_new":1,"title":"205"},
            "episodes":[{"id":3854829,"title":"205","long_title":"慕兰之战29","share_url":"https://www.bilibili.com/bangumi/play/ep3854829"},
                        {"id":4292450,"title":"206","long_title":"慕兰之战30","share_url":"https://www.bilibili.com/bangumi/play/ep4292450"}]}}"#;
        assert_eq!(season_title_from_view_json(view).as_deref(), Some("凡人修仙传"));
        let new_ep = new_ep_from_view_json(view).unwrap();
        assert_eq!(new_ep, ("3854829".to_string(), "205".to_string()));

        // 有 new_ep：定位到最新一话（第 205 话），不是第 1 话，也不是预告（206）
        let picked = pick_bilibili_season_episode(&main, Some(&new_ep)).unwrap();
        assert_eq!(picked.id, "3854829");
        assert_eq!(picked.index, "205");
        assert_eq!(picked.title, "慕兰之战29");
        assert_eq!(
            picked.share_url,
            "https://www.bilibili.com/bangumi/play/ep3854829"
        );
        // new_ep 不在正片列表里：仍按 new_ep 定位
        let picked2 =
            pick_bilibili_season_episode(&main, Some(&("999".into(), "9".into()))).unwrap();
        assert_eq!(picked2.id, "999");
        assert_eq!(picked2.index, "9");
        // 没有 new_ep：取正片最后一话
        let picked3 = pick_bilibili_season_episode(&main, None).unwrap();
        assert_eq!(picked3.id, "3854829");
        assert!(pick_bilibili_season_episode(&[], None).is_none());

        assert!(episodes_from_section_json(r#"{"code":-404,"result":null}"#).is_none());
        assert!(episodes_from_section_json("not json").is_none());
        assert!(episodes_from_section_json(
            r#"{"result":{"main_section":{"episodes":[]}}}"#
        )
        .is_none());
    }

    #[test]
    fn view_episodes_fallback_and_ep_url() {
        let view = r#"{"result":{"episodes":[{"id":733316,"title":"1","long_title":"x","share_url":""}]}}"#;
        let eps = episodes_from_view_json(view).unwrap();
        assert_eq!(eps.len(), 1);
        assert_eq!(eps[0].id, "733316");
        // share_url 为空时用 ep id 拼链接
        assert_eq!(
            bilibili_ep_url(&eps[0].id, &eps[0].share_url),
            "https://www.bilibili.com/bangumi/play/ep733316"
        );
        assert_eq!(
            bilibili_ep_url("1", "https://www.bilibili.com/bangumi/play/ep999"),
            "https://www.bilibili.com/bangumi/play/ep999"
        );
        assert!(new_ep_from_view_json(r#"{"result":{"episodes":[]}}"#).is_none());
    }

    #[test]
    fn season_notice_contains_key_info() {
        let s = BiliSeason {
            season_id: "28747".into(),
            title: "凡人修仙传".into(),
            total: 205,
            ep_id: "3854829".into(),
            ep_index: "205".into(),
            ep_title: "慕兰之战29".into(),
            ep_url: "https://www.bilibili.com/bangumi/play/ep3854829".into(),
        };
        let n = s.notice();
        assert!(n.contains("《凡人修仙传》"));
        assert!(n.contains("205"));
        assert!(n.contains("最新一话"));
        assert!(n.contains("第 205 话《慕兰之战29》"));
        assert!(n.contains("ep3854829"));
        assert!(n.contains("单话链接"));
    }

    #[test]
    fn cookie_header_keeps_only_short_session_cookies() {
        let mut s = Settings::default();
        s.cookies_paste = "SESSDATA=abc; buvid3=zzz; bili_jct=def; foo=bar".into();
        assert_eq!(
            cookie_header_from_settings(&s).as_deref(),
            Some("SESSDATA=abc; bili_jct=def")
        );
        s.cookies_paste =
            ".bilibili.com\tTRUE\t/\tFALSE\t0\tSESSDATA\tabc\n.bilibili.com\tTRUE\t/\tFALSE\t0\tbuvid3\tzzz\n"
                .into();
        assert_eq!(cookie_header_from_settings(&s).as_deref(), Some("SESSDATA=abc"));
        assert!(cookie_header_from_settings(&Settings::default()).is_none());
    }
}
