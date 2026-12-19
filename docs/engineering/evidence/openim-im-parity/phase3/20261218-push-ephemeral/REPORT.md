# openim-im-parity Phase 3：realtime-push 临时消息、server metadata 与选项过滤（任务 3.5）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 3.5。状态：**任务 3.5 实现与本轮真实依赖自测完成**。本报告不构成完整 v5 客户端、live 切换或最终独立验收声明。

## 1. 本轮实现

- 新增 [message_metadata.rs](../../../../../../syncwave-rust/services/realtime/src/message_metadata.rs)：按 v5 契约复制 server metadata/Options 的传输校验，覆盖 `sender_platform`、11 个布尔 options、mention 数量/去重、附加字段字节上限、`offline_push_info` 字段上限、`client_format_version` 与 `is_history == is_persistent` 不变量。Realtime 不依赖 Collaboration crate，该文件不在内存中保存业务事实。
- [protocol.rs](../../../../../../syncwave-rust/services/realtime/src/protocol.rs)：
  - `message.created` 帧增加必填 `metadata`，保留 `room_seq`、无 `change_cursor`；`typing` 不得出现在 `message.created`。
  - 新增 `message.ephemeral` 精确帧类型与构造器，字段只有协议要求的九项，**不含** `room_seq`、`message_version`、`change_cursor`。
  - `message.updated` 契约保持既有字段。
- [push.rs](../../../../../../syncwave-rust/services/realtime/src/push.rs)：
  - 解析 `message.ephemeral`，忽略 `request_hash`、`sender_membership_epoch`、`request_fingerprint_version`、`client_flags` 等内部字段，不转发给客户端。
  - 校验事件与 Options 一致性：`message.created` 必须使用历史/持久 options 且不得为 `typing`；`message.ephemeral` 必须使用非历史/非持久 options 且不得为 `stream`；metadata 字段非法或 `is_history`/`is_persistent` 不一致均进入毒事件/DLQ 路径。
  - 兼容升级窗口：缺少整块 metadata 的旧内部 `message.created` 按普通历史默认 options 补齐；不能补齐的旧 `message.updated` 路径保持既有契约。
  - 成员过滤：`message.created`/`message.updated` 仍只取 `active && room_seq > join_seq`；没有序号的 `message.ephemeral` 只取当前 `active` 成员。所有路径继续使用 `room_id` 与 `acl_version` gate。
  - 选项过滤：从 server metadata 读取 `is_sender_sync`，为 false 时从 created/ephemeral 目标中移除发送者本人；为 true 时保留。该判断不按事件类型推断，`message.updated` 不携带 options 并保持既有全可见成员语义。
  - 增加 `events_ephemeral` 指标；持久消息的成员/租约读取、按节点 Core NATS 发布、失败重试/无目标 ACK/DLQ 语义保持。
- [gateway.rs](../../../../../../syncwave-rust/services/realtime/src/gateway.rs)：`NodeDelivery` 接受 `message.created`/`message.updated`/`message.ephemeral`，按 v5 校验 frame type/event id/data 字段集和 metadata，拒绝无 metadata 的旧 Router created 帧、带序号的 ephemeral、显式历史 options 的 ephemeral 等；当前不新增 presence/stream 帧。
- [protocol_v5.rs](../../../../../../syncwave-rust/services/realtime/src/protocol_v5.rs) 增加冻结协议向量到 Realtime 传输类型的解码测试；`message_metadata.rs`、`protocol.rs`、`push.rs`、`gateway.rs` 增加对应单元测试。
- 新增 [push_ephemeral_gateway_e2e.rs](../../../../../../syncwave-rust/services/realtime/tests/push_ephemeral_gateway_e2e.rs) 与 `syncwave-realtime` 的 `integration` feature/测试入口，使用真实双 Gateway/真实依赖验证（见下节）；`tokio-tungstenite` 仅作为测试按需依赖加入 workspace/Cargo.lock。
- 文档：新增 [Realtime Push 临时消息与选项投递契约](../../../../openim-realtime-ephemeral-push-contract.md)，更新 [Realtime README](../../../../../../syncwave-rust/services/realtime/README.md)、[程序协调文档](../../../../../../docs/refactor/openim-im-parity-program.md)、证据索引和任务勾选。无数据库迁移；未重启或切换 live 服务进程。

