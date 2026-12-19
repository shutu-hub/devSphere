# 同频（Syncwave）生产级目标架构

日期：2026-12-15；工作分支：`refactor`；性质：生产级目标方案与差距分析，尚未实现或压测。

关联文档：[技术架构与实施基线](technical_architecture.md)、[开源 IM 架构调研](im_architecture_research.md)、[重构设计](../../rust_reconstruction_design.md)。

系统目标与完整能力地图见 [完整 IM 系统目标](complete-im-system-scope.md)；P1 目录/接口与 Garfish 决策见 [P1 核心消息链路与骨架设计](core-message-skeleton-design.md)；Go/Java/Rust 分布式 IM 调研与连接/存储/协议对比见 [分布式 IM 深度调研](im_distributed_research.md)；仓库源码级复核见 [IM 源码级复核报告](im_source_research.md)；低分项设计深化见 [低分项设计加固](design-hardening.md)；合理性与过度设计复核见 [设计复核](design-review.md)；开发与验收门禁见 [开发规范](../engineering/development-standards.md)、[验收标准](../engineering/acceptance-standard.md)。

本轮精炼原则与可复用提示词见 [精炼设计提示词](../engineering/lean-design-prompt.md)。正常查询/命令/已读直接执行，正常 WS 直接合并展示；重试、同步、补偿、Worker 按具体故障和责任引入，不能成为所有操作的模板。

桌面首选Electron包装React单SPA，Windows预览与微信式原创现代UI见 [桌面合同](../engineering/desktop-ui-design-contract.md)。受控IPC/本地加载/Node隔离不改变Rust数据owner，preview不等于生产签名或完整业务。

## 1. 目标与边界

目标不是“组件越多越微服务”，而是让以下能力在故障和增长下仍然成立：

- 大量并发 WebSocket 连接，可水平增加接入节点。
- 高并发消息写入，热点群不会拖垮整个系统。
- 消息持久化、幂等、顺序和断线恢复可证明。
- 新服务或独立团队可以按业务域发布，不共享业务数据库表。
- 单个节点、NATS 节点、Redis 节点、数据库主节点或异步 Worker 故障时，不永久丢失已提交状态。
- 可以通过增加无状态副本、按房间分片、按领域拆服务来扩展，而不是不断加全局锁。

本轮范围仍为身份权限、好友群组、聊天、动态、文件、通知和通话信令；AI 面试不在范围。大规模、跨区域和多活方案是演进目标，不要求第一版全部启用。

### 核心原则

1. **PostgreSQL 是业务事实源，NATS JetStream 是可重放的传输层。**
2. **实时推送是加速路径，增量同步是正确性路径。**
3. **聊天核心按房间保持单逻辑写入顺序；不要把全局顺序当作所有房间的顺序。**
4. **每个业务域独立拥有数据库、迁移和发布周期；只为真实事件/后台职责建立 Outbox、Inbox、Worker。**
5. **跨服务不做分布式事务；持久事实发布用本地事务 + Outbox，实际持久业务消费者用 Inbox；补偿只解决明确的跨域副作用。**
6. **连接网关和在线路由不具备业务真相，只维护派生连接状态。**
7. **失败要有明确语义和责任；输入/权限/冲突不重试，结果未知不盲目重发，真实持久任务才有界恢复；不能静默丢弃不可恢复状态。**

## 2. 目标逻辑拓扑

```mermaid
flowchart TB
    CLIENT[Electron + React SPA / 后续移动端] --> LB[TLS 负载均衡与限流]
    LB --> ID[Identity API]
    LB --> COL[Collaboration API]
    LB --> SOC[Social API]
    LB --> FIL[Files API]
    LB --> NOT[Notifications API]
    LB --> GW[Realtime Gateway]
    GW -->|发送聊天命令| COL
    GW -->|短期连接票据校验| ID
    GW -->|在线租约| REDIS[(Redis 集群)]
    GW -->|本地连接状态| WSSTATE[(节点内存)]
    COL --> CDB[(Collaboration PostgreSQL 主库/副本)]
    ID --> IDB[(Identity PostgreSQL)]
    SOC --> SDB[(Social PostgreSQL)]
    FIL --> FDB[(Files PostgreSQL)] --> OBJ[(MinIO 集群)]
    NOT --> NDB[(Notifications PostgreSQL)]
    CDB --> CW[Collaboration Outbox Worker]
    SDB --> SW[Social Outbox Worker]
    IDB --> IW[Identity Outbox Worker]
    FDB --> FW[Files Outbox Worker]
    NDB --> NW[Notifications Outbox Worker]
    CW --> JS[NATS JetStream 业务事件集群]
    SW --> JS
    IW --> JS
    FW --> JS
    NW --> JS
    JS --> RTR[Realtime Router Worker]
    JS --> NCONS[Notifications Inbox Worker]
    JS --> SCons[Social 投影消费者]
    JS --> FCons[Files 对账消费者]
    RTR -->|查询成员投影和权限版本| CPRJ[Router 本地/Redis 成员投影]
    RTR -->|节点专用 subject| CORE[Core NATS 集群]
    CORE --> GW
    GW --> CLIENT
    NOT --> PROVIDERS[APNs / FCM / 邮件 / 短信]
```

