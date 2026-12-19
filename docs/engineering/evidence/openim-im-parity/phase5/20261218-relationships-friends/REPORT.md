# openim-im-parity Phase 5：好友读面/快照增量（任务 5.4）

日期：2026-12-18（Asia/Shanghai；命令日志为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 5.4。状态：**好友列表/指定/ID/`isFriend`/changes 已按 5.1 契约实现，真实 PostgreSQL/Identity 的非 block 回归 5/5 与游标单测 1/1 通过；完整 contacts 套件仍因既有 live msgtransfer 旧 schema 失败 1 项，5.5-5.8 与 UI 未完成，本文不是最终独立验收声明**。

关联：[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[任务 5.1 证据](../20261218-relationships-contract/REPORT.md)、[任务 5.2 证据](../20261218-relationships-migration/REPORT.md)、[任务 5.3 证据](../20261218-relationships-requests/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与变更

- 新增只读接口：
  - `GET /v1/contacts`：本人当前好友分页，按 `created_at DESC, user_id DESC`，返回 `{items:[FriendView],has_more,next_cursor}`；`FriendView` 只有 `user_id/remark/created_at`，不复制公开资料。
  - `GET /v1/contacts/ids`：在 `REPEATABLE READ READ ONLY` 同一读快照中读取升序好友 ID 与 owner 版本，返回 `{friend_ids,snapshot_cursor}`；无版本行时游标为 `"0"`。
  - `GET /v1/contacts/changes`：只读本人 `friend` 关系日志，`cursor` 是十进制 `change_seq`（省略/0 从 0 起）、按 `change_seq ASC`、支持 limit/keyset；返回 `{items:[FriendChange],has_more,next_cursor}`。非空 items 即使 `has_more=false` 也返回最后一条 `change_seq` 作为 `next_cursor`，空 items 返回 `null`。
  - `GET /v1/contacts/{user_id}`：仅当前好友可见，非好友（含已解除/被忽略）统一 `404 contact_not_found`；不调用 Identity 暴露存在性。
  - `GET /v1/contacts/{user_id}/is-friend`：仅返回当前调用者与目标是否好友，`{"is_friend":bool}`，不返回 block 状态；ids/detail/is-friend 均拒绝查询参数。
- 读取实现位于 `services/collaboration/src/contacts.rs`，路由位于 `http.rs`；新增 `contact_not_found` 服务错误到 API 映射。
- 为使 `GET /v1/contacts/changes` 在已有写路径下保持增量正确，提前补齐现有关系操作的 friend 日志生产者：
  - 接受申请/反向 pending 收敛：实际新建好友时两位 owner 各 `friend insert`（5.3 已有逻辑，本轮纳入好友集合验证）；
  - 设置/清除备注：仅实际值变化时当前 owner 一条 `friend update`，`remark` 为事件后的快照；同值或清除不存在的备注不写事件/版本；
  - 解除好友：实际删除好友时两位 owner 各 `friend delete`；
  - 拉黑：若实际删除好友，双方 owner 各 `friend delete`；`block` 自身的 insert/delete 事件和黑名单读面仍留给 5.6，不在本轮冒充完成。
- 测试：在真实 PG/Identity 的 `contacts_integration` 新增好友读面测试和完整 change lifecycle 测试；将通用游标单测更新为关系游标；新增同一快照/重启式新 app 实例续读、无效游标与真实数据库不可达（503）负向。
- 本轮无数据库迁移、无 `/v1/sync` v5、无前端口/Electron allowlist 变更；未重启/切换 live 服务。

## 2. API 行为与校验

- **`GET /v1/contacts`**：`cursor` 为 `hex("<unix_micros>:<user_id>")`，`limit` 默认 50、范围 1..100；严格 keyset 降序比较 `(created_at,user_id)`。未知字段、重复参数、空/非法 cursor、limit 越界返回 `400 invalid_request`/`invalid_cursor`。空结果返回 `has_more=false,next_cursor=null`。
- **`GET /v1/contacts/ids`**：不接受任何查询参数；在同一个 repeatable-read 只读事务中读 `relationship_versions` 的 `change_seq` 与 `friendships` 的当前 ID，返回 ID 升序；数据库故障返回 `503 dependency_unavailable`，不返回伪空 IDs/伪 0 游标。
- **`GET /v1/contacts/changes`**：cursor 只接受非负十进制字符串；`"0"`/省略从 0 起，非数字、负数、空串、溢出返回 `400 invalid_cursor`；limit 越界/未知或重复字段返回 `400 invalid_request`。只返回 `relation='friend'` 且 `owner_id=当前用户` 的事件；每页按 `change_seq ASC`。
- **`GET /v1/contacts/{user_id}` / `/is-friend`**：路径 ID 必须为正 Snowflake，非法返回 `400 invalid_request`；非好友的详情统一 `404 contact_not_found`；`is-friend` 对非好友/不存在用户返回 `false`（不探测 Identity）；额外查询参数返回 `400 invalid_request`。
- 所有接口挂载既有外部认证中间件，未认证/撤销会话按现有统一错误返回；不存在服务 token 或管理员越权读取关系集合的入口。

## 3. 快照、增量与写路径

- owner 版本/日志写入使用 pair advisory lock + 同事务 upsert `relationship_versions` + append `relationship_changes`；双方写入按 unordered pair 的 low/high 顺序执行。接受/解除/拉黑、备注更新与关系状态同事务提交，任何失败不会留下半关系或半日志。
- 新增的 friend 日志类型：接受/反向 `insert`；实际变化的备注 `update`；解除好友/拉黑删除好友 `delete`。插入/更新/删除的 `FriendChange.created_at` 都来自当前（或被删除）好友关系的 `friendships.created_at`，`occurred_at` 来自日志写入时间；`FriendChange.remark` 对 insert/delete 为 `null`，对 update 为新备注/清除后的 `null`。
- 幂等/同值语义：重复同方向申请不新建；同值备注不递增版本、不写日志；重复解除好友（无关系行）不写日志；拉黑已有好友会写双方删除日志，解除拉黑不恢复好友也不产生 friend 事件。
- `/ids` 的 `snapshot_cursor` 与当前好友 ID 在同一快照读取；客户端从该游标续读 `/changes` 不漏接后续 insert/update/delete。历史遗留好友无回填 insert 事件，完整快照仍从 `/ids` 获取；这是 5.2 已冻结的无回填边界。

## 4. 真实 PostgreSQL/Identity 验证

| 验证 | 结果 | 原始日志 |
|---|---|---|
| 非 block `contacts_integration` | **5/5 passed**：既有申请状态机、5.3 申请查询/并发用例、新好友读面用例、新 friend changes lifecycle 用例 | [cargo-test-contacts-friends-scope.log](logs/cargo-test-contacts-friends-scope.log) |
| 通用关系游标单测 | **1/1 passed**：hex micros:id 往返、非法 hex/缺分隔符/legacy UUID/非法时间拒绝 | [cargo-test-contacts-cursor-unit.log](logs/cargo-test-contacts-cursor-unit.log) |
| 完整 `contacts_integration`（失败保留） | **5 passed / 1 failed**：仅既有 `block_semantics...` 消息历史断言失败 | [cargo-test-contacts-integration.log](logs/cargo-test-contacts-integration.log)、[cargo-test-contacts-block-only.log](logs/cargo-test-contacts-block-only.log) |
| 失败原因核实 | live msgtransfer 本轮继续记录 `message_seq_poison reason=unsupported_schema`（01:33–01:34 UTC）；live 容器仍是 2026-12-17 启动产物，任务 3.7 live cutover 未执行 | [live-msgtransfer-poison.log](logs/live-msgtransfer-poison.log) |
| `cargo fmt --all -- --check` | exit 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| `cargo check --workspace --locked` | exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| `cargo clippy -p syncwave-collaboration --features integration --all-targets --locked -- -D warnings` | **exit 101（既有 lint 失败，不列为通过）**：lib 16 项、lib test 18 项，均在未改动的既有 message worker/service 代码 | [cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |
| OpenSpec strict / 进度 | 两个 change 均 valid；**30/126**（remaining 96，task_id=38 done=true） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-progress.log](logs/openspec-progress.log) |
| 链接/收口 | 详见 links-check.log、git-revision.log、worktree-status.log、artifact-sha256.txt | [links-check.log](logs/links-check.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

新增测试说明：

- `friend_queries_ids_detail_and_privacy_are_real`：真实注册 6 个 Identity 用户；接受 4 个好友、写入两条私有备注后，使用真实 PG 对照校验 `/contacts` 完整列表与两页 keyset、`/ids` 升序与 owner 版本游标、详情字段与 owner-only 备注、`is-friend`、非好友 404、无资料副本、未认证 401 以及全部非法查询/游标/limit 负向。
- `friend_changes_snapshots_restart_and_event_lifecycle_are_real`：从空快照开始，真实接受 B/C 建友，写入/重复/清除备注、幂等解除 C、拉黑删除 B、解除拉黑不恢复、重新添加 B；用 limit=2 分页读取 A 的 7 条 friend 事件（insert/insert/update/update/delete/delete/insert），核对 owner 序列、事件字段、created_at 语义、同值不事件、解除/拉黑/重加收敛、B/C 各自 owner feed（3/2 条）。从快照游标应用增量得到与最终 `/ids` 一致的 `[B]`；重启式新 app 实例从 DB 续读一致。另用真实不可达 PostgreSQL 连接验证 `/ids` 返回 503 而不是空集合，随后恢复原 app 重读成功。
- 5.3/5.4 的新增测试不含消息发送；既有 block 历史用例仍依赖 live msgtransfer，详见 §6。

## 5. 验收映射与剩余边界

- **REL-FRIEND-01**：读接口/排序/分页/ID/isFriend/详情/私有备注与解除后的立即变化由两个新用例覆盖；不返回公开资料副本；客户端后续按 ID 读 Identity 资料是 11.x/5.7 的 UI 消费逻辑。
- **REL-FRIEND-02**：insert/update/delete、同值无事件、删除与重新加好友、拉黑删除好友、`/ids` 快照游标、`/changes` 升序/分页/`next_cursor`、跨 owner 隔离均有真实 PG 断言；当前 friend 集合写路径已覆盖 insert/update/delete。批量导入/更新事件仍属 5.5，block 自身事件仍属 5.6。
- **REL-FRIEND-03**：列表/ID/详情/isFriend/changes 只限本人或当前好友；非好友统一 404；未认证 401；不调用 Identity 枚举不存在目标；撤销会话后的真实 401 回归留 5.8/4.10。
- **REL-FRIEND-04**：分页 limit/cursor、未知/重复查询、空页/终页、非法 limit、cursor 负向、`/ids` store 故障 503、恢复后重读均覆盖；客户端依赖失败时保留旧集合/不提前出完整状态属 UI/同步验收（5.7/5.8）。
- **REL-FRIEND-05**：指定好友、非好友 `contact_not_found`、无资料副本、重复查询幂等均已断言；列表顺序对照真实 PG 的 `created_at DESC,user_id DESC` 排序；未单独构造 created_at 完全并列夹具，tie-breaker 逻辑由同一 keyset/DB 查询覆盖。
- **REL-FRIEND-06**：同一 REPEATABLE READ 快照/快照+增量交接的顺序测试与读失败测试已覆盖；在读取与后续重试之间注入真实并发 insert/delete/remark 的 p95/竞争窗口由 5.8 专项承担，本轮不冒充已完成。
- **未覆盖（5.5-5.8/UI）**：BLOCK/REMARK/BATCH 的完整读面、批量端点/Identity 管理员前置、`/blocks` 查询、block 自身版本事件、`/v1/sync` v5 关系片段、真实双设备/故障/性能/Electron、以及 live msgtransfer v2 cutover。

## 6. 既有环境回归失败（必须显式保留）

完整 `contacts_integration` 运行结果为 **5 passed / 1 failed**。失败的是既有 `block_semantics_are_atomic_private_and_history_preserving`，在真实消息发送后统计 direct 房间的 messages/room_events/outbox 仍得到 `(0,0,0)`。本轮再次捕获 live `syncwave-s1-msgtransfer-app` 的 `message_seq_poison reason=unsupported_schema`（01:33–01:34 UTC）；live worker 启动于 2026-12-17T16:36，早于任务 3.7 的 v2 事件切换，本轮未重启/切换 live，故该失败不是本轮好友读面或 friend 日志代码造成。不能把非 block 的 5/5 写成完整套件通过；该既有阻断继续保留给 live cutover 或测试专用 worker harness。

## 7. 边界、依赖与未完成事项

- 本轮无迁移、无 sync v5、无前端 Surface；5.1/5.2/5.3 及 4.1-4.8 冻结证据与 manifest 未改写；未提交/推送/归档/部署；live 容器未重启/切换。
- 5.5 仍需实现批量导入/批量备注更新、Identity 平台管理员内部校验前置及完整备注/解除好友回归；5.6 仍需黑名单读面、block insert/delete 日志与原子语义；5.7 仍需 `/v1/sync` v5 关系片段（依赖 2.4/2.5，当前同步仍 v4）；5.8 仍需真实并发/隐私/故障/前端契约。
- 任务 4.9/4.10 仍受 sync v5 未实现阻断；任务 3.9 的 64 KiB 内容 + 256 KiB NATS 上限问题与 live msgtransfer cutover 仍开放。测试真实创建的新 Identity 用户、好友/备注/拉黑与日志作为测试 fixture 留存，未触碰历史 12 个 `ccb` 用户或 Round 22 Push fixture。

## 8. 结论

任务 5.4 已实现好友列表、指定好友、好友 ID、`isFriend` 和 friend changes 的读面；补齐接受/备注/解除/拉黑删除好友的 friend 日志生产者，真实 PostgreSQL/Identity 非 block 回归 5/5、游标单测 1/1、快照续读、重启式新 app 实例、503 故障后恢复均通过。完整 contacts 套件仍保留 1 个既有 live msgtransfer schema 失败（block 历史用例），本轮未切换 live，故不能宣称完整非消息回归通过。OpenSpec 进度 **30/126**；5.5-5.8、4.9/4.10、UI 与最终独立验收仍未完成。

## 9. 证据文件

- 代码：[contacts.rs](../../../../../../syncwave-rust/services/collaboration/src/contacts.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[error.rs](../../../../../../syncwave-rust/services/collaboration/src/error.rs)、[contacts_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/contacts_integration.rs)。
- 测试日志：[cargo-test-contacts-friends-scope.log](logs/cargo-test-contacts-friends-scope.log)、[cargo-test-contacts-cursor-unit.log](logs/cargo-test-contacts-cursor-unit.log)、[cargo-test-contacts-integration.log](logs/cargo-test-contacts-integration.log)、[cargo-test-contacts-block-only.log](logs/cargo-test-contacts-block-only.log)、[live-msgtransfer-poison.log](logs/live-msgtransfer-poison.log)。
- 质量/收口：[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
- 运行脚本：[run-collaboration-cargo.sh](logs/run-collaboration-cargo.sh)、[run-collaboration-logged.sh](logs/run-collaboration-logged.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-live-msgtransfer-poison.sh](logs/collect-live-msgtransfer-poison.sh)、[capture.js](logs/capture.js)、[check-links.js](logs/check-links.js)。
