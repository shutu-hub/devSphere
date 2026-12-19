# openim-im-parity Phase 3：真实 v5 消息主链 E2E 与性能基线（任务 3.9）

日期：2026-12-18（Asia/Shanghai；原始日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 3.9。状态：**任务 3.9 的真实 E2E 与 1/5/10 性能基线自测完成**。本报告不构成完整 v5 客户端、live 切换、生产容量或最终独立验收声明；旧消息链验收中“64 KiB 内容 + JSON 转义 vs 256 KiB NATS 流上限”的极端边界实测后保持 **blocked**。

## 1. 本轮变更

- 新增 [message_pipeline_v5_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_pipeline_v5_e2e.rs)，并在 [Cargo.toml](../../../../../../syncwave-rust/services/collaboration/Cargo.toml) 注册 `integration` 测试目标；`tokio-tungstenite` 作为既有 workspace 依赖加入该包的 dev-dependencies。`Cargo.lock` 在 `--locked` 下解析通过。
- 测试不使用 mock、内存替身或固定成功结果：进程内启动真实 `realtime-push`、启动两个真实 `realtime-gateway` 子进程，并分别启动真实 `collaboration-server`、`collaboration-msgtransfer`、`collaboration-msgpersist` 子进程；依赖 live PostgreSQL、Redis、NATS JetStream、Identity 与 Files。测试进程只做 HTTP/WS 客户端、真实 Redis/NATS/PG 断言和生命周期控制。
- 测试专用消息分片为 16..32（总 shard 32），避开 live 应用 worker 的 0..16 分片；测试 server 使用独立雪花实例，两个 Gateway 使用独立 node ID 与雪花实例。测试只创建/清理自己分片的 durable consumers 和 owner keys，未重启 live 服务、未修改 live NATS 流配置。运行前用真实 prebuilt 二进制校验；协作包二进制通过 `CARGO_BIN_EXE_*`、Realtime 二进制通过当前 target 解析。
- 使用 `SYNCWAVE_E2E_SAMPLES`（默认 1000）控制每阶段样本数，使用 `SYNCWAVE_E2E_REPORT_PATH` 写出基线 JSON。最终运行使用 1000 样本/阶段。
- 功能覆盖：真实 HTTP `POST /v1/rooms/{id}/messages` 接受 → Redis 序号 → JetStream → `collaboration-msgtransfer` / `collaboration-msgpersist` / `realtime-push` → PostgreSQL → 两个真实 v5 Gateway → 真实 WS `message.created` / `message.ephemeral`；覆盖 `text/plain` 的 4 个 normal-group 客户端 flag 组合、`custom`（含 metadata 字段与 ephemeral）、`image`、`file`、`sticker`、幂等持久/临时重试、同键内容与选项冲突、HTTP 接受响应丢失后的重试、非法选项/伪造 server metadata 拒绝、`@` 位置与离线推送 metadata 等。
- 性能覆盖：`persistent_text` 与 `ephemeral_custom` 两个 workload × `1/5/10` 并发档，每阶段 1000 个有效样本；真实接收者 WS 到达时间与后台 PostgreSQL 持久化观察者分别计算 P50/P95/P99 和接受吞吐。
- 64 KiB 边界：真实发送 64 KiB 可打印内容 + 最大字段长度 metadata；另以实际 Rust 消息/帧结构序列化测算 1000 mention 的极端最大事件/客户端帧，并对 64 KiB U+0001 内容的真实 HTTP 请求记录 503 行为。
- 未改业务生产逻辑、未新增数据库迁移、未改 live 服务或 live NATS；没有提交、推送、归档或生产部署。测试创建的 Identity 用户、群房、文件引用和消息属于真实测试数据，保留在业务库中。

## 2. 环境与拓扑

