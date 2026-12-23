# AnyVideo · 任意视频下载器

> **A**ny **V**ideo **C**an **B**e **D**ownloaded —— 基于 Rust 开发的 Windows 桌面软件：粘贴一个视频链接，识别视频信息与画质档位（默认选中最高画质），一键下载到本地，或转换为迅雷可下载的 `thunder://` 链接。

- 发布形态：绿色版文件夹 `dist\AnyVideo\`（`AnyVideo.exe` + `bin\` 引擎），双击 `AnyVideo.exe` 即用，无需安装。推送到 `main` 后由 GitHub Actions 自动测试、打包并发布 Release（Build Version `x.y.zz`，附完整绿色版 zip 与独立 `AnyVideo.exe`）。
- 仓库只提交源码与资源：`target/`、`dist/`（含上百 MB 的 FFmpeg / yt-dlp 二进制）不入库；按下方「开发与构建」可一键还原完整绿色版。
- 设计约定与术语：见 [`GLOSSARY.md`](GLOSSARY.md) 与 [`docs/adr/`](docs/adr)。

![AnyVideo Logo](assets/icon.png)

## 界面截图

![AnyVideo 主界面：解析 B 站视频链接](docs/screenshots/main.png)

> 上图：粘贴 B 站视频链接 `https://www.bilibili.com/video/BV1VxU8zmEXE/` 并解析后的主界面——顶栏显示正在下载 pill 与 B 站登录态 pill（「B站 · 年度大会员」，用户名悬停可见）以及分段式「下载 / 设置」切换，引擎就绪后版本号收进设置页不再常驻顶栏；链接卡下方即时显示“网站 / 登录态 / 会员”状态 pill；预览卡含等比缩放不变形的封面、标题与元数据、「清晰度」下拉与「默认最高画质」pill、已选档位一行摘要；其余联动参数、两行绿色解析摘要与流明细收进默认收起的「高级参数与解析详情」折叠区，登录字段提示收进「登录凭据说明」折叠区；底部为「一键下载」「复制迅雷链接」「用迅雷打开」「导出 .txt」。

> 说明：上方为界面美化前的旧截图，最新 Aurora 风格效果见下方「界面设计示意图」与「实现效果图」。

### 界面设计示意图

![AnyVideo 界面美化设计示意图（Aurora 方向）](docs/design/anyvideo-ui-concept.png)

> 上图：1440×980 主界面设计示意图（Aurora 方向：深空极光背景、玻璃卡片、渐变按钮、富清晰度下拉、底部任务面板）。规格源见 [`docs/design/anyvideo-ui-concept.html`](docs/design/anyvideo-ui-concept.html)，100% 还原实施方案见 [`docs/design/anyvideo-ui-redesign-plan.md`](docs/design/anyvideo-ui-redesign-plan.md)。

### 实现效果图

![AnyVideo 界面美化实现效果](docs/design/anyvideo-ui-implemented.png)

> 上图：按设计示意图实现后的主界面渲染效果（1440×980 内容区，调试夹具样例数据）。

### 界面速览

