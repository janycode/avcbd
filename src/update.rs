//! Application Update：检查最新 Release、下载独立 `AnyVideo.exe`、校验并由外部脚本完成自替换。
//!
//! 与 Managed Engine（yt-dlp）的更新是两件事：这里只升级程序本体 `AnyVideo.exe`，
//! 不触碰 `bin\` 引擎、`使用说明.txt` 与 `%LOCALAPPDATA%\AnyVideo\` 数据。

use crate::models::ReleaseInfo;
use crate::util::hide_console;
use crate::version;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const RELEASES_LATEST_URL: &str = "https://api.github.com/repos/janycode/avcbd/releases/latest";
/// Release 中供 Application Update 使用的独立资产名（不随版本变化）
pub const UPDATE_ASSET_NAME: &str = "AnyVideo.exe";
/// 成功检查后的检查间隔：24 小时
pub const DAILY_CHECK_SECS: i64 = 24 * 3600;
/// 检查或下载失败后的重试间隔：30 分钟
pub const RETRY_CHECK_SECS: i64 = 30 * 60;
/// 后台更新下载限速：256 KB/s，避免影响正常视频下载
pub const BACKGROUND_DOWNLOAD_BYTES_PER_SEC: u64 = 256 * 1024;

fn build_agent(proxy: &str) -> Result<ureq::Agent, String> {
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(90))
        .redirects(10)
        .user_agent(version::USER_AGENT);
    let p = proxy.trim();
    if !p.is_empty() {
        let parsed = ureq::Proxy::new(p).map_err(|e| format!("代理地址无效（{p}）：{e}"))?;
        builder = builder.proxy(parsed);
    }
    Ok(builder.build())
}

/// 查询 GitHub 最新正式 Release（自动跳过 draft / prerelease）
pub fn fetch_latest_release(proxy: &str) -> Result<ReleaseInfo, String> {
    let agent = build_agent(proxy)?;
    let resp = agent
        .get(RELEASES_LATEST_URL)
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", version::USER_AGENT)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => "尚未找到正式 Release（404）".to_string(),
            ureq::Error::Status(403, _) => {
                "GitHub API 请求被拒绝（403，可能触发了速率限制）".to_string()
            }
            ureq::Error::Status(code, _) => format!("GitHub API 返回 HTTP {code}"),
            ureq::Error::Transport(t) => format!("网络请求失败：{t}"),
        })?;
    let body = resp
        .into_string()
        .map_err(|e| format!("读取 Release 响应失败：{e}"))?;
    parse_latest_release(&body)
}

/// 解析 GitHub `/releases/latest` 的 JSON，取出 Build Version 与独立 `AnyVideo.exe` 资产
pub fn parse_latest_release(json: &str) -> Result<ReleaseInfo, String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("解析 Release 数据失败：{e}"))?;
    let tag = v.get("tag_name").and_then(|x| x.as_str()).unwrap_or("").trim();
    let version = version::parse_build_version(tag)
        .ok_or_else(|| format!("Release tag 不是 Build Version（x.y.zz）：{tag:?}"))?;
    let assets = v
        .get("assets")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let asset = assets
        .iter()
        .find(|a| {
            a.get("name")
                .and_then(|n| n.as_str())
                .map(|n| n.eq_ignore_ascii_case(UPDATE_ASSET_NAME))
                .unwrap_or(false)
        })
        .ok_or_else(|| {
            format!("最新 Release（{tag}）中缺少 {UPDATE_ASSET_NAME} 资产，请前往 Release 页面手动下载")
        })?;
    let exe_url = asset
        .get("browser_download_url")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{UPDATE_ASSET_NAME} 资产缺少下载地址"))?
        .to_string();
    let exe_size = asset.get("size").and_then(|x| x.as_u64());
    Ok(ReleaseInfo {
        version: version.display(),
        tag: tag.to_string(),
        title: v.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        notes: v.get("body").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        exe_url,
        exe_size,
        html_url: v.get("html_url").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    })
}

/// 当前 exe、旧版备份 `.old`、待替换的新版 `.new`（与 exe 同目录）
fn prepare_paths() -> Option<(PathBuf, PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    let name = exe.file_name()?.to_string_lossy().to_string();
    let old = dir.join(format!("{name}.old"));
    let new = dir.join(format!("{name}.new"));
    Some((exe, old, new))
}

