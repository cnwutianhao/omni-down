# AGENTS.md

本文件为在本仓库工作的 AI coding agent 提供项目级规则。功能与使用说明见
[README.md](README.md)，内置技能的来源与许可见 [`.agents/skills/README.md`](.agents/skills/README.md)。

## 仓库定位

**OmniDown** — 跨平台全能下载器（BT 磁力 + HTTP 直链双引擎），Electron + WebTorrent。

- 运行时：Node.js ≥ 22（WebTorrent 3.x 要求），Electron 33
- 平台：macOS / Windows / Linux，界面与功能一致，仅系统集成细节按平台适配
- 语言：纯 JavaScript（ESM，`"type": "module"`），**无 TypeScript、无构建步骤**
- 依赖：只有 `webtorrent` 一个运行依赖；`electron` / `electron-builder` 为开发依赖
- 入口：`src/main/main.js`（旧 Electron 界面，保留）；新界面：`ui/`（Rust + GPUI），由 `src/main/backend.js` 通过 stdio JSON Lines 协议驱动
- 旧界面：`src/renderer/index.html` + `styles.css` + `renderer.js`（无框架原生 DOM）；新界面：`ui/src/{main,view,text_input,backend,theme}.rs`
- 测试：`scripts/*.mjs`，直接 `node scripts/xxx.mjs` 运行，不用测试框架

## 修改前先读

按任务读取最小必要文件：

- 主进程 / IPC / 窗口 / 菜单：`src/main/main.js`、`src/preload/preload.cjs`
- HTTP 直链引擎：`src/main/http-engine.js`、`scripts/http-engine-test.mjs`
- BT 引擎：`src/main/torrent-engine.js`、`scripts/verify-features.mjs`
- 界面 / 样式 / 交互：`src/renderer/renderer.js`、`index.html`、`styles.css`、`platform.js`
- 磁盘监控 / 速度历史：`src/main/disk-monitor.js`、`src/main/speed-history.js`
- 打包 / CI：`package.json`（`build` 字段）、`.github/workflows/build.yml`
- 依赖与镜像：`package.json`、`.npmrc`

## 常用命令

```bash
npm install            # 国内走 .npmrc 里的 npmmirror 镜像
npm run ui             # 新界面：Rust + GPUI（cargo run --manifest-path ui/Cargo.toml）
npm run ui:build       # 编译新界面（产物 ui/target/debug/omnidown）
npm start              # 旧界面：Electron 渲染层（electron .）
npm run backend        # 单独运行无界面 Node 后端（stdin/stdout JSON Lines）

# 改引擎后的最小验证集
node scripts/repro-p0-p1.mjs && node scripts/repro-schedule-restart.mjs && \
node scripts/http-engine-test.mjs && node scripts/stability-test.mjs 50

# 本地打包（只能打当前系统 + 当前架构）
npm run dist           # mac（本机架构，产出 dmg）
npm run dist:win       # Windows（需在 Windows 上跑）
npm run dist:linux     # Linux（AppImage + deb + rpm）
```

## 内置 Skills

通用工程技能位于 `.agents/skills/`（`.github/skills` 是指向它的符号链接，技能本体只有一份）。
开始任务时先查看可用技能的 `SKILL.md`，命中任务类型时按对应技能流程执行；
来源、许可与筛选说明见 `.agents/skills/README.md`。技能内容为上游原文，除同步上游更新外不要改写。

## 目录结构

