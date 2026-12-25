# AGENTS.md

> Afterglow（余韵）是面向 Windows x64、ARM64 与 Android 8.0+ 的本机离线优先书影音游记录工具，采用 React 19、TypeScript 5.9、Tailwind 4、Tauri 2.12.7 和 Rust 2024，`store/` 与 `apps/desktop/src-tauri/` 是两个独立的 crate。

## 验证命令（改动后必须实跑，红灯不得宣称完成，门禁成熟后同步收紧）

**运行环境**　Node.js 24 + npm（在 `apps/desktop` 用独立锁文件执行 `npm.cmd ci`，仓根无 workspace）、Rust stable（Edition 2024，Windows 用 MSVC）+ Cargo、PowerShell 7（`pwsh`），界面测试用本机 Microsoft Edge。Android 另需 JDK 21、Android SDK 36/37 和 NDK `29.0.14206865`，Windows 可开启开发者模式以允许创建符号链接。

当前全量离线基线全绿，未设独立的 ESLint 或 Clippy 门禁。局部改动可先按层跑定向检查，交付前跑全量离线验收，失败时说明原因。

### 仓库根目录

- 全量离线验收（需 PowerShell 7）　`pwsh -NoProfile -File tools/verify-windows.ps1`
- 版本自检　`node tools/check-release-version.mjs`
- 存储层　`cargo test --locked --manifest-path store/Cargo.toml`
- 宿主模块　`cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --lib <模块>::`
- 来源契约与发布脚本　`node --test tools/m0-contracts.test.mjs tools/release-scripts.test.mjs`

### 前端与 Android（在 `apps/desktop` 下执行）

- 类型检查　`npx.cmd tsc --noEmit`
- 前端构建　`npm.cmd run build`（干净检出后先构建，再跑宿主或界面测试）
- 定向界面测试　`node --test --test-name-pattern='<模式>' tests/desktop.test.mjs`
- Android 编链　`npm.cmd run android -- --debug --target aarch64`

## 工程克制

- **先质疑前提**　需求带来过高复杂度时，先给出更简单的方案和取舍。
- **复用优于自造**　先找仓内已有机制和成熟库。
- **化简优于叠补丁**　修复边界问题需要再加一层防御时，先考虑简化底层规则。
- **按风险匹配严谨度**　数据、鉴权、并发和外部协议从严，边缘工具从简。

## 硬红线

- 先看 `git status`，不覆盖未提交改动。未经授权不得 `git commit`、`git push`、合并或发布。
- **停下先问人**　要改公开 API 或数据 Schema（含个人库 JSON 格式、SQLite 迁移、IPC 契约）、新增外部依赖、需求有高代价歧义，或连续 2 轮修同一报错仍未定位根因时，先请负责人确认。
- 凭据、token、私钥、开发订阅和用户敏感数据严禁入库、写入日志或进入收藏备份。
- 禁止用 `skip`、弱化断言或特判过检。如实报告既有失败和未验证项，包括真机、在线源和签名发布。
- 坚持本机离线优先，读取收藏时零自动外联，作品资料与个人经历分离。
- 安装包统一通过 GitHub Actions 发布。改接口、数据结构、模块边界或失败语义时同步更新文档。

## 工作流

1. 动手前扫一遍 `LESSONS.md`。跨模块大改动先读 `docs/architecture/invariants.md`，对齐简短方案。
2. 简单方案在对话中对齐。需落盘或跨窗口交接时，按 `docs/plans/TEMPLATE.md` 写入 `docs/plans/YYYY-MM-DD-<topic>.md`，完成后删除或归档，避免误提交临时草稿。
3. 聚焦当前改动，实跑对应命令，交付时给出 Before/After 和实测结果。
4. 多分支或多 Worker 并行时，为避免合并冲突，实现分支不直接修改 `LESSONS.md`，在交付汇报中附上系统性踩坑证据。
5. 高风险或大改动提交前、跨模块或高风险改动合入主分支前，必须另起干净上下文，按 `REVIEW.md` 独立完成 P0/P1 审阅。
6. 每轮修复或阶段合入收口时，统一将本轮系统性踩坑和复发问题记入 `LESSONS.md`。不同日期累计 `Seen ≥ 3×` 或发生 P0 事故时，将对应规则固化为自动检查或单测，或写入 `docs/architecture/invariants.md`。

## 按需查阅

- [工程错题本](LESSONS.md) · [架构不变量](docs/architecture/invariants.md) · [测试规范](docs/rules/test-standards.md) · [审阅口径](REVIEW.md)
- [计划与交接模板](docs/plans/TEMPLATE.md)
- [产品定位](PRODUCT.md) · [界面设计](DESIGN.md) · [JSON 个人库](docs/json-library.md) · [数据模型](docs/data-model.md)