图中的 NATS 服务端可以同时启用 Core NATS 和 JetStream，但逻辑上严格分开：

- **JetStream Stream**：持久业务事件，用于多服务消费、重试、重放。
- **Core NATS subject**：节点瞬时推送，可丢失，不进入 Stream；节点离线时由同步恢复。

## 3. 服务职责、数据所有权与扩容轴

| 服务 | 权威职责 | 不应承担 | 主要扩容方式 |
| --- | --- | --- | --- |
| **Identity** | 账号、会话、Token、资料、角色/功能权限、全局参数 | 房间成员权限、消息存储 | 无状态 HTTP 副本 + PostgreSQL 读副本 |
| **Collaboration** | 好友、群、成员、房间、消息、会话、已读、撤回、同步日志、聊天 Outbox | 连接管理、消息推送路由、文件对象存储 | API 副本；Outbox Worker 副本；按 `room_id` 或房间分片演进 |
| **Social** | 动态、评论、点赞、动态可见性 | 好友关系事实、聊天未读 | HTTP 副本、读副本、投影消费者 |
| **Files** | 上传会话、文件元数据、引用预留/绑定、MinIO 适配 | 房间访问控制、聊天权限 | 无状态上传 API、Worker、对象存储扩容 |
| **Notifications** | 系统提醒、通知已读、邮件短信任务和供应商结果 | 聊天未读、好友业务事实 | 无状态 API + 独立 Worker；按积压扩容 |
| **Realtime** | WebSocket 连接、心跳、协议解析、连接级出站过滤、在线租约、**Router Worker**、RTC 信令转发 | 持久化消息、群成员权威数据 | Gateway 按连接数扩容；Router 按事件扇出/路由延迟扩容 |

### 重要边界

- Collaboration 内的好友、群、成员和消息保持同域，发送消息、权限复验、房间序号和会话状态可在一笔 PostgreSQL 事务内完成。
- Realtime 不拥有业务表，不保存权威成员/消息；Router 可以消费成员投影，但不能修改 Collaboration 数据。
- 好友审批、踢人、退群由 Collaboration 执行；路由只根据结果和事件调整投递。
- Files 不决定用户是否能访问房间；房间资源方签发短期授权凭证，Files 验证凭证。
- Notifications 的“通知已读”和 Collaboration 的“聊天已读”是两个不同状态。

## 4. 核心链路设计

### 4.1 消息写入：保持单房间事务顺序

```text
React 生成稳定 client_msg_id 并写入本地待发队列
  ↓
Realtime Gateway 验证会话和短时连接票据
  ↓
Collaboration API 在事务外完成身份/文件预留等预检
  ↓
PostgreSQL 事务：
  锁 room（固定顺序）
  → 查本发送者原幂等记录；匹配返回原最小 ACK，异内容冲突
  → 新键才锁成员/权限状态并复验
  → 分配 room_seq
  → 写消息、必要的会话状态
  → 写房间变更日志（必要用户控制变化另记，不逐成员复制每条消息）
  → 写 Outbox
  ↓
提交成功 → 返回 persisted ACK
  ↓
Outbox Worker 发布 NATS JetStream
  ↓
Realtime Router 消费业务事件
  ↓
Core NATS 节点下发 → Realtime Gateway → 客户端
```

约束：

- `persisted` 表示 PostgreSQL 已提交；不等于在线送达或已读。
- 重试复用同一个 `client_msg_id`；相同键不同内容返回冲突，不产生第二条消息。
- 同一房间的发送、踢人、禁言、退群、解散共享统一锁协议；锁内不触发外部网络调用。
- 同一时刻只允许一个逻辑房间写入者，避免多个节点各自分配序号；分布式扩容以房间为分片单位。
- 发送成功不等待在线推送；接收端离线、节点重启或 NATS 临时不可用都不影响消息已提交状态。
- 正常发送只执行一次；ACK 丢失/未知结果的再次发送复用原键，消息记录保留不可变原请求指纹与原 ACK，编辑/撤回不改变幂等比较依据。返回本人原确认不等于新发送，不携带房间正文，不绕过身份撤销。
- 普通资料/房间/成员命令没有默认重试、通用幂等表或补偿任务；正常已读一次单调更新。成员条件操作用期望 epoch/版本，防止旧移除作用于新重入，不为了该场景预建统一操作账本。

