# openim-im-parity Phase 6：成员快照/ACL/群资料版本与 Push 权限收敛（任务 6.8）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 6.8。状态：**6.8 内部成员快照扩展 `status/profile_version` 与成员 `membership_epoch`，Realtime Push/Router 最终形状与 ACL/资料版本 fail-closed 已实现；真实双 Gateway/Push E2E、Realtime unit 与群组回归通过。离线通知消费者（9.x）、6.9-6.11/UI 和 group-ids/group-changes 未实现。**

关联：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[Realtime Push 契约](../../../../../../docs/engineering/openim-realtime-ephemeral-push-contract.md)、[任务 6.7 证据](../20261218-groups-policy/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现范围

- Collaboration `GET /internal/v1/rooms/{room_id}/membership-snapshot` 最终响应扩展为：
  - `{room_id,status,acl_version,profile_version,members:[{user_id,role,membership_epoch,join_seq,muted_until}]}`；
  - `status` 为 `active|disbanded`；只返回 active 成员，disbanded 时成员为空；`profile_version` 与 `acl_version` 独立。
- Realtime 内部客户端与 `realtime-push` / `realtime-router`：
  - 只解析最终快照形状，要求 `status`、`profile_version`、成员 `membership_epoch` 必须存在；删除旧的可选 `active` 默认兼容字段。
  - 快照校验：room 匹配、正数 `acl_version/profile_version`、`acl_version >= event.room_acl_version`、`status` 合法、active 必须非空、disbanded 必须为空、成员 epoch/join 边界有效；`profile_version` 不得替代 ACL 门槛。
  - 旧快照/结构非法、版本不足、room 不匹配、依赖失败、缓存过期均驱逐旧缓存且最多刷新一次，不回退旧成员； disbanded 空快照按无目标处理，active 空快照 fail-closed。
  - 移除旧 `active` 默认过滤后，活跃成员与 `join_seq` 边界仍由当前最终快照决定。
- 真实双 Gateway/Push E2E 在任务 3.5 测试基础上扩展：
  - 群资料更新只递增 `profile_version`、不改变 `acl_version`，快照版本一致；
  - 移除成员后，仍保持连接的两个 Gateway 旧连接不再收到新消息；
  - 重新加入后成员为新 epoch，按新 ACL 刷新快照并恢复接收；
  - 解散后快照 `status=disbanded`、成员为空、ACL 递增，旧连接均不再收到消息；
  - 继续验证原有持久/临时/在线/非成员/sender_sync 过滤与节点投递、consumer/owner 清理。
- 无数据库迁移；不改变消息帧字段或协议版本。

## 2. 验证环境

- live Syncwave 容器仍为 `Exited(255)`：2026-12-18 12:34 WSLService 重启导致，未执行重启/切换 live。
- 使用隔离网络 `syncwave-jw-isolated`：真实 PostgreSQL/Redis/NATS（克隆停止数据卷）、真实 Identity 与临时隔离 Collaboration 服务（容器 `syncwave-jw-collaboration`，只读挂载已编译 `collaboration-server`）；测试进程启动两个真实 `realtime-gateway` 与真实 `realtime-push`。无 mock、无内存替身。
- 隔离测试容器、live 仍停止状态、Identity/Collaboration 健康与 PostgreSQL probe 见 [isolated-test-environment.log](logs/isolated-test-environment.log)。隔离 Collaboration 容器当前继续运行，live 未恢复。

## 3. 真实验证结果

| 验证 | 结果 | 原始日志 |
|---|---|---|
| Realtime unit（含旧快照拒绝、profile/ACL 不混用、缓存刷新/驱逐） | **81/81 passed** | [cargo-test-realtime-lib.log](logs/cargo-test-realtime-lib.log) |
| 真实双 Gateway/Push E2E（任务 3.5 场景 + 6.8 资料版本/移除/重入/解散） | **1/1 passed** | [cargo-test-push-acl-e2e.log](logs/cargo-test-push-acl-e2e.log) |
| `group_management_integration` 回归 | **19/19 passed** | [cargo-test-group-management-isolated.log](logs/cargo-test-group-management-isolated.log) |
| 格式/编译/clippy | `cargo fmt --all`、`fmt --check`、`cargo check --workspace --locked`、Realtime 集成目标 clippy、Collaboration 群测试目标 clippy 全部 exit 0 | [cargo-fmt.log](logs/cargo-fmt.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-realtime.log](logs/cargo-clippy-realtime.log)、[cargo-clippy-group-snapshot.log](logs/cargo-clippy-group-snapshot.log) |
| 隔离 Collaboration 构建 | `cargo build -p syncwave-collaboration --bin collaboration-server --locked` exit 0 | [cargo-build-collaboration-server.log](logs/cargo-build-collaboration-server.log) |
| 证据一致性检查 | 14 项全部通过 | [groups-acl-push-evidence-check.log](logs/groups-acl-push-evidence-check.log) |
| OpenSpec | 两个 change strict valid；进度 **41/126**（remaining 85，task_id=50 done=true，6.8 已勾选） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log) |
| Markdown 相对链接 | 1823 条全部存在（75 个文件） | [links-check.log](logs/links-check.log) |
| Git/工作树/证据清单 | 分支/HEAD、目标工作树、50 项 SHA-256 清单记录（无提交/推送/归档/部署） | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 覆盖与限制