- 运行环境：WSL Ubuntu-22.04 内 Docker；固定镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；Docker 网络 `syncwave-s1-20261215_default`。测试通过 `syncwave-s1-cargo-cache`、`syncwave-s1-rustup`、`syncwave-s1-target` 卷编译运行；未重启 live 容器。本地 env 文件通过环境或测试内文件解析加载，未写入日志；日志中未发现 `Bearer`、票据、JWT、密码或 DSN。
- 拓扑见 [baseline JSON](logs/v5e2e-baseline.json)：本次 run `4c31dfd24e8292653ee896b2fd8e6590`，10 个真实群聊测试房间映射到测试分片 `[17,18,19,20,21,23,25,26,29,30]`；两个 Gateway 节点为 `v5e2e-gw-a-4c31dfd2`、`v5e2e-gw-b-4c31dfd2`。
- 测试前置：真实 Identity 注册 sender/receiver、每个做两次会话登录（platform=`test`），建立好友关系，由测试 server 创建群房。WS 使用真实 `wst2.` 票据与 `Sec-WebSocket-Protocol: syncwave.ws.v5` 握手；测试进程收到 `connection.ready`（version=5）后才开始发送。服务子进程与测试进程在同一容器网络命名空间内，通过 loopback 访问测试 server/Gateway。
- 测试 server 使用 32 shards；live `collaboration-msgtransfer`/`msgpersist`/`realtime-push` 使用 0..16 分片，因此测试流上的消息没有进入 live worker。测试结束时断言测试 owner keys 和 durable consumers 已删除；随后清理测试分片 subject。
- 最终运行的测试二进制、服务日志和原始报告： [E2E 原始日志](logs/v5e2e-baseline.log)、[基线 JSON](logs/v5e2e-baseline.json)。原始日志头包含命令、HEAD、镜像、env 文件名和样本数。

## 3. 端到端功能结果

- 每一个成功 HTTP 接受响应只包含 `message_id`/`room_id`/`client_msg_id`/`created_at`，不含 `room_seq`。`message.created` 的 data 为精确 11 字段集合，`message.ephemeral` 为精确 9 字段集合（无 `room_seq`/`message_version`/`change_cursor`）；metadata 精确 8 字段，`options` 精确 11 个布尔键。发送者平台、mention 列表、`at_all`、`attached_info`、`ex`、`offline_push_info`、`client_format_version` 在帧与 PostgreSQL 行中一致。
- 4 个 normal-group 组合（`is_online_only` × `not_offline_push` 的 0/1 组合）的期望 Options 来自 [冻结矩阵 fixture](../../../../../../syncwave-rust/tests/fixture/message_options_matrix.json)；持久组合写入 `messages`/`message_search_tasks`/`room_events`，online-only 组合只有 `message.ephemeral`，不增加消息行、搜索任务、房间序号或 Redis 序号。
- 真实内容类型：`text/plain`、`custom`（含最大允许的可打印 metadata 字段、mention、offline push 信息与 `client_format_version=2`）、`image`、`file`、`sticker`（真实 Files 上传；sticker 先建立真实收藏）。图片/文件/Sticker 均验证了持久化行与双方 v5 帧。
- 幂等/冲突：持久消息同键同体重试返回同一 `message_id`/`created_at`，消息/事件/搜索任务各 1，不增加序号；临时消息重试仍无持久化且只产生一条接收者 ephemeral 帧。同键改内容或改影响语义的 `not_offline_push` 均返回 `409 message_conflict`，不产生新行或帧。
- HTTP ACK 丢失：测试用本地一次性 TCP 代理丢弃接受响应，代理上游观察到真实 HTTP 200，客户端看到空响应/EOF；以同键重试后仍为同一消息、同一序号、一条 PG 行与每条连接一条 `message.created`。本场景模拟的是 HTTP 接受响应丢失；内部 JetStream ack 丢失/重投由任务 [3.4](../20261218-dispatch/REPORT.md) 与 [3.6](../20261218-msgpersist/REPORT.md) 的真实测试覆盖，未在本轮重复注入。
- 负向：`stream` + `is_online_only` 返回 `400 invalid_option`；客户端 metadata 中伪造服务端 `options` 返回 `400 invalid_request`；两者均不增加房间序号或消息行。
- 报告中的功能计数 4（text 选项组合）、9（持久核心消息）、4（临时核心消息）不包含每房预热消息和后续边界探测消息；最终 JSON [functional 段](logs/v5e2e-baseline.json) 是权威原始值。预热阶段每房间 1 条持久 + 1 条临时消息，走同一真实链路并在 phases 前验证。
- 覆盖限制：当前内容注册表只接受 `text/plain`、`image`、`file`、`sticker`、`custom`；`typing`/`stream` 合法发送、私聊/通知策略、完整 24+8 组合与真实 v5 客户端 `message.send` 仍属任务 8.17/2.3/2.8，不能把本轮 HTTP 入口矩阵当作完整 v5 客户端通过。

