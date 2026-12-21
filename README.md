# AnyVideo · 任意视频下载器

> **A**ny **V**ideo **C**an **B**e **D**ownloaded —— 基于 Rust 开发的 Windows 桌面软件：粘贴一个视频链接，识别视频信息与画质档位（默认选中最高画质），一键下载到本地，或转换为迅雷可下载的 `thunder://` 链接。

- 发布形态：绿色版文件夹 `dist\AnyVideo\`（`AnyVideo.exe` + `bin\` 引擎），双击 `AnyVideo.exe` 即用，无需安装。推送到 `main` 后由 GitHub Actions 自动测试、打包并发布 Release（Build Version `x.y.zz`，附完整绿色版 zip 与独立 `AnyVideo.exe`）。
- 仓库只提交源码与资源：`target/`、`dist/`（含上百 MB 的 FFmpeg / yt-dlp 二进制）不入库；按下方「开发与构建」可一键还原完整绿色版。
- 设计约定与术语：见 [`GLOSSARY.md`](GLOSSARY.md) 与 [`docs/adr/`](docs/adr)。

![AnyVideo Logo](assets/icon.png)

## 支持的视频网站

AnyVideo 本身不维护固定站点白名单，解析能力来自托管的 [yt-dlp](https://github.com/yt-dlp/yt-dlp) 引擎。当前随包分发的引擎版本是 **yt-dlp 2026.12.12**，运行 `--list-extractors` 实际可列出 **1756 个提取器**（覆盖全球 1000 多个音视频站点；厂商子站、分类页各算一个提取器，所以数字大于站点数；其中 134 条在当前版本标注为 `CURRENTLY BROKEN`），另有通用「直链提取器」兜底。

### 国内常见平台

| 平台 | 提取器 | 备注 |
| --- | --- | --- |
| 哔哩哔哩 | BiliBili、BiliBiliBangumi、BilibiliAudio 等 | 已实测：匿名可拿到 1080P，更高画质需登录态 |
| 抖音 | Douyin | 受平台风控影响时，更新 yt-dlp 后重试 |
| 小红书 | XiaoHongShu | — |
| 微博 | Weibo、WeiboVideo、WeiboUser | — |
| AcFun | AcFunVideo、AcFunBangumi | — |
| 西瓜视频 / 百度视频 / 搜狐视频 / 知乎 | Ixigua、BaiduVideo、Sohu、SohuV、Zhihu | — |
| 爱奇艺 / 优酷 | iqiyi、youku | 仅限普通可播放内容；会员 DRM 或强制登录内容可能失败 |
| 虎牙 / 斗鱼 | huya、DouyuTV | 直播 / 回放能否下载取决于平台 |
| 央视网 | CCTV | — |
| 网易云音乐 / QQ 音乐 / 喜马拉雅 | netease、qqmusic、ximalaya | 偏向 MV 与可下载音频 |

> 当前版本**没有**内置提取器、不能直接下载的平台：腾讯视频（v.qq）、芒果 TV、快手、酷狗、PPTV、咪咕。

### 海外常见平台

YouTube（含 clip）、TikTok、X（Twitter）、Instagram、Facebook、Reddit、Vimeo、Twitch、Dailymotion、Pinterest、Snapchat、LinkedIn、TED、SoundCloud、Bandcamp、NicoNico、TwitCasting、17live 等。

> Netflix、Disney+、Prime Video 等流媒体平台的会员正片受 DRM 保护，无法下载。

### 通用兜底能力

- **直接媒体直链**：任意 `http/https` 的 `.mp4 / .webm / .m3u8 / .mpd / .flv` 等直链或清单流（HLS / DASH），分片流会被自动合并。
- **含内嵌视频的普通网页**：页面里有 HTML5 `<video>`、JSON-LD 等可直接获取的媒体地址时，也能识别。

### 边界与更新

1. 当前版本每次只解析单条视频链接；合集 / 播放列表只取单个视频（整季批量规划在 v1.1）。
2. 站点规则变化很快：「设置 → 下载引擎 → 检查 yt-dlp 更新」可一键更新引擎，获得最新站点支持与修复。
3. 软件「设置」页底部以小字展示同一份常见平台清单（源码见 `src/sites.rs`）。
4. 查看完整清单：运行 `bin\yt-dlp.exe --list-extractors`（需先构建或解压绿色版）。

## 功能（v1）

- **解析任意视频链接**：内置托管引擎 yt-dlp（覆盖 B 站、YouTube、抖音等数千个站点与直链），并留出可扩展的原生 Rust `Extractor` 接口。
- **视频信息卡**：封面、标题、作者、时长、分辨率、播放量、发布日期、站点。
- **画质档位（Variant）**：解析结果整理为可读档位（分辨率 / 帧率 / HDR / 编码 / 码率 / 预计大小），默认选中 **Best Variant（最高画质）**；音视频分离流（如 B 站 DASH）由 FFmpeg 自动合并为完整成片。
- **一键下载**：进度条、百分比、速度、已下载 / 总量、剩余时间、合并阶段提示；支持取消、失败或取消后重试（断点续传）、打开文件 / 文件夹。
- **批量解析**：一次粘贴多行 URL，解析完成后逐项 / 全部加入下载队列；并发下载数可调（默认 2）。
- **迅雷交接（Thunder Handoff）**：
  - 「复制迅雷链接」：单文件档位生成 1 条 `thunder://`；分离流档位生成「视频流 + 音频流」2 条链接并明确提示防盗链 403 风险；
  - 「用迅雷打开」：同时复制并唤起本机迅雷协议；
  - 「导出 .txt」：导出带说明注释的 Thunder Link 文本；
  - 合并好的最高清成片只由「一键下载」产出（本地 FFmpeg 合并）。
