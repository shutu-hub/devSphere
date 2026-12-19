# openim-im-parity Phase 4：Identity 受权在线状态与 Realtime 双 Gateway presence（任务 4.7）

日期：2026-12-18（Asia/Shanghai；命令日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.7。状态：**任务 4.7 实现与真实依赖自测完成**；无新增迁移，本地开发库仍为迁移版本 1/2/3；live Identity、Realtime 与 NATS 均未重启或切换；不是最终独立验收声明。

关联：[design](../../../../../../openspec/changes/openim-im-parity/design.md)、[openim-identity spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-identity/spec.md)、[Identity 契约](../../../../../../docs/engineering/openim-identity-contract.md) §3.6/§3.7、[WS v5 协议契约](../../../../../../docs/engineering/openim-ws-v5-protocol-contract.md) §4.8/§4.9/§5.3/§5.4、[Identity 验收计划](../../../../../../docs/engineering/openim-identity-acceptance-plan.md) §4.5、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。前序证据：[4.1](../20261218-identity-contract/REPORT.md)、[4.2](../20261218-identity-migration/REPORT.md)、[4.3](../20261218-identity-sessions/REPORT.md)、[4.4](../20261218-identity-profile/REPORT.md)、[4.5](../20261218-identity-settings/REPORT.md)、[4.6](../20261218-identity-notification-accounts/REPORT.md)。

## 1. 本轮变更

### 1.1 数据范围、配置与发布边界

- 任务 4.7 不新增迁移、不修改 PostgreSQL 结构、不改写 0001–0003；在线状态没有 Identity 表，权威仍是 Realtime 的 Redis 连接租约。本地业务库当前迁移版本为 1/2/3，没有新的备份/恢复窗口。
- **新增配置**：
  - Identity 必填 `SYNCWAVE_REALTIME_INTERNAL_URL`（真实 Realtime Gateway 根 URL）与 `SYNCWAVE_REALTIME_SERVICE_TOKEN`（Identity 调用 Realtime presence 查询的 outgoing token；至少 32 个可见 ASCII 字符、与 Identity 三个入站 caller token 不同）。
  - Realtime Gateway 必填 `SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN`（与 Identity 的 `SYNCWAVE_REALTIME_SERVICE_TOKEN` 同值，与 Gateway 的 Identity/Collaboration caller token 不同）。
  - NATS realtime 用户获得 `presence.user.>` 的 publish 与 subscribe 权限（[nats.conf](../../../../../../syncwave-rust/deploy/compose/nats.conf)）；配置示例已更新到 `deploy/config/identity.env.example`、`deploy/config/realtime.env.example`，本地忽略的 `identity.local.env`/`realtime.local.env` 已同步测试值（值不写入证据）。
- **不切换 live**：live Identity、Realtime Gateway 与 NATS 容器均未重启/切换；live Identity 仍是旧二进制（不含新 `online-status` 入口、票据 `platform` 与 Realtime batch scope），live NATS 仍是启动时加载的旧 ACL，presence hint 权限尚未在 live 生效。新配置必须随统一 cutover/发布窗口生效；本轮验证使用私有真实 NATS 和临时 Gateway 进程。
- 未提交、推送、归档、部署或修改 live 容器；未改写任务 4.1–4.6 的冻结证据与 manifest。

### 1.2 Identity 实现

- `POST /v1/users/online-status`（任意有效 access session；精确 body `{"user_ids":[...]}`）：
  - 唯一 1..1000 个目标；空/重复/非法 ID/未知字段/无查询参数约束均为 `400 invalid_request`，超量为 `400 presence_limit_exceeded`；任何目标不存在为 `403 presence_not_allowed`，无部分结果。
  - 先查询 Identity 自有 `users` 确认所有目标存在，再通过受权 Realtime 查询获取租约投影；响应 `{"statuses":[{"user_id":...,"online_platforms":[...]}]}` 按 `user_id` 数值升序，只包含公开平台集合。
  - Realtime 不可用、响应缺失/重复/不合法或平台字段不合法统一 `503 presence_state_unavailable`，不以空数组伪装离线；不回显 device/session/connection/token/background。