```
src/
├── main/                    # Electron 主进程
│   ├── main.js              # 入口：窗口、IPC 注册、引擎装配、设置与数据迁移
│   ├── torrent-engine.js    # BT 引擎（WebTorrent 封装）：任务/做种限制/流媒体
│   ├── http-engine.js       # HTTP 直链引擎：多线程分块/断点续传/队列/限速
│   ├── disk-monitor.js      # 磁盘空间监控（30s 周期）
│   ├── speed-history.js     # 速度历史采样（5 档时间窗）
│   └── backend.js           # 无界面 Node 后端：stdio JSON Lines 协议（供 GPUI 界面驱动）
├── preload/
│   └── preload.cjs          # contextBridge 安全桥接（唯一 .cjs，因主项目是 ESM）
└── renderer/
    ├── index.html           # 旧 Electron 界面结构（含所有弹窗模板，保留作参考）
    ├── styles.css           # 深色主题样式（CSS 变量在 :root）
    ├── platform.js          # 平台标记（html[data-platform] / html[data-os]）
    └── renderer.js          # 旧界面逻辑（无框架，原生 DOM；新界面文案/逻辑的对照范本）
ui/                          # 新界面：Rust + GPUI 独立 crate（package omnidown）
├── Cargo.toml
└── src/
    ├── main.rs              # 入口：窗口、菜单、快捷键、actions
    ├── view.rs              # 主视图：标题栏 / 侧栏 / 添加栏 / 任务列表 / 弹窗 / 图表 / toast
    ├── text_input.rs        # 单行输入框（EntityInputHandler + IME + 选区/剪贴板）
    ├── backend.rs           # 后端进程管理与 JSON Lines 协议客户端
    └── theme.rs             # 配色与文本格式化（对齐 styles.css / renderer.js）
scripts/                     # 测试与诊断脚本（node 直接运行）
build/                       # 打包资源：icon.png（mac/linux）、icon.ico（win）
```

## 不可破坏的不变量

### 依赖与安装

- **`node-datachannel` 被 `overrides` 钉在 `0.33.4`，不要随意移除**。
  - `0.32.x` 及更早的 install 脚本是 `prebuild-install || (… prebuild)`：从 GitHub Releases 下载二进制，
    国内失败后回退到已废弃的 `prebuild@13`，在 Node ≥ 22 上直接崩（`expected first argument to be an array`）。
  - `0.33.x` 改成 npm 平台分包（`@node-datachannel/linux-x64-gnu` 等），走 registry 而非 GitHub，没有 install 脚本。
  - 它是 `webtorrent → @thaunknown/simple-peer → webrtc-polyfill` 的传递依赖，不会出现在 `dependencies` 里。
- `.npmrc` 里的 `electron_mirror` / `electron_builder_binaries_mirror` 不能删：国内直连 GitHub 会 `ECONNRESET`。
  npm 11 对这两个非标准键打印 `Unknown project config` 警告，属预期行为。
- `.npmrc` 的 `cache` 用 `~` 展开，不要改回绝对路径（mac 上写死的 `/Users/...` 在 Linux 会直接 EACCES）。
- `package.json` 的 `allowScripts` 是 npm 11 的脚本白名单，新增/升级带 install 脚本的包时要同步补条目。

### 双引擎架构与 IPC

- 所有任务统一呈现在一个列表，靠 `task.kind` 区分：`'http'` 或 BT（无 kind 字段）；`infoHash` 是界面唯一 key。
- **新增任务相关 IPC 必须考虑双引擎路由**：先查 `httpEngine.tasks.get(hash)`，命中走 HTTP 引擎，
  否则走 BT 引擎（参考 `main.js` 的 `t:pause` / `t:resume` / `t:remove` / `t:open-folder` / `t:reveal` / `t:play`）。
- UI 状态聚合在 `mergedState()`（main.js 模块级），两个引擎的 `update` 事件都转发到它；
  界面按全量快照 patch DOM，不要改成增量协议。
- 限速设置以 `settings.limits` 为准，两个引擎共用；启动恢复时两个引擎都要调用 `setSpeedLimit`。
- preload 只暴露白名单方法；渲染层通过 `window.bt` 调 IPC，不开启 `nodeIntegration`。

### WebTorrent 3.x 的坑（改引擎代码前必读）

- `client.get(id)` 是 **async**；同步查找用 `engine._torrentOf(hash)`（遍历 `client.torrents`）
- `torrent.infoHash` 在 `_infoHash` 事件后才可用，`client.add()` 返回时是 undefined
- `torrent.timeRemaining` 单位是**毫秒**，序列化时除以 1000
- 文件级 `progress` 可能为负数，必须 clamp 到 [0,1]
- 流媒体：`client.createServer()`（在 client 上，不在 torrent 上）；URL 路径必须匹配 `file.path`（含目录）
- 恢复会话时以状态文件为准清空并重建 `records`，否则 `finalize` 会误判为「已登记」而跳过事件绑定

