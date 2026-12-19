# openim-im-parity Phase 9：Notifications 服务边界、数据库、NATS、供应商与验收契约冻结（任务 9.1）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 9.1。状态：**9.1 契约与验收计划已冻结；9.2-9.11 未实现。** 本轮未改 Rust/DB/NATS/Redis/Web 代码，未新增迁移；未提交/推送/归档/部署；未启动/重启/切换任何容器或 live；未使用 mock。

关联：[Notifications 契约](../../../../../../docs/engineering/openim-notifications-contract.md)、[Notifications 验收计划](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)、[OpenSpec spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-notifications/spec.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 本轮交付

- 新增 [Notifications 契约](../../../../../../docs/engineering/openim-notifications-contract.md)：按 OpenIM `internal/push`（online/offline handler、FCM/GeTui/JPush adapter）、`third.proto` 的 `FcmUpdateToken/SetAppBadge` 和 `OfflinePushInfo`、`pkg/common/config` 的 provider 配置及设计 D7 冻结：
  - 独立 `syncwave_notifications` 服务/数据库边界，跨服务无 DB 访问；消息接受/序号/持久化/在线 Push 与离线通知解耦。
  - `push_tokens`、`push_device_states`、`notification_intents`、`notification_tasks`、`notification_attempts`、`notification_dead_letters` 的迁移/约束/partial unique/索引/运行时权限计划。
  - `SYNCWAVE_NOTIFICATION_INTENTS` JetStream 流、`events.notification.intent.<shard>`、DLQ、`notification-intent-<shard>` consumer、`syncwave:notification:owner:<shard>` ownership、NATS 用户/ACL 和确定性 `Nats-Msg-Id`。
  - 离线意图信封/分片/版本/目标平台/ACL 快照；不携带完整正文、文件/对象 URL、token/凭据。
  - `PUT/GET/DELETE /v1/push/tokens`（provider path）、`PUT/GET /v1/push/badge`；session/device/session 绑定、跨用户/冲突/轮换/删除、provider/platform 支持矩阵和不泄露 token。
  - 调用前权限复核链：Identity session 状态批量/接收设置、Collaboration `push-eligibility`（成员/ACL/黑名单/recv/消息可见性/撤回/清除/删除/销毁）、Realtime `notification-targets`（前台在线/后台/离线）；依赖失败 fail-closed。
  - FCM/GeTui/JPush 配置字段/支持矩阵、真实请求/响应分类（success/retryable/permanent/invalid_token/unknown）、默认最多 6 次 provider 尝试/5s 指数退避/上限 1h、precheck window、任务租约/skipped/终态、DLQ/重放和错误码。
- 新增 [Notifications 验收计划](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)：映射 5 个 OpenSpec Requirement，覆盖 NTF-START/NATS/SCHEMA/TOKEN/SESSION/BADGE/BACKGROUND/INTENT/TARGET/PERM/FAIL/CONFIG/PROV/TASK/DLQ/REPLAY/FAULT/PERF/E2E 场景和 9.2-9.11。
- 同步更新 OpenSpec design 的 `openim-notifications` 行、总体验收计划、程序计划 §3.42、证据索引；任务 9.1 勾选，9.2-9.11 保持未勾选。
- 本轮仅文档/契约/验收计划/来源/OpenSpec/链接检查；未改 Rust/DB/NATS/Redis/Web 代码，未创建 Notifications scaffold/迁移，未运行任何 Notifications/供应商测试。

## 2. 来源与设计约束

- OpenIM 参考：`internal/push/push_handler.go`、`offlinepush_handler.go`、`offlinepush/{fcm,getui,jpush}`、`internal/api/third.go`、`pkg/common/config/config.go` Push 配置、`sdkws.proto` OfflinePushInfo。
- Syncwave 最终选择：不使用 OpenIM 的 Mongo/Redis token cache、dummy provider、全局用户 badge Redis 缓存作为事实源；设备 token/任务/尝试/DLQ 归 Notifications PostgreSQL，provider 凭据只来自环境/密钥文件；角标按目标 session 的设备状态，不从某一设备复制或由发送方 hint 覆盖。
- 依赖内部接口明确待 9.x 实现/补充：Identity `sessions/status-batch` 与 receive-settings Notifications caller、Collaboration `push-eligibility`、Realtime `notification-targets`；所有调用需真实服务边界和授权，禁止跨库。任务 9.1 不宣称这些接口已存在。

## 3. 检查结果

| 检查 | 结果 | 日志 |
|---|---|---|
| OpenSpec 两个 change strict valid | 通过 | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| OpenSpec 任务进度 | **56/126**，remaining 70，task_id=81，9.1 done=true | [openspec-progress.log](logs/openspec-progress.log) |
| 9.1 证据检查 | **14/14** | [notifications-evidence-check.log](logs/notifications-evidence-check.log) |
| Markdown 相对链接 | **2518 条全部存在（98 个文件）** | [links-check.log](logs/links-check.log) |
| Git/工作树/证据哈希 | HEAD/分支与 9.1 文档范围 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |
| 环境 | 仅文档核对；未启动/重启/切换任何容器或 live | [environment.log](logs/environment.log) |

## 4. 限制与下一步

- **9.2-9.11 尚未实现**：Notifications scaffold/独立 DB/迁移/角色、NATS 流/consumer/ACL/ownership、Realtime Push 离线意图生产、Notifications 消费/权限复核、真实 FCM/GeTui/JPush、token/角标 API、任务重试/DLQ/重放、真实设备送达和故障/性能验收均未执行。
- 当前 Realtime Push 仍只做在线/临时消息，Identity/Collaboration/Realtime 尚未实现本契约列出的额外内部接口；这些依赖和真实 provider 凭据/设备是 9.2-9.10 的后续工作，不能用任务 9.1 契约冻结冒充。
- 消息 8.2/8.6 等、对象 10.2-10.7、客户端 11.x 与最终独立验收仍未完成；未提交/推送/归档/部署。

## 5. 主要文件

- [openim-notifications-contract.md](../../../../../../docs/engineering/openim-notifications-contract.md)、[openim-notifications-acceptance-plan.md](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)
- [OpenSpec notifications spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-notifications/spec.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)
- [总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 本轮校验日志见本目录 `logs/`。
