# 0005 绿色版文件夹交付，引擎随包分发并支持自愈更新

交付形态固定为 `dist\AnyVideo\` 绿色版文件夹：`AnyVideo.exe` + `bin\yt-dlp.exe` + `bin\ffmpeg.exe` + `bin\ffprobe.exe`，双击即用，不提供安装包。这样首次使用不依赖 GitHub 下载成功；同时程序启动时若发现引擎缺失会自动补下载到 `%LOCALAPPDATA%\AnyVideo\bin`，设置中提供 yt-dlp 一键更新（站点规则变化快）与手动路径覆盖。用户设置、下载历史与临时 cookies.txt 统一存放在 `%LOCALAPPDATA%\AnyVideo\`，保持绿色文件夹干净可迁移。