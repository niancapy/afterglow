---
name: repo-hygiene
description: 周期性仓库健康体检与反熵增维护。支持按需单独运行工具提速、单测去脆、存量 AI Slop 扫荡或强假设性能/成本深挖。
---

# repo-hygiene

每次调用时，**只运行用户指定的一个子模式**（避免单次改动过大失控）：

## 子模式列表

1. **`tool-speed`（工具链与 CI 提速）**
   - 排查本地构建、类型检查、Rust 编译、`tools/verify-windows.ps1` 和 `.github/workflows/ci.yml` 中耗时最长的环节，寻找拆分、缓存或并行化机会，目标提速 2x 以上。
2. **`test-purge`（测试基线与去脆化）**
   - 先测量基线（`store/`、`apps/desktop/src-tauri/`、`apps/desktop/tests/desktop.test.mjs` 与 CI 耗时）；连续多遍运行测试揪出偶发失败（Flaky）用例；对照 `docs/rules/test-standards.md` 清理慢、脆、永不失败的灌水测试并确认多 worktree 并发隔离。
3. **`slop-audit`（存量 AI 垃圾扫荡）**
   - 扫描 `apps/desktop/src/`、`apps/desktop/src-tauri/src/`、`store/src/`、`tools/` 中的空壳封装、死代码、无意义兜底和复述代码功能的普通注释（参考 `REVIEW.md`），清理噪音。
4. **`deep-perf`（强假设性能与成本深挖）**
   - 针对指定核心热路径（如 `store/src/json/` 读写与 `store/examples/large_library.rs`、`apps/desktop/src-tauri/src/` 宿主命令与同步、前端大书架渲染），带着“这里一定存在一个可观的性能或成本浪费（如 N+1 查询、缺失缓存、冗余拷贝/序列化、超大 Payload）”的强假设深挖，所有结论必须附带代码路径或实测证据。

## 强制输出与安全护栏

- **基线优先**：任何优化必须给出改动前后的实测对比数据，且不得突破 `docs/architecture/invariants.md` 的量化护栏。
- **风险分级**：所有发现按 **收益大小** 与 **风险等级（Low / Medium / High）** 排序。
- **分批交付**：仅允许直接修改并提交 `Low` 风险项；`Medium` / `High` 风险项只输出方案与证据，等人工确认后再改。
- **错题提醒（非阻断）**：汇报时统计 `LESSONS.md` 活跃条目，达到 18 条提醒接近上限，达到 20 条提醒清理。列出超过 30 天仍未下沉为 Lint 或绑定回归测试的条目。仅提示，不影响 CI。
