# 同频群组能力验收计划（任务 6.x）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；对应任务：[tasks](../../openspec/changes/openim-im-parity/tasks.md) 6.1-6.11、11.6、11.13、11.15。状态：**验收计划已随任务 6.1 冻结；6.2 前向迁移 0010、6.3 群创建/资料/扩展设置/真实群头像创建、6.4 入群申请/审批/查询/计数、6.5 成员读面/增量/资料/群摘要、6.6 邀请/角色/生命周期、6.7 禁言/公告/策略及群内成员加好友、6.8 成员快照/ACL/群资料版本及 Push 权限收敛、6.9 唯一最终 `/v1/sync` v5 群/成员/申请集合与 group IDs/group changes 已实现并通过真实 PostgreSQL/Identity（6.3 含 Files；6.8 含真实双 Gateway/Push）集成测试，本机开发库已应用迁移；6.10 真实群端到端与 6.11 群权限/隐私/并发负向测试已实现并通过隔离真实 PG/Identity/Redis/NATS/Files/MinIO/Gateway/消息/推送栈验证；除 GRP-MIG、6.3-6.11 相关证据外仍为计划，群 UI（11.6/11.13/11.15）未完成，不是最终独立验收通过声明。**

依据：[群组契约](openim-groups-contract.md)、[openim-groups 规格](../../openspec/changes/openim-im-parity/specs/openim-groups/spec.md)、[整体验收计划](openim-im-parity-acceptance-plan.md)、[G2 联系人/群验收计划](g2-contacts-groups-acceptance-plan.md)、[桌面 UI 合同](desktop-ui-design-contract.md)。群组相关真实依赖包括：真实 PostgreSQL（Collaboration）、真实 Identity（用户存在性/公开资料/会话撤销）、真实 Files（群头像）、真实 Redis/NATS JetStream/Gateway/Realtime Push（6.8/6.10/6.11 与唯一最终同步阶段）；禁止 mock、内存替身、固定成功。外部条件不可用必须记录 blocked，不能以替身求绿。

## 1. 当前基线

- 任务 6.1 完成契约/权限矩阵/状态机/迁移计划和本计划；任务 6.2 完成 `0010_openim_groups.sql`（真实 PostgreSQL 迁移/回填/约束/权限/无外键测试，并已应用到本地开发库）；任务 6.3 完成群创建/资料查询/修改/扩展策略、类型过滤、HTTP 群列表/详情扩展字段及真实 Files 群头像创建，真实 PG/Identity 新用例 **1/1**、真实 Files 群头像创建新用例 **1/1**、既有 avatar 回归 **1/1**、sync v3 **2/2**；任务 6.4 完成入群申请/接受/拒绝/查询/计数与 pending 收敛，新增真实 PG/Identity 用例 **6/6**、任务 6.4 完成时完整 `group_management_integration` **8 passed/2 failed**（既有 message ACK/room_seq 失败）、sync v3 **2/2**；任务 6.5 完成成员列表/指定成员/批量/IDs/增量/资料维护/群摘要和 `member_acl_version` 维护，新增真实 PG/Identity 用例 **4/4**、任务 6.5 完成时完整 `group_management_integration` **12 passed/2 failed**（同一既有失败）、sync v3 **2/2**、500 成员大群分页通过；任务 6.6 完成邀请模式矩阵、角色任免/踢出/退出/转让/解散矩阵和并发竞争，新增真实 PG/Identity 用例 **3/3**、任务 6.6 完成时完整 `group_management_integration` **15 passed/2 failed**（同一既有失败）、sync v3 **2/2**；任务 6.7 完成个人/全员禁言与解除、公告/群策略更新及群内成员加好友，新增真实 PG/Identity 用例 **2/2**、定向 contacts 回归 **2/2**、当前完整 `group_management_integration` **19 passed/0 failed**（6.7 已把两个旧群用例的过时 room_seq/旧 ACK 断言改写/移除并按当前最终契约重跑）、sync v3 **2/2**；任务 6.8 完成成员快照 `status/profile_version/member epoch` 扩展与 Realtime Push/Router fail-closed 验证，Realtime lib **81/81**、真实双 Gateway/Push E2E **1/1**、完整 `group_management_integration` **19/19** 回归通过；6.9-6.11 未完成。6.2 详细证据见 [任务 6.2 REPORT](evidence/openim-im-parity/phase6/20261218-groups-migration/REPORT.md)，6.3 见 [任务 6.3 REPORT](evidence/openim-im-parity/phase6/20261218-groups-profile/REPORT.md)，6.4 见 [任务 6.4 REPORT](evidence/openim-im-parity/phase6/20261218-groups-requests/REPORT.md)，6.5 见 [任务 6.5 REPORT](evidence/openim-im-parity/phase6/20261218-groups-members/REPORT.md)，6.6 见 [任务 6.6 REPORT](evidence/openim-im-parity/phase6/20261218-groups-lifecycle/REPORT.md)，6.7 见 [任务 6.7 REPORT](evidence/openim-im-parity/phase6/20261218-groups-policy/REPORT.md)，6.8 见 [任务 6.8 REPORT](evidence/openim-im-parity/phase6/20261218-groups-acl-push/REPORT.md)，6.9 见 [任务 6.9 REPORT](evidence/openim-im-parity/phase6/20261218-groups-sync/REPORT.md)，6.10 见 [任务 6.10 REPORT](evidence/openim-im-parity/phase6/20261218-groups-e2e/REPORT.md)。6.4-6.11 的 live 容器因 WSLService 重启而停止；6.4-6.9/6.11 在克隆真实依赖的隔离栈执行，6.10 使用并行的隔离 Social Moments 栈，均未重启 live。
- 现有 G2 回归基线：`syncwave-rust/services/collaboration/tests/group_management_integration.rs` 的三个真实 PG 用例（资料/角色/禁言/全员禁言及无事件；转让/移除/解散/Router 快照；创建/邀请/校验/并发/规模），以及 `sync_v5_integration.rs` 的群字段/成员/禁言与 group sync v5 用例。6.3-6.9 修改响应/字段后这些用例必须继续通过或按新契约更新；不能删除既有断言来求通过。
- 6.9 已将 `/v1/sync` 升级为唯一最终 v5 并接入群/成员/申请片段；2.4/2.5 的其余最终集合（本人资料/设置、会话、通知接收设置等）仍未完成；6.10 真实群端到端与 6.11 负向矩阵已完成；真实 Gateway/Web 断线重连全链路验收仍待后续（2.8/11.2/11.15）。

