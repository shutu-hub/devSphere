# G2 Realtime 侧实现与真实自测报告

日期：2026-12-16；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；工作区包含未提交的 G2 源码/测试/证据。角色：G2 Realtime owner（impl-realtime）。本报告是实现者真实自测证据，**不是独立验收结论**；未执行提交、推送、归档、生产或数据迁移，未修改 Collaboration/Identity 源码、共享 crate、根 Cargo、compose、OpenSpec 或 tasks、AGENTS、README 及其他 docs（仅在本证据目录落盘）及 G2 迁移/表结构。

## 1. 范围与冻结边界

遵循 lead 冻结的 G2 边界：

- WS 保持协议 **v2**，不新增联系人/群 WS 帧或事件类型；
- `/v1/sync` 与 room `after_change` 的 token codec 由 Collaboration 升级到 **v3**，Realtime 只做认证后的 JSON 透传、`reset_required` 映射与传输上限；
- Router 只消费既有 4 类 collaboration 事件，`expected_subject`、durable consumer、`schema_version=2`、DLQ 语义不变，不扩展 Files 引用事件；
- Router 只对成员集合变化（`room.created`/`room.member.changed`）刷新成员快照；角色/禁言/转让/资料/全禁不写 Outbox，Realtime 不订阅新事件、不读角色/禁言作路由依据；
- 解散时 Collaboration snapshot 返回空成员 + 当前 `acl_version`；Router 必须 fail-closed；
- BFF 只透传业务 JSON，不解析/生成 token，不截断同步页，不伪造成功或空页。

## 2. 代码改动摘要

| 文件 | 变更 |
|---|---|
| `syncwave-rust/services/realtime/src/internal.rs` | 把 Identity/Collaboration 响应读取改为**流式分块 + 硬上限**（协作为 2 MiB，Identity 为 256 KiB）；`Content-Length` 超限立即拒绝，chunked/低报 `Content-Length` 的响应在累计超过 2 MiB 时立即中止读取，不返回部分响应。`/v1/sync` 超限映射到稳定 `sync_response_too_large`（非可重试）；其他 Collaboration 调用维持 `dependency_unavailable`。新增 6 个 Rust 测试（含真实本地上游边界：恰好 2 MiB 成功、2 MiB+1 声明/分块失败、v3 透传、409 `reset_scope` 保留、非 sync 超限语义）。 |
| `syncwave-rust/services/realtime/src/error.rs` | 新增 HTTP **502** `sync_response_too_large` 稳定错误（`{error:{code,message,request_id}}` + `x-request-id`），无 `reset_scope`、无 token；新增错误 envelope 测试。 |
| `syncwave-rust/services/realtime/src/gateway.rs` | `/v1/sync` 错误映射新增 `sync_response_too_large -> 502`；`reset_required` 仅 `reset_scope=sync` 映射 409 的既有语义保持不变；新增映射/protocol v2/G2 帧拒绝测试。未加业务页段解析，继续 `serde_json::Value` 透传。 |
| `syncwave-rust/services/realtime/src/router.rs` | 抽出 `resolve_membership` 缓存解析：`room.created`/`room.member.changed` **强制刷新**（先驱逐缓存再回源）；缓存过期或版本不足先驱逐再回源；回源失败、快照 `room_id` 不匹配或 `acl_version < required_acl` 时**驱逐缓存并 fail-closed**（返回可重试错误，后续事件不得复用旧成员）；消息事件继续按 `room_acl_version` 校验缓存。新增缓存/事件契约测试 8 个，`expected_subject` 仍仅 4 项、File 事件为 Poison、schema 仍为 2。 |
| `syncwave-rust/tests/fixture/g2_friend.mjs`（新） | 测试用真实公开 API 建立好友关系（`/v1/contacts/requests` + 接受），供 G2 新测试与旧 realtime/sync 回归夹具在好友门禁下准备数据，不绕过业务入口。 |
| `syncwave-rust/tests/fixture/realtime_sync_v3.mjs`（新） | 真实 Identity/Collaboration/Gateway BFF/WS：v3 全段透传、分页、旧 v2 sync/room token reset、v3 room change_token、WS v2 无新帧、未知 G2 客户端帧 1008、重连后 v3 同步收敛。 |
| `syncwave-rust/tests/fixture/realtime_sync_v3_size.mjs`（新） | 真实构造 100 房间/100 联系人/100 待处理申请/100 拉黑的最坏页并测量；受控真实数据触发超 2 MiB；验证不截断、错误 envelope、cursor 不推进、同 cursor 小页成功。 |
| `syncwave-rust/tests/fixture/realtime_router_g2.mjs`（新） | 真实 Router/Outbox/JetStream/Redis/PG/双 Gateway：成员集合事件最小化、角色/禁言/转让/资料/全禁不写 Outbox、`role=admin` 快照路由正常、移除后停止投递、解散单条 `member.changed`、空成员快照、重放真实旧消息不投递。 |
| `syncwave-rust/tests/fixture/realtime_router_restart.mjs`（新） | 真实停止/重启 `syncwave-s1-router-app`，验证 durable consumer 在客户端保持连接时恢复排队事件投递。 |
| `syncwave-rust/tests/fixture/realtime_router_fail_closed.mjs`（新） | 真实 Router（60 s 缓存 TTL）+ 可停止的真实转发代理（不伪造响应）：成员快照刷新失败时驱逐缓存、不投递；恢复后保留成员（owner）收到重试事件，被移除成员永远收不到。仅停止/恢复本项目 router/outbox 容器，不重启 Collaboration/Identity。 |
| `syncwave-rust/tests/fixture/g2_sync_worst_page_seed.mjs`（新） | 可复用真实最坏页种子上游：通过真实公开 API 创建可登录账号（打印 username/user id，不打印 token）及 100 个群、每群一条 8192 字节控制字符消息；记录真实 BFF 各 `limit` 状态/字节数，供 Web/Electron owner 复测有界递减 limit 回退。 |
| 既有 `realtime_*.mjs` / `sync_*.mjs`（修改） | `realtime_smoke/membership/budget/dependencies/limits/core_loss`、`sync_smoke/pagination/reset_trim/epoch_filter/low_id_late/ack_recall/budget/calibration/recall_realtime/negative_baseline` 增加真实好友准备（新房/邀请受好友门禁），sync 页完成判定纳入 v3 新段；保留全部原有断言与故障语义。 |

