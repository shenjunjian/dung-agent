# duang_agent_app （duang-agent 桌面应用）

## 项目目标

意图编程工作台：扫描项目的模块树（AGENTS.md + duang.json），通过 Grill Me 多轮拷问钉死模块意图，再按意图 ReBuild 重建模块代码。AI 后端使用本机已安装并登录的智能体 CLI（codex-cli / opencode-cli），无需 API 密钥。

## 架构与框架

- Rust 2024 edition + gpui（gpui-pre 0.3.14）+ gpui-kit 0.11 组件库。
- tokio（客户端专用 runtime，见 `src/agent/runtime.rs` 的 SharedRuntime：Runtime::drop 必须在专用 std 线程执行，禁止在异步上下文 drop）。
- reqwest（no_proxy，仅回环 HTTP）+ base64 + futures-util：opencode 本地 HTTP/SSE。
- 模块结构（`src/`）：
  - `agent/`：多智能体后端抽象（逻辑模块）。`mod.rs` 定义 AgentKind / AgentEvent / AgentClient / SessionMode / RequestReply；`codex.rs` 为 `codex app-server` stdio JSON-RPC 客户端；`opencode/` 为私有 `opencode serve` HTTP+SSE 客户端（`mod.rs` 进程与 HTTP，`events.rs` v2 帧→AgentEvent 纯映射）；`runtime.rs` 共享 runtime。
  - `data/`：项目数据模型与持久化（model/store/scan/agents_md/recent/settings/local_skills）。store 读取 duang.json 时容忍 UTF-8 BOM（AI/PowerShell 写盘常见），写盘统一无 BOM。settings.rs 含所选智能体（AppSettings.agent）、两个 CLI 的版本探测与连接信息读取（脱敏）。local_skills.rs 解析并枚举 exe 旁 `skills/` 目录（应用本地技能，ADR-0006），供 codex extraRoots 挂载、opencode 提示词片段与设置页展示。
  - `grill/`：Grill Me 提示词模板（含命令 AI 自行落盘的步骤）与收敛标记解析。落盘由 AI 在可写会话中完成，应用侧只核实磁盘并同步模块树。
  - `rebuild/`：ReBuild 提示词组装与结果判定（REBUILD_DONE / REBUILD_FAILED）。
  - `ui/`：gpui 界面（workbench / overview / grill_drawer / rebuild_dialog / settings_dialog / theme 等）。grill_drawer 与 rebuild_dialog 只面向统一 AgentEvent 编程，按 settings.agent 拉起后端。
- `examples/`：联调探针（codex_probe.rs / opencode_probe.rs），验证与本机 CLI 的真实协议链路，随仓库维护。

## 交付产物与启动

- 交付：Windows 桌面可执行文件（gpui GUI）。**发布包 = exe + 同级 `skills/` 目录**（duang-develop 与 ui-ux-pro 全家桶，约 11MB，不编译进 exe）；仓库内 `skills/` 即发行资产源，开发时 `cargo run` 的 exe 在 target/debug 下，local_skills 向上回退祖先目录命中它。
- 开发：`cargo run`；测试：`cargo test`；探针：`cargo run --example codex_probe` / `cargo run --example opencode_probe`。

## 约束

| 项   | 要求 |
| ---- | ---- |
| lint | 无强制 lint；cargo check 必须零 error |
| 类型 | Rust 强类型 |
| 测试 | cargo test（内置 #[cfg(test)] 单测；协议映射/解析必须有纯函数单测） |
| 注释 | AI 输出中文注释，模块头注释说明协议依据与实测教训 |

## 架构决策记录（ADR）