## 2. 规格场景覆盖矩阵

| openim-groups 规格场景 | 验收用例 | 对应任务 |
|---|---|---|
| 从好友创建群 | GRP-CREATE-01..03 | 6.3 |
| 群资料修改收敛 | GRP-PROFILE-01/02 | 6.3/6.7 |
| 解散后的读写与推送 | GRP-LIFE-01/02 | 6.6/6.8/6.10 |
| 申请加入并批准 | GRP-REQUEST-01/02 | 6.4 |
| 拒绝或并发处理 | GRP-REQUEST-03/04 | 6.4 |
| 重复申请与计数 | GRP-REQUEST-05/06 | 6.4 |
| 管理员管理成员 | GRP-ROLE-01 | 6.6 |
| 群主转让 | GRP-ROLE-02 | 6.6 |
| 被移除后的访问 | GRP-MEMBER-05/06、GRP-ACL-01 | 6.5/6.6/6.8 |
| 个人禁言 | GRP-MUTE-01 | 6.7 |
| 全员禁言 | GRP-MUTE-02 | 6.7 |
| 公告与策略更新 | GRP-POLICY-01/02、GRP-PROFILE-01 | 6.3/6.7 |
| 增量群成员 | GRP-MEMBER-04/05 | 6.5 |
| 群摘要与计数 | GRP-SUMMARY-01、GRP-REQUEST-05 | 6.4/6.5 |
| 群成员资料刷新 | GRP-PROFILE-03、GRP-UI-01（后续 UI） | 6.3/6.5/11.6 |
| 成员移除后旧快照不能继续投递 | GRP-ACL-01/02 | 6.8/6.9 |
| 邀请策略 | GRP-INVITE-01..03 | 6.6 |
| 全量/增量成员与群集合 | GRP-GROUP-01、GRP-MEMBER-04/05 | 6.5/6.9 |

任务 6.1 的验证覆盖创建/加群/成员/角色/禁言/资料/退出/解散全路径：上表和 §3 的用例均覆盖；真实执行结果待 6.2+。

## 3. 计划用例

