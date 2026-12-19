# openim-im-parity Phase 9：Realtime Push 持久离线意图生产（任务 9.4）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 9.4（task_id=84）。状态：**Realtime Push 已按 9.1 意图契约生成持久 `notification.offline_push` intent，确定性幂等键、在线目标平台抑制、发送者排除、失败重试、message DLQ 与 DLQ 原始事件重放均通过真实依赖验证**。OpenSpec 进度 **75/126**（remaining 51，task_id=84 done=true）。该证据是实现者自测，不替代未参与实现的最终独立验收；未提交/推送/归档/部署，未重启或切换 live，未触碰 `social-it` 或用户数据。

关联：[通知契约](../../../../../../docs/engineering/openim-notifications-contract.md)、[通知验收计划](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与实现

- **触发条件**：`realtime-push` 只对 `message.created` 且已通过服务端 metadata 校验、并同时满足 `is_history=true`/`is_persistent=true`/`is_offline_push=true` 的事件生成意图；`message.updated`、`message.ephemeral`、`stream.chunk`、`stream.completed` 不重复产生离线意图。`stream.completed` 被视为同一持久消息的终态更新，离线通知只在其创建持久消息时产生一次。
- **目标与平台**：可见目标仍来自版本化成员快照和 `room_seq > join_seq` 边界；发送者本人即使 `is_sender_sync=true` 也排除在离线目标外。每个目标的 `target_platforms` 为提供方支持平台并集 `android|ios|web` 减去该用户当前有前台租约的平台；`background=true` 不抑制，全部平台前台时不产生目标。无前台在线目标时 Push 仍继续发布意图（修正了旧代码“无在线目标即返回”的路径）。
- **信封与隐私**：新 [offline_intent.rs](../../../../../../syncwave-rust/services/realtime/src/offline_intent.rs) 构造精确的 `version=1`、`event_type=notification.offline_push`、`intent_id`、`created_at`、`data{message_id,room_id,room_seq,sender_id,target_user_id,target_platforms,room_acl_version,offline_push{title,desc,ex,ios_push_sound}}` 信封；`room_acl_version` 使用 Push 实际选目标的成员快照版本，`offline_push` 只来自已校验 metadata，不含完整正文、文件/对象 URL、token/凭据或 `ios_badge_count`。
- **幂等键与失败路径**：[shard.rs](../../../../../../syncwave-rust/services/realtime/src/shard.rs) 冻结 `events.notification.intent.<shard>` subject 和 `Nats-Msg-Id=offline_push:<message_id>:<target_user_id>`。Push 在在线节点发布之后、`to_push` ACK 之前逐目标等待 intent PubAck；任一失败返回 `notification_intent_publish_failed`，沿用现有有界 NAK 重试、`SYNCWAVE_MESSAGE_PUSH_MAX_ATTEMPTS` 与 `SYNCWAVE_MESSAGE_DLQ`。达到上限后先持久写入带原始 payload 的 message DLQ，再 ACK；从 DLQ 原始事件重放到 `events.message.to_push.<shard>` 后重新发布意图。
- **配置**：新增必填 `SYNCWAVE_SNOWFLAKE_INSTANCE_ID`，用于生成 Realtime 命名空间 `intent_id`；该实例号不得与任何 Gateway 或其他 Push 进程复用。示例和文档更新见 [message-push.env.example](../../../../../../syncwave-rust/deploy/config/message-push.env.example)、[Realtime README](../../../../../../syncwave-rust/services/realtime/README.md) 与 [上层 README](../../../../../../syncwave-rust/README.md)。
- **观测**：新增意图事件/目标/已发布/失败计数及 `message_push_offline_intent_publish_failed` 固定 code 告警，字段仅含 shard、event_id、targets 数，不记录正文、token 或凭据。
- **工作树适配**：当前未提交工作树中的 `services/realtime/src/lease.rs` lease decode-cache 移除不是 9.4 的语义变更；本任务保持该文件不改，Push 使用当前已有的 `load_targets_with` 读取租约 API，以通过编译和既有 Push 回归。源码 Rustfmt 只对本任务文件设门禁；package fmt 观察命中该未修改的 `lease.rs`，见 [package-fmt-observed.log](logs/package-fmt-observed.log)。

## 2. 真实环境

- 全新隔离 120 栈：PostgreSQL **17.11**、NATS **2.11.17**（项目 [nats.conf](../../../../../../syncwave-rust/deploy/compose/nats.conf) 和真实 `health`/`fixture`/`messages`/`realtime-push`/`notifications` 用户）、Redis **7.4.11**（真实 ACL 分权），实际启动 `identity-server`、`collaboration-server`、真实 `realtime-gateway` 进程和 production `realtime-push` 循环；没有运行 Notifications worker（9.5 尚未实现）。
- 数据库迁移：Identity 3 个，Collaboration 13 个；测试前 `identity_users=0`、`collaboration_rooms=0`、`collaboration_room_members=0`，测试后 `identity_users=6`、`collaboration_rooms=2`、`collaboration_room_members=6`，对应真实用户/好友/群/房间与真实 Gateway WebSocket 会话，不是夹具替身。见 [environment.log](logs/environment.log) 与 [environment-posttest.log](logs/environment-posttest.log)。
- 测试前/后的环境二进制 SHA-256、Rust 镜像 digest 与服务版本分别见 [environment.log](logs/environment.log) 和 [environment-posttest.log](logs/environment-posttest.log)。`cargo test --features integration` 会以 integration feature 重新编译 Realtime 二进制，因此测试前后 `realtime-gateway`/`realtime-push` 哈希不同；Identity、Collaboration 和 NATS setup 哈希保持不变。所有哈希只是本机构建产物记录，不是生产发布产物。
- NATS setup 重复执行 exit 0，流/consumer 从创建切换为更新且仍就绪，见 [nats-setup-rerun.log](logs/nats-setup-rerun.log)。通知流的真实 `notification-intent-<shard>` consumer 由 `notifications` NATS 用户读取/ACK；admin 侧仅用 fixture 用户切换 intent stream subject 和创建 DLQ 审计 consumer。
- 测试环境文件位于 WSL `/tmp/syncwave-push-offline.tests.local.env`（进程内 600 权限，包含生成的测试密码），不属于仓库或证据，停止 stack 时删除。真实 `.env`/本地 secret 值未写入证据、链接检查或 secret scan；[environment.log](logs/environment.log) 仅记录存在性与权限，不记录内容。
- 测试后停止并删除 120 容器、三个卷和测试环境文件；[final-runtime-state.log](logs/final-runtime-state.log) 确认无 120 容器/卷、`push_offline_test_env_present=false`，`social-it`/`syncwave-social-it` 仍运行，live `syncwave-s1-*` 保持原 Exited 状态。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 新任务真实 E2E | `push_offline_intent_e2e`：**1 passed / 0 failed**（17.36s）；真实 Identity/Collaboration/Gateway/Push/NATS/Redis/Notifications intent consumer | [push-offline-intent-e2e.log](logs/push-offline-intent-e2e.log) |
| 既有 Push/Gateway 回归 | `push_ephemeral_gateway_e2e`：**1 passed / 0 failed**（14.43s）；旧在线/临时帧、双 Gateway、成员过滤、DLQ 语义未回归 | [push-ephemeral-gateway-e2e.log](logs/push-ephemeral-gateway-e2e.log) |
| Realtime 单元 | `syncwave-realtime --lib`：**91 passed / 0 failed**（0.11s），含 `offline_intent` 的平台/信封/排除 5 个测试、Push 事件资格测试、PushConfig Snowflake 校验 | [realtime-unit-tests.log](logs/realtime-unit-tests.log) |
| 平台配置规则 | `rules`：**10 passed / 0 failed**（0.00s） | [platform-rules-tests.log](logs/platform-rules-tests.log) |
| 构建/静态 | 真实服务与 NATS setup 构建、workspace check、Realtime Clippy（integration/tests，`-D warnings`）、任务文件 Rustfmt 均 exit 0；package fmt 观察 exit 1，仅命中本任务未修改的 `lease.rs` | [build-runtime-bins.log](logs/build-runtime-bins.log)、[build-nats-setup.log](logs/build-nats-setup.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-realtime.log](logs/cargo-clippy-realtime.log)、[task-files-rustfmt-check.log](logs/task-files-rustfmt-check.log)、[package-fmt-observed.log](logs/package-fmt-observed.log) |
| NATS setup 幂等 | 120 栈第二次 `nats_p1_setup` exit 0，notification intent 流与 16 个 consumer 保持 ready | [nats-setup-rerun.log](logs/nats-setup-rerun.log) |
| OpenSpec | **75/126**（remaining 51，task_id=84 done=true）；active/historical strict validate 均 exit 0 | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| 最终驱动 | [run-final-validation-driver.sh](scripts/run-final-validation-driver.sh) 的 [final-validation-driver.log](logs/final-validation-driver.log) 为 `driver_exit_code=0`，所有门禁日志 `exit_code=0` | [final-validation-driver.log](logs/final-validation-driver.log) |
| 证据一致性 | 相对链接 **3926** 个、122 个 Markdown 文件全部可解析；secret scan 扫描 43 个证据文件/75 个本地秘密值，`matches=0`；证据一致性检查 `checks=131 failures=0` | [links-check.log](logs/links-check.log)、[secret-scan.log](logs/secret-scan.log)、[push-offline-intent-evidence-check.log](logs/push-offline-intent-evidence-check.log) |

- E2E 日志保留真实失败路径：`message_push_offline_intent_publish_failed`、`message_push_retryable`（`delivered=1`）、`message_push_retry_exhausted`（`attempts=2`，`max_attempts=2`）和 `message_push_dlq_published`（`reason=notification_intent_publish_failed`、`retry_exhausted=true`）。随后测试恢复 stream subjects 并从 message DLQ 原始 payload 重放。
- NATS 2.11.17 不向订阅者/存储消息暴露 `Nats-Msg-Id` 头；因此 E2E 用 `notifications` 用户的 core-NATS 订阅观察到重复事件确实进行了 4 次 M1/2 次 M2 发布，而持久 intent 流只保留每目标 1 条（M1/M2 各 2 条），并用单元测试精确断言 `offline_push:{message_id}:{target_user_id}` 键。这个证据覆盖幂等行为，而不是靠读取被 broker 剥离的 header。
- 所有测试使用真实 NATS publish/PubAck、pull consumer fetch/ACK、NATS ACL、真实 Redis owner/lease、真实 HTTP/WS 和真实 PostgreSQL；未使用 mock、内存替身或固定成功。

## 4. 真实验证覆盖细节

- **Phase 0（无在线目标）**：真实房间内三个用户（发送者、在线目标、离线目标）尚未建立任何 WS，发布 `message.created`；Push 在没有 lease 的情况下仍发布两个 intent，`target_platforms=["android","ios","web"]`，验证“无在线目标不丢离线意图”。发送者未进入目标。
- **Phase 1（真实前台 WS 与重复事件）**：在线目标用真实 iOS session ws-ticket 连接 `realtime-gateway`，通过真实 WS 收到 E1/E2 同 `message_id` 不同 event_id、E3 新 message 和 E4 `is_offline_push=false` 的 `message.created`；四帧都被客户端收到。结果只有 M1/M2 各有两目标的 2 条 intent（M1 每目标各 1 条，证明重复事件被去重），E4 无 intent；在线目标 iOS 平台被抑制为 `["android","web"]`，离线目标为 `["android","ios","web"]`。字段逐项断言，且不含 `SECRET-BODY-DO-NOT-LEAK`、正文/文件/URL、`ios_badge_count` 或 sender 目标。
- **Phase 2（真实失败/重试/DLQ/重放）**：用 fixture 用户把 `SYNCWAVE_NOTIFICATION_INTENTS` 的 subjects 临时改为不包含本 shard，发布 E5；Push 尝试 intent 发布失败，经过 2 次 to_push 交付后写入 `SYNCWAVE_MESSAGE_DLQ`，记录 `reason=notification_intent_publish_failed`、`attempts=2`、`retry_exhausted=true`、`original.event_id` 为本事件。恢复 subjects 后把 DLQ record 的 `original` 重新发布到 `events.message.to_push.<shard>`，得到目标两个 intent；再次逐字段断言，包括 `is_offline_push=true` 的成功路径和 sender 排除。
- **幂等观察与持久层**：重复 M1 事件产生 4 条 core NATS 发布（两目标 × 两次 attempt）且 attempt 的 `intent_id` 不同，但 intent stream 只存 2 条（每目标 1 条）。这证明服务端 `Nats-Msg-Id` 去重实际生效，未把重复事件静默忽略或伪造成功。
- **配置与静态**：`PushConfig` 缺失/非法 `SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 的失败在单元测试中覆盖；新 intent 的 `target_platforms` 排序、sender 排除、后台不抑制、全前台无目标、空 `offline_push_info` 序列化、精确信封键和 `Nats-Msg-Id` 均由 `offline_intent` 单元测试覆盖。`push_offline_created` 只接受 Created 且 history/persistent/offline 的测试覆盖了不产生 stream.completed 重复意图。
- **运行态**：120 栈的 NATS intent consumer（真实 `notifications` 用户）用于读取/ACK 全部 intent；fixture 仅用于测试侧 stream 配置与 DLQ 审计消费者，不充当业务消费者。NATS setup 重跑后流/consumer 仍就绪；停止后 120 资源全部清除。

## 5. 证据入口

- 代码/配置：[offline_intent.rs](../../../../../../syncwave-rust/services/realtime/src/offline_intent.rs)、[push.rs](../../../../../../syncwave-rust/services/realtime/src/push.rs)、[shard.rs](../../../../../../syncwave-rust/services/realtime/src/shard.rs)、[config.rs](../../../../../../syncwave-rust/services/realtime/src/config.rs)、[lib.rs](../../../../../../syncwave-rust/services/realtime/src/lib.rs)、[Cargo.toml](../../../../../../syncwave-rust/services/realtime/Cargo.toml)、[message-push.env.example](../../../../../../syncwave-rust/deploy/config/message-push.env.example)、[Realtime README](../../../../../../syncwave-rust/services/realtime/README.md)、[Notifications README](../../../../../../syncwave-rust/services/notifications/README.md)。
- 测试：[push_offline_intent_e2e.rs](../../../../../../syncwave-rust/services/realtime/tests/push_offline_intent_e2e.rs)、[push_ephemeral_gateway_e2e.rs](../../../../../../syncwave-rust/services/realtime/tests/push_ephemeral_gateway_e2e.rs)。
- 执行脚本：[start-isolated-push-offline-intent-stack.sh](scripts/start-isolated-push-offline-intent-stack.sh)、[stop-isolated-push-offline-intent-stack.sh](scripts/stop-isolated-push-offline-intent-stack.sh)、[build-cargo.sh](scripts/build-cargo.sh)、[run-cargo.sh](scripts/run-cargo.sh)、[rerun-nats-setup.sh](scripts/rerun-nats-setup.sh)、[probe-environment.sh](scripts/probe-environment.sh)、[run-final-validation.sh](scripts/run-final-validation.sh)、[run-final-validation-driver.sh](scripts/run-final-validation-driver.sh)、[check-rustfmt-task-files.sh](scripts/check-rustfmt-task-files.sh)、[collect-final-runtime-state.sh](scripts/collect-final-runtime-state.sh)、[run-with-log.sh](scripts/run-with-log.sh)。
- 原始日志：[start-stack.log](logs/start-stack.log)、[environment.log](logs/environment.log)、[environment-posttest.log](logs/environment-posttest.log)、[push-offline-intent-e2e.log](logs/push-offline-intent-e2e.log)、[push-ephemeral-gateway-e2e.log](logs/push-ephemeral-gateway-e2e.log)、[realtime-unit-tests.log](logs/realtime-unit-tests.log)、[platform-rules-tests.log](logs/platform-rules-tests.log)、[nats-setup-rerun.log](logs/nats-setup-rerun.log)、[final-validation-driver.log](logs/final-validation-driver.log)、[final-runtime-state.log](logs/final-runtime-state.log)、[package-fmt-observed.log](logs/package-fmt-observed.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)。
- 校验工具：[check-links.js](logs/check-links.js)、[check-secrets.js](logs/check-secrets.js)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-git.js](logs/collect-git.js)、[collect-worktree.js](logs/collect-worktree.js)、[push-offline-intent-evidence-check.js](logs/push-offline-intent-evidence-check.js)。校验输出为 [links-check.log](logs/links-check.log)、[secret-scan.log](logs/secret-scan.log)、[push-offline-intent-evidence-check.log](logs/push-offline-intent-evidence-check.log)。

## 6. 边界与残余

- Push 不拥有设备推送 token、Identity 会话平台集合、global/会话接收偏好或黑名单；`target_platforms` 是“提供方支持平台并集减前台租约”的候选集合，可能包含没有 active token 的平台。无 token 目标、`recv_msg_opt`/`global_recv_msg_opt`、被移除/拉黑/清除/隐藏、过期消息等由 Notifications 任务按 9.1 契约在 9.5 处理；7.8 `offline-push-candidates` 与 8.16 客户端 `not_offline_push` 到事件 metadata 的接线仍未实现，本轮不声称完成 `NTF-TARGET-01` 的完整路径。
- 本轮没有运行 Notifications worker，因此没有验证 `notification_intents`/`notification_tasks` 的任务层幂等、权限复核、active token 交集或无目标终态；`NTF-INTENT-01` 的 9.4 部分只到“持久 intent 层去重/不重复意图”与失败/重放，不将其扩大为“不重复通知”或真实 provider 送达。
- 未实现 9.6 设备 token/角标/后台查询、9.7 真实 FCM/GeTui/JPush、9.8 任务重试/DLQ/重放、9.9 provider 故障解耦、9.10 真机送达和 9.11 配置/运维 runbook；未执行最终独立验收。
- `package fmt` 观察 exit 1，仅命中本任务未修改的 `lease.rs`（当前工作树中 lease decode-cache 移除的并发变更）；任务文件 Rustfmt、workspace check、Realtime Clippy 均通过。未提交/推送/归档/部署；未重启/切换 live；未触碰 `social-it` 或用户数据。

## 7. 结论

任务 9.4 的 Realtime Push 离线意图生产、确定性幂等键、平台/发送者目标过滤、失败重试、message DLQ 与原始事件重放已实现，并在全新 120 真实 PostgreSQL 17.11/NATS 2.11.17/Redis 7.4.11/Identity/Collaboration/Gateway/Push 栈上通过 E2E 1/1（新任务）与既有 Push E2E 1/1 回归、Realtime 单元 91/91 和平台规则 10/10。结论仅限 9.4 范围；9.5-9.11、7.8/8.16 的偏好/黑名单/候选和真实供应商验收仍未完成，不能把本报告当作完整 Notifications 能力通过。
