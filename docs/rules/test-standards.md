---
title: 测试规范与反灌水测试红线
paths:
  - "store/tests/**/*.rs"
  - "apps/desktop/src-tauri/src/**/*.rs"
  - "apps/desktop/tests/**/*.mjs"
  - "tools/**/*.test.*"
  - "**/*.test.*"
---

# 测试规范

唯一准入标准：**revert 业务改动后，该测试必须立刻失败**，且落在能证明行为的最便宜一层。Bug 回归必带能稳定复现失败的用例，先红后绿。

## 禁止（反 AI 灌水测试红线）

- **永不失败的假测试**：只测 mock 被调用，或让 mock 实现被测逻辑，不验证真实状态或输出。
- **反算预期与重测语言/框架**：调生产逻辑反算预期值（预期必须硬编码），或只测基础类型/框架内置行为而不测业务分支。
- **无断言或空洞断言**：仅 `toBeDefined()`、仅判非空、无条件 `toThrow()`。
- **脆弱快照与墙钟耗时**：对大段频繁变动的文本/UI 无脑拍快照；性能回归禁止测墙钟耗时，只数确定性操作次数或用 fake clock。
- **破坏封装**：为测试给生产代码开私有后门或绕过业务分支。

## 并发与多工作区隔离安全

测试必须支持多个 Orca worktree 并发独立跑通，严禁争抢固定端口、污染全局目录或依赖用例执行顺序：

- **动态端口与独立浏览器上下文**：`apps/desktop/tests/desktop.test.mjs` 的 Vite preview 必须使用 `host: '127.0.0.1', port: 0` 动态分配端口，Playwright 启动本机 Edge 保持独立无头实例，不得复用用户配置文件或绑定固定调试端口；Rust 宿主与外部同步单测的 `tiny_http` / `TcpListener` 统一绑定 `127.0.0.1:0`。
- **独立临时目录**：`store/tests/` 与宿主单测的 JSON 库、SQLite 副本、临时裸 Git 仓库与缓存统一使用 `tempfile::tempdir()`，禁止写入仓库源码树、用户主目录或固定临时路径。
- **线程与全局状态隔离**：避免修改进程级环境变量或共享全局状态；若个别用例因平台/系统全局状态确需串行，仅在定向排查时局部使用 `-- --test-threads=1`（或 `RUST_TEST_THREADS=1`）并显式注明原因，禁止将串行前提变成全仓隐式依赖。

## 分层归属

- **领域与存储**　`store/tests/` 用真实内存 SQLite 验证领域约束。JSON 落盘、三方合并和迁移使用临时目录，按需载入旧库 fixture（`store/tests/fixtures/v1.sql`），重新打开后验证结果，禁止假存储。
- **宿主**　命令、来源白名单、Windows 和 Android HTTP 在 `apps/desktop/src-tauri/src/` 对应模块内单测。云同步与加密见 `apps/desktop/src-tauri/src/sync/tests.rs`，按需使用本地 `tiny_http`、临时裸 Git 仓库和 `MockRuntime`。
- **前端**　`apps/desktop/tests/desktop.test.mjs` 用 Playwright 驱动 Edge，模拟 `window.__TAURI_INTERNALS__.invoke`，验证桌面与移动视口下的交互。修改 IPC 契约或 `apps/desktop/src-tauri/src/sync/contract.ts` 时必须同步更新 mock 和断言。
- **脚本与文档样例**　`tools/m0-contracts.test.mjs`、`tools/release-scripts.test.mjs`、`tools/m0-bangumi-route.test.ps1` 分别覆盖来源契约、发布脚本和 Bangumi 路由。改动 `docs/data-source-plugin-v1.md` 中的 `schema_version` 样例时，须同步运行来源契约测试。

## 联网用例隔离

离线测试只使用本地资源，禁止访问公网或依赖本机真实凭据。现有 7 个真实来源 `live_*` 用例必须保持 `#[ignore]`，仅在仓库根目录显式运行 `pwsh -NoProfile -File tools/verify-windows.ps1 -Online` 或 `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml live_ -- --ignored`。
