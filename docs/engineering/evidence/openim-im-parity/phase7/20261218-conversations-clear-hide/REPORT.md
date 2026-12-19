# openim-im-parity Phase 7：会话清除、隐藏/恢复、clear-all 与批量更新（任务 7.6）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 7.6。状态：**7.6 清除/隐藏/批量已实现并通过真实依赖自测；7.7-7.9 未实现。** 本轮未提交/推送/归档/部署；未重启或切换 live；未使用 mock/内存替身/SQLite。

关联：[会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现

- 在 [conversations.rs](../../../../../../syncwave-rust/services/collaboration/src/conversations.rs) 增加单会话 clear、隐藏/恢复、clear-all 与 batch-update；[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs) 注册 `POST /v1/conversations/{room_id}/clear`、`DELETE /v1/conversations/{room_id}`、`POST /v1/conversations/clear-all`、`POST /v1/conversations/batch-update`。
- clear 在 active 成员行锁内将 `min_seq` 推进到服务端捕获的 `max(Redis 当前序号, rooms.last_seq)` 上界，并令 `last_read_seq >= effective_min`；不物理删除共享消息、不改其他成员/房间事实/Outbox；重复 clear 为 no-op。成功返回 `ConversationView`。
- DELETE 只设置本人 `hidden=true,hidden_through_seq=上界`，不删除成员/房间/消息，不改其他用户；列表/all/ids 排除隐藏行，直接 GET 返回 `hidden=true`；新的持久可见消息满足 `room_seq > hidden_through_seq` 后 effective hidden 自动恢复；重复 hide 或已 effective hidden 为 no-op。成功返回 `ConversationView`。
- clear-all 先获取目标用户全部 active 会话及真实 Redis 当前序号，再在单一事务中按 room_id 升序锁定逐行推进边界；任意 Redis 序列读取失败在事务前失败、无半写；不改变 hidden 原始标志；响应 `{cleared_count,unchanged_count}`。
- batch-update：请求层校验 1..100 条、唯一 room_id、未知字段/非法 room_id 整体 400；逐项在按 room_id 升序锁定的同一事务内校验设置字段/只读字段/本人 active/expected 冲突并写入 `preferences_version`/`conversation.changed`；结果按输入顺序返回 `{items:[{room_id,ok,conversation?,error?}]}`。非法项返回稳定 code/message，数据库/基础设施错误整批回滚，成功项不提前对外显示成功。
- 复用/抽取 `update_conversation_settings_in_tx`，PATCH 与 batch 共用同一设置校验/目标值/no-op/版本/事件语义；PATCH 响应与既有契约保持。
- 未修改数据库迁移/0011；未改既有 `/v1/rooms` 过渡只读投影；完整清除/隐藏/设置 UI 仍归 11.7。

## 2. 真实环境

- 真实 Rust 测试进程 + 真实 PostgreSQL 17（迁移 0011 的隔离 `syncwave_collaboration`）+ 运行中的隔离 Social Moments 栈真实 Identity/Redis/NATS/Files；测试容器在 `syncwave-social-it_default` 网络，临时以隔离 PG runtime 角色 URL 覆盖 `SYNCWAVE_POSTGRES_URL`。
- 隔离 PG 原为停止状态，本轮启动并临时接入 Social 网络，全部完成后已断网并停止；未操作/重启/切换 live。原有 `syncwave-jw` Redis/NATS/Identity 仍存在外部清理残留，因此沿用运行时真实 Social 栈依赖；未使用 mock/替身。
- Web 回归在 Windows Node 24.24.0 / pnpm 10.10.0 上运行 `pnpm typecheck`、`pnpm lint`、`pnpm test`；未运行 Electron E2E。测试在真实隔离 Social Identity 注册随机用户、在隔离 PG/Redis 写入房间/成员/消息/控制事件 fixture；未触碰 live。详见 [environment.log](logs/environment.log)。
- 本任务是实现者自测；未运行未参与实现的新独立验收。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| `conversation_read_integration`（真实 Identity/Redis/NATS/Files + 真实 PG 0011；clear/hide/恢复/clear-all/batch/并发/回滚） | **4 passed / 0 failed**：单会话 clear/hide/恢复/重复/越权/其他成员不变、clear-all 计数与 missing Redis 整批失败、并发 clear+hide、batch 逐项结果与真实唯一冲突整批回滚 | [cargo-conversation-clear-hide.log](logs/cargo-conversation-clear-hide.log) |
| `pin_integration` 回归 | **4 passed / 0 failed** | [cargo-pin-regression.log](logs/cargo-pin-regression.log) |
| `sync_v5_integration` 回归 | **5 passed / 0 failed** | [cargo-sync-v5-regression.log](logs/cargo-sync-v5-regression.log) |
| 静态检查 | `cargo check --workspace --locked`、`cargo fmt --all -- --check` 均 exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Web 回归 | `pnpm typecheck`、`pnpm lint`、`pnpm test` 均 exit 0；**118 passed / 0 failed** | [web-typecheck.log](logs/web-typecheck.log)、[web-lint.log](logs/web-lint.log)、[web-test.log](logs/web-test.log) |
| 证据一致性检查 | **15/15** | [conversation-clear-hide-evidence-check.log](logs/conversation-clear-hide-evidence-check.log) |
| Markdown 相对链接 | **2309 条全部存在（88 个文件）** | [links-check.log](logs/links-check.log) |
| OpenSpec | 两个 change strict valid；进度 **52/126**（remaining 74，task_id=59 done=true，7.6 已勾选，7.7-7.9 未勾选） | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| Git/工作树/证据哈希 | HEAD/分支、目标文件状态与 SHA-256 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 实际覆盖要点

- clear：初始 2 条消息 -> A `min_seq=2,last_read=2,unread=0,preferences_version=2`，B 成员行不变，消息数/房间 `last_seq` 不变；重复 clear 不增版本/事件。随后新增 seq3 持久消息 -> A 可见、unread=1。
- hide：A `hidden=true`、`hidden_through_seq=3`、版本/事件增加；列表/ids 与 GET 行为符合契约，B 仍 hidden=false；重复 hide no-op；新增 seq4 持久消息后恢复可见；再次 hide 更新边界；hidden 状态下 clear 不改变 hidden 原始标志；新增 seq5 持久消息后再次恢复。
- clear-all：先删除 group 的真实 Redis sequence，整批返回 503 `message_state_unavailable` 且所有 A 行无变化；恢复序列后 clear-all 返回 `cleared_count=3,unchanged_count=0`，B/C 行、消息数、房间 `last_seq` 不变；重复 clear-all 返回 0/3。
- clear 与 hide 并发同房间均成功，最终 `hidden=true,min_seq=last_read_seq=1,preferences_version=3`，产生两条实际变化事件。
- batch：输入顺序返回 4 项，r2 只读字段错误 `conversation_field_read_only`、r1 成功、缺失房间 `conversation_not_found`、r3 版本冲突 `conversation_version_conflict`；r1 实际写入请求成功，其余无写入；请求层空/101 项/重复/未知字段/非法 room_id 均整体 400。
- DB 失败：向 `user_control_events` 插入未来 control_seq 制造真实唯一约束冲突，批次返回 500；目标成员设置与 `preferences_version` 保持原值、对应 conversation.changed 计数为 0、同步计数器未前移，随后清理冲突 fixture。

## 5. 限制与下一步

- 7.6 不包含 7.7 保留/销毁过期清理及跨历史/搜索/文件/推送过滤；`clear` 使用组合上界捕获当前可见边界，过期路径仍是 7.7 的独立任务。
- 7.8 内部 pinned/notify/离线候选、7.9 `/v1/sync` 会话权威片段和完整会话 UI/设置面板仍未实现；未改任何客户端 API allowlist（7.6 是后端新增端点，UI 由 11.7 接入）。
- `/v1/rooms` 的 membership 会话字段仍为过渡只读投影；完整字段/同步收敛由 7.9/11.7 负责。
- 未运行 Electron E2E；Web 单元/类型/lint 通过不能替代 11.7 UI 验收。未做 Redis/PG 全停机注入、性能/EXPLAIN；本轮的 clear-all 失败是真实 Redis sequence key 缺失路径，batch 失败是真实 PG 唯一约束冲突，不是 mock。
- 历史 S3 `room_message_integration` 仍有 7.5 报告记录的既有 ACK/room_seq 与旧同步持久化失败；本轮未用它作为 7.6 验收。
- 测试数据保留在隔离 Social Identity/PG/Redis；PG 已停止；未触碰 live。7.6 通过不授权提交/推送/归档/部署，也不是最终独立验收。

## 6. 主要文件

- [conversations.rs](../../../../../../syncwave-rust/services/collaboration/src/conversations.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)
- [conversation_read_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/conversation_read_integration.rs)
- [会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 本轮脚本/原始日志见本目录 `scripts/`、`logs/`。
