<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.png">
  <img src="docs/assets/banner.png" alt="Furin，macOS 本地监听与唤醒守护进程" width="100%">
</picture>

# Furin 风铃

[English](README.md) · [Agent Skill](skills/furin/SKILL.md) · [MIT 许可证](LICENSE)

构建结束时，启动构建的 Agent 可能早已退出。Furin 可以接手对状态文件、后台 Chrome 标签页或 Mac 窗口的轮询，在指定条件成立或截止时间到达时唤醒原会话。采样在本机运行，等待期间无需调用模型。注册长期任务后，客户端可以断开连接。

## 选择探针

| 层级 | 适用信号 | 条件示例 |
| --- | --- | --- |
| Tier 1 · HTTP、命令、文件、进程 | API、退出码、产物文件或进程直接暴露状态时优先使用。 | `json($.ready) == true`、`exit == 0`、`exists()` |
| Tier 2 · Chrome | 状态位于已登录网页。通过 MV3 扩展或回环 CDP 读取后台标签页的 DOM 或同源 JSON。 | `text contains "Complete"` |
| Tier 3 · AX、视觉 | 状态位于原生窗口。先读辅助功能属性，需要 OCR 时通过锚点裁剪并连续确认。 | `text contains "Build Succeeded" && stable(2s)` |

![Furin 架构：分层探针、本地守护进程、Swift 感知服务和唤醒目标](docs/assets/architecture.png)

## 安装

V0.1 支持 **Apple Silicon 和 macOS Sonoma 14 及以上版本**。浏览器探针支持 Chrome/Chromium；文件和命令探针无需安装浏览器扩展或获取录屏权限。

**DMG 安装。** 将镜像和校验文件放在同一目录，执行以下命令。

```sh
shasum -a 256 -c Furin-0.1.0-arm64.dmg.sha256
open Furin-0.1.0-arm64.dmg
```

把 `Furin.app` 拖入“应用程序”，推出镜像，首次双击 Furin 打开引导。设置中可切换语言与程序坞图标。关窗后可从菜单栏的风铃重新打开；退出菜单栏应用后，后台任务继续运行。在 Setup 页可将 CLI 链接到 `~/.local/bin`。可将第一行加入 shell 配置。

```sh
export PATH="/Applications/Furin.app/Contents/Resources/bin:$PATH"
furin --version
furin service install
furin doctor --json
```

**Homebrew 安装。** 发布者上传对应 DMG 并发布 tap 后，将 `FURIN_TAP` 设为该 tap 的名称，执行 `brew install --cask "${FURIN_TAP:?}/furin"`。Cask 安装应用并将 CLI 链接到 PATH。仓库中的模板保留了仓库所有者占位符，校验值对应本次实测镜像。[Cask 模板](packaging/homebrew/Casks/furin.rb)

**从源码构建。** 安装 Rust、Apple Command Line Tools 、Swift 6 工具链与 uv（用于生成镜像布局），在仓库根目录运行以下命令。

```sh
scripts/build-app.sh
scripts/build-dmg.sh
```

应用与镜像在 `dist/` 中。构建直接使用已提交的视觉素材；重新渲染需要本机 Chrome 和 Node.js 20 或以上版本。默认使用 ad-hoc 本地签名。发布者可通过 `CODESIGN_IDENTITY` 指定 Developer ID 身份，并在发布前完成公证。[构建与验收记录](docs/phase7-verification.md)

## CLI 快速上手

在仓库内执行单次采样，或等待一个文件出现。

```sh
furin probe fs Cargo.toml --json
furin wait fs Cargo.toml --until 'exists()' --timeout 5s --json
```

需要释放 Agent 会话时，注册长期任务并保存返回的 ID。以下命令在构建产物出现时唤醒当前 Codex 线程。

```sh
furin watch fs build/result.json --until 'exists()' --every 5s --timeout 2h \
  --wake auto --cwd "$PWD"
```

用 `furin get ID` 查询、`furin logs ID` 查看历史、`furin cancel ID` 取消。同步等待的退出码为 0（命中）、2（超时）、3（错误）。异步唤醒支持 Claude Code、Codex、OpenCode、Pi、tmux、Webhook、Shell 和 macOS 通知。接收端使用 `event_id` 去重。[操作示例](skills/furin/SKILL.md)