| 区域 | 内容 |
| --- | --- |
| 顶栏 | Logo 与标语、正在下载 pill（`正在下载(正在下载数/并发下载数)`，如 `正在下载(2/4)`，并发下载数在设置页配置，范围 1–10；点击可展开 / 收起底部任务面板）、B 站登录态 pill（`B站 · 年度大会员` / `B站 未登录（匿名）`，用户名与完整状态悬停可见）、引擎 pill（仅在初始化中 / 异常时出现，就绪后版本号在「设置 → 下载引擎」查看）、一体式分段控件「下载 / 设置」 |
| 链接卡 | 链接输入框（单条链接保持单行高度，一次粘贴多行批量解析时自动增高到最多 3 行，Ctrl + Enter 快速解析）、「读取剪贴板」「清空」「解析链接」；粘贴 URL 后输入框下方即时显示「网站 / 登录态 / 会员」三个状态 pill；未自动拿到登录态时状态 pill 旁出现 ⓘ 图标，点击弹出操作步骤面板（Chrome / Edge 配置地址带复制小图标） |
| 预览卡 | 等比缩放封面（固定 272×153 圆角底板，按原图比例居中不变形，左上角清晰度角标、右下角时长角标）、标题、站点 / 时长 / 分辨率、发布日期 / 视频 ID；「清晰度」下拉与「默认最高画质」pill、已选档位一行摘要；默认收起的「高级参数与解析详情」折叠区（其余联动参数下拉、绿色两行解析摘要、视频流 / 音频流明细）；提示条（试看提示 / 番剧合集提示 / 未配置登录态提示，长解释收进「详情」）；默认收起的「登录凭据说明」折叠区；音视频分离流提示条 |
| 下载参数 | 主下拉为「清晰度」；「视频编码 / 视频格式 / 帧率 / 动态范围 / 下载形态」在「高级参数与解析详情」折叠区内（选项联动、默认最高） |
| 操作按钮 | 一键下载、复制迅雷链接、用迅雷打开、导出 .txt、保存目录提示 |
| 任务面板 | 位于下载页底部（内容不足一屏时自动吸底）：标题行显示「下载任务」、任务计数徽标（进行中 / 已完成 / 失败）、总速度与「清空已完成」，点击标题行或顶栏“正在下载”pill 展开 / 收起；无任务时始终展开显示“三步开始下载”引导；展开后列出下载任务与历史（排队 / 下载中 / 合并中 / 已完成 / 失败 / 已取消 状态、渐变进度条与速度、打开文件 / 打开文件夹 / 移除 / 重试 / 取消）；新任务入列自动展开一次 |
| 设置页 | 左侧设置分类常驻可见（登录态、下载位置、各站点登录字段说明、下载与网络、下载引擎、支持的视频网站、软件更新、关于），默认选中“登录态”，右侧只显示当前分类内容；登录态含启动自检、各浏览器运行状态、ⓘ 操作步骤与粘贴 Cookie |

## 支持的视频网站

