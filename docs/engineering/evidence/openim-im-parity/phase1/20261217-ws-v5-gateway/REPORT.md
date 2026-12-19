# openim-im-parity Phase 1：Realtime Gateway v5 握手与连接生命周期（任务 2.2）

日期：2026-12-17（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 2.2。状态：**任务 2.2 完成**（真实 Gateway 握手、v4 拒绝、票据兼容和连接生命周期已验证）；完整 v5 业务帧/元数据和客户端接入仍属任务 2.3 及后续任务。

## 1. 本轮实现

- [Gateway 握手入口](../../../../../../syncwave-rust/services/realtime/src/gateway.rs) 使用 `protocol::negotiate_subprotocol`；该入口现在委托给 [protocol_v5](../../../../../../syncwave-rust/services/realtime/src/protocol_v5.rs) 的精确 v5 子协议门禁。`syncwave.ws.v5` 之外的全部 offer（包括 v4/v3、缺失、列表、重复、大小写/空白变体、参数化值和未知值）在实际 ticket 解析/消费、Identity 验票和 Redis lease 写入之前返回 HTTP 400 `unsupported_protocol`。v4 不再能建立连接。
- [帧协议模块](../../../../../../syncwave-rust/services/realtime/src/protocol.rs) 的 `PROTOCOL_VERSION` 现为 `5`（从 `protocol_v5` 导入），握手常量子协议为 `syncwave.ws.v5`；现有 `ping`/`message.send`/`message.read` 解析器与 `connection.ready`/`pong`/`error`/`message.accepted`/`read.updated` 及消息事件构建器输出协议版本 5。版本不为 5 的客户端帧在 v5 连接上返回协议错误并关闭 1008。v4 节点投递帧被 `protocol_version_mismatch` 拒绝。
- [Push 帧构建](../../../../../../syncwave-rust/services/realtime/src/push.rs) 和 [Router 帧构建](../../../../../../syncwave-rust/services/realtime/src/router.rs) 的传输版本也切换为 5，避免内部节点继续产生 v4 帧。**这是传输版本切换**；扩展 metadata、ephemeral、流式、presence、帧大小/字段限制的完整契约语义仍由任务 2.3 实现。
- 连接票据格式和流程保持不变：仍由 Identity 签发 `wst2.` 票据，Real Gateway 用同一真实票据完成 v5 建连；失败握手不消费票据，成功握手后重放票据返回 401。票内不携带 v5 兼容标记，因为票据本身不在协议升级点携带客户端协议版本。
- 新增 [真实协议夹具](../../../../../../syncwave-rust/tests/fixture/realtime_ws_v5.mjs)：使用真实 Identity 注册/登录/票据、真实 Gateway 和真实 Redis lease，覆盖 v5 门禁、票据存活/消费、101 回显、ready/pong version 5、心跳 lease 续期、关闭清理和 v4 帧关闭 1008。

## 2. 真实 Gateway 环境与执行

被测 Gateway 从当前工作树构建，作为独立临时容器运行；**未替换或重启现有 v4 生产型 Gateway 容器**。测试后已删除临时容器。

- 容器名：`syncwave-v5-gateway-protocol-test`
- 网络：`syncwave-s1-20261215_default`（真实 Identity/Collaboration/Redis/NATS 服务配置）
- 端口：`127.0.0.1:17018` → 容器 `17003`
- 节点/实例：`SYNCWAVE_NODE_ID=gateway-v5-protocol-test`、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID=2`
- 短窗口测试覆盖：`SYNCWAVE_WS_LEASE_MS=3000`、`SYNCWAVE_WS_HEARTBEAT_MS=500`、`SYNCWAVE_WS_SESSION_CHECK_MS=1000`、`SYNCWAVE_WS_IDLE_TIMEOUT_MS=10000`；其余运行配置来自 `realtime.local.env`（值未记录）。
- `GET /health/ready` 返回 HTTP 200、`status=ok`、`service=realtime`；环境记录见 [gateway-environment.log](logs/gateway-environment.log)。
- 夹具运行前通过本机真实 Identity 注册随机测试用户并签发 `wst2` 票据；Redis lease 由夹具直接读取观察，`REDIS_REALTIME_PASSWORD` 从本地环境加载，未写入证据或日志。完整环境、命令和结果见 [realtime-websocket-v5-fixture.log](logs/realtime-websocket-v5-fixture.log)。

复现的启动命令形状（秘密只来自被忽略的本地 env 文件）：

```bash
docker run -d --name syncwave-v5-gateway-protocol-test --init \
  --network syncwave-s1-20261215_default \
  -p 127.0.0.1:17018:17003 \
  --env-file realtime.local.env \
  -e SYNCWAVE_NODE_ID=gateway-v5-protocol-test \
  -e SYNCWAVE_SNOWFLAKE_INSTANCE_ID=2 \
  -e SYNCWAVE_WS_LEASE_MS=3000 \
  -e SYNCWAVE_WS_HEARTBEAT_MS=500 \
  -e SYNCWAVE_WS_SESSION_CHECK_MS=1000 \
  -e SYNCWAVE_WS_IDLE_TIMEOUT_MS=10000 \
  --mount type=volume,source=syncwave-s1-target,target=/target \
  rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57 \
  /target/debug/realtime-gateway
