# 架构不变量

> **读取时机**：修改模块依赖边界、核心状态真源、高风险模块或跨模块重构前
> **适用路径**：`store/src/**, apps/desktop/src/**, apps/desktop/src-tauri/src/**, apps/desktop/src-tauri/tauri*.conf.json, tools/**, .github/workflows/**`

只记静态检查拦不住的边界与真源；只写文件路径与符号名，不抄实现代码。
<!-- 当前仅登记已核实的高危区、真源与边界，其余子系统随后续改动增量补齐。 -->

## 模块边界与依赖方向

- **前端 → 宿主**　`apps/desktop/src/{main,search,cover}.tsx` 经 Tauri IPC 访问宿主，禁止直连外部来源或直接读写个人库。封面只传 `workId` 或 `sourceRef`，分别由宿主 `read_local_cover`、`read_source_cover` 处理。编译期例外是 `apps/desktop/src/sync-settings.tsx` 从 `apps/desktop/src-tauri/src/sync/contract.ts` 导入 `SyncCommands` 等类型。
- **宿主 → 存储**　`apps/desktop/src-tauri/Cargo.toml` 通过路径依赖 `store/Cargo.toml` 定义的 `afterglow-store`。`store/` 不依赖 Tauri、React 或网络客户端。
- **平台隔离**　`apps/desktop/src-tauri/src/lib.rs` 的 `run` 仅在 `#[cfg(windows)]` 下注册 `restore_collection`、Twitch 凭据命令、云同步命令与应用更新命令。`apps/desktop/src-tauri/src/sources/games.rs` 的 `PACKAGES` 仅 Windows 包含 IGDB。`apps/desktop/src/platform.ts` 的 `isAndroid` 与 `apps/desktop/src/settings.tsx`、`apps/desktop/src/update.ts` 的功能入口须与宿主注册范围一致。Android 原生入口为 `apps/desktop/src-tauri/gen/android/app/src/main/java/io/github/niancapy/afterglow/MainActivity.kt`。
- **仅限数据源请求**　`apps/desktop/src-tauri/src/settings.rs` 的 `Preferences::source_proxy` 只允许 `bangumi` 继承软件代理，其余来源直连。`apps/desktop/src-tauri/src/sources/http.rs` 的 `authorized`、`request_bytes`、`redirect_target` 限定 HTTPS 443，逐跳复核主机和路径白名单，鉴权请求禁止跳转。`append_response` 限制资料为 2 MiB、图片为 4 MiB。传输实现分置于 `apps/desktop/src-tauri/src/sources/http/{windows,android}.rs`。

## 状态与数据唯一真源

- **个人库**　`apps/desktop/src-tauri/src/settings.rs` 的 `SettingsFile::for_app`、`SettingsFile::for_android`、`SettingsFile::library` 定位库目录。磁盘以 `library.json`、`works/<work_id>.json` 和 `assets/<sha256>.<ext>` 为准。`store/src/json/codec.rs` 的 `encode_work`、`decode_document` 区分格式 1 和含游戏记录的格式 2。`store/src/json/mod.rs` 的 `Library::load_with` 通过 `store/src/lib.rs` 的 `prepare` 和 `store/src/schema.sql` 建立内存 SQLite，用于校验和派生查询。`Library::catalog` 读取目录，`Library::work_snapshot` 读取单作。
- **并发与版本**　`store/src/json/mod.rs` 的 `Library::lock` 取得 `library.lock` 后先执行 `sync::recover`。`Snapshot::revision` 由库 ID 与作品原始字节的 SHA-256 组成。`Library::write` 拒绝向存在 `issues` 的库写入，检查传入的期望版本和目标作品，落盘前再核对清单与原作品。
- **设置与凭据**　`apps/desktop/src-tauri/src/settings.rs` 的 `DEFAULTS` 引入 `apps/desktop/default-settings.json`，`overlay` 叠加库目录的 `settings.json`。`SettingsFile::update` 在 `settings.lock` 下更新用户覆盖项。`apps/desktop/src-tauri/src/sync/mod.rs` 的 `Saved::entry`、`Vault` 与 `apps/desktop/src-tauri/src/sources/twitch.rs` 的 `entry` 使用系统凭据库。设置、凭据和同步口令严禁进入收藏备份。
- **发布版本**　以 `apps/desktop/package.json` 为准。`tools/check-release-version.mjs` 校验 `apps/desktop/package-lock.json` 的顶层与根包、`apps/desktop/src-tauri/tauri.conf.json`、`apps/desktop/src-tauri/Cargo.toml` 和 `apps/desktop/src-tauri/Cargo.lock` 的 `afterglow` 包，五处版本必须一致。`store/Cargo.toml` 独立版本。

<!-- TODO: 确认 docs/json-library.md 目录备份预览合并表述与实际实现（restore_empty 仅空库恢复、已有库合并走单文件 preview_backup）是否同步修订 -->

## 高风险区（改前确认方案与回归方式）

