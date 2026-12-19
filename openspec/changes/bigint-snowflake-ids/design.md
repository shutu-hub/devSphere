# Design

## Context

参见 [proposal](proposal.md)、[snowflake-ids 规格](specs/snowflake-ids/spec.md)、[雪花 ID 调研](../../../docs/refactor/snowflake-id-research.md) 与 [验收计划](../../../docs/engineering/bigint-snowflake-ids-acceptance-plan.md)。

当前目标代码的领域 ID 全部是 UUID：Identity 的 0001 迁移有 7 个 `uuid` 列、Collaboration 的 0001 迁移有 18 个 `uuid` 列；Rust 目标代码 29 个文件约 338 处引用 `Uuid`，Rust 生成点包括用户/设备/会话、房间、消息、连接和节点 generation；access/refresh token 内嵌 UUID session ID，WS ticket/租约和 Redis 索引、`/sync` token 及房间/成员游标、Outbox/JetStream payload、WS 帧和 Electron/React 校验都依赖 UUID。S6 已完成自测，但 S7 尚未独立验收；G2 `g2-contacts-groups` 仍处于规划阶段，其新表仍以 UUID 设计。

用户已明确要求：**所有 ID 使用 BIGINT、由雪花算法生成，不再使用 UUID；不需要备份、不需要兼容、不保留旧数据。** 这是一次预发布基线切换而不是生产数据兼容迁移；可以丢弃旧 UUID 开发/测试数据和会话，但不能触碰或重写遗留 Java/Vue 数据库、其他项目或非本项目数据。

本变更在 G2 之前交付 ID 基础。它不实现联系人/群聊；G2 的表、DTO、迁移和验收必须以本变更为前置，并全部使用 BIGINT 雪花 ID。

## Goals / Non-Goals

**Goals:**

- 目标系统的所有持久化业务实体/引用 ID 和服务端生成的协议资源 ID 统一为正的 64 位 BIGINT 雪花 ID；PostgreSQL 用 `BIGINT`，Rust 用 `i64` 封装，JSON/WS/同步字符串传递且无精度损失。
- 使用成熟雪花实现，统一 worker 分配、时钟回拨/耗尽行为和启动配置；生成失败 fail-closed，绝不回退 UUID/随机值。
- 同步切换 Identity、Collaboration、Realtime、Outbox、HTTP/WS/同步/token、Electron 与 React；旧 UUID 格式和旧协议版本明确拒绝，不保留双列、映射表、双读或兼容开关。
- 在“不备份、不保留旧数据”的授权下，一次干净重建本项目开发/测试基线，并重跑受影响真实测试与证据。
- 留下可执行的后续顺序：本变更之后重新建立 S7 验收基线，再 Apply G2。

**Non-Goals:**

- 不实现 `g2-contacts-groups` 的业务功能；只更新其规划中的 ID 类型和前置条件。
- 不迁移、备份或兼容旧 UUID 数据、旧 token、旧同步 token/游标、旧事件或旧会话；不保留旧 UUID 列/索引。
- 不改写遗留 Java/Spring/Vue 工程、其数据库或他人项目数据；不删除/清理非本项目资源；不做生产部署、签名、提交、推送或归档。
- 不引入中心 ID 分配服务、新数据库、自动伸缩或 worker 租约协调器；不改写现有 `room_seq`/`membership_epoch`/版本计数的语义。
- 不把所有非实体字符串都改造成 BIGINT；安全凭据、客户端幂等键、请求/追踪关联值和节点标签保持不透明字符串（但不再使用 UUID）。

## Decisions

### D1. ID 范围和边界

**转为 BIGINT 雪花 ID：**

