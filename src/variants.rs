use crate::models::{Analysis, Variant};
use crate::util::{human_bitrate, human_bytes, human_count, human_duration};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashMap;

fn s_opt(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn f_opt(v: &Value, key: &str) -> Option<f64> {
    v.get(key)
        .and_then(|x| x.as_f64())
        .filter(|x| x.is_finite() && *x > 0.0)
}

fn u_opt(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(|x| x.as_u64()).filter(|x| *x > 0)
}

fn u32_opt(v: &Value, key: &str) -> Option<u32> {
    v.get(key)
        .and_then(|x| x.as_u64())
        .filter(|x| *x > 0 && *x < u32::MAX as u64)
        .map(|x| x as u32)
}

#[derive(Clone)]
struct Fmt {
    id: String,
    ext: String,
    protocol: String,
    vcodec: String,
    acodec: String,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<f64>,
    tbr: Option<f64>,
    vbr: Option<f64>,
    abr: Option<f64>,
    filesize: Option<u64>,
    filesize_approx: Option<u64>,
    dynamic_range: String,
    resolution: String,
    url: Option<String>,
    headers: Vec<(String, String)>,
    is_video: bool,
    has_audio: bool,
    is_audio_only: bool,
}

/// 纯音频容器扩展名
fn is_audio_ext(ext: &str) -> bool {
    matches!(
        ext,
        "m4a" | "mp3" | "aac" | "opus" | "ogg" | "flac" | "wav" | "weba"
    )
}

/// 通常音视频封装的单文件容器扩展名
fn is_muxed_ext(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "flv" | "webm" | "mkv" | "mov" | "ts" | "m4v" | "3gp" | "avi"
    )
}

fn parse_fmt(v: &Value) -> Option<Fmt> {
    let id = s_opt(v, "format_id")?;
    if id.starts_with("storyboard") {
        return None;
    }
    let ext = s_opt(v, "ext").unwrap_or_default();
    let protocol = s_opt(v, "protocol").unwrap_or_default();
    if ext.eq_ignore_ascii_case("mhtml") || protocol.eq_ignore_ascii_case("mhtml") {
        return None;
    }
    let format_note = s_opt(v, "format_note")
        .unwrap_or_default()
        .to_ascii_lowercase();
    if format_note.contains("storyboard") {
        return None;
    }
    // 1. vcodec / acodec 三态：有值=明确有，none=明确没有，缺失=未知（如 B 站番剧 durl 单文件格式）
    let vcodec_raw = s_opt(v, "vcodec");
    let acodec_raw = s_opt(v, "acodec");
    let vcodec_none = vcodec_raw
        .as_deref()
        .map(|s| s.eq_ignore_ascii_case("none"))
        .unwrap_or(false);
    let acodec_none = acodec_raw
        .as_deref()
        .map(|s| s.eq_ignore_ascii_case("none"))
        .unwrap_or(false);
    let vcodec = if vcodec_none {
        String::new()
    } else {
        vcodec_raw.unwrap_or_default()
    };
    let acodec = if acodec_none {
        String::new()
    } else {
        acodec_raw.unwrap_or_default()
    };
    let ext_l = ext.to_ascii_lowercase();
    let video_ext = s_opt(v, "video_ext")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let audio_ext = s_opt(v, "audio_ext")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    // 2. 编码未知时按 video_ext / 容器扩展兜底，不能把“未知”当成“没有音视频”
    let has_video = if vcodec_none {
        false
    } else if !vcodec.is_empty() {
        true
    } else if !video_ext.is_empty() {
        video_ext != "none"
    } else {
        !is_audio_ext(&ext_l)
    };
    let has_audio = if acodec_none {
        false
    } else if !acodec.is_empty() {
        true
    } else if !has_video {
        true
    } else if !audio_ext.is_empty() && audio_ext != "none" {
        true
    } else {
        // 3. yt-dlp 在 acodec 未知时会把 audio_ext 恒置为 none，只能按单文件容器判断是否含音频
        is_muxed_ext(&ext_l)
    };
    if !has_video && !has_audio {
        return None;
    }
    let mut headers = Vec::new();
    if let Some(obj) = v.get("http_headers").and_then(|h| h.as_object()) {
        for (k, val) in obj {
            if let Some(sv) = val.as_str() {
                headers.push((k.clone(), sv.to_string()));
            }
        }
    }
    Some(Fmt {
        id,
        ext,
        protocol,
        vcodec,
        acodec,
        width: u32_opt(v, "width"),
        height: u32_opt(v, "height"),
        fps: f_opt(v, "fps"),
        tbr: f_opt(v, "tbr"),
        vbr: f_opt(v, "vbr"),
        abr: f_opt(v, "abr"),
        filesize: u_opt(v, "filesize"),
        filesize_approx: u_opt(v, "filesize_approx"),
        dynamic_range: s_opt(v, "dynamic_range").unwrap_or_else(|| "SDR".into()),
        resolution: s_opt(v, "resolution").unwrap_or_default(),
        url: s_opt(v, "url"),
        headers,
        is_video: has_video,
        has_audio,
        is_audio_only: !has_video && has_audio,
    })
}

