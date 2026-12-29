# 同频（Syncwave）重构：技术架构与实施基线

架构基线始于 2026-12-14。工作分支为 `refactor`，实际代码入口见下文「当前源码模块」。各能力的交付状态以对应 OpenSpec 和验收证据为准。

## 1. 架构结论与范围

采用 **Electron桌面壳 + React单SPA renderer + 五个Rust业务职责 + Realtime职责 + PG/Redis/NATS/MinIO**；S1只技术入口，不一次部署全部业务。

最终所有自研业务后端与 Worker 使用 Rust；TypeScript 用于前端。入口代理、数据库、对象存储、监控和可选媒体设施使用现成产品，不要求其实现语言是 Rust。迁移期保留 Java/Vue，最终本轮业务不依赖 Java。

P1 覆盖身份和核心聊天。文件、动态、离线推送、桌面 Agent 和 RTC 按各自变更推进。RTC 业务与媒体方案见 [通话设计](../../openspec/changes/rtc-calling/design.md) 和 [Rust SFU 设计](../../openspec/changes/rtc-rust-sfu/design.md)。AI 面试与作战室属于后续范围。分布式 Actor 集群和消息手动分片需要独立设计与容量依据。

旧模块分析及数据转换见 [重构设计](migration-baseline.md)。Rust 后端与 Electron/React 桌面端位于独立目录，仓库根 Maven 工程保留 Java/Vue 迁移基线。

开源 IM 的架构对比及本方案的改进建议见 [IM 架构调研与复盘](im_architecture_research.md)；生产级目标、故障矩阵、容量与演进方案见 [生产级目标架构](production_architecture.md)。在线路由归属已按生产级方案调整到 Realtime；统一同步入口和大群 fanout 的具体实现将在协议冻结后纳入实施验收。

精炼原则见 [精炼设计提示词](../engineering/lean-design-prompt.md) 和 [P1 设计](core-message-skeleton-design.md)：正常查询/命令/已读一次执行，正常 WS 合并即展示；自动重试、补偿、同步只解决明确失败和持久责任，不作为统一包装。

## 当前源码模块

| 代码入口 | 职责 |
| --- | --- |
| [Identity](../../syncwave-rust/services/identity) | 账号、凭据、设备、会话、用户资料和个人设置。 |
| [Collaboration](../../syncwave-rust/services/collaboration) | 联系人、好友、黑名单、群和成员、会话、消息、搜索、已读、同步，以及通话状态、席位、媒体授权和摘要。 |
| [Files](../../syncwave-rust/services/files) | 上传会话、对象校验、媒体元数据、引用和回收、公共表情包。聊天和动态分别决定自身资源的访问资格。 |
| [Social](../../syncwave-rust/services/social) | 朋友圈动态、封面、点赞、评论和可见性。需要的好友关系由 Collaboration 提供。 |
| [Notifications](../../syncwave-rust/services/notifications) | 设备推送令牌、离线推送意图、派发任务、供应商适配和投递结果。 |
| [Realtime](../../syncwave-rust/services/realtime) | WebSocket、在线租约、消息和呼叫事件投递。在线状态是派生数据。 |
| [Rust SFU](../../syncwave-rust/media/sfu) 与 [加固 Go SFU](../../syncwave-rust/deploy/rtc-livekit) | 媒体端信令、连接、订阅和转发。Go 是当前验证基准，Rust 的替换条件单独验收。 |
| [Platform](../../syncwave-rust/crates/platform) | 服务配置、启停、健康检查、ID、观测和共享协议类型。 |
| [Electron Main/Preload](../../syncwave-web/electron) | 桌面进程、IPC、受控网络出口、文件和媒体权限、本地 Agent 运行与存储。 |
| [React renderer](../../syncwave-web/src) | 工作区装配、用户交互、正式查询缓存、本地交互状态和 RTC/WebRTC 会话。 |
| [开发基础设施](../../syncwave-rust/deploy/compose) | PostgreSQL、Redis、NATS 和 MinIO。各服务的运行配置和入口由各自清单定义。 |
| [遗留 Maven 工程](../../pom.xml) 与 [Vue 前端](../../dev-sphere-frontend-main) | Java/Vue 迁移基线。Maven 与 Rust workspace 分别构建。 |

Rust workspace 的 package 和二进制入口以 [Cargo 清单](../../syncwave-rust/Cargo.toml) 及各成员清单为准。五个持久业务服务各有独立数据库、迁移和本服务的运行角色。