每个用例必须使用真实 PostgreSQL/Identity（涉及文件/消息/推送时再加对应真实组件），保存命令、退出码、关键输出、fixture 和观察时间；证据目录按实现轮次落在 `docs/engineering/evidence/openim-im-parity/phase6/`。

### 3.1 迁移（6.2，已执行/通过）

- **GRP-MIG-01**：从当前 0009 真实数据库备份后升级到 `0010_openim_groups.sql`；验证现有群/成员/角色/禁言/owner/pending 关系、消息/控制/Outbox 计数不变，新列默认值正确，旧群 `member_acl_version=rooms.acl_version`，旧公告元数据仍 null。
- **GRP-MIG-02**：新迁移的约束负向测试：direct 房间写入群字段、`group_type<>2`、`need_verification/look_member_info/apply_member_friend` 越界、公告元数据半写、invite 无 inviter、pending 却 resolved、accepted/rejected 无 handled_by、重复 pending 全部被拒绝；失败事务不部分写入。
- **GRP-MIG-03**：真实 PG 无外键/无 UUID/主键与索引/查询计划检查；runtime/migrator 分权与授权验证；migration_contract/schema_contract 更新后不得以删除既有断言求绿。

### 3.2 创建与资料（6.3，已实现/部分执行）

**6.3 当前结果**：新增真实 PG/Identity 用例 `group_openim_profile_fields_versions_filters_and_invalid_input_are_real`（1/1）和真实 PG/Identity/Files 用例 `group_creation_accepts_real_avatar_and_openim_profile_policies`（1/1），既有 avatar set/replace/clear 回归 1/1、sync v3 2/2；覆盖群字段/策略默认值与校验、admin_ids 角色、创建/更新版本与公告操作者、no-op 无版本/无事件、owner/admin/普通成员权限、双设备读取、type 过滤、direct 群字段拒绝、非法输入无副作用和群头像 Files 预留/确认。GRP-PROFILE-03（公开资料刷新）仍留待 6.5/6.9；完整 `group_management_integration` 当前 2 passed/2 failed，失败均在旧用例的 `send_message` 返回 `room_seq` 断言（消息接受/持久化阶段与旧 live msgtransfer 环境，非 6.3 群资料实现），已保留为已知失败、未声称整体群组回归通过。

- **GRP-CREATE-01**：creator 与真实好友创建 group，验证 owner/admin/member、初始 member_acl_version/profile_version/acl_version、群字段默认值、初始成员可见而非好友不可见、创建控制/Outbox 恰好一次。
- **GRP-CREATE-02**：`admin_ids` 子集/去重/包含 creator/包含非成员/重复 member 等非法输入拒绝且无群/成员/事件副作用；普通用户/未认证请求拒绝。
- **GRP-CREATE-03**：非好友、非存在用户、重复/自包含 member、上限 500/0 其他成员/超过 500、字段长度/未知字段/`group_type != 2`/策略越界全部拒绝，已有群/成员无副作用；direct 创建保持原行为。
- **GRP-PROFILE-01**：owner/admin 依次修改名称、头像（真实 Files 文件身份/非法文件）、公告、介绍、ex、策略字段；`expected_profile_version` 正确递增、公告操作者/时间正确、no-op 不增版本、未授权成员/旧版本/未知字段拒绝；响应和后续 GET 一致。
- **GRP-PROFILE-02**：群资料/策略修改不影响消息序号/room_events/控制事件/Outbox（除非真实成员变化），不会更新 last_activity；公告/资料变化在同一读取/下次读取可见；direct 房间调用返回 `not_group_room` 且不修改 direct。
- **GRP-PROFILE-03**：用户公开资料更新（真实 Identity）后，群列表/成员/详情不返回副本；按 user_id 读取 Identity 得到新资料，旧资料不被 Collaboration 持久化取代；群成员关系不被资料更新影响（与 4.8/11.6 联动）。

### 3.3 入群申请与审批（6.4，已实现/通过隔离真实栈验证）