证据目录只包含本 owner 的服务代码/测试/证据改动；未触碰其他 owner 文件。

## 3. 静态检查与单元测试

命令与日志见 [static-checks-realtime.txt](static-checks-realtime.txt)（exit code 0）：

- `cargo fmt -p syncwave-realtime -- --check` 通过；
- `cargo build -p syncwave-realtime --locked` 通过并更新 `target/debug/realtime-gateway`、`realtime-router`；
- `cargo clippy -p syncwave-realtime --all-targets --locked -- -D warnings` 通过；
- `cargo test -p syncwave-realtime --locked`：**37 passed / 0 failed**（覆盖 BFF 2 MiB 边界、错误映射、v3 透传、MembershipSnapshot `role=admin`/解散空成员、路由缓存强制刷新/失败驱逐/版本不足/mismatched/过期、File 事件 Poison、schema 2、协议 v2）。

此前出现的单测失败 `router::tests::mismatched_room_snapshot_is_rejected_and_cache_evicted` 已调查并修复：测试先写入 acl=1 缓存后仍用 required_acl=1，导致命中缓存而未真正触发回源；改为 required_acl=2 后覆盖真实路径并通过。最终日志见 [unit-realtime.txt](unit-realtime.txt) 与 [static-checks-realtime.txt](static-checks-realtime.txt)。

## 4. 真实链路结果（全部真实 PG/Redis/NATS JetStream/Outbox/Router/Gateway/Identity/Collaboration）

所有命令/退出码/原始日志见 [commands-executed.txt](commands-executed.txt) 与同目录原始 `.txt`。

### 4.1 新增 G2 Realtime 夹具（全部 exit 0）

