<p align="center">
  <img src="apps/desktop/public/afterglow.svg" width="112" height="112" alt="">
</p>
<h1 align="center">Afterglow · 余韵</h1>
<p align="center">在 Windows 和 Android 上记录读过的书、看过的影视和玩过的游戏。收藏存在本机，断网也能接着记。</p>
<p align="center">
  <a href="https://github.com/niancapy/afterglow/releases/latest">下载稳定版</a> ·
  <a href="#第一次使用">第一次使用</a> ·
  <a href="#备份与换机">备份与换机</a> ·
  <a href="#从源码运行">从源码运行</a> ·
  <a href="#构建-android-安装包">构建 Android 安装包</a>
</p>

在 [Releases](https://github.com/niancapy/afterglow/releases) 的 **Assets** 中按设备选择安装包。自 v0.4.2 起，文件名采用 `Afterglow_<ver>_<platform>_<arch>[-variant].<ext>`，`<ver>` 为去掉 `v` 的版本号。Android 8.0 及以上设备可安装已签名的 APK。

| 下载文件 | 适用设备或用途 |
| --- | --- |
| `Afterglow_<ver>_windows_x64-standard-setup.exe` | Intel 或 AMD 64 位电脑，缺少 WebView2 时联网安装 |
| `Afterglow_<ver>_windows_x64-offline-setup.exe` | Windows x64，内含完整 WebView2 运行时，可断网安装 |
| `Afterglow_<ver>_windows_arm64-standard-setup.exe` | Windows ARM64 电脑，缺少 WebView2 时联网安装 |
| `Afterglow_<ver>_android_arm64.apk` | ARM64 手机和平板（`arm64-v8a`） |
| `Afterglow_<ver>_android_x64.apk` | `x86_64` 设备和模拟器 |
| `Afterglow_<ver>_android_universal.apk` | 同时支持上述两种 Android 架构，架构不确定时选此包 |
| `SHA256SUMS.txt` | 核验本次发布的所有 EXE 和 APK 的 SHA-256 |

![Windows 书架按想读和在读分组，显示版本、阅读进度与最近感想](docs/images/bookshelf.png)

<p align="center">
  <img src="docs/images/android-library.png" width="30%" alt="Android 收藏页，展示在读书籍、章节进度和最近感想">
  <img src="docs/images/android-progress.png" width="30%" alt="作品详情，可在底部更新章节进度或写感想">
  <img src="docs/images/android-calendar.png" width="30%" alt="个人统计月历和所选日期的活动明细">
</p>

*Windows 与 Android 截图均使用示例收藏。*

## 第一次使用

打开余韵，默认进入「书籍」。电脑用左侧栏切换类别，手机在「收藏」顶部切换「书籍」「影视」「游戏」。

1. **收藏第一本书。** 电脑点「手动收藏」，手机点右上角的「＋」。填写标题，例如「三体 第一部」，选择「想读」并保存。也可以在搜索页查找作品，核对版本和封面后再收藏。
2. **记下读到哪里。** 打开作品，点「开始阅读」，选择按章记录。读到第 3 章，在「累计到」填 3 并点对号。下次填 7，本轮会显示「读完第 4–7 章」。总量可以留空。
3. **给下次留句话。** 点灯泡写感想。再次打开作品，进度和最近感想就在一起。重读时可以另开一轮，第一次读的感想和完成日期都能回看。

## 找回记录

| 想做什么 | 从这里开始 |
| --- | --- |
| 找一本只记得几句感想的书 | 在收藏的筛选框输入标题、版本或最近感想中的词。电脑上按 `Ctrl + F` 聚焦，`Enter` 打开首项。在筛选框按 `Esc` 清空关键词，回到原来的浏览位置。 |
| 在书籍、影视和游戏之间切换 | 每个类别在本次会话中分别记住筛选条件和浏览位置。页头可切换大小卡片、详细列表和紧凑列表。 |
| 找回某天看完的作品 | 打开「个人统计」选择年份和类别，手机上还能选择月份。点日期查看当天的进度和感想。 |
| 把本机没找到的作品加入收藏 | 点「去数据源搜索」带入关键词，点「搜索作品」开始联网查询。也可以直接点「手动收藏」，标题和类别会自动填好。 |

### 在线资料与同步

书籍可查微信读书、起点中文网、豆瓣和 Bangumi，影视可查 IMDb、豆瓣和 Bangumi，游戏可查 Steam 和 Bangumi。可以在设置里停用来源，也可以在搜索页按类别选择来源。某一来源失败时，可以单独重试。

Windows 还支持 IGDB。在「数据源管理」点 IGDB 旁的齿轮，填写自己的 Twitch Client ID 和 Client Secret。两端的 Bangumi 默认跟随系统代理，也可以设置为直连或使用免认证 HTTP 代理。其他内置来源直连。

Windows 可在「设置 → 同步设置」配置自己的 Git、WebDAV 或 S3 存储，默认关闭。本地 Git 仓库路径可写为 `~/Repos/afterglow-data.git`。同步内容包含个人记录和图片，请选择受信任的私有位置。手机和电脑之间可以用下面的备份文件互转。

## v0.4.1 新功能

- GitHub/Git、WebDAV 和 S3 同步支持令牌凭据、记录清单与图片原件分离传输，图片按内容哈希复用，减少重复上传。
- 同步支持可选的数据加密口令，记录和图片都会使用口令加密后再上传。同步会合并本机与远端改动，冲突时先预览确认。
- 同步前显示记录和图片大小，超过单项或总量上限时阻止同步并保留本地收藏。
- 同步冲突细化到记录字段，支持中断恢复、共同基线校验和过期预览保护。
- 备份导入先校验并预览，已有收藏可选择保留本机或采用备份版本，导入失败时保留原数据。

## Windows 自动更新

使用旧版签名更新器的用户，请先从 [Releases](https://github.com/niancapy/afterglow/releases) 下载同架构的新版安装包，手动覆盖安装一次。

余韵启动时从 GitHub Releases 检查更新。点击「发现新版本」可查看发布说明，也可在「设置 → 系统设置」手动检查。

点击「立即下载更新」后，余韵按架构下载标准包，用同一版本的 `SHA256SUMS.txt` 核对 SHA-256。下载期间可以取消或转到后台。校验通过后，余韵会询问是否立即安装。确认后，余韵再次校验安装包，启动安装程序并自动退出，安装成功后重新打开。若安装包已被清理或校验失败，可直接重新下载。

## 备份与换机

### 手机与电脑互转

1. 在手机打开「设置 → 系统与备份」，或在电脑打开「设置 → 系统设置」。点「导出备份」，把 `Afterglow.json` 保存到自己能找回的位置。文件包含进度、私人感想和图片，最大 64 MiB，请妥善保管。
2. 把文件传到另一台设备，点「导入备份」并选择文件。核对新增、合并感想、重复和待选择的作品数量。
3. 有冲突时逐部选择版本。选择备份会替换该作品的完整记录。点「确认合并」才会写入。只在本机的作品会保留。时区、来源设置、代理和同步凭据留在各自设备。

Android 在应用私有目录保存个人库。卸载或清除应用数据前，先导出到应用外的目录。覆盖安装需要相同的签名。

### Windows 整个文件夹备份

1. 关闭 Afterglow，打开个人库目录。本文用 `~` 表示当前用户的主目录。个人库默认位于 `~/Documents/Afterglow/`，Windows「文档」已重定向时请从系统的「文档」进入 `Afterglow`。
2. 将 `library.json`、`works/` 和 `assets/` 一起复制到同一个备份文件夹。作品、轮次和感想在 `works/`，已缓存的图片在 `assets/`。
3. 在目标电脑打开「设置 → 系统设置 → 从备份恢复收藏」，填写含 `library.json` 的目录，例如 `~/Backups/Afterglow`。请在空库中恢复，包括归档在内的所有类别都需为空。

[个人库目录与恢复说明](docs/json-library.md)

<details>
<summary>手动编辑设置与旧版迁移</summary>

`settings.json` 只保存本机覆盖项。例如 `{"timeZone":"UTC"}` 只更改时区，删除该项即可恢复默认值。手动编辑后以 UTF-8 保存并重启。可用初始值见[默认设置](apps/desktop/default-settings.json)。

升级旧版 SQLite 库时，首次打开书架会从系统漫游应用数据目录（默认 `~/AppData/Roaming/local.afterglow.m0/library.sqlite3`）读取一致快照，核对轮次、活动和图片后启用 JSON 库。原数据库保留在原处。

</details>

## 从源码运行

Windows x64 和 ARM64 开发环境需要 Git、Node.js 24 与 npm、对应架构的 Rust stable（MSVC）、Visual Studio 2022 Build Tools 的「使用 C++ 的桌面开发」工作负载和 Windows SDK，以及 WebView2。请在 PowerShell 中运行以下命令。

```powershell
git clone https://github.com/niancapy/afterglow.git
cd afterglow/apps/desktop
npm ci
npm run desktop
.\src-tauri\target\debug\afterglow.exe
```

`npm run desktop` 构建调试版，最后一行启动窗口。调试版与安装版默认使用同一份个人库。仓库的 npm 和 Cargo 配置分别使用 npmmirror 和 rsproxy。

在 `apps/desktop` 下运行下列命令完成验证或打包。界面测试使用本机 Microsoft Edge。

| 命令 | 用途 |
| --- | --- |
| `npm run test:ui` | 构建前端并验证界面交互 |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml` | 验证桌面宿主 |
| `cargo test --locked --manifest-path ../../store/Cargo.toml` | 验证存储、升级和重启读回 |
| `npm run installer` | 按本机架构构建 Windows x64 或 ARM64 标准包 |
| `npm run installer:offline` | 仅限 Windows x64，内含完整 WebView2 运行时 |
| `pwsh -NoProfile -File ../../tools/build-installer.ps1 -Arch arm64` | 在 Windows ARM64 上构建标准包 |

打包命令均使用 PowerShell 7，输出在 `src-tauri/target/release/bundle/nsis/`。同一目录下请依次构建标准包和离线包。

Windows 本地打包无需私钥。发布时，GitHub Actions 汇总两种架构的安装包并生成校验清单。

### 构建 Android 安装包

支持 Android 8.0（API 26）及以上的 ARM64 手机和 x86_64 模拟器。界面依赖 Android System WebView，请使用 Chromium 111 或更新的内核。

以下命令在 Windows x64 的 `apps/desktop` 目录运行。先安装上述开发工具和前端依赖。Android 构建另用 PowerShell 7、JDK 21、Android SDK 命令行工具、Platform 37、Build Tools 37.0.0、Platform Tools 和 NDK r29。将 `JAVA_HOME`、`ANDROID_HOME` 指向本机的 JDK 和 SDK 目录。Windows 需允许创建符号链接，可打开系统开发者模式。

```powershell
$env:NDK_HOME = Join-Path $env:ANDROID_HOME 'ndk/29.0.14206865'
rustup target add aarch64-linux-android x86_64-linux-android
npm run android -- --debug
```

调试包位于 `src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`，可直接安装。只调试模拟器时可运行 `npm run android -- --debug --target x86_64`。首次构建请使用上述命令生成 Tauri 插件配置，再用 Android Studio 打开 `src-tauri/gen/android`。

运行 `npm run android -- --split-per-abi` 分别构建 ARM64 和 x86_64 发布包，运行 `npm run android` 构建通用包。未签名文件位于 `src-tauri/gen/android/app/build/outputs/apk/<flavor>/release/app-<flavor>-release-unsigned.apk`，其中 `<flavor>` 为 `arm64`、`x86_64` 或 `universal`。分发前用自己的密钥签名并验签。请将密钥和口令保存在仓库外，后续升级沿用同一密钥。

<details>
<summary>可选的 Bangumi 代理联调</summary>

联调脚本使用 PowerShell 7 和 Mihomo。从 [Mihomo v1.19.34 发行页](https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.34) 下载 `mihomo-windows-amd64-compatible-v1.19.34.zip`，核对 SHA-256 后解压，将程序放在 `~/AppData/Local/AfterglowDev/mihomo.exe`。

在仓库根目录运行 `pwsh -NoProfile -File tools/m0-bangumi.ps1 -SetSubscription`，在隐藏提示中输入 HTTPS 订阅地址。脚本使用当前 Windows 用户的 DPAPI 加密保存地址。再次运行可更换订阅。

在 `apps/desktop` 运行 `npm start` 启动联调代理和应用。系统代理模式下，调试宿主通过会话专用的回环代理访问 Bangumi。关闭应用后，启动器清理临时节点和代理进程。单独复测来源可在仓库根目录运行 `pwsh -NoProfile -File tools/m0-bangumi.ps1`。[样本记录](tools/m0-bangumi-sample.jsonl)

</details>

## GitHub Actions

推送到 `main` 或向 `main` 提交拉取请求时，[CI](.github/workflows/ci.yml) 在 `windows-latest`（x64）和 `windows-11-arm`（ARM64）上分别执行完整离线验收，在 Ubuntu 24.04 上构建 Android ARM64 调试包。CI 也可手动运行或由 Release 调用，无需配置 Secrets。

推送与仓库版本一致的 `vX.Y.Z` 标签后，[Release](.github/workflows/release.yml) 会校验版本，在同一提交上通过 CI 后再打包。两个 Windows 任务分别核对安装包名称和 MZ 文件头。Android 任务逐包核对包名、版本和 ABI，配置签名后再对齐、签名并验签。

只有 `publish-release` 具有仓库写权限。它按文件名排序生成 `SHA256SUMS.txt`，逐个重算 EXE 和 APK 的 SHA-256 并与清单核对。默认发布 3 个 Windows 安装包和 1 份清单，共 4 件。加上 3 个已签名的 Android 安装包时共 7 件。

工作流先创建草稿，将本次提交标题和 GitHub 自动生成的发布说明写入正文。上传后核对正文和完整资产集合，通过后才公开，再回读核验。带预发布后缀的标签（如 `vX.Y.Z-rc.1`）会标记为预发布，稳定版保留 Latest。

在 **Actions → Release → Run workflow** 选择要构建的分支或标签。默认仅演练，构建产物可在本次运行的 Artifacts 下载。`tag` 留空时使用仓库版本，填写时须与版本匹配。勾选 `publish_release` 才会手动发布，缺少对应标签时将从本次构建的提交创建。失败后可重跑并更新同名草稿，已公开的版本会阻止覆盖。

| Artifact | 文件 |
| --- | --- |
| `windows-x64-release-assets` | x64 标准包和离线包 |
| `windows-arm64-release-assets` | ARM64 标准包 |
| `android-release-assets` | 已签名的 arm64、x64 和 universal APK |
| `android-unsigned-artifact` | 三个 `Afterglow_<ver>_android_<arch>-unsigned.apk`，仅保留在本次 Actions 运行中 |

### 发布密钥

**Windows 发版无需配置任何 Secrets。** 仅在需要公开发布已签名的 Android APK 时，才需在仓库 **Settings → Secrets and variables → Actions** 添加下列四项签名密钥配置。证书指纹可选。演练和正式发布使用相同的签名配置。

| Secret | 用途 |
| --- | --- |
| `ANDROID_KEYSTORE_BASE64` | Android 签名密钥库文件的单行 Base64 编码 |
| `ANDROID_KEYSTORE_PASSWORD` | 密钥库口令 |
| `ANDROID_KEY_ALIAS` | 签名密钥别名 |
| `ANDROID_KEY_PASSWORD` | 签名密钥口令 |
| `ANDROID_SIGNING_CERT_SHA256` | 可选，签名证书的 SHA-256 指纹，允许带冒号 |

Android 签名需要同时填写密钥库、密钥库口令、别名和密钥口令。四项全空时，未签名 APK 仅保存在 `android-unsigned-artifact` 中。只填部分或证书指纹不匹配时，工作流会终止发布。

## 项目结构

| 目录 | 职责 |
| --- | --- |
| [apps/desktop/src](apps/desktop/src) | Windows 和 Android 共用的 React、TypeScript 和 Tailwind CSS 界面 |
| [apps/desktop/src-tauri](apps/desktop/src-tauri) | Tauri 2 与 Rust 宿主，负责本地设置、数据源、备份和 Windows 同步 |
| [Android 工程](apps/desktop/src-tauri/gen/android) | Kotlin 原生入口、系统返回、屏幕边缘与软键盘适配、Gradle 构建 |
| [store](store) | JSON 个人库、轮次与进度规则、内存 SQLite 校验和统计查询 |

[产品需求](docs/PRD.md) · [界面设计](DESIGN.md) · [数据模型](docs/data-model.md) · [数据源规范](docs/data-source-plugin-v1.md)

## 许可协议

本项目采用 **MIT + No Capture License (MITNC-1.1)**（`LicenseRef-MITNC-1.1`），详见 [LICENSE](LICENSE)。
