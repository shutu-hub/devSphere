# openim-im-parity Phase 6：群组权限/隐私/并发负向测试（任务 6.11）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 6.11。状态：**6.11 实现与自测完成**。本轮新增群组权限/隐私/黑名单/并发版本冲突/群写入规则负向矩阵，完整 `group_management_integration` **20/20** 通过；无生产逻辑修改、无迁移、无 Web 改动。不是最终独立验收，6.10 真实群 E2E、2.4/2.5 其余最终集合、Web/Electron v5 全量迁移、UI 与最终独立验收仍未完成。

关联：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现范围

- 在 [group_management_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/group_management_integration.rs) 末尾新增真实 PG/Identity 用例 `group_blacklist_friend_gate_privacy_and_permission_negatives_are_real`；生产代码、schema、迁移、内部事件和 Web 均未修改。
- 覆盖的负向边界：
  - **好友门禁与黑名单**：非好友、被拉黑用户作为建群初始成员或邀请对象均返回 `403 friendship_required`；普通成员邀请非好友同样被拒绝；失败不创建 room、不新增 group/control 事件、不新增待处理申请。
  - **拉黑不破坏既有群成员事实**：拉黑既有群成员后，该成员仍为 active；群状态/控制/Outbox 事件不变；其仍按当前成员/禁言/ACL 规则发送群消息。这是关系链契约“拉黑只影响关系事实，不删除既有 `rooms`/`room_members`/消息/权限事实”的负向确认。
  - **隐私读面**：非成员读群详情/摘要/成员/成员 ID 被 `not_room_member` 拒绝；`look_member_info=1` 时普通成员读成员列表、他人成员详情被 `group_member_visibility_forbidden` 拒绝，本人成员详情仍可读；owner 可读。
  - **入群申请隐私与越权**：普通成员读取 room 入群申请列表被 `403 forbidden` 拒绝、全局 incoming 列表不包含他人申请、按用户查询被拒绝、无法接受申请；owner 可见传入申请；拒绝后申请仍为 pending。
  - **权限负向与无副作用**：普通成员尝试修改群资料、任免角色、禁言、移除成员、转让群主、解散群、接受入群申请全部被 `403 forbidden` 拒绝；active 成员数、ACL/profile 版本、room state、room 事件和申请状态保持不变。
  - **并发版本负向**：owner 并发发起两个同 `expected_profile_version` 的群资料 PATCH，恰好一个成功，另一个返回 `409 profile_version_conflict`；最终版本只增加一次，名称等于成功响应，`acl_version` 不变，且无 group 事件。
  - **群写入规则**：非成员发送消息被 `not_room_member` 拒绝，room 状态、序号和事件无变化；被拉黑但仍为 active 的成员发送仍成功。
- 既有 19 个真实用例继续通过，覆盖群创建/邀请/申请/成员读面/角色/禁言/转让/解散/移除/成员增量/并发竞争等边界；任务 6.11 不修改这些实现，只新增负向测试并执行全量回归。
- 未发现生产缺陷，因此没有缺陷修复或契约放宽。

## 2. 环境

- live Syncwave 容器仍为 `Exited (255)`，未重启/切换；本轮未做 live 操作。
- 测试使用隔离网络 `syncwave-jw-isolated` 的真实 PostgreSQL/Redis/NATS/Identity + 进程内真实 Collaboration router；无 mock、无内存替身。
- 隔离栈从 live 停止时的数据卷克隆；live 未被修改。完整容器状态、服务健康检查与测试目标见 [isolated-test-environment.log](logs/isolated-test-environment.log)。
- 工作区持续存在并行 Social/Files 改动；本轮测试 runner 保留测试专用 `SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN` 注入（应对并行 Social 集成新增的配置键），未写入生产配置；6.11 证据仅绑定群组测试及相关文档。
- 未提交、未推送、未归档、未部署。

## 3. 验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 新增负向用例定向运行 | **1/1 passed**（command filter） | [cargo-test-negative-filtered.log](logs/cargo-test-negative-filtered.log) |
| 完整 `group_management_integration` | **20/20 passed**（新增 1 + 既有 19，含并发与真实 PG/Identity 副作用断言） | [cargo-test-group-management-isolated.log](logs/cargo-test-group-management-isolated.log) |
| 协作包 scoped 格式 | `cargo fmt -p` exit 0；`cargo fmt -p -- --check` exit 0 | [cargo-fmt-collaboration.log](logs/cargo-fmt-collaboration.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Workspace check | `cargo check --workspace --locked` exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| 目标 clippy | `clippy -p syncwave-collaboration --features integration --test group_management_integration --locked -- -D warnings`（允许既有 lint 分类）exit 0 | [cargo-clippy-group-negative.log](logs/cargo-clippy-group-negative.log) |
| 证据一致性检查 | **14/14** | [groups-negative-evidence-check.log](logs/groups-negative-evidence-check.log) |
| OpenSpec | 两个 change strict valid；进度 **43/126**（remaining 83，task_id=53 done=true，6.11 已勾选） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log) |
| Markdown 相对链接 | 1907 条全部存在（77 个文件） | [links-check.log](logs/links-check.log) |
| Git / 工作树 / 证据清单 | 分支/HEAD、目标文件状态与 SHA-256 清单（未提交/推送/归档/部署） | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 限制与边界

- 6.10 真实群端到端（创建/申请/角色/禁言/消息/推送/文件/离开/解散）尚未实现/执行；本轮只提供权限/隐私/并发负向和既有群能力回归，不替代端到端验收。
- 2.4/2.5 的本人资料/设置、会话、通知接收设置等其余最终同步集合仍未完成；5.7 关系片段已有 v5 载体但自身双设备/失败/重连验收未执行；Web/Electron 全量 v5 迁移（2.6/2.7）、UI（11.6/11.13/11.15）与最终独立验收仍未完成。
- 验证边界是真实隔离 PostgreSQL/Identity/Redis/NATS 与进程内 Collaboration router；不包含真实 Gateway BFF、浏览器/Electron 断线重连、Files/Push 全链路或性能预算。本次测试通过 `send_message` 仅验证写入权限拒绝/允许，不把异步消息中转/持久化的端到端状态作为 6.11 证据。
- 全局 `cargo fmt --all -- --check` 仍受并行 Social/Files 文件影响；本轮只声明协作包 scoped 格式检查通过。
- 6.11 未运行 Web 测试；无 Web 改动。旧版本协议/WS v4/消息指纹等历史债务仍按对应最终化任务处理；本轮未新增或保留双版本兼容。
- 本轮不调用 live 或生产服务，不声称生产可用、归档或发布。

## 5. 主要文件

- [group_management_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/group_management_integration.rs)（新增负向用例）
- [群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)
- [程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 环境、测试、质量、OpenSpec、链接与清单日志见本目录 `logs/`。
