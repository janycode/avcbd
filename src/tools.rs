use crate::models::{Event, NoticeKind, Settings, Tools};
use crate::settings;
use crate::util::{hide_console, human_bytes};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const FFMPEG_ZIP_URL: &str = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";
const USER_AGENT: &str = "AnyVideo/0.1 (Windows; Rust)";

/// 定位 Managed Engine（不下载）：手动路径 > exe 同级 bin > 自动目录 bin
pub fn locate_tools(settings: &Settings) -> Tools {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_default();
    let mut dirs: Vec<PathBuf> = Vec::new();
    dirs.push(exe_dir.join("bin"));
    #[cfg(debug_assertions)]
    {
        // 开发环境：cargo run 时回退到仓库内 dist\AnyVideo\bin
        let dev = exe_dir
            .join("..")
            .join("..")
            .join("dist")
            .join("AnyVideo")
            .join("bin");
        if dev.is_dir() {
            // 去掉 canonicalize 在 Windows 上附加的 \\?\ 前缀，避免路径展示/传递不美观
            let canon = dev.canonicalize().unwrap_or(dev);
            let cleaned = canon
                .to_string_lossy()
                .trim_start_matches(r"\\?\")
                .to_string();
            dirs.push(PathBuf::from(cleaned));
        }
    }
    dirs.push(settings::tools_dir_auto());

    let mut yt: Option<PathBuf> = None;
    let ov = settings.yt_dlp_path.trim();
    if !ov.is_empty() {
        let p = PathBuf::from(ov);
        if p.is_file() {
            yt = Some(p);
        }
    }
    if yt.is_none() {
        for d in &dirs {
            let p = d.join("yt-dlp.exe");
            if p.is_file() {
                yt = Some(p);
                break;
            }
        }
    }

    let mut ff: Option<PathBuf> = None;
    let ov = settings.ffmpeg_dir.trim();
    if !ov.is_empty() {
        let p = PathBuf::from(ov);
        let cand = if p.is_file() { p } else { p.join("ffmpeg.exe") };
        if cand.is_file() {
            ff = Some(cand);
        }
    }
    if ff.is_none() {
        for d in &dirs {
            let p = d.join("ffmpeg.exe");
            if p.is_file() {
                ff = Some(p);
                break;
            }
        }
    }
    let ffprobe = ff
        .as_ref()
        .and_then(|f| f.parent().map(|d| d.join("ffprobe.exe")))
        .filter(|p| p.is_file());
    let bin_dir = ff
        .as_ref()
        .and_then(|f| f.parent().map(|d| d.to_path_buf()));

    let mut tools = Tools {
        yt_dlp: yt,
        yt_dlp_version: None,
        ffmpeg: ff,
        ffprobe,
        bin_dir,
        ready: false,
        status: String::new(),
    };
    if let Some(p) = &tools.yt_dlp {
        tools.yt_dlp_version = yt_dlp_version(p);
    }
    tools.ready = tools.yt_dlp.is_some() && tools.ffmpeg.is_some();
    tools
}

pub fn yt_dlp_version(yt: &Path) -> Option<String> {
    let mut cmd = Command::new(yt);
    hide_console(&mut cmd);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let v = String::from_utf8_lossy(&out.stdout)
        .trim()
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if v.is_empty() {
        None
    } else {
        Some(v)
    }
}

fn download_to(
    url: &str,
    dest: &Path,
    progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<(), String> {
    if let Some(p) = dest.parent() {
        let _ = fs::create_dir_all(p);
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(90))
        .redirects(10)
        .build();
    let resp = agent
        .get(url)
        .set("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| format!("请求失败：{e}"))?;
    let total = resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok());
    let mut reader = resp.into_reader();
    let tmp = dest.with_extension("download");
    let mut file = fs::File::create(&tmp).map_err(|e| format!("创建临时文件失败：{e}"))?;
    let mut buf = [0u8; 64 * 1024];
    let mut done: u64 = 0;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(format!("下载中断：{e}"));
            }
        };
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("写入失败：{e}"))?;
        done += n as u64;
        progress(done, total);
    }
    drop(file);
    if let Some(t) = total {
        if done < t {
            let _ = fs::remove_file(&tmp);
            return Err(format!("下载不完整：{done}/{t} 字节"));
        }
    }
    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&tmp, dest).map_err(|e| format!("替换文件失败：{e}"))?;
    Ok(())
}

fn expand_zip(zip: &Path, dest: &Path) -> Result<(), String> {
    let mut cmd = Command::new("powershell");
    hide_console(&mut cmd);
    let script = format!(
        "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        zip.display().to_string().replace('\'', "''"),
        dest.display().to_string().replace('\'', "''")
    );
    let status = cmd
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("无法调用 PowerShell 解压：{e}"))?;
    if !status.success() {
        return Err("解压 FFmpeg 压缩包失败".into());
    }
    Ok(())
}

fn find_file_recursive(dir: &Path, name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(found) = find_file_recursive(&p, name) {
                return Some(found);
            }
        } else if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            return Some(p);
        }
    }
    None
}

