# Spec Delta

## Purpose

把 Syncwave 目标系统的业务实体、引用和协议资源 ID 从 UUID 切换为 64 位 BIGINT 雪花 ID，同时保持消息、同步和实时安全不变量，提供无旧格式兼容的干净切换与可验证的生成失败行为。

## ADDED Requirements

### Requirement: 所有实体与引用 ID 使用 64 位有符号 BIGINT 雪花 ID
系统 SHALL 将持久化实体主键、外键、消息/房间/用户/设备/会话 ID、成员引用、事件/Outbox ID、服务端生成的连接 ID 与实例 generation，以及未来新增业务表的主键/外键，统一保存为 PostgreSQL `BIGINT`（Rust `i64`）并由雪花算法生成。目标数据库 SHALL NOT 包含 UUID 业务 ID 列或 UUID 值；`room_seq`、`membership_epoch`、`acl_version`、`profile_version` 等排序/版本计数器保持其既有语义，不伪装成雪花 ID。

#### Scenario: 数据库和业务 API 使用 BIGINT 标识
- **WHEN** 在全新数据库上迁移并创建一个真实用户、会话、房间、成员和消息
- **THEN** 所有实体 ID 和引用列在 PostgreSQL 中为 `bigint`，API/WS/同步返回的实体 ID 是合法 Snowflake 十进制字符串且没有 UUID

#### Scenario: 旧 UUID 不被接受
- **WHEN** 客户端在路径、JSON 请求体或 WS 帧中提交 UUID 形式的实体 ID
- **THEN** 系统返回稳定输入错误并且不创建、修改或查询任何业务行

### Requirement: 雪花 ID 生成必须唯一且失败关闭
每个生成 ID 的进程 SHALL 使用统一、成熟的 Sonyflake 库与显式配置的 worker 身份，machine ID 由服务命名空间和进程实例号组成，同一命名空间内实例号必须唯一；服务 SHALL 在配置缺失、越界或生成器无法初始化时启动失败。ID 格式 SHALL 使用 Sonyflake 的 39 位 10ms 时间、8 位序列、16 位 machine ID 的正 63 位范围；同一 worker 的并发生成不得重复。时钟回拨或序列耗尽时 SHALL 由所选库的单调逻辑时间/等待下一时间片机制保持唯一，不得产生重复 ID、SQL/状态半提交或回退到随机数、UUID、进程内计数；只有在库返回时间获取失败、时间溢出或其他内部错误时 SHALL 失败关闭并使依赖该 ID 的写入失败。生成失败不得留下部分房间、消息、Outbox 或 token 状态。

#### Scenario: 并发生成唯一
- **WHEN** 同一进程的多个并发请求同时创建实体
- **THEN** 所有生成的 ID 均唯一、处于正有符号 64 位范围内，且时间戳/worker/序列解码符合冻结布局

#### Scenario: 缺少或非法 worker 配置
- **WHEN** 服务以缺失、越界或非法格式的实例配置启动
- **THEN** 服务在监听前失败并给出稳定配置错误，不生成任何业务 ID

#### Scenario: 无法保证唯一的生成条件
- **WHEN** 生成器检测到时钟回拨或已无法在约束内分配下一个唯一雪花 ID
- **THEN** 依赖该 ID 的写操作失败且不提交任何状态；系统不使用随机/UUID 兜底或自动重放该业务写

### Requirement: ID 的传输表示不得丢失 64 位精度
所有 HTTP JSON、WebSocket 帧、同步响应、事件和持久化 JSON 中的 ID SHALL 以十进制字符串传输和表示；系统 SHALL NOT 依赖 JavaScript `Number` 保存或解析这些 ID。Rust 使用 64 位整数并有界校验，PostgreSQL 使用 `BIGINT`；前端类型保持字符串，校验 SHALL 拒绝 UUID、负值、零、前导零和超过有符号 63 位范围的值，排序/比较如需数值语义 SHALL 使用 `BigInt` 或服务端顺序，不得使用 `Number`。

#### Scenario: 大 ID 端到端无损
- **WHEN** 使用接近有符号 63 位上界、且大于 JavaScript 安全整数上限的合法 ID 进行 API/WS 往返
- **THEN** 服务端、Electron Main 和 renderer 看到的仍是逐字符完全一致的十进制字符串，不发生数值舍入

#### Scenario: 前端 ID 校验
- **WHEN** 前端协议/API 边界收到 UUID 形式的 ID、前导零字符串或超过 63 位上限的十进制字符串
- **THEN** 校验拒绝该帧/响应并进入真实错误路径，不把它转换成 `Number`

