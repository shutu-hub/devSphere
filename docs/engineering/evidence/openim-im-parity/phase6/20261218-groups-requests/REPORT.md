# openim-im-parity Phase 6：入群申请、审批与查询（任务 6.4）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 6.4。状态：**6.4 入群申请/直接加入、接受/拒绝、收到/发出/群内/指定用户查询、未处理计数、重复幂等和 pending 收敛已实现，真实 PostgreSQL/Identity 集成用例 6/6 通过；6.5-6.11 与群管理 UI 未实现。验证在 live 容器因 WSLService 重启停止后，于克隆真实数据卷的隔离 PostgreSQL/Redis/NATS + 编译 Identity 的隔离栈执行；未重启/切换 live，未使用 mock。**

关联：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[任务 6.3 证据](../20261218-groups-profile/REPORT.md)、[任务 6.2 证据](../20261218-groups-migration/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现范围

- 修改 `syncwave-rust/services/collaboration/src/service.rs` / `src/http.rs`：
  - 新增 `POST /v1/rooms/{room_id}/join-requests`（本人申请/模式 2 直接加入）、`GET /v1/rooms/join-requests?direction=incoming|outgoing`、`GET /v1/rooms/join-requests/count`、`GET /v1/rooms/{room_id}/join-requests`、`GET /v1/rooms/{room_id}/join-requests/{user_id}`、`POST /v1/rooms/join-requests/{request_id}/accept|reject`。
  - `need_verification=0/1` 创建或复用 pending、`2` 直接加入；同一 `(room_id,user_id)` 仅一条 pending；已有 active 成员返回 `already_member`；new/existing pending/join 按 201/200 返回。
  - 接受与成员写入、`acl_version` 递增、新成员 `member_acl_version`、控制事件与 `room.member.changed` Outbox 同事务；失败（上限、目标已 active、终态/权限冲突）无成员/事件/计数副作用；重复接受/拒绝幂等，相反动作 `group_request_conflict`。
  - 申请、拒绝、系统取消不写消息、`room_events`、Outbox，不推进 `last_seq`/`last_change_seq`/`last_activity_at`；群解散、直接加入、已有 pending 时立即邀请均在同一事务取消 pending。
  - 查询带真实权限/active 群过滤、`status`/`room_id` 过滤、`created_at DESC,id DESC` 分页和失效游标拒绝；未处理计数仅统计当前 active owner/admin 管理的 active 群 pending。
  - 抽取 `insert_group_member_in_tx` 统一成员加入（新元数据、ACL/版本、控制/Outbox），`add_member` 立即邀请路径也改为取消已有 pending；`disband_room` 增加 pending 批量取消；房间锁行增加 `status`/`last_seq` 用于接受和校验。
- 新增测试（`group_management_integration.rs`）：
  - `group_join_request_flow_queries_idempotency_and_versions_are_real`
  - `group_direct_join_pending_cancellation_disband_and_errors_are_real`
  - `group_join_request_concurrent_decisions_and_duplicate_creation_are_real`
  - `group_join_request_member_limit_failure_is_atomic_and_retryable`
  - `group_join_request_accept_and_immediate_invite_race_is_linearized`
  - `group_pending_invite_source_is_listed_and_accepted_through_same_decision_path`
- 本轮无数据库迁移变更；继续使用 0010 及 runtime/migrator 权限。邀请创建 pending 的端点仍属任务 6.6；本报告中的 invite-source 用例以真实 PostgreSQL 中插入的 invite pending 行验证 6.4 的查询和接受路径，未宣称邀请创建 API 已完成。

## 2. 验证环境事故与隔离真实依赖

- 2026-12-18 本轮开始时 WSL CLI 仍不可用，先以 WSL 内一次性 cron 任务运行 cargo；首个 6.4 集成测试于 12:34:04 开始后，WSLService 在 12:34:20 重启，**14 个 live Syncwave 容器全部 `Exited(255)`**（PostgreSQL、Identity、Collaboration、Redis、NATS 等）；Identity/Collaboration health 连接失败。首个测试未产生结果，未计为通过。
- 未执行 `docker start`/compose 重启或切换 live 服务。WSL CLI 随后恢复；为完成真实依赖验证，使用停止状态的 live 数据卷**克隆**出的 `syncwave-jw-pg-data`、`syncwave-jw-redis-data`、`syncwave-jw-nats-data`，在独立网络 `syncwave-jw-isolated` 启动真实 PostgreSQL 17、Redis 7、NATS 2.11 和从现有编译产物启动的 Identity 服务；隔离栈使用独立容器名与网络别名，不修改 live 容器/卷，不使用 mock。
- 隔离测试通过 `logs/run-collaboration-isolated-cargo.sh`（仅将 runner 网络替换为 `syncwave-jw-isolated`）执行；其余 cargo 镜像、缓存卷、env 文件和测试代码与标准 runner 相同。隔离栈状态和 Identity/PG 健康检查见 [isolated-test-environment.log](logs/isolated-test-environment.log)；过程中 WSL/cron 清理和 live 故障记录见 [live-dependency-outage.log](logs/live-dependency-outage.log)。
- 隔离测试容器当前保持运行以支持后续测试轮次；live 容器仍未重启。所有 live 重启/切换仍需用户明确授权。

## 3. 真实验证结果

| 验证 | 结果 | 原始日志 |
|---|---|---|
| 6 个新增真实 PG/Identity 6.4 用例 | **6/6 passed**（每个单独运行均通过） | [flow](logs/cargo-test-join-flow-isolated.log)、[direct](logs/cargo-test-join-direct-isolated.log)、[concurrency](logs/cargo-test-join-concurrency-isolated.log)、[limit](logs/cargo-test-join-limit-isolated.log)、[accept/invite race](logs/cargo-test-join-accept-invite-race-isolated.log)、[invite source](logs/cargo-test-invite-source-isolated.log) |
| `group_management_integration` 全套（10 用例） | **8 passed / 2 failed**：6.4 新用例、6.3 群资料用例及既有 group creation/invite/scale 用例通过；2 个旧用例仍在 message 发送后的 `room_seq` ACK 断言失败（left Null/right 1；既有消息链路/live msgtransfer 问题，不是 6.4 回归），不计为全套通过 | [cargo-test-group-management-isolated.log](logs/cargo-test-group-management-isolated.log) |
| `sync_v3_integration` | **2/2 passed** | [cargo-test-sync-v3-isolated.log](logs/cargo-test-sync-v3-isolated.log) |
| 最终格式/编译/clippy | `cargo fmt --all` exit 0；`fmt --all -- --check` exit 0；`cargo check --workspace --locked` exit 0；6.4 变更目标 clippy（允许既有 lib lint 分类）exit 0 | [cargo-fmt.log](logs/cargo-fmt.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-group-requests.log](logs/cargo-clippy-group-requests.log) |
| 证据一致性检查 | 15 项检查全部通过（含 6 个新用例、8/2 全套结果、已知失败、sync、质量检查和隔离环境边界；未把既有失败计为通过） | [groups-requests-evidence-check.log](logs/groups-requests-evidence-check.log) |

验证要求映射：

- **真实并发**：接受 vs 拒绝竞争只一个成功终态，另一个 `group_request_conflict`；接受 vs 立即邀请竞争只一条成员路径，另一路径 `member_exists`/`group_request_conflict`；并发重复申请只一行 pending、返回同一 request。
- **无部分入群/计数一致**：已满 500 成员时接受返回 `room_member_limit`，请求保持 pending、成员/ACL/事件不变；移除一个成员后重试成功。接受、拒绝、取消均通过 PostgreSQL 行锁/事务和唯一 pending 索引验证；计数和列表在 active owner/admin 范围一致。
- **通知/同步边界**：请求创建、拒绝、系统取消不写消息/`room_events`/Outbox、不更新 `last_activity_at`；接受/立即加入按既有成员集合变化写控制/Outbox 与 ACL，未产生额外通知消息；`sync_v3_integration` 通过。`/v1/sync` v5 的群/申请片段仍按契约留给 6.9。

## 4. 验收映射与已知限制

- 覆盖 GRP-REQUEST-01/02/03/04/05/06/07 的主要执行路径；邀请创建 pending 的 API（`need_verification` 对邀请人的 0/1/2 矩阵）归任务 6.6，未在本任务宣称完成；指定用户查询、收到/发出分页、权限/游标过滤、`cancelled` 在目录/计数中的排除均已覆盖。
- 既有 `group_management_integration` 2 个失败保留为已知失败：`group_profile_roles_mutes_and_mute_all_are_versioned_without_events`（行 327）与 `owner_transfer_removal_matrix_disband_and_router_snapshot_are_real`（行 866），均在发送消息后的 `room_seq` 断言失败，不是 6.4 入群申请/审批结果；未删除断言求绿。
- 6.4 的验证使用隔离真实依赖，原因是 live 容器在 WSLService 重启后停止且未获重启授权；该证据不能替代 live 栈恢复后的最终独立验收。6.5-6.11 与 UI/Electron 未实现；5.7 仍被 2.4/2.5 的 v5 前置阻塞。

## 5. 后续

6.5 成员读面/增量/批量/IDs、6.6 邀请/角色/退出/解散生命周期与邀请审批策略、6.7 禁言/策略、6.8 ACL/Push、6.9 `/v1/sync` v5、6.10 E2E、6.11 负向/独立验证及 11.6 群管理 UI 均未完成。live Syncwave 容器仍需授权后恢复；隔离测试栈应在 live 恢复或任务结束后清理/切回。

## 6. 证据文件

- 代码：[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[error.rs](../../../../../../syncwave-rust/services/collaboration/src/error.rs)。
- 测试：[group_management_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/group_management_integration.rs)。
- Runner/环境：[run-collaboration-isolated-cargo.sh](logs/run-collaboration-isolated-cargo.sh)、[run-collaboration-isolated-logged.sh](logs/run-collaboration-isolated-logged.sh)、[isolated-test-environment.log](logs/isolated-test-environment.log)、[live-dependency-outage.log](logs/live-dependency-outage.log)。
- 最终收口脚本与日志：`capture.js`、`check-links.js`、`collect-openspec-progress.js`、`collect-git.js`、`openspec-progress.log`、`openspec-validate-*.log`、`links-check.log`、`git-revision.log`、`worktree-status.log`、`artifact-sha256.txt`（见本目录 `logs/`）。
