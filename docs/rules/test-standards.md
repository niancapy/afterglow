# 测试规范

> **读取时机**：新增或修改测试前
> **适用路径**：`store/tests/**/*.rs, apps/desktop/src-tauri/src/**/*.rs, apps/desktop/tests/**/*.mjs, tools/**/*.test.*`

唯一准入标准：**revert 业务改动后，该测试必须立刻失败**，且落在能证明行为的最便宜一层。

## 禁止

- 调生产逻辑反算预期值（预期必须硬编码）。
- 空洞断言（`toBeDefined()`、仅判非空、无条件 `toThrow()`）。
- 只测 mock 被调用，或让 mock 实现被测逻辑。
- 测墙钟耗时（性能回归只数确定性操作次数并用 fake clock）。
- 为测试给生产代码开私有后门或绕过分支。

## 分层归属

- **领域与存储**　`store/tests/` 用真实内存 SQLite 验证领域约束。JSON 落盘、三方合并和迁移使用临时目录，按需载入旧库 fixture（`store/tests/fixtures/v1.sql`），重新打开后验证结果，禁止假存储。
- **宿主**　命令、来源白名单、Windows 和 Android HTTP 在 `apps/desktop/src-tauri/src/` 对应模块内单测。云同步与加密见 `apps/desktop/src-tauri/src/sync/tests.rs`，按需使用本地 `tiny_http`、临时裸 Git 仓库和 `MockRuntime`。
- **前端**　`apps/desktop/tests/desktop.test.mjs` 用 Playwright 驱动 Edge，模拟 `window.__TAURI_INTERNALS__.invoke`，验证桌面与移动视口下的交互。修改 IPC 契约或 `apps/desktop/src-tauri/src/sync/contract.ts` 时必须同步更新 mock 和断言。
- **脚本与文档样例**　`tools/m0-contracts.test.mjs`、`tools/release-scripts.test.mjs`、`tools/m0-bangumi-route.test.ps1` 分别覆盖来源契约、发布脚本和 Bangumi 路由。改动 `docs/data-source-plugin-v1.md` 中的 `schema_version` 样例时，须同步运行来源契约测试。

## 联网用例隔离

离线测试只使用本地资源，禁止访问公网或依赖本机真实凭据。现有 7 个真实来源 `live_*` 用例必须保持 `#[ignore]`，仅在仓库根目录显式运行 `pwsh -NoProfile -File tools/verify-windows.ps1 -Online` 或 `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml live_ -- --ignored`。
