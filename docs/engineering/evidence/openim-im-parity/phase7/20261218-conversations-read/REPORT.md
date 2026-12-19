# openim-im-parity Phase 7：会话读面、全量/增量集合与真实多设备回读（任务 7.3）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 7.3。状态：**7.3 会话读面已实现并通过真实依赖自测；7.4-7.9 未实现。** 本轮未提交/推送/归档/部署；未重启或切换 live；未使用 mock/内存替身/SQLite。

关联：[会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现

- 新增 [conversations.rs](../../../../../../syncwave-rust/services/collaboration/src/conversations.rs)：用户会话查询、不透明键集游标、排序/过滤、owner 读取、增量投影和批量 `ex` 更新。HTTP 路由/处理器与内部服务认证路由加入 [http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)。
- 公开读面：`GET /v1/conversations`（`pinned DESC, last_activity_at DESC, room_id DESC`；默认 50、范围 1..200；`type/pinned/notify` 过滤；`next_cursor`/`has_more`）、`/all`、`/ids`、`/changes`、`/{room_id}`。游标绑定调用者用户，非法/跨用户/超前控制序号返回标准错误；未知/非成员会话返回 `404 conversation_not_found`。
- owner 读面：`GET /internal/v1/users/{user_id}/conversations`（分页、含隐藏）与 `/ids`，位于 realtime service-token 路由组；用户 access token 不能访问（实测 401）。
- `ConversationView` 读取 0011 成员设置字段，并从真实 `messages` 事实派生 `unread_count`、`group_at_type`（群 @all/@me 位）和 `latest_message`；`latest_message` 对象只含冻结契约的 10 个字段。`hidden` 读取 0011 字段并受当前消息上界恢复条件约束。`max_seq` 目前取持久化 `rooms.last_seq`；Redis 当前序号权威上界与 read-state 归 7.5（见限制）。
- `POST /v1/conversations/update-all`：按用户 active 成员行排序锁，更新 `ex`、递增受影响行的 `preferences_version`，在同一事务写 `conversation.changed`；返回 `updated_count/unchanged_count` 且不触碰其他用户。`/v1/sync` 的 room 控制页只投影 `room.added/room.removed`，不把 `conversation.changed` 泄漏为房间控制事件；对应过滤在 [sync.rs](../../../../../../syncwave-rust/services/collaboration/src/sync.rs)。
- 新增 `ServiceError::ConversationNotFound` 与 `ApiError::conversation_not_found` 映射；未修改 0001-0011 迁移和 schema。
- 更新 [会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)（7.3 勾选）、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md) 与 [会话服务 README](../../../../../../syncwave-rust/services/collaboration/README.md)。

## 2. 真实环境

- 运行环境：真实 Rust 测试进程 + 真实 PostgreSQL 17（迁移 0011 的隔离 `syncwave_collaboration`）+ 正在运行的隔离 Social Moments 栈提供的真实 Identity/Redis/NATS/Files。测试容器在 `syncwave-social-it_default` 网络，`SYNCWAVE_POSTGRES_URL` 临时指向隔离 PG 的 runtime 角色 URL；未指向 Social 的 Collaboration 数据。
- 隔离 PG 原为停止状态，本轮为其启动并临时接入 Social 网络，全部完成后已断网并停止。未操作/重启/切换 live；live `syncwave-s1-*` 保持停止。原有 `syncwave-jw` Redis/NATS/Identity 容器在本轮无法启动（临时 entry 脚本/`NATS_SOCIAL_PASSWORD`/Identity token 配置缺失，属于外部环境清理残留），因此使用仍在运行的真实 Social 栈依赖；未使用替身或固定成功。详见 [environment.log](logs/environment.log)。
- 测试在真实隔离 Social Identity 注册了新的随机用户，并在隔离 PG 写入测试房间/成员/消息 fixture；这些是真实数据库行，未清理或写入 live。
- 真实身份双设备：同一用户经 Identity 两次真实登录，使用两个 access token 分别读取与会话排序结果。测试中 pin 使用当前仍存在的过渡 `/v1/rooms/{room_id}/pin`；最终设置入口在 7.4 替换。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| `conversation_read_integration`（真实 Identity/Redis/NATS/Files + 真实 PG 0011） | **1 passed / 0 failed**：双设备排序/pin、分页/游标、all/ids、owner、update-all、changes、种子消息派生 unread/groupAt/latest、非法输入/非成员/用户 token 拒绝内部 owner、sync 控制页过滤 | [cargo-conversation-read.log](logs/cargo-conversation-read.log) |
| `pin_integration` 回归 | **3 passed / 0 failed** | [cargo-pin-regression.log](logs/cargo-pin-regression.log) |
| `sync_v5_integration` 回归 | **5 passed / 0 failed** | [cargo-sync-v5-regression.log](logs/cargo-sync-v5-regression.log) |
| 静态检查 | `cargo check --workspace --locked`、`cargo fmt --all -- --check` 均 exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| OpenSpec | 两个 change strict valid；进度 **49/126**（remaining 77，task_id=56 done=true，7.3 已勾选，7.4-7.9 未勾选） | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| 证据一致性检查 | **13/13** | [conversation-read-evidence-check.log](logs/conversation-read-evidence-check.log) |
| Markdown 相对链接 | **2176 条全部存在（85 个文件）** | [links-check.log](logs/links-check.log) |
| Git/工作树/证据哈希 | HEAD/分支、目标文件状态与 SHA-256 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