**6.4 完成时结果（历史）**：新增真实 PG/Identity 用例 6/6（`group_join_request_flow_queries_idempotency_and_versions_are_real`、`group_direct_join_pending_cancellation_disband_and_errors_are_real`、`group_join_request_concurrent_decisions_and_duplicate_creation_are_real`、`group_join_request_member_limit_failure_is_atomic_and_retryable`、`group_join_request_accept_and_immediate_invite_race_is_linearized`、`group_pending_invite_source_is_listed_and_accepted_through_same_decision_path`），覆盖 GRP-REQUEST-01..07 的主要路径：申请/直接加入模式、重复/分页/过滤/权限/游标错误、接受/拒绝幂等与并发线性化、上限失败回滚、群解散/直接加入/立即邀请取消 pending、查询/计数一致、无额外消息/room_events/Outbox 与接受时既有控制/Outbox；邀请创建 pending API 归 6.6，本任务以同源 pending 数据验证接受/查询路径。完整 `group_management_integration` 当前 **8 passed/2 failed**，两个既有失败仍在旧用例消息 ACK 的 `room_seq` 断言；`sync_v3_integration` **2/2**。测试运行环境为克隆真实 PostgreSQL/Redis/NATS 与编译 Identity 的隔离栈（live 容器因 WSLService 重启停止，未重启/切换 live，未使用 mock）；隔离环境见 [任务 6.4 REPORT](evidence/openim-im-parity/phase6/20261218-groups-requests/REPORT.md)。

- **GRP-REQUEST-01**：非成员对 active 群提交自申请；`need_verification=0/1` 创建 201 pending，`2` 直接 201 joined；owner/admin 接受把 pending→accepted 并添加成员、计数减少、成员列表/增量/README/E2E 观测一致；邀请审批来源也走同一受理路径。
- **GRP-REQUEST-02**：未授权普通成员/非成员/解散群/不存在群/自己已是成员/目标成员上限/非法 message/ex 的申请和接受拒绝；无成员、无计数、无事件副作用；错误码稳定。
- **GRP-REQUEST-03**：同一 pending 接受与拒绝、以及接受与邀请立即加入并发：只一个终态/一个成员；失败方 `group_request_conflict` 或无副作用错误；没有两个 owner/重复 epoch/重复控制事件。
- **GRP-REQUEST-04**：接受必须在同一事务检查群 active、目标非 active、成员上限、唯一 pending 与版本；提交失败后请求仍可处理，不出现 active 成员却 pending 或计数不一致。
- **GRP-REQUEST-05**：pending 唯一/重复申请：同目标重复申请返回同一 pending，不增行/计数；不同来源（申请 vs 普通成员邀请）重复 pending 收敛；拒绝后可重新申请；未处理计数只统计 active owner/admin 管理的 active 群 pending。
- **GRP-REQUEST-06**：收到/发出/指定群/指定用户申请查询分页、过滤、排序、权限、游标失效/失败不假空；outgoing 仅本人；群查询仅当前 owner/admin；解散群/历史终态按契约可见性；count 与列表一致。
- **GRP-REQUEST-07**：群解散时所有 pending 变 cancelled、handled_by=null、resolved_at 非空；群 active 时目标经邀请/直接路径入群也取消 pending；申请/拒绝/取消/解散不写消息、room_seq、room_events、Outbox 或 last_activity；接受/成员加入仍写既有控制/Outbox。

### 3.4 成员读面（6.5，已实现/通过隔离真实栈验证）

**6.5 完成时结果（历史）**：新增真实 PG/Identity 用例 4/4（`member_read_surface_policies_profile_and_summary_are_real`、`member_changes_track_join_leave_role_mute_profile_transfer_disband_are_real`、`member_changes_batch_is_group_scoped_and_all_or_nothing_are_real`、`member_large_group_pagination_ids_summary_and_removal_are_real`），覆盖 GRP-MEMBER-01..06 的读面/策略/资料/摘要、全类型增量、批量增量和 500 成员分页路径；完整 `group_management_integration` 14 用例中 12 passed/2 failed（2 个既有 message ACK/room_seq 旧失败），`sync_v3_integration` 2/2。`GET /v1/rooms/group-ids`、`/v1/rooms/group-changes` 不在 6.5 任务清单，仍未实现（留给群集合/6.9 后续）；6.6-6.8 后续已实现，6.9/6.11 已实现；6.10 后续已完成真实群端到端。测试环境仍为被 WSLService 重启停掉的 live 数据卷克隆出的隔离真实 PostgreSQL/Redis/NATS + Identity 栈，未重启/切换 live、未使用 mock；详情见 [任务 6.5 REPORT](evidence/openim-im-parity/phase6/20261218-groups-members/REPORT.md)。