## 4. 性能基线

单位均为毫秒（ms），每阶段 `samples=1000`、`accepted=1000`、`failures=0`。`push` 以接收者 WS 帧首次到达时间减 server `created_at` 计算；`persist` 由后台观察者每约 10 ms 查询 PG 得到检测时间并减 `created_at`；`accept` 为 HTTP 响应体读完时间。所有延迟定义、各阶段完整 min/max/elapsed/吞吐见 [baseline JSON](logs/v5e2e-baseline.json)。

| workload | 并发 | accept P50/P95/P99 | push P50/P95/P99 | persist P50/P95/P99 | accept 吞吐（样本/秒） |
|---|---:|---:|---:|---:|---:|
| persistent_text | 1 | 4.515 / 5.113 / 5.460 | 21.224 / 45.303 / 49.208 | 7.577 / 8.831 / 17.989 | 212.724 |
| persistent_text | 5 | 8.324 / 11.290 / 19.773 | 29.620 / 52.244 / 57.922 | 13.390 / 26.167 / 38.873 | 564.046 |
| persistent_text | 10 | 13.676 / 21.066 / 28.489 | 43.645 / 74.142 / 84.997 | 43.097 / 78.176 / 92.586 | 691.150 |
| ephemeral_custom | 1 | 3.754 / 4.420 / 4.741 | 5.392 / 41.345 / 46.126 | — | 256.125 |
| ephemeral_custom | 5 | 5.689 / 7.024 / 7.668 | 27.966 / 49.967 / 53.375 | — | 851.421 |
| ephemeral_custom | 10 | 8.452 / 11.523 / 13.230 | 30.994 / 54.663 / 61.306 | — | 1121.650 |

- 在本报告的单机测试拓扑与测量口径下，6 个阶段的接受 P99 最大 28.489 ms、在线接收 P99 最大 84.997 ms、持久化 P99 最大 92.586 ms，均低于旧验收计划 A 类硬预算（接受 <100 ms，在线接收 ≤500 ms，持久化 ≤2 s）；但这是实现者自测基线，不是最终独立验收，也不是生产容量/SLO 声明。
- 未采集 CPU、RSS、PG 连接/锁、Redis/JetStream pending、DLQ、slow client 或长时间持续混合负载；A/B/S 类最终性能、SQL EXPLAIN 与独立验收仍按旧验收计划/任务 12.10 重跑。

### 4.1 64 KiB 内容与 metadata 边界（旧设计风险复核）

旧 [design](../../../../../../openspec/changes/im-openim-message-pipeline/design.md) 与 [旧验收计划](../../../../../../docs/engineering/openim-message-pipeline-acceptance-plan.md) 要求任务 3.9 复核 `64 KiB 内容 + server metadata` 经 JSON 编码后与 256 KiB NATS `max_message_size` 的关系，不满足时按实际边界报告或 blocked。本轮结果如下（原始数值见 baseline JSON 的 `boundary` 段）：

