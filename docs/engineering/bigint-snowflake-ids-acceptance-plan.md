# BIGINT 雪花 ID 基线验收计划

日期：2026-12-16；适用变更：[bigint-snowflake-ids](../../openspec/changes/bigint-snowflake-ids/proposal.md)；状态：Apply 前冻结草案，执行结果待真实证据。

依据：[验收标准](acceptance-standard.md)、[开发规范](development-standards.md)、[ID 设计](../../openspec/changes/bigint-snowflake-ids/design.md)、[ID 调研](../refactor/snowflake-id-research.md)、[G2 验收计划](g2-contacts-groups-acceptance-plan.md)。

## 1. 范围与结论

验收“目标系统所有业务实体/引用 ID 和服务端生成资源 ID 切换为 BIGINT 雪花 ID”的预发布基线变更，包括生成器、worker 配置、数据库、Identity/Collaboration/Realtime/Outbox、HTTP/WS/同步/token、Electron/React 及“不备份、不兼容、不保留”的清理切换。**不验证** G2 好友/群聊业务功能，不验证遗留 Java/Vue 工程，不要求旧 UUID 数据/会话/协议的兼容。

结论只有 `passed`/`failed`/`blocked`；任何必需项失败或阻塞不能被其他通过项抵消。最终由未参与实现的新独立 Agent 复核和签署。实现者自测、旧 UUID 证据、构建成功都不能替代本计划。

## 2. 前置条件

1. 用户已明确授权不备份、不兼容、不保留，并授权清理**本项目自有开发/测试数据**；执行清理前核对绝对路径、容器、卷、数据库和 Redis/JetStream 命名空间的归属，不清理遗留工程或他人资源。
2. 目标 revision 和工具链（Rust 1.93 固定镜像、Node/pnpm/Electron 版本）可追踪；独立审查者知道哪些文件是 G2 规划、哪些是实际实现。
3. 所有真实依赖可用：PostgreSQL、Redis、NATS/JetStream、Identity、Collaboration、Realtime Gateway/Router、真实 Electron。缺依赖必须是 `blocked`，不能用 mock/SQLite/内存替身求绿。
4. 成熟库 `sonyflake = 0.5.1`（默认 `pnet` 特性关闭）在当前 Rust 1.93 环境验证可编译/测试；其实际 39/8/16 布局、时钟回拨/序列等待与错误行为符合设计。若不可用，停止并评估替代，不回退 UUID。
5. worker 实例号配置和协议/token/event/sync 版本号已冻结；G2 工件仍处于规划状态且写明本变更为前置。

## 3. 证据与预算

每个场景保留：revision/工作区指纹、环境/依赖版本、fixture、命令/完整退出码、关键输出/原始日志、数据库独立查询、资源/失败注入窗口、预算、结论与失效条件。候选目录：`docs/engineering/evidence/bigint-snowflake-ids/<attempt>/`；证据不得包含真实密码、token 或 UUID 旧数据。

最低预算：

- 生成器：并发、边界、错误/回拨/配置失败使用真实代码路径；生成 1/5/10 并发档各至少 100000 个唯一性样本，检查无重复和范围；
- 每个受影响公开接口：至少 20 次正式真实调用（覆盖正常/拒绝/旧格式）；核心身份/房间/消息/同步/实时链路沿用 P1/S7 预算（核心 1/5/10 档各 ≥100 次，性能采样各 ≥1000 有效样本或更严格的已冻结 S7 预算）；
- 真实 PG 集成必须用独立连接核对列类型、行、外键/唯一、事务回滚和旧 schema 拒绝；真实 Redis/NATS/Outbox/Gateway/Router 必须有重启/撤销/旧格式拒绝证据；
- 真实 Electron E2E 必须重新登录并覆盖 S1/S2/S6 回归；测试数据中的合法 ID 必须包含大于 `2^53` 的值并验证端到端字符串一致。

## 4. 验收矩阵

### 4.1 生成器与配置

| 场景 | 期望 |
| --- | --- |
| 位布局/范围 | 生成的 ID 为正 63 位 `i64` 范围，解构/时间部分符合 Sonyflake 39 位 10ms 时间 + 8 位序列 + 16 位 machine ID 的冻结格式；每 10ms/worker 256 个序列约束正确 |
| 并发唯一 | 同进程多线程并发生成无重复；多个服务命名空间、实例号不产生 cross-service worker 重叠 |
| worker 配置 | 缺失、非法、越界的实例号（0–8191）在服务监听前失败；合法配置启动成功；真实多实例（至少双 Gateway）使用不同 worker |
| 时间与错误语义 | 时钟回拨/序列耗尽时按 `sonyflake` 的逻辑时间/等待下一时间片继续保证唯一；库实际错误时失败关闭，依赖写入无部分状态、不回退 UUID/随机数；同一 worker 重启后首个 ID 跨到新时间片 |
| 序列空洞 | 失败事务不回滚序号、不复用 ID；成功提交的 ID 唯一且可追踪 |

### 4.2 数据库与干净切换