- **GRP-MEMBER-01**：active 成员列表分页、role 过滤、完整快照的 `acl_version`/`member_cursor`；每页稳定、不重复/漏成员；正常 1、5、10 并发抽样与真实失败/取消保留旧集合，不推进 cursor。
- **GRP-MEMBER-02**：指定成员、批量资料、成员 IDs，active/inactive/不存在/越权；只返回成员关系/群内字段，不含 username/display_name/avatar_url 等公开资料副本；未知 user_id 的批量结果/错误稳定。
- **GRP-MEMBER-03**：`look_member_info=0/1`：owner/admin 始终可读，普通成员在 1 时列表/批量/IDs/增量拒绝、本人详情可用、非成员始终拒绝；策略切换后后续读取立即按新值，错误不泄露成员存在。
- **GRP-MEMBER-04**：成员增量：完整快照 cursor 后加入/退出/踢出/角色/禁言/成员资料/转让/解散逐项变更，返回 `member_acl_version > snapshot` 的 active/tombstone 行；`membership_epoch` 区分重入，批量增量多群独立 cursor；分页/失败/取消不越过/不丢失变化。
- **GRP-MEMBER-05**：指定成员/成员资料更新：本人、owner/admin、其他成员权限矩阵；仅能改 group_nickname/member_ex，不能借机改角色/禁言/join_source/关系；实际变化才递增 acl/member ACL、no-op 不增；移除/重入的群内资料/epoch 边界正确。
- **GRP-MEMBER-06**：群摘要、成员数、owner ID、未处理计数和成员集合同事务一致；已移除/已处理/解散不计入，500 成员上限与真实大群分页/失败不假空；真实 Gateway/Push 所需版本由 6.8 验证。

### 3.5 邀请、角色与生命周期（6.6，已实现/通过隔离真实栈验证）

**6.6 完成时结果（历史）**：新增真实 PG/Identity 用例 3/3（`group_invitation_policy_matrix_and_pending_convergence_are_real`、`group_role_kick_leave_transfer_disband_matrix_and_snapshot_are_real`、`group_lifecycle_concurrent_transfer_disband_and_invite_are_real`），覆盖邀请 0/1/2 与 owner/admin/普通成员矩阵、pending 复用/取消/接受、角色任免/踢出/退出/转让/解散权限矩阵、唯一 owner、并发转让/邀请/解散、移除与解散后的读取拒绝及 `/internal/v1/rooms/{room_id}/membership-snapshot` 变更；完整 `group_management_integration` 17 用例中 15 passed/2 failed（2 个既有 message ACK/room_seq 失败），`sync_v3_integration` 2/2。`/v1/rooms/group-ids`、`/v1/rooms/group-changes` 仍未实现（群集合/6.9 后续）；6.7/6.8 后续已实现，6.9/6.11 已实现；6.10 后续已完成真实群端到端。测试环境仍为 live 容器停止时从克隆数据卷建立的隔离真实 PostgreSQL/Redis/NATS + Identity 栈，未重启/切换 live、未使用 mock；详情见 [任务 6.6 REPORT](evidence/openim-im-parity/phase6/20261218-groups-lifecycle/REPORT.md)。

- **GRP-INVITE-01**：`need_verification=0/1/2` 与 owner/admin/普通成员邀请矩阵；好友门禁、黑名单/拉黑隐私、目标已 active、成员上限、目标已 pending、响应 201/202/200/409、成员/申请/事件/计数一致；普通成员邀请在 0/2 直接、1 pending；owner/admin 在 1 直接。
- **GRP-INVITE-02**：邀请立即加入与已有 pending 同事务收敛；重复邀请幂等；拒绝/取消/接受/踢出/解散与邀请竞争；不产生重复成员/epoch/计数/通知。
- **GRP-ROLE-01**：owner/admin/member 任免矩阵：admin 仅能管 member、owner 转让/退出特例、不能授予/产生第二 owner；越权 admin/普通成员拒绝；`expected_epoch` 冲突无副作用。
- **GRP-ROLE-02**：转让群主（旧 owner 身份/角色、目标禁言清除、成员集合不变、唯一 owner）、踢出、主动退出、owner 必须先转让/解散、并发转让/退出/解散只一个合法终态；真实成员/任务/推送权限按新版本收敛。
- **GRP-LIFE-01**：owner 解散 active 群：状态终态、全部 active 成员关闭、逐成员控制/计数与一条成员变更、pending 取消、历史消息与旧成员行保留、后续查询/发送/申请/推送拒绝；重复解散稳定终态。
- **GRP-LIFE-02**：被移除/退出/解散用户重新加入必须新 epoch/新成员默认资料；旧 epoch 不复活；消息/已读/历史按新边界；Owner 不可退出/被移除的负向断言。

