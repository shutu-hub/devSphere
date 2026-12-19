# openim-im-parity Phase 6：禁言、公告、群策略与单一最终版本（任务 6.7）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 6.7。状态：**6.7 个人/全员禁言与解除、到期恢复、公告/策略更新、群内成员加好友策略、真实发送拒绝及无副作用已实现；真实 PostgreSQL/Identity 用例 2/2 通过，完整 `group_management_integration` 19/19 通过。已按用户 2026-12-18 单一最终版本指令修订冲突规格，并将两个旧群用例的旧消息 ACK/room_seq 断言按当前最终契约更新/删除。6.8-6.11/UI 未实现，旧 v4 `/v1/sync`、Web v4 和消息指纹/事件兼容代码仍需在后续最终化任务中清理。**

关联：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[任务 6.6 证据](../20261218-groups-lifecycle/REPORT.md)、[任务 6.5 证据](../20261218-groups-members/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现范围

- `POST /v1/rooms/{room_id}/members/{user_id}/friend-requests`：新增群内成员加好友端点。
  - body `{message?}`（0–200 字符，未知字段拒绝）；目标必须为 active 群成员，调用者和目标不能相同；群非 active/非成员/direct 拒绝。
  - 普通成员在 `apply_member_friend=1` 时返回 `403 group_member_friend_disabled`；owner/admin 不受限。
  - 复用关系链 `send_friend_request_in_tx` 的拉黑拒绝、已有好友 `already_friends`、pending 复用、反向 pending 自动接受、幂等和公开返回形状；创建返回 201、复用/已好友/自动接受返回 200；不改变群成员、禁言、ACL/profile、Outbox、控制事件，也不写消息/序号。
  - 一般 `POST /v1/contacts/requests` 不受群策略影响；原好友申请逻辑抽取为事务内 helper，原端点和组内端点共用同一关系语义。
- 个人/全员禁言、解除、到期恢复和权限矩阵：
  - owner 可禁言/解除 admin 和 member；admin 仅可禁言/解除普通 member；普通成员不能操作；owner 不可被禁言；`expected_epoch` 冲突、同值 no-op 不增 ACL。
  - 禁言/全员禁言成员发送被当前消息接受路径真实拒绝（`muted` / `mute_all_active`），owner/admin 按既有全员禁言豁免；拒绝请求不落消息、不推进房间序号、不写 Outbox/控制/`room_events`。
  - 短时禁言到期后无需显式解除即可恢复发送；显式 `muted_until: null` 清除有效；实际变化才更新 `acl_version`/受影响成员 `member_acl_version`。
- 公告与群策略更新：
  - `PATCH /v1/rooms/{room_id}` 的 `apply_member_friend` 与 `announcement` 原子更新、`expected_profile_version`、操作者和更新时间；普通成员越权拒绝；策略更新后下一次群内加好友立即按新值生效；成员/ACL/控制/Outbox 不变。
  - 现有 `need_verification`/`look_member_info`/`group_type` 更新与查询由 6.3/6.5/6.6 用例覆盖；本轮不改变既有语义。
- 无新数据库迁移；继续使用 0010 schema。

## 2. 规格修订（用户 2026-12-18 单一最终版本指令）

- 更新了 `openspec/changes/openim-im-parity` 的 proposal/design/tasks：
  - 写入“只有一个最终版本”原则；删除旧版本/双版本解码、旧客户端协议拒绝/迁移特例、旧同步 token reset、旧消息行兼容、旧数据回填、旧证据兼容任务。
  - 2.x 改为直接实现唯一最终协议与 `/v1/sync` 并删除旧 v4 分支；3.1/3.3/3.7/3.8 改为最终 schema/指纹/事件/验收；6.9/11.x/12.x 同步改写；新增最终-版本验收边界说明。
  - 检查点为历史档案：原 `im-openim-message-pipeline` 的旧 proposal/design/tasks/三份 spec 增加了历史档案说明，其中 v1/v2/v3/v4 多版本/兼容/回填段落不再作为当前要求。
- 更新了 active 契约/验收文档：群组契约/验收计划、整体验收计划、群组入口说明、程序计划、证据索引、协作 README、UI 合同和 `AGENTS.md`；明确旧 v4 同步/旧版本断言不再作为当前要求，旧版本代码须在最终化任务中删除。
- 按该指令改写两个既有群用例：`group_profile_roles_mutes_and_mute_all_are_versioned_without_events` 和 `owner_transfer_removal_matrix_disband_and_router_snapshot_are_real` 删除了旧同步 ACK `room_seq`、旧 ACK 优先级、旧消息 Outbox/`room_events` 和旧 group 列表字段断言，保留当前最终权限/群语义断言；当前完整套件通过。
- **未宣称完成的清理**：源码中旧 v4 `/v1/sync`、Web v4 解析器、请求指纹 v1 兼容、内部事件 v1/v2 双版本/旧事件缺省解码等旧实现仍在；已写入 tasks/程序计划的后续最终化任务（2.4/2.6/3.3/3.7/3.8 等），本轮 6.7 不将其记为完成。

## 3. 验证环境

- live Syncwave 容器仍为 `Exited(255)`：2026-12-18 12:34 WSLService 重启导致，未执行重启/切换 live；故障记录见 [任务 6.4 live-dependency-outage.log](../20261218-groups-requests/logs/live-dependency-outage.log)。
- 验证继续使用隔离网络 `syncwave-jw-isolated` 上的真实 PostgreSQL/Redis/NATS（从停止数据卷克隆）和编译 Identity 服务；使用 `run-collaboration-isolated-cargo.sh`，无 mock、无替身。隔离容器/live 状态/健康检查见 [isolated-test-environment.log](logs/isolated-test-environment.log)。隔离栈当前继续运行，live 未恢复。

## 4. 真实验证结果

| 验证 | 结果 | 原始日志 |
|---|---|---|
| 2 个新增真实 PG/Identity 6.7 用例 | **2/2 passed** | [mute policy](logs/cargo-test-mute-policy-isolated.log)、[friend policy](logs/cargo-test-friend-policy-isolated.log) |
| 改写的两个既有群用例 | **2/2 passed**（当前最终契约） | [group profile/mutes](logs/cargo-test-group-profile-mutes-isolated.log)、[owner lifecycle](logs/cargo-test-owner-lifecycle-isolated.log) |
| `group_management_integration` 全套（19 用例） | **19 passed / 0 failed** | [cargo-test-group-management-isolated.log](logs/cargo-test-group-management-isolated.log) |
| 定向 contacts 回归（friend request 查询、并发） | **2/2 passed** | [queries](logs/cargo-test-contacts-friend-queries-isolated.log)、[concurrent](logs/cargo-test-contacts-friend-concurrent-isolated.log) |
| `sync_v3_integration` | **2/2 passed** | [cargo-test-sync-v3-isolated.log](logs/cargo-test-sync-v3-isolated.log) |
| 格式/编译/clippy | `cargo fmt --all` exit 0；`fmt --all -- --check` exit 0；`cargo check --workspace --locked` exit 0；目标 clippy exit 0 | [cargo-fmt.log](logs/cargo-fmt.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-group-policy.log](logs/cargo-clippy-group-policy.log) |
| 证据一致性检查 | 15 项检查全部通过 | [groups-policy-evidence-check.log](logs/groups-policy-evidence-check.log) |

## 5. 覆盖要点

- **GRP-MUTE-01**：个人禁言/解除、admin 仅普通 member、owner 可禁言 admin、owner 不可禁言、`expected_epoch`、同值 no-op、短时到期恢复、发送拒绝及无消息/序号/事件副作用、ACL 递增。
- **GRP-MUTE-02**：全员禁言仅 owner、普通成员拒绝、owner/admin 豁免、解除、no-op、`expected_acl_version` 冲突和无事件副作用。
- **GRP-POLICY-01**：公告与 `apply_member_friend` 原子更新、profile_version、操作者/时间、非 owner/admin 拒绝；其他策略字段由 6.3/6.5/6.6 验证。
- **GRP-POLICY-02**：群内成员加好友的 active/self/direct/普通成员策略限制、owner/admin 豁免、拉黑、幂等、反向自动接受、非成员 caller/target、消息长度、一般联系人端点不受群策略影响、群状态无变化。

## 6. 限制与后续

- **协议/同步最终化债务**：旧 v4 `/v1/sync`、Web/Electron v4 解析器、`sync_v3_integration` 的旧 token 断言、旧消息指纹 v1 兼容、旧事件 v1/v2 双版本解码仍存在。规格已改为唯一最终版本；代码/测试清理由任务 2.4/2.6/3.3/3.7/3.8 直接完成，本轮未宣称完成。`sync_v3_integration` 2/2 是当前回归结果，不是最终同步验收。
- `/v1/rooms/group-ids`、`/v1/rooms/group-changes` 仍未实现（群集合/6.9 后续）；6.8 Push/ACL、6.9 唯一最终 `/v1/sync`、6.10 E2E、6.11 负向测试及 11.6 UI 未完成；5.7 仍被 2.4/2.5 的最终同步前置阻塞。
- live 栈恢复仍需用户授权；当前只保留隔离真实测试栈，不将其声称为 live 恢复。

## 7. 证据文件

- 代码：[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[contacts.rs](../../../../../../syncwave-rust/services/collaboration/src/contacts.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[error.rs](../../../../../../syncwave-rust/services/collaboration/src/error.rs)。
- 测试：[group_management_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/group_management_integration.rs)。
- 规格/文档：见 §2 所列及本目录 `logs/worktree-status.log`。
- Runner/环境：[run-collaboration-isolated-cargo.sh](logs/run-collaboration-isolated-cargo.sh)、[run-collaboration-isolated-logged.sh](logs/run-collaboration-isolated-logged.sh)、[isolated-test-environment.log](logs/isolated-test-environment.log)。
- 收口脚本与日志：`capture.js`、`check-links.js`、`collect-openspec-progress.js`、`collect-git.js`、`check-groups-policy-evidence.js`、`openspec-progress.log`、`openspec-validate-*.log`、`links-check.log`、`git-revision.log`、`worktree-status.log`、`artifact-sha256.txt`。
