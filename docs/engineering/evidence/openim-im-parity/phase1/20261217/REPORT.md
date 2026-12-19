# openim-im-parity Phase 1：WS v5 协议契约冻结

日期：2026-12-17（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 2.1。状态：**任务 2.1 完成（契约冻结）**；v5 Gateway、Web/Electron 接入和真实链路验收尚未完成。

## 1. 交付物

- [Syncwave WS v5 协议契约](../../../../openim-ws-v5-protocol-contract.md)：v5 帧目录、字段/限制/选项、错误与关闭语义、版本协商、能力边界和后续任务分工。
- [协议测试向量](../../../../../../syncwave-rust/tests/fixture/ws_v5_contract.json)：12 条握手用例、29 条 v5 帧样例、4 条 v4 拒绝帧、18 个声明帧类型、44 条能力矩阵（8 个 spec 的全部 Requirement）和 65 个矩阵→向量引用。
- [向量覆盖测试（Node）](../../../../../../syncwave-rust/tests/fixture/ws_v5_contract.test.mjs)：直接读取真实 OpenSpec spec 文件的 `### Requirement:` 标题，逐条核对能力矩阵无缺失/重复/多出，并核对帧类型、向量引用和 v4/v5 拒绝分类。
- [v5 协议门禁实现与契约测试（Rust）](../../../../../../syncwave-rust/services/realtime/src/protocol_v5.rs)：`syncwave.ws.v5` 精确子协议协商、`version=5` envelope 校验、帧上限与内容上限常量，以及加载向量文件的实际单元测试；在 [lib.rs](../../../../../../syncwave-rust/services/realtime/src/lib.rs) 暴露为 `protocol_v5` 模块。
- 日志目录 [logs](logs/)：上述测试与格式检查的原始输出。

## 2. 冻结的协议要点

- **BREAKING v5**：单一 `Sec-WebSocket-Protocol: syncwave.ws.v5`；v4/v3/v2/v1、缺失、重复、列表、大小写/空格变体和未知值全部拒绝。v4 握手在 ticket 校验/消费/lease 之前返回 HTTP 400 `unsupported_protocol`；v4 帧在 v5 连接上关闭 1008；不提供 v4 回退。该握手 HTTP 行为的 Gateway 实现和真实升级测试属于任务 2.2，本报告不声称已完成。
- **载荷**：唯一 JSON 文本帧；原始文本帧上限 524,288 字节，消息 `content` 上限 65,536 字节；Snowflake ID 仍为十进制字符串，协议非实体 ID 仍为 1..64 字节 OpaqueId。字段数量/字符串/内容长度超限按语义错误返回；原始帧超限关闭 1009。
- **帧目录**：客户端 5 种（`ping`、`message.send`、`message.read`、`presence.subscriptions`、`presence.background`），服务端 13 种（`connection.ready`、`pong`、`error`、`message.accepted`、`message.created`、`message.updated`、`message.ephemeral`、`read.updated`、`stream.chunk`、`stream.completed`、`presence.snapshot`、`presence.updated`、`presence.background.updated`）。
- **消息 metadata**：`message.send` 支持客户端 metadata（`is_online_only`、`not_offline_push`、`at_user_id_list`、`at_all`、`attached_info`、`ex`、`offline_push_info`、`client_format_version`）；服务端事件 metadata 固定包含 `sender_platform`、11 个有效 OpenIM Options 布尔键、规范化 mentions/扩展/推送信息与格式版本。客户端不能提交有效 `options`、`sender_platform` 或服务端标识。选项的真实计算/允许集合和消息处置矩阵由任务 3.2 冻结，本契约冻结字段名/类型及安全边界。
- **ephemeral/推送/已读**：`message.accepted` 仍无 `room_seq`；`message.created` 不带 `change_cursor`；无序号/仅在线/Typing 使用 `message.ephemeral`，不带 `room_seq`/`message_version`/`change_cursor`。`message.updated` 只承载撤回；`message.read`/`read.updated` 仍只回复发起连接，跨设备通过 `/v1/sync` v5 收敛。普通删除/清除/隐藏/保留不变更不新增房间级 WS 广播帧，走 HTTP 与 `/v1/sync` v5。
- **流式**：创建走普通 `message.send` + `content_type=stream`；HTTP 追加/读取/结束状态端点由任务 8.1/8.12 冻结。WS 只推送 `stream.chunk`（瞬时在线增量，end 仅表示发送方结束）和 `stream.completed`（仅在终态已可靠写入 PostgreSQL 后发送，携带终态 `content`、`message_version`、`change_cursor`、metadata 和时间）。不应把 `stream.chunk.end` 当作最终持久化确认。
- **在线状态**：`presence.subscriptions` 在同一连接上合并订阅/取消/纯读取，响应 `presence.snapshot` 返回当前连接完整订阅集合及按平台聚合的当前在线状态；变化通过 `presence.updated` 推送。平台状态来自真实连接租约，不暴露设备/session/token/connection 标识；连接断开清理订阅，重连必须重新读取。`presence.background` 仅上报当前连接前后台状态，由 Notifications/Push 决策使用，不改变对他人公开的在线状态。在线查询 HTTP 入口和权限由任务 4.7 提供。
- **错误**：`error` 帧沿用 v4 形状，带稳定 code、`retryable`、命令错误回显 `request_id`；错误码表包含消息主链现有码及 `invalid_option`、`invalid_mention`、presence 相关码。协议/形状错误与语义错误分离；错误码可以追加，但不能改变帧/字段/重试语义。
- **测试向量与规格**：每个测试向量携带帧/方向/期望结果；能力矩阵的 `requirement` 与真实 spec 标题逐字一致，`ws` 条目必须有向量；Node 测试验证 8 个 spec 的 44 条 Requirement 全部且仅出现一次，无引用不存在的向量。