### 3.6 禁言、公告与策略（6.7）

**6.7 当前结果**：新增真实 PG/Identity 用例 2/2（`group_personal_and_all_member_mute_policy_enforcement_are_real`、`group_policy_updates_and_member_friend_requests_are_real`），覆盖个人禁言/解除/到期恢复、owner/admin/member 权限矩阵、全员禁言/解除与豁免、禁言/全员禁言发送拒绝及无消息/事件副作用、公告/`apply_member_friend` 策略更新、群内成员加好友的 active/self/普通成员限制/owner-admin 豁免/拉黑/幂等/反向自动接受及一般联系人端点不受影响。完整 `group_management_integration` **19 passed/0 failed**（6.7 同时将两个旧群用例的过时 room_seq/旧 ACK 断言按当前最终消息契约更新/删除后通过），定向 contacts 回归 2/2，`sync_v3_integration` 2/2；fmt/check/目标 clippy 通过。验证仍为 live 停止时的隔离真实 PostgreSQL/Redis/NATS/Identity 栈，未重启 live；6.8-6.11 后续已完成；UI 未实现。详情见 [任务 6.7 REPORT](evidence/openim-im-parity/phase6/20261218-groups-policy/REPORT.md)。

- **GRP-MUTE-01**：owner/admin 个人禁言/解除/NULL 清除、到期恢复、owner 不可禁言、admin 仅能禁言 member、`expected_epoch`、实际变化才增 acl；禁言期间发送被拒且无消息/序号/已读/Outbox/推送副作用，解除/到期恢复。
- **GRP-MUTE-02**：全员禁言/解除：owner-only、普通成员发送拒绝、owner/admin 按既有豁免语义、角色变更与禁言同时竞争无半状态；不伪造通知/不改历史/序号；`expected_acl_version` 冲突。
- **GRP-POLICY-01**：公告/策略更新（`need_verification`、`look_member_info`、`apply_member_friend`、`group_type`）实际变化增 profile_version，操作者/时间/响应/同步可见；未授权、非法值、direct/no-op 不产生副作用。
- **GRP-POLICY-02**：`apply_member_friend=0/1` 的群内成员加好友端点：普通成员受限、owner/admin 不受限、active 成员/目标/非自己、拉黑/好友申请隐私与幂等；一般 `POST /v1/contacts/requests` 不受群策略影响；请求失败无群成员/禁言/消息/Outbox 变化。

### 3.7 ACL/推送、同步与端到端（6.8-6.11）

**6.8 当前结果**：内部成员快照已加入 `status/profile_version` 与成员 `membership_epoch`，Realtime 客户端只接受最终形状并独立校验 `acl_version`（消息/成员权限门槛）与 `profile_version`（群资料/会话/离线版本），缺失字段旧快照、版本不足、room 不匹配、空 active/非空 disbanded 或依赖失败均驱逐缓存并 fail-closed。真实双 Gateway/Push E2E 扩展覆盖：群资料更新只增 `profile_version` 不改 `acl_version`；成员移除后旧连接不再收到新消息；重入产生新 epoch 并按新 ACL 恢复接收；解散后快照为空、所有旧连接不再收到消息；两节点 token/租约/consumer 清理保持原语义。Realtime lib **81/81**、真实双 Gateway/Push E2E **1/1**、完整 `group_management_integration` **19/19** 回归通过；无新迁移。验证使用隔离真实 PostgreSQL/Redis/NATS/Identity 与临时隔离 Collaboration/Gateway/Push（live 未重启）；离线通知服务及消费者（9.x）未实现，本轮仅完成其可读取的版本/快照与 Push 侧收敛，不宣称离线通知 E2E 完成。详细证据见 [任务 6.8 REPORT](evidence/openim-im-parity/phase6/20261218-groups-acl-push/REPORT.md)。