| 夹具 / 日志 | 关键真实结果 |
|---|---|
| [realtime-sync-v3.txt](realtime-sync-v3.txt) | 经真实 BFF 的 v3 页段 `contacts`/`friend_requests`/`blocks`/`rooms`/`control` 完整透传；`limit=1` 分页产生 `has_more` 并跨页枚举两条 pending；接触备注/字段正确；**有效签名的 v2 sync token 经 BFF → 409 `reset_required` + `reset_scope=sync`、无 token、无假空页**；v2 room `after_change` token 直达 Collaboration → 409 `reset_required` + `reset_scope=room`；v3 room change token 成功；WS `connection.ready` 版本 2，联系人接受/群创建期间无新 G2 帧，发送/接收 `message.created` 仍为 v2；客户端 `contact.updated` 帧被 1008 拒绝；WS 重连后由 v3 完整集合收敛为 2 个好友 + 1 条 pending。 |
| [realtime-sync-v3-size.txt](realtime-sync-v3-size.txt) | 真实构造 100 rooms / 100 contacts / 100 pending / 100 blocks / 100 control 的最坏页：`limit=100` **200 OK，996,850 bytes**（五个页段各 100 项且 `has_more=false`，`Content-Length: 996850`）；转义密集页（8192 字节引号×100 + 60 字符备注×100 + 200 字符申请×100）**200 OK，1,800,459 bytes**；控制字符消息页（每房间 8192 字节 U+0001，JSON 转义约 6 倍）经真实 BFF **502，142 bytes，`error.code=sync_response_too_large`，无 token/无页段、request_id 与 `x-request-id` 一致**；同一旧 token 以 `limit=5` 重试 **200，254,605 bytes**，消息正文完整 8192 字节；再用旧 token `limit=100` 仍稳定 502。 |
| [realtime-router-g2.txt](realtime-router-g2.txt) | 真实群生命周期：Outbox 只出现 `room.created`/`room.member.changed`/`message.created`；成员变更恰为 `added@acl3`、`removed@acl8`、`disbanded@acl9`；角色任免、个人禁言、全员禁言开关、群资料更新、群主转让前后**整张 Outbox 摘要完全不变**（无任何事件）；`role=admin` 快照下路由正常；被移除成员的活跃连接不再收到新消息；解散后真实内部 snapshot 返回 **200、空成员、acl=9**；真实复制旧 `message.created`（Outbox 新行）在解散 member.changed 处理之后重放，**旧成员连接 0 新投递**。 |
| [realtime-router-fail-closed.txt](realtime-router-fail-closed.txt) | 使用真实 Router 二进制（独立实例，`SYNCWAVE_MEMBERSHIP_CACHE_MS=60000`）与真实 HTTP 转发代理。真实移除成员产生 pending `member.changed`；代理停止后真实 Outbox Worker 发布 `member.changed` 与重放的真实旧 `message.created`：**依赖故障期间 owner/被移除成员均 0 投递**（旧缓存被驱逐、重试 fail-closed）；代理恢复后 **owner 收到重试重放 1 次，被移除成员仍 0 次**，双方 socket 保持连接。测试结束恢复主 Router、Outbox，删除临时 Router/代理容器；未停止 Collaboration/Identity。 |
| [realtime-router-restart.txt](realtime-router-restart.txt) | 真实停止 `syncwave-s1-router-app` 期间发送两条消息均已持久化并进入 Outbox/JetStream，网关/客户端保持连接且 0 投递；重启 Router 后两条消息均由 durable consumer 重投递到 owner 与 member，帧版本仍为 v2。 |
| [g2-sync-worst-page-seed.txt](g2-sync-worst-page-seed.txt) | 可复用真实种子：owner `g2worst61eb658b27fd9996`（100 个群，最后消息 8192 字节 U+0001）；BFF `limit=100` → 502 `sync_response_too_large`、`limit=40` → 200 2,003,477 bytes、`limit=20` → 1,002,137、`limit=10` → 501,467、`limit=5` → 251,145、`limit=1` → 50,889；首个成功 limit=40。种子脚本输出不含 access token。 |