- Identity 的 users、devices、sessions 主键及所有外键/引用；access/refresh token 中作为实体引用的 session ID。
- Collaboration 的 rooms、room_pairs、room_members、messages、room_events、user_control_events、user_sync_counters、outbox_events 的全部 ID/引用列；成员/创建者/发送者/撤回者/聚合 ID；G2 未来的好友、申请、备注、群管理表（本变更只要求新表按规则设计）。
- 服务端生成的协议资源 ID：Gateway 的 WebSocket `connection_id`、Realtime 节点 generation，以及未来所有新服务生成的同等资源 ID；Outbox/JetStream `event_id`/`aggregate_id`/消息 ID 等。
- `HTTP JSON`、`WS`、`/sync` 响应中以上 ID 的字符串表示；同步/token 内部封装的实体 ID；游标内部使用的实体 ID。

**不转为 BIGINT：**

- access/refresh token、WS ticket、HMAC 同步 token/游标字符串、密码哈希等安全凭据。
- 客户端幂等键 `client_msg_id`：必须在离线/首次发送前由客户端生成、跨重试稳定，服务端不能代生成雪花 ID。继续使用字符串，但目标客户端不再用 UUID 生成，改用密码学随机值。
- 请求/追踪关联 ID、客户端 WS `request_id`、Electron 本地连接关联句柄：不是业务实体 ID，继续是不透明字符串，由随机字节/外部输入生成；不再使用 UUID。
- 操作者配置的 `SYNCWAVE_NODE_ID`：是路由标签而非账号/实体 ID；保持受校验的字符串配置（不含 UUID）。节点 generation 是服务端生成的实例资源标识，使用雪花 ID。

`room_seq`、`last_seq`、`last_change_seq`、`membership_epoch`、`acl_version`、`profile_version` 是排序/版本计数器，保持独立语义，不生成雪花 ID，不因本变更改变。

### D2. 统一雪花实现、布局与 worker

**实现：** 使用 crates.io 的 `sonyflake = "=0.5.1"`（MIT OR Apache-2.0，Sony sonyflake 算法的第三方 Rust 实现：发布者 Arne Bahlo，仓库 `codeberg.org/enra/sonyflake-rs`；累计/近期下载与维护情况明显高于轻量 `twitter_snowflake`/`snowflake-id-generator`）；关闭默认 `pnet` 特性，以 Builder 显式提供 machine ID。`Sonyflake` 内部已用共享互斥状态支持多线程 `next_id(&self)`，不自行编写时间/序列/位运算算法，也不在外面再包一层锁。生成器由组合根显式持有、传入业务操作；禁止全局随机兜底或让业务层各自构造不同 worker 的生成器。生成结果转换为 `SnowflakeId` 前必须校验输出为 `0 < id <= i64::MAX`。

**布局：** 使用 `sonyflake` 0.5.1 的固定布局：1 位正号位 + 39 位 10ms 时间（库默认起始时间 2014-09-01T00:00:00Z，至约 2188 年）+ 8 位序列 + 16 位 machine ID，共 64 位正 `i64` 范围。单 worker 每 10ms 最多 256 个 ID（约 25,600 个/秒）；序列用尽时库内部等待到下一个 10ms 时间片，可能在该调用中阻塞最多约 10ms。layout 在实现时以库源码/测试验证，不通过反射或猜测锁定位宽。

**worker：** 16 位 machine ID 拆为 3 位服务命名空间 + 13 位实例号（0–8191）：

| 命名空间值 | 归属 |
| --- | --- |
| 0 | 测试/工具专用，生产服务不得使用 |
| 1 | Identity（含身份迁移/管理工具仅在需要 ID 时使用） |
| 2 | Collaboration（服务与需要生成 ID 的 worker） |
| 3 | Realtime Gateway/Router |
| 4 | Files（预留） |
| 5 | Notifications（预留） |
| 6 | Social（预留） |
| 7 | 平台/管理工具预留 |

