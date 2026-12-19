# im-files / Realtime live WS protocol v3 cutover 证据（GO-complete）

- 日期：2026-12-17（UTC 07:23–07:37，Asia/Shanghai 15:23–15:37）；Owner：impl-realtime-files
- 授权：lead 明确 GO（Web packed Electron 测试已确认 v3 客户端契约）；只允许重建/重启 `syncwave-s1-realtime-app`、`syncwave-s1-realtime-b-app`、`syncwave-s1-router-app`。
- 结论：**GO-complete**。三个 Realtime 容器已用 v3 二进制同窗口重启，17003/17004 health 200，启动日志均显示 `protocol_version=3`；live v3 真实 fixture 套件（安全/路由/预算/同步/限额/核心丢失等）通过。未重启/停止 Identity、Collaboration、Files、Outbox、NATS、Redis 或触碰其它项目；未修改产品/运行时代码（cutover 后只做了两处 fixture 维护，见下）。实现者自测，非独立验收。
- Revision：branch `refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；post-cutover 源码/fixture SHA-256 见 `file-manifest-sources.sha256`。
- 证据秘密扫描：`secret_values_scanned=38 leaked_files=0`（`logs/final-state.log`）。

## 1. 预检与二进制

- `logs/preflight-before.txt`：三个容器配置确认——同一 image（pinned Rust）、同一网络 `syncwave-s1-20261215_default`、共享 `syncwave-s1-target` volume 挂载 `/target`，restart policy=no；端口 A `127.0.0.1:17003->17003`、B `127.0.0.1:17004->17003`；环境键未变；保留 A `SYNCWAVE_NODE_ID=local-gateway` / instance 0，B 最后生效 `SYNCWAVE_NODE_ID=local-gateway-b` / instance 1。
- 预检时 live 17003/17004 对“无子协议、无 ticket”的原始 WebSocket 升级仍返回 401（旧 v2 行为）；cutover 后同一探测返回 **400 `unsupported_protocol`**（见 `logs/live-17003-no-subprotocol-probe.txt`、`logs/final-state.log`）。
- `scripts/run_realtime_cargo.sh build-realtime-bins-cutover.log build -p syncwave-realtime --bins --locked` exit 0（`Finished in 0.21s`）；磁盘二进制已为 v3：
  - gateway `ad6c1df239b74af35e27ef0c1373287807ae18d642986a2ab5c9159459637239`
  - router `5bc0bdc0138e8edcb368e3cdda0bf5d39ee7268f707269fdbee74ca568cad4a9`
  - `strings` 校验 gateway 含 `syncwave.ws.v3`/`unsupported_protocol`，router 含 `protocol_version`（`logs/binary-verification-after-build.txt`）。

## 2. Cutover 执行（`scripts/apply_cutover.sh`，exit 0）

- 仅执行：`docker stop -t 10` 三个容器 → `docker start syncwave-s1-router-app` → `docker start syncwave-s1-realtime-app syncwave-s1-realtime-b-app`。
- 时间窗口：router 启动 07:25:07Z，gateway A 07:25:08.97Z，gateway B 07:25:09.61Z；没有修改 env/端口/node ID/instance ID，没有 recreate 容器。
- 启动日志：
  - `router_started` + `"protocol_version":3`（`logs/router-startup-after-cutover.log`）
  - Gateway A/B 各 `gateway_started` + `"protocol_version":3` + `http_started`（`logs/gateway-a-startup-after-cutover.log`、`logs/gateway-b-startup-after-cutover.log`）
- 健康：`127.0.0.1:17003/health/ready` 与 `17004/health/ready` 均 200，nats/redis checks ok（`logs/live-gateway-17003-health.json`、`logs/live-gateway-17004-health.json`）。
- 未触碰其它服务：`logs/final-state.log` 记录 Identity/Collaboration/Files/Outbox/Redis/NATS 的开始时间均早于 cutover；只有三个 Realtime 容器 startedAt 为 07:25Z。
- `logs/cutover.txt` 含停止/启动状态和完整容器状态列表。

## 3. Live v3 fixture 套件结果

所有 fixture 均连接真实 live Identity/Collaboration/Redis/NATS/PostgreSQL 与 live 17003/17004；Node v24.24.0。

| Fixture | 退出码 | 关键结果 | 日志 |
| --- | --- | --- | --- |
| `realtime_ws_v3.mjs` | 0 | 8 类非法子协议 400；坏 ticket+bad protocol 400；合法子协议+缺 ticket 401；旧 v2 客户端不能 open；同 ticket 随后 v3 升级成功（ready=3、101 回显）；Redis 租约无 gate 写入、真实连接写入并在关闭后移除 | [live-realtime-ws-v3.log](logs/live-realtime-ws-v3.log) |
| `realtime_v3_frames.mjs` | 0 | 真实 text send→persisted v3、重复 ACK、冲突 error v3 连接保持、ping/pong v3、read.updated v3 | [live-realtime-v3-frames.log](logs/live-realtime-v3-frames.log) |
| `realtime_router_version_mix.mjs` | 0 | 真实 NATS 注入 v2 节点投递被拒（`protocol_version_mismatch` 日志递增、客户端未收）；v3 投递版本 3 且 data 保留 | [live-realtime-router-version-mix.log](logs/live-realtime-router-version-mix.log) |
| `realtime_security.mjs` | 0 | 缺/坏/legacy ticket 401、unknown query 400、bad origin 403、ticket replay 401、v2 帧/未知帧/file 事件帧 1008、会话撤销 4401（~20s） | [live-realtime-security.log](logs/live-realtime-security.log) |
| `realtime_smoke.mjs` | 0 | 双 Gateway+单 Router 真实握手/发送/幂等/冲突/已读/非成员，全部帧 v3（`all_frames_v3: true`） | [live-realtime-smoke.log](logs/live-realtime-smoke.log) |
| `realtime_membership.mjs` | 0 | 邀请/移除/重入 join_seq 过滤保持；连接 v3 | [live-realtime-membership.log](logs/live-realtime-membership.log) |
| `realtime_budget.mjs` | 0 | 100 次真实 ticket 握手；1/5/10 档各 100 send + 100 read，0 错误；`frame_version_violations: 0`；最终 room_seq=300 | [live-realtime-budget.log](logs/live-realtime-budget.log) |
| `realtime_router_g2.mjs` | 0（重跑） | 首次运行 exit 1：旧 fixture Outbox 类型 allowlist 不含 im-files 新增且预期的 `file.scope.released`（disband 时由 Collaboration 写入，走 Files stream；不是 Router/v3 故障）。最小更新 fixture 允许该预期事件并断言 Router/WS 不转发 Files 事件、disband 确写 `file.scope.released` 后，重跑通过；成员事件最小化、角色/禁言/资料/转让/解散空快照、解散后重放不投递保持 | [首次失败](logs/live-realtime-router-g2-initial-failed.log) / [重跑](logs/live-realtime-router-g2.log) |
| `realtime_ticket_expiry.mjs` | 0 | 带 v3 子协议 fresh 101 + 回显；等待 62016ms 后 expired 401 | [live-realtime-ticket-expiry.log](logs/live-realtime-ticket-expiry.log) |
| `realtime_negative_baseline.test.mjs` | 1（预期） | 3/3 故意失败断言按安全预期失败：重放 401、v2 帧 1008、无子协议旧客户端 400 | [live-realtime-negative-baseline.log](logs/live-realtime-negative-baseline.log) |
| `realtime_sync_v3.mjs` | 0 | `/v1/sync` v3 段透传、v2 token 409 reset(sync/room)、WS v3 无 G2 新帧、未知 G2 帧 1008、重连收敛 | [live-realtime-sync-v3.log](logs/live-realtime-sync-v3.log) |
| `realtime_sync_v3_size.mjs` | 0 | 真实最坏页 1,002,950 bytes（<2MiB）；超限真实响应 502 `sync_response_too_large`、无 token；同 cursor limit=5 成功 200 | [live-realtime-sync-v3-size.log](logs/live-realtime-sync-v3-size.log) |
| `sync_recall_realtime.mjs` | 0 | message.updated v3 路由；迟到者不收到加群前撤回；`message.updated` 无 content | [live-sync-recall-realtime.log](logs/live-sync-recall-realtime.log) |
| `sync_calibration.mjs` | 0 | 独立校准在 24398ms 恢复被客户端丢弃的最后事件（≤90s 窗口），预算内 | [live-sync-calibration.log](logs/live-sync-calibration.log) |
| `realtime_lease_probe.mjs`（临时 Gateway 17015） | 0 | node `limits-node` 租约续期 TTL=2s、user/node 索引正确、v3 握手 | [live-realtime-lease-probe.log](logs/live-realtime-lease-probe.log) |
| `realtime_limits.mjs`（临时 Gateway 17015） | 0 | 短租约心跳续租并路由；2KiB 队列 1013；优雅 SIGTERM 1001、exit 0（stop 541ms） | [live-realtime-limits.log](logs/live-realtime-limits.log) |
| `realtime_core_loss.mjs`（临时 loss Gateway 17015） | 0 | SIGKILL 临时 Gateway 后客户 1006；另一节点 owner 仍收到 2 条 routed 消息；被 kill 节点不恢复（S5 负责） | [live-realtime-core-loss.log](logs/live-realtime-core-loss.log) |

说明：
- 临时测试 Gateway（`syncwave-s1-realtime-limits`、`syncwave-s1-realtime-loss`）使用独立 node id/instance 与宿主 17015（Files 已占用 17005），测试后已移除；证据 `logs/temp-*-gateway-*`。
- 临时 Gateway 未触及 live 三容器；`logs/final-state.log` 显示 temp containers absent。

## 4. cutover 后的 fixture 维护（未改产品/运行时代码）

1. `syncwave-rust/tests/fixture/realtime_router_g2.mjs`：Outbox 类型 allowlist 增加预期 `file.scope.released`，并增加断言：disband 必须写该 Files 生命周期事件；Router/WS 客户端永不收到 `file.*` 帧。未放宽既有 Router 路由/成员/版本断言。
2. `syncwave-rust/tests/fixture/realtime_core_loss.mjs`：增加 `SYNCWAVE_REALTIME_GATEWAY_LOSS` / `_CONTAINER` 环境覆盖（Files 占用 17005，临时 loss Gateway 使用 17015）；默认值和断言不变。
- cutover 后重跑 `realtime_router_g2` exit 0；`realtime_core_loss` exit 0。
- `services/realtime/**`、`protocol.rs`、`gateway.rs`、`error.rs`、`router.rs` 等产品代码在 cutover 后未再修改。

## 5. 未执行项与剩余风险

- `realtime_dependencies.mjs`（停止 Identity/Collaboration）、`realtime_redis_outage.mjs`（停止 Redis）、`realtime_router_fail_closed.mjs`（停止主 Router + Outbox Worker）：按 lead 的 cutover 约束不得重启/停止这些服务，本次未运行。
- `realtime_router_restart.mjs`：会停止/重启现在已切 v3 的主 Router；为避免干扰已开始的 Web Files Electron E2E，本次未运行；可在独立窗口补跑。
- `sync_negative_baseline.mjs`（故意 5/5 失败，不属绿色套件）及未受 WS 影响的其它 `sync_*` 回归未重复运行（G2 证据已有；本次仅复跑受影响且安全的 WS v3 相关 sync 脚本）。
- Web/Main/Electron v3 与 Files E2E 由 Web owner 在本次 GO 后执行；真实文件消息（image/file/sticker）路由与 Files 引用事件隔离的完整真实 NATS 证据仍由 Files/Verification 负责。
- 旧 HTTP 客户端残余风险按设计无 HTTP 版本 gate，不因本 cutover 改变。

## 6. 交接

- Live 状态：`syncwave-s1-realtime-app`（17003）、`syncwave-s1-realtime-b-app`（17004）、`syncwave-s1-router-app` 均 v3 运行中；health 200；`/ws` 无子协议返回 400 `unsupported_protocol`；101 回显 `syncwave.ws.v3`。
- 已通知 Web：可用 live 17003/17004 运行 Files Electron E2E。
- 证据目录：`docs/engineering/evidence/wechat-im-parity/im-files/realtime/20261217-cutover/`；命令/退出码见 [commands-executed.txt](commands-executed.txt)；秘密扫描 `leaked_files=0`。
- 未提交/推送/归档；未勾选 OpenSpec tasks；无独立验收结论。