### 4.2 既有 Realtime/Sync 回归（全部 exit 0，负向基线按预期 exit 1）

- Realtime：`realtime_smoke`、`realtime_membership`、`realtime_security`、`realtime_budget`（1/5/10 档各 100 次 send/read 与 100 次票据消费，最终 `room_seq=300`）、`realtime_ticket_expiry`（101 → 等待 62.4s → 401）、`realtime_lease_probe`（真实 Redis 租约 TTL=2s、user/node 索引包含连接）、`realtime_limits`（短租约心跳续租、2KiB 队列 1013、SIGTERM 关闭 1001/exit 0/约 605ms）、`realtime_core_loss`（SIGKILL 临时 Gateway 后 1006，另一节点 owner 仍收到 2 条；按设计不恢复被 KILL 节点）。
- Sync：`sync_smoke`、`sync_pagination`、`sync_reset_trim`、`sync_epoch_filter`、`sync_low_id_late`、`sync_ack_recall`、`sync_recall_realtime`、`sync_budget`、`sync_calibration`（独立校准 32.8s 发现并恢复，sync 请求=1、room 拉取=1）。
- 负向基线：`realtime-negative-baseline.txt` **2/2 故意失败（exit 1）**；`sync-negative-baseline.txt` **5/5 故意失败（exit 1）**，均符合“缺陷不可再出现”的预期，不纳入通过计数。

### 4.3 经 lead 批准的跨服务故障回归（全部 exit 0，已恢复）

窗口与健康快照见 [fault-window-states.txt](fault-window-states.txt)：

| 夹具 | 窗口 | 结果 |
|---|---|---|
| `realtime_dependencies` ([log](realtime-dependencies.txt)) | 23:18:59.62–23:19:11.64（12.0s） | 停/起 Identity+Collaboration：Identity 停机握手 503；Collaboration 停机返回 retryable `dependency_unavailable` 帧且连接保持；恢复后发送/路由成功；四个 HTTP 入口恢复 200。 |
| `sync_dependencies` ([log](sync-dependencies.txt)) | 23:19:11.97–23:19:19.80（7.8s） | 停/起 Identity+Collaboration：BFF 在停机时返回 503 且**无 token/无假空**；恢复后 200。 |
| `realtime_redis_outage` ([log](realtime-redis-outage.txt)) | 23:19:20.08–23:19:26.23（6.1s） | 停/起项目 Redis：WS 升级返回 503（不 101）；Redis 重启后瞬时 health 503 已记录在窗口快照，随后 final 快照全部 200。 |

所有被停服务均由夹具 `finally` 恢复；`syncwave-s1-collaboration-app` 未被本 owner 重建；仅本报告所述故障窗口内短暂停止 Identity/Collaboration/Redis。没有触碰其他项目容器、卷或数据库迁移。

### 4.4 补充 Router Poison→DLQ 真实回归（不删除 Stream）

- `nats_p1_inspect SYNCWAVE_REALTIME_DLQ 1` 前：messages=0（[dlq-before.txt](dlq-before.txt)）；
- 向 `outbox_events` 注入一个 schema 2、`event_type=message.created`、`payload={}` 的测试行，由真实 Outbox Worker 发布、真实 Router 判定 `invalid_message_data` 并写入 DLQ；
- 注入后：messages=1，headers `X-Syncwave-Dlq-Reason=invalid_message_data`、`X-Syncwave-Source-Subject=events.collaboration.message.created`（[dlq-after-poison.txt](dlq-after-poison.txt)）；
- 业务 Stream subjects 仍为 `["events.collaboration.>"]`（[stream-collaboration-before.txt](stream-collaboration-before.txt)）；Router 消费者/`expected_subject`/schema 2 未扩展，File 引用事件在单测中被拒绝为 `unsupported_event_type`。
- 该故意毒事件记录（1 条）保留在 Realtime DLQ 中作为测试产物；全局 Outbox 在最终状态为全部 published（见 [db-state.txt](db-state.txt)）。