pub fn codec_family(vcodec: &str) -> (String, u8) {
    let l = vcodec.trim().to_ascii_lowercase();
    // yt-dlp 对部分 durl / legacy 格式不提供编码信息，给可读标签而不是空串
    if l.is_empty() {
        return ("编码未知".into(), 5);
    }
    if l.starts_with("avc") || l.starts_with("h264") || l.contains("h.264") || l == "h264" {
        ("H.264".into(), 0)
    } else if l.starts_with("hev")
        || l.starts_with("hvc")
        || l.starts_with("hevc")
        || l.starts_with("h265")
    {
        ("HEVC".into(), 1)
    } else if l.starts_with("vp9") || l.starts_with("vp09") {
        ("VP9".into(), 2)
    } else if l.starts_with("av01") || l.starts_with("av1") {
        ("AV1".into(), 3)
    } else if l.starts_with("vp8") || l.starts_with("vp08") {
        ("VP8".into(), 4)
    } else {
        let token = vcodec.split('.').next().unwrap_or("未知");
        (token.to_uppercase(), 5)
    }
}

fn audio_codec_label(acodec: &str) -> String {
    let l = acodec.to_ascii_lowercase();
    if l.starts_with("mp4a") || l.starts_with("aac") {
        "AAC".into()
    } else if l.starts_with("opus") {
        "Opus".into()
    } else if l.starts_with("vorbis") {
        "Vorbis".into()
    } else if l.starts_with("mp3") {
        "MP3".into()
    } else if l.starts_with("ec-3") || l.starts_with("eac3") {
        "E-AC-3".into()
    } else if l.starts_with("ac-3") || l.starts_with("ac3") {
        "AC-3".into()
    } else if l.starts_with("flac") {
        "FLAC".into()
    } else {
        acodec.split('.').next().unwrap_or("音频").to_uppercase()
    }
}

fn audio_codec_rank(acodec: &str) -> u8 {
    let l = acodec.to_ascii_lowercase();
    if l.starts_with("mp4a") || l.starts_with("aac") {
        0
    } else if l.starts_with("opus") {
        1
    } else {
        2
    }
}

pub fn dr_info(dr: &str) -> (String, u8) {
    let u = dr.trim().to_ascii_uppercase();
    if u.is_empty() || u == "SDR" {
        ("SDR".into(), 0)
    } else if u.contains("DOLBY") || u.contains("VISION") || u == "DV" {
        ("杜比视界".into(), 3)
    } else if u.contains("HDR10+") || u.contains("HDR10PLUS") {
        ("HDR10+".into(), 2)
    } else if u.contains("HDR") || u.contains("HLG") {
        ("HDR".into(), 1)
    } else {
        (dr.trim().to_string(), 1)
    }
}

fn video_bitrate(f: &Fmt) -> Option<f64> {
    f.vbr.or(f.tbr)
}

fn audio_bitrate(f: &Fmt) -> Option<f64> {
    f.abr.or(f.tbr)
}

fn est_bytes(f: &Fmt, duration: Option<f64>, is_video: bool) -> Option<u64> {
    if let Some(sz) = f.filesize.or(f.filesize_approx) {
        return Some(sz);
    }
    let kbps = if is_video {
        video_bitrate(f)
    } else {
        audio_bitrate(f)
    }
    .or(f.tbr)?;
    let dur = duration?;
    if dur <= 0.0 {
        return None;
    }
    Some((kbps * 1000.0 / 8.0 * dur).round() as u64)
}

fn is_manifest(f: &Fmt) -> bool {
    let p = f.protocol.to_ascii_lowercase();
    if p.contains("m3u8") || p.contains("dash") || p.contains("ism") {
        return true;
    }
    if let Some(u) = &f.url {
        let path = u.split('?').next().unwrap_or("");
        let lp = path.to_ascii_lowercase();
        if lp.ends_with(".m3u8") || lp.ends_with(".mpd") {
            return true;
        }
    }
    false
}

fn requires_headers(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(k, _)| {
        k.eq_ignore_ascii_case("referer")
            || k.eq_ignore_ascii_case("cookie")
            || k.eq_ignore_ascii_case("origin")
    })
}

fn audio_cmp(a: &Fmt, b: &Fmt) -> Ordering {
    let ab = |f: &Fmt| audio_bitrate(f).unwrap_or(0.0);
    ab(a)
        .total_cmp(&ab(b))
        .then_with(|| {
            a.ext
                .eq_ignore_ascii_case("m4a")
                .cmp(&b.ext.eq_ignore_ascii_case("m4a"))
        })
        .then_with(|| audio_codec_rank(&b.acodec).cmp(&audio_codec_rank(&a.acodec)))
}

