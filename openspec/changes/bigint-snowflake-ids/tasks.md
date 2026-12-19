# Tasks

## 1. 平台 ID 基础与契约冻结

- [x] 1.1 冻结本变更加工范围、worker 命名空间/实例号环境变量、协议/事件/token/sync 版本递增和“不备份、不兼容、不保留”基线清理步骤；确认 `g2-contacts-groups` 仍只是规划并同步其 ID 类型与前置条件。验证：本 change 与 G2 工件均通过 `openspec validate --strict`，验收计划已编写，未混淆 G2 功能实现。
- [x] 1.2 在 workspace 固定 `sonyflake = { version = "=0.5.1", default-features = false }`；在项目 Rust 1.93 镜像内验证依赖可获取、可编译、许可证/版本与 Cargo.lock 一致；不得引入回退的 UUID 或自研雪花实现。验证：锁定构建日志、Cargo.lock、依赖版本与 `cargo build --workspace --locked` 成功。
- [x] 1.3 在 `syncwave-platform::id` 实现 `SnowflakeId(i64)`：正 63 位十进制字符串的严格 `Serialize/Deserialize/Display/FromStr`，透明 SQLx `BIGINT` 映射、排序/哈希与拒绝 UUID/负值/零/前导零/溢出；为 JSON 往返、数据库映射、边界值和错误输入写测试。验证：纯类型/序列化单元测试和真实 PG 类型测试通过；不得出现 `i64` 裸序列化成 JSON 数字。
- [x] 1.4 实现进程显式拥有的 Sonyflake 生成器：关闭 `pnet`、显式 machine ID、3 位服务命名空间 + 13 位实例号（0–8191）、缺失/越界 `SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 启动失败、正 `i64` 校验、首个 ID 跨到构造后的下一 10ms 时间片、库返回的真实错误可传播，不设 UUID/随机/全局隐式回退。验证：worker 边界/并发唯一性/错误路径测试通过；时钟回拨/序列耗尽的库语义与重启边界覆盖；真实服务启动失败路径被记录。
- [x] 1.5 将平台 ID 生成器与 worker 配置接入 Identity/Collaboration/Realtime 的组合根和 `AppState`，由业务操作显式取得生成器；迁移/无需生成 ID 的工具不隐式初始化。更新 `deploy/config/*.env.example` 与本地测试启动说明，明确服务命名空间、实例号唯一性、测试保留命名空间和多实例分配。验证：真实服务配置缺/错/合法实例号分别启动失败/成功；服务组合根无隐式全局 UUID/随机 ID 回退。
- [x] 1.6 替换服务端非实体关联/随机值生成：请求/追踪关联 ID、Outbox `trace_id`、WS 客户端关联值等不再用 UUID，使用 CSPRNG 随机字节/外部输入，并明确它们不属于 `SnowflakeId`；更新错误响应/健康检查/测试的稳定格式。验证：目标 Rust 代码无 `uuid::Uuid`/`Uuid::new_v4`/`Uuid::now_v7` 生成或依赖（测试 fixture 也改；遗留代码除外）。

## 2. 数据库 BIGINT 基线与清理

- [x] 2.1 将 Identity `0001_identity_init.sql` 的 users/devices/sessions 及引用全部改为 BIGINT 新基线；保持外键、唯一、约束和 runtime 授权语义；重写/扩展 schema 与 migration contract 测试，验证不存在 UUID 列、新库可迁移、列/约束类型正确。
- [x] 2.2 将 Collaboration `0001_collaboration_init.sql` 的 rooms/room_pairs/room_members/messages/room_events/user_control_events/user_sync_counters/outbox_events 及引用全部改为 BIGINT 基线；保持 `(room_id,room_seq)`、幂等唯一、房间配对顺序、Outbox/事件约束；schema/migration contract 测试和真实约束负向通过。
- [x] 2.3 执行并记录经授权的预发布清理流程：停止本项目服务，核对容器/卷/数据库/键空间归属后清理本项目自有 Identity/Collaboration 开发测试数据、本项目 Redis 命名空间与 JetStream stream/consumer；不得使用无范围 `down -v`，不得清理遗留库/他人资源。验证：清理前后归属清单、命令/退出码、旧 UUID schema 明确不能启动/迁移、新 BIGINT 迁移从空库启动通过。
- [ ] 2.4 确认旧 UUID 数据库不被自动改写：记录迁移校验/schema 拒绝行为，提供不含旧数据映射/双列的干净重建说明；不把历史 S1–S6 证据当作新基线证据。验证：旧库上运行新 migrator 的真实失败日志与新库成功日志同时留档。
- [x] 2.5 将 `g2-contacts-groups` 的 0002/0003 规划/后续迁移统一为 `BIGINT` 雪花 ID，并在 G2 表/接口/验收计划中移除 UUID 假设；验证：G2 设计、规格、任务和验收计划一致引用本变更，OpenSpec 严格校验通过。

## 3. Identity 服务

- [x] 3.1 将 Identity users/devices/sessions 的 Uuid 类型、SQLx 查询、请求路径/JSON DTO、内部 sessions/verify 和 users/batch 响应全部改为 `SnowflakeId`；真实 PG 注册/登录/刷新/退出和内部调用通过；路径中 UUID 一律 400。
- [ ] 3.2 转换 access/refresh token 格式为新前缀版本（session ID 为十进制雪花，秘密部分保持随机）和 WS ticket/Redis 键；旧 token/ticket 显式拒绝；真实认证/刷新轮换/撤销/WS 票据集成测试通过，Electron auth E2E 更新后通过。
- [x] 3.3 为 Identity 接入实例号环境配置与显式生成器；更新 auth 单元/集成/E2E fixture 不再依赖 UUID、`Uuid::new_v4/now_v7` 或旧 token 格式；验证真实 Redis/PG 依赖成功。

## 4. Collaboration 服务与 Outbox

- [x] 4.1 将 rooms、room_pairs、room_members 的类型/查询/路径参数/API DTO 与直接房间 pair 锁改为 BIGINT；注册/建房/成员操作真实 PG 测试通过，旧 UUID ID 输入拒绝。
- [x] 4.2 将 messages、room_events、user_control_events、outbox_events 及消息幂等、recall、已读、后续 G2 预留命令中的实体 ID 改为 `SnowflakeId`；保持 `client_msg_id` 字符串幂等和原 ACK、`room_seq`；真实 PG 集成通过。
- [x] 4.3 将 Collaboration 内部 sync token/游标使用的 user/device/session/room ID 改为雪花 ID，`TOKEN_VERSION`/前缀递增到 v2；旧 token/游标拒绝或按既有 reset 语义处理，不做双读；真实 `/sync`、Realtime BFF、history/after_change/reset/校准测试通过。
- [x] 4.4 更新 Outbox/JetStream 事件 envelope 到 schema version 2：event/aggregate/message/room/user 等 ID 均为十进制雪花字符串，NATS message ID 使用同一字符串；CSPRNG trace ID 保持非实体；Outbox Worker、Router 消费验证通过，旧版本事件拒绝。
- [x] 4.5 更新 IdentityClient、内部消息/已读/成员快照接口和 Realtime 成员投影的 ID 类型；真实 Identity、Collaboration、Realtime 联调和错误映射通过，无跨服务 UUID 字段或旧格式隐式解析。
- [ ] 4.6 为 Collaboration 服务/需要生成 ID 的协作进程接入实例号配置与显式生成器；Outbox Worker 若只使用已有 ID 则保持不生成，若需要生成则使用独立实例号；真实 PG/PG 事务与 Redis/NATS 故障/重启回归通过。

## 5. Realtime 服务

- [x] 5.1 将 WS 协议版本递增到 2，协议帧/连接、内部 `/internal/v1/rooms/...` 数据、Gateway 订阅与 Router 路由中的 user/room/message/event/connection ID 全部改为十进制雪花字符串；协议解析测试覆盖旧 version/旧 UUID 被拒绝，Gateway 与 Electron 新帧通过。
- [x] 5.2 将 Gateway `connection_id`、节点 generation、租约 Redis 键/索引、Router 成员快照和路由 target 改为雪花 ID 表示；`SYNCWAVE_NODE_GENERATION` 不再由外部提供，Gateway 启动生成；节点 `SYNCWAVE_NODE_ID` 保留为受校验的字符串路由标签。真实双 Gateway/单 Router/租约/路由/撤销/fail-closed 测试通过。
- [ ] 5.3 为 Realtime 生成 ID 的进程接入实例号配置，保证双 Gateway/多进程 worker 不同；更新 Realtime 配置/环境样例/启动回归；Redis/NATS 清理后真实启动、重连、成员快照与 lease 清理验证通过。

## 6. Electron 与 React

- [x] 6.1 将 `shared/realtime/protocol.ts`、`shared/api`、查询/模型/运行时中的 ID 校验从 UUID 改为正 63 位十进制字符串；协议版本/WS 帧版本更新到 2；拒绝前导零/UUID/溢出，不允许转 `Number`；纯 Node 测试和真实帧联调通过。
- [x] 6.2 将 Electron Main/Preload 的协议版本、帧转发、连接/错误状态与本地 `connectionId` 关联句柄改为非 UUID 的 CSPRNG 随机标识；renderer 的 `client_msg_id` 改用非 UUID 随机安全值并保持既有校验/重试语义；不再依赖 `randomUUID`，安全/IPC/待发/幂等测试通过。
- [ ] 6.3 更新 auth、chat、成员、同步、待发、重连、双节点和布局等 E2E fixture/proxy 假设，确保测试环境给每个服务/Gateway 配置唯一实例号；真实登录/刷新/建房/收发/已读/撤回/恢复/待发测试在新基线上通过。
- [ ] 6.4 验证真实 Electron/Web 显示与传输大于 `2^53` 的合法雪花 ID 无精度损失（含 DOM/dialog/WS 回调/同步缓存），旧 UUID URL/帧/响应进入真实错误路径；全量 `pnpm typecheck/lint/test/build` 和打包回归通过。

## 7. 验证、证据与基线更新

- [x] 7.1 静态/依赖检查：目标 Rust workspace 不再依赖/使用 `uuid`（包括测试和示例），Identity/Collaboration migrations/SQL 不再有 UUID 类型/值/默认值，目标 Web/Electron 不再有 UUID 生成或 UUID 正则；记录搜索命令、零命中结果和任何保留的具体原因（仅非目标遗留代码）。
- [ ] 7.2 建立 ID 专项预期失败基线并运行：旧 UUID token 被接受、旧 UUID ID 写入成功、旧 sync/WS 版本被接受、时钟异常仍发号、ID 经 JSON Number 丢精度、worker 缺失仍启动等必须失败；保留非零退出码且不纳入普通绿色测试 glob。
- [ ] 7.3 真实 PostgreSQL 集成：迁移从空库到新基线、旧 UUID 库拒绝、所有 ID 列为 BIGINT、唯一/外键/序号/锁/幂等/回滚行为；重跑 Identity/Collaboration 的真实 schema/migration/auth/room_message 集成套件并保存日志。
- [ ] 7.4 真实 Realtime/Outbox/Redis/NATS 集成：Gateway/Router 重启、连接租约与撤销、双 Gateway worker 不同、Outbox event schema v2、成员 fail-closed、Redis/NATS 故障/恢复；验证无旧 UUID 路由/缓存复用。
- [ ] 7.5 真实 Electron S1/S2/S6 回归：新基线重新登录，auth、CSP/安全、健康诊断、实时收发、已读/撤回、长历史、待发、账号切换、同步 reset/校准/重连全部通过；旧 S6 证据明确标为历史，不能用旧 UUID 结果替代。
- [ ] 7.6 全量构建与功能/性能预算：固定 Rust 1.93 容器执行 fmt/build/clippy/workspace tests 与真实依赖集成；Web typecheck/lint/test/build/pack；核心公开接口 ≥20 次真实调用、核心场景 1/5/10 档各 ≥100 次、性能采样 1/5/10 档各 ≥1000 有效样本（或按 S7 冻结预算复验）；记录成功率和失败分母。
- [ ] 7.7 生成 ID 基线证据目录/报告：revision、环境、新迁移、清理归属、命令/退出码、旧格式拒绝、ID 精度、双节点、S1/S2/S6 回归、失败基线、截图、清单/链接/秘密扫描；不包含旧 UUID 数据、真实 token 或生产秘密。
- [x] 7.8 仅在新证据成立后更新 README/AGENTS/P1 执行状态与证据索引，明确 S7 需在 BIGINT 基线上重做、G2 尚未 Apply；不声称旧证据仍有效，不执行提交/推送/归档/生产操作。
- [ ] 7.9 由未参与实现的新独立 Agent 按 [ID 基线验收计划](../../../docs/engineering/bigint-snowflake-ids-acceptance-plan.md) 复核并签署 `passed/failed/blocked`；随后再安排新的 S7 验收和 G2 Apply 授权。