- **原子落盘与迁移**　`store/src/json/mod.rs` 的 `safe_path`、`publish_asset`、`checked_write`、`move_new` 负责路径与内容校验、同目录暂存和单文件原子发布。新建文件用 `persist_noclobber`，禁用硬链接以兼容 Android 16。`store/src/json/migration.rs` 只读旧 SQLite 库，在副本上升级并回读校验，`publish_files` 最后发布清单。
- **跨库合并与目录切换**　`store/src/json/merge.rs` 的 `three_way`、`align_round_ids` 处理三方合并与轮次对齐。`store/src/json/sync.rs` 通过 `SwitchJournal`、`recover` 恢复中断的目录切换。`apps/desktop/src-tauri/src/backup.rs` 的 `Pending::preview`、`Pending::resolve` 用令牌绑定预览，确认时复核来源摘要和本地快照，拒绝过期导入。
- **Windows 云同步与端到端加密**　`apps/desktop/src-tauri/src/sync/{mod,wire,git,webdav,s3}.rs` 通过 `sync-v1/sync.lock` 互斥同步和配置变更。Git 发布核对远端 OID，WebDAV 和 S3 以 ETag 条件写入，禁止盲写。启用加密时，v4 使用 PBKDF2-HMAC-SHA256 和 AES-256-GCM 编解码清单与资源，解码后仍须校验摘要。
- **包标识**　`apps/desktop/src-tauri/tauri.conf.json` 的历史标识 `local.afterglow.m0` 定位旧 SQLite 库及 `sync-v1` 目录，变更前须安排路径迁移。`apps/desktop/src-tauri/tauri.android.conf.json` 使用 `io.github.niancapy.afterglow`，覆盖安装须沿用同一签名证书。
- **Windows 安装包**　`.github/workflows/release.yml` 在原生 x64 和 ARM64 运行器调用 `tools/build-installer.ps1`。x64 串行构建标准包与离线包，避免覆盖共享产物。ARM64 禁用离线包，因 `tauri-bundler 2.12.6` 的 `download_webview2_offline_installer` 会为非 x64 架构下载 x86 WebView2 运行时。
- **Windows 更新**　`apps/desktop/src-tauri/src/update.rs` 从 `niancapy/afterglow` 的 GitHub Releases 检查更新，每跳复核 HTTPS 和主机白名单。宿主选择同版、同架构标准包，按完整文件名匹配 `SHA256SUMS.txt` 的小写摘要。`apps/desktop/src/update.ts` 仅将精确的 `cancelled` 视为取消，下载和安装分阶段重试。用户确认后宿主锁定文件并复验，失败时阻止安装并允许重新下载。
- **Windows 重启**　宿主以 `/UPDATE /P /R` 启动 NSIS 后退出。Tauri 模板的 `CheckIfAppIsRunning` 处理仍在运行的实例，`.onInstSuccess` 负责重启一次。`apps/desktop/src-tauri/windows/hooks.nsh` 的安装后钩子仅用 `--initialize-settings` 初始化设置。
- **Android 发布包**　`.github/workflows/ci.yml` 和 `.github/workflows/release.yml` 共用 `tools/setup-android.sh`。发布时先用 `--split-per-abi` 构建 arm64 和 x86_64 单架构包，再构建 universal 双架构包。逐包校验包名、版本名、版本码与原生库 ABI 集合。四项签名配置须同时提供或全部留空，未签名 APK 仅存为工作流产物。
- **公开资产**　安装包按 `Afterglow_<ver>_<platform>_<arch>[-variant].<ext>` 命名，Android 的 x86_64 映射为 x64。仅 `publish-release` 有仓库写权限。`tools/verify-windows-release.mjs` 逐架构检查安装包名称与 MZ 文件头，拒绝遗留更新文件。`publish-release` 按文件名排序生成 `SHA256SUMS.txt` 后，以 `--arch all` 复验三个 Windows 包，逐件重算所有公开 EXE 与 APK 的 SHA-256，清单条目须一一匹配。草稿和发布后均核对正文与完整资产集合，Windows 与清单共 4 件，加上已签名的三个 APK 共 7 件。

## 关键历史决策（防反复推翻）

- 2026-11-26　宿主接管来源请求、资源与重定向，确保各跳沿用来源的代理选择。依据见 [Windows 计划](../windows-v1-plan.md)、[Bangumi 联调记录](../../LESSONS.md#联调-bangumi-时先核对代理路径再验证搜索和详情身份)。
- 2026-11-27　个人库改为逐作品 JSON，便于按文件备份、恢复和校验。内存 SQLite 复用领域约束与查询。实施日期见 `docs/json-library.md`、`docs/windows-v1-plan.md`，内存实现见公开提交 `4c42659`。
- 2026-12-19　Android 16 沙箱拒绝硬链接，新文件改用 `persist_noclobber` 发布。Android 采用独立包名以固定安装身份。依据见 [Android 首次建库记录](../../LESSONS.md#android-首次建库与原子写盘禁止使用硬链接迁移重名需核对内容)、`70baea0`、`033a0b8`。
- 2026-12-21　安装包统一由 GitHub Actions 构建和上传。依据见 `dd21e07`、`3b674bf`。
- 2026-12-25　Windows 更新以 GitHub Releases 为发布来源，依赖仓库发布权限与 HTTPS 保证来源可信，以同版 SHA-256 清单校验下载完整性。Windows 打包和发布无需配置私钥。