## 2. 验证

环境：WSL Ubuntu-22.04 内 Docker；固定 Rust 镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`。真实依赖为当前 live Identity、Collaboration、PostgreSQL（由服务使用）、Redis、NATS JetStream，以及测试进程启动的两个真实 `realtime-gateway` 子进程；凭据只通过本地 env 文件注入，不写入日志或本报告。

| 检查 | 结果 | 原始日志 |
|---|---|---|
| `cargo test -p syncwave-realtime --lib --locked` | **75/75** 通过，退出码 0，0.14s | [unit-tests.log](logs/unit-tests.log) |
| `cargo test -p syncwave-realtime --features integration --test push_ephemeral_gateway_e2e --locked -- --test-threads=1 --nocapture` | **1/1** 通过，退出码 0，14.17s；真实双 Gateway/真实依赖 | [push-ephemeral-e2e.log](logs/push-ephemeral-e2e.log) |
| `cargo clippy -p syncwave-realtime --lib --locked -- -D warnings` | 通过，退出码 0 | [clippy-lib.log](logs/clippy-lib.log) |
| `cargo clippy -p syncwave-realtime --features integration --test push_ephemeral_gateway_e2e --locked -- -D warnings` | 通过，退出码 0 | [clippy-integration-test.log](logs/clippy-integration-test.log) |
| `cargo check --workspace --locked` | 通过，退出码 0 | [workspace-check.log](logs/workspace-check.log) |
| `rustfmt --edition 2021 --check`（本轮七个 Rust 文件） | 通过，退出码 0 | [rustfmt-check.log](logs/rustfmt-check.log) |
| `openspec validate openim-im-parity --strict` 与 apply 进度 | 通过；退出码 0；进度 **14/126**（剩余 112，state=ready）；任务 3.5 已勾选 | [openspec-validate.log](logs/openspec-validate.log)、[instructions JSON](logs/openspec-instructions-apply.json) |
| Markdown 相对链接检查（33 个相关 Markdown 文档） | 通过；324 条相对链接全部存在；退出码 0 | [links-check.log](logs/links-check.log) |

真实 E2E 的具体结果（同一次成功运行，shard 619，`SYNCWAVE_MESSAGE_SHARDS=1024`，测试专用 shard 不在 live 16 个推送 worker 的 0..15 范围内）：

- 通过真实 Identity 公共 API 创建发送者、接收者、非成员三个用户（每个两次登录会话），通过真实 Collaboration API 建立好友关系并创建群聊；按 FNV-1a 分片公式选择映射到未占用测试 shard 的房间；真实调用 `/internal/v1/rooms/{id}/membership-snapshot` 检查发送者/接收者在成员列表、非成员不在列表，并取得 `acl_version` 与 `max(join_seq)+1`。
- 测试实际启动两个 `realtime-gateway` 进程（独立 `node_id`=`push-e2e-gateway-a`/`push-e2e-gateway-b`、雪花实例号 6101/6102、独立 loopback 端口），两者健康检查通过；测试进程内运行生产 `serve_push()`，在测试 shard 上通过真实 durable consumer `message-push-619` 取得所有权。
- 六个真实 WebSocket 连接分别使用 `syncwave.ws.v5` 握手（Gateway 回显子协议）、真实身份票据和 Redis connection/user/node 租约；发送者/接收者/非成员各连接两个 Gateway 节点。
- 向测试 shard 的真实 `to_push` subject 发布真实 `message.created`、`message.ephemeral`（仅在线自定义）和 `message.ephemeral`（Typing）事件：
  - 持久 `message.created` 实际到达发送者和接收者在两个 Gateway 上的连接；data 精确为 v5 字段集，`room_seq` 为快照计算的序号，metadata 与输入一致，且无 `change_cursor`/内部字段。
  - 两条 ephemeral 实际只到达接收者在两个 Gateway 上的连接；发送者因 `is_sender_sync=false` 不收到，非成员在两个 Gateway 上均不收到。
  - ephemeral 帧 data 精确为九字段 v5 集合，无 `room_seq`/`message_version`/`change_cursor`；`typing` 与 `custom` 内容类型、完整 metadata/Options 均正确保留。
  - 测试结束时断言真实 durable consumer 与 shard owner 键已删除/释放。
- Gateway 子进程环境合并注记：因为测试进程必须同时具有 Collaboration 的 `SYNCWAVE_IDENTITY_INTERNAL_URL` 等变量，而共享 env 文件也携带 Collaboration 的 `SYNCWAVE_POSTGRES_URL`，测试显式从两个 Realtime Gateway 子进程环境移除该变量；否则 Realtime 按无业务数据库约束以 `config_realtime_has_no_postgres` 拒绝启动。这是测试夹具的环境隔离，不修改生产配置。真实 `to_redis` 产生 ephemeral 的路径由任务 3.4 的真实 JetStream 证据覆盖；本次 E2E 直接向测试 shard 的 `to_push` 注入等价内部事件，Typing 的发送接受/内容注册仍按 8.1/8.2 处理。

## 3. 未完成/限制

- **live 未切换**：本轮没有重启 live `collaboration-msgtransfer`、`realtime-push` 或 Gateway。新 Push 输出的 `message.created` 带 metadata，旧 Gateway 会拒绝；新 Gateway 也会拒绝缺 metadata 的旧 Push/Router 帧。live 切换必须与任务 2.3/2.6 的 v5 帧/客户端、3.7 的事件格式切换在同一发布窗口协同，不能把本次临时双 Gateway 证据当作 live v5 上线。
- **完整发送链**：本次 E2E 从测试 shard 的 `to_push` 开始，不经过真实 `POST /v1/rooms/{id}/messages` 接受、`to_redis` 或文件引用生命周期；在线唯一类型的 `to_redis` 路径由 3.4 证据覆盖，Typing 的完整发送接受/存储/历史读取仍属 8.1/8.2。
- **选项后续消费**：`is_offline_push`、`is_unread_count`、`is_not_private`、会话更新标志等只随 metadata 转发；离线推送意图/通知任务与 `is_send_msg` 副本规则分别属 9.4/8.16/8.3，本任务不声称这些语义已完成。
- **协议帧范围**：完整 v5 客户端 `message.send` metadata、presence、stream 帧不在 3.5；由 2.3/4.7/8.11–8.13 处理。消息信封仍为 `schema_version=1`，正式 schema 切换/双版本排空仍属 3.7。
- **成员过滤形式**：真实 E2E 使用非成员连接验证过滤；已移除/重入成员、版本竞争和群解散路径的实时 E2E 仍由 6.8/3.9 的专项测试覆盖，3.5 单元测试覆盖 `active`、`join_seq` 边界和版本不足 fail-closed。
- **运行环境**：测试创建了真实的 Identity 用户、好友关系、一个或多个群聊；没有删除这些业务实体（未调用测试之外的清理 API）。测试 consumer/owner 键已删除，live 服务容器状态未改变。测试 Gateway 是两个真实进程但运行在同一测试容器/主机上，不是多主机 HA/网络分区测试。
- **独立验收**：本轮为任务自测；未执行最终独立验收、提交、推送、归档或生产操作。

## 4. 结论

任务 3.5 的规定范围——`realtime-push` 消费/生成无序号 ephemeral 消息、server metadata/Options 校验与发送者选项过滤、Gateway 接受并校验 v5 新帧，同时保持持久消息在线投递——已实现并在真实依赖的临时双 Gateway 上自测通过。当前不构成完整 v5 客户端或 live 切换完成；下一相接任务是 3.6/3.7，以及 2.3 的完整 v5 帧/客户端切换。

本轮源码、测试、契约、文档和日志的 SHA-256 清单见 [artifact-sha256.txt](logs/artifact-sha256.txt)。
