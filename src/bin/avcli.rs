//! avcli —— AnyVideo 的命令行调试/验证工具（与 GUI 共用同一套核心库）
//!
//! 用法：
//!   avcli tools
//!   avcli analyze <url> [--browser edge|chrome|firefox] [--cookie "SESSDATA=..."] [--proxy URL]
//!   avcli download <url> <format_selector> <out_dir> [--base name] [--browser ...] [--cookie ...]

use anyvideo::cdp;
use anyvideo::engine::{self, DownloadJob};
use anyvideo::extractor::{ExtractContext, ExtractorRegistry};
use anyvideo::models::{Settings, StreamPlan, Task, TaskStatus, Tools};
use anyvideo::session::{self as session_mod, LoginState};
use anyvideo::store::TaskStore;
use anyvideo::tools as tools_mod;
use anyvideo::util;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("用法: avcli tools | session [--browser b] [--cookie c] [--proxy p] | analyze <url> [--browser b] [--cookie c] [--proxy p] | download <url> <selector> <out_dir> [--base name] [--browser b] [--cookie c] [--proxy p]");
        std::process::exit(2);
    }
    let cmd = args[0].as_str();
    let mut settings = Settings::default();
    let mut pos: Vec<String> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--browser" if i + 1 < args.len() => {
                settings.browser = args[i + 1].clone();
                i += 2;
            }
            "--cookie" if i + 1 < args.len() => {
                settings.cookies_paste = args[i + 1].clone();
                i += 2;
            }
            "--proxy" if i + 1 < args.len() => {
                settings.proxy = args[i + 1].clone();
                i += 2;
            }
            "--base" if i + 1 < args.len() => {
                pos.push(format!("--base={}", args[i + 1]));
                i += 2;
            }
            other => {
                pos.push(other.to_string());
                i += 1;
            }
        }
    }

    let data_dir = anyvideo::settings::data_dir();
    let mut tools = tools_mod::locate_tools(&settings);
    if !tools.ready {
        eprintln!(
            "引擎未就绪：yt-dlp={:?} ffmpeg={:?}",
            tools.yt_dlp, tools.ffmpeg
        );
        std::process::exit(1);
    }

    match cmd {
        "tools" => {
            println!("data_dir = {}", data_dir.display());
            println!("yt-dlp   = {:?} ({:?})", tools.yt_dlp, tools.yt_dlp_version);
            println!("ffmpeg   = {:?}", tools.ffmpeg);
            println!("ffprobe  = {:?}", tools.ffprobe);
            println!("ready    = {}", tools.ready);
        }
        "session" => {
            let status = session_mod::run_check(&settings, &tools, &data_dir);
            println!("浏览器：");
            for b in &status.browsers {
                println!(
                    "  - {} 已安装={} 运行中={}",
                    b.label, b.installed, b.running
                );
            }
            let acc = &status.bilibili;
            println!("站点：{}  登录态来源：{}", acc.site, acc.source);
            match &acc.login {
                LoginState::LoggedIn { uname } => println!("登录：已登录（{uname}）"),
                LoginState::NotLoggedIn => println!("登录：未登录（匿名）"),
                LoginState::Unknown(reason) => println!("登录：无法检测（{reason}）"),
                LoginState::Checking => println!("登录：检测中"),
            }
            println!(
                "会员：{}",
                acc.vip_label.as_deref().unwrap_or("无（非大会员）")
            );
            if !acc.detail.is_empty() {
                println!("说明：{}", acc.detail);
            }
        }
        "cdp" => {
            // 调试：读取指定用户数据目录的 DevToolsActivePort，经本地 CDP 端口取 Cookie（不打印 Cookie 值）
            let Some(dir) = pos.first() else {
                eprintln!("缺少 user_data_dir");
                std::process::exit(2);
            };
            match cdp::read_active_port(Path::new(dir)) {
                Some(ep) => {
                    println!("端点: 127.0.0.1:{} {}", ep.port, ep.path);
                    match cdp::fetch_all_cookies(&ep) {
                        Ok(cookies) => {
                            println!("cookie 数量: {}", cookies.len());
                            for c in cookies.iter().take(12) {
                                println!("  - {} {} (len={})", c.domain, c.name, c.value.len());
                            }
                            match session_mod::bilibili_cookie_line(&cookies) {
                                Some(line) => println!(
                                    "B 站 Cookie 串: 长度 {} 字节",
                                    line.len()
                                ),
                                None => println!("B 站 Cookie 串: 无（未登录或无 SESSDATA）"),
                            }
                        }
                        Err(e) => println!("读取失败: {e}"),
                    }
                }
                None => println!("未找到 DevToolsActivePort"),
            }
        }
        "analyze" => {
            let Some(url) = pos.first() else {
                eprintln!("缺少 url");
                std::process::exit(2);
            };
            let registry = ExtractorRegistry::default_registry();
            let ctx = ExtractContext {
                tools: &tools,
                settings: &settings,
                data_dir: &data_dir,
            };
            match registry.extract(url, &ctx) {
                Ok(a) => {
                    println!("标题   : {}", a.title);
                    println!("作者   : {}", a.uploader);
                    println!("站点   : {} ({})", a.site, a.extractor_key);
                    println!(
                        "时长   : {}  分辨率: {:?}x{:?}  播放: {:?}  发布: {:?}",
                        a.duration.map(util::human_duration).unwrap_or_default(),
                        a.width,
                        a.height,
                        a.view_count,
                        a.upload_date
                    );
                    println!("链接   : {}", a.webpage_url);
                    if let Some(notice) = &a.notice {
                        println!("提示   : {notice}");
                    }
                    println!("封面   : {:?}", a.thumbnail_url);
                    let (spec_line, extra_line) = anyvideo::variants::summary_lines(&a);
                    println!("{spec_line}");
                    println!("{extra_line}");
                    println!("variants ({}):", a.variants.len());
                    for (idx, v) in a.variants.iter().enumerate() {
                        println!(
                            "  [{}] {}  | selector={} | {} | merged={} manifest={} headers={}",
                            idx,
                            v.label,
                            v.format_selector,
                            v.detail,
                            !v.progressive,
                            v.is_manifest,
                            v.requires_headers
                        );
                    }
                    // 验证 Thunder Handoff 生成
                    if let Some(v) = a.variants.first() {
                        match anyvideo::thunder::links_for_variant(v) {
                            anyvideo::thunder::ThunderLinks::Links(links) => {
                                println!(
                                    "thunder(best): {} 条链接，首条前 60 字符: {}",
                                    links.len(),
                                    &links[0][..links[0].len().min(60)]
                                );
                            }
                            anyvideo::thunder::ThunderLinks::Blocked(msg) => {
                                println!("thunder(best): 不可用 - {msg}")
                            }
                        }
                    }
                }
                Err(e) => {
                    eprintln!("解析失败: {e}");
                    std::process::exit(1);
                }
            }
        }
        "download" => {
            if pos.len() < 3 {
                eprintln!("用法: avcli download <url> <selector> <out_dir> [--base name]");
                std::process::exit(2);
            }
            let url = pos[0].clone();
            let selector = pos[1].clone();
            let out_dir = PathBuf::from(&pos[2]);
            let base_override = pos
                .iter()
                .find_map(|p| p.strip_prefix("--base=").map(|s| s.to_string()));
            let registry = ExtractorRegistry::default_registry();
            let ctx = ExtractContext {
                tools: &tools,
                settings: &settings,
                data_dir: &data_dir,
            };
            let analysis = match registry.extract(&url, &ctx) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("解析失败: {e}");
                    std::process::exit(1);
                }
            };
            let Some(variant) = analysis
                .variants
                .iter()
                .find(|v| v.format_selector == selector)
            else {
                eprintln!(
                    "未找到 selector={selector}，可用: {:?}",
                    analysis
                        .variants
                        .iter()
                        .map(|v| &v.format_selector)
                        .collect::<Vec<_>>()
                );
                std::process::exit(2);
            };
            std::fs::create_dir_all(&out_dir).ok();
            let base = base_override.unwrap_or_else(|| {
                let res = variant
                    .res_tag()
                    .map(|t| format!(" [{t}]"))
                    .unwrap_or_default();
                format!("{}{}", util::sanitize_filename(&analysis.title), res)
            });
            let streams: Vec<StreamPlan> = variant.streams();
            let store = Arc::new(Mutex::new(TaskStore::load()));
            let task_id = {
                let mut s = store.lock().unwrap();
                let id = s.alloc_id();
                let mut t = Task::default();
                t.id = id;
                t.url = url.clone();
                t.title = analysis.title.clone();
                t.uploader = analysis.uploader.clone();
                t.site = analysis.site.clone();
                t.variant_label = variant.label.clone();
                t.format_selector = selector.clone();
                t.height = variant.height;
                t.is_progressive = variant.progressive;
                t.status = TaskStatus::Running;
                t.out_dir = out_dir.to_string_lossy().to_string();
                t.out_base = base.clone();
                t.created_at = util::now_ts();
                t.streams = streams.clone();
                t.cancel_flag = Some(Arc::new(std::sync::atomic::AtomicBool::new(false)));
                s.add_front(t);
                id
            };
            let (tx, rx) = mpsc::channel();
            let job = DownloadJob {
                task_id,
                url: url.clone(),
                format_selector: selector.clone(),
                out_dir: out_dir.clone(),
                out_base: base.clone(),
                streams,
            };
            let store2 = store.clone();
            let tools2: Tools = tools.clone();
            let settings2 = settings.clone();
            let data_dir2 = data_dir.clone();
            let joiner = thread::spawn(move || {
                engine::run_download(job, tools2, settings2, data_dir2, store2, Some(tx), None);
            });
            let mut last_line = String::new();
            let mut done = false;
            while !done {
                match rx.recv_timeout(Duration::from_millis(300)) {
                    Ok(ev) => {
                        println!("[event] {ev:?}");
                        if let anyvideo::models::Event::TaskFinished { .. } = ev {
                            done = true;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let snap = {
                            let s = store.lock().unwrap();
                            s.tasks.iter().find(|t| t.id == task_id).cloned()
                        };
                        if let Some(t) = snap {
                            let line = format!(
                                "status={:?} {:.1}% {}/{} speed={} eta={} {}",
                                t.status,
                                t.progress * 100.0,
                                util::human_bytes(t.downloaded as f64),
                                util::human_bytes(t.total as f64),
                                t.speed_bps
                                    .map(|s| format!("{}/s", util::human_bytes(s)))
                                    .unwrap_or_default(),
                                t.eta_secs.map(util::human_duration).unwrap_or_default(),
                                t.stage_text
                            );
                            let bucket = format!(
                                "{:?} {:.0}% {}",
                                t.status,
                                t.progress * 100.0,
                                t.stage_text
                            );
                            if bucket != last_line {
                                last_line = bucket;
                                println!("{line}");
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            let _ = joiner.join();
            let final_task = {
                let s = store.lock().unwrap();
                s.tasks.iter().find(|t| t.id == task_id).cloned()
            };
            if let Some(t) = final_task {
                println!("最终状态: {:?}", t.status);
                println!("文件: {:?}", t.file_path);
                println!(
                    "大小: {:?}",
                    t.file_size.map(|b| util::human_bytes(b as f64))
                );
                println!("错误: {:?}", t.error);
                if t.status != TaskStatus::Done {
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!("未知命令: {other}");
            std::process::exit(2);
        }
    }
    let _ = &mut tools;
}