fn score_fmt(f: &Fmt) -> f64 {
    let mut s = 0.0;
    if f.url.is_some() {
        s += 4.0;
    }
    if !is_manifest(f) {
        s += 2.0;
    }
    if f.ext.eq_ignore_ascii_case("mp4") {
        s += 1.0;
    }
    s + video_bitrate(f).unwrap_or(0.0) / 1_000_000.0
}

fn fmt_res_label(f: &Fmt) -> String {
    if let Some(h) = f.height {
        format!("{h}P")
    } else if !f.resolution.is_empty() {
        f.resolution.clone()
    } else {
        "视频".to_string()
    }
}

fn make_variant(vf: &Fmt, best_audio: Option<&Fmt>, duration: Option<f64>) -> Variant {
    let progressive = vf.is_video && vf.has_audio;
    let (codec_label, codec_rank) = codec_family(&vf.vcodec);
    let (_dr_label, dr_rank) = dr_info(&vf.dynamic_range);
    let v_kbps = video_bitrate(vf);
    let v_bytes = est_bytes(vf, duration, true);
    let a_kbps = if progressive {
        None
    } else {
        best_audio.and_then(audio_bitrate)
    };
    let a_bytes = if progressive {
        None
    } else {
        best_audio.and_then(|a| est_bytes(a, duration, false))
    };
    let est_total = match (v_bytes, a_bytes) {
        (Some(a), Some(b)) => Some(a.saturating_add(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    let size_text = est_total
        .map(|b| format!("约 {}", human_bytes(b as f64)))
        .unwrap_or_else(|| "大小未知".into());

    let mut parts: Vec<String> = Vec::new();
    let mut res_part = fmt_res_label(vf);
    if let Some(fps) = vf.fps {
        if fps >= 50.0 {
            res_part.push_str(&format!(" {:.0}fps", fps));
        }
    }
    parts.push(res_part);
    if dr_rank > 0 {
        let (dl, _) = dr_info(&vf.dynamic_range);
        parts.push(dl);
    }
    parts.push(codec_label.clone());
    if let Some(k) = v_kbps {
        parts.push(human_bitrate(k));
    }
    if progressive {
        parts.push("含音频".into());
    } else if best_audio.is_none() {
        parts.push("无音频".into());
    }
    parts.push(size_text.clone());
    let label = parts.join(" · ");

    let format_selector = if progressive {
        vf.id.clone()
    } else if let Some(a) = best_audio {
        format!("{}+{}", vf.id, a.id)
    } else {
        vf.id.clone()
    };

    let detail = if progressive {
        format!(
            "单文件（视频 + 音频）：{} · {} · 容器 {} · 预计 {} · 可直接下载，也适合交给迅雷",
            codec_label,
            v_kbps
                .map(human_bitrate)
                .unwrap_or_else(|| "码率未知".into()),
            if vf.ext.is_empty() {
                "未知"
            } else {
                vf.ext.as_str()
            },
            est_total
                .map(|b| human_bytes(b as f64))
                .unwrap_or_else(|| "未知".into())
        )
    } else {
        let audio_desc = match best_audio {
            Some(a) => format!(
                "{} · {}",
                audio_codec_label(&a.acodec),
                a_kbps
                    .map(human_bitrate)
                    .unwrap_or_else(|| "码率未知".into())
            ),
            None => "无独立音频流".to_string(),
        };
        format!(
            "视频流：{} {} · {}；音频流：{}；FFmpeg 自动合并保存 · 预计 {}",
            codec_label,
            fmt_res_label(vf),
            v_kbps
                .map(human_bitrate)
                .unwrap_or_else(|| "码率未知".into()),
            audio_desc,
            est_total
                .map(|b| human_bytes(b as f64))
                .unwrap_or_else(|| "未知".into())
        )
    };

    let video_manifest = is_manifest(vf);
    let audio_manifest = best_audio.map(is_manifest).unwrap_or(false);
    let v_headers = vf.headers.clone();
    let a_headers = best_audio.map(|a| a.headers.clone()).unwrap_or_default();
    let req_headers = requires_headers(&v_headers) || requires_headers(&a_headers);

    Variant {
        id: format!(
            "{}:{}",
            if progressive { "p" } else { "m" },
            format_selector
        ),
        label,
        detail,
        format_selector,
        video_format_id: Some(vf.id.clone()),
        audio_format_id: if progressive {
            None
        } else {
            best_audio.map(|a| a.id.clone())
        },
        progressive,
        height: vf.height,
        width: vf.width,
        fps: vf.fps,
        codec_label,
        codec_rank,
        dr_rank,
        video_kbps: v_kbps,
        audio_kbps: a_kbps,
        audio_codec_label: if progressive {
            None
        } else {
            best_audio.map(|a| audio_codec_label(&a.acodec))
        },
        video_bytes: v_bytes,
        audio_bytes: a_bytes,
        est_bytes: est_total,
        ext: vf.ext.clone(),
        video_url: vf.url.clone(),
        audio_url: if progressive {
            None
        } else {
            best_audio.and_then(|a| a.url.clone())
        },
        video_protocol: Some(vf.protocol.clone()),
        audio_protocol: best_audio.map(|a| a.protocol.clone()),
        requires_headers: req_headers,
        is_manifest: video_manifest || audio_manifest,
    }
}

pub fn build_variants(root: &Value) -> Vec<Variant> {
    let duration = root.get("duration").and_then(|v| v.as_f64());
    let mut fmts: Vec<Fmt> = root
        .get("formats")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(parse_fmt).collect())
        .unwrap_or_default();
    if fmts.is_empty() {
        if let Some(f) = parse_fmt(root) {
            fmts.push(f);
        }
    }

    // 选最佳音频流
    let mut audio_fmts: Vec<&Fmt> = fmts.iter().filter(|f| f.is_audio_only).collect();
    audio_fmts.sort_by(|a, b| audio_cmp(b, a));
    let best_audio = audio_fmts.first().copied();

    // 视频流去重（同分辨率/帧率/码率档位/编码/动态范围只保留最优的一条）
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut vids: Vec<&Fmt> = Vec::new();
    for f in fmts.iter().filter(|f| f.is_video) {
        let (_, crank) = codec_family(&f.vcodec);
        let (_, drank) = dr_info(&f.dynamic_range);
        let fps_key = f.fps.map(|x| (x * 2.0).round() as i64).unwrap_or(0);
        let br = video_bitrate(f).unwrap_or(0.0);
        let br_key = (br / 50.0).round() as i64;
        let prog_key = if f.has_audio { "p" } else { "v" };
        let key = format!(
            "{}x{}|{}|{}|{}|{}|{}",
            f.width.unwrap_or(0),
            f.height.unwrap_or(0),
            fps_key,
            br_key,
            crank,
            drank,
            prog_key
        );
        if let Some(&idx) = seen.get(&key) {
            if score_fmt(f) > score_fmt(vids[idx]) {
                vids[idx] = f;
            }
        } else {
            seen.insert(key, vids.len());
            vids.push(f);
        }
    }

    let mut variants: Vec<Variant> = vids
        .into_iter()
        .map(|f| make_variant(f, best_audio, duration))
        .collect();

    // Best Variant 排序：分辨率 → 码率档位 → 帧率 → HDR/动态范围 → 编码（H.264 优先）
    variants.sort_by(|a, b| {
        let br_a = (a.video_kbps.unwrap_or(0.0) * 10.0).round();
        let br_b = (b.video_kbps.unwrap_or(0.0) * 10.0).round();
        b.height
            .unwrap_or(0)
            .cmp(&a.height.unwrap_or(0))
            .then_with(|| b.width.unwrap_or(0).cmp(&a.width.unwrap_or(0)))
            .then_with(|| br_b.total_cmp(&br_a))
            .then_with(|| b.fps.unwrap_or(0.0).total_cmp(&a.fps.unwrap_or(0.0)))
            .then_with(|| b.dr_rank.cmp(&a.dr_rank))
            .then_with(|| a.codec_rank.cmp(&b.codec_rank))
            .then_with(|| b.progressive.cmp(&a.progressive))
            .then_with(|| a.label.cmp(&b.label))
    });
    variants
}

/// 可选下载参数维度：id 与标题（按展示顺序）
pub const PARAM_DIMS: [(&str, &str); 6] = [
    ("res", "清晰度"),
    ("codec", "视频编码"),
    ("ext", "视频格式"),
    ("fps", "帧率"),
    ("dr", "动态范围"),
    ("form", "下载形态"),
];

fn dr_label(rank: u8) -> &'static str {
    match rank {
        3 => "杜比视界",
        2 => "HDR10+",
        1 => "HDR",
        _ => "SDR",
    }
}

fn fps_text(fps: f64) -> String {
    format!("{} fps", (fps * 100.0).round() / 100.0)
}

/// 档位在某个参数维度上的取值文案
pub fn variant_param(v: &Variant, dim: &str) -> String {
    match dim {
        "res" => v
            .height
            .map(|h| format!("{h}P"))
            .unwrap_or_else(|| "未知".to_string()),
        "codec" => {
            if v.codec_label.is_empty() {
                "编码未知".to_string()
            } else {
                v.codec_label.clone()
            }
        }
        "ext" => {
            if v.ext.is_empty() {
                "未知".to_string()
            } else {
                v.ext.to_ascii_lowercase()
            }
        }
        "fps" => v.fps.map(fps_text).unwrap_or_else(|| "未知".to_string()),
        "dr" => dr_label(v.dr_rank).to_string(),
        "form" => {
            if v.progressive {
                "单文件（含音频）".to_string()
            } else {
                "音视频分离（自动合并）".to_string()
            }
        }
        _ => String::new(),
    }
}

/// 一个参数维度的下拉选项与当前值
pub struct ParamDim {
    pub id: &'static str,
    pub title: &'static str,
    pub options: Vec<String>,
    pub selected: String,
}

/// 计算当前选中档位在各参数维度上的下拉选项（其他维度取值固定时，只列出可组合的取值）
pub fn param_dimensions(variants: &[Variant], selected: usize) -> Vec<ParamDim> {
    let Some(cur) = variants.get(selected) else {
        return Vec::new();
    };
    let mut out: Vec<ParamDim> = Vec::new();
    for (id, title) in PARAM_DIMS {
        let mut all: Vec<String> = Vec::new();
        for v in variants {
            let val = variant_param(v, id);
            if !all.contains(&val) {
                all.push(val);
            }
        }
        // 1. 清晰度 / 视频编码 / 视频格式 始终展示；其余维度只有一个取值时不占位置
        let always_show = matches!(id, "res" | "codec" | "ext");
        if all.len() <= 1 && !always_show {
            continue;
        }
        let sel_val = variant_param(cur, id);
        let mut options: Vec<String> = Vec::new();
        for v in variants {
            // 2. 选项与其它维度当前值联动：只保留能组合出的取值
            let compatible = PARAM_DIMS.iter().all(|(other, _)| {
                *other == id || variant_param(v, other) == variant_param(cur, other)
            });
            if !compatible {
                continue;
            }
            let val = variant_param(v, id);
            if !options.contains(&val) {
                options.push(val);
            }
        }
        if !options.contains(&sel_val) {
            options.insert(0, sel_val.clone());
        }
        out.push(ParamDim {
            id,
            title,
            options,
            selected: sel_val,
        });
    }
    out
}

/// 把某个维度改成 option 后选出新的档位下标：匹配其它维度最多者优先，并列取排序靠前（画质更高）的
pub fn pick_variant_with(
    variants: &[Variant],
    selected: usize,
    dim: &str,
    option: &str,
) -> Option<usize> {
    let cur = variants.get(selected)?;
    let mut best: Option<(i32, usize)> = None;
    for (idx, v) in variants.iter().enumerate() {
        if variant_param(v, dim) != option {
            continue;
        }
        let mut score = 0i32;
        for (i, (other, _)) in PARAM_DIMS.iter().enumerate() {
            if *other == dim {
                continue;
            }
            if variant_param(v, other) == variant_param(cur, other) {
                score += 10 - i as i32;
            }
        }
        if best.map(|(bs, _)| score > bs).unwrap_or(true) {
            best = Some((score, idx));
        }
    }
    best.map(|(_, idx)| idx)
}

/// 解析结果的两行紧凑摘要：(最高可下载规格, 额外参数信息)
pub fn summary_lines(a: &Analysis) -> (String, String) {
    let mut spec: Vec<String> = Vec::new();
    if let Some(v) = a.variants.first() {
        spec.push(variant_param(v, "res"));
        spec.push(variant_param(v, "codec"));
        if let Some(k) = v.video_kbps {
            spec.push(human_bitrate(k));
        }
        if let Some(f) = v.fps {
            spec.push(fps_text(f));
        }
        if v.dr_rank > 0 {
            spec.push(dr_label(v.dr_rank).to_string());
        }
        if !v.ext.is_empty() {
            spec.push(v.ext.to_ascii_lowercase());
        }
        if v.progressive {
            spec.push("单文件含音频".to_string());
        } else if let Some(k) = v.audio_kbps {
            let codec = v.audio_codec_label.as_deref().unwrap_or("音频");
            spec.push(format!("音频 {codec} {}", human_bitrate(k)));
        }
        if let Some(sz) = v.est_bytes {
            spec.push(format!("约 {}", human_bytes(sz as f64)));
        }
        spec.push(
            if v.progressive {
                "单文件直接下载"
            } else {
                "音视频分离（自动合并）"
            }
            .to_string(),
        );
    }
    let mut extra: Vec<String> = Vec::new();
    extra.push(format!("站点 {}", a.site));
    if !a.extractor_key.is_empty() {
        extra.push(format!("提取器 {}", a.extractor_key));
    }
    if !a.video_id.is_empty() {
        extra.push(format!("视频 ID {}", a.video_id));
    }
    if let Some(d) = a.duration {
        extra.push(format!("时长 {}", human_duration(d)));
    }
    if let (Some(w), Some(h)) = (a.width, a.height) {
        extra.push(format!("分辨率 {w}×{h}"));
    } else if let Some(h) = a.height {
        extra.push(format!("分辨率 {h}P"));
    }
    if let Some(n) = a.view_count {
        extra.push(format!("播放 {}", human_count(n)));
    }
    if let Some(d) = &a.upload_date {
        extra.push(format!("发布 {d}"));
    }
    if !a.uploader.is_empty() {
        extra.push(format!("作者 {}", a.uploader));
    }
    extra.push(format!("可选档位 {} 个", a.variants.len()));
    if let Some(v) = a.variants.first() {
        if !v.format_selector.is_empty() {
            extra.push(format!("格式选择器 {}", v.format_selector));
        }
        if v.requires_headers {
            extra.push("需平台请求头".to_string());
        }
        if v.is_manifest {
            extra.push("分片流清单".to_string());
        }
    }
    (
        format!("最高可下载规格：{}", spec.join(" · ")),
        format!("解析参数：{}", extra.join(" · ")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_root() -> Value {
        json!({
            "duration": 718.666,
            "formats": [
                {"format_id":"30216","ext":"m4a","vcodec":"none","acodec":"mp4a.40.2","tbr":65.56,"abr":65.56,"filesize_approx":5889467,"protocol":"https","url":"https://a/a1","http_headers":{"Referer":"https://www.bilibili.com/"}},
                {"format_id":"30280","ext":"m4a","vcodec":"none","acodec":"mp4a.40.2","tbr":161.707,"abr":161.707,"filesize_approx":14526665,"protocol":"https","url":"https://a/a3","http_headers":{"Referer":"https://www.bilibili.com/"}},
                {"format_id":"30232","ext":"m4a","vcodec":"none","acodec":"mp4a.40.2","tbr":90.233,"abr":90.233,"filesize_approx":8105923,"protocol":"https","url":"https://a/a2","http_headers":{"Referer":"https://www.bilibili.com/"}},
                {"format_id":"30032","ext":"mp4","height":480,"width":852,"fps":30,"vcodec":"avc1.640033","acodec":"none","tbr":121.128,"vbr":121.128,"filesize_approx":10881321,"dynamic_range":"SDR","protocol":"https","url":"https://a/v480a","http_headers":{"Referer":"https://www.bilibili.com/"}},
                {"format_id":"30033","ext":"mp4","height":480,"width":852,"fps":30,"vcodec":"hvc1.1.6.L120.90","acodec":"none","tbr":99.453,"vbr":99.453,"filesize_approx":8934186,"dynamic_range":"SDR","protocol":"https","url":"https://a/v480h"},
                {"format_id":"30080","ext":"mp4","height":1080,"width":1920,"fps":30,"vcodec":"avc1.640033","acodec":"none","tbr":469.856,"vbr":469.856,"filesize_approx":42208691,"dynamic_range":"SDR","protocol":"https","url":"https://a/v1080a","http_headers":{"Referer":"https://www.bilibili.com/"}},
                {"format_id":"30077","ext":"mp4","height":1080,"width":1920,"fps":30,"vcodec":"hvc1.1.6.L150.90","acodec":"none","tbr":418.333,"vbr":418.333,"filesize_approx":37580212,"dynamic_range":"SDR","protocol":"https","url":"https://a/v1080h"},
                {"format_id":"99999","ext":"mhtml","vcodec":"none","acodec":"none"},
                {"format_id":"sb0","ext":"mhtml","vcodec":"none","acodec":"none","format_note":"storyboard"}
            ]
        })
    }

    #[test]
    fn best_variant_ordering() {
        let variants = build_variants(&sample_root());
        // 1080p AVC (470k) > 1080p HEVC (418k) > 480p AVC > 480p HEVC
        assert_eq!(variants.len(), 4);
        assert_eq!(variants[0].format_selector, "30080+30280");
        assert_eq!(variants[0].height, Some(1080));
        assert_eq!(variants[0].codec_label, "H.264");
        assert!(!variants[0].progressive);
        assert!(variants[0].requires_headers);
        assert_eq!(variants[0].audio_format_id.as_deref(), Some("30280"));
        assert_eq!(variants[1].format_selector, "30077+30280");
        assert_eq!(variants[1].codec_label, "HEVC");
        assert_eq!(variants[2].height, Some(480));
        // 预估大小 = 视频约 42.2MB + 音频 14.5MB
        let total = variants[0].est_bytes.unwrap();
        assert!(total > 56_000_000 && total < 57_500_000, "total={total}");
        assert_eq!(variants[0].video_url.as_deref(), Some("https://a/v1080a"));
        assert_eq!(variants[0].audio_url.as_deref(), Some("https://a/a3"));
        assert_eq!(variants[0].res_tag().as_deref(), Some("1080P"));
    }

    #[test]
    fn same_resolution_higher_bitrate_wins() {
        // 1080P+ 高码率 (同分辨率更高码率, 即使 HEVC) 应排在 1080P AVC 前
        let root = json!({
            "duration": 100,
            "formats": [
                {"format_id":"a","ext":"m4a","vcodec":"none","acodec":"mp4a.40.2","abr":192,"url":"https://x/a"},
                {"format_id":"v1080_avc","ext":"mp4","height":1080,"fps":30,"vcodec":"avc1","acodec":"none","tbr":2000,"url":"https://x/1"},
                {"format_id":"v1080p_hevc","ext":"mp4","height":1080,"fps":30,"vcodec":"hev1","acodec":"none","tbr":6000,"url":"https://x/2"}
            ]
        });
        let vs = build_variants(&root);
        assert_eq!(vs[0].format_selector, "v1080p_hevc+a");
        assert_eq!(vs[1].format_selector, "v1080_avc+a");
    }

    #[test]
    fn progressive_and_manifest() {
        let root = json!({
            "duration": 60,
            "formats": [
                {"format_id":"22","ext":"mp4","height":720,"width":1280,"fps":30,"vcodec":"avc1","acodec":"mp4a.40.2","tbr":1500,"filesize":11250000,"url":"https://x/22.mp4","protocol":"https"},
                {"format_id":"hls-720","ext":"mp4","height":720,"width":1280,"fps":30,"vcodec":"avc1","acodec":"none","tbr":1400,"url":"https://x/master.m3u8","protocol":"m3u8_native"},
                {"format_id":"a","ext":"m4a","vcodec":"none","acodec":"mp4a.40.2","abr":128,"url":"https://x/a.m4a"}
            ]
        });
        let vs = build_variants(&root);
        // 720p 渐进式 tbr 1500 > 分离流 1400
        assert!(vs[0].progressive);
        assert_eq!(vs[0].format_selector, "22");
        let hls = vs
            .iter()
            .find(|v| v.format_selector.starts_with("hls-720"))
            .unwrap();
        assert!(hls.is_manifest);
    }

    #[test]
    fn codec_families() {
        assert_eq!(codec_family("avc1.640033").0, "H.264");
        assert_eq!(codec_family("hvc1.1.6.L150.90").0, "HEVC");
        assert_eq!(codec_family("av01.0.08M.08.0").0, "AV1");
        assert_eq!(codec_family("vp09.00.40.08").0, "VP9");
        assert_eq!(dr_info("SDR").1, 0);
        assert_eq!(dr_info("HDR10").1, 1);
        assert_eq!(dr_info("Dolby Vision").1, 3);
    }

    #[test]
    fn durl_format_without_codec_fields_is_kept() {
        // BiliBiliBangumi 匿名试看 durl 格式实测：只有 video_ext / audio_ext，没有 vcodec / acodec
        let root = json!({
            "duration": 1218.282,
            "formats": [{
                "format_id": "32",
                "ext": "mp4",
                "video_ext": "mp4",
                "audio_ext": "none",
                "height": 480,
                "protocol": "https",
                "url": "https://a/ep32.mp4",
                "filesize": 22956093,
                "format_note": "480P 标清",
                "http_headers": {"Referer": "https://www.bilibili.com/bangumi/play/ep3854829"}
            }]
        });
        let vs = build_variants(&root);
        assert_eq!(vs.len(), 1);
        assert_eq!(vs[0].format_selector, "32");
        assert!(vs[0].progressive);
        assert_eq!(vs[0].height, Some(480));
        assert_eq!(vs[0].codec_label, "编码未知");
        assert_eq!(vs[0].est_bytes, Some(22956093));
        assert!(vs[0].requires_headers);
        assert!(vs[0].label.starts_with("480P · 编码未知"));
        assert!(vs[0].detail.starts_with("单文件（视频 + 音频）："));
    }

    #[test]
    fn unknown_codec_format_without_ext_hint_uses_container_guess() {
        // 老数据没有 video_ext / audio_ext 时按 ext 兜底：m4a 纯音频、mp4 单文件
        let audio = parse_fmt(&json!({"format_id": "a1", "ext": "m4a", "url": "https://a/a.m4a"}))
            .expect("audio-only format should be kept");
        assert!(!audio.is_video);
        assert!(audio.is_audio_only);
        let video = parse_fmt(&json!({"format_id": "v1", "ext": "mp4", "url": "https://a/v.mp4"}))
            .expect("muxed format should be kept");
        assert!(video.is_video);
        assert!(video.has_audio);
    }

    #[test]
    fn explicit_none_acodec_stays_video_only() {
        let f = parse_fmt(&json!({
            "format_id": "v1", "ext": "mp4", "vcodec": "avc1.640033", "acodec": "none",
            "url": "https://a/v.mp4"
        }))
        .unwrap();
        assert!(f.is_video);
        assert!(!f.has_audio);
    }

    #[test]
    fn param_dropdowns_pick_best_matching_variant() {
        let vs = build_variants(&sample_root());
        let dims = param_dimensions(&vs, 0);
        let res = dims.iter().find(|d| d.id == "res").unwrap();
        assert_eq!(res.options, vec!["1080P", "480P"]);
        assert_eq!(res.selected, "1080P");
        let codec = dims.iter().find(|d| d.id == "codec").unwrap();
        assert_eq!(codec.options, vec!["H.264", "HEVC"]);
        assert_eq!(codec.selected, "H.264");
        let ext = dims.iter().find(|d| d.id == "ext").unwrap();
        assert_eq!(ext.options, vec!["mp4"]);
        // 帧率 / 动态范围 / 下载形态只有一个取值时不展示
        assert!(dims.iter().all(|d| !matches!(d.id, "fps" | "dr" | "form")));
        // 切到 HEVC 保持 1080P
        let idx = pick_variant_with(&vs, 0, "codec", "HEVC").unwrap();
        assert_eq!(vs[idx].format_selector, "30077+30280");
        // 切到 480P 保持 H.264
        let idx = pick_variant_with(&vs, 0, "res", "480P").unwrap();
        assert_eq!(vs[idx].format_selector, "30032+30280");
        // 480P 下再切 HEVC
        let idx2 = pick_variant_with(&vs, idx, "codec", "HEVC").unwrap();
        assert_eq!(vs[idx2].format_selector, "30033+30280");
        // 480P 下可选编码仍为两种
        let dims480 = param_dimensions(&vs, idx);
        let codec480 = dims480.iter().find(|d| d.id == "codec").unwrap();
        assert_eq!(codec480.options, vec!["H.264", "HEVC"]);
        // 不存在的组合返回 None
        assert!(pick_variant_with(&vs, 0, "ext", "webm").is_none());
    }

    #[test]
    fn param_dropdowns_show_form_dimension_when_mixed() {
        let root = json!({
            "duration": 60,
            "formats": [
                {"format_id":"22","ext":"mp4","height":720,"width":1280,"fps":30,"vcodec":"avc1","acodec":"mp4a.40.2","tbr":1500,"url":"https://x/22.mp4","protocol":"https"},
                {"format_id":"hls-720","ext":"mp4","height":720,"width":1280,"fps":30,"vcodec":"avc1","acodec":"none","tbr":1400,"url":"https://x/master.m3u8","protocol":"m3u8_native"},
                {"format_id":"a","ext":"m4a","vcodec":"none","acodec":"mp4a.40.2","abr":128,"url":"https://x/a.m4a"}
            ]
        });
        let vs = build_variants(&root);
        let dims = param_dimensions(&vs, 0);
        let form = dims.iter().find(|d| d.id == "form").unwrap();
        assert_eq!(form.selected, "单文件（含音频）");
        assert_eq!(form.options.len(), 2);
        let idx = pick_variant_with(&vs, 0, "form", "音视频分离（自动合并）").unwrap();
        assert_eq!(vs[idx].format_selector, "hls-720+a");
    }

    #[test]
    fn summary_lines_for_best_variant() {
        let vs = build_variants(&sample_root());
        let a = Analysis {
            url: "https://www.bilibili.com/video/BV1VxU8zmEXE/".into(),
            webpage_url: "https://www.bilibili.com/video/BV1VxU8zmEXE/".into(),
            video_id: "BV1VxU8zmEXE".into(),
            title: "示例".into(),
            uploader: "大咖视野".into(),
            duration: Some(719.0),
            extractor_key: "BiliBili".into(),
            site: "哔哩哔哩".into(),
            thumbnail_url: None,
            view_count: Some(953428),
            upload_date: Some("2026-12-18".into()),
            width: Some(1920),
            height: Some(1080),
            variants: vs,
            selected: 0,
            is_bilibili: true,
            best_height: Some(1080),
            notice: None,
        };
        let (spec, extra) = summary_lines(&a);
        assert!(spec.starts_with("最高可下载规格：1080P · H.264 · 470 kbps · 30 fps · mp4"));
        assert!(spec.contains("音频 AAC 162 kbps"));
        assert!(spec.contains("约 54.1 MB"));
        assert!(spec.contains("音视频分离（自动合并）"));
        assert!(extra.contains("站点 哔哩哔哩"));
        assert!(extra.contains("提取器 BiliBili"));
        assert!(extra.contains("视频 ID BV1VxU8zmEXE"));
        assert!(extra.contains("时长 11:59"));
        assert!(extra.contains("分辨率 1920×1080"));
        assert!(extra.contains("播放 95.3 万"));
        assert!(extra.contains("发布 2026-12-18"));
        assert!(extra.contains("作者 大咖视野"));
        assert!(extra.contains("可选档位 4 个"));
        assert!(extra.contains("格式选择器 30080+30280"));
        assert!(extra.contains("需平台请求头"));
    }
}