/// 启动时初始化引擎：定位 → 缺失时自动补下载 → 探测版本 → 写回共享状态
pub fn init_tools(
    shared: Arc<Mutex<Tools>>,
    settings: Settings,
    tx: Sender<Event>,
    on_change: Arc<dyn Fn() + Send + Sync>,
) {
    let mut tools = locate_tools(&settings);

    if tools.yt_dlp.is_none() {
        let bin = settings::tools_dir_auto();
        let dest = bin.join("yt-dlp.exe");
        if let Ok(mut t) = shared.lock() {
            t.status = "缺少 yt-dlp.exe，正在自动下载…".into();
        }
        on_change();
        let res = download_to(YTDLP_URL, &dest, &|done, total| {
            if let Ok(mut t) = shared.lock() {
                t.status = format!(
                    "正在下载 yt-dlp.exe：{}{}",
                    human_bytes(done as f64),
                    total
                        .map(|x| format!(" / {}", human_bytes(x as f64)))
                        .unwrap_or_default()
                );
            }
            on_change();
        });
        match res {
            Ok(_) => {
                tools = locate_tools(&settings);
            }
            Err(e) => {
                let _ = tx.send(Event::EngineNotice {
                    text: format!(
                        "自动下载 yt-dlp 失败：{e}。请手动下载 yt-dlp.exe 放到 {}",
                        bin.display()
                    ),
                    kind: NoticeKind::Error,
                });
            }
        }
    }

    if tools.ffmpeg.is_none() {
        let bin = settings::tools_dir_auto();
        let _ = fs::create_dir_all(&bin);
        let zip = bin.join("ffmpeg-essentials.zip");
        if let Ok(mut t) = shared.lock() {
            t.status = "缺少 FFmpeg，正在自动下载（约 114 MB，请耐心等待）…".into();
        }
        on_change();
        let res = (|| -> Result<(), String> {
            download_to(FFMPEG_ZIP_URL, &zip, &|done, total| {
                if let Ok(mut t) = shared.lock() {
                    t.status = format!(
                        "正在下载 FFmpeg：{}{}",
                        human_bytes(done as f64),
                        total
                            .map(|x| format!(" / {}", human_bytes(x as f64)))
                            .unwrap_or_default()
                    );
                }
                on_change();
            })?;
            if let Ok(mut t) = shared.lock() {
                t.status = "正在解压 FFmpeg…".into();
            }
            on_change();
            let extract_dir = settings::data_dir().join("ffmpeg_extract");
            let _ = fs::remove_dir_all(&extract_dir);
            expand_zip(&zip, &extract_dir)?;
            let ffmpeg_src = find_file_recursive(&extract_dir, "ffmpeg.exe")
                .ok_or("压缩包中未找到 ffmpeg.exe")?;
            let ffprobe_src = find_file_recursive(&extract_dir, "ffprobe.exe");
            fs::copy(&ffmpeg_src, bin.join("ffmpeg.exe"))
                .map_err(|e| format!("复制 ffmpeg.exe 失败：{e}"))?;
            if let Some(p) = ffprobe_src {
                let _ = fs::copy(p, bin.join("ffprobe.exe"));
            }
            let _ = fs::remove_dir_all(&extract_dir);
            let _ = fs::remove_file(&zip);
            Ok(())
        })();
        if let Err(e) = res {
            let _ = tx.send(Event::EngineNotice {
                text: format!(
                    "自动下载 FFmpeg 失败：{e}。可手动下载 FFmpeg 并把 ffmpeg.exe 放到 {}",
                    bin.display()
                ),
                kind: NoticeKind::Error,
            });
        }
        tools = locate_tools(&settings);
    }

    let final_ready = tools.ready;
    let final_status = if final_ready {
        String::new()
    } else {
        "下载引擎尚未就绪：缺少 yt-dlp.exe 或 ffmpeg.exe，请到「设置」重新检测".to_string()
    };
    if let Ok(mut t) = shared.lock() {
        *t = tools.clone();
        t.status = final_status;
    }
    let _ = tx.send(Event::ToolsChanged);
    on_change();
}

/// 一键更新 yt-dlp.exe（覆盖当前正在使用的 yt-dlp）
pub fn update_yt_dlp(
    shared: Arc<Mutex<Tools>>,
    tx: Sender<Event>,
    on_change: Arc<dyn Fn() + Send + Sync>,
) {
    let target = {
        let t = shared.lock().unwrap();
        t.yt_dlp.clone()
    };
    let dest = target.unwrap_or_else(|| settings::tools_dir_auto().join("yt-dlp.exe"));
    let _ = tx.send(Event::EngineNotice {
        text: "开始更新 yt-dlp（下载最新版）…".into(),
        kind: NoticeKind::Info,
    });
    let res = download_to(YTDLP_URL, &dest, &|done, total| {
        if let Ok(mut t) = shared.lock() {
            t.status = format!(
                "正在更新 yt-dlp：{}{}",
                human_bytes(done as f64),
                total
                    .map(|x| format!(" / {}", human_bytes(x as f64)))
                    .unwrap_or_default()
            );
        }
        on_change();
    });
    match res {
        Ok(_) => {
            let ver = yt_dlp_version(&dest);
            if let Ok(mut t) = shared.lock() {
                t.yt_dlp = Some(dest.clone());
                t.yt_dlp_version = ver.clone();
                t.status.clear();
                t.ready = t.yt_dlp.is_some() && t.ffmpeg.is_some();
            }
            let _ = tx.send(Event::EngineNotice {
                text: format!("yt-dlp 已更新到 {}", ver.unwrap_or_else(|| "最新版".into())),
                kind: NoticeKind::Success,
            });
        }
        Err(e) => {
            if let Ok(mut t) = shared.lock() {
                t.status.clear();
            }
            let _ = tx.send(Event::EngineNotice {
                text: format!("更新 yt-dlp 失败：{e}"),
                kind: NoticeKind::Error,
            });
        }
    }
    on_change();
}
