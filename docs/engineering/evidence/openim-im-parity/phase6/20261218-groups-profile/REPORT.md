# openim-im-parity Phase 6：群组创建、资料与扩展设置（任务 6.3）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 6.3。状态：**6.3 群创建/资料查询/修改/扩展策略与真实 Files 群头像创建已实现，真实 PostgreSQL/Identity/Files 集成测试通过；6.4-6.11 与群管理 UI 未实现。测试完成后 WSL 工具通道出现超时，追加的 `fmt --check`/workspace check/clippy 未能完成，不能将未执行检查计为通过；未重启/切换 live。**

关联：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[任务 6.2 证据](../20261218-groups-migration/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现范围

- 修改 `syncwave-rust/services/collaboration/src/service.rs` / `src/http.rs`：
  - `POST /v1/rooms` 的 group 输入支持 `admin_ids`、`avatar_file_id`、`announcement`、`introduction`、`ex`、`group_type`、`need_verification`、`look_member_info`、`apply_member_friend`；初始成员写入真实 `join_source/create`、邀请人、操作者、`member_acl_version=1`，`admin_ids` 映射 admin 角色；默认值、长度/类型/策略范围、admin 子集/重复/包含 creator 等输入均校验。
  - 群头像创建先经真实 Files `reserve_room_avatar` 预留，再在同一数据库事务中写群/成员及 `file.reference.confirmed` Outbox；头像版本与 `profile_version=1` 一致。
  - `GET /v1/rooms?type=direct|group` 增加类型过滤；HTTP 房间列表项对 group 返回 owner/member_count/announcement/announcement_updated_at/by/introduction/ex/group_type/need_verification/look_member_info/apply_member_friend；direct 项不返回群扩展字段。`GET /v1/rooms/{room_id}` 返回上述群字段（`announcement`/`member_count` 沿用既有顶层字段）。
  - `PATCH /v1/rooms/{room_id}` 支持全部群资料/策略字段；`expected_profile_version` 不匹配返回 `profile_version_conflict`；仅实际变化递增 `profile_version`，公告实际变化写操作者/时间；no-op 不递增；direct 调用返回 `not_group_room`；未知/非法值拒绝且无副作用。
  - 当前 `/v1/sync` v4 的 rooms 摘要保持既有字段集合（不新增这些群扩展字段），sync v3 回归通过；v5 群片段仍由 6.9 完成。
- 修改测试：
  - `group_management_integration.rs` 新增 `group_openim_profile_fields_versions_filters_and_invalid_input_are_real`（真实 PG/Identity，1/1），覆盖字段/admin/默认值/双会话读取/type 过滤/direct/owner-admin-member 权限/版本递增/公告元数据/no-op 无事件/非法创建与非法更新。
  - `files_integration.rs` 新增 `group_creation_accepts_real_avatar_and_openim_profile_policies`（真实 PG/Identity/Files，1/1），验证创建时群头像 Files 预留、`file.reference.confirmed`、当前成员 avatar grant 与扩展字段。
- 本轮未新增数据库迁移（继续使用已应用的 0010）；未改迁移/权限代码；未实现 6.4-6.11 的申请/成员/角色/api/UI。 

## 2. 真实验证结果

| 验证 | 结果 | 原始日志 |
|---|---|---|
| 新增真实 PG/Identity 群资料用例 | **1/1 passed** | [cargo-test-group-profile.log](logs/cargo-test-group-profile.log) |
| 新增真实 PG/Identity/Files 群头像创建用例 | **1/1 passed** | [cargo-test-group-avatar-create.log](logs/cargo-test-group-avatar-create.log) |
| 既有 avatar set/replace/clear 回归 | **1/1 passed** | [cargo-test-avatar-regression.log](logs/cargo-test-avatar-regression.log) |
| `sync_v3_integration` | **2/2 passed**（v4 房间摘要字段保持，无新群字段混入） | [cargo-test-sync-v3.log](logs/cargo-test-sync-v3.log) |
| `group_management_integration` 全套 | **2 passed / 2 failed**：新增 6.3 用例与既有 `group_creation_invite_validation_concurrency_and_scale_are_real` 通过；失败均为旧用例 `send_message` 后断言 `room_seq` 为 Null（消息异步接受/持久化阶段与既有 live msgtransfer 环境的已知问题，不是 6.3 群资料/头像回归），未计为全套通过 | [cargo-test-group-management.log](logs/cargo-test-group-management.log) |
| `cargo fmt --all`（最终测试前） | exit 0 | [cargo-fmt.log](logs/cargo-fmt.log) |
| 追加 `fmt --check` / workspace check / clippy | **未完成**：测试后 WSL 命令通道返回 `Wsl/Service/0x8007274c` 超时，额外检查未能执行，未计为通过 | [wsl-tooling-blocked.log](logs/wsl-tooling-blocked.log) |
| 证据一致性检查 | 8 项检查全部通过（含已知双失败记录与 WSL 阻塞记录；未把追加检查算通过） | [groups-profile-evidence-check.log](logs/groups-profile-evidence-check.log) |
| 服务健康 | Identity/Collaboration ready/live 均 status 200（Windows 侧访问本机端口），未重启 live | [live-health-after-task.log](logs/live-health-after-task.log) |

说明：新增测试执行时 `cargo` 已成功编译 `syncwave-collaboration` 及测试目标；`cargo fmt --all` 已在测试前执行。由于 WSL 后续不可用，本轮没有完成测试后的独立 `cargo fmt --check`、`cargo check --workspace --locked` 或 clippy，不能伪造这些结果。

## 3. 验收映射与边界

- 6.3 验收要求：真实权限（owner/admin/普通成员/未授权/direct 拒绝）、`profile_version` 真实递增与 no-op、双设备读取收敛（owner 两个真实 Identity 会话）和非法输入（创建/更新）已由新 PG/Identity 用例覆盖；真实群头像创建与既有 replace/clear 回归由 Files 用例覆盖；真实 Files、Identity、PostgreSQL 均使用，无 mock。
- 覆盖/部分覆盖：GRP-CREATE-01/02/03、GRP-PROFILE-01/02；GRP-PROFILE-03（Identity 公开资料变更后不复制/刷新）仍留待 6.5/6.9，不在本任务宣称通过。
- `group_management_integration` 的 2 个失败保留为已知失败：`group_profile_roles_mutes_and_mute_all_are_versioned_without_events` 与 `owner_transfer_removal_matrix_disband_and_router_snapshot_are_real` 均在 message 发送后对 `room_seq` 的断言失败（left Null / right 1）。这是旧消息异步接受/持久化与 live msgtransfer 旧进程的既有问题；本轮未将其算作通过，也未通过删除断言求绿。
- 本轮测试后仅做文档/证据收口；WSL 通道未恢复，不能再对 6.4+ 或追加质量检查作运行断言。未改写旧 5.x/6.1/6.2 证据的最终内容或 manifest；未提交/推送/归档/部署，未重启/切换 live，5.7/2.4/2.5 仍阻塞。

## 4. 后续

任务 6.4 入群申请/审批/查询/计数、6.5 成员读面与增量、6.6 角色/邀请/生命周期、6.7 禁言/策略、6.8 ACL/Push、6.9 v5、6.10 E2E、6.11 负向测试及 11.6 群管理 UI 均未完成。6.9/5.7 继续依赖 2.4/2.5 的 `/v1/sync` v5。上述旧消息 ACK/room_seq 测试失败需由消息主链/live cutover 相关任务修复或更新；本轮未扩大范围。

## 5. 证据文件

- 代码：[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)。
- 测试：[group_management_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/group_management_integration.rs)、[files_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/files_integration.rs)。
- 日志：[cargo-test-group-profile.log](logs/cargo-test-group-profile.log)、[cargo-test-group-avatar-create.log](logs/cargo-test-group-avatar-create.log)、[cargo-test-avatar-regression.log](logs/cargo-test-avatar-regression.log)、[cargo-test-group-management.log](logs/cargo-test-group-management.log)、[cargo-test-sync-v3.log](logs/cargo-test-sync-v3.log)、[cargo-fmt.log](logs/cargo-fmt.log)、[wsl-tooling-blocked.log](logs/wsl-tooling-blocked.log)、[live-health-after-task.log](logs/live-health-after-task.log)、[groups-profile-evidence-check.log](logs/groups-profile-evidence-check.log)。
- 运行/收口脚本与日志：`run-collaboration-cargo.sh`、`run-collaboration-logged.sh`、`capture.js`、`check-links.js`、`collect-openspec-progress.js`、`collect-git.js`、`check-groups-profile-evidence.js`、`openspec-progress.log`、`openspec-instructions-apply.json`、`openspec-validate-*.log`、`links-check.log`、`git-revision.log`、`worktree-status.log`、`artifact-sha256.txt`（均见本目录 logs）。