AnyVideo 本身不维护固定站点白名单，解析能力来自托管的 [yt-dlp](https://github.com/yt-dlp/yt-dlp) 引擎。当前随包分发的引擎版本是 **yt-dlp 2026.12.12**，运行 `--list-extractors` 实际可列出 **1756 个提取器**（覆盖全球 1000 多个音视频站点；厂商子站、分类页各算一个提取器，所以数字大于站点数；其中 134 条在当前版本标注为 `CURRENTLY BROKEN`），另有通用「直链提取器」兜底。

### 国内常见平台

| 平台 | 提取器 | 备注 |
| --- | --- | --- |
| 哔哩哔哩 | BiliBili、BiliBiliBangumi、BilibiliAudio 等 | 已实测：普通投稿匿名可拿到 1080P，更高画质需登录态；番剧 / 会员内容匿名通常只有 480P 试看片段，完整正片需大会员登录态 |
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
- **预览卡**：默认只展示封面（固定 224×126 圆角底板，封面按原图宽高比等比缩放后居中绘制、直接画在底板上不进排版流，如 B 站番剧 270×393 竖版封面不变形，右侧标题与信息文字从底板右侧起排不重叠）、标题、作者、时长、分辨率、播放量、发布日期、站点、「清晰度」下拉、已选档位一行摘要与主操作按钮；其余细节收进默认收起的「高级参数与解析详情」折叠区。
- **解析结果摘要（绿色小字）**：解析完成后在预览卡「高级参数与解析详情」折叠区内以两行绿色小字给出“最高可下载规格”（清晰度 / 编码 / 码率 / 帧率 / 动态范围 / 容器 / 音频 / 预计大小 / 下载形态）与“解析参数”（站点、提取器、视频 ID、时长、分辨率、播放量、发布日期、作者、可选档位数、格式选择器、是否需要请求头等）。
- **画质档位（Variant）**：解析结果整理为可读档位（分辨率 / 帧率 / HDR / 编码 / 码率 / 预计大小），默认选中 **Best Variant（最高画质）**；预览卡与批量队列的主下拉为 **清晰度**，其余维度（**视频编码 / 视频格式 / 帧率 / 动态范围 / 下载形态**，有多个取值才展示）收在「高级参数与解析详情」折叠区内，选项随其他维度联动，默认仍为最高；音视频分离流（如 B 站 DASH）由 FFmpeg 自动合并为完整成片。
- **一键下载**：进度条、百分比、速度、已下载 / 总量、剩余时间、合并阶段提示；支持取消、失败或取消后重试（断点续传）、打开文件 / 文件夹。
- **批量解析**：一次粘贴多行 URL，解析完成后逐项 / 全部加入下载队列；并发下载数可调（1–10，默认 2），顶栏实时显示 `正在下载(正在下载数/并发下载数)`。
- **迅雷交接（Thunder Handoff）**：
  - 「复制迅雷链接」：单文件档位生成 1 条 `thunder://`；分离流档位生成「视频流 + 音频流」2 条链接并明确提示防盗链 403 风险；
  - 「用迅雷打开」：同时复制并唤起本机迅雷协议；
  - 「导出 .txt」：导出带说明注释的 Thunder Link 文本；
  - 合并好的最高清成片只由「一键下载」产出（本地 FFmpeg 合并）。
- **登录态（Login State）**：设置中可选“从浏览器读取登录态（Edge / Chrome / Firefox）”或“粘贴 Cookie 字符串 / Netscape cookies.txt”；未配置时对 B 站展示 Anonymous Limit 提示（匿名一般最高 1080P，番剧 / 大会员内容只能获取试看片段，1080P 高码率 / 4K / HDR / 杜比视界等需登录态，部分还需大会员）。番剧只解析到试看片段时，预览卡会单独给出试看提示。
- **B 站番剧合集链接（/bangumi/play/ss…）**：yt-dlp 的 BiliBiliBangumiSeason 只从页面 ld+json 取信息，带 Cookie 时 B 站返回的新版页面不含该块会直接报 `Unable to extract info`；本软件改为先查 B 站官方剧集接口（section 取正片列表、view 取合集名与 `new_ep`），定位合集页默认打开的**当前最新一话**（如 ss28747 → 第 205 话 ep3854829，而不是第 1 话，也不会误取未播出的预告），再用单话（ep）链接做正常解析；预览卡提示合集名、总话数与当前话数（要看其他话粘贴对应单话链接即可）；b23.tv 短链会先展开再判断。
- **启动自检（浏览器与账号状态）**：软件启动时后台检测本机 Edge / Chrome / Firefox 的安装与运行状态、B 站登录态与会员标记（大会员 / 非大会员）。优先用粘贴的 Cookie 调 B 站 nav 接口；否则遍历本机所有已安装浏览器（配置的优先，再按 Edge / Chrome / Firefox）：运行中的 Chrome / Edge 可通过浏览器自带的本地远程调试端口（在 chrome://inspect/#remote-debugging 或 edge://inspect/#remote-debugging 勾选“Allow remote debugging for this browser instance”，首次连接在浏览器弹窗点“允许”）直接读到 `SESSDATA`、`bili_jct` 等 Cookie；未运行的浏览器与 Firefox 通过 yt-dlp 导出 Cookie。找到已登录 B 站的浏览器就自动用于解析与下载（Cookie 只保存在内存，不落盘）；全部不可用时列出各浏览器探测结果并回退匿名，避免解析直接失败。检测结果显示在顶栏状态 pill 与“设置 → 登录态”的启动自检区；链接输入框粘贴 URL（非空）后，输入框下方即时显示“网站 / 登录态 / 会员”三个状态 pill，无需等到解析完成；未能自动拿到登录态时，状态 pill 旁出现 ⓘ 图标，点击后弹出“获取 B 站登录态的操作步骤”面板（再次点击图标、点击面板外或按 Esc 关闭），其中 Chrome / Edge 两个配置地址后各带复制小图标，点击即复制并显示“已复制”，面板末尾附当前各浏览器探测结果，不占用界面空间。设置页左侧设置分类常驻可见，默认选中“登录态”，右侧只显示当前分类内容。
- **各站点登录字段说明**：设置页固定列出各视频网站需要粘贴的登录字段（如哔哩哔哩 SESSDATA、X auth_token + ct0、Instagram sessionid、TikTok sid_tt 等）与获取方式；解析完成后预览卡底部还有默认收起的「登录凭据说明」折叠区（需要粘贴的字段、获取方式、当前登录状态）。
- **下载历史**：完成 / 失败 / 取消的任务持久化，重启后仍可查看与打开文件。
- **托管引擎（Managed Engine）**：程序自动定位 `bin/yt-dlp.exe`、`bin/ffmpeg.exe`、`bin/ffprobe.exe`；缺失时自动补下载；设置中可一键更新 yt-dlp、重新检测、手动指定路径。
- **软件本体更新（Application Update）**：程序启动时与运行期间每天自动检查一次 GitHub 最新 Release（不再提供关闭开关），也可在“设置 - 软件更新”手动检查；发现新版本后自动在后台限速（约 256 KB/s）下载独立 `AnyVideo.exe`，校验通过后弹窗提醒重启；点“立即重启更新”时若有进行中的下载任务会先二次确认，点“稍后提醒”保留已下载文件，下次启动或满 24 小时再次提醒；替换失败自动回滚。只替换程序本体，不动 `bin\` 引擎与用户数据。开发构建与正式构建一致，更新后即变为对应的正式版本。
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
| 粘贴 Cookie | 支持 `SESSDATA=xxx; bili_jct=xxx` 这类 Cookie 字符串，或 Netscape 格式 cookies.txt 全文；优先于浏览器读取；各站点需要粘贴的字段见设置页“各站点登录字段说明”与解析后的预览卡说明 |
| 并发下载数 | 1–10，默认 2 |
| 代理 | 如 `http://127.0.0.1:7890`、`socks5://127.0.0.1:1080`，留空直连 |
| 下载引擎 | 查看 yt-dlp 版本与 FFmpeg 状态；检查 yt-dlp 更新；重新检测；打开工具目录；高级：手动指定 yt-dlp.exe / FFmpeg 目录 |
| 软件更新 | 查看当前 Build Version；手动检查新版本（自动在后台限速下载，完成后弹窗提醒“立即重启更新”或“稍后提醒”；有进行中的下载任务时重启前二次确认）；只替换 `AnyVideo.exe`；开发构建与正式构建均可自动检查、更新与重启提醒 |
| 支持的视频网站 | 小字列出当前引擎内置的国内 / 海外 / 通用清单与数量、边界说明 |

数据目录：`%LOCALAPPDATA%\AnyVideo\`（`settings.json` 设置、`history.json` 下载历史、`cookies.txt` 临时 Cookie、`bin\` 自动补下载的引擎）。凭据只保存在本机，不会上传。

## 常见问题

- **为什么 B 站最高只显示 1080P？** 匿名访问只开放到 1080P；1080P 高码率 / 4K / HDR / 杜比视界需要登录态（部分还需大会员）。在「设置」里从浏览器读取登录态，或粘贴 Cookie（`SESSDATA=...`）。
- **番剧为什么只解析到 480P、下载下来只有几分钟？** B 站对未登录或非大会员账号只返回试看片段（`durl` 单文件 480P），yt-dlp 会给出试看警告，界面预览卡会提示“当前只解析到试看片段”；导入大会员登录态后重新解析即可拿到完整正片与更高画质。
- **粘贴 B 站番剧合集链接（/bangumi/play/ss…）为什么解析成了某一话？** 软件会查 B 站剧集接口定位到合集页默认打开的当前最新一话（接口字段 `new_ep`，例如 ss28747 → 第 205 话；已完结番剧即最后一话），预览卡提示里会写明合集名、总话数与当前话数；想看其他话请粘贴对应的单话链接（`/bangumi/play/ep…`）。这样规避了 yt-dlp 番剧合集提取器在带 Cookie 时拿不到新版页面 ld+json 而报 `Unable to extract info` 的问题，也避免匿名逐话枚举整季几百话的漫长等待。
- **Chrome 读取登录态失败？** 新版 Chrome 在 Windows 上启用了 App-Bound 加密，yt-dlp 可能无法复制 Cookie 数据库；请关闭浏览器后重试，或改用「粘贴 Cookie」。
- **顶栏显示“B站 登录态不可用”？** 在“设置 → 登录态 → 启动自检”查看原因（进入设置页后默认选中“登录态”），或点击链接输入框下方状态 pill 旁的 ⓘ 图标查看操作步骤（Chrome / Edge 配置地址可一键复制）。Chrome / Edge 正在运行时 Cookie 数据库被独占锁定（Windows 限制）：
  - 推荐：在 Chrome 地址栏打开 `chrome://inspect/#remote-debugging`（Edge 打开 `edge://inspect/#remote-debugging`），勾选“Allow remote debugging for this browser instance”。开关立即生效并跨重启保留，之后贴入 B 站链接会自动经本地调试端口读取运行中浏览器的 `SESSDATA` 与 `bili_jct`（首次连接浏览器弹窗点“允许”）；
  - 或关闭浏览器（Edge 若开了“启动增强”需一并关闭后台）后点“重新检测”；
  - 或直接粘贴 `SESSDATA`（F12 → 应用 → Cookie）。Firefox 运行中可直接读取；Cookie 若为浏览器新版应用绑定加密（v20），yt-dlp 无法解密，请用远程调试方式或“粘贴 Cookie”。
- **迅雷下载 403 / 只有分离的两条链接？** 最高画质通常是 DASH 音视频分离流，且平台校验 Referer/Cookie，迅雷无法携带请求头也无法自动合并；界面已明确提示。完整成片请用「一键下载」。
- **直链有时效**：平台直链通常几小时后过期，复制/导出的迅雷链接请尽快使用；过期后重新解析即可。
- **引擎缺失 / 被杀毒软件拦截？** 设置页点「重新检测引擎」，或在设置中手动指定 `yt-dlp.exe` 与 FFmpeg 目录。
- **某个站点解析失败？** 先在「设置 → 下载引擎」点「检查 yt-dlp 更新」；仍失败多半是该站点风控 / 改版或需要登录态。

## 架构与扩展

```
VERSION             仓库根版本文件：只写 x.y（如 0.1），zz 由 CI 按已有 tag 推导
.github/workflows/release.yml  推送 main（忽略纯文档）或手动触发：测试 → 构建 → 打包 → 发布 Release → 企业微信通知
.github/scripts/notify_qywx.ps1  发布结果企业微信通知脚本：发送 text 消息，未配置或发送失败不影响发布
packaging/使用说明.txt          使用说明模板，CI 打包时把 {{VERSION}} 替换为 Build Version
docs/screenshots/main.png       README 界面截图（主界面）
assets/
├── icon.png         1024×1024 Logo 母版（透明底圆角方形）
├── icon-256.png     256×256，运行时窗口图标（include_bytes!）
└── icon.ico         多尺寸图标（16/24/32/48/64/128/256）
build.rs             把 icon.ico 作为 PE 图标资源链入 AnyVideo.exe，并按 VERSION / ANYVIDEO_VERSION 注入展示版本与文件版本信息
src/
├── main.rs         AnyVideo.exe 入口（eframe/egui 窗口 + 运行时窗口图标）
├── app.rs          UI 状态机：解析流程、预览卡、批量队列、底部任务面板、设置页（左分类 + 右内容，含软件更新卡片）、事件循环
├── theme.rs        设计 token（深色单主题配色、5 档字号、4 格间距、圆角）、字体（系统微软雅黑 + 粗体）、动效（ease-out 过渡，跟随系统“减少动效”）与自绘按钮 / 卡片 / 分段控件 / 折叠组件
├── models.rs       领域模型：Settings / Tools / Variant / Analysis / Task / StreamPlan / ReleaseInfo / Event
├── variants.rs     yt-dlp formats → Variant 列表、Best Variant 排序、去重、大小估算、标签
├── thunder.rs      Thunder Link 编码/解码、Variant → 链接、风险说明、导出文本
├── engine.rs       yt-dlp 子进程：解析（-J）、下载（进度模板逐行解析）、合并、取消、错误翻译
├── extractor.rs    Extractor trait + ExtractorRegistry + YtDlpExtractor（默认实现）
├── tools.rs        Managed Engine 定位、版本探测、缺失自动补下载、yt-dlp 更新
├── update.rs       Application Update：检查最新 Release、后台限速下载独立 AnyVideo.exe（.new.part 校验后转 .new）、PE 校验、PowerShell 自替换与回滚
├── version.rs      Build Version（x.y.zz）解析/比较，当前构建版本与是否正式构建
├── cookies.rs      Login State → cookies.txt（Cookie 字符串自动转 Netscape 格式）
├── session.rs      启动自检：浏览器安装 / 运行状态、遍历浏览器探测 B 站登录态与会员标记（粘贴 Cookie、本地 CDP 远程调试端口、yt-dlp 导出）
├── cdp.rs          极简本地 CDP WebSocket 客户端：读取 DevToolsActivePort 并调用 Storage.getCookies（仅连 127.0.0.1）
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
cargo test                 # 62 个单元测试：Variant 排序与未知编码格式、下载参数下拉选择、解析摘要、Thunder、Cookie、错误映射、进度解析、B 站番剧合集解析（ss 链接识别 / 剧集接口 JSON 解析 / 短 Cookie 头）、启动自检与站点字段匹配、CDP WebSocket 客户端、Build Version、Release 解析、后台限速、自替换脚本、并发下载数上下限等
cargo run --bin AnyVideo   # 调试运行 GUI（带控制台，便于看日志；显示 0.1.00-dev，同样支持自动检查与后台下载更新）
cargo run --bin avcli -- session [--browser edge|chrome|firefox] [--cookie "SESSDATA=..."]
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
- 发布流程结束后推送企业微信通知：读取仓库 Secret `QYWX_WEBHOOK_URL`（企业微信机器人 Webhook 地址），成功与失败各一条纯文本消息，包含项目、分支、运行日志链接与最近提交记录；成功消息另含版本 tag 与 Release 页面链接。未配置该 Secret 时跳过通知，通知发送异常不影响 Release 结果。
- 本地手工打包绿色版仍可按需操作：复制 `target\release\AnyVideo.exe` 到 `dist\AnyVideo\`，在 `bin\` 放好 `yt-dlp.exe`、`ffmpeg.exe`、`ffprobe.exe`，把 `packaging/使用说明.txt` 的 `{{VERSION}}` 替换为版本号后保存为 `dist\AnyVideo\使用说明.txt`。

## v1.1 规划（未包含在本版）

字幕 / 封面 / 弹幕单独下载、B 站内置扫码登录、整季播放列表批量、转码剪辑。

## 许可证

[MIT](LICENSE) © 2026 janycode

## 免责声明

本工具仅供个人学习与备份已获授权访问的内容。请遵守各平台服务条款与版权法规，勿用于侵权用途。