## 5. 独立 PostgreSQL/Stream 断言

见 [db-state.txt](db-state.txt)：

- 环境事实（非本 owner 修改）：Identity `_sqlx_migrations` 版本 1/2；Collaboration 版本 1/2/3/4；Collaboration 外键数 **0**；
- 全局 Outbox 在捕获时 `published=5657`，无 pending/failed；
- Router G2 房间 `650795207691878400`：`status=disbanded, acl_version=9, profile_version=2, mute_all=f, last_seq=7`；Outbox `room.created:published=1`、`message.created:published=8`、`room.member.changed:published=3`（`added`@3、`removed`@8、`disbanded`@9）；全成员已关闭；
- Fail-closed 房间 `650795314982174720`：`status=active, acl_version=2`；旧成员 `left_at` 已置位、owner 保持 active；Outbox `message.created:published=2`（基线+重放）、`room.created=1`、`room.member.changed=1`；重放行 `9223372036854435116` 为 published；
- Router 重启房间 `650795271629848576`：3 条 `message.created`（1 条基线+2 条排队）全部 published，`room.created=1`；
- sync v3 房间 `650794561685176320`：active，`message.created=1`、`room.created=1`。

## 6. 关键发现与剩余风险

1. **2 MiB 上限的真实可达性**：按当前消息允许的纯文本 8192 字节（Collaboration 只检查字节长度），含 JSON 需转义的控制字符时，100 房间页的真实序列化大小可超过 2 MiB（本测试观察到真实 502）。普通最坏页 996,850 字节、引号转义密集页 1,800,459 字节均在 2 MiB 内。BFF 当前行为符合冻结要求：**不截断、不返回部分页、不推进/不发放 token、稳定 502 `sync_response_too_large`**；同一旧 token 仍可用更小的 `limit=5` 正常同步。
   - 需要 lead/Web 关注：客户端（Electron Main/Web sync validator/错误处理）必须把 502 `sync_response_too_large` 视为失败、保留旧 cursor/集合，不能当成功或自动应用部分页；Electron Main 已有 2 MiB 上限会独立产生 `response_too_large`。若产品要求 `limit=100` 永远成功，则需由 lead 裁决调整页预算/上限或在 Collaboration 限制可导致 6 倍转义的字符（不属于本 owner 权限）。
2. **默认 Router 缓存要求**：`resolve_membership` 在成员事件强制刷新、失败驱逐；生产默认 5s 缓存下，刷新失败后不会再使用旧缓存。真实故障注入测试使用 60s 缓存 TTL 的独立 Router 实例证明驱逐（不改变产品默认配置；60s 是配置允许上界 60000ms 内的合法值）。
3. **用户可见的解散/角色收敛**：Realtime 不为角色/资料/禁言新增 WS 帧；其收敛依赖 `/v1/sync` 与操作响应，已由 v3 透传/暂停验证；本 owner 未改 Web 消费端。
4. **测试环境观察**：故障窗口内 `realtime_redis_outage` 的 Redis 重启后，紧邻瞬间采集到的 17003/17004 health 为 503，随后 final 快照恢复 200；该瞬时状态已原样记录，未并入通过结论。跨服务停止仅发生于 lead 批准的三支夹具窗口，均有窗口起止/前后健康/容器状态记录。

## 7. 未运行项 / 依赖与边界

