# AGENTS.md

> Afterglow（余韵）是面向 Windows x64、ARM64 与 Android 8.0+ 的本机离线优先书影音游记录工具，采用 React 19、TypeScript 5.9、Tailwind 4、Tauri 2.12.7 和 Rust 2024，`store/` 与 `apps/desktop/src-tauri/` 是两个独立 crate。

## 1. 环境与验证（改动后必跑，红灯不得宣称完成，门禁成熟后同步收紧）

- **运行环境**：Node.js 24 + npm（`apps/desktop` 独立 `npm.cmd ci`，仓根无 workspace）、Rust stable（Edition 2024，Windows MSVC）+ Cargo、PowerShell 7（`pwsh`）、本机 Edge；Android 另需 JDK 21、SDK 36/37 与 NDK `29.0.14206865`（Windows 可开开发者模式支持符号链接）。当前离线基线全绿，暂未设独立 ESLint/Clippy 门禁；局部改动先跑定向检查，交付前跑全量离线验收。
- **仓库根目录**：
  - 全量离线验收：`pwsh -NoProfile -File tools/verify-windows.ps1`
  - 版本与规则索引自检：`node tools/check-release-version.mjs` · `node scripts/rule-index.mjs check`
  - 存储 / 宿主模块：`cargo test --locked --manifest-path store/Cargo.toml` · `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --lib <模块>::`
  - 来源契约与发布脚本：`node --test tools/m0-contracts.test.mjs tools/release-scripts.test.mjs`
- **`apps/desktop` 目录**：
  - 类型与构建：`npx.cmd tsc --noEmit` · `npm.cmd run build`（干净检出后先构建再跑宿主/界面测试）
  - 定向界面测试：`node --test --test-name-pattern='<模式>' tests/desktop.test.mjs`
  - Android 编链：`npm.cmd run android -- --debug --target aarch64`

## 2. 约束金字塔（优先级从高到低）

1. **0-Token 硬检查优先**：类型系统、自动化脚本、单测与 `scripts/rule-index.mjs`；能用机器拦住的绝不写进文档。
2. **核心规范（本文件与 `docs/architecture/invariants.md`）**：仅保留机器拦不住的项目目标、量化护栏与架构不变量。
3. **临时错题（`LESSONS.md`）**：过渡缓冲池（≤20 条），累计 `Seen >= 3×` 或 P0 优先下沉为第 1 层硬检查并**立即删除原文字**。

## 3. 工程克制与默认红线

- **克制设计**：先质疑前提（复杂度过高时先给更简方案与取舍）；复用优于自造；化简优于叠补丁；按风险匹配严谨度；只改当前任务边界内文件。
- **实证优先**：涉陌生 API、外部依赖或大改动前必须查证最新文档或代码实况，禁止凭记忆猜测。
- **拒绝废话注释**：严禁复述“代码在干嘛（What）”的普通注释；仅保留解释诡异外部约束或历史坑（Why）的极短注释。
- **共享规范只读**：常规开发分支/实现 Worker 对 `AGENTS.md`、`docs/architecture/invariants.md`、`LESSONS.md` 只读；候选错题随方案或汇报提交，合入后由主控统一收口。
- **停下先问人**：改公开 API 或数据 Schema（个人库 JSON、SQLite 迁移、IPC 契约）、新增外部依赖、高代价歧义、破坏性迁移、连续 2 轮修同一报错未定位根因，或未经授权 `git commit`/`git push`/合并/发布前须先确认；动手前先看 `git status`，不覆盖未提交改动。
- **安全与离线底线**：凭据、token、私钥、开发订阅与用户敏感数据严禁入库、写日志或进入收藏备份；本机离线优先，读取收藏零自动外联，作品资料与个人经历分离；安装包统一由 GitHub Actions 发布。
- **诚信验证与同步**：禁止用 `skip`、弱化断言或特判过检，如实报告既有失败和未验证项（真机、在线源、签名发布）；改接口、数据结构、模块边界或失败语义时同步更新文档。

## 4. 工作流与 Orca 协作（详见 `docs/rules/orca-orchestration.md`）

1. 动手前扫 `LESSONS.md`；跨模块大改动先读 `docs/architecture/invariants.md`，完成前置实证与四选一裁决（`Adopt / Adapt / Reject / Ask`）。需落盘时按 `docs/plans/TEMPLATE.md` 写至 `docs/plans/YYYY-MM-DD-<topic>.md`，完成后清理或归档。
2. **Orca 角色分工**：主控（Antigravity）负责需求对齐、裁决、拆分零重叠文件边界与合入收口；实现 Worker（Codex）在隔离 worktree 编码并实跑验证，交付 Before/After、实测结果与候选错题；高风险或跨模块改动合入前，必须另起干净上下文由独立 Review Worker 按 `REVIEW.md` 盲审 P0/P1 与 AI Slop。
3. 每轮修复或阶段合入收口由主控执行 `compound-lessons`（下沉硬检查并同步收紧验证命令）；周期按需触发 `repo-hygiene`。

## 5. 按需查阅（不要全量加载）

- 项目目标、量化护栏与架构红线：[docs/architecture/invariants.md](docs/architecture/invariants.md)
- 活跃错题避坑：[LESSONS.md](LESSONS.md) · 审阅口径：[REVIEW.md](REVIEW.md) · 方案模板：[docs/plans/TEMPLATE.md](docs/plans/TEMPLATE.md)
- 局部规则与路由：[docs/rules/test-standards.md](docs/rules/test-standards.md) · [docs/rules/orca-orchestration.md](docs/rules/orca-orchestration.md)（按路径查询：`node scripts/rule-index.mjs for <path>`）
- 进阶技能（显式触发）：合入收口/复盘 → [.agents/skills/compound-lessons/SKILL.md](.agents/skills/compound-lessons/SKILL.md)；周期健康体检 → [.agents/skills/repo-hygiene/SKILL.md](.agents/skills/repo-hygiene/SKILL.md)
- 产品与数据模型：[PRODUCT.md](PRODUCT.md) · [DESIGN.md](DESIGN.md) · [docs/json-library.md](docs/json-library.md) · [docs/data-model.md](docs/data-model.md)