- **GRP-ACL-01**：移除/重入/解散的真实双 Gateway/Push 路径已验证；旧连接在成员移除与解散后不再收到新消息，重入必须使用新 epoch/新 ACL 快照恢复。移除事件的快照 ACL 门槛强制缓存刷新；单元测试覆盖 acl 不足/room 不匹配/依赖失败时不保留旧缓存。
- **GRP-ACL-02**：`profile_version` 与 `acl_version` 独立（资料更新只增容量版本、成员变化增 ACL），旧快照缺 `status/profile_version/membership_epoch` 直接解析失败；`profile_version` 不会满足 ACL 门槛。真实资料版本检查在本轮 E2E 中完成。
- E2E 从测试专用 `to_push` shard 注入真实内部消息事件（延续任务 3.5 方式），没有经完整 HTTP 发送→Redis 序号→NATS 的端到端；该发送链路由既有消息主链证据覆盖。
- 离线通知服务/消费者（9.x）未实现，本轮只完成内部快照/群资料版本供其读取与 Push 侧权限收敛，不宣称离线通知 E2E 完成。
- `group-ids`/`group-changes`、6.9 唯一最终 `/v1/sync`、6.10 E2E、6.11 负向测试、11.6 UI 未实现；5.7 仍被 2.4/2.5 的最终同步前置阻塞。
- 上一轮已记录的旧版本兼容代码清理债务（v4 `/v1/sync`、Web v4、v1/v2 指纹/事件兼容）仍按 tasks/程序计划由后续最终化任务承担，本轮未宣称清理完成。
- live 栈恢复仍需用户授权；当前只保留/使用隔离真实栈，不将其声称为 live 恢复。

## 5. 证据文件

- 代码：[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[internal.rs](../../../../../../syncwave-rust/services/realtime/src/internal.rs)、[push.rs](../../../../../../syncwave-rust/services/realtime/src/push.rs)、[router.rs](../../../../../../syncwave-rust/services/realtime/src/router.rs)。
- 测试：[push_ephemeral_gateway_e2e.rs](../../../../../../syncwave-rust/services/realtime/tests/push_ephemeral_gateway_e2e.rs)。
- 文档更新：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[Realtime Push 契约](../../../../../../docs/engineering/openim-realtime-ephemeral-push-contract.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)。
- 环境/收口：`isolated-test-environment.log`、`run-collaboration-isolated-*.sh`、`run-realtime-isolated-*.sh`、`check-groups-acl-push-evidence.js`、`groups-acl-push-evidence-check.log`、`openspec-progress.log`、`openspec-validate-*.log`、`links-check.log`、`git-revision.log`、`worktree-status.log`、`artifact-sha256.txt`。