- **登录态（Login State）**：设置中可选「从浏览器读取登录态（Edge / Chrome / Firefox）」或「粘贴 Cookie 字符串 / Netscape cookies.txt」；未配置时对 B 站展示 Anonymous Limit 提示（匿名一般最高 1080P，1080P 高码率 / 4K / HDR / 杜比视界等需登录态，部分还需大会员）。
- **下载历史**：完成 / 失败 / 取消的任务持久化，重启后仍可查看与打开文件。
- **托管引擎（Managed Engine）**：程序自动定位 `bin/yt-dlp.exe`、`bin/ffmpeg.exe`、`bin/ffprobe.exe`；缺失时自动补下载；设置中可一键更新 yt-dlp、重新检测、手动指定路径。
- **软件本体更新（Application Update）**：启动时每天自动检查一次 GitHub 最新 Release（可关闭），也可在「设置 → 软件更新」手动检查；发现新版本后由用户确认下载独立 `AnyVideo.exe`，校验后自动替换并重启，失败自动回滚。只替换程序本体，不动 `bin\` 引擎与用户数据。
- **设置页支持站点小字**：在「设置 → 支持的视频网站」中以小字列出国内 / 海外 / 通用清单与数量说明。
- **可读错误提示**：不支持链接、需要登录、网络 / 代理、档位不可用、视频不存在、浏览器 Cookie 读取失败等都会转换为中文说明。

## 快速开始

1. 获取绿色版文件夹 `dist\AnyVideo\`（从 Releases 下载，或按「开发与构建」自行构建），双击 `AnyVideo.exe`。
2. 粘贴视频链接（或点「读取剪贴板」）→ 点「解析链接」。
3. 在视频卡片中确认档位（默认已是最高画质）→ 点「一键下载」。
4. 需要交给迅雷时：点「复制迅雷链接」粘贴到迅雷新建任务，或「用迅雷打开」/「导出 .txt」。

默认下载目录：`C:\Users\<用户名>\Downloads\AnyVideo`，文件名格式 `标题 [1080P].mp4`（重名自动追加 ` (2)`、` (3)`…）。

```
dist\AnyVideo\
├── AnyVideo.exe        7.7 MB   Rust + egui 主程序（无控制台窗口，内嵌 Logo 图标）
├── bin\yt-dlp.exe      22.6 MB  站点解析 / 下载引擎（v2026.12.12）
├── bin\ffmpeg.exe      105 MB   音视频合并
├── bin\ffprobe.exe     105 MB   媒体探测
└── 使用说明.txt
```

> 运行环境：Windows 10/11 x64。若把 `AnyVideo.exe` 单独拷走，首次启动会自动把引擎补下载到 `%LOCALAPPDATA%\AnyVideo\bin`。

## 示例：下载 B 站示例视频的最清晰版本

链接：`https://www.bilibili.com/video/BV1VxU8zmEXE/`（《GPT6.3 Astra回答“人应该怎样度过一生？”竟然如此感性和通透！》，大咖视野，11:59，1920×1080）

