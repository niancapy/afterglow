## 语义变更

- 影响模块与平台：
- Before / After：
- 关联 Issue / 方案单：

## 实跑验证（禁止口头声称通过）

- [ ] 已实跑 `pwsh -NoProfile -File tools/verify-windows.ps1` 或受影响层的定向检查。填写命令、结果与耗时：
- 未验证项及原因（如真机、在线源、签名发布）：
- [ ] 未触碰 `docs/architecture/invariants.md` 量化护栏与架构不变量。
- [ ] 保留新增测试并撤回对应业务改动时，测试因目标缺陷失败，恢复改动后通过。

## 自查清单

- [ ] 契约变动已同步更新 `docs/architecture/invariants.md` 及相关文档。
- [ ] 无多余的“复述代码”废话注释、空壳封装、过度防御或灌水测试（见 `REVIEW.md`）。
- [ ] 常规开发分支未私改 `AGENTS.md` / `LESSONS.md` / `docs/architecture/invariants.md`。

## 候选错题（可选，供合入后 `compound-lessons` 统一收口）

- 无 / `<记录本次踩坑证据与建议下沉的 Lint / Script / Test 方向>`