在 Agent 会话中可用 `--wake auto`，MCP 对应 `"wake":[{"kind":"auto"}]`。提交时依次检查 Orca 会话、Paseo Agent、tmux 窗格、独立 Codex 线程、Claude Code 会话，再读取 Pi 提供的 `PI_SESSION_FILE`。没有明确的 Pi 会话路径时，查找当前项目最近 30 分钟内最新的 Pi 会话。同一目录同时打开多个 Pi 会话时，请用 `--wake pi:<session-file>` 指定目标。可显式指定 `orca:<session-id>` 或 `paseo:<agent-id>`；Orca 支持 `ORCA_CLI_COMMAND` 和非 local 的 `ORCA_ENVIRONMENT`。在 Herdr 中可指定已知窗格或通过 `shell:` 调用外层 CLI。T3 Code 等无外部唤醒接口的桌面 IDE 可用短时 `wait`，长时监听配 `notify`、`webhook:` 或 `shell:`。后台直接恢复裸 CLI 会与外层界面争用会话。

## MCP 与 Agent Skill

`furin mcp` 通过标准输入输出提供 MCP 服务。`furin mcp install` 输出 JSON 配置片段。以下命令预览并合并 Codex 配置，然后安装内嵌 Skill。

```sh
furin mcp install --target codex --dry-run
furin mcp install --target codex
furin skill install --target agents
```

Setup 按 Claude Code、Codex、Antigravity、Pi、Oh My Pi、OpenCode、Cursor（Grok Build）和通用 Agent Skills 目录分行，可单独接入或断开各自支持的 Skill 与 MCP。命令行使用 `furin skill status --json` 和 `furin mcp status --json` 查询；例如 `furin mcp uninstall --target codex` 会移除匹配的 Furin 配置项。OpenCode 使用 JSONC 配置时可复制片段手动编辑。

`furin_probe` 接受如 `{"probe":{"kind":"fs","path":"/tmp/build-result.json"}}` 的参数。`furin_wait` 最长同步等待 10 分钟，`furin_watch` 可注册最长 24 小时的任务。使用 `furin_list`、`furin_status`、`furin_logs`、`furin_cancel` 管理任务；使用 `furin_windows`、`furin_locate`、`furin_tabs` 发现目标，`furin_doctor` 检查服务。

## Chrome 与 Mac 窗口

1. 运行 `furin extension install`。在 `chrome://extensions` 打开开发者模式，选择“加载已解压的扩展程序”，加载返回的 `extension_dir`。
2. 复制扩展 ID，运行 `furin extension install --extension-id "$EXTENSION_ID"`。在目标标签页点击 Furin 工具栏图标授权。
3. 运行 `furin probe browser --list-tabs --json`，再用 `furin probe browser --target-id "$TAB_ID" --selector '#status' --json` 读取状态。独立调试配置可用 `--cdp auto` 或回环端点。

`furin service install` 会独立加载 Swift 感知服务。在“系统设置 → 隐私与安全性”中为最终安装位置的应用授予“屏幕与系统音频录制”（视觉）或“辅助功能”（AX）权限，再用 `furin doctor` 检查。用 `furin windows --json` 发现窗口，用 `furin locate --window "$WINDOW_ID" --text "Status"` 定位锚点。锁屏或窗口最小化时视觉任务挂起，截止时间继续计算。

## 安全边界、平台与规划

守护进程通过权限为 0600 的 Unix 套接字校验对端用户。SQLite WAL 保存任务状态、指纹及投递记录。私有任务配置单独加密，密钥位于同一私有状态目录；备份 `~/.furin` 时也需保护其访问权限。只配置可信的只读命令或接口。显式选择的 Webhook 或唤醒适配器可以向外部传递数据。

唤醒提示将网页、窗口、OCR 和命令输出包裹在 `<<<FURIN_DATA … FURIN_DATA>>>` 中。MCP 将观测放在 `structuredContent.data` 下并标记 `untrusted: true`。接收端应以创建任务时指定的条件和目标决定后续操作。

Safari、Firefox BiDi 及 Linux 核心属于后续设计目标。公开分发前还需完成公证、tap 发布和 macOS 14 上的安装升级验证。[设计文档](docs/design.md) · [贡献指南](CONTRIBUTING.md) · [版本记录](CHANGELOG.md)
