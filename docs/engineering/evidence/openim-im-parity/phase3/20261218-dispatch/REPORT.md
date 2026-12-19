# openim-im-parity Phase 3：Options 驱动的 to_redis 历史/临时分发（任务 3.4）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 3.4。状态：**任务 3.4 完成**。本次在真实 NATS JetStream、Redis、PostgreSQL 和真实 `message_transfer` worker 代码上验证了历史/临时分发、未确认重投与 prepared 状态恢复；本轮没有切换 live `msgtransfer`（旧 `realtime-push` 尚未消费新的 `message.ephemeral`，这一接线属于任务 3.5）。

## 1. 本轮实现

- [message_options.rs](../../../../../../syncwave-rust/services/collaboration/src/message_options.rs) 增加 `MessageDisposition`：按四桶分类把历史消息/历史通知映射到 `Persistent`，把仅在线消息/仅在线通知映射到 `Ephemeral`；新增 `history_and_persistence_agree()` 校验当前允许组合必须保持的 `is_history == is_persistent` 不变量。
- [message_pipeline.rs](../../../../../../syncwave-rust/services/collaboration/src/message_pipeline.rs) 增加内部事件类型 `message.ephemeral` 和 `MessageEphemeralData`（继承 event_id/消息身份、metadata/Options、`room_acl_version` 等；data 不含 `room_seq`、`message_version`、`change_cursor`）。
- [message_transfer.rs](../../../../../../syncwave-rust/services/collaboration/src/message_transfer.rs)：
  - `decode_accepted` 继续验证元数据/内容/指纹；现在拒绝 `is_history` 与 `is_persistent` 不一致的选项，写持久 DLQ。
  - 历史路径保持原有的 Redis prepare/序号、缓存、`message.created` 先发布 `to_push` 再发布 `to_persist`、PubAck 后确认、`delivered > 1` PostgreSQL 幂等核对等语义。
  - 临时路径不调用 prepare、不写缓存、不发布 `to_persist`；只发布 `message.ephemeral` 到 `to_push`，继承 accepted 的 event_id 并使用 `Nats-Msg-Id=message_id`。发布成功后重试清理 accepted 读穿标记；只有发布和清理都成功才确认输入。已接受幂等记录按原 TTL 保留。
  - `delivered > 1` 的 PostgreSQL 核对仍在分支前执行，兼容升级前已持久化消息的输入重投；已持久化则只确认、不产生新序号/下游事件。
- 新增 [message_dispatch_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_dispatch_integration.rs)，Cargo.toml 增加 integration test entry。测试使用测试专用 shard 16/17（`SYNCWAVE_MESSAGE_SHARDS=18`，live worker 仍只消费 shard 0..15），在同一测试进程内启动真实 `message_transfer::run()`；它创建并最后断言删除测试 durable consumer、释放并断言删除 shard ownership，且清理插入的 PostgreSQL fixture 行。
- 本轮无数据库迁移。格式化了本轮触及的 `message_options.rs`、`message_pipeline.rs`、`message_transfer.rs` 和新增测试（rustfmt 通过）；未修改 live 服务二进制或运行环境。

## 2. 验证

环境：WSL Ubuntu-22.04 内 Docker；固定 Rust 镜像 digest；真实 NATS JetStream（setup/message-api/message-seq/message-push/message-persist 凭据，凭据来自本地 env 文件，不写入日志）、真实 Redis（`collaboration` message 用户）和真实 PostgreSQL runtime role。测试输入是真实 `message.accepted` 事件的等价 JSON（由真实 Options/指纹代码构造），不是 mock。测试 consumer 采用显式 ack、`ack_wait=2s`、`max_ack_pending=2`，以便在同一分片上构造两条未确认输入；生产 worker 的持久消费者配置（`max_ack_pending=1`、`ack_wait=30s`）未修改。

| 检查 | 结果 | 原始日志 |
|---|---|---|
| `cargo test -p syncwave-collaboration --lib --locked` | **53/53** 通过；退出码 0 | [unit-tests.log](logs/unit-tests.log) |
| `cargo test -p syncwave-collaboration --features integration --test message_dispatch_integration --locked -- --test-threads=1 --nocapture` | **1/1** 通过；真实 worker/JetStream/Redis/PG；退出码 0；9.85s | [message-dispatch-integration.log](logs/message-dispatch-integration.log) |
| 既有 3.3 metadata 集成回归 `message_metadata_integration` | **4/4** 通过；退出码 0；26.96s | [message-metadata-regression.log](logs/message-metadata-regression.log) |
| `cargo clippy -p syncwave-collaboration --lib --locked -- -D warnings -A <四个既有 lint>` | 通过；退出码 0 | [clippy-with-existing-allows.log](logs/clippy-with-existing-allows.log) |
| `cargo clippy ... --test message_dispatch_integration ...`（同样忽略既有 lint 类别） | 通过；退出码 0 | [clippy-integration-test.log](logs/clippy-integration-test.log) |
| `cargo clippy -p syncwave-collaboration --lib --locked -- -D warnings` | 失败 16 个既有 lib 错误；位置与 3.2/3.3 基线相同（message_accept/persist/transfer/worker/service 既有函数/循环），本轮未新增 | [clippy-strict-existing.log](logs/clippy-strict-existing.log) |
| `rustfmt --edition 2021 --check`（本轮四个 Rust 文件） | 通过；退出码 0 | [rustfmt-check.log](logs/rustfmt-check.log) |
| `cargo check --workspace --locked` | 通过；退出码 0 | [workspace-check.log](logs/workspace-check.log) |
| OpenSpec 严格校验与 apply 进度 | **通过**；退出码 0；进度 **13/126**（剩余 113，state=ready） | [openspec-validate.log](logs/openspec-validate.log)、[instructions JSON](logs/openspec-instructions-apply.json) |
| Markdown 相对链接检查 | **290/290** 条相对链接存在，18 个文档；退出码 0 | [links-check.log](logs/links-check.log) |