### Requirement: 旧 UUID 格式与旧协议不兼容
雪花 ID 切换后系统 SHALL NOT 解析或接受 UUID token、UUID 同步/游标、旧 WS 协议帧或旧事件 ID 负载；受影响的 WS 协议版本、token 前缀/格式、事件 envelope schema version 和 `/sync` 不透明 token 版本 SHALL 递增，并由服务端明确拒绝旧版本。SHALL NOT 存在双格式解析、双列写入、UUID→BIGINT 映射或兼容开关。

#### Scenario: 旧 token 与旧游标
- **WHEN** 旧版本签发的 access/refresh token、WS ticket 或同步 token 被提交
- **THEN** 系统按新的版本校验拒绝，不尝试解释为雪花 ID，也不静默迁移会话或游标

#### Scenario: 旧协议帧和旧事件
- **WHEN** Gateway、Router 或下游消费者收到旧协议版本或旧 schema 的事件帧
- **THEN** 它们拒绝该帧/事件并按真实错误处理，不进入业务状态修改

### Requirement: 干净基线切换，不保留 UUID 数据或会话
本变更 SHALL 采用预发布基线切换：重写 Identity 与 Collaboration 的初始迁移为 BIGINT 基线，清空并重建本项目自有开发/测试数据库、Redis 键和 JetStream stream/consumer；SHALL NOT 备份或迁移旧 UUID 数据、保留旧双列/旧索引作为兼容、或继续使用旧会话。已应用旧 UUID 迁移的数据库 SHALL 因迁移校验或 schema 校验明确失败，必须按授权清理后重建；此操作不得触及遗留 Java/Vue 数据库、他人卷或非本项目数据。

#### Scenario: 旧数据库不能混用
- **WHEN** 在仍为 UUID 旧迁移的数据库上启动新服务或运行新迁移
- **THEN** 服务/迁移明确失败而不尝试就地改写或回退读取旧 UUID 数据

#### Scenario: 全新基线
- **WHEN** 清理本项目自有开发数据并从新的 BIGINT 迁移启动全部真实服务
- **THEN** 新 schema 无 UUID ID 列，服务启动并通过真实身份、房间、消息、实时与同步路径，旧会话全部失效并要求重新登录

### Requirement: 领域不变量在雪花 ID 下保持
在 ID 类型切换后，身份注册/登录/刷新/撤销/WS 票据、消息幂等与 `client_msg_id`（保持客户端不透明字符串）、`room_seq`、已读/撤回、同步历史/恢复/token reset、Outbox/JetStream 投递与 Realtime 成员快照 fail-closed SHALL 保持原有可观察行为；真实 PostgreSQL/Redis/NATS 集成测试和真实 Electron E2E SHALL 证明没有 ID 类型泄漏、重复键、错误路由或兼容路径。

#### Scenario: 真实消息幂等
- **WHEN** 客户端用相同 `client_msg_id` 和相同内容在单聊/群聊中重试已提交消息
- **THEN** 使用雪花消息 ID 的系统仍返回原最小 ACK，不新增消息，原键身份不变

#### Scenario: 真实认证与实时恢复
- **WHEN** 新用户真实注册、登录、获取 WS 票据、建立 Gateway 连接、断线重连并执行历史/after_change 恢复
- **THEN** 所有内部引用使用雪花 ID，会话/票据/成员快照按真实版本工作，旧 UUID 帧被拒绝且没有静默降级

### Requirement: 非实体标识保持不透明且不再使用 UUID
access/refresh token 字符串、WS ticket、HMAC 同步 token/游标字符串、密码哈希、客户端幂等键 `client_msg_id`、请求/追踪关联值和操作者配置的节点标签不是实体 ID，SHALL 继续作为不透明字符串按各自协议工作，不得强行转换为 BIGINT；但目标代码 SHALL NOT 继续使用 UUID 生成或 UUID 正则作为这些值或其业务 ID 的替代，随机材料 SHALL 使用密码学随机源/既有外部输入。token 内嵌的 session ID 等实体引用仍 SHALL 使用雪花 ID。

#### Scenario: 不透明凭据保持可用
- **WHEN** 用户持有新版本的 access/refresh token 或客户端持有 `client_msg_id`
- **THEN** 凭据/幂等键仍作为字符串参与各自协议，不要求它们是 BIGINT，也不被误当成业务实体 ID

#### Scenario: 目标代码不存在 UUID 生成路径
- **WHEN** 检查目标 Rust workspace、Electron Main/Preload 和 React renderer 的 ID 生成与校验路径
- **THEN** 不存在 UUID 依赖、UUID 正则或 UUID 生成回退；非实体随机值由非 UUID 的密码学随机生成方式产生（遗留 Java/Vue 不在此检查范围）
