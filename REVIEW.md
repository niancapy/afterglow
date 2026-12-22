# REVIEW.md

审阅 React 19 / TypeScript 前端与 Rust 2024 / Tauri 2 宿主时，沿同一操作核对 Windows 和 Android 的实际行为。
跳过 `tools/verify-windows.ps1` 与 `.github/workflows/ci.yml` 已拦截的基础构建、类型和离线单测问题。只报有证据的问题，指出代码位置、触发条件和可观察的后果。

## 严重度

- **P0（阻断）**　安全问题、数据丢失或损坏、兼容性破坏、明确崩溃或违反 [架构不变量](docs/architecture/invariants.md)。例如个人库 JSON 或资源损坏，绕过宿主白名单直连外网，代理失败后回退直连，凭据或口令泄露到响应、日志或备份，破坏 `local.afterglow.m0` 的应用标识连续性，Android 写盘重新依赖硬链接，或在既有 `#[ignore]` 范围外静默跳过断言。
- **P1（必修）**　明确的功能错误、遗漏受影响的调用方、关键边界静默吞错，或契约变动缺少回归测试或文档同步。例如前后端 IPC 契约漂移，[同步契约](apps/desktop/src-tauri/src/sync/contract.ts) 与 [界面测试替身](apps/desktop/tests/desktop.test.mjs) 不一致，`#[cfg(windows)]` 或 Android 条件编译与界面入口显隐不符，或各处版本号与版本真源不同步。
- **P2（不报）**　命名偏好、风格微调和非关键微优化。

## 重点检查

1. **核对行为**　按触发条件追踪界面、宿主命令和存储调用，核对 Before/After、实际差异、调用方与验证证据。
2. **界定故障范围**　单个来源超时、资源写入失败或导入中断时，检查共享状态、其他作品和并行任务是否受影响。
3. **保留排查线索**　检查关键边界能否定位失败阶段和根因，核对错误响应与日志中的敏感信息已脱敏。
4. **验证测试有效性**　保留新增测试，撤回对应业务改动，确认测试因目标缺陷失败，恢复改动后通过。见 [测试规范](docs/rules/test-standards.md)。
