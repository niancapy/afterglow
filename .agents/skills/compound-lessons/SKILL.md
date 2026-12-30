---
name: compound-lessons
description: 在功能合入后或周期复盘时触发，用于收口候选错题、将文字规则转化为 0-Token 硬检查（no-prose）、收紧过时验证命令并清理僵尸规则。
---

# compound-lessons

## 执行步骤

1. **收集候选错题**：扫描最近合入的 PR 描述、已完成的 `docs/plans/` 收尾回执、实现 Worker 交付汇报，以及近期 `git log` 中的高频修复提交，提取重复踩坑项。
2. **去重与计数**：对照 `LESSONS.md` 更新 `Seen` 次数，确保总条数不超过 **20 条**。
3. **执行 `no-prose` 下沉（核心）**：
   - 检查 `LESSONS.md`（不同日期累计 `Seen >= 3×` 或发生 P0 事故）以及 `AGENTS.md` 中的存量文字规则。
   - 凡是能通过 **Linter、Typecheck、静态检查脚本或单元测试** 拦截的规则，**优先实现对应的 0-Token 机器检查**，验证能拦截历史错误后，**立即删除 Markdown 里的对应文字**。
   - 仅将机器实在无法检查的架构原则，精简为一句话合入 `docs/architecture/invariants.md` 并删除原条目。
4. **验证命令同步收紧**：检查 `AGENTS.md` 中的构建、静态检查、测试与规则索引校验命令（含 `node scripts/rule-index.mjs check`）；若项目已新增正式门禁（如 ESLint/Clippy）、补齐测试或清零历史告警，同步收紧早期临时宽容命令。
5. **僵尸规则大扫除**：检查超过 60 天未再触发、或属于旧一代模型“保姆式提醒”的文档条目，列出清单建议删除或归档。

## 强制输出

结束时必须汇报：
- 新增 / 合并的错题条数
- 成功下沉为 0-Token 硬检查（Lint / Type / Script / Test）并删除原文的条数
- 验证命令收紧情况与建议淘汰的过时规则清单