## 2. 技术栈：确定项与待验证项

| 层次 | 决策 | 职责与限制 |
| --- | --- | --- |
| 桌面前端 | Electron + React/TypeScript/Vite/Router | Windows预览、本地打包加载、单SPA；Main/Preload隔离，浏览器开发不替代桌面验收 |
| UI | Tailwind CSS + shadcn/ui | 唯一主组件体系，源码自维护，统一设计 token |
| 数据与状态 | TanStack Query + Zustand | 正式业务缓存与本地交互状态分离 |
| Rust 运行与接口 | Tokio、Axum、Tower、Serde | HTTP/WSS、协议、限流、超时和背压 |
| 数据访问 | SQLx + PostgreSQL | 显式 SQL、约束、短事务和独立 migrations |
| 内部客户端 | reqwest + 版本化 HTTP | 服务身份、超时与调用预算；默认一次，只有暂时失败、重复安全且有恢复需要的操作有限重试 |
| 业务事件总线 | **NATS JetStream** | 持久业务事件、独立持久消费者、重投递与有限期重放；不作为业务事实唯一来源 |
| 瞬时节点投递 | Core NATS 节点专用 subject | 可丢失的实时加速投递；不保存离线堆积，由同步恢复 |
| 在线状态 | Redis 租约 | 连接路由和 presence 为可重建派生状态 |
| 文件 | MinIO / S3 适配 | 对象存储与 Files 元数据配合 |
| 观测 | tracing + OpenTelemetry、指标与日志 | 串联请求、事件、消息与任务 |
| 本地集成 | Docker Compose | 各服务、五业务库、Redis、NATS JetStream、MinIO |

待原型验证：React Virtuoso、富文本编辑器、局部动画、RTC 媒体方案、具体基础设施产品与容量。Motion/Animate UI/Tiptap 非首期强制依赖；assistant-ui 在 AI 范围恢复前不引入。工程初始化时核验版本及许可、固定工具链与锁文件，不能沿用旧 Vue 的版本矩阵。

业务事件总线确定为 **NATS JetStream**；NATS 服务端使用 Go，属于现成基础设施，Rust 服务通过 `async-nats` 客户端接入。Redis 只承担缓存、在线租约和节点路由，不再承担业务事件总线。NATS 服务端同时运行 Core NATS 与 JetStream，但二者在协议和可靠性语义上分开：持久业务事件必须进入 JetStream，瞬时在线投递可以使用 Core NATS。

## 3. 服务与数据所有权

| 服务 | 权威业务 | 数据库 / 状态 | 本服务后台任务 |
| --- | --- | --- | --- |
| Identity | 账号、会话、用户资料、功能权限、全局参数 | `syncwave_identity` | 会话清理、身份事件发布 |
| Collaboration | 好友、群、成员、房间、消息、聊天未读/已读、呼叫业务状态 | `syncwave_collaboration` | Outbox、同步日志保留、补偿 |
| Social | 动态、点赞、评论、动态可见性 | `syncwave_social` | 事件发布、关系展示投影、计数对账 |
| Files | 上传会话、对象状态、元数据、引用预留与绑定 | `syncwave_files` + MinIO | 预留清理、引用对账、孤儿对象清理 |
| Notifications | 系统提醒、通知已读、邮件短信、供应商结果 | `syncwave_notifications` | Inbox 消费、发送任务、重试与通知事件发布 |
| Realtime | 连接、心跳、设备路由、在线状态、聊天与呼叫事件投递 | Redis 连接与路由租约 | 节点租约、过载与连接退出清理 |

好友、成员、消息同属 Collaboration，保证核心授权和消息写入可在本地事务协调。通知已读不等于聊天已读；好友审批由 Collaboration 完成，Notifications 只显示结果。

五个业务库可以先放同一 PostgreSQL 集群，独立角色、迁移与写权限。共享集群不是故障隔离或独立性能保证，需统一连接预算。禁止跨服务 SQL、跨库外键、共享业务 ORM 实体及中央 Worker 写全部业务库。

六个服务表示六类部署职责，API/Worker 副本可更多；独立镜像、配置、测试与回滚。身份服务不负责房间成员权限，Realtime 不负责保存消息。

## 4. 运行拓扑与依赖方向