测试覆盖的边界：未置顶房间按时间倒序、置顶优先于时间、游标跨页、`all` 与 `ids` 顺序一致、type/pinned/notify 过滤、双设备看到相同页、owner 分页读取、内部 route 的用户 token 拒绝、update-all 只改当前用户且版本/事件正确、重复 update-all 为 no-op、`changes` 游标推进与空页、种子持久消息派生 2 条未读、群 @all 位、最新消息 10 字段形状、sync 控制页不泄漏 `conversation.changed`。非法 `cursor`/`limit=201`/未知 query 均返回 400，非成员详情返回 404，用户 token 调 owner 返回 401。owner 查询实现传入含隐藏语义，但本轮没有构造隐藏行，因此不把隐藏读面记作已执行验证。

开发过程注记：首轮新集成测试因把未置顶房间的期望顺序写反（将较旧的 group 期望排在较新的 direct 之前）失败一次；核对真实 `last_activity_at` 后只修正测试断言，产品排序查询未改变，最终重跑 1/1。首轮原始输出未作为最终日志保留；最终日志为修复后的重跑。

## 4. 限制与下一步

- 7.3 之外的 7.4 设置写入/本人/权限/范围校验、7.5 已读与 Redis 当前序号上界、7.6 清除/隐藏/删除/批量、7.7 保留销毁、7.8 内部不通知/置顶集合/离线候选、7.9 `/v1/sync` v5 会话片段与真实 UI 仍未实现；旧 room pin/read 仅在对应任务完成前过渡存在。
- `ConversationView.max_seq` 当前是持久化 `rooms.last_seq`；Redis 中已接受但尚未持久化的当前序号上界、read-state 查询/已读写入和多端单调归 7.5，不能把本报告当作 7.5 最大序号权威已完成。
- 测试的持久消息为直接写入真实 PostgreSQL 的 fixture 行（验证读投影 SQL 与当前消息事实），没有经过消息发送/Worker/Outbox 的端到端生产路径；消息发送链路由既有消息测试另行覆盖，本轮不重复宣称。
- 失败测试覆盖非法输入、非成员和内部鉴权；本轮没有构造 PostgreSQL/Redis 停机下的读接口失败注入、并发 update-all 竞争或大规模 `all`/性能采样；这些在相关任务/性能验收中仍需真实证据。`all`/`ids` 使用全量查询，尚未用代表性规模证明性能。
- 真实环境使用了 Social Moments 的 Identity/Redis/NATS/Files，而非原先故障的 `syncwave-jw` 同名容器；隔离 PG 已停止，测试用户/fixture 数据保留在隔离依赖中；未触碰 live。
- 这是实现者自测，不是未参与实现的独立验收；7.3 完成勾选不代表后续任务、整体验收或生产就绪。

## 5. 主要文件

- [conversations.rs](../../../../../../syncwave-rust/services/collaboration/src/conversations.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[sync.rs](../../../../../../syncwave-rust/services/collaboration/src/sync.rs)、[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[error.rs](../../../../../../syncwave-rust/services/collaboration/src/error.rs)
- [conversation_read_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/conversation_read_integration.rs)
- [会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 本轮脚本/原始日志见本目录 `scripts/`、`logs/`。