### 4.2 投递：Router 的收件人解析和权限版本

Router 不应假设“Redis 中存在租约”就等于“用户有权限接收消息”。建议流程：

1. Router 从 JetStream 持久消费者读取消息事件，事件至少包含 `room_id`、`room_seq`、`message_id`、`event_id`、`schema_version`、`room_acl_version`。
2. 从成员投影（或房间成员快照）得到当前成员 ID；投影更新由 Collaboration 的成员变更事件驱动，由 Realtime projector 角色消费并以 `acl_version` 版本 CAS 写入 Realtime 自有 Redis 投影，所有 Router 读取同一版本化投影。
3. 从 Redis 批量读取成员的多设备连接租约，按 `node_id` 聚合，避免逐成员逐设备往返。
4. 新消息以写入时的新 ACL 排除已移除成员；缓存缺失/过期/版本不满足则回源，失败放弃正文。收件人按原消息 room_seq 与目标 membership epoch/可见区间筛选，更新/撤回不能因 mutation 很新而把加入前正文投给新成员。
5. 通过 Core NATS 节点 subject 下发；Gateway 校验目标用户/设备/连接代次及已知失效版本，发现撤销丢弃无权队列项，不复制业务授权事实。
6. Gateway 遇到慢客户端或有界队列满时，按策略断开或降级，客户端重连后按 `room_seq`/同步游标补齐。

Router 对 JetStream 的 ACK 表示本轮节点路由尝试已结束（发布到节点 subject 或按策略失败），不等待 Gateway/客户端送达 ACK；Core NATS 瞬时消息丢失由 `/sync` 恢复，失败/毒消息有重试预算、失败记录和死信，不能无限重试或阻塞整个 consumer。

成员投影必须明确：

- 快照/初始水位；
- 增量事件及 `membership_epoch`/`room_acl_version`；
- 投影重建和回源（Redis 缺失/版本不匹配时回源 Collaboration 内部快照并带 TTL，回源失败则 fail-closed 放弃实时推送）；
- 多个 projector/多 Router 的版本竞争（旧版本不得覆盖新版本）；
- 大房间投影如何压缩；
- 权限撤销后 Router/Gateway 的失效窗口。

P1 部署基线是单 Router（Gateway 可多实例），使用带 `room_acl_version` 的成员缓存 + Collaboration 快照回源；上述 projector/共享投影/CAS 是**多 Router 扩容阶段**的必需设计，若 P1 阶段就部署多 Router 则必须在 P1 补齐，不能假设单个 durable consumer 能让所有 Router 收到成员变更。

旧消息撤销前提交、撤销后到达不自动等同于撤销后新消息泄露；已经授权进入在途的范围/最大窗口须在对应实现前明确，发现失效即丢弃，不承诺追回已发送字节。新消息、当前读取和新成员历史可见性不得因此放宽。默认不建设同步撤销屏障/每次 socket 写远程鉴权；更强即时撤销需求必须单独冻结并验证。

### 4.3 投递策略按群规模分档

| 规模 | 策略 | 原因 |
| --- | --- | --- |
| 私聊/小群 | 可生成完整消息并推送在线目标 | 目标少，延迟低 |
| 中群 | 按节点聚合目标设备，批量读取租约和投递 | 减少 Redis、Gateway 和 socket 写入次数 |
| 大群 | 只推送轻量“新消息/seq”或房间变更信号，客户端按 `room_seq` 增量拉取 | 避免每消息逐成员复制、逐设备写放大 |
| 超大热门群 | Router 维护房间兴趣/节点订阅或专门分片；客户端只拉变更，必要时使用专门热点房间分片 | 保护消息写入、事件总线和连接节点 |

首版不预设“大群”具体人数；阈值由实际消息速率、群规模、在线比例、节点数和压测结果确定。

### 4.4 多设备、多节点与 Presence

- Redis 保存 `(user_id, device_id, connection_id, node_id, expires_at)` 租约；断线只删除对应连接，不能覆盖用户其他设备或其他节点。
- Gateway 心跳续租；节点优雅退出时停止接入、等待在途任务、清理节点租约；崩溃节点依赖 TTL 过期。
- 路由故障或租约过期时，消息仍可由数据库同步恢复；Presence 不是消息事实。
- 发送消息不依赖 Redis 可用；Redis 故障时允许暂缓实时推送/在线展示降级，但已提交消息必须可补拉。
- Gateway 每连接有界队列同时限制消息数与待写字节数，writer task 独占 socket；设置写超时、连接/用户/频道限制和慢客户端断开指标。共享 NATS/Redis 客户端，禁止每连接创建订阅连接。
- 节点只清理由本节点/本 generation 持有的租约，不按 region 清空共享状态；旧路由/旧连接以 epoch/TTL 失效。

