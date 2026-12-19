# BIGINT 雪花 ID 基线实施自测报告

日期：2026-12-16；变更：[bigint-snowflake-ids](../../../../../openspec/changes/bigint-snowflake-ids/proposal.md)；状态：**实现者自测摘要；独立复核已执行，结论 blocked（见第 10 节），不是 S7 结论**。

## 1. 范围与结论

已按用户“所有 ID 用 BIGINT 雪花算法生成、不要 UUID；执行；使用成熟库”的指示实施预发布 ID 基线切换：采用下载量/维护更成熟、内置多线程安全与时钟回拨处理的 `sonyflake = 0.5.1`（关闭 `pnet`、显式 machine ID），将目标 Identity/Collaboration/Realtime/Outbox/Web 的 UUID 业务 ID 改为十进制字符串传输的 BIGINT Snowflake ID，并完成协议、token、同步、事件、Web 校验与开发数据重建。

本报告记录已执行的真实自测和**未完成/blocked** 项。未参与实现的独立复核已执行并给出 blocked（见第 10 节）；S7、Electron S1/S2/S6 全回归和性能窗口不在本报告结论内。

## 2. 环境

- 工作区：`C:\Project\开发项目\devSphere`，分支 `refactor`；未提交、未推送、未归档。
- WSL Ubuntu-22.04，Docker 29.8.1；Rust 固定镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`。
- Node v24.24.0 / pnpm 10.10.0（Windows）。
- 项目自有网络 `syncwave-s1-20261215_default`；只操作 `syncwave-s1-*` 容器、卷与数据库；遗留 Java/Vue、其他项目未动。
- 迁移/运行时角色：`syncwave_{identity,collaboration}_{runtime,migrator}`；PG admin 仅用于已授权的空库重建/验证。

## 3. 变更实施要点

- 平台新增 `syncwave_platform::id::{SnowflakeId, IdGenerator, IdNamespace, IdError, parse_instance_id, random_correlation_id}`：
  - Sonyflake 39 位 10ms 时间 + 8 位序列 + 16 位 machine ID；
  - 3 位服务命名空间 + 13 位实例号（`SYNCWAVE_SNOWFLAKE_INSTANCE_ID`，0–8191）；
  - SQLx 透明 `BIGINT`、严格十进制字符串 JSON、拒绝 UUID/0/前导零/溢出；`Display/FromStr/Ord/Hash`；
  - 生成器由组合根显式持有，不设全局/随机 worker 回退；缺失或非法实例号启动失败；生成器在首次发号前等待到下一 10ms 时间片以覆盖同 worker 重启边界。
- Identity：users/devices/sessions 及内部 DTO/路径改 `SnowflakeId`；token 前缀 `swa2`/`swr2`/`wst2`，session 十进制注入；错误 `request_id` 为 32 位随机 hex（非 UUID）。
- Collaboration：全部 18 个 ID/引用列与 DTO 改 BIGINT/SnowflakeId；`/sync` token v2（prefix `v2`）与雪花游标；Outbox/JetStream envelope `schema_version=2`；`trace_id` 和错误 request_id 改用随机关联值；Outbox Worker 不生成实体 ID。
- Realtime：WS 协议 v2；connection ID、node generation、租约/路由/内部响应改雪花；Gateway 实例号必填，`SYNCWAVE_NODE_GENERATION` 不再由环境提供；节点 `SYNCWAVE_NODE_ID` 保持字符串标签；Router 不生成新 ID。
- Web/Electron：新增严格 `isSnowflakeId` 校验；协议 v2；API 响应校验；`client_msg_id`/本地 connectionId 改用非 UUID 的 CSPRNG 随机值；Electron 路由白名单与 CSP/隔离不变。
- 迁移/数据：两个 `0001` 基线改为 BIGINT；项目自有 Identity/Collaboration 数据库重建；Redis 项目数据卷清空；JetStream stream/consumer 删除并重建；旧 token/旧游标/旧事件/旧 UUID 数据不保留。
- 依赖：移除目标 Rust 工作区的 `uuid` 直接依赖和 SQLx `uuid` 特性；`cargo tree --workspace -i uuid --locked` 显示无该包。

## 4. 干净基线重建（按用户授权的无备份/不兼容操作）

1. 记录旧 UUID 基线：Identity 7 个 `uuid` 列、Collaboration 18 个 `uuid` 列；见 [pre-reset-uuid-baseline.txt](pre-reset-uuid-baseline.txt)。
2. 停止本项目 6 个 app 容器；以项目自有 PostgreSQL admin 角色对 `syncwave_identity`、`syncwave_collaboration` 执行 `DROP DATABASE ... WITH (FORCE)`、重建、恢复 runtime/migrator 最小授权；验证 public schema table count=0、授权正确。
3. 执行显式迁移：
   - `identity-migrate` / `collaboration-migrate` exit 0；
   - 新库 `_sqlx_migrations` 均 version 1 success，UUID 列 0，`bigint` 列 10/34（含原有非 ID 计数器）；见 [post-reset-schema.txt](post-reset-schema.txt)。
4. Redis：临时停下项目 Redis 容器，在**已核对归属的项目自有卷** `syncwave-s1-20261215_redis_data` 上以无 ACL 临时 Redis 清理（原 ACL 用户无 SCAN/FLUSHALL 权限）；`DBSIZE` 前后均为 0，`FLUSHALL`/`SAVE` 成功；移除临时容器并恢复原 Redis 容器。
5. NATS：以 setup 凭据真实删除 `SYNCWAVE_COLLABORATION_EVENTS`、`SYNCWAVE_REALTIME_DLQ`，再用 setup example 重建空 stream、Router durable 与 DLQ consumer，exit 0。
6. 用新二进制重建本项目 6 个 app 容器（名称/端口/项目网络/目标卷保持）：
   - identity/collaboration/gateway-A 实例号 0；gateway-B 实例号 1（node `local-gateway-b`）；
   - 6 个容器均 Up；Identity/Collaboration/Gateway A/B `/health/ready` 均 200 且 `status=ok`；request_id 均为 32 位 hex；Router/Outbox 日志显示 `router_started`/`outbox_started`。
   - 缺实例号/越界实例号的真实 `identity-server` 启动分别 exit 1，输出 `config_missing_snowflake_instance_id` / `config_invalid_snowflake_instance_id`，未进入监听。

## 5. 构建、静态与单元验证

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo build --workspace --locked` | exit 0 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | exit 0 |
| `cargo test --workspace --locked`（默认 Docker 网络） | exit 0；55 项通过（platform lib 5 + http_contract 3 + rules 6、Identity 11、Collaboration 10、Realtime 20）；包含同 worker 重启跨时间片与并发唯一性测试 |
| `cargo test -p syncwave-platform --features integration --test real_dependencies --locked -- --test-threads=1` | 5 passed / 0 failed（真实 PG/Redis/NATS/JetStream） |
| Rust 目标源码扫描 | 无 `uuid` Cargo 依赖；无 `use uuid`/`Uuid::new_v4`/`Uuid::now_v7`/`Uuid::parse_str` 活跃路径；无旧 token/协议生成路径（负向测试中的字面 UUID/旧前缀除外）；见 [static-id-scan.txt](static-id-scan.txt) |
| Web：`pnpm typecheck`、`pnpm lint`、`pnpm test`、`pnpm build` | 全部 exit 0；55 个 Node 测试通过；renderer/Electron main 构建成功 |

