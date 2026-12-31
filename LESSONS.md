# LESSONS.md（活跃错题缓冲池）

## 运作规则

- **准入与容量**：同一坑踩第 2 次或高危返工记入本文件，最多保留 **20 条**；超限时先清理再新增。
- **`no-prose` 晋升铁律（不同日期累计 `Seen >= 3×` 或发生 P0 事故）**：
  1. **首选（静态/硬门禁拦截）**：写成 Linter 规则、类型约束或静态脚本，验证可拦截历史错误后**立即删除本文件中的对应文字**。
  2. **次选（绑定回归测试）**：无法静态检查时，绑定具体回归测试，先红后绿验证后将测试路径或名称归档到 PR 或方案单，并移出活跃池。
  3. **兜底（架构不变量）**：仅当机器确实无法检查时，浓缩为一句话合入 `docs/architecture/invariants.md` 并删除本条。
- **主动清理（60 天 / 模型换代）**：条目超过 60 天未再触发，或切换新一代主力模型时，主动评估删除（过渡期可先标 `stale`），避免老模型保姆式补丁干扰新模型。
- **只读与收口**：常规实现分支/Worker 对本文件只读，候选错题随方案回执或汇报提交，由主控在合入收口阶段经 `.agents/skills/compound-lessons/SKILL.md` 统一归档与下沉。

按触发条件给条目命名，让接手另一处实现的人也能查到。记录能复核的失败样本和根因，原因尚待确认时写明已知边界。设计防线应说明在哪一步处理该条件，验收应给出能区分修复前后的操作和预期结果。

## 模板
### <一句话规则>
- **证据**：<commit/PR + 根因>
- **做法**：<可执行规避或验证方式；计划下沉目标：Lint / Type / Script / Test / Invariant>
- **计数**：Seen 1× (YYYY-MM-DD) | 状态：active

---

## 活跃条目

### 异步操作返回时须重新核对当前设置页与操作锁

- **证据**　`731510b` 的 [设置页](apps/desktop/src/settings.tsx) 等待更新检查时允许切页，检查失败后仍用点击时的状态跳转，正在拉取的导入页随之卸载。微信读书凭据仅锁定子页按钮，返回后也会丢失写入失败提示。
- **做法**　允许切页的检查在返回时核对组件仍挂载、仍在首页且操作锁空闲。需就地处理错误的凭据写入共用设置操作锁，在 `finally` 释放。[Edge 测试](apps/desktop/tests/desktop.test.mjs) 延迟 IPC 返回，分别验证切页后能取消拉取、返回受阻后仍可见写入错误。
- **计数**：Seen 1× (2026-12-26) | 状态：active

### 设置行布局与开关尺寸须核对未分层 CSS 的优先级

- **证据**　`567bf9b`、`d3cb317` 中的设置页与窄屏回归覆盖了两处冲突。[基础样式](apps/desktop/src/styles/base.css) 的未分层 `[data-slot='list-row']` 优先于 Tailwind 的 `@layer utilities`，行内控件会横向溢出。通用 checkbox 尺寸规则还会压缩 Switch 的透明输入框。
- **做法**　在 [设置样式](apps/desktop/src/settings.css) 中用同层的行修饰类控制布局，通用尺寸和焦点规则排除 `[data-slot='switch-input']`。用 Edge 在 320 像素宽度检查整行可点击、开关可切换、页面和预览弹窗无横向溢出。
- **计数**：Seen 1× (2026-12-26) | 状态：active

### Android 设置子页须先消费发给 window 的返回事件

- **证据**　`9ece7d5`、`d3cb317` 中的 [设置页](apps/desktop/src/settings.tsx) 与 [Android 导航测试](apps/desktop/tests/android-check.mjs) 使用 `window.dispatchEvent` 派发的 `afterglow-back`。监听器同在 `window` 的 `AT_TARGET` 阶段，同组按注册顺序执行。随状态重绑可能让外层导航先退出设置。
- **做法**　子页挂载时注册一次捕获监听，用 ref 读取最新状态。弹窗打开时交给弹窗处理，子页消费事件时调用 `preventDefault` 和 `stopImmediatePropagation`。用可取消事件验证首次返回设置目录、再次返回收藏，保存期间保持当前页。
- **计数**：Seen 1× (2026-12-26) | 状态：active

### 中文 CSV 先识别 BOM，再严格解码并核对表头

- **证据**　`ffd379c` 的 [CSV 解析器](apps/desktop/src-tauri/src/csv_io.rs) 在真实二酉导出上识别到 UTF-16LE BOM，解码后读出 24 列、349 条记录。直接按 UTF-8 读取会在解析表头前失败。
- **做法**　读取原始字节，先排除 UTF-32，再按 BOM 选择 UTF-16 字节序或 UTF-8，拒绝截断和非法编码。用合成样本验证引号、换行和列序，用内存回读核对导出数和一致数，真实样本仅记录计数。
- **计数**：Seen 1× (2026-12-26) | 状态：active

### Tailwind v4 合并文字类名时，CSS 变量须标明字号或颜色

- **证据**：`b3d101a` 的按钮使用 `cn`（兼容 `tailwind-merge`）合并类名。实测 `text-foreground text-[var(--text-body)]` 仅保留后一项，未标类型的字号被归入文字颜色组。
- **做法**：字号用 `text-[length:var(--text-body)]`，颜色用 `text-[color:var(--text-primary)]`。在 `apps/desktop` 运行 `node --input-type=module -e "import {cn} from 'cn'; console.log(cn('text-foreground text-[length:var(--text-body)]'))"` 应保留两项，移除 `length:` 可复现。
- **计数**：Seen 1× (2026-12-26) | 状态：active