**6.9 当前结果**：`/v1/sync` 升级为唯一最终 v5；新增 `groups`/`group_members`/`group_join_requests` 真实 PG/Identity 页段和 `GET /v1/rooms/group-ids`、`GET /v1/rooms/group-changes`。`sync_v5_integration` **5/5** 覆盖双设备、权限边界、群/成员/申请完整轮次分页、移除/重入新 epoch、分页失败重试、重建服务后的 token 恢复、全量/增量 group ID/changes、direct 过滤和历史覆盖不足 reset；Collaboration lib **54/54**、完整 `group_management_integration` **19/19**、`pin_integration` **3/3**、Web `typecheck` 与定向 `chat-validation.test.mjs` 通过，协作包 scoped `fmt --check`/`cargo check`/目标 clippy exit 0。`stickers_integration` 运行时因隔离栈缺少 Files 服务未执行成功，不计入 6.9 通过证据。2.4/2.5 其余最终集合、Web/Electron v5 全量迁移与 UI 尚未完成（6.10 真实群 E2E 见后续任务结果）；无 live 切换、无 mock。
**6.10 当前结果**：新增并执行真实群端到端 [group_e2e.mjs](evidence/openim-im-parity/phase6/20261218-groups-e2e/scripts/group_e2e.mjs)：owner 建群（真实头像上传/确认）→ 普通成员 pending invite → owner 审批 → 自助申请 → owner 审批 → 升 admin → 禁言/`muted` 拒绝 → 真实 WebSocket v5 建连 → HTTP 群消息 → 真实 `msgtransfer`/`msgpersist`/`realtime-push`/Gateway → 客户端收到 `message.created`（`room_seq=1`）→ 历史持久化 → 头像 Files grant 和实际文件读取 → 踢出/退出拒绝 → owner transfer → 解散后读写拒绝。脚本输出见 [group-e2e-run.log](evidence/openim-im-parity/phase6/20261218-groups-e2e/logs/group-e2e-run.log)；数据库终态见 [db-verification.log](evidence/openim-im-parity/phase6/20261218-groups-e2e/logs/db-verification.log)：room `disbanded`/`acl_version=9`/`last_seq=1`，active members 0，两项申请 accepted，消息/搜索任务/room event 各 1，Outbox 8 条（含 `file.reference.confirmed`、`file.scope.released`），Files 头像 `room_avatar`/`ready` 且引用已释放。Push worker 计量 `events_processed=1`/`target_connections=1`/`node_publishes=1`。详见 [任务 6.10 REPORT](evidence/openim-im-parity/phase6/20261218-groups-e2e/REPORT.md)。本轮不修改生产代码，未发现产品缺陷；E2E 使用隔离真实依赖栈，无 mock、live 未重启。
**6.11 当前结果**：新增真实 PG/Identity 用例 `group_blacklist_friend_gate_privacy_and_permission_negatives_are_real`（1/1），覆盖非好友/拉黑目标建群与邀请拒绝且无 room/成员/control/pending 副作用；拉黑不删除既有群成员、不改变群状态/事件且 active 成员按群成员/禁言/ACL 规则仍可写；`look_member_info=1` 普通成员读成员列表/他人资料拒绝、本人可读；非成员读详情/摘要/成员/成员 ID/room 申请列表拒绝；普通成员不能查看/接受他人入群申请，不能改资料/任免/禁言/移除/转让/解散，均无成员/申请/版本/事件副作用；并发 owner profile PATCH 同版本恰好一胜一 `profile_version_conflict`，无 group 事件；非成员发送 `not_room_member` 且房间序号/事件不变。完整 `group_management_integration` **20/20**（既有 19 用例继续通过，含并发/生命周期/禁言/申请/成员边界）；scoped fmt/check/workspace check/目标 clippy exit 0。本轮只新增测试，生产逻辑未修改，未发现待修缺陷。2.4/2.5 其余最终集合、Web/Electron 全量 v5 迁移、UI 与后续独立验收尚未完成；无 live 切换、无 mock。

