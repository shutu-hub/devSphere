# openim-im-parity Phase 6：成员读面、增量与群摘要（任务 6.5）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 6.5。状态：**6.5 成员列表/指定成员/批量/成员 IDs/单群与批量成员增量/成员资料维护/群摘要及 `look_member_info` 策略、`member_acl_version` 全路径维护已实现，真实 PostgreSQL/Identity 集成用例 4/4 通过；6.6-6.11/UI 未实现，`/v1/rooms/group-ids` 与 `/v1/rooms/group-changes` 仍未实现。验证在 live 容器继续停止时于克隆真实数据卷的隔离 PostgreSQL/Redis/NATS + 编译 Identity 栈执行；未重启/切换 live，未使用 mock。**

关联：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[任务 6.4 证据](../20261218-groups-requests/REPORT.md)、[任务 6.3 证据](../20261218-groups-profile/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现范围

- 修改 `syncwave-rust/services/collaboration/src/service.rs` / `src/http.rs` / `src/error.rs`：
  - `RoomMemberView` 增加 `join_source`、`inviter_user_id`、`operator_user_id`、`group_nickname`、`member_ex`、`member_acl_version`、`left_at`；新增 `GroupMemberChangeView`（含 tombstone 的 `left_at`）。所有成员关系投影均不包含 Identity 公开资料副本。
  - 新增 `GET /v1/rooms/{room_id}/members/{user_id}`、`POST /v1/rooms/{room_id}/members/batch`、`GET /v1/rooms/{room_id}/member-ids`、`GET /v1/rooms/{room_id}/members/changes`、`POST /v1/rooms/members/changes`、`PATCH /v1/rooms/{room_id}/members/{user_id}/profile`、`GET /v1/rooms/{room_id}/summary`；成员列表支持 `role` 过滤、稳定 `next_cursor` 和 `member_cursor` 快照起点。
  - `look_member_info=1` 对 group 普通成员拒绝列表/批量/IDs/成员增量/他人详情（`group_member_visibility_forbidden`），本人详情和群摘要仍可用；owner/admin 不受限，direct 房间不应用该群策略；非成员仍 `not_room_member`。策略切换后后续读取立即生效。
  - 成员资料维护只更新 `group_nickname`（≤60 字符）和 `member_ex`（≤4096）；本人或 active owner/admin；实际变化才递增 `rooms.acl_version` 并更新该行 `member_acl_version`，无消息/控制/Outbox，no-op/非法/未知字段无副作用；direct 返回 `not_group_room`。
  - 成员增量为真实 `room_members` 行读取：cursor 绑定 room 与 snapshot acl，只返回 `member_acl_version > snapshot_acl_version` 的 active/tombstone 行，按 `(member_acl_version,user_id,membership_epoch)` 升序，支持分页；批量增量最多 50 群、逐群独立 cursor，所有群先完成读取权限与 cursor 校验后才返回结果，任一失败整批错误。
  - 更新既有成员变更路径的版本维护：成员加入/接受/重入写新行版本，移除写 tombstone 版本，个人禁言/角色/资料更新目标行，owner 转让更新旧/新 owner 两行，全员禁言更新全部 active 行，解散关闭全部 active 行并写新版本；请求/拒绝仍不产生成员版本或控制/Outbox。
  - 群摘要返回 §3.1 摘要字段（owner/member_count/profile/acl/公告元数据、介绍/ex、验证/可见性/加好友策略、状态、版本等），不返回 `membership`、`last_message` 或成员资料。
- 新增测试（`group_management_integration.rs`）：
  - `member_read_surface_policies_profile_and_summary_are_real`
  - `member_changes_track_join_leave_role_mute_profile_transfer_disband_are_real`
  - `member_changes_batch_is_group_scoped_and_all_or_nothing_are_real`
  - `member_large_group_pagination_ids_summary_and_removal_are_real`
- 本轮无新数据库迁移；字段和索引继续使用 0010。成员资料维护、成员增量和批量增量属于 6.5；邀请/角色/禁言/生命周期策略扩展仍归后续任务，但现有 G2 变更路径已维护版本以便增量读取。

## 2. 验证环境

- live Syncwave 容器仍为 `Exited(255)`：2026-12-18 12:34 WSLService 重启导致，未执行重启/切换 live；具体故障记录见 [任务 6.4 live-dependency-outage.log](../20261218-groups-requests/logs/live-dependency-outage.log)。
- 6.5 验证继续使用隔离网络 `syncwave-jw-isolated` 上的真实 PostgreSQL/Redis/NATS（从停止数据卷克隆）和编译 Identity 服务；使用 `run-collaboration-isolated-cargo.sh`，无 mock、无替身。隔离容器状态、live 仍停止的状态、Identity/PG 健康检查见 [isolated-test-environment.log](logs/isolated-test-environment.log)；隔离栈当前继续运行，live 未恢复。
- 验证代码/数据未触碰 live 容器启动状态或 live 卷；隔离测试数据写入克隆卷。

## 3. 真实验证结果

| 验证 | 结果 | 原始日志 |
|---|---|---|
| 4 个新增真实 PG/Identity 6.5 用例 | **4/4 passed**（逐个运行，且全套重跑通过） | [reads](logs/cargo-test-member-reads-isolated.log)、[changes](logs/cargo-test-member-changes-isolated.log)、[batch changes](logs/cargo-test-member-batch-changes-isolated.log)、[large group](logs/cargo-test-member-large-group-isolated.log) |
| `group_management_integration` 全套（14 用例） | **12 passed / 2 failed**：6.5 的 4 个新用例、6.3/6.4 新用例及既有 group creation/join 用例通过；2 个旧用例仍在 message 发送后的 `room_seq` ACK 断言失败（left Null/right 1；既有消息链路/live msgtransfer 问题，不是 6.5 回归） | [cargo-test-group-management-isolated.log](logs/cargo-test-group-management-isolated.log) |
| `sync_v3_integration` | **2/2 passed** | [cargo-test-sync-v3-isolated.log](logs/cargo-test-sync-v3-isolated.log) |
| 格式/编译/clippy | `cargo fmt --all` exit 0；`fmt --all -- --check` exit 0；`cargo check --workspace --locked` exit 0；目标 clippy（允许既有 lib lint 分类）exit 0 | [cargo-fmt.log](logs/cargo-fmt.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-group-members.log](logs/cargo-clippy-group-members.log) |
| 证据一致性检查 | 13 项检查全部通过（新用例、14 用例全套/已知失败、sync、质量检查、隔离环境边界） | [groups-members-evidence-check.log](logs/groups-members-evidence-check.log) |

覆盖要点：

- **成员读面**：active 成员列表分页/role 过滤/`acl_version`/`member_cursor`；active 成员 `left_at=null`；无公开资料副本；指定成员、批量（最多 500、未知/非 active 省略、重复不重复返回）、成员 IDs 和群摘要 owner/member_count/acl/profile 一致。
- **策略**：`look_member_info=1` 普通成员列表/批量/IDs/增量/他人详情 `group_member_visibility_forbidden`，本人详情可用，群摘要可用；非成员 `not_room_member`；owner/admin 可读；策略切回 0 后普通成员立即可读；direct 房间成员列表可用、summary/profile 为 `not_group_room`。
- **资料维护**：本人、owner/admin 可更新，普通成员改他人 forbidden；no-op 不增版本；实际变化增 `acl_version` 与目标 `member_acl_version`；不写事件/消息/Outbox、不改角色/禁言/来源；超长/未知字段/非法调用无副作用；重入新 epoch 默认资料为空。
- **成员增量**：加入/踢出/重入/角色/个人禁言/资料/转让/解散均通过真实 member_acl_version 收敛；`membership_epoch` 区分旧 tombstone 与新 active 行；支持分页（limit=1 两页）和原始快照 cursor 回看；解散后按 G2 active 成员访问规则不再可读该群成员增量，但 DB 中 active 行均写入版本 9 并关闭；完整资格验证同时覆盖批量增量的多群独立 cursor、跨群 cursor 拒绝与整批权限失败不返回部分 groups。
- **500 成员**：真实插入 498 个成员行构造 500 active 成员，完整分页收集无重复/遗漏、成员 IDs 500、摘要 member_count 500/owner 正确；移除成员后 member_count 499、IDS 499、旧快照 cursor 返回对应 tombstone（确认未假空）。

## 4. 限制与后续

- `GET /v1/rooms/group-ids` 与 `GET /v1/rooms/group-changes` 未在任务 6.5 实现；已留待群集合/6.9 后续，不在本任务宣称完成。
- 既有 `group_management_integration` 2 个失败保留为已知失败：`group_profile_roles_mutes_and_mute_all_are_versioned_without_events`（327 行）和 `owner_transfer_removal_matrix_disband_and_router_snapshot_are_real`（866 行），均在消息 ACK 的 `room_seq` 断言失败；未删除断言求绿。
- 6.6 邀请/角色/生命周期扩展与邀请审批策略、6.7 禁言/公告/策略执行、6.8 Push/ACL 版本、6.9 `/v1/sync` v5、6.10 E2E、6.11 负向测试及 11.6 UI 均未完成；5.7 仍被 2.4/2.5 的 v5 前置阻塞。
- live 栈恢复仍需用户授权；当前只保留隔离真实测试栈，不将其声称为 live 恢复。

## 5. 证据文件

- 代码：[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[error.rs](../../../../../../syncwave-rust/services/collaboration/src/error.rs)。
- 测试：[group_management_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/group_management_integration.rs)。
- Runner/环境：[run-collaboration-isolated-cargo.sh](logs/run-collaboration-isolated-cargo.sh)、[run-collaboration-isolated-logged.sh](logs/run-collaboration-isolated-logged.sh)、[isolated-test-environment.log](logs/isolated-test-environment.log)。
- 收口脚本与日志：`capture.js`、`check-links.js`、`collect-openspec-progress.js`、`collect-git.js`、`check-groups-members-evidence.js`、`openspec-progress.log`、`openspec-validate-*.log`、`links-check.log`、`git-revision.log`、`worktree-status.log`、`artifact-sha256.txt`（见本目录 `logs/`）。
