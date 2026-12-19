# 同频（Syncwave）雪花 BIGINT ID 调研

日期：2026-12-16；工作分支：`refactor`；性质：只读调研；对应变更：[bigint-snowflake-ids](../../openspec/changes/bigint-snowflake-ids/proposal.md)。

## 1. 约束与问题

用户已明确要求所有业务 ID 使用 `BIGINT` 雪花算法生成，不再使用 UUID，且不需要旧 UUID 数据、token、游标或协议兼容，也不做备份。本次调研只回答：

- 采用哪个成熟雪花实现与位布局，避免自己实现时钟、序列与并发细节；
- 多服务、多实例下 worker ID 怎样保证不被重复使用；
- 为什么 JSON 必须传十进制字符串，而不是数字；
- 哪些标识不是业务实体 ID，继续使用不透明字符串；
- 在“不兼容、不保留”的前提下如何安全地切换开发基线和测试证据。

## 2. 雪花布局和实现选型

### 2.1 位布局

采用 Sonyflake（Sony 的 Snowflake 变体）布局：1 位符号位固定为 0，39 位 10ms 时间戳，8 位序列，16 位 machine ID，总计 64 位；实际值始终落在正的 `i64` 范围（最大 19 位十进制）。单 worker 每 10ms 最多 256 个 ID（约 25,600 个/秒），序列用尽时库内等待下一个 10ms 时间片。39 位 10ms 时间从库默认起始时间 2014-09-01T00:00:00Z 起可用约 174 年。

用户要求 ID 生成使用成熟库。Syncwave 采用 `sonyflake = "=0.5.1"`，关闭默认 `pnet` 特性并显式传入 machine ID；默认时间参数（起始时间 2014-09-01T00:00:00Z、39/8/16 位）固定记录在设计中。machine ID 的 16 位拆为：

- 3 位服务命名空间：Identity、Collaboration、Realtime、Files、Notifications、Social、平台/工具各占一个命名空间，另留测试/保留值；
- 13 位实例号（0–8191）：同一服务的多个进程用不同实例号，跨服务命名空间天然分隔。

这符合 Snowflake 家族的“时间 + 机器/worker + 序列”模型，不把业务语义塞进 ID 位；时间只用于单调排序和分片判断，权限和事实仍由 PostgreSQL 与版本控制。`sonyflake` 是 Sony sonyflake 算法的第三方 Rust 实现（发布者 Arne Bahlo，仓库 `codeberg.org/enra/sonyflake-rs`，不是 Sony 官方发布的 Rust 包）；其内部用共享互斥状态保证多线程安全，`next_id(&self)` 可直接并发调用。它处理时钟回拨的方式是保持单调逻辑时间（可能短暂领先墙上时钟），序列耗尽时等待下一时间片，不返回重复 ID。

### 2.2 候选实现对比