- 未执行 `s4_outbox_faults.sh` 与 `s4_dlq_faults.sh`：它们会停止项目 NATS 或删除/重建 DLQ Stream（S4 Outbox/NATS 层次）；本 G2 Realtime 侧用真实 Router 重放/重启/poison→DLQ 和经批准的三支故障夹具覆盖所需路径。这两支脚本留给最终整合验收按需重跑。
- 未运行 `collaboration_budget.mjs`、`s7_seed.mjs`、Web/Electron E2E（其他 owner 范围，impl-collaboration/impl-web 负责）；`s4_outbox_faults` 等原有脚本未因本 owner 改动而修改。
- **任务 5.2 的 Electron Main 部分**（真实 Electron Main 的最坏页/旧 token/超大响应/真实重连与 502 消费）属于 Web/Electron owner；本 owner 未运行或修改 Electron，相关跨端验证仍待 impl-web/最终验收补充。本证据中“真实重连”是真实 Gateway/WS 协议级重连 + v3 同步收敛，不冒充 Electron E2E。
- 未改/未验证 Files 引用事件、WS v3、消息新内容类型（G2 非目标，Wave 3 后续）。
- OpenSpec `g2-contacts-groups/tasks.md` 未标记（按指令只报告，不改 OpenSpec/tasks）；最终独立验收未执行；本报告不宣称 G2 或 S7 passed。

## 8. 证据索引与结论

- 环境/拓扑：[environment.txt](environment.txt)、[final-service-state.txt](final-service-state.txt)；故障窗口：[fault-window-states.txt](fault-window-states.txt)
- 命令/退出码/窗口：[commands-executed.txt](commands-executed.txt)
- 静态/单测：[static-checks-realtime.txt](static-checks-realtime.txt)、[unit-realtime.txt](unit-realtime.txt)、[build-realtime.txt](build-realtime.txt)、[fmt-clippy-realtime.txt](fmt-clippy-realtime.txt)
- G2 新夹具：[realtime-sync-v3.txt](realtime-sync-v3.txt)、[realtime-sync-v3-size.txt](realtime-sync-v3-size.txt)、[realtime-router-g2.txt](realtime-router-g2.txt)、[realtime-router-restart.txt](realtime-router-restart.txt)、[realtime-router-fail-closed.txt](realtime-router-fail-closed.txt)
- 可复用最坏页种子：[g2-sync-worst-page-seed.txt](g2-sync-worst-page-seed.txt)
- 回归与故障：[realtime-smoke.txt](realtime-smoke.txt)、[realtime-membership.txt](realtime-membership.txt)、[realtime-security.txt](realtime-security.txt)、[realtime-budget.txt](realtime-budget.txt)、[realtime-ticket-expiry.txt](realtime-ticket-expiry.txt)、[realtime-lease-probe.txt](realtime-lease-probe.txt)、[realtime-limits.txt](realtime-limits.txt)、[realtime-core-loss.txt](realtime-core-loss.txt)、[realtime-dependencies.txt](realtime-dependencies.txt)、[realtime-redis-outage.txt](realtime-redis-outage.txt)、[sync-smoke.txt](sync-smoke.txt)、[sync-pagination.txt](sync-pagination.txt)、[sync-reset-trim.txt](sync-reset-trim.txt)、[sync-epoch-filter.txt](sync-epoch-filter.txt)、[sync-low-id-late.txt](sync-low-id-late.txt)、[sync-ack-recall.txt](sync-ack-recall.txt)、[sync-recall-realtime.txt](sync-recall-realtime.txt)、[sync-budget.txt](sync-budget.txt)、[sync-calibration.txt](sync-calibration.txt)、[sync-dependencies.txt](sync-dependencies.txt)、[realtime-negative-baseline.txt](realtime-negative-baseline.txt)、[sync-negative-baseline.txt](sync-negative-baseline.txt)
- 独立状态/Stream/DLQ：[db-state.txt](db-state.txt)、[stream-collaboration-before.txt](stream-collaboration-before.txt)、[dlq-before.txt](dlq-before.txt)、[dlq-after-poison.txt](dlq-after-poison.txt)
- 完整性与秘密扫描：[file-manifest.sha256](file-manifest.sha256)、[secret-scan.txt](secret-scan.txt)（26 个本地秘密值扫描命中 0；token 字面量命中 0）

**结论（实现者自测）**：在依赖真实可用（Collaboration v3 已由 impl-collaboration 完成并实测）后，G2 Realtime 侧代码、单测与真实链路/故障回归达到可交付状态；所有本 owner 执行的非负向真实夹具 exit 0，负向基线按预期 exit 1。以上不替代独立验收，亦不授权提交/推送/归档/生产操作。