- Identity 出站 `PresenceClient` 使用固定超时、重定向禁用、无代理、最大响应体限制、严格响应校验（精确目标集合、平台规范化/排序/去重/64 上限），仅调用 `POST /internal/v1/presence/query`。
- `TicketContext` 增加 Identity 规范化 `platform`（从 `sessions` 关联 `devices.platform`，空/超长 → `unknown`），供 Gateway 写入租约；`/internal/v1/auth/ws-tickets/verify` 响应新增 `platform`。
- `POST /internal/v1/users/batch` 的 caller 从仅 Collaboration 扩为 Collaboration + Realtime（仍 1..100、缺失省略、非法 400、现有去重语义），并更新契约调用表、部署配置和权限负向测试；Files 仍只能 sessions/verify，普通 access token 不能访问内部接口。
- 配置在启动时校验：URL 必须是无 userinfo/query/fragment 的 http(s) 根，token 必须合格且不与入站 token 重复。

### 1.3 Realtime 实现

- **Redis 租约**：`ConnectionLease` 新增 `platform`（默认缺失兼容旧租约，写出前规范化）与每连接 `background`（默认 false，心跳租约写入保持当前值）；键族仍为 `syncwave:realtime:lease:{connection_id}`、`syncwave:realtime:user:{user_id}:connections`、`syncwave:realtime:node:{node_id}:connections`。
- **在线平台聚合**：对请求用户并行读取有效连接租约，规范化平台、去重、按 UTF-8 码点升序，最多 64 个；缺失/无效租约按现有索引清理逻辑处理，Redis 失败整次失败。
- **Gateway 内部查询**：`POST /internal/v1/presence/query` 仅接受 `SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN`（常量时间比较；缺失/错误/普通 access token 均 401），请求唯一 1..1000 个 ID，返回 `{"statuses":[...]}`；不要求目标存在（存在性由 Identity 校验），Redis 失败返回 503 `presence_state_unavailable`。
- **WS v5 presence**：
  - `presence.subscriptions` 严格解析；重复/交集/超过单连接 1000 订阅/超过数组上限/目标不存在均整次失败且不部分修改订阅；成功由 `presence.snapshot` 返回全部当前订阅（按 user_id 数值升序）。
  - 订阅、取消订阅及纯读取都回 `presence.snapshot`；订阅目标存在性通过 Identity `/internal/v1/users/batch` 按 100 分块校验。`presence.updated` 只在缓存平台集合实际变化时发送，只含 `event_id` 与 `data.{user_id,online_platforms}`。
  - `presence.background` 更新仅当前连接的 AtomicBool 与 Redis 租约（含失败回滚与 `presence.background.updated` 确认），不改变平台集合、不触发 `presence.updated`。
  - 连接断开、会话撤销/强制下线窗口结束时删除连接租约、订阅与后台状态，重连默认无订阅；subscription map 是连接级内存派生状态，不持久化。
- **Core NATS 提示与重读**：连接建立与清理后发布 `presence.user.<user_id>`（空 payload）；本节点订阅 `presence.user.>`，收到提示后重读 Redis，仅向仍订阅且平台集合变化的本地连接发 `presence.updated`。若 presence 提示订阅调用显式失败，Gateway 启动 1 秒本地租约轮询回退；提示丢失/订阅权限不可用时不能产生虚假离线（以 Redis 为准），客户端仍须重连后重读快照。
- **协议/单元覆盖**：`protocol.rs` 新增 presence 帧结构、严格解析与快照/更新/后台响应构造及测试；`presence.rs` 负责平台规范化与聚合/排序/去重/64 上限测试；`lease.rs` 与 `internal.rs` 增加兼容字段、批量用户存在性和对应测试。

### 1.4 测试与文档

- 新增 Identity 集成测试 `online_status_input_and_existence_boundaries_are_real`（无效输入/缺失目标/鉴权/服务 token 负向）；`ws_tickets_are_real_redis_single_use_and_internal_only` 增加 `platform=win32` 断言；内部 caller/batch/files 回归说明更新。
- 新增 Realtime 真实双 Gateway E2E `services/realtime/tests/presence_gateway_e2e.rs`（任务 4.7 的私有真实 NATS、两个真实 Gateway、进程内真实 Identity router、真实 PostgreSQL/Redis；测试依赖 `syncwave-identity` 仅用于测试装配）。
- 文档更新：Identity/Realtime README、主 README 环境表与端点/测试段、Identity 契约、WS v5 契约任务边界、程序计划、OpenSpec design/tasks、证据索引。

## 2. 环境与测试方法