```mermaid
flowchart TB
    WEB[React + shadcn/ui] --> EDGE[TLS 与入口路由]
    EDGE --> ID[Identity]
    EDGE --> COL[Collaboration]
    EDGE --> SOC[Social]
    EDGE --> FIL[Files]
    EDGE --> NOT[Notifications]
    EDGE -->|WSS| RT[Realtime]
    RT -->|认证后的聊天命令| COL
    ID --> IDDB[(Identity PG)]
    COL --> COLDB[(Collaboration PG)]
    SOC --> SOCDB[(Social PG)]
    FIL --> FILDB[(Files PG)]
    FIL --> OBJ[(MinIO)]
    NOT --> NOTDB[(Notifications PG)]
    OUT[各服务本地 Outbox Worker] --> BUS[NATS JetStream 业务事件]
    IDDB -.-> OUT
    COLDB -.-> OUT
    SOCDB -.-> OUT
    FILDB -.-> OUT
    NOTDB -.-> OUT
    BUS --> ROUTE[Realtime Router Worker]
    BUS --> CON[各业务服务独立持久消费者]
    ROUTE -->|节点专用 Core NATS subject| NODE[Core NATS 瞬时投递]
    NODE --> RT
    RT -->|租约| REDIS[(Redis 在线租约与路由)]
    ROUTE --> REDIS
    RT -->|实时加速推送| WEB
    NOT --> EXT[邮件 / 短信供应商]
```

图中 Outbox、持久消费者和在线路由代表各服务自己的进程/逻辑，不是一个跨库中央服务。在线路由作为 Realtime 的独立 Router Worker 角色，处理消息及通知的标准路由信封，不访问其他服务数据库，也不修改 Collaboration 数据。NATS JetStream 保存可重放的业务事件；Core NATS 只承载可丢失的节点实时投递，目标节点离线时由客户端同步恢复。

### 调用规则

- HTTP：查询、授权、明确命令；WSS：实时事件、发送命令、输入状态、心跳与信令。消息领域逻辑只有 Collaboration 一份，HTTP 与 WS 适配不能各自实现一套。
- 业务服务通过 Identity 契约确认身份；Realtime 提交服务身份和受验证用户上下文。浏览器提交的 uid 或任意用户头不能当身份依据。
- Collaboration/Social 在事务外向 Files 请求引用预留；下载由所属业务服务签发授权，Files 验证凭证，不回调业务服务。
- Social 对敏感好友可见动态向 Collaboration 验证关系；身份或敏感授权超时默认拒绝，不用陈旧展示投影放行。权限撤销窗口必须在协议冻结阶段明确。
- Notifications 消费业务事实，不能通过写好友、消息或成员表驱动业务流程。资料投影可最终一致，权限事实不能混用。
- 对外禁止直接访问 PG/Redis/NATS；仅上传和下载可通过受限签名地址访问对象存储。入口无需自研通用 Rust 网关。

## 5. 消息写入与投递协议

`accepted` 在 JetStream 确认接受后返回，序号 Worker 随后分配房间顺序并分发给 Push 和 Persist。Persist 在 PostgreSQL 提交后，结果查询才报告 `persisted`。设备投递、用户已读、房间同步进度分别维护。完整链路见 [消息验收计划](../engineering/im-message-pipeline-acceptance-plan.md)。

- 相同 `(room_id, sender_id, client_msg_id)` 只存一条。相同键不同内容返回冲突，接受确认丢失时复用原键核对结果。
- 幂等依据为不可变原请求指纹/原 ACK，不是编辑或撤回后的正文；合法原发送者只查询既有最小确认，新键才执行当前成员授权。身份撤销仍拒绝；正常发送一次、正常成功不重试，未知结果不生成新 ID 盲目重发。
- `message_id` 是全局身份，JSON 使用字符串；`room_seq` 是创建顺序，不是变更游标。首版单消息表，唯一约束确保序号与幂等。
- 新发送按当前房间与成员权限检查。数据库加锁时遵守统一顺序，事务内只执行本地操作。
- 成员离群再加入使用 membership epoch 与可见区间；已读只单调推进，不能超过最新消息或本成员可见边界。是否继承离群前历史由产品规则决定并验收。
- 房间计数行会串行化热点群写入；先测同房间吞吐，不以增加 API 副本掩盖这一瓶颈。首版避免逐成员更新所有未读行。

## 6. 事件可靠性与路由（NATS JetStream）

本地业务数据、变更日志和 Outbox 同事务提交。事件包含 `event_id/type/schema_version/aggregate_id/aggregate_version/occurred_at/trace_id`，版本兼容采用增加字段优先，删除与改义需升级契约。