### 4.5 同步是独立校准旁路，不是正常消息的包装

正常链路是“WS 正式事件 → 按实体版本合并 → 展示”，不逐条再调用 HTTP 同步。`room_seq` 是创建顺序、房间 mutation cursor 是变化进度、用户 control cursor 是目录/控制进度；用户级已读和设备 delivered 与这三者分开。P1 总 token 只封装用户控制水位及身份/协议绑定，不携带 per-room cursor；Notifications 真正进入后才组合其水位。

对外入口为 `GET /v1/sync?since=<opaque_token>&limit=...`，P1 Realtime 仅认证并对接 Collaboration，返回控制变化、全部可见房间摘要分页、独立分页信息和 reset 范围，不预建多服务聚合引擎。

- 一轮从主库捕获已提交控制上界 H，控制页读 `(old,H]`，摘要以稳定 room_id 枚举。控制页/摘要页均完成并版本合并后才提交 H；中间失败保留原 token，不把第一页当全目录。
- H 不代表跨页原子快照。普通摘要可以观察 H 后状态，后续控制重放按成员 epoch/同 epoch 版本合并；旧移除不能清掉新重入，旧摘要不能复活已移除成员。增量扫描不以单页缺席代替删除 tombstone。无跨 HTTP 页长事务。
- 目录与房间内容进度独立：未打开房间可 dirty/失效缓存后按需加载，不必先镜像所有历史。正常 WS 只更新 UI，不据此跳高连续 HTTP 房间变更进度。
- 恢复读复用既有消息接口的 `after_change` 模式和 `room_events`：固定本轮房间上界，扫描位置决定 next/has_more，返回最新实体或 tombstone；过滤/空页也可能推进，每页校验权限、epoch、保留 floor。初始空缓存的历史与基线同一短快照，后续历史页不跳进度。
- 首次/重连/缺口/过期、网络恢复/页面重新活跃才按受影响范围校准。Core NATS 可静默漏最后事件，所以另有独立、带抖动、分批且预算有界的摘要校准；即使 control 不变也检查摘要。它不绑定每个动作，不拉全部正文，不无限自动重试。间隔、最大陈旧窗口/扫描耗时在专项验收前冻结。
- 客户端缓冲与补拉并发有界；超限取消本轮并保留旧进度。当前权限不允许的正文不读取/不推送；reset 重建对应投影不误删未确认待发。跨服务能力进入后才处理真实部分失败，不能返回假空。

具体协议与正常/恢复流程以 [P1 设计](core-message-skeleton-design.md) 第 4.3 节为准。连接健康不证明上游事件未丢；漏投可能导致在线视图陈旧，但不是 PostgreSQL 数据因此丢失。

### 4.6 文件与通知

- 文件上传先获得 Files 的上传会话或预签名上传地址，完成后校验对象类型/大小/安全状态，才可被引用。
- 消息引用 `file_id` 前做预留，业务事务提交后通过幂等 Outbox 确认绑定；取消、超时、删除走对账和补偿。
- 下载由房间/动态所属业务服务校验权限并签发短期、绑定用户/file/resource 的授权；预签名 URL 有明确撤销窗口，要求立即撤销则走代理下载。
- Notifications 消费业务事件生成通知，发送邮件/短信由自身 Worker 执行；供应商调用不放进业务数据库事务中。

### 4.7 RTC

- 呼叫业务状态、房间权限和参与者授权归 Collaboration。
- Realtime 转发信令，并负责连接级推送；媒体流不经过业务后端。
- 一对一/小规模先验证 P2P + TURN；多人媒体在实测后选择 SFU（如 LiveKit）；不把信令可用等同于媒体系统完整。

## 5. 高并发与高可用设计

### 5.1 无状态/有状态组件的拆分

| 组件 | 有状态内容 | 扩容 | 故障处理 |
| --- | --- | --- | --- |
| API 服务 | 数据库连接池、配置 | 水平增加副本 | 负载均衡摘除；客户端幂等重试 |
| Gateway | WebSocket 连接、发送队列、计时器 | 按并发连接数和出站流量扩容 | 客户端重连其他节点，重新同步 |
| Router | 消费者位点由 JetStream 管理；本地成员投影可重建 | 按事件处理速率和扇出扩容 | JetStream redelivery / 重新拉取；幂等 |
| Worker | 本地业务任务；任务状态有数据库/Outbox/Inbox | 按积压和延迟扩容 | lease 到期接管；fencing token 防止旧 Worker 覆盖 |
| PostgreSQL | 业务数据 | 主从复制、读副本、按域/房间分片 | 主库故障切换；客户端重试同一幂等键 |
| NATS JetStream | Stream 和消费者状态 | 集群节点/Stream 副本；按域拆 Stream | 节点失联由集群复制恢复；保留和重放周期需验证 |
| Redis | 租约、缓存、限流计数 | Cluster/Sentinel 或托管 HA | 丢失后可重建；不能永久阻断已提交消息恢复 |
| MinIO | 对象及元数据 | 分布式节点、副本/纠删码、生命周期 | 对象备份与重试；业务消息不因图片暂时不可用而失败 |

