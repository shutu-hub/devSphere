# 同频 Go 媒体候选

构建入口为 `build.ps1`。它从 `research/repos/livekit` 中干净的 LiveKit v1.14.1 提交 `8a74bad9688b94282ffb8f511a1f6645738886d1` 构建实际 `cmd/server`。受保护版按固定锚点生成 Go overlay，原版使用 `-Stock`。构建结果分别为隔离构建卷中的 `rtc-livekit-protected` 和 `rtc-livekit-stock`。

```powershell
pwsh -NoProfile -File syncwave-rust/deploy/rtc-livekit/build.ps1 -EvidencePath <build-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CandidateFlavor protected -EvidencePath <run-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CandidateFlavor protected -MediaPartition -EvidencePath <partition-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CandidateFlavor protected -EvidencePath <call-lifecycle-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -MediaCallbacks -CandidateFlavor protected -EvidencePath <media-callback-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -MediaCallbacks -MediaReconcile -CandidateFlavor protected -EvidencePath <media-reconcile-evidence>
```

构建脚本使用固定 Go 1.27.4 镜像及此前 P0 下载的模块缓存。空缓存时可在已授权的构建网络下载该固定源码和 `go.sum` 对应依赖，再使用隔离编译。

进程设置包括固定 LiveKit 配置和 `SYNCWAVE_RTC_AUTHORITY_URL`、`SYNCWAVE_RTC_AUTHORITY_TOKEN`。每实例使用 Collaboration 对应的节点令牌。签发服务配置 `SYNCWAVE_RTC_MEDIA_NODES` 和 `SYNCWAVE_RTC_SIGNALING_URLS`，持有期由真实房间、席位和会话决定。候选地址按签发节点指向对应进程。两实例采用本地 LiveKit 路由，Collaboration 负责代次与归属。房间换代时，旧节点的直播连接仍需经过输出端租约。测试测量从权威更新前开始至接收侧安静确认结束。

每个媒体节点配置独立的回调 key/secret，在 LiveKit `keys` 注册并通过 `webhook.api_key` 选用。`webhook.urls` 配置 Collaboration 的隔离内网地址及 `/internal/v1/rtc/media-events`，`webhook.filter_params.include_events` 包含 `participant_joined`、`participant_left`、`participant_connection_aborted`。Collaboration 通过 `SYNCWAVE_RTC_WEBHOOK_NODES` 将各回调签发方绑定到 `SYNCWAVE_RTC_MEDIA_NODES` 中的节点。

漏回调对账使用 `SYNCWAVE_RTC_OBSERVATION_BIND` 和 `SYNCWAVE_RTC_OBSERVATION_TOKEN`，配置在媒体进程的独立监听。监听使用显式私网或 loopback IP，单独令牌仅供 Collaboration 读取。Collaboration 在 `SYNCWAVE_RTC_OBSERVATION_NODES` 将 `node_id`、完整 `/internal/v1/rtc/room-observations` 地址与 `token` 对应。跨主机部署由隔离管理入口终止 TLS。媒体信令监听继续封闭此路径及 Twirp 管理入口。

候选启用健康和 RTC 信令路由，屏蔽未批准的管理、Ingress/WHIP 和 Agent 入口。调试面及 LiveKit Redis 自动分配不适用于此独立节点拓扑。P0 环境使用隔离网络；正式负载、管理网络、证书、故障运维和发布仍按 [验收计划](../../../docs/engineering/rtc-acceptance-plan.md) 完成。

## 计划停机与恢复接流

用已有 Collaboration 数据库运维身份操作摘流标记。先把 `node_id` 设置成部署中确切的节点 ID。命令提交后，新呼叫和自动接管跳过该节点。运行时角色对该表只有读取权限。

```sql
INSERT INTO rtc_media_node_drains (node_id)
VALUES (:'node_id')
ON CONFLICT (node_id) DO NOTHING;

SELECT state, count(*) FROM rtc_calls
WHERE media_node_id = :'node_id' AND state IN ('ringing', 'joining', 'active')
GROUP BY state;
```

保留该节点的媒体、回调、授权和观测配置，等所有当前归属的响铃、入会中和活动呼叫结束后再停止目标进程。放置事务和摘流标记按同一事务锁序列化。计划回退时先确认目标节点媒体进程及信令已就绪，再撤销标记。已经在备用节点的呼叫保留其归属直至结束。

```sql
DELETE FROM rtc_media_node_drains WHERE node_id = :'node_id';
```

## 自动接管观测

Collaboration 的现有 `/metrics` 输出两个进程级计数。按进程采样，跨副本汇总窗口增量。受阻按确认不可用且没有合资格备用的对账批次计数，成功只在房间换代提交后计数。采集器可对以下表达式设置告警，并对照此前的摘流表和节点健康。

```promql
sum(increase(syncwave_rtc_takeovers_blocked_total[1m])) > 0
```

`syncwave_rtc_takeovers_committed_total` 用于确认恢复路径有实际提交。滚动窗口结束后，没有新增受阻时告警条件消失。在进程重启边界使用计数器增量处理重置。

## 呼叫控制事件

JetStream 预配置工具 `nats_p1_setup` 在 Collaboration 流上创建 `rtc-call-delivery` durable，并配置 `events.realtime.dlq.rtc`。`realtime-rtc-router` 使用 Realtime 的 Redis、健康 NATS 和 Collaboration 内部调用环境，`SYNCWAVE_REALTIME_NATS_USER=realtime-rtc`，`SYNCWAVE_REALTIME_NATS_PASSWORD` 对应该角色的专用密码。Gateway 使用现有 `realtime` NATS 用户，另订阅 `delivery.rtc.node.<id>`。RTC Router 不配置 PostgreSQL。

在仓库根目录可运行隔离的真实双 Gateway 测试。

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CallReads -CallEvents -CallDelivery -CallRealtime -EvidencePath <ws-evidence>
```

Windows 桌面通过进程配置 `SYNCWAVE_RTC_SIGNAL_ORIGINS` 按逗号列出媒体节点实际 WSS origin，例如 `wss://rtc.example.com,wss://rtc-backup.example.com`。这些值与 Collaboration 的节点 WSS 映射对应。IPC 验证授权地址后由固定 LiveKit SDK 建连。麦克风开启使用独立的再次授权和当前主 frame 权限窗口。