- Outbox 任务：`pending → leased → published`，发布到 NATS JetStream 并等待持久发布确认；失败退避重试，租约到期可接管，租约带 fencing token，旧 Worker 不可覆盖新租约。任务故障进入可重放的失败记录并报警。
- `published` 只说明 JetStream 已接受该次发布，不代表下游处理完成。保留 PG 源事件，不立即删除；订阅者使用 JetStream durable consumer、持久检查点和 Inbox 接收，并保留历史重放/对账入口。业务事件 Stream 使用 Limits 保留策略，不能把多服务广播直接配置成单消费者 WorkQueue；具体保留期限、副本、容量与裁剪规则在上线前按负载确定。
- 业务消费者把 Inbox 唯一事件记录、业务变更、自身 Outbox 同事务提交，再 ACK 对应的 JetStream 消息。消费失败使用延迟 NAK 重投；超过重试上限或不可重试的消息进入应用层失败记录/死信流，保留原因与可重放入口，不能静默 ACK。外部邮件短信调用单独用任务记录；供应商不支持幂等时明确可能重复发送。
- 多 Worker 可能乱序；按聚合版本检测缺口并回查，不把“收到较新版本”当成全部中间事件已经处理。需要逐事件产生通知的消费者尤其不能跳过。
- 每个订阅服务使用自己的 durable consumer，同服务的多个实例在同一消费者内分担；不同服务不能共用同一个消费者的进度。Realtime Router Worker 使用持久消费者接收业务事件，按成员/权限投影和 Redis 租约向目标节点的专用 Core NATS subject 发瞬时通知；节点只接收自己的 subject，不参与持久业务事件广播。成员投影必须带权限版本，版本陈旧或未知时放弃实时推送并由同步恢复，不能向已撤销权限的成员发送内容。
- 路由信封必须来自认证业务发布者，目标用户与资源权限由所属业务服务确定；Realtime 的订阅与出站过滤需要携带成员/权限版本并处理撤销。身份握手或陈旧节点路由不能作为消息内容可见性的依据。撤销与已排队事件的竞态及允许窗口必须先冻结；要求更强时增加权威校验，不宣称异步失效可以即时撤销。
- 业务事件保留与节点瞬时投递分开。Core NATS 不保存离线设备副本；路由租约失效或节点瞬时通知丢失，由业务同步恢复，不得把 JetStream 的持久卷当成节点离线收件箱。
- 每连接有界队列、超时与明确关闭原因。慢连接先降载/断开，再同步恢复；不静默丢弃不可恢复的业务状态。

## 7. 首版完整同步协议

实时传输是加速路径，不是唯一正确性路径。先定义下列范围，避免假造跨库全局序号：

| 游标 / 标识 | 权威服务 | 恢复内容 |
| --- | --- | --- |
| `room_seq` | Collaboration | 新消息创建与历史 |
| 房间 mutation cursor | Collaboration | 编辑、撤回、房间与相关成员变化 |
| 用户 control cursor | Collaboration | 新房间、移除、好友申请、会话隐藏、清除历史、已读 |
| notification cursor | Notifications | 通知新增、更新、删除与已读 |
| 实体版本 / 查询校准 | Identity、Social | 资料及动态缓存重新验证，首版不承诺完整离线动态镜像 |

正常 WS 按消息实体版本合并即展示，不逐条 HTTP 同步；首次/重连/缺口/过期才按需要恢复。针对 Core NATS 不可检测漏尾部，独立有界间隔分批校准摘要，预算在对应验收前冻结，不绑定每个业务动作或每次拉全部历史。P1 仅 Collaboration，不提前实现通知聚合。

总 token 只含用户控制水位与身份/协议绑定，房间内容 cursor 独立。控制 `(old,H]` 固定，目录稳定 room_id 分页，各页完成并版本合并才提交 H；普通摘要允许看见 H 后当前态，不声称跨页原子快照。旧 epoch 移除不清新 epoch、旧 active 摘要不复活移除；单页缺席不是删除。目录完成不等于全账号历史已恢复，未打开房间可 dirty/失效后按需加载。无跨 HTTP 页长事务。

恢复复用 messages 的 `after_change` 模式与已有 room_events，固定房间目标水位，按日志扫描位置决定 next/has_more，返回最新实体/tombstone；过滤/空页也可能推进，每页验证权限、epoch、保留floor。原消息 room_seq 决定历史可见性。初始空缓存的历史/基线同一短快照，后续历史页或 WS 不能跳高已有恢复 cursor；合并成功才推进。具体见 [P1 同步合同](core-message-skeleton-design.md)。