### HTTP 引擎

- `task._run` 是运行代号：`_download` 开始时递增，`pause` / `remove` 也递增以作废当前轮次。
  旧轮次的 pump 在 `await` 之后（尤其是限速等待后）必须检查 `task._run !== run` 并退出；
  `finally` 里只有当前轮次才能关 fd / 提升队列。否则「暂停→快速恢复」时旧连接会写入新 fd、重复计数 `received`。
- 队列名额在 `_schedule` 里同步预留（`_starting`），不要在 `setTimeout` 回调里才判断并发；
  否则批量添加会突破 `MAX_ACTIVE`。
- 令牌桶桶容量取 `max(limit, 单次读块大小)`，改限速实现时不要改回固定小桶，否则小限速会死锁。
- `_finish` 严格校验：字节数不符或 rename 失败都抛错走 error 状态（保留 `.part` 可重试），
  不要改回「假装完成」。
- `_uniquePath` 分配文件名时要同时避开磁盘文件、残留 `.part` 和其他任务已占用的名字
  （并发添加同一 URL 时都还没落盘，否则会共用同一个 `.part`）。
- 限速提示（notice）在 IPC 层发，引擎的 `setSpeedLimit` 保持静默（启动恢复设置时也会调用）。

### 状态持久化

- 两个引擎各自持久化：BT → `torrents.json`，HTTP → `http-tasks.json`（`app.getPath('userData')` 目录）。
- **必须原子写**：先写 `.tmp` 再 `rename`，且 `_saveState` 有 `_saving` 互斥锁（并发写会损坏文件，已踩过坑）；
  不要去掉 `_dirty` 补偿，也不要改成同步阻塞写。
- HTTP 引擎的 `.part` 文件是断点续传载体，删除任务时记得清理。
- 用户数据目录含从旧版 TorrentFlow 的一次性迁移逻辑（`main.js` 启动处），勿删。
- `settings.json` 保存下载目录、限速、做种限制；下载目录变更要同步更新两个引擎和磁盘监控。

### 界面与文案

- 新界面（GPUI）与旧界面（Electron）共用同一套文案、配色与交互；改界面文案/配色/交互时两边同步，
  并保持 `backend.js` 协议兼容（请求 `{id, method, params}`；响应 `{id, ok, result|error}`；事件 `event: ready|state|notice`）。
- GPUI 的 `on_click` 只对 `.id(...)` 之后的 `Stateful<Div>` 可用；循环内的行/按钮要带唯一 id（可用 `infoHash`）。
- GPUI 的 `KeyBinding::new` 不解析 `secondary-*`，mac 用 `cmd-*`、其他平台用 `ctrl-*`。
- 中性场景用「链接 / 任务 / 下载」；**只有 BT 专属语境才用**「磁力 / 种子 / 做种」。
- 复制按钮等按任务类型区分文案（HTTP → 下载链接，BT → 磁力链接）。
- 卡住的任务要给诊断提示（`renderer.js` 的 hint 逻辑），不要删掉分档条件。
- 种子文件名、简介等来自不可信内容，一律 `textContent` / 属性赋值，不拼进 `innerHTML`。
- `index.html` 的 CSP 是 `default-src 'self'`：内联 `<script>` 会被拦截，新增脚本放独立文件。
- 渲染层 DOM 复用依赖 `nodes` Map（按 `infoHash`），不要每帧全量重建节点。

### 平台兼容

- 窗口配置按 `process.platform` 分支（mac：`hiddenInset` 红绿灯；win/linux：原生标题栏）；
  菜单在 win/linux 置空，mac 保留中文精简菜单以承载 ⌘C/⌘V/⌘Q 等 role。
- CSS 用 `html[data-platform]` 区分标题栏留白；`data-platform` 是二值（mac / other），不要改成三值；
  界面文案用 `html[data-os]`（mac / win / linux）。
- 字体栈必须包含 Segoe UI / Microsoft YaHei（Windows）。
- 不要引入 macOS 专属 API（osascript 等）；`shell.*` 是跨平台的，放心用。
- 空状态等图标用内联 SVG，不用 emoji 字符（各平台字形不一致）。

