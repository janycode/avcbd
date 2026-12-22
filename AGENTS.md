# AGENTS.md

本仓库的 AI 协作入口。AnyVideo：Windows 平台上的 Rust 桌面应用（任意视频下载器）。

## Agent skills

### Issue tracker

Issue 与 spec 存放在 janycode/avcbd 的 GitHub Issues，通过 `gh` CLI 读写。详见 `docs/agents/issue-tracker.md`。

### Triage labels

五个规范 triage 角色使用同名标签：`needs-triage`、`needs-info`、`ready-for-agent`、`ready-for-human`、`wontfix`。详见 `docs/agents/triage-labels.md`。

### Domain docs

单上下文布局：根目录 `GLOSSARY.md` + `docs/adr/`。详见 `docs/agents/domain.md`。