实例号来自进程环境 `SYNCWAVE_SNOWFLAKE_INSTANCE_ID`，必须为 `0..=8191` 的十进制整数；所有会生成 ID 的进程必须在启动、监听前获得有效实例号，缺失/越界启动失败并给出稳定错误。同一命名空间内不同进程必须使用不同实例号；跨服务由命名空间天然隔离，不依赖 Redis/数据库分配或 MAC/IP/PID 猜测。当前不引入动态 worker 租约；水平扩容前由部署显式分配实例号，后续如需自动分配另立变更。多个 Gateway（以及需要生成 ID 的 Router/worker）必须配置不同实例号；测试固定使用保留命名空间和独立实例号，避免与真实服务冲突。

**失败与时间语义：** 时钟回拨由 `sonyflake` 内部的单调逻辑时间处理（继续在上一个时间片发号/推进到下一片，不重复），ID 中编码的时间可能短暂领先墙上时钟；序列用尽时库内等待到下一时间片。这是选定成熟库的既有安全行为，不替换成自研时钟逻辑。库返回时间获取失败、时间戳溢出、互斥状态损坏等实际错误时，使用该 ID 的写操作失败且不得提交任何部分状态；不自动回退到 UUID/随机数/本地计数器，也不自动重试业务写。生成器在写事务内取号时不回滚序号（允许 ID 空洞），失败业务事务不持久化任何 ID 引用。为覆盖同一 worker 重启后同一 10ms 时间片的潜在重复，封装的首次发号前必须确认已达到进程构造后的下一个 10ms 时间片；无法确认则失败而不是发号。

### D3. Rust 类型、数据库与传输表示

- `syncwave-platform::id::SnowflakeId(i64)` 是唯一业务 ID 类型：`Serialize`/`Deserialize` 为十进制字符串，`Display`/`FromStr` 严格解析正的 63 位范围十进制，SQLx 直接映射 `BIGINT`；实现 `Ord`/`Hash`/`Copy`。不接受 UUID、负数、零、前导零、带符号前缀或溢出值。
- 所有 PostgreSQL ID 列从 `uuid` 改为 `bigint`，外键/唯一约束/索引保持一致语义；`room_pairs` 仍按数值比较保存 `user_low < user_high`；不改变房间序号、epoch、版本的列类型。迁移、SQLx 映射和真实约束测试必须证明均为 BIGINT。
- HTTP JSON、WS 帧、同步响应、Outbox/JetStream payload 和持久化 JSON 中的 ID 字段以十进制字符串传输；Rust DTO 使用 `SnowflakeId`，TypeScript 仍用字符串类型并校验十进制范围，**不得**转 `Number`。需要比较/排序时使用字符串服务端顺序或 `BigInt`。直接构造 `serde_json::json!` 的事件 payload 也必须显式输出 ID 字符串。
- API 路径/query 中的 ID 用十进制字符串解析，UUID 形式返回稳定 400；不保留兼容解析。请求/追踪关联 ID 继续是不透明字符串（随机字节或外部输入），不是本类型。

### D4. Token、协议、事件、同步和游标

- 旧 UUID 格式整体不兼容，相关版本显式递增并由服务端拒绝旧版本：
  - access/refresh token 前缀从 `swa1`/`swr1` 递增到 `swa2`/`swr2`；token 内嵌的 session ID 改为十进制雪花 ID，token 的秘密部分仍是随机值。WS ticket 前缀递增到 `wst2`；ticket 内容和 Redis 键中的 session/device/user 引用全部改为雪花 ID。旧 token/ticket 一律拒绝，用户需重新登录。
  - WS 协议版本从 1 递增到 2；所有帧中的 user/room/message/sender/recalled_by/connection_id 等业务 ID 改为十进制雪花字符串，旧版本帧返回 UnsupportedVersion；Gateway/Router/Electron 同步更新。
  - Outbox/JetStream envelope schema version 从 1 递增到 2，`event_id`、`aggregate_id`、消息/房间/用户 ID 等负载改为十进制雪花字符串；旧版本事件由消费者拒绝。Switch 时清空本项目自有 stream/consumer，旧事件不作为新输入。
  - `/sync` 不透明 token 版本从 1 递增到 2（前缀 `v2`），token payload 中的 user/device/session/room ID 改为雪花整数/十进制字符串；房间/成员游标中的 UUID 编码改为雪花 ID 编码，旧 token/游标明确返回 reset/invalid，不做双读。G2 的 `/sync` 扩展在本变更之后从版本 3 继续。
  - 不更换 `/v1` HTTP 路径；同一路径的输入/输出 ID 语义和 token/帧版本均为破坏性变化，由部署窗口统一切换。