| 场景 | 期望 |
| --- | --- |
| 全库列类型 | Identity/Collaboration（及新基线中的未来表）所有 ID/引用列实际为 `bigint`；不存在 UUID 列/默认值/UUID 索引；schema contract 通过 |
| 迁移 | 空库→新基线成功，重复执行无额外副作用；旧 UUID 库因迁移校验/schema 失败，不自动改写；运行时不自动迁移 |
| 真实数据语义 | 新 BIGINT 房间/成员/消息/Outbox/Auth 真实行通过独立查询；序号、epoch、ACL/profile 版本仍按原语义工作 |
| 清理授权与边界 | 清理只发生于核对归属后的本项目开发/测试数据库/Redis 键/stream/consumer；遗留 Java/Vue、其他项目数据和用户文件未变；不使用无范围 `down -v` |
| 旧数据不兼容 | 旧 UUID 数据/会话没有被迁移或继续使用；旧格式输入被拒绝；旧证据标记历史，不复用为新基线证明 |

### 4.3 服务、协议与 token

| 场景 | 期望 |
| --- | --- |
| Identity | 真实注册/登录/刷新轮换/退出/会话撤销/WS ticket；user/device/session ID 为雪花；access/refresh token 新格式内嵌十进制 session；旧 token/ticket 被拒绝；重新登录后可恢复 |
| Collaboration | 真实建房（direct/group）、成员、消息、`client_msg_id` 幂等原 ACK、`room_seq`、已读/撤回；所有路径/JSON/WS 内部 ID 为雪花数字符串；旧 UUID ID 被 400 拒绝 |
| 同步 | `/sync` v2 token 载荷/游标使用雪花 ID；旧 token/游标不被隐式解析，按 reset/invalid 处理；history/after_change/reset/校准结果与原不变量一致 |
| Outbox/JetStream | envelope schema v2、event/aggregate/message 等 ID 十进制字符串；Outbox Worker 真实消费、Router 路由；旧 schema/旧 UUID payload 被拒绝；清理后没有旧事件被消费 |
| Realtime | WS protocol v2；Gateway connection_id/node generation 为雪花；Router/租约/Redis 键使用十进制 ID；成员快照与 ACL 版本 fail-closed；旧协议帧拒绝 |
| 非实体边界 | access/refresh token 字符串、WS ticket、sync token、client_msg_id、request/trace correlation、node label 保持不透明字符串；不再由 UUID 生成；token 内实体引用仍为雪花 |

### 4.4 Electron/React 与回归

| 场景 | 期望 |
| --- | --- |
| 协议与类型 | renderer 校验接受合法正 63 位十进制字符串、拒绝 UUID/前导零/溢出；不把 ID 转 `Number`；协议版本 2；旧帧/UUID 输入进入真实错误路径 |
| ID 精度 | 使用大于 `2^53` 的真实雪花 ID 完成登录/查询/WS/同步/DOM 往返，字符串逐字符一致；没有数值舍入 |
| 随机值边界 | `client_msg_id`/本地关联句柄由非 UUID 的密码学随机生成；旧 pending/幂等/重试语义不变；无 `randomUUID`/UUID 正则残留 |
| 真实 S1/S2/S6 回归 | CSP/sandbox/contextIsolation、auth、健康诊断、CORS/安全、实时收发、虚拟列表、已读/撤回、待发/离线/重连/reset/stale 全通过；测试在全新 BIGINT 基线上重新登录 |
| 打包与部署 | `pack:dir`/Electron 真实入口在新基线上加载，配置实例号/服务地址正确；旧 token/旧游标/旧 schema 不会静默工作 |

## 5. 故障、恢复和独立性

- 真实故障：至少两轮 Identity/Collaboration/Realtime 重启，Redis/NATS 故障与恢复，PostgreSQL 重启（沿用既有 SQLx 资源验证），Outbox/Router 毒消息/重放，旧格式/旧 token 拒绝；观察窗口与最终数据库/路由终态。
- 旧证据不可用：UUID 版本产生的 S2–S6 报告、截图、命令退出和预算数字只作历史；本变更必须在最终 revision 上重跑并重新生成。
- 最终独立验收由未参与实现的新 Agent 复核关键子集、原始日志、独立 DB 查询和预算；随后 S7 需在 BIGINT 基线上重新执行，G2 Apply 等待新的 S7 结论。

## 6. 退出条件

- [ ] 本变更 OpenSpec（proposal/design/specs/tasks）和验收计划完整且 `validate --strict` 通过；G2 工件已同步 BIGINT/雪花 ID 依赖。
- [ ] 生成器/worker/配置/失败关闭、真实 PG 迁移与 BIGINT schema、旧库/旧格式拒绝、真实 Redis/NATS/Outbox/Realtime、真实 Electron S1/S2/S6 回归均有绑定最终 revision 的证据。
- [ ] 不备份/不兼容/不保留按授权执行且清理范围正确；旧 UUID 数据、会话、游标、事件和旧证据未被冒充为新基线证据。
- [ ] 所有失败/阻塞如实保留，没有通过 mock、回退 UUID、双读或削弱断言求绿。
- [ ] 独立验收报告给出 `passed`/`failed`/`blocked`；通过不自动授权 S7、G2 Apply、提交、合并、发布或归档。