/// 下载中的临时文件路径：`AnyVideo.exe.new.part`
fn part_path(new: &Path) -> PathBuf {
    let mut s = new.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

/// 启动时清理 `.old` 备份与未完成的 `.part`；`.new` 仅在有效 PE 时保留并返回 true
pub fn cleanup_leftovers() -> bool {
    if let Some((_exe, old, new)) = prepare_paths() {
        if old.is_file() {
            let _ = fs::remove_file(&old);
        }
        let part = part_path(&new);
        if part.is_file() {
            let _ = fs::remove_file(&part);
        }
        if new.is_file() {
            if is_valid_pe_file(&new) {
                return true;
            }
            let _ = fs::remove_file(&new);
        }
    }
    false
}

/// 删除已下载但不再使用的 `.new`（版本已生效或版本号失效时调用）
pub fn remove_pending_exe() {
    if let Some((_exe, _old, new)) = prepare_paths() {
        if new.is_file() {
            let _ = fs::remove_file(&new);
        }
    }
}

/// 按目标下载速率（字节/秒）计算当前进度还需等待的时长，用于后台限速下载
fn throttle_wait(done: u64, elapsed: Duration, bytes_per_sec: u64) -> Duration {
    if bytes_per_sec == 0 {
        return Duration::ZERO;
    }
    let target = Duration::from_secs_f64(done as f64 / bytes_per_sec as f64);
    target.saturating_sub(elapsed)
}

/// 校验一段字节是否是有效 PE 文件头（MZ + PE\0\0）
pub fn is_valid_pe(data: &[u8]) -> bool {
    if data.len() < 0x40 || &data[0..2] != b"MZ" {
        return false;
    }
    let off = u32::from_le_bytes([data[0x3C], data[0x3D], data[0x3E], data[0x3F]]) as usize;
    match data.get(off..off.saturating_add(4)) {
        Some(sig) => sig == b"PE\0\0",
        None => false,
    }
}

fn is_valid_pe_file(path: &Path) -> bool {
    fs::read(path).map(|d| is_valid_pe(&d)).unwrap_or(false)
}

/// 后台限速下载 Release 的独立 `AnyVideo.exe`：先写 `.new.part`，校验大小与 PE 头后改名为 `.new`
pub fn download_update_asset(
    proxy: &str,
    release: &ReleaseInfo,
    progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<PathBuf, String> {
    let (exe, _old, new_path) =
        prepare_paths().ok_or_else(|| "无法定位当前程序所在目录".to_string())?;
    let part_path = part_path(&new_path);
    if new_path.exists() {
        let _ = fs::remove_file(&new_path);
    }
    if part_path.exists() {
        let _ = fs::remove_file(&part_path);
    }
    let agent = build_agent(proxy)?;
    let resp = agent
        .get(&release.exe_url)
        .set("User-Agent", version::USER_AGENT)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => {
                format!("Release 中没有可下载的 {UPDATE_ASSET_NAME}（404），请前往 Release 页面手动下载")
            }
            ureq::Error::Status(code, _) => format!("下载新版本失败：HTTP {code}"),
            ureq::Error::Transport(t) => format!("下载新版本失败：{t}"),
        })?;
    let total = resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok());
    let mut reader = resp.into_reader();
    let dir_text = exe
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let mut file = fs::File::create(&part_path).map_err(|e| {
        format!(
            "无法写入程序目录（{dir_text}）：{e}。请确认 AnyVideo.exe 所在文件夹可写，或前往 Release 页面手动下载。"
        )
    })?;
    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    let started = Instant::now();
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(&part_path);
                return Err(format!("下载新版本中断：{e}"));
            }
        };
        if let Err(e) = file.write_all(&buf[..n]) {
            drop(file);
            let _ = fs::remove_file(&part_path);
            return Err(format!("写入新版本程序失败：{e}"));
        }
        done += n as u64;
        progress(done, total);
        let wait = throttle_wait(done, started.elapsed(), BACKGROUND_DOWNLOAD_BYTES_PER_SEC);
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }
    drop(file);
    let expected = total.or(release.exe_size);
    if let Some(t) = expected {
        if done < t {
            let _ = fs::remove_file(&part_path);
            return Err(format!("下载不完整：{done}/{t} 字节"));
        }
    }
    if !is_valid_pe_file(&part_path) {
        let _ = fs::remove_file(&part_path);
        return Err("下载的文件不是有效的 Windows 可执行文件，已放弃替换".to_string());
    }
    if let Err(e) = fs::rename(&part_path, &new_path) {
        let _ = fs::remove_file(&part_path);
        return Err(format!("保存新版本程序失败：{e}"));
    }
    Ok(new_path)
}

