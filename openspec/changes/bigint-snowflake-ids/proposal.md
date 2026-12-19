# Proposal

## Why

Identity、Collaboration、Realtime、Outbox、HTTP/WS 协议和 Electron/React 当前围绕 UUID 构建：P1 表主键/外键、token 内嵌 session ID、同步游标与 token、WebSocket 连接 ID 和前端校验都依赖 UUID。用户已明确要求所有业务 ID 统一为 BIGINT、由雪花算法生成、不再使用 UUID；G2 联系人与群聊尚在规划阶段，必须先完成这次全站 ID 基线变更，否则新表会被旧的 UUID 引用锁死，或出现两套 ID 类型。

## What Changes

- **BREAKING** 将全部持久化业务实体主键、外键、消息/事件/Outbox ID、会话/设备/用户/房间引用，以及服务端生成的连接/实例标识统一为 64 位有符号 `BIGINT` 雪花 ID；目标数据库不再有 UUID 列，目标 Rust/Web 代码不再依赖 UUID 生成或 UUID 校验。
- 在 `syncwave-platform` 中提供统一 ID 类型与生成器：采用成熟 Snowflake 家族实现（Sonyflake 风格的 39 位 10ms 时间、8 位序列、16 位 machine ID）；machine ID 由服务命名空间和实例号组成，实例号由部署配置强制提供并校验；时钟回拨/序列耗尽由成熟库的单调逻辑时间和下一时间片机制保证唯一，实际生成错误 fail-closed，不回退到随机数或 UUID。
- ID 对外传输保持十进制字符串（HTTP/WS/事件/存储的 JSON 字段），避免 JavaScript 超过 `2^53` 的精度丢失；Rust 内为 `i64`，PostgreSQL 为 `BIGINT`，前端类型仍为字符串但必须按十进制校验、不得转成 `Number`。
- 修改 Identity token 内嵌 session ID、WS ticket/连接、Collaboration 的 `/sync` token 和游标、消息/房间/事件负载、Outbox/JetStream envelope、Realtime 连接与实例 generation，并递增相关协议/格式版本；旧 UUID 格式一律拒绝。同步 token 版本与 G2 的后续扩展解耦，由后续变更再递增。
- **不兼容、不保留旧数据**：按用户明确要求不做备份、不做 UUID→BIGINT 映射、不做双写/双读。重写 P1 两个 `0001` 初始化为 BIGINT 基线，清空并重建本项目开发/测试数据库，清理本项目 Redis 键与 JetStream stream/consumer；旧 token、旧游标、旧会话全部失效。旧 S1–S6 证据视为历史，必须在新的 ID 基线上重跑；S7 在新基线上重新验收。
- 保留安全与幂等边界：access/refresh token、WS ticket、同步 token 字符串、密码哈希、`client_msg_id`、请求/追踪关联值、操作者配置的节点标签等不是业务实体 ID，继续以不透明字符串工作，但不再由 UUID 生成（安全材料用随机字节，客户端幂等键用随机安全标识）。连接 ID、节点 generation 等服务端生成的资源 ID 使用雪花。
- 同步修改新 G2 变更 `g2-contacts-groups`：其新表、引用、接口与测试全部采用 `BIGINT` 雪花 ID，并把本变更列为前置依赖。

## Capabilities

### New Capabilities

- `snowflake-ids`: 全体业务实体/引用 ID 的 64 位 BIGINT 雪花格式、worker 约束、失败关闭生成、十进制字符串传输、无 UUID 兼容的干净切换和现有消息/同步/实时不变量的保持。

### Modified Capabilities

无。当前仓库没有已归档的 `openspec/specs/` 主规格；本变更以新增能力规格冻结 ID 基线的可观察行为。

## Impact

- `syncwave-rust/crates/platform`、`services/identity`、`services/collaboration`、`services/realtime`：公共 ID 类型与生成器、全部实体与 DTO/协议类型、SQLx 查询绑定、token 解析、`/sync` token/游标、消息/事件/Outbox、Realtime 连接/租约/路由、环境配置与真实测试。
- 数据库：重写 Identity、Collaboration 的 `0001_*_init.sql` 为 BIGINT 基线；移除 UUID 列/值、`uuid` Rust 依赖、UUID 正则和生成；项目自有开发数据库、Redis 键、JetStream stream/consumer 清空重建；遗留 Java/Vue 工程与数据库不修改。
- Electron/React：ID 类型与校验改为十进制字符串，协议版本、错误投影、客户端幂等键生成、本地关联 ID 和真实 Electron/E2E fixture 更新；不得把雪花 ID 转成 `Number`。
- 文档与证据：新增雪花 ID 调研、设计、规格、任务和验收计划；更新 README/AGENTS 中受影响的 ID/配置/命令和证据状态；S7 与 G2 依赖关系重排，旧 UUID 证据不再有效。
- 版本/部署：这是破坏性 ID 基线切换，后端、Realtime、Electron/Web 必须一起切换；没有旧 token/游标/数据兼容窗口。按用户明确授权不备份、不保留旧数据；不触及遗留系统或其他服务数据；生产部署、签名、提交、推送和归档仍不在本变更授权内。
