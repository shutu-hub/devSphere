# Design

## Context

桌面 renderer 是 React 单 SPA，Electron Main 持有同频登录态和可信网络出口。Collaboration 拥有房间/消息/当前权限，现有受权按序号读取将与本变更的最小读取工具共用策略。Agent 运行属于开放平台方向的独立能力。同频当前无需托管用户模型费用或经服务端复制 Agent 会话。

## Goals / Non-Goals

- 提供真实 Windows Agent 对话、独立会话和工具反馈，使用用户自带 API Key，在用户主动授权并确认出站范围后读取私聊、群聊选中消息。
- 优先复用已有 Rust agent，验证长期可维护的宿主边界、上下文压缩、会话恢复、工具限制与模型费用边界。
- 首期限定本机、同频登录账号、用户发起回合与只读工具。远程多租户 Agent 服务、后台自治、任意插件、Shell、文件、向群发消息和跨设备同步另行设计。

## Decisions

### 运行时源码对照

| 候选 | 源码、许可与取舍 |
| --- | --- |
| Goose | Rust，Apache-2.0。官方提供 ACP 子进程接入、授权事件、增量输出、已保存会话和多供应商。适合作为优先原型。上游同时提供 oi-kit 可嵌入运行时、压缩、工具审批操作和外部存储边界，当前为 alpha，具体版本须经过证据冻结再做产品依赖。[固定源码](https://github.com/aaif-goose/goose/tree/d7dcf763dfddd8e2fe123320fcee593c555406e6) [ACP 会话契约](https://agentclientprotocol.com/protocol/session-setup) |
| Codex App Server | Rust，Apache-2.0。官方 JSONL stdio、`thread/resume`、`turn/interrupt`、工具进度和 API Key 登录可供原型验证。`dynamicTools` 是实验接口，优先尝试受控 MCP；默认编码工作区及工具权限要验证是否可约束。本项目可采用 App Server，ChatGPT 云端产品与本地开源运行时有各自的授权和计费边界。[固定源码](https://github.com/openai/codex/tree/c52c62b6ba14fa7ff487096c9dab5fe525b551d2) [App Server](https://developers.openai.com/codex/app-server) [认证](https://developers.openai.com/codex/auth) |
| DeepSeek Harness（dsh） | TypeScript/Node、MIT、Cordis 插件体系。其 `SessionEvent` 追加日志、按回合工具注册与主机/桌面接口值得参考。官方仍标 Developer Preview 并明确有破坏性变更；全量移植会携带插件生命周期、启动器和包配置。只保留行为和边界参考。[固定架构源码](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/docs/architecture.md) |
| Google ADK Go | Apache-2.0，可读到公开 `Runner`、`session.Service` 和 `Toolset`，会话、运行和工具分界清晰。作为 Go 源码级参考；Go 库之外仍需构建 Syncwave 私有协议、会话落盘和客户端审批。若迁移一部分，先固定行为测试和许可证，保持可观察调用契约与持久/恢复语义。[固定源码](https://github.com/google/adk-go/tree/4e860f2787b95c3d09311819e1a93fb1c436433c) |
| Charmbracelet Crush | Go，支持持久会话、上下文和 MCP，目标为终端编码。当前 FSL-1.1-MIT 含竞争性用途限制及转换日期，只作对照，许可证覆盖待专项复核。[固定源码与许可](https://github.com/charmbracelet/crush/tree/c45f02c6df73f8410dce09d4e481feb6f9654431) |

已先验证 Goose ACP，再验证 Codex App Server。Goose 实际创建本地会话库，上游恢复代码会重放已持久化的工具项。Codex Windows 在独立配置目录以 `ephemeral: true` 返回无持久路径的线程，所以下一轮真实模型优先验证 Codex 的隐私边界，Goose 保留为多供应商参考。正式接入仍需验证源片段与工具输出没有落到会话日志，并证明其它工具封闭。[Windows 实测和上游源码](../../../docs/engineering/evidence/desktop-agent-workbench/20261219-runtime-review/REPORT.md)

源代码对照阶段只把固定 upstream checkout 放在忽略的 `research/repos/`；产品引入固定二进制/依赖、许可证清单和 SBOM，保留可更新路径。运行验证包括 API Key、可取消的实际流、重启后续聊、工具白名单、缺省工作区隔离、超限/退出及外部调用失败。单轮真实 LLM 字面答案不作为移植等价判定，使用事件、参数、授权、终态、持久和续聊断言。

### 桌面工作区

```text
+---------------------------------------------------------------+
| 导航 | Agent 会话              | 当前会话          模型 菜单 |
|      | 新建对话                |                             |
| 消息 | 最近会话列表            | 用户提问                    |
| 通讯录                        | 读取选中的聊天记录          |
| 朋友圈                        | Agent 回复 + [来源 1]      |
| Agent |                       |                             |
| 设置  |                       | [添加聊天内容] 输入   发送 |
+---------------------------------------------------------------+
```

首次显示真实空会话。未配置模型时由「配置模型」打开 shadcn Dialog。聊天消息逐条选择后可加入 Agent，发出前显示来源、条数和供应商，以及关键的可撤回范围。添加时用 Collaboration 按序号读取核对持久消息的身份、可见性及文字内容。待落库或内容失效时在选择界面反馈，用户可重试或改选。运行中的来源授权仍在真实工具读取时复验。引用点击回当前有权限的聊天消息位置。工具按需展开，默认仅摘要及真实结果；窄窗由 Sheet 承载会话列表和来源，焦点恢复到打开位置，文本、代码或长 URL 不撑出窗口。沿用 Message、Button、Input、Sheet 和 Dialog 源码及主题。流式渲染节流，只自动滚动跟随在底部的用户。

### 进程、状态和权限

```text
React Agent workspace
       | narrow IPC, no provider or IM token access
Electron Main (identity, key storage, SQLite history, selected-source grant)
       | private stdio                        | authenticated IM read
       v                                      v
Isolated Agent runtime ---> Model provider    Collaboration ---> PostgreSQL
       |                                      ^
       +---- allowlisted source tool ---------+ (broker in Main)
```

- Main 在受控设置表面接收不回显的 Key，Windows OS 凭据加密存储按同频账号和供应商隔离。renderer 只收到配置状态，子进程只得到被准用供应商的凭据和受控运行参数。退出/切号关闭运行、撤销当前授权、停止工具、清理进程资源。不把模型凭据写入日志或 IM；无公开 localhost 端口。就绪后拒绝未知 IPC、任意路径/命令/URL。固定供应商 HTTPS 端点，常规业务无须申请 Electron CSP 出网。
- Electron Main 以账户目录下的 `conversations.sqlite3` 持有会话及已完成的普通问答。使用随 Electron 打包的 `node:sqlite`。列表使用按更新时间和 ID 排序的有界游标，历史使用按本地回合序号的有界游标。普通运行在模型调用之前记录 `run_id` 与请求指纹，成功时以单事务提交问答并更新会话。失败、取消或进程退出时保留幂等记录，部分回答仅在当前界面显示。重复请求不计费重发，用户可用新请求键重试。每会话同时最多一轮，单桌面最多三轮；取消后忽略迟到输出。删除在同一事务删除会话和其问答及请求记录。SQLite 句柄随账号作用域释放，renderer 仅持有读缓存和草稿。
- 两种回合都新建 `ephemeral: true` 的独立临时线程，检查上游返回无持久路径，启用 `isolatedDynamicTools: true`、`environments: []`、明确的系统和开发指令及 `thread_unload_delay_secs: 0`。普通回合的模型工具列表为空，来源回合仅声明 `read_selected_messages`。两者以用户与助手原角色注入本机最近最多八个已完成普通回合，64 KiB 上限内从最近的完整问答开始取。来源请求、工具结果、回复、推理和压缩不写入 SQLite。关闭、断开或切号后丢弃临时线程；重新读取需要新授权。
- 2026-12-21 冻结会话存储与运行时分离。较早预览包的 Codex 文件保留原处供对照，本候选只从 SQLite 恢复正式会话，历史预览产物不导入。DPAPI 配置沿用当前账号文件。使用合成标记扫描普通库、运行时文件与日志，并实际重启核对恢复。
- 工具仅 `read_selected_messages`。用户明确同意范围后，Main 维护与账号、设备会话、当前运行、单房间和最多 20 个实际消息序号绑定的一次性短期凭据，60 秒失效。运行时只拿工具句柄；参数无法扩大范围。Main 使用自己的当前登录会话访问 Collaboration 的最小读取面，服务端强制校验成员/会话版本与 `join_seq`、清除/撤回/删除边界。工具响应返还标记为不可信的短文本和不可伪造引用编号；首期限制 16 KiB 响应、只读文本、拒绝附件字节和任意全量历史。点引用重新鉴权。
- 等待工具/模型期间切号、失权、取数失败或授予过期必须停止相关工具/请求，发往供应商前重新验证当前授权。用户预览的是待传给模型的范围，提交后的供应商数据受供应商政策约束，界面不承诺撤回出站历史。引用跳转仍重新检查权限；若上游总会持久化工具原文且不可控，该 runtime 不能在正式路径通过隔离验收。
- 可观测记录运行状态、错误、工具名称/允许拒绝、结果大小、耗时、取消资源；不记录消息、提示词、凭据或私有 URL。单一模型错误不会占用 IM 队列、连接池或推送资源。Agent 程序、凭据和工具异常只影响其工作区。
- 桌面 Main 将回合状态与来源工具权限判定写入当前 Windows 应用配置目录下的 `agent-audit.jsonl`。每条只有时间、已枚举的状态或工具及决定、结果字节数和耗时。文件达到 256 KiB 时从最新写入批次继续，主进程待写队列最多 64 条。文件写入失败由本机诊断提示，工具授权与回合终态沿用原规则。
- Windows 包通过 `node scripts/stage-agent-runtime.mjs <固定版 Codex EXE> <win-unpacked> <上游 LICENSE>` 安装固定运行时到 `resources/agent-runtime`。App 启动 Agent 子进程前核验该文件的 SHA-256，未装或损坏时界面显示不可用。模型配置保留 Windows DPAPI 加密的账户文件；子进程仅在当前账户下运行，工具调用走私有 JSONL。调试运行时路径只从开发进程配置读取。真实模型、代码/文件工具禁止和外发权限仍以验收结果为准。
- Windows 打包验收中观察到上游默认 Responses WebSocket 持续握手超时。为已选 Codex 运行时固定 HTTPS Responses 流式传输，关闭请求及断流自动重试，以避免未知结果后重复发起计费请求。用户停止、超时和输出上限使用同一中断入口，并立即撤销来源授权。运行时未在中断期限内通知终态时关闭当前账户的子进程，同进程的其他回合以失败结束，普通问答从 SQLite 恢复。来源回合的请求去重仅保留在当前登录的有界内存。
- 供应商只有推理项且无正文时，桌面显示回合失败。供应商在完成项提供正文时可显示真实最终文本；停止与流式验收只计实际增量事件。

## Risks / Trade-offs

本地设备丢失时会话不可从同频服务恢复。后续若需要多端同步，应明确迁移 Agent 会话 owner、地区、保留期限、加密/授权与权限撤销模型。模型上下文窗口、压缩和 token 预算按实际候选代理/模型验证。验收要求落在 [acceptance.md](acceptance.md)，运行时缺真实供应商凭据、包或安全隔离时按项记录。