| 实现 | 事实 | 结论 |
| --- | --- | --- |
| [`sonyflake` 0.5.1](https://docs.rs/sonyflake/0.5.1/sonyflake/) | Sony Snowflake 变体：39 位 10ms 时间 + 8 位序列 + 16 位机器 ID；crates.io 累计约 65.6 万次下载、近期约 25.9 万次（2026-12-16），近期仍有更新；内部多线程安全并处理时钟回拨/序列等待 | **采用**；成熟度、维护和内置并发安全性最符合要求 |
| [`twitter_snowflake` 1.0.3](https://docs.rs/twitter_snowflake/1.0.3/twitter_snowflake/) | 经典 41/10/12 布局；支持自定义 worker/epoch；要求每线程独立实例，时钟回拨或等待超时返回错误；crates.io 显示 Rust 1.85、MIT、累计约 4774 次下载 | 不选；采用量/成熟度明显低于 sonyflake；线程安全还需额外封装 |
| [`snowflake-id-generator` 0.4.0](https://docs.rs/snowflake-id-generator/0.4.0/snowflake_id_generator/) | 经典布局、多线程同步/异步生成器；Unlicense；采用量很小 | 不选；成熟度和生态证据不足 |
| [`qubit-id` 0.8.0 / 0.7.10](https://crates.io/crates/qubit-id) | 提供 classic Snowflake；但 0.8.0 声明 `rust_version` 1.100.1、0.7.10 为 1.94，高于项目锁定 Rust 1.93.0 | 不选；不能为 ID 库破坏项目工具链锁定 |
| [`snowflake` 1.3.0](https://crates.io/crates/snowflake) | 2017 年后未更新，描述为进程内唯一 ID | 不选；太旧且不保证跨进程 Snowflake 语义 |

来源为 crates.io API 和 docs.rs（2026-12-16 读取）。没有运行这些库的构建或基准；采用前仍需在项目锁定的 Rust 1.93 镜像内编译并跑并发/回拨测试。

### 2.3 worker 分配方式

成熟做法主要分为中心协调（如 ZooKeeper/etcd 分配 worker 或 Leaf 类服务）与人工/部署侧指定 worker 两类。Syncwave 当前是 Windows 预览、本地 Compose 和少量进程，本变更采用**服务命名空间 + 实例号的显式配置**：

- 生成 ID 的服务进程必须提供合法的实例号配置；缺失/越界直接启动失败；
- 同一服务命名空间内的实例号由部署唯一分配，跨服务不冲突；
- 测试进程使用一个保留命名空间并显式使用独立实例号，避免与真实服务 worker 冲突；
- 本变更不引入中心 worker 分配服务/新数据库，也不根据 IP、MAC、PID 或随机数猜 worker ID——这些做法在容器和多进程下会制造重复 ID；
- 进程重启沿用同一 worker 时，生成器首次生成前保证时钟已跨过实例启动时刻的最小时间片，避免重启同毫秒的序列冲突；若无法保证则失败，不产生重复 ID；
- 生成 ID 的调用方在写事务中约定事务内生成：只有业务提交成功才意味着 ID 被使用；失败只留下未使用的 ID 空洞（Snowflake 正常语义），不得回滚/复用或把序列倒回。

在扩展到自动水平伸缩之前，唯一性由部署配置约定保证；若未来需要运行时自动分配 worker，应单独立项（例如带租约和 fence 的协调器），而不是用静态 worker 随机化。

## 3. 传输与存储

### 3.1 JSON 必须传字符串

JavaScript 的 `Number` 只能安全表示 `±(2^53−1)`（约 9.0e15），而 63 位 Snowflake 最大值为 `2^63−1`（约 9.2e18）。JSON 数字在浏览器/Electron renderer 的 `JSON.parse` 中会先转成 `Number`，低 11 位以上会丢失精度。因此：

- PostgreSQL 用 `BIGINT`，Rust 用有符号 64 位整数；
- HTTP JSON、WS JSON、同步响应、事件和所有持久化 JSON 字段中的 ID 用**十进制字符串**（例如 `"731234567890123456"`）；
- 前端类型仍是字符串；校验只接受正的十进制 63 位以内字符串，不把它转成 `Number`；需要数值排序时用 `BigInt` 或服务端顺序；
- 内部 Rust DTO 用统一的 `SnowflakeId` 类型把 i64 序列化为字符串、反序列化时严格校验，避免每个接口自己手写格式。

参考：[MDN Number.MAX_SAFE_INTEGER](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Number/MAX_SAFE_INTEGER)。

### 3.2 Rust/数据库类型

- 平台共享类型 `SnowflakeId(i64)`：`Serialize/Deserialize` 为十进制字符串，实现 `Display/FromStr/Ord`，SQLx 透明映射 `BIGINT`；所有业务 DTO/PK/FK 使用该类型，避免“某些字段是 i64、某些是 UUID”的混合 API；
- 生成器由服务启动时按命名空间和实例号显式构造，通过请求/操作上下文传入，不依赖全局随机或环境隐式值；测试构造独立生成器；
- `room_seq`、成员 epoch、ACL/profile 版本、同步游标序号等不是雪花 ID，保持原有单调序列/版本语义；
- Outbox/JetStream `event_id`、`aggregate_id`、消息 ID 等同样转为雪花字符串；NATS 消息 ID 头使用同一十进制字符串；
- Redis 租约/路由键中的实体 ID 使用同一十进制表示；旧 UUID 键不读取，切换时清理本项目自有键空间。

### 3.3 明确不转为 BIGINT 的值

- access/refresh token、WS ticket、HMAC 同步 token/游标、密码哈希：安全凭据/不透明字符串；
- `client_msg_id`：客户端离线生成、跨重试稳定的幂等键，不能由服务端代生成雪花 ID；保持字符串，但不再用 UUID 生成（改用随机安全值）；
- 请求/追踪关联 ID、客户端请求关联 ID、操作者配置的节点标签（`SYNCWAVE_NODE_ID`）：关联/部署标识，不是业务实体 ID；目标代码不再用 UUID 生成这些值；
- session/device/user/room/message 等**嵌入 token、同步 payload、WS 帧的实体引用**仍全部是雪花 BIGINT 的十进制字符串，不能因外层是字符串就保留 UUID。

## 4. 不兼容切换的边界

用户明确要求不需要备份、不兼容、不保留旧数据。因此：

- 不做 UUID→BIGINT 映射表/双列/双读；旧 UUID 实体、旧 token、旧同步 token/游标、旧事件、旧会话一律不兼容；
- 重写 Identity、Collaboration 的 `0001` 初始迁移为 BIGINT 基线；旧数据库不能原地升级，必须在授权范围内清理本项目自有数据库/数据卷后重建；
- 清空本项目自有 Redis 键和 JetStream stream/consumer，避免旧 ID 状态的残留路由或事件被新版本消费；
- 不删除或改写遗留 Java/Vue 工程/数据库、他人项目数据；不执行 `down -v` 或其他无范围清理；
- 旧 S1–S6 证据和报告只能作为历史 UUID 基线记录，不能继续证明新代码；必须在雪花基线上重跑真实测试并重新编制证据；S7 在新基线上重新验收；
- G2 的 `g2-contacts-groups` 表和接口设计必须使用 BIGINT 雪花 ID，并位于本变更之后。

## 5. 对实现与验收的直接约束

1. 生成器、工厂和 worker 配置必须可从头验证；不写自研 Snowflake 位运算/时钟/序列库，只做对 `sonyflake` 的项目类型适配、错误转换、显式 worker 配置和重启时间片保护。
2. 所有生成的 ID 出错时 fail-closed；不使用随机/uuid 回退，不自动重试业务写入。
3. 对外十进制字符串，前端不使用 Number；需要测试大于 2^53 的合法 ID 端到端往返。
4. 数据库、HTTP/WS/sync、Outbox/JetStream、Identity token 和 Realtime 路由一起切换；递增协议/格式版本并拒绝旧版本。
5. 真实 PG/Redis/NATS/Electron 回归必须覆盖 `client_msg_id` 幂等、房间序号、同步 reset、Realtime fail-closed；不能用静态/模拟成功证明。
6. 清理只限本项目自有开发/测试数据；遗留工程不纳入；证据与最终报告要绑定真实 revision 与环境。