- Redis 业务租约/路由键中的 connection/user/session ID 使用十进制字符串；节点 generation 使用雪花 ID。旧 UUID 键不读取；切换时只清理本项目自有的命名空间键。
- Outbox 的 `trace_id` 等纯关联字段保持字符串并改由 CSPRNG 随机字节生成（非 UUID），不作为实体 ID；`client_msg_id` 生成同理。`SYNCWAVE_NODE_ID` 仍是被校验的字符串路由标签；`SYNCWAVE_NODE_GENERATION` 不再由外部提供，Gateway 启动时生成雪花 generation。

### D5. 干净切换、旧数据作废与迁移

用户已明确授权**不备份、不要兼容、不要保留**。因此本变更不做 UUID→BIGINT 映射、不做双列/双读、不保留旧迁移兼容：

1. 将 Identity `0001_identity_init.sql` 和 Collaboration `0001_collaboration_init.sql` 重写为从零开始的 BIGINT 基线（这是发布前基线替换；不修改任何已发布/遗留迁移，也不把旧迁移作为生产升级路径）。旧 UUID 数据库因迁移校验/schema 不匹配必须明确失败，必须新建/重建本项目自有数据库。
2. 停止本项目服务，清理本项目自有 Identity/Collaboration 开发/测试数据库（不是遗留库/他人库）、本项目自有 Redis 键空间和 JetStream stream/consumer；旧会话、旧 token、旧同步游标、旧事件全部失效。禁止使用无范围的 `docker compose down -v` 或清理他人的资源；任何删除命令在执行前核对容器/卷/库归属。
3. 更新 `.env*.example`、Rust README、测试启动脚本，为会生成 ID 的进程增加实例号配置；不复用旧 UUID worker/节点 generation；旧的 UUID 格式输入由新服务拒绝。
4. 旧 S1–S6 证据、S6 报告和 P1 阶段状态不再是新基线的有效证据。完成实现后必须重跑真实 S1/S2/S6 回归并生成新的测试证据，再在 BIGINT 基线上重新执行 S7；G2 的 Apply 前置条件也随之更新。历史 UUID 证据保留为历史但不能支撑新变更验收。
5. 本变更只改目标 `syncwave-rust/`、`syncwave-web/`、目标文档和本项目测试配置；不触碰 `shutu-*`、`devSphere-*`、旧 Vue/Java 数据、`research/repos` 或用户其他文件。

### D6. 实现边界、并行与验证

- G0 主 Agent/平台 owner：`syncwave-platform::id`、公共 `SnowflakeId`、生成器、worker 配置校验、workspace 依赖/锁文件、环境示例、协议/事件/同步版本常量、共享前端校验合同与最终合并。
- G1 Identity：user/device/session 类型、迁移、token/WS ticket、store/http/security 和真实集成测试。
- G2 Collaboration：全部实体/引用类型、房间/消息/事件/Outbox、`/sync` token/游标、查询/索引/迁移和真实集成测试。
- G3 Realtime：协议帧、Gateway `connection_id`/generation、租约/路由、Router、内部快照与真实双 Gateway 测试。
- G4 Web/Electron：ID 字符串校验、协议版本、客户端随机值生成、API/运行时 fixture 与真实 E2E。
- G5 验证与独立验收：更新真实 fixture，重跑 S1/S2/S6 及 ID 专项矩阵，生成新证据，并由未参与实现的新 Agent 独立复核；真实测试不可用记 blocked，不用 mock 求绿。