```md
## ADR-0001

### 多智能体后端抽象（借鉴 wu/crates/agent_harness）

上下文：原先 grillMe / ReBuild 直连手写 codex JSONL 客户端，无法切换后端。
决策：引入 AgentKind + 统一 AgentEvent + AgentClient 枚举分发（最小契约：
start_session / start_turn / interrupt / respond / shutdown / run）。
UI 只面向 AgentEvent；后端协议差异封装在各自模块。新增后端 = 新增一个
客户端模块 + AgentKind 变体 + AgentClient 分发臂。

## ADR-0002

### opencode 走私有 serve 的 HTTP+SSE，不走 ACP

上下文：opencode 同时提供 `opencode acp`（stdio JSON-RPC）与 `opencode serve`
（HTTP v2 API + SSE）。wu 实测其 ACP 的 turn 结束信号不可靠（见 wu
opencode.rs 文件头注释），故弃用。
决策：拉起私有 `opencode serve --port <随机空闲端口> --hostname 127.0.0.1`，
随机密码经 OPENCODE_PASSWORD/OPENCODE_SERVER_PASSWORD 注入 + Basic Auth，
reqwest 必须 no_proxy（回环密码不得经系统代理）。/api/info 健康探测顺带
拿 CLI 版本；POST /api/session {location:{directory}} 建会话；
POST /api/session/{id}/prompt {text,files} 异步投递；GET /api/event
（Accept: text/event-stream）收 {type,data} 帧；interrupt / permission
reply {decision: once|reject}（≥2.0.4 用 decision 键）/ form DELETE 取消提问；
真实回答提问走 POST /api/session/{id}/form/{formId}/reply {answer:{key:value}}。
建会话后必须 POST /api/session/{id}/model {model:{providerID,id}} 显式指定模型：
API 新建 session 不继承 CLI/TUI 选中的模型（那只存在 state 的 model.json
recent 里），不设会落到服务端默认模型，实测报「This model is not available
in your country」而设置页显示的却是用户所选。模型取自 settings 的
config.model → recent 首项。
协议事实以本机 opencode v2.4.5 探针实测为准。

## ADR-0003

### 直连原生 exe，避开包管理器 shim 链

上下文：PATH 中的 codex/opencode 往往是 pnpm/npm shim（.cmd → node → 原生
exe）。GUI 无控制台环境下 shim 链的 stdio 转发会中途断开。
决策：spawn 前解析原生 exe——codex 从 codex.cmd 推导 vendor/<triple>/bin；
opencode 从 opencode.cmd 直接引用的 @opencode/cli/bin/opencode.exe 推导；
均支持环境变量覆盖（OPENCODE_EXECUTABLE）。Windows 子进程一律
CREATE_NO_WINDOW。

## ADR-0004

### 设置只读展示连接信息，不修改大模型配置

上下文：用户用 cc-switch（codex）或 opencode 自身配置管理模型与凭据。
决策：设置页只读展示 CLI 版本 / provider / model / baseURL / API Key 摘要
（首4尾4脱敏）；codex 读 ~/.codex/config.toml，opencode 读
~/.config/opencode/opencode.json + ~/.local/state/opencode/model.json
（recent 回退）。应用唯一持久化的选择是 AppSettings.agent（settings.json，
缺省 codex 兼容旧文件）。Skills 开关是 codex 特有概念，仅 codex 选中时显示。

## ADR-0005

### grill 会话可写，意图落盘由 AI 直接完成

上下文：原设计 grill 只读、由应用 persist.rs 落盘，收敛后才出现「写入」
按钮。但收敛判定依赖 AI 输出严格的 `MODULE_NAME:` 行前缀，实际模型常写成
Markdown 加粗/表格/换行，导致按钮永不出现——用户没有任何可用的落盘入口，
AI 于是自行写盘并撞上 read-only 被拒。该策略事实上从未工作过。
决策：grill 会话改为 workspace-write（cwd 仍是已打开的项目根），提示词直接
命令 AI 完成落盘五步：建文件夹（新建草稿）→ 写 AGENTS.md → 更新 duang.json
（保留其它模块）→ 仅意图文件 pathspec commit（绝不夹带代码、非 git 不 init）
→ 输出 MODULE_NAME/MODULE_ID 作为落盘完成信号（未真正写盘不得输出）。
应用侧 apply_result 退化为「核实磁盘 + 同步模块树 + 草稿转正」，绝不重写
文件，以免覆盖 AI 的实际产出；文件不存在则拒绝转正，避免空壳节点。
代价：失去应用侧「只提交意图文件」的强制保证，改由提示词约束 AI；
应用侧落盘链 persist.rs 随之删除（已无调用者）。

## ADR-0006

### 应用本地 skills：exe 旁 skills/ 目录，双后端接入

上下文：grillMe / ReBuild 依赖 duang-develop 与 ui-ux-pro-max 两个技能，
原状依赖用户环境已安装（~/.codex/skills 等），新机器上 app 无法开箱即用。
曾考虑编译期内嵌进 exe（include_dir + 解压），被否决：exe 膨胀约 11MB，
且 opencode 本就需要本地磁盘路径的 skill。
决策：发布包 = exe + 同级 `skills/` 目录（仓库 duang-agent-app/skills/ 为
发行资产源，含 duang-develop 与 ui-ux-pro 全家桶）。local_skills.rs 解析
目录（exe 旁优先，开发时向上回退祖先目录命中仓库内 skills/）并递归枚举
含 SKILL.md 的目录（ui-ux-pro 自身无 SKILL.md，其子目录各是一个 skill）。
双后端接入方式：
- codex：start_session 在 initialize 后、thread/start 前调
  `skills/extraRoots/set` 挂载 skills/ 单根（codex 根扫描递归
  MAX_SCAN_DEPTH=6，单根覆盖嵌套子技能；实测 codex-cli 0.172.0 探针
  skills/list 可发现 duang-develop 与 ui-ux-pro-max）。缺目录或旧版
  codex 无此方法时警告降级，会话照常继续。
- opencode：无 extraRoots 协议，grill/rebuild 首轮 prompt 附加
  local_skills::prompt_section 片段（名称 + SKILL.md 绝对路径 +
  相对路径基准说明），AI 按需读取遵循；codex 不重复附加。
同名策略：不去重、不写用户全局配置（用户确认默认不重名）；extraRoots
仅设置 app-server 进程内存态，不触碰 ~/.codex/config.toml。
设置页：本地 skill 带「本地」徽标、不可禁用（app 依赖其执行任务）；
skills/ 缺失只提示不报错。SkillInfo.local 字段 serde default 兼容旧数据。
```

