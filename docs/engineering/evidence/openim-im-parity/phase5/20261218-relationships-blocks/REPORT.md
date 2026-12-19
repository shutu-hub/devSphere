# openim-im-parity Phase 5：黑名单读面、block 事件与原子/并发语义（任务 5.6）

日期：2026-12-18（Asia/Shanghai；命令日志为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 5.6。状态：**黑名单分页/指定/全量/增量、block 自身事件、原子清理、隐私与并发基础测试已实现；真实 PG 非消息回归 7/7 通过；完整 contacts 的既有 live msgtransfer 消息历史用例仍失败 1 项；5.7-5.8 与 UI 未完成，本文不是最终独立验收声明**。

关联：[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[任务 5.5 证据](../20261218-relationships-batch/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与变更

- 新增黑名单只读端点：
  - `GET /v1/contacts/blocks`：仅本人黑名单，`cursor`/`limit`，按 `created_at DESC, blocked_id DESC` 分页，返回 `{items:[BlockView],has_more,next_cursor}`。
  - `GET /v1/contacts/blocks/ids`：`REPEATABLE READ READ ONLY` 同一读快照中读取升序 `blocked_user_ids` 和该 owner 的 `relationship_versions.change_seq` 作为 `snapshot_cursor`；数据库故障映射为 `503 dependency_unavailable`。
  - `GET /v1/contacts/blocks/changes`：十进制 `change_seq` 游标，按升序只返回本人 `block insert/delete` 事件，返回 `{items:[BlockChange],has_more,next_cursor}`。
  - `GET /v1/contacts/blocks/{user_id}`：仅本人黑名单，返回 `{user_id,created_at}`；未拉黑返回 `404 block_not_found`，不反查他人黑名单。
- block 写入继续使用 `PUT/DELETE /v1/contacts/blocks/{user_id}`，新增 block 自身事件：
  - 拉黑实际插入黑名单行时写 owner `block insert`；若原有好友关系则同时对称删除好友、清双方备注、终结 same-pair pending，并继续写双方 `friend delete`；重复拉黑不写 block insert、不增版本。
  - 解除拉黑实际删除黑名单行时写 owner `block delete`；重复解除不写事件；不恢复好友、备注或 pending。
  - block 写路径先获取 pair advisory lock，再按 owner ID 升序预锁/创建版本行，之后再写关系与事件；block insert 与 friend delete 处于同一事务。
- 新增 `404 block_not_found` 稳定错误映射；block 读写端点拒绝未知 query（含 `owner_user_id`）与非法分页/游标参数。
- 修复关系 changes 的两个读取查询：`ORDER BY` 改用 `relationship_changes.change_seq` 数值列，避免两位以上 `change_seq` 被 `change_seq::text` 输出别名按文本排序（例如 `10` 排在 `2` 前）；新增测试覆盖两位数字序号。
- 本轮无数据库迁移、无 `/v1/sync` v5、无前端/Electron 变更；未重启/切换 live 服务，未提交/推送/归档/部署。

## 2. API、权限与隐私行为

- 所有 `/v1/contacts/blocks*` 查询绑定外部认证用户；未认证或 service token 访问 401。查询不接受 `owner_user_id`、未知 query 或重复/非法 `cursor`/`limit`：未知字段/limit 越界 400 `invalid_request`，非法或越界游标 400 `invalid_cursor`。
- 分页使用 `hex("<unix_micros>:<id>")` 不透明游标、严格 keyset 与尾元素续页；`has_more=false` 时列表 `next_cursor=null`。`/blocks/changes` 的 `next_cursor` 为最后一条事件的十进制 `change_seq`（空页为 null），供安全续读。
- 黑名单列表仅返回 `user_id` 与 `created_at` 两个字段，不复制昵称/头像等公开资料。`/blocks/{user_id}` 不存在于 owner 黑名单时统一 `404 block_not_found`；B 查询 A 的黑名单得到空列表，查询 A 的指定 block 得到 `block_not_found`，无法反显“被谁拉黑”。
- `A` 拉黑 `B` 后，B 的 block 列表/IDs/changes 为空，B 尝试向 A 发起好友申请得到通用 `403 friend_request_unavailable`，不产生 pending；B 仍能读取既有 direct 房间历史端点（本轮房间无持久化消息，见 §6 的 live 限制），既有 direct/群房间与 active 成员保持。
- 解除拉黑后不恢复好友/备注/pending；B 可重新发起好友申请，只有随后被接受才会产生新的 friend insert 事件。

## 3. 事件、版本与锁序

- 版本行锁按 pair lock → owner ID 升序进行；`block_user` 先在同一事务内判断 owner block/好友是否存在，再预锁涉及 owner 的版本行。`block insert` 使用被插入行的 `created_at` 作为 `BlockChange.created_at`，`block delete` 使用被删除 block 的原始 `created_at`；`occurred_at` 来自日志写入时间。
- 拉黑好友时 A 的 owner 版本一次事务增加 2（block insert + friend delete），B 增加 1（friend delete），B 的 block changes 为空；拉黑非好友只增加 block insert。重复 block/解除不增加版本或事件。
- 解除拉黑只删除 owner 的 block 行并写一条 owner `block delete`；不修改好友、双方备注、pending、房间与消息。
- 修复 changes 排序后，`/v1/contacts/changes` 和 `/v1/contacts/blocks/changes` 都按数值 `change_seq ASC` 返回；`/v1/contacts/blocks/ids` 的 `snapshot_cursor` 与后续 `/blocks/changes?cursor=...` 可无漏接地观察到快照后的 block 删除事件。
- 真实并发测试在同一 pair 上竞争 `block` 与 `accept`、`remove friend`、发送申请、`unblock`：终态分别为“block 存在且无好友/无 pending”、删除事件唯一、发送申请被拒或 pending 终结、block 行与 block insert/delete 事件数量一致；所有结果均在超时设置内完成且无半状态。完整超高并发/数据库故障注入/资源预算仍由 5.8 承担。

## 4. 真实 PostgreSQL/Identity 验证

| 验证 | 结果 | 原始日志 |
|---|---|---|
| 非 block `contacts_integration` | **7/7 passed**：既有申请/查询/并发/好友读面/friend changes 5 项 + 新黑名单读面/事件/隐私/幂等/门禁用例 + 新并发竞争用例 | [cargo-test-contacts-nonblock.log](logs/cargo-test-contacts-nonblock.log) |
| 新黑名单读面/事件/隐私用例 | **1/1 passed**：分页/快照/删除增量、block insert/delete、重复操作无事件、pending 终结、隐私、房间成员保留、blocked 新消息拒绝无副作用、503 存储故障 | [cargo-test-block-new.log](logs/cargo-test-block-new.log) |
| 新黑名单并发用例 | **1/1 passed**：block 对 accept/remove/request/unblock 四种竞争终态核对 | [cargo-test-block-concurrent.log](logs/cargo-test-block-concurrent.log) |
| 完整 `contacts_integration`（失败保留） | **7 passed / 1 failed**：原 `block_semantics_are_atomic_private_and_history_preserving` 的消息历史断言失败，其余全部通过 | [cargo-test-contacts-full.log](logs/cargo-test-contacts-full.log) |
| 任务 5.5 批量/管理员回归 | **1/1 passed** | [cargo-test-batch-regression.log](logs/cargo-test-batch-regression.log) |
| 关系游标单测 | **1/1 passed** | [cargo-test-contacts-cursor-unit.log](logs/cargo-test-contacts-cursor-unit.log) |
| `cargo fmt --all -- --check` | exit 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| `cargo check --workspace --locked` | exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| Collaboration clippy（`--features integration --all-targets -D warnings`） | **exit 101（既有 lint 失败，不列为通过）**：lib 16 / lib test 18 项，均在未改动的 message accept/persist/transfer/worker/config/service 代码；新增 contacts 测试在允许既有 lint 分类后 exit 0 | [cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[cargo-clippy-contacts-new-tests.log](logs/cargo-clippy-contacts-new-tests.log) |
| live msgtransfer 失败核实 | 02:32 UTC 捕获近 2 小时 `message_seq_poison reason=unsupported_schema` 18 条，含 02:27 UTC 本套件发送后的 3 条；live worker 仍是 2026-12-17 启动产物 | [live-msgtransfer-poison.log](logs/live-msgtransfer-poison.log) |
| OpenSpec strict / 进度 | 两个 change 均 valid；**32/126**（remaining 94，task_id=40 done=true） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-progress.log](logs/openspec-progress.log) |
| 链接/收口 | 相对链接检查通过；详见 links-check.log、git-revision.log、worktree-status.log、artifact-sha256.txt | [links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 5. 测试说明

- `block_reads_events_privacy_and_unblock_are_real`：A/B 好友 + 双向备注 + direct/群房间，A 分别拉黑 B（好友）、D/E（pending 终结）、F（非好友）并重复拉黑 B；核对 block 列表字段与 DB 排序、`/ids` 快照游标、`/blocks/changes` 四位数字序号与分页、block insert/delete 事件的 `created_at`、owner 版本增量、B 的 block 读面为空、B 申请得到通用拒绝、房间成员保留、blocked 新消息被拒且 messages/room_events/outbox 无副作用；解除全部 block 后快照后增量观察到 4 条 delete、重复解除无事件、未恢复好友/备注、D/E pending 终态保持，并重新申请/接受 B 后验证 `/v1/contacts/changes` 在两位数字序号下仍按数值排序。另用不可达 PostgreSQL 验证 `/v1/contacts/blocks/ids` 返回 503 而不是空集合。
- `block_concurrent_transitions_and_event_consistency_are_real`：真实注册 8 个用户，分别对 A/B（pending 后 block vs accept）、C/D（好友后 block vs remove）、E/F（好友关系不存在的 block vs 发起申请）、G/H（block vs unblock）进行真实并发任务；每个 pair 均在 20s 超时内完成，核对终态 block/好友/备注/pending 与 owner block/friend 事件数量，验证无死锁、无重复删除事件、无半状态。
- 现有 `friend_changes...` 用例在 block 事件加入后继续通过；新增两位数字序号断言覆盖修复的排序缺陷。

## 6. 既有环境回归失败与消息历史边界

完整 `contacts_integration` 为 **7 passed / 1 failed**。失败仍是既有 `block_semantics_are_atomic_private_and_history_preserving`：测试在发送消息后查询 direct 房间的 `messages/room_events/outbox` 得到 `(0,0,0)`，期望 `(1,1,1)`。本轮在 02:27 UTC 再次触发 live `syncwave-s1-msgtransfer-app` 的 `message_seq_poison reason=unsupported_schema`，02:32 UTC 捕获近 2 小时 18 条；live worker 启动于 2026-12-17T16:36，早于任务 3.7 的 v2 事件 cutover。未重启/切换 live，因此：

- `contacts_integration` 的完整消息历史断言没有通过；不能把 7/7 非消息回归写成完整套件通过。
- 本轮验证了 block 后 direct/群房间与 active 成员不删除、历史读取端点仍可访问、blocked 新消息键被拒且无 messages/room_events/outbox 副作用；**写入并持久化消息后的旧消息内容历史不在本任务可验证范围**。
- 该失败是既有 live 环境前置，不是黑名单读面/事件代码导致的；后续需要受控 live cutover 或测试专用真实 worker harness。

## 7. 验收映射与未完成项

- **REL-BLOCK-01**：当前好友 block 的 block insert、双 owner friend delete、好友/备注删除、pending 终结、block 列表/changes/指定查询、B 的 block 读面隐藏、房间/成员保留和 blocked 消息门禁均覆盖；旧消息内容历史受 §6 live 限制。
- **REL-BLOCK-02**：解除仅删除 owner block、重复解除不增版本/事件、不恢复好友/备注/pending、block 列表/IDs/changes 正确、未拉黑 `block_not_found` 均覆盖。
- **REL-BLOCK-03**：黑名单分页 keyset、ID 快照与 owner 版本游标、changes 数值升序与分页、空页/终页、非法 cursor/limit、owner-only 隔离均覆盖。
- **REL-BLOCK-04**：B 无法读取 A 的 block 列表/ID/changes/指定对象，申请得到通用不可用且无 pending；`owner_user_id` 等未知参数被拒绝；服务 token/匿名 401；平台管理员导入的 block 行拒绝对 5.5 批量测试覆盖。
- **REL-BLOCK-05**：真实 block 对 accept/remove/request/unblock 的并发终态、重复操作幂等、锁超时与事件计数已覆盖；更完整压力/故障注入/资源预算仍留 5.8。
- **未完成**：5.7 `/v1/sync` v5 关系片段（依赖 2.4/2.5，当前同步仍 v4）；5.8 剩余的真实并发/数据库故障/隐私/前端关联数据契约；4.9/4.10 继续受 sync v5 阻断；live msgtransfer 与 Identity 新接口的受控切换/部署未执行。

## 8. 边界与结论

- 本轮无迁移、无 sync v5、无前端/Electron、无提交/推送/归档/部署；未重启/切换 live 容器。未改动 5.1-5.5 的证据目录/REPORT/manifest；新增测试继续复用真实 PostgreSQL/Identity/Redis 依赖和真实 Collaboration router，测试创建的新用户/关系 fixture 留存。
- 任务 5.6 的代码实现与可执行的真实 PG 非消息回归完成：非 block contacts **7/7**、新 block 用例 **1/1**、并发用例 **1/1**、批量回归 **1/1**、游标单测 **1/1**；fmt/workspace check 通过，Identity 代码未改动；Collaboration 全量 clippy 仍保留既有 message worker/service lint 失败。完整 contacts 保留 1 个 live msgtransfer 旧 schema 的既有失败。OpenSpec 进度 **32/126**（remaining 94）；任务 5.7、5.8、UI 与最终独立验收仍未完成。

## 9. 证据文件

- 代码：[contacts.rs](../../../../../../syncwave-rust/services/collaboration/src/contacts.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[error.rs](../../../../../../syncwave-rust/services/collaboration/src/error.rs)、[contacts_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/contacts_integration.rs)。
- 测试日志：[cargo-test-contacts-nonblock.log](logs/cargo-test-contacts-nonblock.log)、[cargo-test-block-new.log](logs/cargo-test-block-new.log)、[cargo-test-block-concurrent.log](logs/cargo-test-block-concurrent.log)、[cargo-test-contacts-full.log](logs/cargo-test-contacts-full.log)、[cargo-test-batch-regression.log](logs/cargo-test-batch-regression.log)、[cargo-test-contacts-cursor-unit.log](logs/cargo-test-contacts-cursor-unit.log)、[live-msgtransfer-poison.log](logs/live-msgtransfer-poison.log)。
- 质量/收口：[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[cargo-clippy-contacts-new-tests.log](logs/cargo-clippy-contacts-new-tests.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
- 运行脚本：[run-collaboration-cargo.sh](logs/run-collaboration-cargo.sh)、[run-collaboration-logged.sh](logs/run-collaboration-logged.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-live-msgtransfer-poison.sh](logs/collect-live-msgtransfer-poison.sh)、[collect-git.js](logs/collect-git.js)、[capture.js](logs/capture.js)、[check-links.js](logs/check-links.js)。
