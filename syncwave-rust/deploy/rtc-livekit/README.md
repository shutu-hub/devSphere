# 同频 Go 媒体候选

运行 `build.ps1` 构建加固 Go 媒体节点。脚本验证 `research/repos/livekit` 的固定源码版本，使用本目录的同频授权与观测适配生成 `rtc-livekit-protected`。差分测试可用 `-Stock` 生成 `rtc-livekit-stock`。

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

### 隔离环境双引擎接流与回退

适用于各一台加固 Go 和 Rust 的隔离拓扑。为两者配置不同节点 ID、WSS origin、节点权威凭证、回调签发方和观察地址。两个 WSS origin 都登记在 Collaboration 的 `SYNCWAVE_RTC_SIGNALING_URLS` 和 Electron 的 `SYNCWAVE_RTC_SIGNAL_ORIGINS`。切换前确认目标节点的真实入会、回调、观察及双向媒体路径。保留当前节点相同的配置，供已绑定呼叫继续使用。

当前停派的健康目标节点在 psql 设为 `next_node_id`，当前接流的节点设为 `current_node_id`。用数据库操作身份在自动提交模式执行一次更新，结果应恰好返回一行。

```sql
UPDATE rtc_media_node_drains
SET node_id = :'current_node_id', drained_at = statement_timestamp()
WHERE node_id = :'next_node_id'
RETURNING node_id, drained_at;
```

本次更新同时恢复目标节点的放置、标记原节点摘流。使用一个实际通话验证旧轨继续解码、当前绑定和接通时间保持，再拨一通核对新节点的实际媒体路径和权威状态。回退时确认 Go 仍健康，交换两个变量的值并执行同一条更新。待 Rust 上已绑定的响铃、入会中及活动通话全部结束后，再按计划停机。两个节点同时摘流时，新的呼叫发起会返回 503。

正式 R3 依照 [RTC 验收计划](../../../docs/engineering/rtc-acceptance-plan.md) 执行。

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