### Tailwind v4 / Lightning CSS 构建前将 `-webkit-backdrop-filter` 写在标准属性之前

- **证据**：`eafc2a5` 构建后，详情页脚、右键菜单、桌面侧栏和移动导航四组规则只剩后写的前缀属性。书架筛选栏先写前缀，保留了两项。统一顺序后五组均保留标准属性。
- **做法**：同一规则先写 `-webkit-backdrop-filter`，再写 `backdrop-filter`。在 `apps/desktop` 运行 `npm.cmd run build`，再用 `rg -o -g '*.css' -- '-webkit-backdrop-filter:[^;}]+;backdrop-filter:[^;}]+' dist/assets` 核对五组声明。
- **计数**：Seen 1× (2026-12-26) | 状态：active

### 联调 Bangumi 时先核对代理路径，再验证搜索和详情身份

- **证据**　`4c42659` 收录了原 [工程错题本](docs/lessons.md) 的两次联调记录。2026-11-25 三次复测书籍、影视和游戏样本，首个搜索请求均在 15 秒后超时，详情未执行。经开发代理复测，三个样本均命中并通过详情身份核对。已知网络路径影响结果，具体故障节点未知。首请求没有响应正文时，无法判断字段映射或详情身份是否有误。
  2026-11-26 桌面宿主误走系统代理，三类搜索首页均报 Windows `12002`。开发启动器从本机已有订阅建立临时代理，将回环端口传给调试宿主后，三次搜索和详情均通过。桌面窗口收藏《老友记 第一季》时还写入了 35,271 字节的 JPEG。
- **做法**　按 [从源码运行](README.md#从源码运行) 启动开发代理，在仓库根目录运行 `pwsh -NoProfile -File tools/m0-bangumi.ps1`，对照 [成功响应摘录](tools/m0-bangumi-sample.jsonl) 核对《三体》`9585`、《老友记》`3864`、《影之刃零》`437526` 的搜索与详情身份。来源不可达时，匿名探针应记录失败阶段并以非零状态退出，详情标为待验。用 `node --test tools/m0-contracts.test.mjs` 以公开响应或合成样本离线验证分页和映射，用 `pwsh -NoProfile -File tools/m0-bangumi-route.test.ps1` 验证代理路由。
- **计数**：Seen 6× (2026-11-26) | 状态：active

### Android 首次建库与原子写盘禁止使用硬链接，迁移重名需核对内容

- **证据**　`70baea0` 修复，`bfafe0e` 记入原 [工程错题本](docs/lessons.md)。2026-12-19 在 Android 16 模拟器首启时，库清单所在目录允许创建和写入普通文件，但应用沙箱拒绝用 `fs::hard_link` 发布新文件，SELinux 日志出现 `avc: denied { link }`。
- **做法**　沿用 [文件提交](store/src/json/mod.rs) 的同目录暂存和 `persist_noclobber`。[迁移](store/src/json/migration.rs) 遇到重名时保留暂存内容，核对已有文件后再决定是否继续。运行 `cargo test --locked --manifest-path store/Cargo.toml --test json_library`。在 Android 上断网空库首启，手录作品，连续写入进度和感想，强制停止后重开，核对原记录和标识。模拟目标文件已存在的迁移中断，同内容可重试，冲突时保留原文件。
- **计数**：Seen 1× (2026-12-19) | 状态：active

### 干净检出跑宿主测试前须先生成 `apps/desktop/dist`，构建脚本与依赖须兼容跨平台

- **证据**　`dd21e07` 修复三处跨环境缺口。[宿主入口](apps/desktop/src-tauri/src/lib.rs) 的 `generate_context!` 在缺少前端构建产物时 panic。将 `node-win-x64` 列为必选依赖导致 Linux 上 `npm ci` 报 `EBADPLATFORM`。[安装包脚本](tools/build-installer.ps1) 未将 `TAURI_SIGNING_PRIVATE_KEY_PATH` 映射到 `TAURI_SIGNING_PRIVATE_KEY`，且 Linux 上 `$env:USERPROFILE` 为空。
- **做法**　保持 [离线验收脚本](tools/verify-windows.ps1) 在宿主 `cargo test` 前执行 `npm.cmd run test:ui`，先构建前端。[前端依赖](apps/desktop/package.json) 中的 `node-win-x64` 保留在 `optionalDependencies`。签名脚本需传递密钥路径，Linux 上用 `$env:HOME` 定位用户目录。删除构建产物 `apps/desktop/dist` 后复跑 `pwsh -NoProfile -File tools/verify-windows.ps1`，确认宿主测试前已重新生成该目录。
- **计数**：Seen 1× (2026-12-21) | 状态：active

### Android CI/Release 共用 `tools/setup-android.sh` 定位 `sdkmanager` 与 NDK 29，验签须兼容 Build Tools 36/37

- **证据**　`5235ac1` 修复 Build Tools 37 下 `apksigner` 的 V3.0 Signer 指纹解析误判。该提交的 GitHub Actions 运行 `50780417833` 因 Ubuntu 24.04 默认 `PATH` 找不到 `sdkmanager`，以状态码 127 失败。`7cab8ed` 抽出 [Android 环境脚本](tools/setup-android.sh) 后，运行 `50782192817` 的 Windows 与 Android 检查均通过。
- **做法**　[持续集成](.github/workflows/ci.yml) 与 [发布](.github/workflows/release.yml) 统一调用 `bash tools/setup-android.sh`，导出工具路径和指向 `29.0.14206865` 的 `NDK_HOME`。改动发布或验签逻辑时必跑 `node --test tools/release-scripts.test.mjs`，核对 Build Tools 36 和 37 的输出均能识别正确的证书指纹。
- **计数**：Seen 2× (2026-12-21) | 状态：active