### 5.2 数据库扩展策略

**首期生产：**

- 每个业务服务独立 database/role，先共享 HA PostgreSQL 集群；关键 Collaboration 可独立集群以缩小故障域。
- 主库写，P1 权限、同步与恢复先读主库；启用读副本后才承担合适历史/读多查询，并验证目标水位未追平时的回源/未完成语义，不能用空结果证明恢复完成。
- 消息首版单表或按时间分区，保持 `(room_id, room_seq)` 和幂等唯一约束。
- Outbox、Inbox、同步日志有索引、清理策略和独立生命周期，不能无限增长。P1 先使用简单索引 + 轮询/租约；按时间/状态分区、LISTEN/NOTIFY 唤醒和专门归档任务在增长/轮询开销实测后再引入。
- 消息写入不更新每个成员的会话/未读行：房间行保存 `last_seq`/最后消息摘要，成员行保存用户级 `last_read_seq` 与可见边界；会话列表通过房间摘要/成员索引和按需缓存投影读取，避免每条群消息 O(成员数) 的写放大。

**规模增长后：**

1. 消息表按时间/房间分区，归档到冷存储，按保留期清理；分区唯一约束必须包含分区键。
2. Collaboration 按 `room_id` 分片：房间、成员、消息和房间 Outbox 同分片，路由按房间目录定位；不跨分片做消息事务。
3. 用户跨房间列表通过房间目录/查询副本或受控扇出获取；避免把全局用户表与大消息表反复 JOIN。
4. 超大热点房间拥有独立分片/写入所有者；是否需要专门 sequencer 服务必须基于实测，不能把单行锁问题直接转化为新的分布式一致性问题。
5. 读副本不承担写前校验；跨服务无跨库 JOIN/外键。

### 5.3 关键故障矩阵

| 故障 | 行为与恢复 |
| --- | --- |
| Gateway 节点崩溃 | 客户端重连其他节点；租约过期；在线推送暂时缺失，客户端通过同步补拉 |
| Router 崩溃 | JetStream 消息未 ACK 后重投递；成员投影可重建；不丢已提交业务状态 |
| Worker 崩溃 | Outbox/Inbox lease 到期由其他 Worker 接管；重复投递由业务幂等吸收 |
| NATS JetStream 节点/集群故障 | Outbox 保留未发布任务并重试；已发布状态根据发布确认和源事件对账；恢复后重放 |
| Redis 故障 | 暂停或降级在线推送/在线状态；HTTP 消息写入与持久化继续；客户端同步恢复 |
| PostgreSQL 主库故障 | 通过 HA 故障切换恢复写；客户端重试同 `client_msg_id`；RPO/RTO 按部署级别明确 |
| MinIO 故障 | 图片/附件上传下载重试或降级；文本聊天继续；Files 元数据/reference 对账 |
| 通知供应商故障 | Notifications Worker 重试、退避、记录供应商结果；不影响聊天 |
| 网络分区 | 依赖数据库主库和 NATS 集群的 quorum，不使用多主无协调写入；Redis 租约过期后丢弃陈旧路由 |
| 慢客户端 | Gateway 有界队列、限流、断开；不做静默丢弃；重连后补拉 |

### 5.4 背压与过载保护

- Gateway 每连接有界出站队列，设连接数、消息大小、速率和空闲超时上限；队列满按策略断开慢连接。
- Router 批处理事件；按群规模和目标节点聚合；异步并发有上限，JetStream pull consumer 控制拉取速度。
- Collaboration 限制事务长度和并发连接池；热点房间不能靠增加 API 副本解决行锁串行化。
- 入口层限流、认证失败限速、租户/用户级配额、缓慢上传保护。
- 关键操作超时、取消和降级有明确语义；不能把“超时”当成“失败且未发生”。

## 6. 事件总线与消息语义

### 6.1 NATS 建议配置原则