**环境注记：** 在 `--network host` 下执行的既有 `syncwave_platform` `http_contract` 测试因当前 WSL 宿主将 `127.0.0.1:1` 表现为超时而不是连接拒绝，`live_never_probes...` 期望 `unavailable` 得到 `timeout` 而失败；同一代码在默认 Docker 网络下 3/3 通过。其余真实依赖集成在项目网络执行。这是当前宿主网络行为，不是 ID 分支行为；未修改测试或放宽断言以隐藏它。

## 6. 真实 PostgreSQL/Redis/NATS/Realtime 集成与预算

真实集成测试均在项目网络运行，使用真实 PG/Redis/NATS 与真实已迁移数据库：

| 命令/套件 | 结果 |
| --- | --- |
| Identity `schema_contract`（真实 PG BIGINT 约束/角色） | 1 passed |
| Identity `migration_contract`（真实 migrator 重复迁移） | 1 passed |
| Identity `auth_integration`（真实 PG/Redis；含新 token/ticket/UUID 路径拒绝） | 7 passed |
| Collaboration `schema_contract` | 1 passed |
| Collaboration `migration_contract` | 1 passed |
| Collaboration `room_message_integration`（真实 PG/Identity/NATS） | 6 passed |
| Collaboration `identity_failure_integration` | 1 passed |
| `tests/fixture/realtime_smoke.mjs`（双 Gateway + Router + Outbox，真实收发/幂等/冲突） | exit 0；所有 ID 为十进制字符串；例如 connection `650774831863717888`（namespace 3/instance 0）与 B 实例 `...889`（namespace 3/instance 1），均 > 2^53 |
| `realtime_membership.mjs` | exit 0 |
| `realtime_security.mjs` | exit 0；legacy `wst1` 401、坏版本/旧版本关闭 1008、重放 401、会话撤销 4401 |
| `sync_smoke.mjs` | exit 0；sync token/游标、history/after_change、跨设备/跨用户拒绝 |
| `sync_ack_recall.mjs` | exit 0；同 key ACK/冲突/移除重入/撤回幂等 |
| `realtime_budget.mjs` | exit 0；1/5/10 档各 100 次真实 ticket/send/read，无错误 |
| `collaboration_budget.mjs` | exit 0；公开/内部接口 ≥20 次，1/5/10 档各 100 次同 key/连续序号/成员操作，无错误 |
| `auth_budget.mjs` | exit 0；密码操作/refresh/WS ticket 1/5/10 档各 100 次，均符合预期 |
| `sync_budget.mjs` | exit 0；680 个真实请求，0 errors；1/5/10 档 sync/after_change 与 recall |