- **真实 64 KiB 可打印内容**（65,536 个 `a`）加最大允许长度字段（`attached_info`/`ex` 各 4096 字节、offline push title 256/desc 2048/ex 4096/sound 128、1 个真实 room-member mention、client format version 2）：HTTP 请求体 80,572 字节，接收者 v5 `message.created` 帧 81,159 字节；经 HTTP 接受、Redis 序号、JetStream、PG（`messages.content` 精确 65,536 字节）和 v5 WS 全链通过，未截断。
- **真实 64 KiB 控制字符内容**（65,536 个 U+0001，JSON 字面量含引号 393,218 字节）加同样最大可打印 metadata 字段（1 个 mention）：请求体 408,256 字节；服务端返回 **HTTP 503 `message_queue_unavailable`**，未分配房间序号、未产生消息行（`no_room_seq_or_message_side_effect=true`），不是伪成功或静默截断。
- **实际 Rust 结构序列化上限**（1000 个 mention、字段长度取上限、64 KiB 内容）：可打印内容/可打印 metadata 的 internal event 为 91,377 字节、client frame 为 91,096 字节，均在 256 KiB/512 KiB 内；最坏 U+0001 内容和控制字符 metadata 的 internal event 为 **492,657 字节**、client frame 为 **492,376 字节**，client frame 未超过 512 KiB，但 internal event 超过当前 256 KiB NATS 流上限。1000 mention 的 envelope 只做结构序列化测量；真实请求因测试房间只有 2 个成员而使用 1 个 mention。

**结论：该 64 KiB/JSON 转义极端边界为 blocked。** 当前 64 KiB 内容契约与 256 KiB 消息流 `max_message_size` 无法同时覆盖最坏 JSON 转义组合。修复需要单独决策和运行态变更（例如调整 `nats_p1_setup`/部署的 stream `max_message_size`，或引入更严格的编码后事件大小校验并调整规格/客户端约束）；本轮未修改 live NATS/streams，也未用降低断言的方式绕过。服务端对真实越界请求显式返回错误且没有产生持久化副作用；该风险仍应由旧消息链验收计划和后续基础设施/规格任务跟踪。

## 5. 验证命令与结果

环境：固定 Rust 镜像；真实项目网络；所有命令退出码与完整输出见 `logs/`。

| 检查 | 结果 | 原始日志 |
|---|---|---|
| `cargo test -p syncwave-collaboration --features integration --test message_pipeline_v5_e2e --locked -- --ignored --test-threads=1 --nocapture` | **1/1** 通过，退出码 0，31.30s；1000 样本/阶段 | [v5e2e-baseline.log](logs/v5e2e-baseline.log)、[v5e2e-baseline.json](logs/v5e2e-baseline.json) |
| `cargo build --workspace --bins --locked` | 通过，退出码 0 | [cargo-build-workspace-bins.log](logs/cargo-build-workspace-bins.log) |
| `cargo check --workspace --locked` | 通过，退出码 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| `cargo test -p syncwave-collaboration --lib --locked` | **53/53** 通过，退出码 0 | [cargo-test-collaboration-lib.log](logs/cargo-test-collaboration-lib.log) |
| `cargo clippy -p syncwave-collaboration --features integration --test message_pipeline_v5_e2e --locked -- -D warnings -A clippy::too_many_arguments -A clippy::question_mark -A clippy::never_loop -A clippy::needless_borrows_for_generic_args` | 通过，退出码 0；四个 allowance 与任务 3.7/3.8 对既有 lib lint 的处理一致 | [cargo-clippy-v5-e2e-test.log](logs/cargo-clippy-v5-e2e-test.log) |
| `rustfmt --edition 2021 --check services/collaboration/tests/message_pipeline_v5_e2e.rs` | 通过，退出码 0 | [rustfmt-check.log](logs/rustfmt-check.log) |
| `openspec validate openim-im-parity --strict` | 通过，退出码 0 | [openspec-validate-new.log](logs/openspec-validate-new.log) |
| `openspec validate im-openim-message-pipeline --strict` | 通过，退出码 0 | [openspec-validate-old.log](logs/openspec-validate-old.log) |
| `openspec instructions apply --change openim-im-parity --json` | 任务 3.9 已勾选；进度 **18/126**（剩余 108，state=ready） | [openspec-progress.log](logs/openspec-progress.log)、[apply JSON](logs/openspec-instructions-apply.json) |
| Markdown 相对链接检查 | 通过，退出码 0；**568** 条相对链接全部存在，检查 **46** 个 Markdown 文件 | [links-check.log](logs/links-check.log)（脚本：[check-links.js](logs/check-links.js)） |