- **GRP-ACL-01**：真实双 Gateway/Push + 成员快照/ACL 版本：成员移除、退出、解散、转让、重入/旧 epoch 混用时，新消息读取/推送/离线候选一律按当前版本，旧快照不得继续投递；推送目标被移除后无继续送达。
- **GRP-ACL-02**：群资料版本与成员版本供会话/推送/离线通知读取；版本更新与真实 PG/Redis 状态一致，不将 profile_version/acl_version 混用；失败/旧版本 fail-closed（6.8/9.x 联动）。
- **GRP-SYNC-01**：唯一最终 `/v1/sync` v5 群/成员/申请权威集合：6.9 已交付 token v5、group/member/request 页段、双设备、删除/重加、分页失败不推进与重建服务恢复验证；断线重连的真实 Gateway/Web 全链路及 2.4/2.5 其余最终集合仍待后续任务，不用旧 v4 结果替代。
- **GRP-E2E-01**：真实依赖栈全流程：创建→申请/邀请审批→角色/禁言→群消息/推送/文件头像→退出/踢出/转让/解散；检查成员/版本/控制/Outbox/消息/权限终态；保存证据，缺陷关闭（6.10）。
- **GRP-NEG-01**：权限/隐私/并发负向：普通成员越权改群资料/角色/禁言/审批/踢出、非成员读取、伪造版本/epoch、重复处理/失效申请、黑名单/好友门禁/群内消息写入不变；断言越权拒绝且无成员/权限/消息/事件副作用（6.11）。
- **GRP-UI-01**：11.6/11.13/11.15 真实打包 Electron：群创建/申请/成员/角色/禁言/公告/邀请/踢出/转让/退出/解散，真实加载/空/错/权限/冲突、键盘/焦点/ARIA/对比度/reduced-motion、IPC allowlist 窄化；未执行前 UI 不能写成完成。

## 4. 真实依赖、并发与证据预算

- 所有数据库用例在真实 PostgreSQL、真实 Identity 上执行；图片/群头像走真实 Files/MinIO；消息/推送/ACL 用例走真实 Redis/NATS JetStream/Gateway/Realtime Push；不允许以 SQLite、内存 map、mock 路由或固定成功替代。所有迁移测试通过真实 migrator/runtime 角色，先备份后升级。
- 普通群接口至少覆盖 1/5/10 并发档的读写/越权/冲突抽样；创建/邀请/审批/角色/禁言/退出/解散/成员增量按并发竞争矩阵执行；500 成员上限和真实大群分页是固定边界；性能/容量最终证据按 12.4 和既有整体验收计划冻结，不能用小样本替代 500 成员/大群预算。
- 每个用例保存被测 revision、分支、环境、fixture 用户/群/成员 ID、命令、退出码、关键输出、观察窗口和失败原始日志；失败/blocked 不可用其他通过项抵消。旧 G2 证据在字段/响应/权限语义改变后按受影响范围重跑，不能自动当作 6.x 通过。
- 任务 6.1 的文档验证见 [任务 6.1 证据](evidence/openim-im-parity/phase6/20261218-groups-contract/REPORT.md)；任务 6.2 的迁移/回填/约束/权限结果见 [任务 6.2 证据](evidence/openim-im-parity/phase6/20261218-groups-migration/REPORT.md)；任务 6.3 的群创建/资料/策略/头像结果见 [任务 6.3 证据](evidence/openim-im-parity/phase6/20261218-groups-profile/REPORT.md)；任务 6.4 的入群申请/审批/查询/计数结果见 [任务 6.4 证据](evidence/openim-im-parity/phase6/20261218-groups-requests/REPORT.md)；任务 6.5 的成员读面/增量/资料/摘要结果见 [任务 6.5 证据](evidence/openim-im-parity/phase6/20261218-groups-members/REPORT.md)；任务 6.6 的邀请/角色/生命周期结果见 [任务 6.6 证据](evidence/openim-im-parity/phase6/20261218-groups-lifecycle/REPORT.md)；任务 6.7 的禁言/公告/策略与群内成员加好友结果见 [任务 6.7 证据](evidence/openim-im-parity/phase6/20261218-groups-policy/REPORT.md)；任务 6.8 的成员快照/ACL/群资料版本与 Push 权限结果见 [任务 6.8 证据](evidence/openim-im-parity/phase6/20261218-groups-acl-push/REPORT.md)；任务 6.9 的同步/群 ID/群增量结果见 [任务 6.9 证据](evidence/openim-im-parity/phase6/20261218-groups-sync/REPORT.md)；任务 6.10 的真实群端到端结果见 [任务 6.10 证据](evidence/openim-im-parity/phase6/20261218-groups-e2e/REPORT.md)；任务 6.11 的权限/隐私/并发负向结果见 [任务 6.11 证据](evidence/openim-im-parity/phase6/20261218-groups-negative/REPORT.md)。
