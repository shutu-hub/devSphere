# openim-im-parity Phase 2：真实 Gateway + Web/WebSocket 客户端跨进程契约验收（任务 2.8）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 2.8。状态：**2.8 的唯一最终 WS v5 跨进程连接恢复/多设备契约测试已完成**。本轮使用标准 WebSocket 客户端进程、两个当前 worktree 真实 Realtime Gateway、真实消息链 `collaboration-server`/`msgtransfer`/`msgpersist`/`realtime-push` 与真实 PostgreSQL/Redis/NATS/Identity/Collaboration；无生产代码修改、无迁移、无 mock、未重启/切换 live。

关联：[WS v5 协议契约](../../../../../../docs/engineering/openim-ws-v5-protocol-contract.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[消息链验收计划](../../../../../../docs/engineering/openim-message-pipeline-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与顺序

[ws28_e2e.mjs](scripts/ws28_e2e.mjs) 在项目真实隔离 Social Moments 栈上运行，使用 Node.js **标准 WebSocket 客户端进程**连接两个真实 Gateway（Gateway A host `18091`；Gateway B host `18095`，容器端口 `18092`），执行命令、启动时间、退出码见 [ws28-e2e-run.log](logs/ws28-e2e-run.log)（exit 0）：

1. 真实 Identity 注册/登录同一用户 A 的两个设备会话 A1（web）、A2（win32），以及消息发送者 B；A/B 建好友并创建真实群房间。
2. A1 经 Gateway A、A2 经 Gateway B 建立 WebSocket，验证唯一子协议 `syncwave.ws.v5`、`connection.ready`（version 5、connection_id、user_id、server_time）；A1 发送应用层 ping 并收到版本 5 且回显 request_id 的 pong。
3. B 经真实 Collaboration HTTP 发第一条消息，A1、A2 同时收到同一 `message.created`：验证事件 `event_id`、`version=5`、data 的 11 个字段（`client_msg_id`、`content`、`content_type`、`created_at`、`message_id`、`message_version`、`metadata`、`room_acl_version`、`room_id`、`room_seq`、`sender_id`）及消息身份一致，room_seq=1。
4. 脚本实际执行 `docker rm -f syncwave-jw-ws28-gw-a` 移除 Gateway A，A1 收到真实 socket 关闭（close code 1006）；A2 保持连接。
5. B 在 A1 离线期间发第二条消息，只有 A2 收到（room_seq=2）；A1 没有伪造或本地补接收。
6. A1 重新向 Identity 申请票据并经 Gateway B 重连，验证新的 `connection.ready`；经真实 HTTP 历史读取恢复前两条消息（包含离线期间那条），B 再发第三条消息，A1/A2 均收到并校验 room_seq=3；历史再确认第三条已存在。
7. PostgreSQL 核对真实终态：room 为 active group，3 条消息序号 1、2、3，3 条 room_events；见 [db-verification.log](logs/db-verification.log)。

## 2. 真实环境与证据

- live Syncwave 容器未重启/切换；使用并行 Social Moments 隔离栈 `syncwave-social-it` 与当前 worktree 编译产物。消息链 worker：`collaboration-msgtransfer`、`collaboration-msgpersist`、`realtime-push`，均为 shard 0..16，`protocol_version=5`。Gateway B 与 worker 启动记录见 [worker-gateway-logs.log](logs/worker-gateway-logs.log)，环境、live 容器、health 与二进制 SHA-256 见 [environment.log](logs/environment.log)。
- Gateway A 在测试中被主动移除，因此没有其进程日志；Node 运行日志记录了真实关闭 code 1006、连接清理和后续经 Gateway B 恢复。不把这一关闭伪造为 mock 断开。Gateway B 日志包含成功启动 `protocol_version=5`。
- Identity/Collaboration 真实 readiness 200，Gateway B readiness 200；测试使用本地 env 派生的真实凭据（输出不包含 DSN、密码或 token），临时 worker/Gateway 容器与 `.tmp-e2e-28` 已清理。没有使用 mock、内存替身或固定成功结果。
- 本次客户端是 **Node v24 的标准 WebSocket 客户端进程**，用于跨进程验证当前唯一最终协议；它不是参考 Web/Electron SPA。参考 Web/Electron parser 的 v5 迁移仍归任务 2.6，测试与前端 UI 迁移归 2.7/11.x；本轮没有把它写成已完成。

## 3. 验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 标准 WebSocket 客户端 + 双真实 Gateway E2E | **exit 0**；v5 协商、ready、ping/pong、双设备同时收取、Gateway A 移除后 A1 重连、历史恢复、后续消息收取全部通过 | [ws28-e2e-run.log](logs/ws28-e2e-run.log) |
| 真实消息链与 PostgreSQL | 3 条消息 seq 1..3、3 条 room_events；push worker 记录 `protocol_version=5`、3 个 created/processed 事件 | [db-verification.log](logs/db-verification.log)、[worker-gateway-logs.log](logs/worker-gateway-logs.log) |
| 真实 Gateway 进程与隔离环境 | 两个 Gateway、真实 Identity/Collaboration/msgtransfer/msgpersist/realtime-push、真实 PG/Redis/NATS；live 未重启；Gateway A 真实移除 | [environment.log](logs/environment.log)、[ws28-e2e-run.log](logs/ws28-e2e-run.log) |
| 证据一致性检查 | **12/12** | [ws28-evidence-check.log](logs/ws28-evidence-check.log) |
| OpenSpec | 两个 change strict valid；进度 **46/126**（remaining 80，task_id=15 done=true，2.8 已勾选） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log) |
| Markdown 相对链接 | 2033 条全部存在（80 个文件） | [links-check.log](logs/links-check.log) |
| Git / 工作树 / 证据清单 | 分支/HEAD、目标文件状态与 SHA-256 清单（未提交/推送/归档/部署） | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 限制与边界

- **客户端范围**：本轮验证的是标准 WebSocket 客户端进程对当前 v5 协议的跨进程契约，不替代真实打包 Electron/React SPA 的连接/重连/多设备 E2E；后者仍需 11.15 等真实 UI 验收。参考 Web/Electron 的当前 v5 parser 迁移仍归 2.6/2.7/测试更新归 2.7。
- **帧覆盖**：本轮跨进程用例覆盖 `connection.ready`、`ping`/`pong`、`message.created` 与连接恢复/多设备；`message.ephemeral`、`message.updated`、`stream.*`、`presence.*` 的跨进程客户端验证分别归 2.3/4.7/8.x，未由本报告替代。
- **故障/性能**：本轮只真实移除了 Gateway A，未停止/重启 Collaboration、PostgreSQL、Redis、NATS 或消息 worker，未做多轮故障矩阵、慢客户端/背压、2MiB/大规模或性能采样；这些仍归 12.3/12.4/8.15。没有根据本报告声明生产容量或故障恢复完成。
- **Gateway A 日志**：Gateway A 是被测试主动真实移除的，因此没有留下进程日志；其关闭和重连证据来自真实客户端 socket 事件、Gateway B 后续服务和真实消息历史/PG 结果，不用伪造日志替代。
- 本报告是实现者自测与证据收口，不是未参与实现的独立验收最终结论；未提交、未推送、未归档、未部署，未重启或切换 live。

## 5. 主要文件

- [ws28_e2e.mjs](scripts/ws28_e2e.mjs)
- [WS v5 协议契约](../../../../../../docs/engineering/openim-ws-v5-protocol-contract.md)、[消息链验收计划](../../../../../../docs/engineering/openim-message-pipeline-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)
- [OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 运行、worker/Gateway、环境、DB、OpenSpec、链接与清单日志见本目录 `logs/`。