## 3. 执行与结果

运行环境：Windows Node 直接执行 Node 测试；Rust 在 WSL `Ubuntu-22.04` 使用固定镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`、项目 named cargo/target volume 和 `--env-file .env`（未输出秘密值）。

| 检查 | 结果 | 原始日志 |
|---|---|---|
| `node --test syncwave-rust/tests/fixture/ws_v5_contract.test.mjs` | 3/3 通过，退出码 0；覆盖 44 条 spec Requirement、65 个矩阵引用、18 个帧类型和 v4/v5 拒绝分类 | [node-contract-tests.log](logs/node-contract-tests.log) |
| `cargo test -p syncwave-realtime --lib protocol_v5 --locked` | 4/4 通过，64 个其他 lib 测试被过滤；退出码 0 | [cargo-protocol-v5-tests.log](logs/cargo-protocol-v5-tests.log) |
| `cargo test -p syncwave-realtime --lib --locked` | 68/68 通过，0 失败；退出码 0 | [cargo-realtime-lib-tests.log](logs/cargo-realtime-lib-tests.log) |
| `cargo clippy -p syncwave-realtime --all-targets --locked -- -D warnings` | 通过，无 warning；退出码 0 | [cargo-clippy-realtime.log](logs/cargo-clippy-realtime.log) |
| `rustfmt --edition 2021 --check services/realtime/src/protocol_v5.rs services/realtime/src/lib.rs` | 通过，退出码 0 | [rustfmt-changed-files.log](logs/rustfmt-changed-files.log) |
| `cargo fmt --all -- --check`（全 workspace） | 失败：57 个差异位置，**均不涉及 `protocol_v5`**；属于工作树既有消息主链/协作等未格式化文件，本次未修改它们，也未用格式化动作改变无关文件 | [cargo-fmt-workspace-check.log](logs/cargo-fmt-workspace-check.log) |
| `openspec validate openim-im-parity --strict` | `Change 'openim-im-parity' is valid`，退出码 0；任务进度 8/126，剩余 118，state=ready | [openspec-validate.log](logs/openspec-validate.log) |
| 文档相对链接检查 | 9 个文档的 Markdown 相对链接全部存在（最终数量见日志） | [links-check.log](logs/links-check.log) |

v4 拒绝覆盖：Rust 契约测试实际调用 v5 协议门禁，对向量中的精确 v5 握手、`H-V4` 握手拒绝以及 `L-V4-PING`/`L-V4-SEND`/`L-V4-READ`/`L-V4-CREATED` 帧版本拒绝断言；Node 测试确认对应向量和帧版本分类存在。Gateway 的 HTTP 400、不消费 ticket、真实 WS 关闭和 v4 混合投递拒绝由任务 2.2 的真实 Gateway 协议测试完成。

- 本报告不将契约单测写成已生效的 Gateway 协议；工作树产物哈希见 [artifact-sha256.txt](logs/artifact-sha256.txt)。

## 4. 未完成/未验证边界

- **未接入 Gateway**：当前运行 Gateway 仍为 v4（`gateway.rs` 尚未切到 `protocol_v5`）；v5 握手、101 回显、ticket 兼容、心跳/断开、presence 订阅表与 Node delivery 的 v5 化均为任务 2.2/2.3/2.6 范围。本次交付的 Rust 门禁原语不构成 v5 客户端可连接的声明。
- **未实现完整帧解析**：29 条 v5 帧向量和 44 条能力矩阵是字段契约/测试基线；逐帧 schema 解析、错误映射、dispatch 与真实 Gateway/Web/Electron 测试尚未实现。
- **同步 v5 不在本契约**：`/v1/sync` v5 token/组合游标/权威集合页段属于任务 2.4/2.5；v4 同步 token reset 机制也由 2.4 实现。
- **未运行真实依赖测试**：本任务没有修改数据库、Redis、NATS、MinIO 或运行服务，没有声称真实 v5 Gateway/Web/Electron/E2E、故障或性能验收通过。后续各 capability 的真实依赖验收按计划执行。
- **工作树既有格式问题**：见上表；未修复无关文件。后续由对应 owner/最终交付阶段统一处理。
- 未提交、未推送、未归档，未执行生产部署或生产数据操作。

## 5. 结论

任务 2.1 的契约冻结交付已完成并已在任务表勾选：协议帧/字段/错误/版本协商文档和机器可读测试向量已建立，44 条 spec Requirement 全部有逐条映射，v4 拒绝规则有可执行契约测试，且新增 Rust 代码通过全量 realtime lib 测试、clippy 和单文件格式检查；OpenSpec 校验通过，任务进度 8/126。当前状态仍只是契约冻结；下一阶段是任务 2.2（真实 Gateway v5 协商/v4 拒绝/连接票据兼容），随后才是 2.3 帧接入和 2.6–2.8 客户端、真实跨进程验证。最终独立验收仍须由未参与实现的新 Agent 完成。