并行须等待 G0 的平台 ID API/worker 规则和协议版本冻结；不同工作包不并行改同一共享文件（Cargo.toml/Cargo.lock、平台 ID 模块、版本常量、统一协议类型、环境示例）。实现不以兼容分支/双格式为代价换取逐步迁移。

## Risks / Trade-offs

- **旧数据/会话/证据丢失** → 用户已明确接受不备份、不兼容、不保留；只清理本项目自有开发/测试数据，保留遗留工程，执行前核对绝对路径/容器/数据库归属；旧证据只作历史。
- **静态 worker 实例号重复会造成 ID 碰撞** → 命名空间隔离服务，同服务多实例部署显式分配独立实例号；服务缺少/非法实例号启动失败；测试使用保留命名空间。当前不做中心分配器，水平扩容前必须同步运维配置；未来如自动化伸缩需单独立项租约/fence 方案。
- **JavaScript 精度丢失** → 全链路用十进制字符串、`SnowflakeId` 严格解析和前端范围校验；测试大于 `2^53` 的 ID 往返；禁止 `Number`。
- **时钟回拨/序列耗尽** → 采用 `sonyflake` 的成熟逻辑时间与等待下一时间片行为，保证不重复；库的实际错误（时间获取失败/溢出/互斥损坏）fail-closed 传播，不用随机值兜底，预期失败基线覆盖。
- **单 worker 吞吐和阻塞** → 单 worker 约 25.6k ID/s，序列耗尽时同步等待最多 10ms；当前核心流量的取号量远低于此，在异步线程取号时应避免在同一个 worker 上堆积阻塞（低频短等待可接受）；若容量实验证明需要更高吞吐或更短阻塞，应增加实例 worker 或另立机制评估，不修改库内部算法。
- **旧 token/旧协议客户端不兼容** → 显式递增 token/WS/事件/sync 版本并拒绝旧值；同窗口切换所有目标组件并重新登录；不保留双解析。
- **一次变更改动面广，可能引入类型遗漏** → 平台 newtype + 编译器强制，JSON 字符串序列化测试，逐服务真实集成与全量 Electron E2E；静态搜索确认目标代码无 `Uuid`/uuid 列/uuid 依赖。
- **技术关联 ID、客户端幂等键和节点标签不是雪花** → 它们是安全/关联/外部输入语义，不能安全生成或不应变成业务 ID；保持不透明字符串且不再用 UUID，验收单独覆盖其行为边界。
- **S7/G2 基线和排期** → ID 基线必须先通过真实回归；S7 重做后 G2 才能继续 Apply；G2 文档全部同步到 BIGINT，避免功能实现后返工。
- **新依赖与构建** → 固定 `sonyflake = 0.5.1`（默认特性关闭，显式 machine ID），在项目 Rust 1.93 镜像内验证可编译/测试；如不可用则停下评估成熟替代，不回退自研 UUID 或临时 id 生成。

## Migration Plan

1. 完成本变更 OpenSpec 工件/验收计划并校验；记录用户对**不备份、不兼容、不保留**的明确授权。确认 G2 仍只是规划，不在本变更中实现 G2。
2. 冻结平台 ID API、worker 命名空间/实例号规则、协议/事件/同步/token 版本递增和迁移基线；按 G0→G1/G2/G3/G4 编译顺序实施。
3. 重写初始化为 BIGINT 基线；停止本项目服务并按归属核对后清理本项目开发/测试 DB、Redis 键空间和 JetStream stream/consumer；不触碰遗留库和他人资源。
4. 全部服务及 Electron/Web 一起切换；旧会话/token/游标/事件失效，用户重新登录。重跑真实 PG 迁移/schema/身份/房间/消息/实时/同步集成和 Electron E2E。
5. 更新受影响的 README/AGENTS/P1 状态和证据说明，生成 ID 基线报告；重新建立 S7 验收基线。G2 只有在新的 S7 结论和其自身 Apply 授权后才进入实施。

## Open Questions

无。用户已经确认全量切换、无需备份、不要兼容和保留；worker 分配、协议版本和迁移基线在本设计中冻结。
