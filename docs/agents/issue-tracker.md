# Issue tracker: GitHub

本仓库的 issue 与 spec 都是 GitHub issue。所有操作使用 `gh` CLI。

## 约定

- **建 issue**：`gh issue create --title "..." --body "..."`。多行正文用 heredoc。
- **读 issue**：`gh issue view <number> --json number,title,body,labels,comments`。
- **列 issue**：`gh issue list --state open --json number,title,body,labels,comments --jq '[.[] | {number, title, body, labels: [.labels[].name], comments: [.comments[].body]}]'`，配合相应的 `--label` 与 `--state` 过滤。
- **挂成父 issue 的子 issue**：`gh issue create --parent <parent> ...`，或事后 `gh issue edit <parent> --add-sub-issue <child>`（`gh` 2.94+）。老版本 `gh`：`gh api --method POST repos/<owner>/<repo>/issues/<parent>/sub_issues -F sub_issue_id=<child-db-id>`（数据库 id，见下方 **阻塞关系**）。若子 issue 不可用，在子 issue 正文顶部写 `Part of #<parent>`。
- **评论**：`gh issue comment <number> --body "..."`
- **加/删标签**：`gh issue edit <number> --add-label "..."` / `--remove-label "..."`
- **关闭**：`gh issue close <number> --comment "..."`

仓库由 `git remote -v` 推断；在克隆目录内运行 `gh` 会自动识别。

## PR 是否作为 triage 入口

**PR as a request surface: no。**（若本仓库把外部 PR 当作功能请求入口，改成 `yes`；`/triage` 会读这个开关。）

设为 `yes` 时，PR 走与 issue 相同的标签与状态，命令用 `gh pr` 对应项：

- **读 PR**：`gh pr view <number> --comments`，diff 用 `gh pr diff <number>`。
- **列待 triage 的外部 PR**：`gh api --paginate 'repos/{owner}/{repo}/pulls?state=open' --jq '.[] | select(.author_association | IN("OWNER","MEMBER","COLLABORATOR") | not) | {number, title, author: .user.login, author_association, labels: [.labels[].name]}'`。
- **评论 / 打标签 / 关闭**：`gh pr comment`、`gh pr edit --add-label`/`--remove-label`、`gh pr close`。

GitHub 的 issue 与 PR 共用一个编号空间，裸 `#42` 可能是两者之一：先 `gh pr view 42`，失败再 `gh issue view 42`。

## 技能说"publish to the issue tracker"

建一个 GitHub issue。

## 技能说"fetch the relevant ticket"

按上面 **读 issue** 读取。

## Wayfinding 操作

供 `/wayfinder` 使用。**map** 是一张 issue，其**子** issue 是票。

- **Map**：单张 issue，标 `wayfinder:map`，正文承载 Notes / Decisions-so-far / Fog。`gh issue create --label wayfinder:map`。
- **子票**：作为 GitHub sub-issue 挂到 map 下（见上文）。若 sub-issue 不可用，在 map 正文加任务清单，并在子票正文顶部写 `Part of #<map>`。标签：`wayfinder:<type>`（`research`/`prototype`/`grilling`/`task`）。认领后指派给推进的开发者。
- **阻塞关系**：用 GitHub **原生 issue 依赖**（UI 可见的规范形式）。加边：`gh api --method POST repos/<owner>/<repo>/issues/<child>/dependencies/blocked_by -F issue_id=<blocker-db-id>`，`<blocker-db-id>` 是阻塞方的数字**数据库 id**（`gh api repos/<owner>/<repo>/issues/<n> --jq .id`，_不是_ `#number` 或 `node_id`）。GitHub 用 `issue_dependencies_summary.blocked_by` 报告未关闭的阻塞（实时闸门）。若依赖功能不可用，退回在子票正文顶部写 `Blocked by: #<n>, #<n>`。所有阻塞都关闭时票即解锁。
- **Frontier 查询**：列出 map 下未关闭的子票（`gh issue list --state open`，限定在 map 的 sub-issue / 任务清单内），剔除有未关闭阻塞（`issue_dependencies_summary.blocked_by > 0`，或 `Blocked by` 行里存在未关闭 issue）或已有指派的票；map 顺序里最靠前的胜出。
- **认领**：`gh issue edit <n> --add-assignee @me`，本会话第一次写操作。
- **解决**：`gh issue comment <n> --body "<answer>"`，再 `gh issue close <n>`，然后把上下文指针（gist + 链接）追加到 map 的 Decisions-so-far。