fn ps_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// 更新脚本统一以 UTF-8 BOM 落盘：Windows PowerShell 5.1 没有 BOM 时会按本地代码页解码，
/// 路径含中文（如 `D:\软件\AnyVideo\`）时会乱码导致替换失败。
fn script_file_bytes(script: &str) -> Vec<u8> {
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(script.as_bytes());
    bytes
}

/// 生成自替换 PowerShell 脚本：等旧进程退出 → 旧 exe 改名 `.old` → `.new` 改名为 exe → 启动新版；
/// 任一步失败则还原 `.old` 并重启旧版，最后清理 `.new` 与脚本自身。
pub fn build_install_script(pid: u32, exe: &Path, old: &Path, new: &Path) -> String {
    let exe_q = ps_single_quote(&exe.display().to_string());
    let old_q = ps_single_quote(&old.display().to_string());
    let new_q = ps_single_quote(&new.display().to_string());
    format!(
        r#"$ErrorActionPreference = 'Stop'
$targetPid = {pid}
$exe = {exe_q}
$old = {old_q}
$new = {new_q}

function Move-WithRetry([string]$src, [string]$dst) {{
    for ($i = 0; $i -lt 40; $i++) {{
        try {{
            Move-Item -LiteralPath $src -Destination $dst -Force -ErrorAction Stop
            return $true
        }} catch {{
            Start-Sleep -Milliseconds 250
        }}
    }}
    return $false
}}

try {{
    $deadline = (Get-Date).AddSeconds(30)
    while ((Get-Process -Id $targetPid -ErrorAction SilentlyContinue) -and ((Get-Date) -lt $deadline)) {{
        Start-Sleep -Milliseconds 150
    }}
    if (Get-Process -Id $targetPid -ErrorAction SilentlyContinue) {{
        throw 'timeout waiting for old process to exit'
    }}
    if (Test-Path -LiteralPath $old) {{
        Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
    }}
    if (Test-Path -LiteralPath $exe) {{
        if (-not (Move-WithRetry $exe $old)) {{ throw 'cannot rename old exe' }}
    }}
    if (-not (Move-WithRetry $new $exe)) {{ throw 'cannot place new exe' }}
    Start-Process -FilePath $exe -WorkingDirectory (Split-Path -Parent $exe)
}} catch {{
    if ((-not (Test-Path -LiteralPath $exe)) -and (Test-Path -LiteralPath $old)) {{
        try {{ Move-Item -LiteralPath $old -Destination $exe -Force -ErrorAction Stop }} catch {{}}
    }}
    if (Test-Path -LiteralPath $exe) {{
        try {{ Start-Process -FilePath $exe -WorkingDirectory (Split-Path -Parent $exe) }} catch {{}}
    }}
}} finally {{
    if (Test-Path -LiteralPath $new) {{
        Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue
    }}
    Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue
}}
"#
    )
}

