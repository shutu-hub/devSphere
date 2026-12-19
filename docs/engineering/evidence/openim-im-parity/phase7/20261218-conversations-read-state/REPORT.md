# openim-im-parity Phase 7：会话已读目标、read-state、Redis 当前序号上界与旧 read 路由退出（任务 7.5）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 7.5。状态：**7.5 已读、read-state 与 Redis 当前序号上界已实现并通过真实依赖自测；7.6-7.9 未实现。** 本轮未提交/推送/归档/部署；未重启或切换 live；未使用 mock/内存替身/SQLite。

关联：[会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现

- 在 [conversations.rs](../../../../../../syncwave-rust/services/collaboration/src/conversations.rs) 增加 `ConversationReadTarget`（`all`/`sequence`/`messages`）、`ConversationReadState`、`conversation_read_state` 与 `advance_conversation_read`；[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs) 注册 `PUT /v1/conversations/{room_id}/read` 与 `GET /v1/conversations/{room_id}/read-state`。
- `read-state` 返回 `{room_id,min_seq,max_seq,last_read_seq,unread_count,preferences_version,membership_epoch}`；`min_seq` 使用 `GREATEST(join_seq,min_seq)`；`unread_count` 从真实持久消息按 Options/撤回计算；`max_seq` 使用 `max(Redis 当前房间序号, rooms.last_seq)`，序列读取失败返回错误，不伪造 0。
- `ConversationView.max_seq` 也改为真实 Redis 当前序号与持久边界的组合；列表/all/detail/owner/changes/PATCH 响应均从真实 `MessageStore` 读取当前序号。`unread_count`、`latest_message`、`group_at_type` 和 `hidden` 继续以持久化消息事实为边界（未持久消息不提前恢复 hidden、不伪造未读）。
- 已读推进：
  - `all` 推进到组合上界；
  - `sequence` 校验非负、单调、当前上界，回退返回 `409 read_seq_regression`，越界返回 `409 read_seq_out_of_range`，同值 no-op；
  - `messages` 要求 1..200 个唯一消息 ID，校验属于该房间、未撤回且 `room_seq > effective_min`，取最大序号整体成功或整体失败；
  - 实际推进锁定 active 成员行、递增 `preferences_version`、同一事务写 `conversation.changed`，返回事务内计算的 read-state；no-op 不增版本/不写事件。
- 内部 Realtime 已读入口复用同一推进函数（返回既有 `room_id,last_read_seq` 形状），HTTP/WS 共用边界与版本/事件语义；旧的 `service::update_read` 及公开 `PUT /v1/rooms/{room_id}/read` 路由/handler 已删除（真实测试确认旧路径 404）。
- Web [chat.ts](../../../../../../syncwave-web/src/shared/api/chat.ts) 的 `markRead` 与 [chat-policy.mjs](../../../../../../syncwave-web/electron/chat-policy.mjs) 路由/body 校验迁移到 `PUT /v1/conversations/{room_id}/read`（sequence target）；`read` policy 支持合同三种 target 的严格校验。`/v1/rooms` membership 会话字段仍只是过渡只读投影。
- 未修改数据库迁移/0011；清除/隐藏、保留过期、内部 pinned/notify/离线候选、`/v1/sync` 会话片段和完整会话 UI 仍属后续任务。

## 2. 真实环境

- 真实 Rust 测试进程 + 真实 PostgreSQL 17（迁移 0011 的隔离 `syncwave_collaboration`）+ 运行中的隔离 Social Moments 栈真实 Identity/Redis/NATS/Files；测试容器在 `syncwave-social-it_default` 网络，临时以隔离 PG runtime 角色 URL 覆盖 `SYNCWAVE_POSTGRES_URL`。未指向 Social 的 Collaboration 数据。
- 隔离 PG 原为停止状态，本轮启动并临时接入 Social 网络，全部完成后已断网并停止；未操作/重启/切换 live。原有 `syncwave-jw` Redis/NATS/Identity 仍因外部清理残留无法启动，因此沿用运行时真实 Social 栈依赖；未使用 mock/替身。
- Web 验证在 Windows Node 24.24.0 / pnpm 10.10.0 上运行 `pnpm typecheck`、`pnpm lint`、`pnpm test`；未运行 Electron E2E。测试在真实隔离 Social Identity 注册随机用户、在隔离 PG/Redis 写入房间/成员/消息/fixture；未清理、未触碰 live。详见 [environment.log](logs/environment.log)。
- 本任务是实现者自测；未运行未参与实现的新独立验收。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| `conversation_read_integration`（真实 Identity/Redis/NATS/Files + 真实 PG 0011；读面与读目标/read-state/Redis 上界） | **2 passed / 0 failed**：all/sequence/messages、回退/越界/同值、消息 ID 校验、多端 read-state、Redis 超前 max_seq、内部 Realtime read、并发 target all/sequence 6、旧 read 404、缺 Redis 序列 503、非成员/未认证 | [cargo-conversation-read-state.log](logs/cargo-conversation-read-state.log) |
| `pin_integration` 回归 | **4 passed / 0 failed** | [cargo-pin-regression.log](logs/cargo-pin-regression.log) |
| `sync_v5_integration` 回归 | **5 passed / 0 failed** | [cargo-sync-v5-regression.log](logs/cargo-sync-v5-regression.log) |
| 静态检查 | `cargo check --workspace --locked`、`cargo fmt --all -- --check` 均 exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Web 校验 | `pnpm typecheck`、`pnpm lint`、`pnpm test` 均 exit 0；**118 passed / 0 failed** | [web-typecheck.log](logs/web-typecheck.log)、[web-lint.log](logs/web-lint.log)、[web-test.log](logs/web-test.log) |
| 历史 S3 `room_message_integration`（已知既有失败，未作为 7.5 验收） | 2 passed / 5 failed；首轮断言在发送 ACK 的 `room_seq`（当前 `AcceptedAck` 无该字段）及旧同步持久化假设，发生在读接口路径之前；结果保留 | [legacy-room-message-integration.log](logs/legacy-room-message-integration.log) |
| 证据一致性检查 | **16/16** | [conversation-read-state-evidence-check.log](logs/conversation-read-state-evidence-check.log) |
| Markdown 相对链接 | **2271 条全部存在（87 个文件）** | [links-check.log](logs/links-check.log) |
| OpenSpec | 两个 change strict valid；进度 **51/126**（remaining 75，task_id=58 done=true，7.5 已勾选，7.6-7.9 未勾选） | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| Git/工作树/证据哈希 | HEAD/分支、目标文件状态与 SHA-256 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 实际覆盖要点

- 初始读状态 `min_seq=0,max_seq=4,last_read=0,unread=2`：种子消息覆盖 true/ false `is_unread_count`、撤回消息、默认 Options；撤回和质量选项均不伪造未读。
- `target=messages` 取最大可见序号；`target=sequence` 首次推进行锁内递增版本并写事件；另一设备随后 read-state 读取收敛；回退、越界、负值、未知 target、空/重复/超 200 消息 ID、跨房间/撤回/不存在消息全部稳定拒绝；非成员/未认证无数据写入。
- Redis 房间序列从 4 调到 6 后：read-state 与 ConversationView `max_seq=6`，unread 仍只按持久消息；内部 Realtime read 推进到 5，随后并发 `all` 与 `sequence=6` 都成功且最终 last_read=6、版本 6；旧读回/越界仍 409。
- 清除下界由真实 PG `min_seq=2` 模拟后，已清除消息 ID 的 messages 推进被拒绝；删除真实 Redis sequence key 后 read-state/read 返回 503 `message_state_unavailable`，恢复 key 后正常。
- 旧公开 `PUT /v1/rooms/{room_id}/read` 返回 404；内部 `/internal/v1/rooms/{room_id}/read` 仍可用并与 HTTP 共用推进语义。

## 5. 已知问题与限制

- 历史 S3 套件 `room_message_integration` 仍存在 **既有**失败（2 passed / 5 failed）：发送 ACK 期望 `room_seq` 字段，而当前最终 `AcceptedAck` 无该字段；另有旧同步持久化假设。失败在发送/写入断言处，未到达本轮读接口路径，日志已保留作透明记录，不将其混入 7.5 通过结果。后续消息类任务/最终统一验收需按当前最终契约决定该历史套件的改写或替换；本轮未擅自修改或删除其断言。
- 7.5 不包含 7.6 清除/隐藏/批量、7.7 保留过期清理（`min_seq`/`latest_msg_destruct_time` 过期路径未实现）、7.8 内部 pinned/notify/离线候选、7.9 `/v1/sync` 会话片段和完整会话设置/已读 UI。`target=messages` 已校验撤回与 `effective_min`，但“过期”消息路径只能随 7.7 继续。
- Redis 上界只按当前房间序列与持久化边界组合；未做全量 Redis 停机/恢复注入，本轮失败测试是删除真实 sequence key 的状态缺失路径（返回 503，非伪造 0）。并发覆盖与目标序列同等的并发读和既有读-发送竞争套件，未做多节点性能/锁等待预算。
- `/v1/rooms/{room_id}/read` 已删除，但 `/v1/rooms` 的 membership 会话字段仍保留为过渡只读投影；完整字段收敛与最终 UI 由 7.9/11.7 负责。未运行 Electron E2E；Web typecheck/lint/unit 不能替代最终 UI 验收。
- 测试数据保留在隔离 Social Identity/PG/Redis；PG 已停止；未触碰 live。7.5 通过不授权提交/推送/归档/部署，也不是最终独立验收。

## 6. 主要文件

- [conversations.rs](../../../../../../syncwave-rust/services/collaboration/src/conversations.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[message_store.rs](../../../../../../syncwave-rust/services/collaboration/src/message_store.rs)
- [conversation_read_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/conversation_read_integration.rs)、[room_message_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/room_message_integration.rs)
- [chat.ts](../../../../../../syncwave-web/src/shared/api/chat.ts)、[chat-policy.mjs](../../../../../../syncwave-web/electron/chat-policy.mjs)、[chat-policy.test.mjs](../../../../../../syncwave-web/tests/chat-policy.test.mjs)
- [会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 本轮脚本/原始日志见本目录 `scripts/`、`logs/`。
