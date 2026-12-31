# AGENTS.md
<!-- keel-template: v2.0 -->

> Afterglow（余韵）：Windows/Android 离线优先书影音游记录工具（React 19/TS 5.9/Tailwind 4/Tauri 2.12.7/Rust 2024），`store/` 与 `apps/desktop/src-tauri/` 独立 crate。

## 1. 环境与验证（必跑，红灯禁宣称完成）
- 环境：Node 24（`apps/desktop` 独立 `npm.cmd ci`）、Rust 2024 MSVC、`pwsh`、Edge；Android 需 JDK 21/SDK 36-37/NDK `29.0.14206865`；离线全绿无 ESLint/Clippy，先定向后全量。
- 仓根：`pwsh -NoProfile -File tools/verify-windows.ps1`（全量）、`node tools/check-release-version.mjs`、`node scripts/rule-index.mjs check`
- 定向：`cargo test --locked --manifest-path store/Cargo.toml`、`cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --lib <模块>::`、`node --test tools/m0-contracts.test.mjs tools/release-scripts.test.mjs`
- `apps/desktop`（先构建再测宿主/界面）：`npx.cmd tsc --noEmit`、`npm.cmd run build`、`node --test --test-name-pattern='<模式>' tests/desktop.test.mjs`、`npm.cmd run android -- --debug --target aarch64`

## 2. 约束金字塔
1. **0-Token 优先**：类型/脚本/单测/路由，能机检不写文档。
2. **核心规范**：本文件与 `invariants.md` 仅留目标/护栏/不变量。
3. **临时错题**：`LESSONS.md`（≤20），`Seen>=3×` 或 P0 下沉硬检查/回归测试并删原文。

## 3. 默认红线
- **克制实证**：质疑前提，复用/化简优先，只改边界内；陌生 API/依赖/大改先实证；禁 What 注释，仅留 Why。
- **共享只读**：常规分支/Worker 对 AGENTS/invariants/LESSONS 只读；候选错题随回执由主控收口。
- **停下问人**：改公开 API/Schema（JSON/SQLite/IPC）、加依赖、高代价歧义、破坏性迁移、连修 2 轮未定根因、未授权 commit/push/合并/发布前须确认；先查 `git status`，禁覆未提交改动。
- **安全离线**：凭据/token/私钥/开发订阅/敏感数据禁入库/日志/备份；离线优先、读收藏零外联、资料与经历分离；安装包由 GitHub Actions 发布。
- **诚信同步**：禁 `skip`/弱断言/特判过检，如实报既有失败/未验证项（真机/在线源/签名）；改契约/边界/失败语义同步文档。

## 4. 按需查阅
- 核心：`docs/architecture/invariants.md`、`LESSONS.md`、`REVIEW.md`、`docs/plans/TEMPLATE.md`（大改先实证并四选一裁决）
- 规则：`docs/rules/test-standards.md`、`docs/rules/orca-orchestration.md`；`node scripts/rule-index.mjs for <path>`、`node scripts/rule-index.mjs for --diff`
- 技能：接单分流 `.agents/skills/task-dispatch/SKILL.md`、合入复盘 `.agents/skills/compound-lessons/SKILL.md`、周期体检 `.agents/skills/repo-hygiene/SKILL.md`
- 产品：`PRODUCT.md`、`DESIGN.md`、`docs/json-library.md`、`docs/data-model.md`
