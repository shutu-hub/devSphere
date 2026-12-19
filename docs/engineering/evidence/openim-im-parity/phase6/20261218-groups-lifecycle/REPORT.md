# openim-im-parity Phase 6：邀请模式、角色与生命周期（任务 6.6）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 6.6。状态：**6.6 邀请模式矩阵、角色任免/踢出/主动退出/群主转让/唯一终态解散及并发、权限矩阵已实现并通过真实 PostgreSQL/Identity 集成测试 3/3；6.7-6.11/UI 未实现，`/v1/rooms/group-ids` 与 `/v1/rooms/group-changes` 仍未实现。验证在 live 容器继续停止时于克隆真实数据卷的隔离 PostgreSQL/Redis/NATS + 编译 Identity 栈执行；未重启/切换 live，未使用 mock。**

关联：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[任务 6.5 证据](../20261218-groups-members/REPORT.md)、[任务 6.4 证据](../20261218-groups-requests/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现范围

- 修改 `syncwave-rust/services/collaboration/src/service.rs` / `src/http.rs`：
  - `POST /v1/rooms/{room_id}/members` / 服务 `add_member` 支持 `need_verification=0/1/2` 与邀请者角色分流：owner/admin 或模式 0/2 立即加入返回 `201 + RoomMemberView`；普通成员在模式 1 返回 `202 + GroupJoinRequestView`。
  - 普通成员模式 1 邀请在已有 pending（任何来源）时返回现有请求，不覆盖来源/邀请人、不新增行；无 pending 时创建 `join_source=invite`、`inviter_user_id=当前成员` 的 pending，且不写成员/控制/Outbox/`room_events`、不推进 `last_seq`/`last_activity_at`、不递增 ACL。
  - 立即加入路径（owner/admin 或模式 0/2）在同事务插入成员并系统取消目标 pending；目标已 active 返回 `member_exists`，非好友保持 `friendship_required`，成员上限、目标存在性、群 active/角色/禁言/成员状态校验沿用既有规则。
  - 邀请响应类型使用 untagged `AddMemberResponse`，保持立即加入旧 JSON 形状不变；HTTP 按变体返回 201/202。
- 复用并验证既有 owner/admin/member 角色任免、踢出、主动退出、owner 转让和唯一终态解散矩阵，补齐本轮验证：
  - owner 才能任免 admin；admin/普通成员越权拒绝；目标 owner 不可被修改/移除；admin 只能踢普通 member；owner 可移除 admin；owner 不可退出。
  - owner 转让仅 owner、要求 `expected_acl_version`、旧 owner 保持成员、目标禁言清除、唯一 owner；转让不写成员变更控制/Outbox。
  - 解散仅 owner、要求 `expected_acl_version`，取消 pending、关闭全部 active 行并写成员 `member_acl_version` 与控制/Outbox；解散后成员快照清空、所有群业务读取被拒绝、重复解散返回稳定终态错误。
  - 成员退出后重新加入产生新 `membership_epoch`，旧 epoch 不复活；既有成员/角色/禁言/资料/转让/解散路径继续维护 `member_acl_version`。
  - 角色任免/禁言/资料/转让不写消息、`room_events`、Outbox 或推进 `last_seq`/`last_activity_at`。
- 未新增数据库迁移；继续使用 0010 schema。挑战未涉及 6.7+ 的禁言/公告策略或 6.9 的 `/v1/sync` v5、group-ids/group-changes。

## 2. 验证环境

- live Syncwave 容器仍为 `Exited(255)`：2026-12-18 12:34 WSLService 重启导致，未执行重启/切换 live；故障记录见 [任务 6.4 live-dependency-outage.log](../20261218-groups-requests/logs/live-dependency-outage.log)。
- 6.6 验证继续使用隔离网络 `syncwave-jw-isolated` 上的真实 PostgreSQL/Redis/NATS（从停止数据卷克隆）和编译 Identity 服务；使用 `run-collaboration-isolated-cargo.sh`，无 mock、无替身。隔离容器、live 仍停止状态、Identity/PG 健康检查见 [isolated-test-environment.log](logs/isolated-test-environment.log)。隔离栈当前继续运行，live 未恢复。
- 代码/数据未触碰 live 容器启动状态或 live 卷；测试数据写入克隆卷。

## 3. 真实验证结果

| 验证 | 结果 | 原始日志 |
|---|---|---|
| 3 个新增真实 PG/Identity 6.6 用例 | **3/3 passed**（逐个运行，且全套重跑通过） | [invitation policy](logs/cargo-test-invitation-policy-isolated.log)、[role/lifecycle](logs/cargo-test-role-lifecycle-isolated.log)、[concurrency](logs/cargo-test-lifecycle-concurrency-isolated.log) |
| `group_management_integration` 全套（17 用例） | **15 passed / 2 failed**：6.6 的 3 个新用例、6.5 的 4 个新用例、6.4/6.3 回归和既有 group creation/join 用例通过；2 个旧用例仍在消息发送后的 `room_seq` ACK 断言失败（left Null/right 1；既有消息链路问题，不是 6.6 回归） | [cargo-test-group-management-isolated.log](logs/cargo-test-group-management-isolated.log) |
| `sync_v3_integration` | **2/2 passed** | [cargo-test-sync-v3-isolated.log](logs/cargo-test-sync-v3-isolated.log) |
| 格式/编译/clippy | `cargo fmt --all` exit 0；`fmt --all -- --check` exit 0；`cargo check --workspace --locked` exit 0；目标 clippy（允许既有 lib lint 分类）exit 0 | [cargo-fmt.log](logs/cargo-fmt.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-group-lifecycle.log](logs/cargo-clippy-group-lifecycle.log) |
| 证据一致性检查 | 12 项检查全部通过 | [groups-lifecycle-evidence-check.log](logs/groups-lifecycle-evidence-check.log) |

覆盖要点：

- **GRP-INVITE-01/02**：模式 0（普通成员直接加入、pending 取消）、模式 1（普通成员 pending invite、reuse pending request、owner/admin 直接加入以取消 pending）、模式 2（普通成员直接加入）；非好友邀请 `friendship_required`；目标 active 返回 `member_exists`；邀请/接受与成员/ACL/控制/Outbox/计数一致；并发两个普通成员邀请同一目标只产生一条 pending。
- **GRP-ROLE-01/02**：角色任免权限、admin 只能踢普通 member、owner 可移除 admin、owner 角色不可修改、owner 不可退出/被移除、`expected_epoch` 冲突、owner 转让权限/版本/唯一 owner/目标禁言清除/成员集合、转让与成员读取权限；并发 owner 转让只一个成功。
- **GRP-LIFE-01/02**：owner 解散取消 pending、关闭所有 active 行、写控制/Outbox、成员快照清空、重复解散拒绝、移除/退出/解散后的业务读取拒绝、退出后重新邀请产生新 epoch；并发转让/解散只一个合法终态。
- **推送/读取权限**：真实 `/internal/v1/rooms/{room_id}/membership-snapshot` 在角色变更/转让/移除/解散后返回当前成员集合、角色和 `acl_version`；`user_control_events` 与 Outbox 在踢出/退出/邀请/解散路径按既有矩阵写入（本任务不启动独立 Realtime/Push 进程，Push 端到端由 6.8/6.10 继续）。

## 4. 限制与后续

- 2 个既有失败保留为已知失败：`group_profile_roles_mutes_and_mute_all_are_versioned_without_events`（327 行）和 `owner_transfer_removal_matrix_disband_and_router_snapshot_are_real`（866 行），均为消息 ACK/`room_seq` 失败；未删除断言求绿。
- `/v1/rooms/group-ids` 与 `/v1/rooms/group-changes` 仍未实现，留给群集合/6.9 后续；不在 6.6 宣称完成。
- 6.7 禁言/公告/策略执行、6.8 Push/ACL、6.9 `/v1/sync` v5、6.10 E2E、6.11 负向测试及 11.6 UI 未完成；5.7 仍被 2.4/2.5 的 v5 前置阻塞。
- live 栈恢复仍需用户授权；当前只保留隔离真实测试栈，不将其声称为 live 恢复。

## 5. 证据文件

- 代码：[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)。
- 测试：[group_management_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/group_management_integration.rs)。
- Runner/环境：[run-collaboration-isolated-cargo.sh](logs/run-collaboration-isolated-cargo.sh)、[run-collaboration-isolated-logged.sh](logs/run-collaboration-isolated-logged.sh)、[isolated-test-environment.log](logs/isolated-test-environment.log)。
- 收口脚本与日志：`capture.js`、`check-links.js`、`collect-openspec-progress.js`、`collect-git.js`、`check-groups-lifecycle-evidence.js`、`openspec-progress.log`、`openspec-validate-*.log`、`links-check.log`、`git-revision.log`、`worktree-status.log`、`artifact-sha256.txt`（见本目录 `logs/`）。