最终工作树仍是未提交工作树；本轮没有提交、推送、归档或生产部署。测试日志与报告未包含密码、token、DSN 或消息正文值。

## 6. 未完成与限制

- **完整 v5 客户端未完成**：本测试的发送入口是 HTTP 接受，不是 v5 Gateway 的 `message.send`；v5 客户端 metadata/options 发送、`/v1/sync` v5、Web/Electron 集成仍由任务 2.3–2.8/8.17/11.x 完成。
- **矩阵未全量**：只验证当前可接受内容类型的 normal-group 分组；`typing` 合法发送、`stream` 接受、private-chat、通知策略与 24+8 全矩阵仍属任务 8.17/8.2/8.3 及 7.4。
- **64 KiB 极端边界 blocked**：见 4.1；当前只证明可打印内容与最大可打印 metadata 的全链和当前越界行为，不宣称 64 KiB 契约对所有 JSON 转义组合可用。
- **性能为自测 baseline**：单测试主机、2 个真实 WS 用户、10 个测试房间、HTTP 客户端并发 1/5/10；不是 B 类 500 成员群、50 并发 PERF-S、长时间混合负载、跨主机 HA 或最终独立验收。
- **未做故障/资源测量**：本轮没有注入 NATS/Redis/PG 故障、没有采集资源/队列指标、没有 final SLO/容量结论；内部 JetStream ack 丢失与重投证据沿用任务 3.4/3.6 的真实测试。
- **旧集成套件未改**：`room_message_integration.rs`/`files_integration.rs` 等旧同步 ACK/`room_seq` 断言仍未改写，也没有被当作本轮通过证据；按任务 3.8 报告和旧验收计划，须由旧 change 后续任务或专项迁移任务显式改写并保留差异，不能删除测试求绿。
- **测试数据与清理**：真实 Identity 用户、好友关系、群房、Files 对象、消息/搜索任务/房间事件保留；只清除了测试专用 NATS consumers、owner keys 和测试分片残留事件。被拒绝的越界 HTTP 请求可能留下对应测试用户的幂等准备记录（带 TTL），不进入 live 事实。
- **独立验收**：本轮为实现者自测，完整旧消息链验收计划与最终独立验收仍未通过；本报告不能替代任务 12.10。

## 7. 结论

任务 3.9 规定范围内的真实服务栈 E2E 与 1/5/10 性能基线已完成并在本次真实依赖运行中通过：HTTP 接受、Redis 序列、JetStream 分发、PostgreSQL 持久化、v5 WS created/ephemeral、幂等/冲突/ACK 丢失重试、当前消息类型与选项组合均有真实结果，P50/P95/P99 已保存。完整 v5 客户端/同步、全量矩阵、最终性能/故障/资源验收和独立验收仍未完成；64 KiB/JSON 转义超过 256 KiB NATS 流上限的极端边界已实测并按旧设计允许的方式标记 blocked，不能把它冒充为已修复容量。

本轮源码、测试、文档、证据和日志的 SHA-256 清单见 [artifact-sha256.txt](logs/artifact-sha256.txt)。