同一日志范围使用事务内计数行锁分配顺序，计数与对应日志一并提交；多日志锁固定排序。禁止直接用 identity/nextval 最大值充当提交水位，避免低 ID 晚提交漏读。高扇出群消息只写房间日志，不给每个成员复制完整消息；必要用户控制变化单独记录。

接口返回不透明游标、分页信息、实体版本和删除 tombstone；明确保留期。过期返回 `reset_required`，客户端清理对应范围再全量校准，不能带过期游标持续重试。不同服务的游标独立推进，复合游标不代表跨服务事务快照。

## 8. 文件与音视频边界

Files 状态至少覆盖上传中、校验中、可引用、引用预留、绑定与清理；已验证的对象不可随意覆盖。客户端不能给任意 file_id 绑定资源。

引用流程：事务外预留 → 业务事务引用 → Outbox 确认绑定 → Files 幂等落库。确认延迟时预留保护对象，过期清理先对账并采用宽限期；业务失败要释放预留。引用、删除和回收具有补偿语义，不伪装成跨库原子事务。

下载凭证绑定用户、文件、资源与有效期，由资源所属服务校验权限。预签名地址存在明确撤销窗口；需要踢出后立即拒绝时走每次鉴权代理，已下载字节不能追回。

Collaboration 管理呼叫状态、房间权限和媒体席位授权。Realtime 将 `call.changed` 投递到有权接收的设备。桌面媒体客户端直接与获准的 SFU 建立媒体信令和 WebRTC 连接。RTC 的部署候选、网络路径与替换验收见 [RTC 验收计划](../engineering/rtc-acceptance-plan.md)。

## 9. 前端工程与状态分层

```text
syncwave-web/
  electron/            Main、Preload、IPC、WS、文件、RTC 权限与 Agent 运行
  src/main.tsx         React 应用入口
  src/app/             桌面工作区装配
  src/features/        auth、chat、contacts、groups、files、stickers、presence、moments、rtc、agent
  src/shared/ui/       shadcn/ui 组件源码
  src/shared/api/      IPC 契约与请求类型
  src/shared/realtime/ 实时协议
```

TanStack Query 保存正式实体和分页查询；Zustand 保存草稿、当前房间、弹窗、通话及本地待发队列。历史和 WS 更新同一份权威消息缓存，按 message_id/client_msg_id/version 合并。IndexedDB 的待发持久化按账号隔离；退出清理与是否保留草稿要明确，不能跨账号展示。

不强制 normalized 第二 store/分页引用引擎。旧 REST/refetch 不覆盖新版本/tombstone，原 ACK 只确认待发；先保存待发同 ID 再发送，刷新不换键，存储失败显式提示，退出取消旧任务且回调绑定账号 generation。浏览器同步缓冲和补拉并发有界，超限取消本轮保留旧进度，不用服务器队列满间接约束浏览器。

组件订阅最小数据范围；WS 在登录会话级管理，切换房间不重连。StrictMode、退出与刷新均验证清理。消息列表重点测试动态图片高度、向上插入、搜索定位、底部跟随、中文 IME、移动键盘和可访问性；这些不是 shadcn/ui 自动提供的 IM 能力。

## 10. Rust 工程与运维

```text
syncwave-rust/
  Cargo.toml / Cargo.lock / rust-toolchain.toml
  services/{identity,collaboration,social,files,notifications,realtime}/
    src/                按业务操作组织的实现和服务适配
    src/bin/            server；有任务时增加 worker
    migrations/         本服务数据库迁移
    tests/              契约、集成、并发与故障场景
  crates/platform/      共用运行设施与协议类型
  media/sfu/            Rust 媒体节点
  deploy/               Compose、配置示例、加固 Go 媒体节点构建
```

共享 crate 不含业务数据库实体；领域层不依赖 Axum 请求类型。OpenAPI 及 WS/事件 schema 作为兼容边界，服务可独立发布。一个 workspace 不代表必须一起升级。

Electron按 [桌面合同](../engineering/desktop-ui-design-contract.md)限制Node/IPC/导航/权限，不在Main复制业务、不关闭webSecurity绕过跨源。S2另冻结token保存/Origin/CORS/调用adapter；当前仅固定ID健康IPC和窗口控制。preview明确未签名，正式签名/自动更新/多平台后续验证。

