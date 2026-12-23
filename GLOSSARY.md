# AnyVideo

任意视频下载器（Windows / Rust）。用户给出一个视频链接，软件识别视频信息与可选画质档位，默认选中最高画质，支持一键下载到本地，或把选定档位交接给迅雷下载。

## Language

### 输入与识别

**Video URL**:
指向单个视频的链接，可以是视频页面地址，也可以是直接媒体地址（http/https）。
_Avoid_: 视频地址、链接、url 字符串

**Media Info**:
从一个 Video URL 解析出的视频元信息：标题、作者、时长、站点、封面、播放量、发布日期等。
_Avoid_: 视频信息、元数据、详情

**Extractor**:
把 Video URL 变成 Media Info 和 Variant 列表的解析器。内置默认实现是托管引擎驱动的 `YtDlpExtractor`；新增站点解析能力 = 新增一个 Extractor 并注册。
_Avoid_: 解析器插件、爬虫、parser

### 画质与档位

**Variant**:
一个可下载的媒体版本。它由一条视频流（或一条带音频的单文件流）加上最佳音频流构成，并带有标签、编码、码率、预计大小等展示信息。用户口语里的“清晰度”一律落到 Variant 上。
_Avoid_: 清晰度、分辨率选项、format（对外文案不用）

**Best Variant**:
按固定排序规则排在第一位的 Variant：分辨率 → 码率档位 → 帧率/HDR → 编码（同条件优先 H.264/AVC）。它是“默认最高画质”的唯一含义。
_Avoid_: 最高清、最佳格式、默认项

**Progressive Variant**:
本身同时含视频和音频的单文件 Variant，可直接下载，也是迅雷交接的理想对象。
_Avoid_: 单文件、合并版

**Merged Variant**:
视频流与音频流分离（如 DASH）的 Variant，一键下载时由本地 FFmpeg 自动合并为完整成片；它无法用一条迅雷链接表达。
_Avoid_: 分离流档位、DASH 档位

### 下载与引擎

**Managed Engine**:
由程序定位、随绿色版分发并在缺失时自动补下载的外部可执行文件：`yt-dlp.exe` 与 `ffmpeg.exe`（含 `ffprobe.exe`）。用户无需自行安装，Rust 本体只通过进程边界调用它们。
_Avoid_: 依赖、外部工具、插件

**Download Task**:
一次“把某个 Variant 保存到本地”的工作单元，状态为 排队中 / 下载中 / 合并中 / 已完成 / 失败 / 已取消，记录进度、速度、剩余时间与最终文件路径。
_Avoid_: 任务项、job、队列元素

**Download History**:
已完成、失败或已取消的 Download Task 的持久化记录，用于重启后继续查看与打开文件。
_Avoid_: 记录列表、日志

### 迅雷交接

**Thunder Link**:
形如 `thunder://<base64("AA" + 直链 + "ZZ")>` 的链接，一条链接只对应一条直链。
_Avoid_: 迅雷地址、thunder 链接

**Thunder Handoff**:
把一个 Variant 交给迅雷的动作：Progressive Variant 得到 1 条 Thunder Link；Merged Variant 得到“视频流 + 音频流”2 条 Thunder Link 并明确标注防盗链 403 风险。合并后的最高清成片只能由一键下载产出，不属于 Thunder Handoff。
_Avoid_: 转迅雷、迅雷下载、导出迅雷

### 登录态

**Login State**:
解锁登录/会员画质所需的站点登录凭据，来源只有两种：从本机浏览器读取（Edge / Chrome / Firefox），或手动粘贴 Cookie 字符串（支持 Netscape cookies.txt 格式）。程序不接触账号密码，v1 不做内置扫码登录。
_Avoid_: 账号、登录信息、token、Cookie 配置

**Anonymous Limit**:
未配置 Login State 时平台不提供登录/会员档位的现象（典型：B 站匿名通常最高 1080P，部分视频更低；1080P 高码率 / 4K / HDR / 杜比视界等需要登录态，部分还需大会员）。界面必须明确提示，而不是静默给出低画质。
_Avoid_: 匿名限制、未登录降级

### 交付

**Green Folder**:
交付形态：`dist\AnyVideo\` 文件夹，含 `AnyVideo.exe` 与 `bin\` 下的 Managed Engine，解压双击即用，不提供安装包。
_Avoid_: 安装版、安装包、portable zip

### 发布与更新

**Build Version**:
形如 `x.y.zz` 的纯数字版本号（`zz` 两位补零，如 `0.1.01`）；`x.y` 由人决定何时升级，`zz` 随每次发布递增。它是 Release tag、界面与元信息展示的唯一版本口径。
_Avoid_: 语义化版本、Cargo 版本、v 号

**Release**:
以 `v<Build Version>` 为 tag 的 GitHub 正式版本，附带完整绿色版压缩包与供 Application Update 使用的独立 `AnyVideo.exe`。
_Avoid_: 版本包、安装包、发布包

**Application Update**:
把已安装的 `AnyVideo.exe` 升级到最新 Release 的动作；只替换程序本体，不触碰 Managed Engine，与 yt-dlp 引擎更新是两件事。
_Avoid_: 自动更新、软件更新（不区分引擎时）、程序升级

### 界面

**顶栏**:
窗口最上方的固定栏：品牌区、常驻状态（正在下载数、B 站登录态）与页面切换（下载 / 设置）。引擎版本号不常驻顶栏。
_Avoid_: 导航栏、头部、工具栏

**链接卡**:
下载页第一块：Video URL 输入框、「读取剪贴板」「清空」「解析链接」按钮，以及粘贴 URL 后即时出现的网站 / 登录态 / 会员状态 pill。
_Avoid_: 视频链接卡、视频信息卡、URL 输入卡片

**预览卡**:
解析完成后展示单个 Video URL 的卡片：封面、标题、元信息、已选 Variant 摘要、下载参数与主要操作；高级参数与解析详情默认折叠。
_Avoid_: 视频信息卡、详情卡

**批量解析队列**:
一次粘贴多行 Video URL 后逐项展示解析状态（解析中 / 可下载 / 解析失败）与下载入口的列表。
_Avoid_: 批量列表、队列

**任务面板**:
下载页底部固定的区域：收起时只显示一行摘要（下载任务标题与进行中数量、进度、速度），展开后显示下载任务列表；新任务入列时自动展开一次，顶栏“正在下载”pill 可切换其展开 / 收起。
_Avoid_: 任务栏、底部面板、下载栏

**下载任务列表**:
任务面板展开后列出 Download Task 与 Download History 的列表区域：每行一个任务（状态、标题与档位、进度或状态信息、操作按钮），空态为“三步开始下载”。
_Avoid_: 下载任务（单指时与 Download Task 混淆）、任务中心

**设置页**:
通过顶栏“设置”页签进入的页面：左侧是设置分类导航，右侧只显示当前分类的内容；默认选中“登录态”。
_Avoid_: 配置页、选项页

**设置分类**:
设置页左侧常驻可见的垂直分类列表：登录态、下载位置、各站点登录字段说明、下载与网络、下载引擎、支持的视频网站、软件更新、关于。
_Avoid_: 设置页签、设置菜单、选项卡