## 术语表

```md
** 智能体（Agent） **:
本机已安装的智能体 CLI（codex-cli / opencode-cli），作为 AI 后端。
_Avoid_: 模型（模型是智能体背后的 LLM，二者不混用）

** Grill Me **:
多轮追问钉死模块意图的会话；会话可写，AI 自行落盘后输出 MODULE_NAME: / MODULE_ID: 作为落盘完成信号。

** ReBuild **:
按 AGENTS.md 意图重建模块代码；结果标记 REBUILD_DONE / REBUILD_FAILED:。
```

### 根模块相关源码

Cargo.toml / Cargo.lock / src/main.rs / src/lib.rs（模块声明）/ examples/。

## 其它

- grill 会话可写（codex workspace-write + on-request；opencode 由自身权限配置决定，权限请求经审批 UI），cwd = 已打开的项目根。**落盘由 AI 自己完成**：建模块文件夹 → 写 AGENTS.md → 更新 duang.json → 仅意图文件 commit（pathspec 限定，不夹带代码）。应用在收敛后只核实磁盘并同步模块树，不再重写文件。
- ReBuild 会话可写（codex workspace-write + on-request；opencode 由自身权限配置决定），审批在重建弹窗自动接受（用户已在确认弹窗授权）。
- 断线重连：grill 携带对话历史重放（generation 代号丢弃旧会话事件）；spawn 可阻塞（opencode 健康等待 ≤60s），必须放 background_spawn，不得阻塞 gpui 主线程。