开发先 Compose，不先引入 Kubernetes、Nacos、Service Mesh 或第二套消息系统。NATS JetStream 作为选定的业务事件总线进入 Compose，必须配置持久卷与认证；运行配置、密钥与业务参数分开，密钥不放数据库参数管理或前端构建产物。公共入口 TLS，内部服务身份至少采用受管理凭证与网络限制，生产再按威胁模型选择 mTLS。

各服务提供 liveness/readiness、优雅退出；限制 PgPool、NATS 客户端并发、Redis 连接与队列。Realtime 停接入、清租约并让客户端重连。观测请求/消息延迟、Outbox 年龄、Inbox/死信、JetStream consumer lag、ack pending、重投递、Stream 存储与副本状态、投影滞后、同步缺口、连接队列及 PG 锁等待。

上线前演练 PG 备份恢复、对象备份、NATS JetStream 流数据与消费者状态恢复、事件重放与 Redis 重建；明确 RPO/RTO。NATS 或 Redis 故障时可暂时无法推送或路由，但不能让已提交业务永久无法恢复；Outbox 应保留待发事件并重试。身份撤销依赖 Redis 的路径必须单独定义安全降级规则。

## 11. 实施计划与阶段闸门

| 阶段 | 工作 | 进入下一阶段的证据 |
| --- | --- | --- |
| P0 架构与契约 | API/WS/schema、NATS JetStream Stream/subject/durable consumer、保留与重试策略、权限与同步、数据映射、容量基线 | 核心协议、事件契约、消费与失败处置、锁规则、状态所有者与未决项明确 |
| P1 技术地基与聊天闭环 | Rust/React 骨架，Identity、Collaboration、Realtime、Outbox + NATS JetStream + 同步，shadcn 聊天原型 | 重复发送、ACK 丢失、Worker/NATS/Redis/节点重启、乱序、并发踢人、离线新群/撤回可恢复 |
| P2 功能与迁移适配 | 好友群组、文件绑定、通知 Inbox、动态权限；React 旧接口适配 | 功能回归与旧 Java 事件桥接/投影基线正确 |
| P3 数据迁移演练 | 一致性导出、ID/时区/回复映射、成员可见区间、最终水位、恢复演练 | 多轮对账及全域停写/回滚流程可执行 |
| P4 生产切换 | 先通过生产安全、HA/RPO/RTO、备份恢复、容量/SLO及迁移回滚门禁，再 fence 旧域、排空事件、最终导入和切换 | 独立有效证据与具体发布授权、单一写入口、投影/新数据对账正确 |
| P5 稳定性与优化 | 基于上线前已验证基线继续优化热点房间、长连接、慢客户端和存储 | 复验改善与容量变化；分区/大群/SFU由真实瓶颈触发，不在上线后首次验证灾备/SLO |

不设没有依据的周数或百万并发承诺。旧系统没有的同步语义只能在 Rust 闭环中验证，不能要求 React 兼容层凭空保证。

首选可演练的短停写切换；无停写要求才增加 CDC/房间所有权与桥接。禁止按用户随机切消息写入口造成同群双写。回滚必须解决切换后新增数据、序号与引用转换，不只是切回路由；提前迁移的 Social/Notifications 必须能接收旧系统事件并对账。

## 12. 实施前必须冻结的未决项

1. 成员重入的历史区间、已读/未读计数和消息删除语义。
2. Token/权限缓存失效窗口、一次性 WS 票据、敏感授权超时策略。
3. NATS JetStream Stream/subject 划分、持久消费者与 DLQ/失败记录、副本与存储配置、消息保留期限及重放窗口。
4. 游标保留与快照规模、Outbox 源事件保留、重放检查点及恢复时间。
5. 文件预留期限、引用/删除规则、下载撤销窗口及安全检查。
6. 私聊与群聊容量、实际消息尺寸、可接受 ACK/同步延迟及媒体范围。
7. 允许的停写窗口、RPO/RTO、回滚截止点、旧数据反向转换可行性。

这些是要形成测试用例与 ADR 的设计决策，不是立即引入更多服务或基础设施的理由。

只为重要取舍记录必要 ADR，普通字段/小函数不机械增加文档。按相关实现 change 冻结当前切片；未启用副本/多 Router/分片不提前做追平/projector/迁移引擎。当前规划修订不授权业务 Apply，也不宣称关键窗口、保留期限和验收环境已完成。
