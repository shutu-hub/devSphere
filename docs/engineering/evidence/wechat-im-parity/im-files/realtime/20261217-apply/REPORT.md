# im-files / Realtime WS protocol v3 实现自测证据

- 日期：2026-12-17（UTC 06:33–06:55，Asia/Shanghai 14:33–14:55）
- Owner：impl-realtime-files（Realtime，任务组 5.1–5.4）
- 结论：**实现、静态/单元测试、隔离临时 v3 Gateway 的真实协议测试全部通过**（实现者自测，非独立验收）。Live Gateway/Router 仍运行旧 v2 进程，未 cutover；真实全栈 v3（Router 路由、文件消息、BFF 回归、Electron v3 客户端）等待 lead/Web cutover 窗口。
- Revision：branch `refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；工作区为未跟踪基线，以下 SHA-256 绑定实际文件内容（`file-manifest.sha256`）：
  - `services/realtime/src/protocol.rs` = `0fed59ae0ff66da0b39f4cb9b4184c6175750a32b520d1d1f2c48072491be922`
  - `services/realtime/src/gateway.rs` = `09a1dec4d40b22372e68d41058c1becf93310c069b2a8aef67aa164ccd292744`
  - `services/realtime/src/error.rs` = `2ff13d81a6a44a3cc7ca060e86614d712498ca11eba52e5c29ecc7a496a6dbfa`
  - `services/realtime/src/router.rs` = `1dc9cee2b6ea386b1a55f2adb2a322f19b39968dbf7b6b8910c3ade98a03ebd5`
  - `services/realtime/README.md` = `fbdf7d7cb3559d3c4924343da26fcfeb92396a02163787e6a6d3397a4bdb9c44`
  - 完整清单见 `file-manifest.sha256`（含全部修改/新增 fixture 的 SHA-256）。
- 边界：只修改了 `syncwave-rust/services/realtime/**`、经 lead 明确批准的 `syncwave-rust/tests/fixture/realtime_*.mjs` 与严格相关的 `sync_*.mjs`、以及本证据目录。未修改其它服务、platform、部署、根 Cargo、Web、OpenSpec、tasks、AGENTS、`docs` 其它文件；未提交/推送/归档/生产部署；未重启/停止任何 live 容器（仅启动并移除隔离临时测试容器 `syncwave-s1-realtime-v3-temp`，使用共享 target 卷中的新二进制、独立 node id/实例号/端口 17015，未触碰 17003/17004 的 live 进程）。证据不含秘密：`logs/final-state.log` 记录 `secret_values_scanned=38 leaked_files=0`。

## 改动

### 1. Realtime 源码（`services/realtime/**`）

1. `src/protocol.rs`
   - `PROTOCOL_VERSION` 2 → **3**；新增 `WS_SUBPROTOCOL = "syncwave.ws.v3"` 与精确协商函数 `negotiate_subprotocol`：只接受**单个** `Sec-WebSocket-Protocol: syncwave.ws.v3` 精确 header；缺失、旧 v2、其它值、大小写/空白/参数化变体、逗号列表、重复 header 全部拒绝。
   - 新增 `ProtocolError::reason()` 固定低基数日志码（`invalid_json`/`unsupported_version`/`unsupported_type`/`invalid_frame`）。
   - 所有收发帧（`connection.ready`、`message.persisted`、`message.created`、`message.updated`、`read.updated`、`pong`、`error`）使用 `PROTOCOL_VERSION=3`；客户端 `message.send`/`message.read`/`ping` 只接受 version=3；旧 v2 帧返回 `UnsupportedVersion`。
   - 单元测试覆盖：v3 严格帧、v2/v1/v4 拒绝、subprotocol 精确正反例、文件类 content 不解析/不改写、`message_event` 原样透传 file content、固定 reason 码。
   - **未**新增业务帧类型；Gateway 仍不解析/不校验 `content` 内容。
2. `src/gateway.rs`
   - `ws_upgrade` 检查顺序：Origin → **subprotocol gate** → query（ticket）解析/格式 → Identity `ws-tickets/verify` → Redis 租约 → 101。subprotocol 失败返回 HTTP **400 `unsupported_protocol`**，不消耗 ticket、不调用 Identity、不写租约/不生成 connection_id。
   - 成功升级调用 `ws.protocols([WS_SUBPROTOCOL])`，101 回显 `Sec-WebSocket-Protocol: syncwave.ws.v3`；`handle_socket` 继续发送 version=3 的 `connection.ready` 与全部帧。
   - 低基数日志：`gateway_ws_protocol_rejected`、`gateway_ws_frame_rejected`（reason）、`gateway_node_delivery_rejected`（固定 reason，含 `protocol_version_mismatch`、`protocol_version_missing`、`frame_type_mismatch`、`unsupported_event_type`、`event_id_mismatch`、`node_mismatch`、`invalid_payload`）；不记录 payload/content/token。
   - 节点投递校验抽为 `node_delivery_rejection` 并 fail-closed：只接受 `message.created`/`message.updated`、帧类型匹配、帧 version=3、event_id 匹配；混合版本 Router 的 v2 帧被丢弃并记录 `protocol_version_mismatch`，不再静默忽略。
   - Gateway 启动日志包含 `protocol_version=3`。
   - 单元测试覆盖：ticket 前缀仍 `wst2`、节点投递 v3/v2/缺版本/错类型/文件事件/错 event id 等拒绝原因、v3 ready/error 帧、v2 帧拒绝、未知/文件事件帧被拒绝、subprotocol 错误码。
3. `src/error.rs`
   - 新增 `ApiError::unsupported_protocol()`：HTTP 400，`{"error":{"code":"unsupported_protocol","message":"WebSocket subprotocol not supported","request_id":"..."}}`，沿用现有错误 envelope 与 `x-request-id`；单元测试覆盖。
4. `src/router.rs`
   - 帧构造继续经 `protocol::message_event`（共享常量），现自动为 version=3；启动日志包含 `protocol_version=3`。
   - Router 消费面保持不变：仍只接受 `room.created`/`room.member.changed`/`message.created`/`message.updated` 4 类、`schema_version=2`、subject `events.collaboration.>`；不订阅 Files stream、不解析 content/file_id、不新增消费者/业务表/SQL。单元测试额外锁定 stream/consumer/DLQ 常量，并验证 v3 帧、image/file 内容原样透传、`message.updated` 无 content、files 事件仍被拒绝。
5. `README.md`
   - 更新为 WS protocol v3、精确子协议 gate、`wst2` 票据前缀不变、400 `unsupported_protocol`、101 回显、1008 关闭码、混合版本 fail-closed、Router 事件边界与 `/v1/sync` BFF v3 透传/2MiB 说明；记录 cutover 要求。

**未改动**：`/v1/sync` BFF 代码与 2 MiB/reset 错误映射（保持 v3 透传，不新增文件/收藏页段）、Router 事件过滤、Redis 键/租约/队列/心跳/会话撤销语义、`wst2` 票据格式、任何 SQL/迁移/配置环境变量/依赖。

### 2. 真实测试 fixture（lead 已批准范围）

- 修改既有 realtime fixture（16 个）：`realtime_budget.mjs`、`realtime_core_loss.mjs`、`realtime_dependencies.mjs`、`realtime_lease_probe.mjs`、`realtime_limits.mjs`、`realtime_membership.mjs`、`realtime_negative_baseline.test.mjs`、`realtime_redis_outage.mjs`、`realtime_router_fail_closed.mjs`、`realtime_router_g2.mjs`、`realtime_router_restart.mjs`、`realtime_security.mjs`、`realtime_smoke.mjs`、`realtime_sync_v3.mjs`、`realtime_ticket_expiry.mjs`（另 `realtime_router_g2` 等所有 WS 连接均改为 `new WebSocket(url, ['syncwave.ws.v3'])` / raw upgrade 带 `Sec-WebSocket-Protocol`，并检查 101 回显、ready/帧 version=3；raw HTTP 用例默认带合法子协议）。
- 修改严格相关的 3 个 sync fixture：`sync_recall_realtime.mjs`、`sync_calibration.mjs`、`sync_negative_baseline.mjs`（仅补子协议与 v3 ready/帧断言，不改同步/业务断言；注释中的 `message_version===2` 是消息版本，保持）。
- `realtime_negative_baseline.test.mjs`：旧 v2 不静默跳过，改为 3 项故意失败的安全基线（实际结果见下）。
- 新增 3 个真实 fixture：
  - `realtime_ws_v3.mjs`：原始 HTTP/WS 子协议正反例、ticket 未消费/Redis 租约不存在、101 回显、`wst2` 前缀、ping/pong v3、旧 v2 客户端无法打开。
  - `realtime_v3_frames.mjs`：真实 `message.send`→`message.persisted` v3、同键重复 ACK、冲突 error 帧 v3 且连接保持、`message.read`→`read.updated` v3。
  - `realtime_router_version_mix.mjs`：通过真实 NATS `realtime` 用户向隔离 v3 Gateway 注入 v2 与 v3 节点投递，验证 v2 fail-closed（日志 `protocol_version_mismatch` 递增、客户端不收到）与 v3 正常投递。
- 未触碰 Web E2E fixture、Collaboration/平台 fixture、`s4_*` 脚本（不涉及 WS 帧，未发现需要修改）。

### 3. 环境与临时 Gateway

- 真实项目网络 `syncwave-s1-20261215_default`，真实 Identity（17001）、Collaboration（17002）、PostgreSQL、Redis、NATS；临时 Gateway 使用 `--env-file realtime.local.env`，独立 `SYNCWAVE_NODE_ID=realtime-v3-temp`、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID=7`、`SYNCWAVE_BIND=0.0.0.0:17015` 与宿主 `127.0.0.1:17015`，真实 pinned Rust 镜像，二进制来自共享 target 卷。
- 启动日志 `gateway_started protocol_version=3`，`/health/ready` 200。停止后容器已移除（`temp_gateway_absent`）。
- `logs/final-state.log`：live `syncwave-s1-realtime-app`/`-realtime-b-app` 仍为旧进程；无子协议且无 ticket 访问 live 17003/17004 均返回 **401**（旧 v2 行为），证明未把 live 切到 v3；同一时刻其它 owner 的容器重建未由我执行。
- 注意：共享 target 卷中已被本次 `cargo build -p syncwave-realtime --bins` 更新为 v3 二进制；live 容器仍运行内存中的旧 v2 进程，**在 Web/Main v3 客户端与 Router 同窗口 ready 前不要重启 live Gateway/Router**，否则旧 v2 客户端会被 400 拒绝。

## 执行与结果

| 项 | 命令 | 退出码 | 结果 | 日志 |
| --- | --- | --- | --- | --- |
| rustfmt check | `cargo fmt -p syncwave-realtime -- --check` | 0 | 通过（初次失败日志保留并已修复） | [cargo-fmt-realtime-check.log](logs/cargo-fmt-realtime-check.log) / [initial](logs/cargo-fmt-realtime-initial-failed.log) |
| clippy | `cargo clippy -p syncwave-realtime --all-targets --locked -- -D warnings` | 0 | 通过（无 warning） | [cargo-clippy-realtime.log](logs/cargo-clippy-realtime.log) |
| Realtime 单测 | `cargo test -p syncwave-realtime --lib --locked` | 0 | **44 passed / 0 failed** | [cargo-test-realtime-unit.log](logs/cargo-test-realtime-unit.log) |
| 真实二进制构建 | `cargo build -p syncwave-realtime --bins --locked` | 0 | 通过 | [cargo-build-realtime-bins.log](logs/cargo-build-realtime-bins.log) |
| fixture 语法 | `node --check` × 21 个修改/新增 fixture | 0 | 21/21 通过 | [node-syntax-check.log](logs/node-syntax-check.log) |
| 隔离 Gateway 启动 | `scripts/start_temp_v3_gateway.sh` | 0 | health 200，`protocol_version=3` | [temp-gateway-start.log](logs/temp-gateway-start.log) / [health](logs/temp-gateway-health.json) |
| WS v3 gate 原始测试 | `node --env-file=syncwave-rust/.env syncwave-rust/tests/fixture/realtime_ws_v3.mjs`（env 指向 17015/realtime-v3-temp） | 0 | 8 类非法子协议全部 HTTP 400 `unsupported_protocol`；坏 ticket + 坏子协议仍 400（gate 先于 ticket）；合法子协议 + 缺 ticket 401；旧 v2 客户端无法 open；同一 ticket 随后 v3 升级成功（ready=3，101 回显）；Redis user/node 租约索引在 9 次拒绝前后为空、真实连接后含 connection_id、关闭后移除 | [realtime-ws-v3-temp.log](logs/realtime-ws-v3-temp.log) |
| 安全/关闭码回归 | `node syncwave-rust/tests/fixture/realtime_security.mjs`（17015） | 0 | 既有 401/403/400 语义、101 回显、v2 帧 1008、未知帧 1008、file 事件帧 1008、会话撤销 4401 | [realtime-security-temp.log](logs/realtime-security-temp.log) |
| v3 帧真实发送/读取 | `node syncwave-rust/tests/fixture/realtime_v3_frames.mjs`（17015） | 0 | text `message.send`→`message.persisted` v3；重复 ACK 同 message/seq；同键冲突 `message_conflict` error v3 且连接保持；ping/pong v3；read.updated v3 | [realtime-v3-frames-temp.log](logs/realtime-v3-frames-temp.log) |
| Gateway/Router 混合版本 | `node --env-file=syncwave-rust/.env syncwave-rust/tests/fixture/realtime_router_version_mix.mjs`（17015） | 0 | 真实 NATS 注入 v2 节点投递被拒绝（日志 `protocol_version_mismatch` 递增，客户端未收到）；v3 投递版本 3 且 data 语义保留 | [realtime-router-version-mix-temp.log](logs/realtime-router-version-mix-temp.log) |
| 票据过期 | `node syncwave-rust/tests/fixture/realtime_ticket_expiry.mjs`（17015） | 0 | 带 v3 子协议 fresh 101 且回显；等待 62025ms 后 expired 401 | [realtime-ticket-expiry-temp.log](logs/realtime-ticket-expiry-temp.log) |
| 负向安全基线 | `node syncwave-rust/tests/fixture/realtime_negative_baseline.test.mjs`（17015） | **1（预期）** | 3/3 故意失败断言全部按安全预期失败：重放 ticket 401（非 101）、v2 帧 1008（非静默接受）、无子协议旧 v2 客户端 400（非 101） | [realtime-negative-baseline-temp.log](logs/realtime-negative-baseline-temp.log) |
| 停止临时 Gateway | `scripts/stop_temp_v3_gateway.sh` | 0 | 容器移除，保留日志 | [temp-gateway-final.log](logs/temp-gateway-final.log) / [removed](logs/temp-gateway-removed.txt) |
| 最终状态/秘密扫描 | `scripts/collect_final_state.sh` | 0 | revision/容器/哈希；`secret_values_scanned=38 leaked_files=0`；live 17003/17004 仍返回 401（旧 v2） | [final-state.log](logs/final-state.log) / [file-manifest.sha256](file-manifest.sha256) |

说明：`realtime_router_version_mix.mjs` 首次自测因 fixture 用 JSON 字符串比较对象键顺序而误报（不是服务端问题），已改为键排序后的规范化比较，最终日志 exit 0；该失败不影响实现代码。

## 剩余 live 验证（等待 lead/Web cutover 窗口，当前未执行）

以下在 live 切到 v3 **之前无法通过**（live Router 仍发 v2 帧，v3 Gateway 会 fail-closed 丢弃；旧 live Gateway 仍是 v2）：
1. 在统一 cutover 窗口同版本重建/启动 Router 与双 Gateway（及 Web/Main v3 客户端），再跑全部更新后的真实 fixture：`realtime_smoke`、`membership`、`budget`、`limits`、`core_loss`、`dependencies`、`ticket_expiry`、`redis_outage`、`lease_probe`、`router_g2`、`router_restart`、`router_fail_closed`、`realtime_sync_v3`、`s4_*` 及 `sync_*` 受影响脚本；`realtime_ws_v3`/`realtime_v3_frames`/`realtime_router_version_mix`/`realtime_negative_baseline.test` 也需在 v3 live 端口复跑绑定最终 revision。
2. `/v1/sync` BFF 的真实 v3 透传、2 MiB、reset/v2 token 回归（代码未改，仍需在 cutover 后与 G2 一起实跑确认）。
3. 真实文件消息（image/file/sticker）经 v3 Gateway → Collaboration → Files reserve → Outbox → v3 Router → 客户端 `message.created` 的端到端（依赖 Collaboration/Files 文件消息并行实现完成）；Router 对 Files 流隔离（不订阅、无 ACL、Files 事件不产生 WS 帧）的真实 NATS 证据属于任务组 5.3/5.4/7.3，需要在 Files stream 启用后验证；本次仅静态/单元与 NATS 注入协议层验证，不宣称完成。
4. 真实打包 Electron/Main：`WebSocket(url, ['syncwave.ws.v3'])`、101 子协议校验、ready=3、帧版本校验、协议不兼容终止状态/不无限重连与全量 S6 回归（由 Web owner + lead 在 cutover 后执行）。
5. 旧 HTTP 客户端残余风险：本变更未新增 HTTP `/v1/sync` 版本 gate，按 design/验收计划记录，不宣称全部旧 HTTP 客户端已拒绝。

## 交接/风险备注

- Web 契约（已回复 impl-web）：子协议精确 `syncwave.ws.v3`；失败为升级前 HTTP **400 `unsupported_protocol`**（不是 WS close code）；成功 101 回显该子协议；`connection.ready`/所有帧 version=3；旧 v2 帧升级后 1008；文件 content 由 Collaboration 校验、Gateway/Router 原样透传；`wst2` 票据前缀不变；live 17003/17004 尚未切 v3。
- 测试用户：既有 fixture 一样通过真实 Identity 创建随机测试用户/会话，未清理（不属于本任务 DB/SQL 边界）；证据不包含 token/密码。
- `syncwave-rust/README.md` 为 platform/lead 所有，仍可能描述旧 WS v2；服务级 `services/realtime/README.md` 已更新。建议 lead/platform 在 cutover 时同步顶层 README/部署手册中的协议版本描述与 v3 窗口步骤。
- 未勾选 OpenSpec tasks、未提交/推送/归档；最终独立验收仍未执行。
