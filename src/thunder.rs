use crate::models::{Analysis, Variant};
use base64::{engine::general_purpose::STANDARD, Engine as _};

pub fn encode_thunder(url: &str) -> String {
    format!("thunder://{}", STANDARD.encode(format!("AA{url}ZZ")))
}

pub fn decode_thunder(link: &str) -> Option<String> {
    let body = link.strip_prefix("thunder://")?;
    let raw = STANDARD.decode(body).ok()?;
    let s = String::from_utf8(raw).ok()?;
    s.strip_prefix("AA")?
        .strip_suffix("ZZ")
        .map(|x| x.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThunderLinks {
    Links(Vec<String>),
    Blocked(String),
}

/// 为选定 Variant 生成 Thunder Link。
/// Progressive → 1 条；Merged → 视频流 + 音频流 2 条；分片/清单流 → Blocked。
pub fn links_for_variant(v: &Variant) -> ThunderLinks {
    if v.is_manifest {
        return ThunderLinks::Blocked(
            "该档位是分片流（HLS/DASH 清单），无法生成迅雷直链；请使用「一键下载」由本地自动合并。"
                .into(),
        );
    }
    let Some(vu) = v.video_url.as_deref().filter(|u| !u.is_empty()) else {
        return ThunderLinks::Blocked(
            "该档位没有可用直链，无法转换为迅雷链接；请使用「一键下载」。".into(),
        );
    };
    if v.progressive {
        ThunderLinks::Links(vec![encode_thunder(vu)])
    } else {
        let mut links = vec![encode_thunder(vu)];
        if let Some(au) = v.audio_url.as_deref().filter(|u| !u.is_empty()) {
            links.push(encode_thunder(au));
        }
        ThunderLinks::Links(links)
    }
}

/// 给界面/提示用的风险说明（返回 None 表示无额外风险）
pub fn risk_note(v: &Variant, links: &[String]) -> Option<String> {
    let mut notes: Vec<String> = Vec::new();
    if !v.progressive && links.len() >= 2 {
        notes.push("该档位为音视频分离流：迅雷只能收到「视频流 + 音频流」两条链接，且无法在迅雷里自动合并；完整成片请用「一键下载」".into());
    }
    if v.requires_headers {
        notes.push("该链接需要平台校验 Referer/Cookie 等请求头，迅雷下载可能返回 403".into());
    }
    if v.progressive && links.len() == 1 && v.requires_headers {
        notes.push("若迅雷下载失败（403），请改用「一键下载」".into());
    }
    if notes.is_empty() {
        None
    } else {
        Some(notes.join("；"))
    }
}

pub fn export_text(analysis: &Analysis, v: &Variant, links: &[String]) -> String {
    let mut out = String::new();
    out.push_str("# AnyVideo Thunder Handoff 导出\n");
    out.push_str(&format!("# 标题：{}\n", analysis.title));
    out.push_str(&format!(
        "# 站点：{} ｜ 作者：{}\n",
        analysis.site,
        if analysis.uploader.is_empty() {
            "未知"
        } else {
            &analysis.uploader
        }
    ));
    out.push_str(&format!("# 画质档位：{}\n", v.label));
    out.push_str(&format!("# 来源：{}\n", analysis.webpage_url));
    out.push_str("# 说明：每条 Thunder Link 只对应一条直链。\n");
    if !v.progressive && links.len() >= 2 {
        out.push_str("# 注意：本档位为音视频分离流，下面依次是「视频流」与「音频流」两条链接，需自行合并。\n");
    }
    if v.requires_headers {
        out.push_str("# 风险：平台校验 Referer/Cookie 等请求头，迅雷下载可能返回 403；失败时请用 AnyVideo 一键下载。\n");
    }
    for (i, link) in links.iter().enumerate() {
        let tag = if v.progressive {
            "单文件".to_string()
        } else if i == 0 {
            "视频流".to_string()
        } else if i == 1 {
            "音频流".to_string()
        } else {
            format!("流 {}", i + 1)
        };
        out.push_str(&format!(
            "# [{tag}] 对应直链：{}\n",
            decode_thunder(link).unwrap_or_default()
        ));
        out.push_str(link);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Variant;

    fn variant(progressive: bool) -> Variant {
        Variant {
            id: "x".into(),
            label: "1080P".into(),
            detail: String::new(),
            format_selector: "1+2".into(),
            video_format_id: Some("1".into()),
            audio_format_id: if progressive { None } else { Some("2".into()) },
            progressive,
            height: Some(1080),
            width: Some(1920),
            fps: Some(30.0),
            codec_label: "H.264".into(),
            codec_rank: 0,
            dr_rank: 0,
            video_kbps: Some(500.0),
            audio_kbps: if progressive { None } else { Some(128.0) },
            audio_codec_label: if progressive { None } else { Some("AAC".into()) },
            video_bytes: None,
            audio_bytes: None,
            est_bytes: None,
            ext: "mp4".into(),
            video_url: Some("https://cdn.example.com/v.mp4?token=abc".into()),
            audio_url: if progressive {
                None
            } else {
                Some("https://cdn.example.com/a.m4a".into())
            },
            video_protocol: Some("https".into()),
            audio_protocol: Some("https".into()),
            requires_headers: true,
            is_manifest: false,
        }
    }

    #[test]
    fn roundtrip() {
        let url = "https://cdn.example.com/v.mp4?a=1&b=2";
        let link = encode_thunder(url);
        assert!(link.starts_with("thunder://"));
        assert_eq!(decode_thunder(&link).as_deref(), Some(url));
        // 经典格式：thunder://QUFodHRwOi8v...Wlo
        let classic = encode_thunder("http://example.com/1.mp4");
        assert_eq!(
            decode_thunder(&classic).as_deref(),
            Some("http://example.com/1.mp4")
        );
    }

    #[test]
    fn merged_gives_two_links() {
        let v = variant(false);
        match links_for_variant(&v) {
            ThunderLinks::Links(l) => {
                assert_eq!(l.len(), 2);
                assert_eq!(
                    decode_thunder(&l[0]).as_deref(),
                    Some("https://cdn.example.com/v.mp4?token=abc")
                );
                assert_eq!(
                    decode_thunder(&l[1]).as_deref(),
                    Some("https://cdn.example.com/a.m4a")
                );
            }
            _ => panic!("should be links"),
        }
        assert!(risk_note(&v, &[String::new(), String::new()])
            .unwrap()
            .contains("403"));
    }

    #[test]
    fn progressive_gives_one_link() {
        let v = variant(true);
        match links_for_variant(&v) {
            ThunderLinks::Links(l) => assert_eq!(l.len(), 1),
            _ => panic!("should be links"),
        }
    }

    #[test]
    fn manifest_blocked() {
        let mut v = variant(false);
        v.is_manifest = true;
        assert!(matches!(links_for_variant(&v), ThunderLinks::Blocked(_)));
    }
}