- 解析结果：12 个档位（1080P / 720P / 480P / 360P × H.264 / HEVC / AV1 分离流），默认选中 `1080P · H.264 · 470 kbps · 约 54.1 MB`（`30080+30280`，视频流 + 最佳音频流自动合并）。
- 实测下载产物：`54.57 MB`，`h264 1920×1080 + aac`，时长 `718.67s`（ffprobe 校验）。
- 登录态说明：匿名通过 yt-dlp 提取器可拿到 1080P；1080P 高码率 / 4K / HDR / 杜比视界等档位需要在「设置」导入登录态（部分需大会员）。

## 设置说明

| 设置项 | 说明 |
| --- | --- |
| 下载位置 | 默认 `Downloads\AnyVideo`，可改目录或打开 |
| 从浏览器读取 | 让 yt-dlp 用 `--cookies-from-browser` 读取本机 Edge / Chrome / Firefox 登录态 |
| 粘贴 Cookie | 支持 `SESSDATA=xxx; bili_jct=xxx` 这类 Cookie 字符串，或 Netscape 格式 cookies.txt 全文；优先于浏览器读取 |
| 并发下载数 | 1–4，默认 2 |
| 代理 | 如 `http://127.0.0.1:7890`、`socks5://127.0.0.1:1080`，留空直连 |
| 下载引擎 | 查看 yt-dlp 版本与 FFmpeg 状态；检查 yt-dlp 更新；重新检测；打开工具目录；高级：手动指定 yt-dlp.exe / FFmpeg 目录 |
| 软件更新 | 查看当前 Build Version；手动检查新版本并「下载并安装」（只替换 `AnyVideo.exe`，需无进行中的下载任务）；开关「启动时自动检查更新（每天最多一次）」；开发构建不启用自动检查与一键安装 |
| 支持的视频网站 | 小字列出当前引擎内置的国内 / 海外 / 通用清单与数量、边界说明 |

