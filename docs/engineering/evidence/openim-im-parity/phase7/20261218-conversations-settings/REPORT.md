# openim-im-parity Phase 7：会话设置写入、并发/冲突与旧 pin 路由退出（任务 7.4）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 7.4。状态：**7.4 设置写入已实现并通过真实依赖自测；7.5-7.9 未实现。** 本轮未提交/推送/归档/部署；未重启或切换 live；未使用 mock/内存替身/SQLite。

关联：[会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现

- 在 [conversations.rs](../../../../../../syncwave-rust/services/collaboration/src/conversations.rs) 增加 `ConversationSettingsInput` 与 `update_conversation_settings`；[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs) 注册 `PATCH /v1/conversations/{room_id}`，返回完整 `ConversationView`。
- 可写字段：`recv_msg_opt` 0/1/2、`pinned`、`attached_info` ≤4096 UTF-8 字节、`is_private_chat`（仅 direct 可 true）、`ex` ≤4096 UTF-8 字节、`is_msg_destruct`、`msg_destruct_time` 0..2592000（开启时最终值须 1..2592000）；支持 `expected_membership_epoch`、`expected_preferences_version`。
- 校验：读服务派生字段（`group_at_type/min_seq/max_seq/last_read_seq/unread_count/hidden/latest_msg_destruct_time/membership_epoch/preferences_version`）写入返回 `400 conversation_field_read_only`；未知字段（含 `burn_duration`/`burn_duration_seconds`）、空设置、只有 expected 字段、类型/范围/长度错误和 group `is_private_chat=true` 返回 `400 invalid_request`。null 值也按“字段存在”识别为只读写入。
- 并发/事务：锁定目标 active 成员行（`FOR UPDATE OF rm`），先校验 expected epoch/version（`409 membership_epoch_conflict` / `409 conversation_version_conflict`）再计算目标值；同值 no-op 不递增 `preferences_version`、不写事件；实际变化更新七项设置、`preferences_version += 1`、同事务写 `conversation.changed`。响应的 `ConversationView` 在提交前用同事务读取，避免返回其他并发写的新状态。
- 生命周期：不存在 active 成员、非成员或已离开返回 `404 conversation_not_found`；旧 epoch 在重入后不能覆盖新 epoch；`is_private_chat` 只修改调用者自己的行，其他成员状态不变。
- 旧 `PUT /v1/rooms/{room_id}/pin` 路由、handler 和 `set_room_pin` service 已删除（真实测试确认旧路径 404）；Web [chat.ts](../../../../../../syncwave-web/src/shared/api/chat.ts) 的 `setRoomPin`、Main [chat-policy.mjs](../../../../../../syncwave-web/electron/chat-policy.mjs) 路由/body 校验及 Web 测试 helper 已迁移到 `PATCH /v1/conversations/{room_id}`；旧 `/v1/rooms/{room_id}/read` 仍按计划到 7.5，`/v1/rooms` 成员会话字段仍是过渡只读投影，不是写权威。
- 未修改数据库迁移/0011；`min_seq/max_seq/group_at_type` 等按冻结契约继续只读派生，不增加伪写入口。完整会话设置 UI 由 11.7 对账；当前仅迁移置顶调用与 Main 白名单。

## 2. 真实环境

- 真实 Rust 测试进程 + 真实 PostgreSQL 17（迁移 0011 的隔离 `syncwave_collaboration`）+ 运行中的隔离 Social Moments 栈真实 Identity/Redis/NATS/Files；测试容器在 `syncwave-social-it_default` 网络，临时以隔离 PG runtime 角色 URL 覆盖 `SYNCWAVE_POSTGRES_URL`。未指向 Social 的 Collaboration 数据。
- 隔离 PG 原为停止状态，本轮启动并临时接入 Social 网络，全部完成后已断网并停止；未操作/重启/切换 live。原有 `syncwave-jw` Redis/NATS/Identity 仍因外部清理残留（临时 entry 脚本/环境变量缺失）无法启动，因此沿用运行时真实 Social 栈依赖；没有 mock/替身。
- Web 验证在 Windows Node 24.24.0 / pnpm 10.10.0 上运行 `pnpm typecheck`、`pnpm lint`、`pnpm test`；未运行 Electron E2E。测试在真实隔离 Social Identity 注册随机用户、在隔离 PG 写入房间/成员/fixture；未清理、未触碰 live。详见 [environment.log](logs/environment.log)。
- 本任务是实现者自测；未运行未参与实现的新独立验收。7.3 的历史报告仍保留旧 pin 过渡路径作为档案，7.3/7.4 测试现已改用最终 PATCH 端点。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| `pin_integration`（真实 Identity/Redis/NATS/Files + 真实 PG 0011；PATCH 设置/并发/越权/重入） | **4 passed / 0 failed**：目标态幂等、epoch/version 409、只读字段 400、七项设置、多端收敛、交叉字段并发、移除/重入旧 epoch、旧 pin 路径 404、房间/消息/Outbox 不变、control 事件计数 | [cargo-pin-settings.log](logs/cargo-pin-settings.log) |
| `conversation_read_integration` 回归（旧 pin 调用已迁到 PATCH） | **1 passed / 0 failed** | [cargo-conversation-read-regression.log](logs/cargo-conversation-read-regression.log) |
| `sync_v5_integration` 回归 | **5 passed / 0 failed** | [cargo-sync-v5-regression.log](logs/cargo-sync-v5-regression.log) |
| 静态检查 | `cargo check --workspace --locked`、`cargo fmt --all -- --check` 均 exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Web 校验 | `pnpm typecheck`、`pnpm lint`、`pnpm test` 均 exit 0；**118 passed / 0 failed** | [web-typecheck.log](logs/web-typecheck.log)、[web-lint.log](logs/web-lint.log)、[web-test.log](logs/web-test.log) |
| 证据一致性检查 | **14/14** | [conversation-settings-evidence-check.log](logs/conversation-settings-evidence-check.log) |
| Markdown 相对链接 | **2224 条全部存在（86 个文件）** | [links-check.log](logs/links-check.log) |
| OpenSpec | 两个 change strict valid；进度 **50/126**（remaining 76，task_id=57 done=true，7.4 已勾选，7.5-7.9 未勾选） | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| Git/工作树/证据哈希 | HEAD/分支、目标文件状态与 SHA-256 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 实际覆盖要点

- 初始设置写入（`recv_msg_opt=2, pinned=true, attached_info, is_private_chat=true, ex, is_msg_destruct=true, msg_destruct_time=300`）返回完整视图，另一成员行保持默认；同值 no-op 版本/事件不变。
- 第二台真实设备使用相同用户另一 Identity session，携带 expected epoch/version 变更 `recv_msg_opt=1, pinned=false, msg_destruct_time=2592000`；第一台设备读回新版本；随后验证关闭策略不清除 `msg_destruct_time`。
- 冲突：错误 epoch 返回 409 `membership_epoch_conflict`，旧 preferences 返回 409 `conversation_version_conflict`，均无写入/事件。
- 只读字段逐项走 HTTP 写入（含 null `latest_msg_destruct_time`）均返回 400 `conversation_field_read_only`；未知/空/超长/越界/无权限/非成员/无效路径返回稳定 400/401/404。
- 交叉字段并发请求（`attached_info` 与 `ex`）由行锁串行，响应版本为 4/5，最终两字段都生效、版本 5、两条 `conversation.changed`（连同此前有效写入共 5 条）。
- 移除成员后旧 epoch 写入 404；重入新 epoch 后旧 epoch 返回 409，新 epoch 写入成功；旧 pin 路由删除后 PUT 返回 404。

## 5. 限制与下一步

- 7.4 不包含 7.5 已读/`read-state`/Redis 当前序号权威上界（`max_seq` 仍取持久化 `rooms.last_seq`）、7.6 清除/隐藏/批量、7.7 保留销毁清理、7.8 内部 pinned/notify/离线候选、7.9 `/v1/sync` 会话片段和完整会话 UI/设置面板。
- `/v1/rooms/{room_id}/read` 仍保留到 7.5；`/v1/rooms` 的 membership pinned/preferences_version 等仍是过渡只读投影，当前写权威已只在 `/v1/conversations`，完整 UI/字段收敛由 7.9/11.7 继续。
- `min_seq/max_seq/group_at_type/last_read_seq/unread_count/hidden/latest_msg_destruct_time` 等不是可写设置；本轮验证的是拒绝写入，不代表相应的最小/最大序号或 @ 派生实现由本轮新增（这些已在 7.3 读取/派生并在 7.5+ 处理边界）。
- 失败测试覆盖输入、只读字段、权限、成员/epoch 冲突和旧路由；未构造 PostgreSQL/Redis 停机、跨服务故障或大规模性能/EXPLAIN 证据。并发覆盖同字段/交叉字段；未把全量并发路径当性能验收。
- 前端只迁移 pin API/ policy/测试，未运行 Electron E2E 或新会话设置 UI；Web typecheck/lint/unit 不能替代 11.7 UI 验收。
- 测试数据保留在隔离 Social Identity/PG；PG 已停止；未触碰 live。7.4 通过不授权提交/推送/归档/部署，也不是最终独立验收。

## 6. 主要文件

- [conversations.rs](../../../../../../syncwave-rust/services/collaboration/src/conversations.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[error.rs](../../../../../../syncwave-rust/services/collaboration/src/error.rs)
- [pin_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/pin_integration.rs)、[conversation_read_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/conversation_read_integration.rs)
- [chat.ts](../../../../../../syncwave-web/src/shared/api/chat.ts)、[chat-policy.mjs](../../../../../../syncwave-web/electron/chat-policy.mjs)、[chat-policy.test.mjs](../../../../../../syncwave-web/tests/chat-policy.test.mjs)、[chat-helpers.mjs](../../../../../../syncwave-web/tests/chat-helpers.mjs)、[security.test.mjs](../../../../../../syncwave-web/tests/security.test.mjs)
- [会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 本轮脚本/原始日志见本目录 `scripts/`、`logs/`。
