# openim-im-parity Phase 6：群组契约、权限矩阵与验收计划（任务 6.1）

日期：2026-12-18（Asia/Shanghai；命令日志为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 6.1。状态：**群组端点/字段/角色-权限矩阵/状态机/迁移与验收计划已冻结；本轮只产出契约/验收计划，不改产品代码、不执行群组实现/迁移测试、不重启 live；6.2-6.11 未完成，5.7 仍被 2.4/2.5 的 `/v1/sync` v5 前置阻塞。**

关联：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[openim-groups 规格](../../../../../../openspec/changes/openim-im-parity/specs/openim-groups/spec.md)、[G2 群管理设计](../../../../../../openspec/changes/g2-contacts-groups/design.md)、[G2 UI 合同](../../../../../../docs/engineering/contacts-groups-ui-design-contract.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 交付内容

- 新建 [群组契约](../../../../../../docs/engineering/openim-groups-contract.md)：
  - OpenIM `group` 能力到 Syncwave 的端点映射；继续复用 `/v1/rooms`/`room_members`，不新增第二套群资源。
  - 群字段/策略、成员字段、入群申请字段和响应形状；明确 `need_verification` 0/1/2、`look_member_info`、`apply_member_friend`、群内成员资料的语义和默认值。
  - owner/admin/member/非成员权限矩阵，覆盖创建、资料/策略、邀请、入群申请审批/查询/计数、成员读面、角色、禁言、转让、退出、解散、群内成员加好友。
  - 群/成员/申请状态机、pending 唯一、并发终态、邀请立即加入与审批、pending 自动取消、群解散、版本/派生计数和既有控制/Outbox 边界。
  - 任务 6.2 的 `0010_openim_groups.sql` 迁移计划：`rooms` 扩展列、`room_members` join_source/inviter/operator/group_nickname/member_ex/member_acl_version、`group_join_requests` 及约束/部分唯一索引/查询索引/授权；保留现有群/成员/角色/禁言数据，无外键/UUID。
  - 现有 G2 群功能扩展表、与 OpenIM 的明确差异/限制、后续 6.2-6.11 与 11.6/11.13/11.15 的边界。
- 新建 [群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)：
  - 映射 openim-groups 规格的 6 个需求、17 个场景到 39 个计划验收用例 ID（GRP-*）；覆盖迁移、创建/资料、入群申请、成员读面、邀请/角色/生命周期、禁言/策略、ACL/推送、同步 v5、E2E/负向、UI。
  - 明确真实 PostgreSQL/Identity/Files/Redis/NATS/Gateway/Electron、备份/升级/回填、1/5/10 并发抽样、500 成员边界及证据路径；当前所有实现用例为**计划/未执行**。
- 更新 [整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md) 群组章节、[G2 UI 合同](../../../../../../docs/engineering/contacts-groups-ui-design-contract.md) 群组扩展登记、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md) 契约索引、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md) §3.20、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md) 和任务 6.1 勾选。

## 2. 冻结的关键实现约束

- 复用 G2 群/成员表、角色/禁言/转让/退出/解散矩阵和 500 成员上限；初始成员/被邀请人继续要求 creator/inviter 当前好友，不采用 OpenIM 的宽松全站发现/无好友默认。
- `need_verification` 采用 0/1/2：0=申请需审批、成员邀请直接；1=申请及普通成员邀请需审批、owner/admin 邀请直接；2=直接加入。创建/迁移旧群默认 0，以保留 G2 普通成员邀请直接加入，同时把新增自己入群申请纳入审批。
- `group_type` 目前仅允许 OpenIM WorkingGroup=2；`look_member_info`/`apply_member_friend` 为 0/1 策略，限制普通 active 成员，owner/admin 不受限；公开资料仍由 Identity 读取，不复制任何资料副本。
- `expected_profile_version` 覆盖全部群资料/策略；成员/角色/禁言/成员资料/接受入群/转让/解散维护 `acl_version` 与 `member_acl_version`；成员增量使用 member_acl_version 快照；群加入集合增量使用既有 `user_control_events`，游标无法覆盖历史返回 `reset_required`。
- 入群申请/pending 有唯一部分索引；接受/拒绝/邀请/直接加入/解散/角色竞争在房间锁下同事务收敛；system cancel 不算未处理计数；申请/邀请创建、拒绝、取消、解散不写消息/序号/Outbox/系统通知消息，真实成员集合变化才沿用现有控制/Outbox 链路。
- 当前 `/v1/sync` 仍为 v4；6.1 明确 v5 群/成员/申请片段由 6.9 完成，依赖 2.4/2.5；5.7 仍阻塞，不用 v4 结果冒充 v5。

## 3. 验证

本轮是文档/契约任务，**未改产品代码，没有运行群组实现/迁移测试**；以下为可验证的文档与跟踪检查：

| 验证 | 结果 | 原始日志 |
|---|---|---|
| OpenSpec `openim-im-parity` strict validate | valid，exit 0 | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log) |
| OpenSpec `im-openim-message-pipeline` strict validate | valid，exit 0 | [openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| OpenSpec apply 进度 | **34/126**，remaining 92，task 6.1 done=true、5.7 仍未完成（task_id=43） | [openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json) |
| 群组契约覆盖检查 | 6 个 requirement、17 个 scenario 全部映射；39 个验收用例 ID；契约章节/关键词 0 缺失；6.1 已勾选 | [group-contract-coverage.log](logs/group-contract-coverage.log) |
| 相对链接检查 | 全部存在（详见日志） | [links-check.log](logs/links-check.log) |
| revision/工作区 | `ea69b4ca...` / `refactor`；工作区相关未提交文件记录 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log) |
| 证据哈希 | 当前 6.1 文档/日志清单 | [artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 未完成/风险

- 6.2-6.11 全部未实现，群管理 UI（11.6/11.13/11.15）未实现；6.10/6.11 的真实依赖 E2E/负向验证尚不存在，不能以本报告代替。
- 迁移 `0010_openim_groups.sql` 尚未编写/应用到真实 PG；6.2 必须在备份后验证旧群/成员/角色/禁言数据保留、新列回填、约束/索引/无外键/runtime 权限。6.5/6.6 必须同步维护 `member_acl_version` 并更新既有 G2 测试；6.6 的 `need_verification=1` 普通成员邀请将把该端点路径变为 202/申请响应，实施时须按契约更新测试与 UI，不得删除既有好友门禁/上限/并发断言。
- `group_type` 仅 2、群内资料不复制 Identity 公开资料、申请不生成 OpenIM 系统消息/离线通知等差异已冻结；后续若扩大类型、通知或公开发现必须先更新契约/验收，不可静默放宽。
- 任务 5.7 仍被 2.4/2.5 `/v1/sync` v5 前置阻塞；本轮未处理也未改变该阻塞。未重启/切换 live，未提交/推送/归档/部署；未修改旧 5.x 证据目录/manifest。

## 5. 后续

下一可执行任务是 6.2 真实 PostgreSQL 前向迁移（0010）与迁移/回填/无外键/权限证据；随后 6.3 资料/创建、6.4 入群申请、6.5 成员读面、6.6 邀请/角色/生命周期、6.7 禁言/策略、6.8 ACL/Push、6.9 `/v1/sync` v5、6.10 E2E、6.11 负向测试。任务 6.9 仍依赖 2.4/2.5；5.7 不因群组契约自动解除阻塞。
