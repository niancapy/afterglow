<p align="center">
  <img src="apps/desktop/public/afterglow.svg" width="112" height="112" alt="">
</p>
<h1 align="center">Afterglow · 余韵</h1>
<p align="center">在 Windows 上记录读过的书、看过的影视和玩过的游戏。收藏存在本机，断网也能接着记。</p>
<p align="center">
  <a href="#第一次使用">第一次使用</a> ·
  <a href="#备份与换机">备份与换机</a> ·
  <a href="#从源码运行">从源码运行</a>
</p>

![Afterglow 开发版的书籍页，按想读和在读分组，显示各版本、阅读进度与最近感想](docs/images/bookshelf.png)

*上图使用示例收藏。*

## 第一次使用

通过[源码构建](#从源码运行)启动应用。打开 Afterglow 后，从「书籍」开始，也可以在侧栏切换到「影视」或「游戏」。

1. **收藏一个版本。** 点「手动收藏」填写书名和版本，例如《三体》第一部。联网时也可以点「搜索并加入」，核对版本和封面后再收藏。
2. **记下读到哪里。** 打开「想读」里的作品，点「开始阅读」，选择按章记录。读完第 3 章后填 3，下次读到第 7 章时填 7，本轮会显示「读完第 4–7 章」。总量可以留空。
3. **给下次留句话。** 写下感想，过几个月打开仍能看到上次的进度。重读时可以另开一轮，第一次读的感想和完成日期都能回看。

## 在开发版里找回记录

| 想做什么 | 从这里开始 |
| --- | --- |
| 找一本只记得几句感想的书 | 在书架按 `Ctrl + F`，输入标题、版本或最近感想中的词。`Enter` 打开首项，`Esc` 回到原位置。 |
| 在书籍、影视和游戏之间切换 | 每个类别在本次会话中分别记住筛选条件和浏览位置。页头可切换大小卡片、详细列表和紧凑列表。 |
| 找回某天看完的作品 | 打开「个人统计」，选择年份和类别，再点日期查看明细。统计时区可在「设置 → 系统设置」更改。 |
| 把本机没找到的作品加入收藏 | 点「去数据源搜索」带入关键词，确认后点「搜索作品」。 |

### 在线资料与同步

书籍可查微信读书、起点中文网、豆瓣和 Bangumi，影视可查 IMDb、豆瓣和 Bangumi，游戏可查 Steam、IGDB 和 Bangumi。可以在「设置 → 数据源管理」停用来源，也可以在搜索页按类别选择来源。某一来源失败时，可以单独重试。

使用 IGDB 时，在「数据源管理」点 IGDB 旁的齿轮，填写自己的 Twitch Client ID 和 Client Secret。Steam 可直接使用。代理选项在「设置 → 系统设置」，默认跟随系统。

本机手录与续记可以离线使用。跨设备同步默认关闭，按需在「设置 → 同步设置」配置自己的 Git、WebDAV 或 S3 存储。同步内容包含个人记录和图片，请选择只有你或受信任的人能访问的位置。 本地 Git 仓库路径可写为 `~/Repos/afterglow-data.git`。

## 备份与换机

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

Windows x64 开发环境需要 Git、Node.js 24 与 npm、Rust stable（MSVC）、Visual Studio 2022 Build Tools 的「使用 C++ 的桌面开发」工作负载和 Windows SDK，以及 WebView2。请在 PowerShell 中运行以下命令。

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
| `npm run installer` | 轻量包，已安装 WebView2 时直接使用，缺少时由内置引导程序联网安装 |
| `npm run installer:offline` | 离线大包，自带完整 WebView2 运行时，适合网络受限的电脑 |

两种打包命令均使用 PowerShell 7，输出在 `src-tauri/target/release/bundle/nsis/`，文件名分别以 `-light-setup.exe` 和 `-offline-setup.exe` 结尾。

<details>
<summary>可选的 Bangumi 代理联调</summary>

联调脚本使用 PowerShell 7 和 Mihomo。从 [Mihomo v1.19.34 发行页](https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.34) 下载 `mihomo-windows-amd64-compatible-v1.19.34.zip`，核对 SHA-256 后解压，将程序放在 `~/AppData/Local/AfterglowDev/mihomo.exe`。

在仓库根目录运行 `pwsh -NoProfile -File tools/m0-bangumi.ps1 -SetSubscription`，在隐藏提示中输入 HTTPS 订阅地址。脚本使用当前 Windows 用户的 DPAPI 加密保存地址。再次运行可更换订阅。

在 `apps/desktop` 运行 `npm start` 启动联调代理和应用。系统代理模式下，调试宿主通过会话专用的回环代理访问 Bangumi。关闭应用后，启动器清理临时节点和代理进程。单独复测来源可在仓库根目录运行 `pwsh -NoProfile -File tools/m0-bangumi.ps1`。[样本记录](tools/m0-bangumi-sample.jsonl)

</details>

## 项目结构

| 目录 | 职责 |
| --- | --- |
| [apps/desktop/src](apps/desktop/src) | React、TypeScript 和 Tailwind CSS 界面，使用 Vite 构建 |
| [apps/desktop/src-tauri](apps/desktop/src-tauri) | Tauri 2 与 Rust 宿主，负责本地设置、数据源请求和同步 |
| [store](store) | JSON 个人库、轮次与进度规则、内存 SQLite 校验和统计查询 |

[产品需求](docs/PRD.md) · [桌面设计](DESIGN.md) · [数据模型](docs/data-model.md) · [数据源规范](docs/data-source-plugin-v1.md)
