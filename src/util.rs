use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn human_bytes(bytes: f64) -> String {
    if !bytes.is_finite() || bytes < 0.0 {
        return "—".into();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} B", v.round() as u64)
    } else {
        format!("{:.1} {}", v, units[i])
    }
}

pub fn human_duration(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "—".into();
    }
    let total = secs.round() as i64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// 输入为 kbit/s（yt-dlp 的 tbr/vbr/abr 单位）
pub fn human_bitrate(kbps: f64) -> String {
    if !kbps.is_finite() || kbps <= 0.0 {
        return "—".into();
    }
    if kbps >= 1000.0 {
        format!("{:.1} Mbps", kbps / 1000.0)
    } else {
        format!("{kbps:.0} kbps")
    }
}

pub fn human_count(n: u64) -> String {
    if n >= 100_000_000 {
        format!("{:.1} 亿", n as f64 / 100_000_000.0)
    } else if n >= 10_000 {
        format!("{:.1} 万", n as f64 / 10_000.0)
    } else {
        n.to_string()
    }
}

pub fn format_upload_date(s: &str) -> Option<String> {
    let t = s.trim();
    if t.len() == 8 && t.chars().all(|c| c.is_ascii_digit()) {
        Some(format!("{}-{}-{}", &t[0..4], &t[4..6], &t[6..8]))
    } else if !t.is_empty() {
        Some(t.to_string())
    } else {
        None
    }
}

pub fn sanitize_filename(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => out.push(' '),
            c if (c as u32) < 0x20 || c == '\u{7f}' => out.push(' '),
            c => out.push(c),
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed
        .trim_matches(|c: char| c == '.' || c == ' ')
        .to_string();
    let s: String = trimmed.chars().take(110).collect();
    let s = s
        .trim_end_matches(|c: char| c == '.' || c == ' ')
        .to_string();
    if s.is_empty() {
        return "video".into();
    }
    let upper = s.to_ascii_uppercase();
    let stem = upper.split('.').next().unwrap_or("");
    let reserved = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if reserved.contains(&stem) {
        format!("_{s}")
    } else {
        s
    }
}

pub fn parse_progress_num(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() || t == "NA" || t == "N/A" || t.eq_ignore_ascii_case("none") {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

pub fn truncate(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

pub fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn format_ts(ts: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_opt(ts, 0).single() {
        Some(dt) => dt.format("%m-%d %H:%M").to_string(),
        None => String::new(),
    }
}

#[cfg(windows)]
pub fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn hide_console(_cmd: &mut Command) {}

/// 用系统默认程序打开文件/文件夹
pub fn open_with_default(path: &str) {
    let mut cmd = Command::new("cmd");
    hide_console(&mut cmd);
    let _ = cmd.args(["/C", "start", "", path]).spawn();
}

pub fn open_folder(path: &str) {
    let _ = Command::new("explorer").arg(path).spawn();
}

pub fn reveal_in_explorer(path: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("explorer")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("explorer").arg(path).spawn();
    }
}

pub fn is_valid_http_url(s: &str) -> bool {
    match url::Url::parse(s.trim()) {
        Ok(u) => matches!(u.scheme(), "http" | "https") && u.host_str().is_some(),
        Err(_) => false,
    }
}

pub fn url_host(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

/// 把 URL 列表拆成去重后的有效 http(s) 行
pub fn split_url_lines(input: &str) -> (Vec<String>, Vec<String>) {
    let mut urls = Vec::new();
    let mut invalid = Vec::new();
    for line in input.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        if is_valid_http_url(l) {
            if !urls.contains(&l.to_string()) {
                urls.push(l.to_string());
            }
        } else {
            invalid.push(l.to_string());
        }
    }
    (urls, invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_and_duration() {
        assert_eq!(human_bytes(512.0), "512 B");
        assert_eq!(human_bytes(54.57 * 1024.0 * 1024.0), "54.6 MB");
        assert_eq!(human_duration(719.0), "11:59");
        assert_eq!(human_duration(3725.0), "1:02:05");
        assert_eq!(human_bitrate(469.856), "470 kbps");
        assert_eq!(human_bitrate(8200.0), "8.2 Mbps");
        assert_eq!(human_count(877047), "87.7 万");
    }

    #[test]
    fn filename_sanitize() {
        assert_eq!(
            sanitize_filename("a/b:c*d?e\"f<g>h|i\\j"),
            "a b c d e f g h i j"
        );
        assert_eq!(sanitize_filename("  ...  "), "video");
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("标题。"), "标题。");
    }

    #[test]
    fn url_lines() {
        let (ok, bad) =
            split_url_lines("https://a.com/1\n\nnot-a-url\nhttps://a.com/1\nhttp://b.com/x");
        assert_eq!(
            ok,
            vec!["https://a.com/1".to_string(), "http://b.com/x".to_string()]
        );
        assert_eq!(bad, vec!["not-a-url".to_string()]);
    }
}