### 打包与发布

`.github/workflows/build.yml` 用手动触发 / 推 main / 打 tag 构建 5 个打包 job，另含 Linux 回归测试 job：

| 平台 | 架构 | Runner | 产物 |
|---|---|---|---|
| macOS | x64（Intel） | `macos-15-intel` | `.dmg` |
| macOS | arm64（Apple M） | `macos-15` | `.dmg` |
| Windows | x64 | `windows-2025` | NSIS `.exe` |
| Windows | arm64 | `windows-11-arm` | NSIS `.exe` |
| Linux | x64 | `ubuntu-22.04` | `.AppImage` + `.deb` + `.rpm` |

- **.deb 与 .rpm 覆盖不同发行版**：deb 面向 Debian 系（Ubuntu / Debian / Mint / Kali），rpm 面向 Red Hat 系
  （RHEL / Fedora / CentOS Stream / Rocky / Alma / openSUSE）；AppImage 与发行版无关，作为通用免安装包。
- 架构参数必须写成独立的 `--x64` / `--arm64`，**不能写 `--mac x64`**（会被当成 target 名报 `Unknown target: x64`）。
- `artifactName` 统一带 `${os}-${arch}`：两个 mac job 默认都产出 `OmniDown-1.0.0.dmg`，不加后缀会互相覆盖。
- Windows ARM64 的 `bufferutil` / `utf-8-validate` / `utp-native` 没有 win32-arm64 预编译包，
  属于 optional 依赖会被跳过；`ws` 与 `webtorrent` 内部 try/catch 回退到纯 JS 实现，功能正常、CPU 略高。
- 产出的包都未签名：macOS 需 `xattr -cr`，Windows 会触发 SmartScreen。
- Electron 不支持交叉打包（原生模块），各平台各自打；`npm run dist:all` 在非 mac 上会直接报错退出。
- 国内网络需要 `ELECTRON_MIRROR=https://npmmirror.com/mirrors/electron/`；GitHub runner 上应改回官方地址
  （工作流里已设置），改工作流时不要丢掉。
- 图标：`build/icon.png`（2048px master，8-bit RGBA）/ `build/icon.ico`（Windows，含 16/24/32/48/64/128/256 七种尺寸）。
  - `scripts/gen-icon-ico.mjs` 从 `icon.png` 重新生成多尺寸 ICO，**纯 Node 实现（只用内置 zlib），三平台都能跑**；
    缺尺寸时 Windows 会缩放导致发糊。
  - `scripts/gen-icon.js` 是早期用 macOS `osascript` + Cocoa 画 master PNG 的脚本，**只能跑在 macOS 上**；
    在 Windows / Linux 上改图标请直接替换 `icon.png` 后再跑 `gen-icon-ico.mjs`。

## 测试

所有测试脚本直接 `node scripts/xxx.mjs` 运行，无需测试框架：

| 脚本 | 用途 |
|---|---|
| `stability-test.mjs` | **改引擎后必跑**：N 轮混合场景压测（默认 100） |
| `http-engine-test.mjs` | HTTP 引擎 17 项功能测试 |
| `qb-features-test.mjs` | 磁盘监控/速度历史/做种限制 15 项 |
| `verify-features.mjs` | BT 文件选择/流媒体验证 |
| `repro-p0-p1.mjs` | 并发保存崩溃/小限速死锁/图表时间窗/deselected 恢复 4 项回归 |
| `repro-schedule-restart.mjs` | HTTP 批量添加不突破并发上限 / stop 后再 start 能恢复 7 项回归 |
| `ui-test.mjs` / `ui-test-features.mjs` | UI 自动化（需 `--remote-debugging-port=9222` 启动应用） |
| `ui-stress.mjs` | 桌面端端到端压测（真实 UI 操作 + 并发/暂停 + 内存与 DOM 趋势，需调试端口） |
| `test-server.mjs` | 本地测试 HTTP 服务器（压测依赖） |

- 启动 `test-server.mjs` 后要等 stdout 输出「就绪」再发请求（2 秒兜底），不要用固定 `setTimeout` 硬等，
  机器负载高时会偶发连接失败。
