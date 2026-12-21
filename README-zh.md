[English](README.md) | 简体中文

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.png">
  <img src="docs/assets/banner.png" alt="Furin，macOS 本地监听与唤醒守护进程" width="100%">
</picture>

# Furin 风铃

[![CI](https://github.com/yflu0/furin/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/yflu0/furin/actions/workflows/ci.yml) [![Release](https://img.shields.io/github/v/release/yflu0/furin)](https://github.com/yflu0/furin/releases/latest) [![License](https://img.shields.io/github/license/yflu0/furin)](https://github.com/yflu0/furin/blob/main/LICENSE)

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

**DMG 安装。** 将镜像和校验文件下载到同一目录，再运行以下命令。[v0.1.3 发布页](https://github.com/yflu0/furin/releases/tag/v0.1.3)

```sh
shasum -a 256 -c Furin-0.1.3-arm64.dmg.sha256
open Furin-0.1.3-arm64.dmg
```

如果安装的是 ad-hoc 签名构建，核对校验和后仍被 macOS 拦截，请前往「系统设置 → 隐私与安全性」，为 Furin 选择「仍要打开」。

把 `Furin.app` 拖入“应用程序”，推出镜像，首次双击 Furin 打开引导。设置中可切换语言与程序坞图标。关窗后可从菜单栏的风铃重新打开；退出菜单栏应用后，后台任务继续运行。在 Setup 页可将 CLI 链接到 `~/.local/bin`。可将第一行加入 shell 配置。

```sh
export PATH="/Applications/Furin.app/Contents/Resources/bin:$PATH"
furin --version
furin service install
furin doctor --json
```

**从源码构建。** 安装 Rust、Apple Command Line Tools 、Swift 6 工具链与 uv（用于生成镜像布局），在仓库根目录运行以下命令。

```sh
scripts/build-app.sh
scripts/build-dmg.sh
```

应用与镜像在 `dist/` 中。构建直接使用已提交的视觉素材；重新渲染需要本机 Chrome 和 Node.js 20 或以上版本。默认使用 ad-hoc 本地签名。发布者可通过 `CODESIGN_IDENTITY` 指定 Developer ID 身份，并在发布前完成公证。

卸载前可在**设置 → 卸载与清理**中清理。终端使用 `furin cleanup --dry-run` 预览同一份清单，使用 `furin cleanup --yes` 执行。添加 `--json` 可查看逐项结果，退出码 3 表示有项目失败。完成后退出 Furin，将应用拖入废纸篓。如已安装 Chrome 扩展，可在浏览器中移除。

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

## 等待与唤醒：结果会出现在哪里？

预计几分钟到 10 分钟内完成时，优先用 `furin wait`。等待时由本机采样，消耗 0 个模型 Token。结果直接返回发起调用的对话。所有终端、Agent 和桌面 GUI 的窗口都可以保持打开。

长任务用 `furin watch --wake auto`。保存返回的任务 ID 后结束本轮。提交时确定活窗口和可恢复的底层会话；MCP 对应 `"wake":[{"kind":"auto"}]`。

| 发起监听的位置 | 命中后的行为 |
| --- | --- |
| Orca Chat、Paseo、tmux、WezTerm、Kitty、iTerm2 | 优先使用 `orca:`、`paseo:`、`tmux:`、`wezterm:`、`kitty:`、`iterm2:` 把事件交回原聊天、窗格或会话。Agent 可保持打开。活目标投递失败时，自动恢复登记时识别的底层会话，续跑成功后发送 macOS 通知。没有可恢复目标时仅通知。 |
| Rex、macOS 终端等普通终端 | 已识别的 Pi、Codex、Claude Code 或 OpenCode 会话可在后台继续工作、写入文件。已打开的交互终端不会自动刷新。长等可以退出交互界面，想在原地看到事件时可在 tmux 中启动 Agent。 |
| 独立桌面版 Antigravity、Cursor、T3 Code | 这些聊天界面没有可供 Furin 写入消息的公开接口。短等用 `wait`；长等用 `watch --wake notify`，收到通知后回到应用。 |

自动优先级为 Orca → Paseo → tmux → WezTerm → Kitty → iTerm2 → 独立 Agent 会话 → 通知。Kitty 需要启用远程控制并提供本机 `KITTY_LISTEN_ON`，iTerm2 需要允许定向 Apple Events。终端 CLI 必须可供后台服务执行。请把目标窗格留给对应 Agent，并让会话处于可输入状态。登录弹窗或其他前台程序也可能接收输入。如果窗格仍在但已回到 shell，投递的文本不会执行任务。发送成功表示目标接受输入，不能证明模型已处理。自动降级适用于 `auto`；显式目标维持单目标投递。

Pi 优先读取运行时给出的 `PI_SESSION_FILE`；独立终端缺少它时可使用当前项目 30 分钟内最近的有效会话。多个 Pi 会话共用一个目录时，可用 `pi:<会话文件>` 精确指定。MCP 服务需继承发起方环境。通知的可见性受系统授权和专注模式控制。

## MCP 与 Agent Skill

`furin mcp` 通过标准输入输出提供 MCP 服务。`furin mcp install` 输出 JSON 配置片段。以下命令预览并合并 Codex 配置，然后安装内嵌 Skill。

```sh
furin mcp install --target codex --dry-run
furin mcp install --target codex
furin skill install --target agents
```

Setup 按 Claude Code、Codex、Antigravity、Pi、Oh My Pi、OpenCode、Cursor（Grok Build）和通用 Agent Skills 目录分行，可单独接入或断开各自支持的 Skill 与 MCP。命令行使用 `furin skill status --json` 和 `furin mcp status --json` 查询；例如 `furin mcp uninstall --target codex` 会移除匹配的 Furin 配置项。空白 JSON 配置可直接接入。OpenCode 的 JSONC 配置含注释或尾随逗号时，可以复制片段手动合并。Pi 通过 Skill 和 CLI 工作。「其他 Agent」可安装共享 Skill，也可复制标准 MCP 配置。

`furin_probe` 接受如 `{"probe":{"kind":"fs","path":"/tmp/build-result.json"}}` 的参数。`furin_wait` 最长同步等待 10 分钟，`furin_watch` 可注册最长 24 小时的任务。使用 `furin_list`、`furin_status`、`furin_logs`、`furin_cancel` 管理任务；使用 `furin_windows`、`furin_locate`、`furin_tabs` 发现目标，`furin_doctor` 检查服务。

装好 Skill 和后台服务后，可直接告诉 Agent：“等打包结束、build-ready.json 出现后，读出 version 写进 accepted.txt；先登记，完成时再继续。” 这条请求无需提及工具名称或 Pi 会话参数。

## Chrome 与 Mac 窗口

1. 运行 `furin extension install`。在 `chrome://extensions` 打开开发者模式，选择“加载已解压的扩展程序”，加载返回的 `extension_dir`。
2. 复制扩展 ID，运行 `furin extension install --extension-id "$EXTENSION_ID"`。在目标标签页点击 Furin 工具栏图标授权。
3. 运行 `furin probe browser --list-tabs --json`，再用 `furin probe browser --target-id "$TAB_ID" --selector '#status' --json` 读取状态。独立调试配置可用 `--cdp auto` 或回环端点。

`furin service install` 会独立加载 Swift 感知服务。在“系统设置 → 隐私与安全性”中为最终安装位置的应用授予“屏幕与系统音频录制”（视觉）或“辅助功能”（AX）权限，再用 `furin doctor` 检查。用 `furin windows --json` 发现窗口，用 `furin locate --window "$WINDOW_ID" --text "Status"` 定位锚点。锁屏或窗口最小化时视觉任务挂起，截止时间继续计算。

覆盖升级本地 ad-hoc 签名应用后，如果录屏开关已开但状态仍未授权，在「系统设置 → 隐私与安全性 → 屏幕与系统录音」点 − 移除旧条目，再点 + 添加当前安装副本，回到 Furin 点「刷新」。macOS 会缓存运行中进程的授权结果。刷新会按需重启感知服务并重读权限，守护进程继续监听。

## 安全边界、平台与规划

守护进程通过权限为 0600 的 Unix 套接字校验对端用户。SQLite WAL 保存任务状态、指纹及投递记录。私有任务配置单独加密，密钥位于同一私有状态目录；备份 `~/.furin` 时也需保护其访问权限。只配置可信的只读命令或接口。显式选择的 Webhook 或唤醒适配器可以向外部传递数据。

唤醒提示将网页、窗口、OCR 和命令输出包裹在 `<<<FURIN_DATA … FURIN_DATA>>>` 中。MCP 将观测放在 `structuredContent.data` 下并标记 `untrusted: true`。接收端应以创建任务时指定的条件和目标决定后续操作。

截图与网页在本机采样，Vision OCR 在本机执行。浏览器抓取命中时仅可向唤醒目标透传有界的产物文件名；待投递值加密保存，全部投递确认后清除。显式 webhook 和恢复后的 Agent 可能按配置向外发送数据。[MIT 许可证](LICENSE)

Safari、Firefox BiDi 及 Linux 核心属于后续设计目标。公开分发前还需完成公证和 macOS 14 上的安装升级验证。[设计文档](docs/design.md) · [贡献指南](CONTRIBUTING.md) · [版本记录](CHANGELOG.md)
