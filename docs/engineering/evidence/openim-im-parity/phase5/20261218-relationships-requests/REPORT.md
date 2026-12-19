# openim-im-parity Phase 5：好友申请查询/生命周期（任务 5.3）

日期：2026-12-18（Asia/Shanghai；命令日志为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 5.3。状态：**好友申请查询/计数/指定与生命周期按 5.1 契约实现，真实 PostgreSQL/Identity 申请范围测试通过；5.4-5.8 与相关 UI 未实现，完整 contacts 回归中的既有 block 历史用例因 live msgtransfer 未切换/旧 schema 拒绝而失败，不是任务 5.3 功能或独立验收通过声明**。

关联：[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[任务 5.1 证据](../20261218-relationships-contract/REPORT.md)、[任务 5.2 证据](../20261218-relationships-migration/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与变更

- 新增好友申请读面：`GET /v1/contacts/requests`、`GET /v1/contacts/requests/count`、`GET /v1/contacts/requests/{request_id}`；保留并复用现有 `POST /v1/contacts/requests`、`accept`、`reject`、`cancel`。
- `src/contacts.rs`：新增请求方向/状态枚举、`FriendRequestListQuery`、列表/计数/详情查询、`created_at DESC,id DESC` keyset 游标（`hex("<unix_micros>:<id>")`）、查询结果/计数响应、游标单测；新增 owner 版本/变更日志写入 helper。
- 接受申请或反向 pending 自动收敛**实际新建好友**时，在同一事务为 unordered pair 的两位 owner 各写一条 `friend insert`（`relationship_versions` 递增、`relationship_changes` 追加，`subject_created_at` 取 `friendships.created_at`）；若不是实际新建、同终态重放、拒绝或取消，不写关系日志。
- `src/http.rs`：注册三个访存 GET 路由及处理函数，方向/状态/对端/limit 采用严格 query 反序列化；count/detail 通过 `RawQuery` 拒绝任何查询参数。错误映射沿用既有 `invalid_request`/`invalid_cursor`/`contact_request_not_found`。
- 测试：扩展现有真实 PostgreSQL/Identity `contacts_integration`，新增申请分页/筛选/隐私用例和并发终态/重复发送用例；新增游标单测。未修改 5.1/5.2 冻结证据、未新增迁移。
- 本轮无前端 Surface 改动：G2-C 仍通过既有 UI 入口，新查询端点尚未登记 Electron IPC allowlist；11.5/UI 工作仍待后续。

## 2. API 行为（按 5.1 契约）

- `GET /v1/contacts/requests`：
  - `direction=incoming|outgoing` 必填；可选 `status=pending|accepted|rejected|cancelled`、`peer_user_id`、`cursor`、`limit`（1..100，默认 50）。
  - 只返回当前调用者收到或发出的行；incoming 用 `target_id`、outgoing 用 `requester_id` 限定，`peer_user_id` 按对应方向映射到对端列。
  - 按 `created_at DESC, id DESC` 排序；当前页最后一行给出 only-if-more 的 `next_cursor`，响应 `{items,has_more,next_cursor}`。
  - 未知/重复/空筛选/非法 ID/非法 limit 返回 `400 invalid_request`；非法十六进制、缺少分隔符、非法秒/ID、legacy UUID 或非法 ID 游标返回 `400 invalid_cursor`。
- `GET /v1/contacts/requests/count`：仅当前调用者收到且 `status='pending'` 的计数，返回 `{"incoming_pending":n}`；任何查询参数返回 `400 invalid_request`。
- `GET /v1/contacts/requests/{request_id}`：requester 或 target 才能读取，返回 `{"request":FriendRequestView}`；不存在或非双方统一 `404 contact_request_not_found`，不返回 403 以暴露他人请求；额外查询参数拒绝。
- 所有成功/错误响应仍使用现有认证中间件；401 由外部 access session 验证统一返回；不提供管理员读取他人关系或关系资料副本的入口。
- 既有发送/接受/拒绝/取消响应保持：发送 `201` 新建 / `200` 幂等；accept `{request,friendship_created}`；reject/cancel 不含 `friendship_created`。

## 3. 关系日志与事务

- 接受：在 pair advisory lock 下条件更新 request 为 accepted、插入 friendships（`ON CONFLICT DO NOTHING RETURNING created_at`），仅在真正插入好友行时写双方 owner 的 friend insert；任何步骤失败整个事务回滚。
- 反向 pending：`POST /requests` 发现对方 pending 时同一事务接受请求、插入好友、写双方 owner 日志；同方向 pending 仍只返回原请求、不新建/不改消息；已好友仍返回 already_friends。
- 并发：申请操作仍以 unordered pair 的 `pg_advisory_xact_lock` 串行化；本任务新增日志写入沿用同一锁和事务，不产生半好友/半日志。拒绝/取消不改变好友集合，因此不写 `relationship_changes`。
- 5.1 契约要求的所有关系写路径日志尚未齐全：5.5（备注/解除好友/批量）与 5.6（黑名单）仍须接入；5.7 才可对外提供 `/changes` 或 v5 增量。5.3 不将增量读接口或同步协议提前开放。

## 4. 真实 PostgreSQL/Identity 验证

| 验证 | 结果 | 原始日志 |
|---|---|---|
| 好友申请范围 `contacts_integration` | **3/3 passed**：`friend_request_state_machine_remarks_privacy_and_sync_are_real`、`friend_request_queries_pagination_permissions_and_counts_are_real`、`friend_request_concurrent_transitions_and_duplicate_sends_are_real`；1 个既有 block 用例被 skip | [cargo-test-contacts-requests-scope.log](logs/cargo-test-contacts-requests-scope.log) |
| 游标单测 | **1/1 passed**：hex micros:id 往返、非法 hex/缺分隔符/legacy UUID/非法时间拒绝 | [cargo-test-contacts-cursor-unit.log](logs/cargo-test-contacts-cursor-unit.log) |
| Identity 不可达 | **1/1 passed**：真实 refused TCP 连接得到安全 `dependency_unavailable`，无 token 泄漏 | [cargo-test-identity-failure.log](logs/cargo-test-identity-failure.log) |
| 完整 `contacts_integration`（参考/失败保留） | **3 passed, 1 failed**：既有 `block_semantics_are_atomic_private_and_history_preserving` 在消息发送后断言历史计数失败 | [cargo-test-contacts-integration.log](logs/cargo-test-contacts-integration.log)、[cargo-test-contacts-block-only.log](logs/cargo-test-contacts-block-only.log) |
| 完整失败原因核实 | live `syncwave-s1-msgtransfer-app` 日志出现 `message_seq_poison reason=unsupported_schema`（shard 12/3/0/2，01:11–01:12 UTC）；live worker 启动于 2026-12-17T16:36，源码已是任务 3.7 的 v2 event envelope；本轮未切换 live | [live-msgtransfer-poison.log](logs/live-msgtransfer-poison.log) |
| `cargo fmt --all -- --check` | exit 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| `cargo check --workspace --locked` | exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| `cargo clippy -p syncwave-collaboration --features integration --all-targets --locked -- -D warnings` | **exit 101（既有 lint 失败，不列为通过）**：lib 16 项、lib test 18 项，均在未改动的既有 message worker/service 代码 | [cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |
| OpenSpec strict / 进度 | `openim-im-parity --strict`、`im-openim-message-pipeline --strict` 均 valid；**29/126**（remaining 97，task_id=37 done=true） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-progress.log](logs/openspec-progress.log) |
| 链接/收口 | 见 links-check.log、git-revision.log、worktree-status.log、artifact-sha256.txt | [links-check.log](logs/links-check.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

测试使用真实 Identity 注册/登录、真实 PostgreSQL runtime；应用装配同时连接真实 Redis/NATS，无 mock、无内存替身、无固定成功结果。新测试每次使用新的 Identity 用户/请求，未触碰历史 12 个 `ccb` 用户或 Round 22 Push fixture。

## 5. 验收用例覆盖映射

- **REL-REQ-01（申请/接受、incoming/outgoing 查询、详情与计数）**：现有状态机用例覆盖发送/接受/拒绝/取消和完整行状态；新增 `friend_request_queries...` 使用真实 A→B、accept 和 B incoming 查询、A outgoing 分页、count 与详情；`friendship_created`/`resolved_at` 与 DB 行断言覆盖。
- **REL-REQ-02（分页、筛选、排序、非法 query/cursor/limit、计数一致）**：新增用例创建 pending/accepted/rejected/cancelled 五条请求，固定 created_at 后验证 `created_at DESC,id DESC`、两页 keyset、`status`/`peer_user_id`/`incoming` 过滤、incoming pending 计数和所有非法查询负向；同时读取 DB 核对计数。
- **REL-REQ-03（反向 pending 收敛、同方向幂等、新请求 ID 不复用）**：现有状态机用例覆盖反向收敛、重复请求不新建、终态后新请求新 ID；新增并发用例并发覆盖反向发送与终态竞争。
- **REL-REQ-04（权限与隐私矩阵）**：现有用例覆盖各操作角色、跨用户 404、block 后通用错误；新增用例验证非双方 GET 404、仅本人方向/计数、未知/重复 query、未认证 401 和响应不含 `friendship_created` 的 reject/cancel 形状。
- **REL-REQ-05（终态冲突、幂等与并发终态）**：现有用例覆盖 accepted 后 reject/cancel 冲突和重复同终态；新增四路并发用例断言 accept/reject/cancel/reverse 恰好一个合法终态、响应矩阵、好友/日志/计数一致。
- **REL-REQ-06（目标不存在、自申请、消息边界）**：现有状态机用例覆盖不存在 user_not_found、自申请/201 字符拒绝/未知字段；新增用例覆盖 200 个 Unicode 字符（emoji）成功与计数增加；现有 generic Identity 不可达测试覆盖真实拒绝连接的稳定 503 路径（不是申请端点专属故障注入；申请写路径的 Identity 故障由其认证前置统一阻断，更细故障注入留 5.8/4.10）。
- **REL-CONC-01/02**：新并发用例同时调度 accept/reject/cancel 与反向发送，断言唯一终态、无两条 pending、无半好友、版本/日志终态一致；独立并发同方向发送断言仅一条 pending 且一 201/一 200。
- **尚未覆盖（后续任务）**：REL-SYNC-01/02/03/04 的 `/v1/sync` v5（依赖 2.4/2.5）；REL-FRIEND/REMARK/BLOCK/BATCH 的关系读面与写日志；REL-FAIL-02/03 的数据库/重启故障；REL-PERF、真实 Electron UI 与跨服务资料展示/性能。

## 6. 既有环境回归失败（必须显式保留）

- 完整 `contacts_integration` 中既有 `block_semantics_are_atomic_private_and_history_preserving` 失败在“消息发送后统计 direct 房间的 messages/room_events/outbox”断言，得到 `(0,0,0)` 而非 `(1,1,1)`。
- 根因证据：live `syncwave-s1-msgtransfer-app` 仍运行 2026-12-17T16:36 启动的旧产物（未执行任务 3.7 的 live v2 event cutover），其日志在申请/消息测试时段出现 `message_seq_poison reason=unsupported_schema`（[live-msgtransfer-poison.log](logs/live-msgtransfer-poison.log)）。当前源码生产者使用 v2 envelope，而 live worker 只认识旧 schema，消息进入 poison/DLQ，未落库。
- 本轮没有修改消息、NATS、live worker 或切换 live；好友申请新测试不发送消息，因此不受该链路影响。不能把申请范围 3/3 说成完整 contacts/message 回归通过；该失败沿任务 3.7/2.3/2.6 的 live cutover 前置留待后续统一受控切换或测试专用 worker harness。

## 7. 边界、依赖与未完成事项

- **5.4-5.8 未实现**：好友列表/指定/ID/`isFriend`/changes/ids、关系变更读面、备注/解除好友/批量、黑名单、`/v1/sync` v5 关系片段与真实 Electron UI 均待后续。
- **4.9/4.10 未完成**：`/v1/sync` 仍为 v4，任务 2.4/2.5 未完成；本轮未修改 sync，也未谎报 v5 多端收敛。
- **批量导入**：仍依赖 Identity 平台管理员内部校验，5.5 前不可启用。
- **环境/证据**：5.1/5.2 与 4.1-4.8 冻结证据/manifest 未被改写；未提交/推送/归档或部署；live 容器未重启/切换。任务 3.9 的 64 KiB 内容 + 256 KiB NATS 上限问题、live msgtransfer v2 cutover 及完整故障/性能/独立验收仍开放。

## 8. 结论

任务 5.3 的申请查询/计数/详情、生命周期和接受/反向收敛后的双方 friend insert 日志已按 5.1 契约实现；真实 PostgreSQL/Identity 的申请范围测试 3/3、游标单测 1/1、Identity 不可达 1/1 通过，并发终态/重复发送/计数一致性经真实依赖验证。完整 contacts 回归仍因既有 live msgtransfer 旧协议 worker 把 v2 消息事件列为 unsupported_schema 而保留 1 个失败（block 历史用例），本轮未切换 live，故任务 5.4-5.8、4.9/4.10、UI 与最终独立验收仍未完成。OpenSpec 进度 **29/126**。

## 9. 证据文件

- 代码：[contacts.rs](../../../../../../syncwave-rust/services/collaboration/src/contacts.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[contacts_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/contacts_integration.rs)。
- 测试日志：[cargo-test-contacts-requests-scope.log](logs/cargo-test-contacts-requests-scope.log)、[cargo-test-contacts-cursor-unit.log](logs/cargo-test-contacts-cursor-unit.log)、[cargo-test-identity-failure.log](logs/cargo-test-identity-failure.log)、[cargo-test-contacts-integration.log](logs/cargo-test-contacts-integration.log)、[cargo-test-contacts-block-only.log](logs/cargo-test-contacts-block-only.log)、[live-msgtransfer-poison.log](logs/live-msgtransfer-poison.log)。
- 质量/收口：[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
- 运行脚本：[run-collaboration-cargo.sh](logs/run-collaboration-cargo.sh)、[run-collaboration-logged.sh](logs/run-collaboration-logged.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-live-msgtransfer-poison.sh](logs/collect-live-msgtransfer-poison.sh)、[capture.js](logs/capture.js)、[check-links.js](logs/check-links.js)。
