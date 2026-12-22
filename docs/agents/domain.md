# 域名文档

工程技能探索代码库时应如何使用本仓库的域名文档。

## 探索之前先读这些

- 根目录 **`GLOSSARY.md`**（本仓库为单上下文布局，没有 `GLOSSARY-MAP.md`）。
- **`docs/adr/`**：读与你要动的区域相关的 ADR。

这些文件不存在时**静默继续**，不要提示缺失，也不要主动建议创建。`/domain-modeling` 技能（经 `/grill-with-docs`、`/improve-codebase-architecture` 触达）会在术语或决策真正定下来时惰性创建。

## 目录结构（单上下文）

```
/
├── GLOSSARY.md
├── docs/adr/
│   ├── 0001-egui-native-gui.md
│   └── ...
└── src/
```

## 使用术语表里的词汇

输出中的领域概念（issue 标题、重构提案、假设、测试名）要按 `GLOSSARY.md` 的定义用词，不要漂移到术语表中明确标注 Avoid 的同义词。

需要但术语表里还没有的概念，是一个信号：要么你在发明项目不用的语言（重新考虑），要么是真缺口（记给 `/domain-modeling`）。

## ADR 冲突要亮出来

如果你的输出与既有 ADR 相悖，显式指出而不是悄悄覆盖：

> _与 ADR-0007（event-sourced orders）冲突，但值得重开，因为……_
