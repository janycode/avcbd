# 0002 Rust 本体 + 托管的 yt-dlp / FFmpeg 引擎

“任意视频链接都能下载”要求覆盖数千个站点，而各站点的签名与反爬规则每周都在变化；用 Rust 重写全部站点解析器既不可能长期维护，也无法兑现“任意”。因此软件本体（界面、任务队列、数据模型、Variant 排序、Thunder Handoff、扩展接口）全部用 Rust 实现，站点解析与音视频合并交给程序托管的 `yt-dlp.exe`（独立可执行文件，不依赖 Python）和 `ffmpeg.exe`。Rust 侧定义 `Extractor` trait：默认实现是驱动托管 yt-dlp 的 `YtDlpExtractor`，未来给某个站点写原生 Rust 解析器时只需实现该 trait 并注册，不需要改动界面与任务系统。