- 轮询完成状态的等待上限要留足余量（慢机器 / CI），但竞态复现脚本里的精确时间窗不要随意放大。
- `ui-test.mjs` / `ui-test-features.mjs` 需要公网 DHT/tracker 解析真实种子元数据；`ui-stress.mjs` 只覆盖 HTTP 直链。
- 桌面端压测（需另起测试服务器与带调试端口的应用，用独立 user-data-dir 避免污染真实任务列表）：

```bash
node scripts/test-server.mjs 8 18090 &
./node_modules/.bin/electron . --remote-debugging-port=9222 --user-data-dir=/tmp/omnidown-stress-ud &
node scripts/ui-stress.mjs 200 18090
```

- `ui-stress.mjs` 用应用自身的限速把单任务拉长到可观测（本地回环否则 ~100ms 就下完，暂停和并发上限都测不到）。
- 输入框是单行 `<input>`，多条链接用**空格**分隔（`\n` 会被吞掉）。
- 只覆盖 HTTP 直链；BT 依赖公网做种者，不适合做多轮压测。

### 最小验证集按改动范围区分

- 引擎 / IPC / 持久化改动：`repro-p0-p1.mjs` + `repro-schedule-restart.mjs` + `http-engine-test.mjs` + `stability-test.mjs 50`
- 纯渲染层改动（`styles.css` / `index.html` / 仅涉及样式与布局的 `renderer.js`）：
  启动应用目视确认即可，不必跑引擎测试

## 修改流程

1. 先读相关源码与测试，确认改动边界；原因不明时先取证再改。
2. 做最小完整改动，不顺便重构无关代码。
3. 行为变化先补/改测试（或复现脚本），再实现。
4. 按改动范围运行上面的最小验证集；无法运行时明确说明原因，不要伪造结果。
5. 检查 `git diff`，确认没有改动 `node_modules/`、`release/`、临时 `.part` 或压测报告等无关文件。
6. 提交信息格式：`<type>: <一句话中文描述>`（小写 type，冒号后空格）。
   type 取值：`feat` / `fix` / `perf` / `refactor` / `docs` / `test` / `chore`。
   一次提交只做一件事；大功能拆成多个 commit。
7. **提交与推送由人类执行**：AI 只按上述格式给出建议的消息文本，不自行 `git commit` / `git push`。

## 不要做

- 不要移除 `node-datachannel` 的 `overrides`，不要删 `.npmrc` 的镜像键或把 `cache` 改回绝对路径。
- 不要引入 TypeScript、打包器或前端框架；保持无构建步骤与零额外运行依赖。
- 不要削弱原子写、`_saving` 互斥、`_run` 轮次校验、`_finish` 严格校验、`_uniquePath` 避让等已有保护。
- 不要在没有测试覆盖的情况下改动 HTTP 引擎的并发 / 限速 / 断点续传逻辑。
- 不要用 `innerHTML` 插入种子文件名等不可信内容，不要放宽 CSP。
- 不要引入 macOS 专属 API；平台分支只用 `process.platform` 与 `html[data-platform]` / `html[data-os]`。
- 不要把临时文件、日志、`release/` 产物或密钥提交进仓库。

## 已知注意事项

- 国内网络：GitHub 直连不稳定；npm / Electron 二进制用 npmmirror 镜像（见 `.npmrc` 与 README）。
- 应用未签名：macOS 分发需用户 `xattr -cr` 去隔离；Windows SmartScreen 会警告。
- 用户数据目录：mac `~/Library/Application Support/OmniDown/`、Windows `%APPDATA%\OmniDown\`、
  Linux `~/.config/OmniDown/`。
- 默认下载目录：系统「下载」目录下的 `OmniDown` 子目录（`app.getPath('downloads')`）。
- 内置 10 个公共 tracker（UDP / HTTP / WebSocket 混合）并启用 DHT；冷门资源速度取决于做种者。

## 本文件维护

保持本文件简短、可执行、项目特定。详细说明链接到 `README.md` 或 `.agents/skills/README.md`，不要重复粘贴。
若未来新增子模块需要独立规则，可添加子目录 `AGENTS.md`，但整个链路上的 AGENTS.md 总量应远低于
Codex 默认 32 KiB 预算。