- WSL Ubuntu-22.04 + Docker；固定 Rust 镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；真实 PostgreSQL 17、真实 Redis、真实 `nats-server` 2.11.17（从实际 NATS 容器复制二进制到测试容器 `/nats-server`，测试进程独立启动私有 NATS，未连接 live NATS）。
- 私有 NATS 使用仓库 `deploy/compose/nats.conf`，替换临时端口与 JetStream 临时目录；测试环境使用 `.env` 中的真实 NATS 密码使其账号可认证。NATS 启动日志和完整 E2E 日志在 [cargo-test-presence-gateway-e2e.log](logs/cargo-test-presence-gateway-e2e.log)。
- 真实 Identity router 在测试进程内由 `syncwave_identity::build_router_from_env()` 装配，使用真实 `Dependencies`（PostgreSQL 池、health/business Redis）并绑定真实 TCP 监听端口；所有 HTTP 调用是真实 HTTP，不是 mock。它不是独立 Identity 进程，也没有启动 live Identity。测试通过 Identity public API 注册 4 个真实用户、登录创建设备/session、签发一次性 WS 票据。
- 两个 `realtime-gateway` 是真实子进程（`CARGO_BIN_EXE_realtime-gateway`），各自唯一 `SYNCWAVE_NODE_ID`、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID`、端口；连接真实私有 NATS 与 live Redis（realtime 用户），会话检查配置为 300ms（合法配置范围 100–30000ms），租约 15s、心跳 1s。测试结束后清理测试进程，未重启 live Gateway/NATS/Redis。
- 测试使用真实 WebSocket v5 握手（`Sec-WebSocket-Protocol: syncwave.ws.v5`），包含两个订阅者（不同 Gateway）、目标用户的 `win32`/`web` 多平台连接和同平台重复连接；还使用真实 NATS 订阅观察 `presence.user.<id>` 提示，使用真实 Redis 读取租约验证 `platform`/`background`，直连内部 presence 查询验证服务 token 隔离。
- 测试清理断言：4 个测试用户及 session/device/credentials 通过真实 PostgreSQL 删除（测试内 `cleanup_identity_users` 验证 `users` 行归零）；测试用户 Redis connection index、两个测试 Gateway node index 断言为空；测试断言 `leftover_task47_test_users=0`、`leftover_presence_test_devices=0`（见 §3）。未清理既有任务 3.5 Push E2E 的跨服务 fixture（见 §5）。
- 无 mock/内存替身、无固定成功；除测试通过 `syncwave-identity` dev-dependency 复用真实 Identity router 外，所有状态和响应来自真实 PostgreSQL/Redis/NATS/Gateway。秘密只从本地忽略 env 文件读取，不写入日志/报告。

## 3. 验证结果

| 验证 | 命令/结果 | 原始日志 |
|---|---|---|
| Identity 真实 PostgreSQL/Redis 集成 | `cargo test -p syncwave-identity --features integration --test auth_integration --locked -- --test-threads=1`，**26 passed / 0 failed**，退出码 0（190.69s） | [cargo-test-identity-auth-integration.log](logs/cargo-test-identity-auth-integration.log) |
| Identity 库单测 | `cargo test -p syncwave-identity --lib --locked`，**17 passed / 0 failed**（4.31s） | [cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log) |
| Identity schema 回归 | `cargo test -p syncwave-identity --features integration --test schema_contract --locked -- --test-threads=1`，**1 passed** | [cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log) |
| Identity 迁移回归 | `cargo test -p syncwave-identity --features integration --test migration_contract --locked -- --test-threads=1`，**3 passed** | [cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log) |
| Realtime 库单测（含新 presence 帧/聚合/配置） | `cargo test -p syncwave-realtime --lib --locked`，**79 passed / 0 failed** | [cargo-test-realtime-lib.log](logs/cargo-test-realtime-lib.log) |
| 既有 Realtime Push E2E 回归 | `cargo test -p syncwave-realtime --features integration --test push_ephemeral_gateway_e2e --locked -- --test-threads=1 --nocapture`，**1 passed / 0 failed**（13.98s） | [cargo-test-push-ephemeral-gateway-e2e.log](logs/cargo-test-push-ephemeral-gateway-e2e.log) |
| **任务 4.7 真实 presence E2E** | 私有真实 NATS + 真实双 Gateway + 真实 PostgreSQL/Redis + 进程内真实 Identity router；`cargo test -p syncwave-realtime --features integration --test presence_gateway_e2e --locked -- --test-threads=1 --nocapture`，**1 passed / 0 failed**（24.59s） | [cargo-test-presence-gateway-e2e.log](logs/cargo-test-presence-gateway-e2e.log) |
| 格式 | `cargo fmt --all -- --check`，退出码 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Clippy（Identity/Realtime all targets） | Identity、Realtime 均 `--features integration --all-targets --locked -- -D warnings`，退出码 0 | [cargo-clippy-identity.log](logs/cargo-clippy-identity.log)、[cargo-clippy-realtime.log](logs/cargo-clippy-realtime.log) |
| Workspace 检查 | `cargo check --workspace --locked`，退出码 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| 迁移/服务状态 | 迁移版本 1/2/3；live Identity 启动时间仍 `2026-12-17T16:26:43Z`、running=true、`/health/ready` 200；live NATS 启动时间仍 `2026-12-17T13:45:19Z`、未 reload/restart | [live-health-after-task.log](logs/live-health-after-task.log) |
| 测试后数据库/残留 | `users=4728`、`user_credentials=4728`、`sessions=devices=5004`、`manager_level_nonzero=0`、`user_commands=user_client_configs=0`；`leftover_task47_test_users=0`、`leftover_presence_test_devices=0`、`leftover_known_test_users_excluding_historical_ccb=0`、`historical_ccb_test_users=12`、临时库 0；`round22_push_e2e_users=6`、`round22_push_e2e_rooms=2`（见 §5） | [live-db-state.log](logs/live-db-state.log) |
| OpenSpec strict（当前 change） | 详见 [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log) | 同左 |
| OpenSpec strict（受影响旧 change） | 详见 [openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) | 同左 |
| OpenSpec 进度 | 详见 [openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json) | 同左 |
| 相对链接/工作树/manifest | [links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) | 同左 |

OpenSpec 进度结果：任务 4.7 完成后 **25/126**（remaining 101），`task_id=31 done=true`。

## 4. 用例映射与断言

### 4.1 IDN-PRESENCE 用例

| 用例 | 本轮真实断言 | 状态 |
|---|---|---|
| IDN-PRESENCE-01 | 目标用户在 Gateway A 建两个平台/重复连接、Gateway B 建另一平台；HTTP `online-status` 返回 `["web","win32"]`，与 WS `presence.snapshot` 一致；删除一个同平台连接不推送更新，删除最后 win32 连接后更新为 `["web"]`，删除全部后为 `[]`；查询本人/他人均支持，状态按 user_id 升序且只有 `user_id`/`online_platforms`，无 device/session/connection/token/background 字段 | 自测通过 |
| IDN-PRESENCE-02 | 两个订阅者分处两 Gateway，订阅目标后收到 `presence.snapshot`；目标平台变化时双方收到 `presence.updated`；一个订阅者取消后不再收到、另一个继续收到；全退订后不出现在快照；关闭/重连订阅者后新连接纯读取为空快照，必须重新订阅；断开连接清理订阅 | 自测通过 |
| IDN-PRESENCE-03 | 通过真实 Identity `POST /v1/auth/logout` 撤销目标当前 session；Gateway 在配置的 300ms 会话检查窗口内以关闭码 **4401** 关闭该连接，Redis 租约与平台集合收敛为空；订阅者收到离线更新，HTTP 查询为 `[]`；其他用户/会话（两个订阅者）仍在线，不受影响；未出现陈旧在线 | 自测通过（使用 session logout；admin force-logout 仍由任务 4.3/4.10 覆盖） |
| IDN-PRESENCE-04 | HTTP：空/重复/非法 ID/未知字段 400 `invalid_request`、>1000 400 `presence_limit_exceeded`、任一缺失 403 `presence_not_allowed`、未认证/服务 token 401 由 Identity 集成测试以真实 HTTP 覆盖；presence E2E 另覆盖成功路径、响应字段/排序与停止 Gateway A 后 503 `presence_state_unavailable`。WS：重复、订阅/取消交集、1001 个目标、缺失目标均整次失败且纯读取确认订阅集合未变；内部查询缺 token/普通 access token 401、有效服务 token 200；平台聚合 64 上限由单元测试覆盖。**WS Redis 故障导致的 `presence_state_unavailable` 未单独注入**，归 4.10/12.3 故障验收（代码路径返回该错误） | 自测通过（WS 依赖故障注入部分留待 4.10） |
| IDN-PRESENCE-05 | 跨 Gateway 平台更新由私有 NATS `presence.user.<id>` 提示驱动；观察真实 NATS 收到连接建立提示；同平台重复连接去重且不误发；`presence.background=true` 写 Redis 租约但平台集合不变、不发 `presence.updated`；logout 后重连的新连接后台状态恢复 false；快照/更新/HTTP 状态均升序且从 Identity 规范化的 `win32`/`web` 平台产生；重连默认无旧订阅/后台状态 | 自测通过（平台 64 上限/格式由单元测试覆盖） |

### 4.2 其他相关覆盖与边界

- **内部 caller 扩权**：`/internal/v1/users/batch` 新增 Realtime caller 及存在性使用，Files 仍仅 sessions/verify；Identity 集成测试和 presence E2E 覆盖权限矩阵。
- **配置错误边界**：Identity 对新增 URL/token 的缺失、非法格式、与入站 token 重复启动失败；Realtime 对入站 token 缺失/非法/与既有 caller token 重复启动失败（单测覆盖）。测试前会核对 Identity outgoing token 与 Realtime incoming token、NATS realtime 密码与 Gateway 密码一致。
- **兼容性**：`ConnectionLease` 新字段有 serde 默认值，旧租约可读；Identity TicketContext 新字段对旧 Realtime 二进制可忽略；旧 Realtime Push E2E 使用 live 旧 NATS/Identity/Redis 回归通过（该 E2E 不使用 presence 帧）。
- **性能/故障**：本轮未执行 presence 的 1/5/10 并发档、≥1000 有效样本延迟/吞吐或 Redis/NATS 中断注入；仅做功能与一次真实双 Gateway 端到端（24.59s 含启动/清理）。性能/故障归 4.10/12.3/12.4。
- **未覆盖**：独立 Electron/WS UI（11.12/11.15）、真实通知/推送消费 background（8.3/9.x）、NATS 权限在 live 的实际 reload 与 live 服务切换（cutover 窗口）、多主机网络分区；不在本任务自测通过声明范围内。

## 5. 修复、残留与清理

- 修复/质量：
  - 新测试中修正了 Clippy 检出的不可循环循环、map keys 遍历和未使用变量；对既有 `message_metadata` 单测的 `Default` 字段初始化写法做了仅 lint 修正，使 Realtime `--all-targets` Clippy 通过；无产品行为改变。
  - 无测试断言失败；最终 26/26、17/17、79/79、E2E 1/1+1/1 全部通过。
- **Presence 自有 fixture 清理**：E2E 删除自身 4 个 Identity 用户（连带 credentials/sessions/devices）并断言 Redis user/node connection index 为空；检查结果 `leftover_task47_test_users=0`、`leftover_presence_test_devices=0`、`leftover_known_test_users_excluding_historical_ccb=0`、临时数据库 0。测试自建私有 NATS 临时目录随测试进程清理，未触碰 live NATS/Redis 业务键。
- **既有 Push E2E 残留（已单独计数）**：为回归任务 3.5 的 `push_ephemeral_gateway_e2e`，本轮运行了两次（一次探索、一次最终记录）；该既有测试每轮注册 3 个用户、创建 1 个群聊与好友关系，且任务 3.5 证据明确说明不删除这些业务实体。因此真实 Identity 库从任务 4.6 结束基线 `users=4722, credentials=4722, sessions=devices=4992` 增至 `users=4728, credentials=4728, sessions=devices=5004`；差额为 **6 个 `pusha/pushb/pushd` 用户、2 个 `push-e2e-` 群聊、12 个 session/device**，由检查脚本的 `round22_push_e2e_users=6`、`round22_push_e2e_rooms=2` 单列。未删除这些跨服务 fixture，避免只删 Identity 侧造成 Collaboration 孤儿；它们不是任务 4.7 presence E2E 残留。
- **历史数据**：12 个 2026-12-16/17 已存在的 `ccb` 测试前缀用户保持不变；未新增 `ccb` 用户。
- **live 配置未生效**：仓库 `nats.conf` 已加 realtime 的 `presence.user.>` publish/subscribe 权限，但 live NATS 容器未 reload/restart（`started_at` 不变），所以 live 上 presence 提示权限尚未生效；live Identity 仍为旧二进制，`/v1/users/online-status`、票据 `platform` 与 Realtime batch scope 尚未在 live 对外提供。本地新增 Identity outgoing/Realtime incoming token 也未注入 live 容器。最终切换需同时更新 Identity/Realtime 环境、NATS ACL 与版本。
- 未修改 4.1–4.6 冻结证据与 manifest；无新迁移。

## 6. 边界与后续

- **运行期**：真实 presence E2E 使用私有 NATS 和临时 Gateway 进程，Identity router 是在测试进程内通过真实 TCP/HTTP 装配的真实 router，并非独立 Identity 进程，也没有触碰 live 监听端口；live 服务仍是旧版本。最终独立运行期/切换验证由 4.10/12.4 承接。
- **NATS ACL**：Core NATS hints 已实现并在私有 NATS（仓库配置）验证；live NATS 的 ACL reload/发布窗口未执行。部署时 realtime 用户必须具备 `presence.user.>` publish/subscribe，否则不能依赖 live hints。Gateway 在提示订阅调用显式失败时会启用轮询回退；NATS 客户端对权限拒绝可能异步吞掉订阅，因此运维必须以 NATS 配置和日志确认权限，不能把“订阅调用未报错”当作权限生效。
- **后台状态**：`background` 已真实写入 Redis 租约并有连接级生命周期，但没有在通知/离线推送路径消费；通知目标/接收设置/会话级设置/供应商策略由 8.3/9.x 完成。
- **故障/性能**：WS 侧 Redis 中断、NATS 丢失/重连与故障注入、presence 1/5/10 性能档和更大订阅集规模未在本任务执行；HTTP 侧 Realtime 依赖不可用 503 已用停止 Gateway A 的真实故障验证。相关预算归 4.10/12.3/12.4。
- **UI 与业务通知**：v5 presence 的 UI 展示（联系人/群成员/资料卡、无虚假在线、无障碍与真实 Electron）归 11.12/11.15；业务通知发送与后台状态消费归 8.3/9.x；本任务不声称这些完成。
- 任务 3.9 的 64 KiB 内容 + JSON 转义超过 256 KiB NATS 流上限仍 **blocked**；未提交、推送、归档、部署或切换 live 服务。

## 7. 结论

任务 4.7 已实现 Identity 受权在线状态查询、Realtime 真实 Redis 租约平台投影、WS v5 presence 订阅/取消/更新/后台状态、Core NATS 提示跨 Gateway 收敛和会话撤销/断线/重连收敛。真实 PostgreSQL/Redis 的 Identity 集成 26/26、Realtime 单元 79/79、旧 Push E2E 1/1、新 presence 双 Gateway E2E 1/1 均通过，格式/Clippy/workspace check 通过。presence 自有 Identity 用户/设备/会话及 Redis 索引残留为 0；6 个 Push E2E 回归 fixture 用户/2 个群聊已单列，未与 presence 测试混淆。live 服务与 NATS ACL 尚未切换，最终独立验收与后续故障/性能/UI 工作按计划继续。

## 8. 证据文件

- 运行/检查脚本：[run-target-cargo.sh](logs/run-target-cargo.sh)、[run-logged-cargo.sh](logs/run-logged-cargo.sh)、[run-realtime-integration.sh](logs/run-realtime-integration.sh)、[run-realtime-logged.sh](logs/run-realtime-logged.sh)、[check-live-db-state.sh](logs/check-live-db-state.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)。
- 测试/静态检查：[cargo-test-identity-auth-integration.log](logs/cargo-test-identity-auth-integration.log)、[cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log)、[cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log)、[cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log)、[cargo-test-realtime-lib.log](logs/cargo-test-realtime-lib.log)、[cargo-test-push-ephemeral-gateway-e2e.log](logs/cargo-test-push-ephemeral-gateway-e2e.log)、[cargo-test-presence-gateway-e2e.log](logs/cargo-test-presence-gateway-e2e.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-identity.log](logs/cargo-clippy-identity.log)、[cargo-clippy-realtime.log](logs/cargo-clippy-realtime.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)。
- 数据库/运行状态：[live-db-state.log](logs/live-db-state.log)、[live-health-after-task.log](logs/live-health-after-task.log)。
- OpenSpec/环境：[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[links-check.log](logs/links-check.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
