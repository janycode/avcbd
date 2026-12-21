use crate::models::Settings;
use std::fs;
use std::path::Path;

/// 返回传给 yt-dlp 的 Cookie 相关参数。
/// 优先级：粘贴的 Cookie > 浏览器读取 > 无。
pub fn cookie_args(settings: &Settings, url: &str, data_dir: &Path) -> Result<Vec<String>, String> {
    let paste = settings.cookies_paste.trim();
    if !paste.is_empty() {
        let path = data_dir.join("cookies.txt");
        let content = build_cookie_file(paste, url)?;
        fs::write(&path, content).map_err(|e| format!("写入 cookies.txt 失败：{e}"))?;
        return Ok(vec!["--cookies".into(), path.to_string_lossy().to_string()]);
    }
    if !settings.browser.is_empty() && settings.browser != "none" {
        return Ok(vec![
            "--cookies-from-browser".into(),
            settings.browser.clone(),
        ]);
    }
    Ok(Vec::new())
}

pub fn build_cookie_file(paste: &str, url: &str) -> Result<String, String> {
    let trimmed = paste.trim();
    // 已经是 Netscape cookies.txt 格式（Tab 分隔或标准文件头）
    if trimmed.contains('\t')
        || trimmed.starts_with("# Netscape")
        || trimmed.starts_with("# HTTP Cookie File")
    {
        let mut out = String::new();
        if !trimmed.starts_with('#') {
            out.push_str("# Netscape HTTP Cookie File\n");
        }
        out.push_str(trimmed);
        if !out.ends_with('\n') {
            out.push('\n');
        }
        return Ok(out);
    }
    // 普通 Cookie 字符串：SESSDATA=xxx; bili_jct=yyy
    let mut pairs: Vec<(String, String)> = Vec::new();
    for part in trimmed.split(';') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let p = p
            .strip_prefix("Cookie:")
            .or_else(|| p.strip_prefix("cookie:"))
            .unwrap_or(p)
            .trim();
        if let Some((k, v)) = p.split_once('=') {
            let k = k.trim();
            let v = v.trim();
            if !k.is_empty() {
                pairs.push((k.to_string(), v.to_string()));
            }
        }
    }
    if pairs.is_empty() {
        return Err(
            "Cookie 格式无法识别：请粘贴形如 SESSDATA=xxx; bili_jct=xxx 的字符串，或 Netscape cookies.txt 内容".into(),
        );
    }
    let domains = cookie_domains(url);
    if domains.is_empty() {
        return Err("无法从该链接推断 Cookie 域名，请使用浏览器登录态方式".into());
    }
    let mut out = String::from("# Netscape HTTP Cookie File\n");
    for d in &domains {
        let include_sub = if d.starts_with('.') { "TRUE" } else { "FALSE" };
        for (k, v) in &pairs {
            out.push_str(&format!(
                "{d}\t{include_sub}\t/\tFALSE\t2147483647\t{k}\t{v}\n"
            ));
        }
    }
    Ok(out)
}

/// 根据目标 URL 推断 Cookie 可用的域（原 host + 去 www + 注册域）
pub fn cookie_domains(url: &str) -> Vec<String> {
    let Some(host) = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
    else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    let mut push = |s: String| {
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };
    push(host.clone());
    let stripped = host.strip_prefix("www.").unwrap_or(&host).to_string();
    push(stripped.clone());
    let parts: Vec<&str> = stripped.split('.').collect();
    if parts.len() >= 2 {
        let last = parts[parts.len() - 1];
        let second = parts[parts.len() - 2];
        let multi_suffix = matches!(second, "com" | "net" | "org" | "gov" | "edu" | "co")
            && matches!(last, "cn" | "hk" | "tw" | "jp" | "uk" | "au" | "kr");
        let reg = if multi_suffix && parts.len() >= 3 {
            format!(".{}", parts[parts.len() - 3..].join("."))
        } else {
            format!(".{}", parts[parts.len() - 2..].join("."))
        };
        push(reg);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_bilibili() {
        let d = cookie_domains("https://www.bilibili.com/video/BV1VxU8zmEXE/");
        assert_eq!(d, vec!["www.bilibili.com", "bilibili.com", ".bilibili.com"]);
        let d2 = cookie_domains("https://www.youtube.com/watch?v=x");
        assert!(d2.contains(&".youtube.com".to_string()));
    }

    #[test]
    fn plain_cookie_string() {
        let out = build_cookie_file(
            "SESSDATA=abc%2C123; bili_jct=xyz;",
            "https://www.bilibili.com/video/BV1/",
        )
        .unwrap();
        assert!(out.starts_with("# Netscape HTTP Cookie File\n"));
        assert!(out.contains(".bilibili.com\tTRUE\t/\tFALSE\t2147483647\tSESSDATA\tabc%2C123"));
        assert!(out.contains(".bilibili.com\tTRUE\t/\tFALSE\t2147483647\tbili_jct\txyz"));
        assert_eq!(out.lines().filter(|l| !l.starts_with('#')).count(), 6);
    }

    #[test]
    fn netscape_passthrough() {
        let raw = "# Netscape HTTP Cookie File\n.bilibili.com\tTRUE\t/\tFALSE\t0\tSESSDATA\tabc\n";
        let out = build_cookie_file(raw, "https://www.bilibili.com/").unwrap();
        assert_eq!(out, raw);
    }

    #[test]
    fn bad_cookie() {
        assert!(build_cookie_file("not a cookie", "https://www.bilibili.com/").is_err());
    }
}