示例可追踪性：Identity 真实用户 `650774820455194624` 的低 16 位 = 8192（namespace 1/instance 0）；room `650774831830155264` 与 message `650774831914041344` 低 16 位 = 16384（namespace 2/instance 0）。这些值均大于 `2^53`，在真实 HTTP/WS 流程中以字符串往返。

## 7. 失败/负向基线

- `syncwave-rust/tests/fixture/realtime_negative_baseline.test.mjs`：故意期待旧缺陷（重放旧 ticket、旧 WS 版本被接受），实际 2/2 失败（重放 401、旧版本关闭 1008），符合“缺陷不可再出现”的预期。
- `syncwave-web/tests/fixtures/auth-negative-baseline.test.mjs`：故意期待旧缺陷（缺失服务凭据、二次消费 ticket、refresh 重用、泄露密码），实际 4/4 失败，exit 1。
- 真实启动缺/越界实例号：exit 1，安全错误码；见第 4 节。

**未执行的 ID 专项负向检查：** 没有单独的时钟回拨运行注入、`ClockMoveBackwards` 测试，也没有在已销毁的旧 UUID 数据库上再制造一次旧迁移校验失败日志。旧数据库按用户“不备份、不保留”指令已删除，无法再原地测试；旧 schema 快照保存在第 4 节证据中。

## 8. Electron/Web 与未完成项

- `pnpm test:e2e`（真实 Electron）exit 1：两个测试都在 Playwright `Electron.launch` 阶段失败，错误 `Process failed to launch!`；未进入断言。这是当前执行环境阻塞，未用 mock 替代。
- 因此 `test:e2e:chat`、auth/聊天 E2E、S1/S2/S6 在 Electron 中的真实回归、待发/重连/账号切换 UI 和真实 >2^53 ID 的 DOM 往返未完成。
- 性能采样未达到验收计划的 1000 有效样本/档；已运行各预算的 1/5/10 档 100 次真实调用。
- 未执行完整故障注入矩阵（Outbox/Router/Redis/NATS 重启恢复、租约清理的双节点故障、S4/S7 故障夹具）。
- S7 必须在新的 BIGINT 基线上重新验收；旧 S1–S6 UUID 证据仅作历史，不构成本基线通过依据。
- 未参与实现的独立 Agent 已完成复核，结论为 `blocked`（详见第 10 节）；未提交、推送、归档或做生产部署。

## 9. 结论（自测范围）

**实现与自测：** 核心后端、真实 PG 集成、真实双 Gateway/同步/预算与 Web 构建均得到实际通过结果；旧 UUID 数据/会话/协议已按授权切断；未完成项与 Electron 环境阻塞已如实列出。

**不是最终通过声明。** 独立复核结论为 `blocked`；Electron 回归、旧库拒绝实测、故障矩阵、生成器/接口预算、证据 revision 绑定和 S7 仍需在新基线上继续执行；不得用本报告替代独立验收，也不得把旧 UUID 证据继续当作当前证据。

## 10. 独立复核结果（blocked）

未参与实现的独立 Agent 在 2026-12-16 对当前工作树、真实运行服务与代码进行了独立复核（记录见 [INDEPENDENT-ACCEPTANCE.md](INDEPENDENT-ACCEPTANCE.md)）。其独立探针验证了依赖无 uuid、构建/单测、真实 BIGINT schema、真实 token/WS/Sync v2 行为、双 Gateway namespace/instance 位、旧格式拒绝、Outbox→JetStream→Router→Gateway 真实链路和缺/非法实例号启动失败；在可执行范围内未发现可归因于本变更的编译/格式/断言失败。

独立结论为 **`blocked`**，不是 `passed`：Electron 在当前主机连 `electron.exe --version` 都失败；旧 UUID 库拒绝实测缺失（旧库已按授权销毁）；故障/重启矩阵、生成器 10 万样本与接口 1000 样本预算、原始日志/final revision 绑定和 S7 未完成。独立 Agent 还指出两项低优先级问题：文档曾将第三方 `sonyflake` 库误视为 Sony 官方实现，以及 Web tie-break 用字符串 `localeCompare` 排序。这两项已在复核后修正：design/调研改为“第三方 Rust 实现（Arne Bahlo，codeberg.org/enra/sonyflake-rs）”，Web 改用 `compareSnowflakeIds`（BigInt）并补充测试。blocked 结论不变。

独立探针新增的测试用户/房间/消息保留在测试数据库中（用户 `acc_1797422506952` / `650776310825623552`、房间 `650776532402323456`、消息 `650776532402454528`）；没有清理生产或他人数据。