真实分发测试的具体结果（同一次测试内完成）：

- 真实 JetStream 未确认重投：先由测试 consumer 无确认取走两个 `message.accepted`，观测到首次 delivery=1；等待真实 consumer ack_wait 后再次取出，断言 delivery >= 2；随后由真实 worker `message_transfer::run()` 消费。输出日志显示真实 worker 启动行 `message_seq_worker_started`（shard_start=16，shard_end=18，shards=18）。
- 崩溃状态恢复：以真实 Redis `prepare_sequence` 预置一个已分配序号 1 的 prepare 记录（对应未确认重投输入），worker 复用序号 1，向 `to_push`/`to_persist` 各发布一条 `message.created`，序号仍为 1 而非重复递增；cache 存在。
- 已持久化输入重投：在真实 `messages` 插入同身份/同请求指纹/version=2 的行，重投输入由 worker 核对并仅确认，无任何下游事件；其房间序号保持 0。
- 临时路径：输入 Options 为仅在线；真实 worker 只在 `to_push` 输出 `message.ephemeral`（event_type、event_id、message_id、metadata.options 正确，data 不含 room_seq/message_version/change_cursor），`to_persist` 为空，房间序号保持 0，无 prepare/cache，accepted marker 被删除。
- 历史路径：普通 Options 输入在 worker 中得到 room_seq=1、Redis cache 与 prepare，并在 `to_push` 和 `to_persist` 均产生 `message.created`。
- 无 DLQ 事件；测试末尾真实查询且断言两个 shard 的测试 consumer 与 owner 键已删除/释放，清理后测试 durable consumer 均不存在。
- 测试日志汇总行：`message dispatch real test: redelivery>=2, prepared_room_seq=1, ephemeral_room_seq=0, history_room_seq=1, DLQ=empty`。

证据说明：回归测试第一次调用误加了 `files.local.env`，该文件的 `SYNCWAVE_POSTGRES_URL` 覆盖了 Collaboration 的运行时 URL，在组装阶段立即以 `config_postgres_owner_mismatch` 失败（0/4）。按任务 3.3 的既知 env 组合（`.env`、`p1-tests.local.env`、`collaboration.local.env`）重跑后 4/4 通过；失败日志保留为 [invalid-env 日志](logs/message-metadata-regression-invalid-env.log)，作为命令失败调查记录，不是行为回归。

## 3. 未完成/限制

- **live 切换延后**：本轮没有重启 live `collaboration-msgtransfer`，因为当前 live `realtime-push` 还不识别 `message.ephemeral`，切换后临时消息会进入旧 Push 的失败路径。任务 3.5 必须同时接入 `realtime-push` 的 ephemeral/选项处理后再一起切换并验证 live；届时 `to_push` 中的临时消息才应由真实消费者处理。当前 live 对在线唯一 HTTP metadata 消息的处置仍属于 3.3 时点的未完成状态。
- **信封版本**：新事件类型和 data 在现有 `schema_version=1` 信封下增量扩展；本轮没有把信封切到 2。正式 schema 切换、双版本解码/排空与本地切换演练仍属任务 3.7。`to_redis` 当前只接受 schema 1，不静默降级。
- **v5/推送**：真实 v5 `message.ephemeral` 帧、Gateway 的 ephemeral/选项过滤、`is_sender_sync`/通知类筛选仍待任务 3.5/2.3/8.3；本轮测试只验证内部 `to_push` 的持久事件，不把已放弃的旧 Push worker 路径当作成功。
- **通知桶**：`history_notification`/`online_only_notification` 的映射已在 Options 单元测试覆盖，但没有真实生产者，未在本轮真实 JetStream 中产生通知类事件；`is_send_msg` 的普通消息副本规则仍待 8.3。
- **文件类仅在线消息**：当前接受层允许 `image`/`file`/`sticker` 等普通内容带 `is_online_only`，而文件引用确认/释放由持久化阶段驱动；临时路径不会触发该生命周期。`Files` 预留与在线唯一边界需任务 8.1/3.6 明确并补齐，本轮不声称该组合已端到端可用。
- **崩溃测试形式**：崩溃后的序号状态通过真实 Redis `prepare` 记录和真实 JetStream 未确认重投来复现，再由真实 worker 恢复；没有在随机时刻 kill 进程做概率性测试。worker 消费、Redis 状态、PostgreSQL 核对和 JetStream 重投均使用真实组件。
- 旧的 `room_message_integration`/`files_integration` 仍基于异步流水线切换前的同步 ACK/`room_seq` 假设，本轮未运行或更新它们；其更新属任务 3.8/3.9。

## 4. 结论

任务 3.4 的功能范围（Options 驱动的历史/临时分发、崩溃/重投路径、真实 JetStream 验证）已完成并自测通过。当前不构成完整 v5 在线投递或最终验收声明；下一项相接任务是任务 3.5（真实 `realtime-push` 处理 `message.ephemeral`、消息选项过滤和部分推送语义），之后再一起切换 live。

本轮源码、测试、契约、文档和日志的 SHA-256 清单见 [artifact-sha256.txt](logs/artifact-sha256.txt)。