- **业务 Stream**：Limits 保留（时间/字节/消息数），实际保留期与重放窗口由 SLO 和故障演练决定；多服务广播不能直接使用单消费者 WorkQueue 保留策略。
- **Stream 划分**：至少按领域/优先级分离（Collaboration 消息高吞吐、Identity 低频、Notifications、Files、Social）；具体名称和 subject 过滤规则在 P0 冻结，不按用户/连接创建 Stream。
- **Durable Consumer**：`notifications`、`realtime-router`、`social-friends-projection`、`files-reference-reconciler` 等各自独立；同服务多副本共享同一 consumer 分担处理。
- **ACK**：产生持久业务结果的消费者把 Inbox 唯一 event_id、业务变更和自身必要 Outbox 提交后再 ACK。纯 Router 按第 4.2 节的路由尝试语义 ACK，不建无业务职责的 Inbox。毒消息先持久记录失败/等待 DLQ publish ack，再确认原事件；转移失败保留原事件，MaxDeliver 不等于自动 DLQ，重复记录按原 event_id 关联。
- **发布确认与重试**：Outbox Worker 等待 JetStream publish ack 后才标记 `published`；失败重试，lease 到期接管，使用 fencing token 防止旧 Worker 覆盖状态。
- **顺序**：JetStream 顺序不代替业务顺序；`room_seq` 与聚合版本负责业务排序，消费者能检测乱序/缺口。多 Worker 并发发布时不能假设同一房间事件天然有序。
- **Payload**：只放必要 ID/版本/摘要及用于直接展示的受控小消息正文；附件字节在 MinIO，大对象不入 JetStream。协议版本、创建 seq、实体 version 和 ACL/cursor 各有作用域，不通用比较，检查最大消息大小与敏感日志脱敏。
- **Core NATS**：只承载节点推送和短期请求响应，不持久化，不承担离线队列。

### 6.2 幂等与不变量

- 消息幂等键：`(room_id, sender_id, client_msg_id)`；相同键不同内容冲突。
- 消费幂等：`(consumer, event_id)` Inbox 唯一约束。
- Outbox：业务数据、变更日志、事件记录同事务；投递至少一次，端到端不承诺 exactly-once。
- 已读：`last_read_seq` 单调；不能越过最新消息或成员可见边界。
- 读状态/送达/同步游标分离：`last_read_seq` 是用户级已读位置；设备连接 ACK 是投递确认；同步游标独立。新成员/清除历史/保留裁剪遵循可见性 floor。
- 权限：成员和权限变更有版本/epoch；多个入口（HTTP/WS/路由/同步）使用同一授权规则。
- 清理/归档不能删除未确认引用或破坏恢复游标；游标过期有 `reset_required`。

## 7. 安全设计

详细控制项、令牌取舍与验证矩阵见 [低分项设计加固](design-hardening.md)。生产设计必须满足：

1. **身份与会话**：P1 使用 opaque access token + Identity 会话验证/受控短时缓存，刷新令牌为 opaque、轮换并检测重用；会话/设备撤销由 Identity 权威，P1 通过 WS 握手/心跳/HTTP 验证在冻结窗口发现撤销（P1 无 Identity Outbox/Worker，不依赖事件推送）。签名短令牌/本地验签是 G3 可选优化，只有在实测瓶颈且撤销方案完整时引入。P0 冻结令牌 TTL、撤销生效 SLA 和缓存失效规则，不能提供“看似立即撤销、实际长期有效”的承诺。
2. **WebSocket 票据**：HTTPS 获取的一次性短票据，绑定用户/设备/会话，原子消费；长期 token 不放 URL，短票据 query 也在代理/应用/trace 中脱敏，Origin 允许列表明确；验证/升级失败释放任务和已预留配额，不创建业务连接租约（预认证防滥用限制仍生效）。
3. **服务间认证**：Edge 到服务使用 TLS；内部 caller 允许列表和可信 AuthContext 来源明确，有服务凭证不等于可声明任意 actor；清理伪造身份头。会话缓存失败不无限续期，refresh 结果未知按明确重新认证或安全恢复合同处理，不默认旧 token 宽限重试。生产按威胁模型启用 mTLS，内部直连不能绕过权限。
4. **数据库权限**：每个服务独立角色和 database，API 与迁移角色分离；禁止跨服务表访问；生产凭据由密钥系统下发。
5. **NATS/Redis 权限**：按服务账号限制 subject 发布/订阅；节点 subject 只有 Router 可发、对应 Gateway 可收；Redis 限制网络和命令/命名空间；服务间事件必须验证发布者身份和租户/主体作用域。
6. **租户与资源授权**：查询、缓存键、事件、日志、文件对象和审计必须带租户/组织作用域；跨租户访问失败并有测试；成员/角色/ACL 版本由业务服务权威，Realtime 只持有带版本的投影。
7. **文件与输入安全**：上传类型/大小/配额校验、异步病毒扫描、对象不可变或版本化、短期签名下载、引用权限撤销规则；严格 JSON/Markdown 与输出转义、WebSocket Origin 校验、URL 预览 SSRF 防护；不信任客户端 MIME 和任意 URL。
8. **反滥用与审计**：入口/登录/连接/消息/群发/文件限流和配额；登录、会话撤销、成员/角色/权限变化、删除/导出/管理操作、机器人/Webhook 进入不可被普通日志清理吞掉的审计记录，含 actor/tenant/target/action/result/request_id；不记录令牌和完整敏感正文。
9. **隐私与合规**：传输加密、数据库/备份加密、日志脱敏、通知内容最小化、删除与保留策略；若需要 E2EE，必须单独设计密钥与搜索能力，不在首期默认承诺。
10. **分阶段**：P1 只保证用户/会话/设备作用域、不可伪造上下文、基础安全事件和核心观测；完整组织/租户隔离、mTLS、完整审计平台、SLO/运行手册是 G2/G3 或对应能力进入时的验收项，不能阻塞 P1 核心闭环。详见 [设计复核](design-review.md)。