/// 启动外部 PowerShell 自替换脚本；调用方随后应立即退出当前进程
pub fn launch_installer() -> Result<(), String> {
    let (exe, old, new) = prepare_paths().ok_or_else(|| "无法定位当前程序路径".to_string())?;
    if !new.is_file() {
        return Err("尚未下载新版本程序".to_string());
    }
    let pid = std::process::id();
    let script = build_install_script(pid, &exe, &old, &new);
    let script_path = std::env::temp_dir().join(format!("AnyVideo-update-{pid}.ps1"));
    fs::write(&script_path, script_file_bytes(&script))
        .map_err(|e| format!("写入更新脚本失败：{e}"))?;
    let mut cmd = Command::new("powershell");
    hide_console(&mut cmd);
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ])
    .arg(&script_path)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    cmd.spawn().map_err(|e| {
        let _ = fs::remove_file(&script_path);
        format!("启动更新脚本失败：{e}")
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RELEASE: &str = r###"{
        "tag_name": "v0.1.05",
        "name": "AnyVideo v0.1.05",
        "body": "## 更新内容\n- 修复一些问题",
        "html_url": "https://github.com/janycode/avcbd/releases/tag/v0.1.05",
        "assets": [
            {
                "name": "AnyVideo-v0.1.05-win64.zip",
                "size": 98000000,
                "browser_download_url": "https://github.com/janycode/avcbd/releases/download/v0.1.05/AnyVideo-v0.1.05-win64.zip"
            },
            {
                "name": "AnyVideo.exe",
                "size": 7800000,
                "browser_download_url": "https://github.com/janycode/avcbd/releases/download/v0.1.05/AnyVideo.exe"
            }
        ]
    }"###;

    #[test]
    fn parse_latest_release_picks_exe_asset() {
        let rel = parse_latest_release(SAMPLE_RELEASE).unwrap();
        assert_eq!(rel.version, "0.1.05");
        assert_eq!(rel.tag, "v0.1.05");
        assert_eq!(rel.title, "AnyVideo v0.1.05");
        assert!(rel.notes.contains("修复一些问题"));
        assert_eq!(
            rel.exe_url,
            "https://github.com/janycode/avcbd/releases/download/v0.1.05/AnyVideo.exe"
        );
        assert_eq!(rel.exe_size, Some(7_800_000));
        assert_eq!(
            rel.html_url,
            "https://github.com/janycode/avcbd/releases/tag/v0.1.05"
        );
    }

    #[test]
    fn parse_latest_release_rejects_missing_asset_or_bad_tag() {
        let missing = r#"{
            "tag_name": "v0.1.05",
            "assets": [{"name": "AnyVideo-v0.1.05-win64.zip", "browser_download_url": "https://x"}]
        }"#;
        let err = parse_latest_release(missing).unwrap_err();
        assert!(err.contains("AnyVideo.exe"), "{err}");

        let bad_tag = r#"{"tag_name": "latest", "assets": []}"#;
        let err = parse_latest_release(bad_tag).unwrap_err();
        assert!(err.contains("Build Version"), "{err}");

        assert!(parse_latest_release("not json").is_err());
    }

    #[test]
    fn pe_header_validation() {
        let mut valid = vec![0u8; 0x80];
        valid[0..2].copy_from_slice(b"MZ");
        valid[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        valid[0x40..0x44].copy_from_slice(b"PE\0\0");
        assert!(is_valid_pe(&valid));

        let mut bad_sig = valid.clone();
        bad_sig[0x40..0x44].copy_from_slice(b"NE\0\0");
        assert!(!is_valid_pe(&bad_sig));

        let mut bad_off = valid.clone();
        bad_off[0x3C..0x40].copy_from_slice(&0xFFFFu32.to_le_bytes());
        assert!(!is_valid_pe(&bad_off));

        assert!(!is_valid_pe(b"MZ"));
        assert!(!is_valid_pe(b"not a pe file at all"));
    }

    #[test]
    fn install_script_quotes_paths_and_waits_pid() {
        let script = build_install_script(
            4321,
            Path::new(r"C:\Tools\Any's App\AnyVideo.exe"),
            Path::new(r"C:\Tools\Any's App\AnyVideo.exe.old"),
            Path::new(r"C:\Tools\Any's App\AnyVideo.exe.new"),
        );
        assert!(script.contains("$targetPid = 4321"));
        assert!(script.contains(r"$exe = 'C:\Tools\Any''s App\AnyVideo.exe'"));
        assert!(script.contains(r"$old = 'C:\Tools\Any''s App\AnyVideo.exe.old'"));
        assert!(script.contains(r"$new = 'C:\Tools\Any''s App\AnyVideo.exe.new'"));
        assert!(script.contains("Get-Process -Id $targetPid"));
        assert!(script.contains("Move-Item -LiteralPath $old -Destination $exe"));
    }

    #[test]
    fn install_script_file_has_utf8_bom_for_chinese_paths() {
        let script = build_install_script(
            7,
            Path::new(r"D:\软件\AnyVideo\AnyVideo.exe"),
            Path::new(r"D:\软件\AnyVideo\AnyVideo.exe.old"),
            Path::new(r"D:\软件\AnyVideo\AnyVideo.exe.new"),
        );
        assert!(script.contains(r"'D:\软件\AnyVideo\AnyVideo.exe'"));
        let bytes = script_file_bytes(&script);
        assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(&bytes[3..], script.as_bytes());
    }

    #[test]
    fn background_throttle_waits_to_target_rate() {
        let rate = BACKGROUND_DOWNLOAD_BYTES_PER_SEC;
        let wait = throttle_wait(rate / 2, Duration::from_millis(250), rate);
        assert!(wait >= Duration::from_millis(240) && wait <= Duration::from_millis(260));
        assert_eq!(
            throttle_wait(rate / 2, Duration::from_secs(2), rate),
            Duration::ZERO
        );
        assert_eq!(throttle_wait(0, Duration::ZERO, rate), Duration::ZERO);
        assert_eq!(throttle_wait(1024, Duration::ZERO, 0), Duration::ZERO);
    }

    #[test]
    fn part_path_appends_suffix() {
        let p = part_path(Path::new(r"C:\Tools\AnyVideo.exe.new"));
        assert_eq!(p, PathBuf::from(r"C:\Tools\AnyVideo.exe.new.part"));
    }
}