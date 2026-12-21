# 0004 Thunder Handoff 的语义与刻意的边界

“转为迅雷可下载的方式”被定义为 Thunder Handoff：对选中的 Variant 生成 `thunder://<base64("AA"+直链+"ZZ")>`，支持一键复制、唤起本机迅雷协议、导出 txt。迅雷只能消费单条直链，而 B 站 1080P+ 等最高画质是 DASH 音视频分离流，且平台校验 Referer/UA/Cookie，迅雷下载很可能 403；因此 Merged Variant 只输出“视频流 + 音频流”两条 Thunder Link 并在界面明确标注风险，合并好的最高清成片只由“一键下载”在本地经由 FFmpeg 产出。把这个限制显式写进界面与文案，而不是假装最高画质也能直接丢给迅雷。