## 8. 可观测性、容量规划与可靠性验证

### 8.1 指标与追踪

- 接入：WS 连接数、握手成功率、认证延迟、连接/消息速率、每连接出站队列深度、慢客户端断开数。
- 消息：`persisted` ACK P50/P95/P99、消息提交、重复/冲突、房间锁等待、Outbox 年龄、JetStream 发布延迟、consumer lag、ack pending、重投递数。
- 路由：Router 事件处理速率、成员投影版本滞后、Redis 批量查询延迟、Core NATS 节点投递失败、按群规模的扇出量。
- 数据：PG 主从延迟、连接池使用、慢查询、复制状态、存储增长、备份成功；Redis 内存/驱逐；NATS Stream 字节/副本状态；MinIO 对象错误率。
- 同步：客户端补拉次数、缺口检测、`reset_required` 比例、同步耗时、缓存命中。
- 安全/审计：认证失败、票据重放、限流/越权拒绝、会话撤销传播延迟、审计记录失败；按用户/设备/IP/租户维度限制高基数指标。
- 全链路：请求/消息/任务带 `trace_id`、`request_id`、`event_id`、`room_id`、`message_id`；日志结构化脱敏，不打印敏感正文和 token；HTTP/WS/JetStream/Core NATS 的追踪上下文要能关联。

### 8.2 SLO 先决策再压测

不建议在未压测前承诺“百万并发”或固定毫秒数。至少为以下指标定义目标：

| 指标 | 目标类型 |
| --- | --- |
| 消息持久化延迟 | P95/P99 |
| 在线端到端投递延迟 | P95/P99，按私聊/群聊分别统计 |
| 断线重连到可读状态恢复时间 | P95/P99 |
| Outbox 发布延迟与 consumer lag | 最大值/分位数 + 告警阈值 |
| 提交后数据丢失量 | 在明确故障场景下为 0 或不超过 RPO |
| 服务可用性 | 分服务 SLO，配合错误预算 |

告警必须有负责人、阈值依据和运行手册入口；至少覆盖 Outbox 积压、JetStream consumer lag、ACK 延迟/错误率、连接洪峰、慢客户端、Redis 租约异常、PG 锁/连接耗尽、同步失败率、认证/越权异常、备份恢复失败。SLO 在压测和监控基线后再冻结，未测试不得宣称达标。

### 8.3 容量估算方法

先收集真实输入：峰值在线连接、DAU/MAU、消息发送峰值、平均/P95 消息体积、平均/最大群规模、在线比例、附件比例、历史保留期、读/写比、推送量。然后通过压测得出单实例安全容量，再按余量计算：

```text
Gateway 节点数 ≈ 峰值并发连接 / 单节点压测安全连接数 × 余量
Router 节点数 ≈ 路由事件峰值 / 单节点安全处理速率 × 余量
消息分片数 ≈ 房间写入峰值 / 单分片安全写入吞吐 × 余量
JetStream 存储 ≈ 事件字节速率 × 保留时间 × 副本数 × 余量
PG 连接预算 = 所有服务实例连接池之和 + Worker + 运维通道，必须留出故障切换余量
```

同时考虑热点而非只看平均：单房间写入峰值、万人大群在线扇出、单个用户设备数、单节点连接数分布。所有数字通过压测/监控修正。

### 8.4 必须执行的故障演练

- 同一 `client_msg_id` 并发提交、ACK 丢失、超时重试。
- Outbox Worker 在发布成功前后崩溃、lease 过期接管。
- JetStream 节点重启/不可用/流积压、消费者重投递、毒消息。
- Gateway 节点崩溃、Router 崩溃、Redis 失效、Core NATS 节点失联。
- PostgreSQL 主库切换、只读副本延迟。
- 并发发送与踢人/禁言/解散；踢人后的在途推送和重连同步。
- 离线期间新群、撤回、成员变更、通知变化。
- 慢客户端、连接洪峰、文件上传洪峰、通知供应商超时。