node syncwave-rust/tests/fixture/realtime_ws_v5.mjs
```

（Node 运行时需设置 `SYNCWAVE_REALTIME_GATEWAY_V5_PORT=17018`、`SYNCWAVE_REALTIME_GATEWAY_V5_NODE_ID=gateway-v5-protocol-test`、`SYNCWAVE_REALTIME_TEST_LEASE_SECONDS=3`，以及从本地 `realtime.local.env` 加载的 Redis 观察凭据；证据中不记录这些值。）

### 夹具结果摘要

- 9 种子协议门禁用例（缺失、v4、v3、列表、重复 header、错误大小写、空白变体、参数化、未知 v6）全部 HTTP 400 `unsupported_protocol`，且 Redis user/node lease 索引在每种拒绝后都不变。
- 错误票据 + v4 子协议仍由协议门禁返回 400；合法 v5 子协议 + 缺失票据返回 401，说明门禁优先于票据解析。
- 门禁拒绝没有消费票据：同一票据随后通过 v5 WebSocket 升级，`ws.protocol == syncwave.ws.v5`、`connection.ready.version == 5`；握手后票据重放返回 401。
- 应用层 `ping`/`pong` 两次均为 version 5；真实 Redis 连接 lease 的初始 TTL 为 3 秒，等待 3.75 秒（超过原 TTL）后仍为 3 秒，证明 Gateway 心跳续期有效。
- 客户端关闭（1000）后连接 lease 在 user/node 索引中均被移除；对 v5 连接发送 version 4 帧会以关闭码 1008 结束，随后 lease 同样被清理。
- 夹具退出码 0；完整 JSON 见 [realtime-websocket-v5-fixture.log](logs/realtime-websocket-v5-fixture.log)。

补充：Node 的 HTTP 客户端会去除协议头值首尾的 HTTP optional whitespace，因此真实夹具使用内部空白变体；首尾空白由 Rust 的 `HeaderValue` 子协议单元测试覆盖。

## 3. 自动化检查结果

| 检查 | 结果 | 原始日志 |
|---|---|---|
| `cargo test -p syncwave-realtime --locked` | lib 测试 68/68 通过，0 失败；bin/doc 各 0 测试；退出码 0 | [cargo-test-realtime.log](logs/cargo-test-realtime.log) |
| `cargo clippy -p syncwave-realtime --all-targets --locked -- -D warnings` | 通过，无 warning；退出码 0 | [cargo-clippy-realtime.log](logs/cargo-clippy-realtime.log) |
| `cargo build -p syncwave-realtime --bin realtime-gateway --locked` | 通过；退出码 0 | [cargo-build-gateway.log](logs/cargo-build-gateway.log) |
| `rustfmt --edition 2021 --check`（本次修改的 realtime 源文件） | 通过；退出码 0 | [rustfmt-changed-files.log](logs/rustfmt-changed-files.log) |
| 真实 Gateway v5 夹具 | 退出码 0；上述全部场景通过 | [realtime-websocket-v5-fixture.log](logs/realtime-websocket-v5-fixture.log) |
| 临时 Gateway `/health/ready` | HTTP 200，`status=ok`，`service=realtime` | [gateway-environment.log](logs/gateway-environment.log) |
| `cargo fmt --all -- --check`（全 workspace） | 退出码 1：57 个差异位置，**均不在本次修改文件**；属于工作树中既有的消息主链/协作等未格式化文件，本次未修改它们 | [cargo-fmt-workspace-check.log](logs/cargo-fmt-workspace-check.log) |

## 4. 范围边界与未完成项

- **完整 v5 帧语义未完成**：扩展消息 metadata（客户端 metadata、服务端 sender_platform/options/@/extension/offline push 等）、`message.ephemeral`/Typing、流式帧、presence 订阅/更新/后台状态和 512 KiB/64 KiB 大小规则等仍由任务 2.3 实现。当前现有消息帧只做了 version 5 传输切换，`message.created` 仍使用任务 2.3 前的数据形状；不得把本报告当作完整 v5 帧契约通过声明。
- `/v1/sync` 仍为 v4；v5 token、组合游标、reset 和权威集合片段属于任务 2.4/2.5。
- Web/Electron 客户端仍为 v4，旧 v2/v3/v4 Node 夹具未更新且未在本任务运行；任务 2.6/2.7 负责客户端/测试迁移。因此当前没有 v5 端到端客户端链路。
- 现有运行中的 Gateway A/B 仍是旧 v4 二进制；本次只在独立临时 v5 Gateway 上验证，未切换线上容器或进行协调窗口部署。临时容器现已删除。
- 未运行双 Gateway 消息发送/回放、真实 Collaboration 消息链路、故障/性能或 Electron/E2E 验证；这些属于任务 2.3/2.8 及后续验收。
- 未修改数据库 schema、迁移、MinIO 数据或其他服务；本轮仅注册了真实随机测试用户并观察真实 lease。未提交、未推送、未归档、未部署生产。

## 5. 校验与进度

- `openspec validate openim-im-parity --strict` 通过（`Change 'openim-im-parity' is valid`，退出码 0）；任务进度 9/126（剩余 117，state=ready），任务 2.2 已勾选。见 [openspec-validate.log](logs/openspec-validate.log)。
- 涵盖 program/acceptance/契约/证据索引与本轮报告的 10 个文档，Markdown 相对链接全部存在（最终数量见日志）。见 [links-check.log](logs/links-check.log)。
- 本轮工作树代码、文档、夹具、命令日志和报告哈希见 [artifact-sha256.txt](logs/artifact-sha256.txt)。

## 6. 结论

任务 2.2 已完成：真实 Gateway 的 v5 子协议建立和 v4 明确拒绝已实现并验证，票据兼容、建连 ready、应用 ping/pong、Redis lease 心跳续期、正常关闭/协议错误关闭清理均通过真实依赖测试，Rust 单元测试、clippy 和变更文件格式检查通过。下一项是任务 2.3（消息/扩展 metadata、ephemeral、流式、presence 帧接入 v5 Gateway 与发送路径）；最终完整 v5 客户端链路和独立验收仍待后续任务。