数据目录：`%LOCALAPPDATA%\AnyVideo\`（`settings.json` 设置、`history.json` 下载历史、`cookies.txt` 临时 Cookie、`bin\` 自动补下载的引擎）。凭据只保存在本机，不会上传。

## 常见问题

- **为什么 B 站最高只显示 1080P？** 匿名访问只开放到 1080P；1080P 高码率 / 4K / HDR / 杜比视界需要登录态（部分还需大会员）。在「设置」里从浏览器读取登录态，或粘贴 Cookie（`SESSDATA=...`）。
- **Chrome 读取登录态失败？** 新版 Chrome 在 Windows 上启用了 App-Bound 加密，yt-dlp 可能无法复制 Cookie 数据库；请关闭浏览器后重试，或改用「粘贴 Cookie」。
- **迅雷下载 403 / 只有分离的两条链接？** 最高画质通常是 DASH 音视频分离流，且平台校验 Referer/Cookie，迅雷无法携带请求头也无法自动合并；界面已明确提示。完整成片请用「一键下载」。
- **直链有时效**：平台直链通常几小时后过期，复制/导出的迅雷链接请尽快使用；过期后重新解析即可。
- **引擎缺失 / 被杀毒软件拦截？** 设置页点「重新检测引擎」，或在设置中手动指定 `yt-dlp.exe` 与 FFmpeg 目录。
- **某个站点解析失败？** 先在「设置 → 下载引擎」点「检查 yt-dlp 更新」；仍失败多半是该站点风控 / 改版或需要登录态。

## 架构与扩展

```
VERSION             仓库根版本文件：只写 x.y（如 0.1），zz 由 CI 按已有 tag 推导
.github/workflows/release.yml  推送 main（忽略纯文档）或手动触发：测试 → 构建 → 打包 → 发布 Release
packaging/使用说明.txt          使用说明模板，CI 打包时把 {{VERSION}} 替换为 Build Version
assets/
├── icon.png         1024×1024 Logo 母版（透明底圆角方形）
├── icon-256.png     256×256，运行时窗口图标（include_bytes!）
└── icon.ico         多尺寸图标（16/24/32/48/64/128/256）
build.rs             把 icon.ico 作为 PE 图标资源链入 AnyVideo.exe，并按 VERSION / ANYVIDEO_VERSION 注入展示版本与文件版本信息
src/
├── main.rs         AnyVideo.exe 入口（eframe/egui 窗口 + 运行时窗口图标）
├── app.rs          UI 状态机：解析流程、预览卡、批量队列、任务列表、设置页（含软件更新卡片）、事件循环
├── theme.rs        配色、字体（系统微软雅黑 + 粗体）、样式与按钮/卡片组件
├── models.rs       领域模型：Settings / Tools / Variant / Analysis / Task / StreamPlan / ReleaseInfo / Event
├── variants.rs     yt-dlp formats → Variant 列表、Best Variant 排序、去重、大小估算、标签
├── thunder.rs      Thunder Link 编码/解码、Variant → 链接、风险说明、导出文本
├── engine.rs       yt-dlp 子进程：解析（-J）、下载（进度模板逐行解析）、合并、取消、错误翻译
├── extractor.rs    Extractor trait + ExtractorRegistry + YtDlpExtractor（默认实现）
├── tools.rs        Managed Engine 定位、版本探测、缺失自动补下载、yt-dlp 更新
├── update.rs       Application Update：检查最新 Release、下载独立 AnyVideo.exe、PE 校验、PowerShell 自替换与回滚
├── version.rs      Build Version（x.y.zz）解析/比较，当前构建版本与是否正式构建
├── cookies.rs      Login State → cookies.txt（Cookie 字符串自动转 Netscape 格式）
├── store.rs        Download Task 存储 + 下载历史持久化（最多保留 60 条终态）
├── sites.rs        支持站点简表（设置页小字与 README 共用口径）
├── settings.rs     %LOCALAPPDATA%\AnyVideo 路径与设置读写
├── util.rs         字节/时长/码率格式化、文件名清洗、URL 校验、打开文件/文件夹
└── bin/avcli.rs    命令行调试工具（与 GUI 共用核心库）
```

### Logo 与图标（窗口 / 任务栏 / 任务管理器）

- Logo 设计：青蓝→靛蓝渐变的圆角方形底，中央是「播放三角形 + 向下下载箭头 + 底座横条」融为一体的白色符号，16px 下仍可辨认。
- **exe 图标资源**：`build.rs` 调用 `winresource` 把 `assets/icon.ico`（7 个尺寸）编译进 PE 资源，并写入 `ProductName=AnyVideo`、`ProductVersion` / `FileVersion`（来自 `VERSION` 与 CI 注入的 `ANYVIDEO_VERSION`，如 `0.1.01` → `FileVersion 0.1.1.0`）等版本信息。资源管理器、任务栏固定 / 分组、**任务管理器运行中进程的图标**都读取这一资源。
- **运行时窗口图标**：`src/main.rs` 通过 `ViewportBuilder::with_icon(...)` 载入 `assets/icon-256.png`，覆盖窗口左上角、任务栏与 Alt-Tab 的图标。
- 修改 Logo 时替换 `assets/` 三个文件后重新 `cargo build --release` 即可。

### 扩展点：新增原生站点解析器

`Extractor` 注册后会优先于 yt-dlp 匹配；只需实现 trait 并在 `ExtractorRegistry::default_registry()` 中 `register`：

```rust
use anyvideo::extractor::{ExtractContext, Extractor, ExtractorRegistry};
use anyvideo::models::Analysis;

struct MySiteExtractor;