## 9. 多区域与灾备演进

初始生产建议先做**单区域多可用区**：

- API/Gateway/Router 多 AZ 副本；
- PostgreSQL HA + WAL 备份，读副本可选跨 AZ；
- NATS JetStream 3 节点/多 AZ 持久卷；
- Redis HA；
- MinIO 多副本/纠删码与跨 AZ；
- 明确 RPO/RTO 和演练恢复，不把“部署了两份”当作恢复验证。

跨区域按阶段演进：

1. **跨区域备份/灾备**：异步复制备份、恢复演练，明确 RPO/RTO；跨区域写不承诺低延迟。
2. **按用户/租户/房间 Cell 化**：每个 Cell 是一套完整服务与数据，房间/用户路由到 Cell；只对跨 Cell 关系做有限查询/事件同步，避免全局时钟和全局锁。
3. **多活**：只有在业务明确需要、跨区延迟和冲突已经可接受时再做；聊天按房间归属单写 Cell 是更可控的模型，不能把同一房间无协调多主写入当作默认方案。

## 10. 与当前基线的主要差距与落地顺序

| 差距 | 建议动作 | 优先级 |
| --- | --- | --- |
| 在线路由归属已调整为 Realtime Router Worker | P1 按该边界实现 Gateway/Router，并确保 Collaboration 只发布业务事实；补齐成员投影/版本与 Router 消费 ACK 语义 | P0/P1 |
| Router 的成员/权限来源未协议化 | 定义成员投影、`membership_epoch`/`room_acl_version`、版本落后策略 | P0 |
| 读/未读、设备送达和同步游标语义需冻结 | 明确用户级 `last_read_seq`、设备 delivered、独立同步日志 cursor，以及加入/清除/保留可见性 floor | P0 |
| 正常动作与恢复职责混杂 | 正常查询/写入/已读/WS 直接执行；总 token 仅控制水位，房间变更进度独立、实际恢复按需触发 | P0/P1 |
| NATS 只有原则，缺 Stream/consumer 规格 | 冻结领域 Stream、subject 过滤、保留、重试、失败表/死信、Core NATS 节点 subject | P0 |
| 大群 fanout 未定量分档 | 小群推送；大群轻量信号 + 拉取；压测后确定阈值 | P1/P5 |
| 生产部署/HA/安全/观测仍是原则 | 补齐 Compose/部署模板、数据库角色、NATS/Redis ACL、mTLS 方案、SLO 和备份演练 | P1/P3 |
| 单机规模演进路径未明确 | 先单房间单写事务；增长后按房间分片、消息分区/归档、热点房间独立分片 | P3/P5 |

## 11. 对标结论

- **连接接入**：Stoat 的 `bonfire`、Rocket.Chat 的 `ddp-streamer`、Synapse 的 sync worker 都说明连接层应独立于业务核心；我们的 Realtime Gateway + Router 方向正确。
- **消息写入**：OpenIM 的 gateway/msgtransfer/Kafka 展示高吞吐解耦，但我们的 PostgreSQL 事务 + Outbox 更符合“提交后 ACK”的明确语义；不要为了模仿而把 ACK 提前到 MQ 写入。
- **事件分发**：Zulip 的 RabbitMQ + Tornado、OpenIM 的 Kafka、Stoat 的 RabbitMQ/Redis 都证明事件总线应独立于连接管理；项目已确定为 NATS JetStream + Core NATS，关键是按本文冻结 Stream 和故障恢复规则。
- **增量同步**：Matrix `/sync`、Zulip `last_event_id` 是生产级 IM 的强模式；client 侧只暴露一个同步接口比暴露五个服务游标更稳定。
- **服务粒度**：Mattermost、Zulip、Synapse 先保持逻辑核心，再按瓶颈拆 Worker；OpenIM、Stoat 更接近全面拆服务。同频 保留六类服务职责，但 P1 不必把所有服务都作为重集群独立上线。

## 12. 最终建议

生产级不是把“六个服务”变成“二十个服务”，而是把以下不变量做成可测试的系统：

> **房间内写入有序且可幂等、提交后状态可恢复、实时不成为唯一真相、连接和路由可以水平扩展、权限撤销不会泄漏消息、失败时能重试/重放/重建。**

这里的恢复只针对真实失败和持久职责，不要求所有失败都重试、不把每个正常操作变成同步任务。规划不等于实施/验收，生产 HA/备份/SLO/安全/回滚门禁必须在切换前完成，之后的优化不替代首次证明。

建议先把 [技术架构与实施基线](technical_architecture.md) 的 P0 协议和本文第 10 节的 P0/P1 差距落成明确契约和测试，再进行全量功能迁移和生产切换。