impl Extractor for MySiteExtractor {
    fn name(&self) -> &'static str { "my-site" }
    fn matches(&self, url: &str) -> bool { url.contains("my-site.example.com/video/") }
    fn extract(&self, url: &str, _ctx: &ExtractContext<'_>) -> Result<Analysis, String> {
        // 调站点 API，构造 Analysis { title, uploader, variants, ... }
        todo!()
    }
}

let mut registry = ExtractorRegistry::default_registry();
registry.register(Box::new(MySiteExtractor));
```

### 依赖的关键不变量

- `Variant.format_selector` 是 yt-dlp 的 `-f` 选择器（如 `30080+30280` 或 `22`），下载线程按它执行。
- `Variant.streams()` 给出下载流计划（`video` / `audio` / `single` 与预计大小），进度按流加权汇总。
- 下载输出名由 `out_dir` + `out_base` 决定（`--paths` + `-o "{out_base}.%(ext)s"`），完成路径优先取 `[Merger]` 输出，其次按前缀扫描目录兜底。
- 解析 yt-dlp stdout 必须**按字节逐行读取**再做有损解码：yt-dlp 的 stdout 可能夹杂非 UTF-8 字节（本地编码的中文警告），直接用 UTF-8 `lines()` 遇到非法字节会提前断管，导致子进程在 Windows 上报 `Errno 22`。

## 开发与构建

```powershell
cargo test                 # 27 个单元测试：Variant 排序、Thunder、Cookie、错误映射、进度解析、Build Version、Release 解析、自替换脚本等
cargo run --bin AnyVideo   # 调试运行 GUI（带控制台，便于看日志；显示 0.1.00-dev，不启用自动更新）
cargo run --bin avcli -- analyze "https://www.bilibili.com/video/BV1VxU8zmEXE/"
cargo run --bin avcli -- download "<url>" "30080+30280" ".\out" --base "demo [1080P]"
cargo build --release --bin AnyVideo   # 本地产物 target\release\AnyVideo.exe（未注入版本时显示 0.1.00-dev）
$env:ANYVIDEO_VERSION = "0.1.01"; cargo build --release --locked --bin AnyVideo   # 模拟正式构建：写入 0.1.01 版本信息
```

### 版本号与自动发布（GitHub Actions）

- `VERSION` 只写 `x.y`；`zz` 由 `.github/workflows/release.yml` 取已有 `vX.Y.*` tag 最大值 + 1 并两位补零（首版 `0.1.01`，超 99 自然变三位）。升级 `y` 改 `VERSION` 即可。
- 推送到 `main` 自动触发（纯文档改动 `**.md`、`docs/**`、`LICENSE`、`.gitignore` 经 `paths-ignore` 跳过；也可手动 `workflow_dispatch`）。
- 流程：`cargo test --locked` → `cargo build --release --locked --bin AnyVideo` → 现场拉取最新 yt-dlp 与 FFmpeg essentials → 打包 `AnyVideo-v<x.y.zz>-win64.zip`（解压得到 `AnyVideo\` 目录，含 `使用说明.txt`）→ 打 tag `v<x.y.zz>` → 创建 Release（标题 `AnyVideo v<x.y.zz>`，自动生成说明），同时附独立资产 `AnyVideo.exe` 供 Application Update 使用。
- 同一 commit 至多对应一个 Build Version：测试或构建失败不留 tag；重跑或对已发布 commit 手动 dispatch 会复用已有版本并覆盖资产；要发新号请推新提交。
- 本地手工打包绿色版仍可按需操作：复制 `target\release\AnyVideo.exe` 到 `dist\AnyVideo\`，在 `bin\` 放好 `yt-dlp.exe`、`ffmpeg.exe`、`ffprobe.exe`，把 `packaging/使用说明.txt` 的 `{{VERSION}}` 替换为版本号后保存为 `dist\AnyVideo\使用说明.txt`。

## v1.1 规划（未包含在本版）

字幕 / 封面 / 弹幕单独下载、B 站内置扫码登录、整季播放列表批量、转码剪辑。

## 许可证

[MIT](LICENSE) © 2026 janycode

## 免责声明

本工具仅供个人学习与备份已获授权访问的内容。请遵守各平台服务条款与版权法规，勿用于侵权用途。