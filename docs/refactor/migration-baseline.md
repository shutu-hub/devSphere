# 同频迁移基线

日期：2026-12-14；架构决策更新：2026-12-15。本文依据当前仓库的源码、Maven 配置、前端调用及 SQL 脚本梳理。

本文保留重构前的模块分析和数据迁移设计。旧版源码见 [legacy/java](https://github.com/shutu-hub/devSphere/tree/legacy/java)，源码引用固定到归档提交。当前源码、技术架构与实施状态见 [技术架构与实施基线](technical_architecture.md)。

范围：React 前端；Rust 后端；PostgreSQL 业务数据库；登录权限、即时通讯、好友群组、朋友圈、文件、通知、系统参数。**AI 面试本轮不迁移、不纳入新系统的部署依赖**；旧源码保留。作战室目前是占位页面，暂不扩展业务。

本文是设计方案，尚未执行应用构建、启动、数据库连接或性能压测。Nacos 中的实际路由和共享配置未包含在仓库中，需要实施时核对。

## 1. 当前架构与模块功能

根项目是 Maven 多模块工程：Java 17、Spring Boot 3.2.5、Spring Cloud 2023.0.1、Spring Cloud Alibaba 2023.0.1.0。README 中的部分版本与功能描述已经落后于代码。

| 现有模块 | 源码中可见的职责 | 重构归属 |
| --- | --- | --- |
| `shutu-auth` | 注册、登录、刷新和退出；第三方登录；用户、角色、菜单、部门、岗位、数据权限 | `identity` |
| `shutu-gateway` | Gateway 转发、Nacos 动态路由、跨域、接口文档聚合；未看到完整的网关鉴权过滤器实现 | 部署入口 + API 中间件 |
| `devSphere-chat` | 会话、私聊、群聊、历史记录、撤回、清除/隐藏会话；好友申请、群管理；WS、RTC 信令、SSE 通知；朋友圈 | Collaboration、Social、Notifications、Realtime |
| `shutu-module/shutu-oss` | 文件记录与上传；MinIO、本地及其他云存储适配；通过参数服务读取配置 | `files` |
| `shutu-module/shutu-message` | 短信供应商、邮件模板、发送与日志 | `notifications` 的供应商适配与后台任务 |
| `shutu-admin` | 主要是系统参数 CRUD、缓存和导入导出，附带 Actuator 依赖 | 全局参数归 Identity，特定业务参数归所属服务；监控交给观测系统 |
| `shutu-module/shutu-api` | 启动类、用户 Feign 客户端和 DTO，尚未形成独立 API 管理业务 | 暂不保留独立服务 |
| `shutu-commons` | 安全、日志、MyBatis、工具、动态数据源、文档、依赖管理 | 小型通用类型 + 明确的基础设施适配 |
| `dev-sphere-frontend-main` | Vue 3 + Vite + TypeScript + Pinia + Tailwind；聊天、动态、个人中心、通话等 | 新 React 应用 |

关键源码入口：

- [根依赖与模块](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/pom.xml)
- [登录与 Token 实现](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/shutu-auth/shutu-auth-server/src/main/java/com/shutu/service/Impl/SysUserTokenServiceImpl.java)
- [WS 接收、连接管理与路由](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/websocket/service/serviceImpl/WebSocketServiceImpl.java)
- [消息消费与落库](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/common/listener/MessageStreamListener.java)
- [历史记录、缓存与归档查询](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/service/impl/MessageServiceImpl.java)
- [前端路由](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/dev-sphere-frontend-main/src/router/index.ts)、[前端依赖](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/dev-sphere-frontend-main/package.json)
- [数据库结构](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/dev_sphere.sql)、[分表初始化](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/sharding_init.sql)

### 当前运行链路

```mermaid
flowchart LR
    V[Vue 前端] -->|HTTP| G[Spring Cloud Gateway]
    G --> A[Auth]
    G --> C[Chat HTTP]
    G --> O[OSS / 参数 / 邮件短信]
    V -->|WebSocket| N[Chat 内的 Netty]
    N --> S[Redis Stream]
    S --> L[Chat 消费者]
    L --> D[MySQL 消息 / 会话]
    L --> N
    N -->|跨节点| P[Redis Pub/Sub]
    P --> N2[其他 Netty 节点]
    C -->|SSE 通知| V
```

源码中的 Chat 是一个 Spring 业务进程，同时承载 HTTP、Netty、Stream 消费、路由和归档任务。WS 端口固定为 9000；instance1/instance2 配置只改变 HTTP 端口。前端通过 Vite 的 `/api` 与 `/ws-api` 代理分别访问 Gateway 和 Netty。不能仅凭模块名称推断它们都经过同一网关。

认证也有重要差异：当前 access/refresh Token 由随机 UUID 字符串生成，使用数据库与 Redis `sys:token:*` 保存会话；不是 README 所述的无状态 JWT。现有 BCrypt 密码可以迁移验证，不要求用户重置密码。

## 2. 重构需要修正的关键行为

| 现状 | 对设计的影响 | 证据 |
| --- | --- | --- |
| 写 Redis Stream 后立即返回 ACK，数据库尚未提交；房间不存在时消费者会直接确认并跳过 | 新 ACK 明确表示数据库提交成功；业务校验必须先于成功确认 | `WebSocketServiceImpl.sendMessage`、`MessageStreamListener.resolveRoomId` |
| 推送线程池为 16 线程、1000 队列，拒绝策略是 `DiscardPolicy` | 连接发送使用有界队列；过载必须可观察、可恢复，不能静默丢任务 | [ThreadPoolConfig](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/config/ThreadPoolConfig.java) |
| 跨节点推送使用 Redis Pub/Sub；用户位置是一个 `uid -> node` 值 | 投递依赖可重放事件；位置改为每设备/连接独立租约，覆盖多节点多端登录 | [UserLocationServiceImpl](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/service/impl/UserLocationServiceImpl.java) |
| 消费前按 `temp_id` 查重，但 SQL 只有普通索引；查询没有限定发送者与房间 | 用数据库唯一约束实现幂等；同一重试返回原消息 ID 与序号 | `MessageStreamListener.checkIdempotency`、`dev_sphere.sql` |
| 多消费者处理同一 Stream；没有独立房间序号 | 明确会话内顺序；不要把全局 ID 或消费者完成顺序当作会话顺序 | `RedisStreamConfig`、`MessageStreamListener` |
| 消息实体是自增 ID，按 `room_id % 3` 分到三个物理表；归档只有一张表 | 物理表间 ID 可能重复；单 ID 查询、归档唯一键与引用迁移需要专门处理 | [Message](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/model/entity/Message.java)、`sharding-config.yml`、SQL |
| 前端有 `ackMessage`，但 WS 分发没有 ACK/ERROR 分支 | React 客户端实现完整发送状态机、超时与同 ID 重试 | [WebSocketService](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/dev-sphere-frontend-main/src/services/WebSocketService.ts)、[chatStore](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/dev-sphere-frontend-main/src/stores/chatStore.ts) |
| 历史读取的成员关系缺失时可见下界返回 0；WS 群消息分支直接接受目标房间 ID | 发送、读取、搜索、撤回、文件访问都先检查资源权限；“已登录”不足以授权 | `MessageServiceImpl.getMinMsgId`、`MessageStreamListener.resolveRoomId` |
| 重复点赞时仍无条件增加计数；动态列表未看到 visibility 条件 | 点赞只在成功插入记录时增加计数；动态查询显式实施可见性策略 | [MomentServiceImpl](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/service/impl/MomentServiceImpl.java) |
| 文件上传先 `file.getBytes()`；没有对外暴露完整分片上传会话 | 采用流式上传或预签名直传，分片上传作为新增能力明确实现 | [OssController](https://github.com/shutu-hub/devSphere/blob/ea69b4ca33b511c0aa18c829a06063b0d0d14c7a/shutu-module/shutu-oss/shutu-oss-server/src/main/java/com/shutu/controller/OssController.java) |

另外，现有 Pending 重试只查看当前消费者名下的消息；节点永久消失后，需要其他节点接管其 Pending。Redis Stream 写入成功的持久性取决于 Redis 实际配置，不能仅凭调用成功承诺消息永久可靠。

## 3. 最终微服务方案：六个 Rust 服务

本轮以微服务为目标，最终推荐 **5 个业务微服务 + 1 个实时接入服务**，全部自研后端应用和后台任务使用 Rust。此前讨论的“统一 API + Realtime + Worker”是简化部署方案；这里将业务 API 拆为独立服务，并将 Worker 归属到各服务。

### 服务边界与数据所有权

| 服务 | 负责 | 数据所有权 |
| --- | --- | --- |
| `syncwave-identity` | 注册登录、Token、第三方登录、用户资料、角色权限、部门岗位、全局参数 | `syncwave_identity` |
| `syncwave-collaboration` | 好友关系与申请、房间群组与成员、消息写入/历史/撤回、会话与已读、呼叫业务状态 | `syncwave_collaboration` |
| `syncwave-social` | 动态、点赞、评论、朋友圈可见性 | `syncwave_social` |
| `syncwave-files` | 上传会话、文件元数据、授权访问、MinIO 适配与对象清理 | `syncwave_files` |
| `syncwave-notifications` | 用户通知、未读与处理展示、邮件短信任务及发送日志 | `syncwave_notifications` |
| `syncwave-realtime` | WS 握手、心跳、多设备连接、节点路由、消息与通知推送、RTC 信令 | Redis 连接租约和路由；不拥有业务表 |

通知中的好友申请业务状态由 Collaboration 管理；Notifications 管理提醒和发送结果。全局系统参数归 Identity，存储参数等业务特定配置归对应服务。当前 `shutu-api` 不单独迁移；原 Commons 改为有限的公共技术组件；监控采用统一日志、指标和追踪能力。

好友、群组和消息先保留在一个 Collaboration 服务内，以便授权状态、房间序号、消息和会话更新在本地事务中完成。服务内部继续按 Contacts、Groups、Chat 分模块，保持日后拆分的接口边界。

### 整体拓扑

```mermaid
flowchart TB
    R[React SPA] --> E[统一入口代理]
    E --> I[Identity]
    E --> C[Collaboration]
    E --> S[Social]
    E --> F[Files]
    E --> N[Notifications]
    E -->|WSS| W[Realtime]
    W -->|聊天命令| C
    I --> DI[(Identity DB)]
    C --> DC[(Collaboration DB)]
    S --> DS[(Social DB)]
    F --> DF[(Files DB)]
    N --> DN[(Notifications DB)]
    F --> O[(MinIO)]
    C -->|本地 Outbox Worker| Q[NATS JetStream]
    S -->|本地 Outbox Worker| Q
    I -->|本地 Outbox Worker| Q
    Q --> N
    Q -->|业务事件消费| ROUTE[Realtime Router Worker]
    ROUTE -->|租约查询| RD[(Redis 在线租约与路由)]
    ROUTE -->|Core NATS 节点专用 subject| W
    N -->|通知投递| Q
    W -->|消息 / 通知 / RTC 信令| R
    N --> P[邮件 / 短信供应商]
```

NATS 服务端同时运行 Core NATS 与 JetStream：业务事件必须进入受限保留的 JetStream Stream，在线节点投递使用可丢失的 Core NATS 节点专用 subject。Redis 只保存缓存、在线租约和节点路由，不再作为业务事件总线。

所有关系数据使用 PostgreSQL。首版可以将五个业务数据库部署在同一个 PostgreSQL 集群，但数据库账号和数据所有权独立；不通过跨库查询或跨服务写表协作。业务服务分别拥有自己的缓存命名空间。Realtime 连接路由通过明确的协议共享，不将其他业务服务的缓存结构当作数据库接口。

入口代理负责 TLS、路由和流量限制，作为基础设施部署；不需要额外编写一个 Rust 通用反向代理。PostgreSQL、Redis、NATS JetStream、MinIO 和观测组件直接使用现成服务。React 是 TypeScript，所有需要我们编写和维护的后端应用代码是 Rust；NATS 服务端使用 Go，Rust 服务通过异步客户端接入，不改变自研后端语言路线。迁移期间可以继续运行旧 Java，最终目标中不保留 Java 业务服务；AI 面试仍不在范围内。

### Rust 工程组织

```text
syncwave-rust/
  Cargo.toml
  services/
    identity/
    collaboration/
    social/
    files/
    notifications/
    realtime/
  crates/
    platform/           # 配置、日志、追踪、中间件等技术组件
    clients/            # 版本化内部 API 客户端
    event-contracts/    # 版本化事件与实时协议，不含共享数据库实体
  deploy/
```

每个业务服务有自己的 `migrations/`、配置、集成测试、镜像与发布流程。内部按 `domain / application / ports / adapters` 组织，数据库模型只属于本服务。需要任务执行的服务提供 `src/bin/server.rs` 和 `src/bin/worker.rs`，共享本服务应用逻辑。

六个服务是六种服务职责，不是固定六个操作系统进程：Collaboration、Notifications 等可以各自运行 API 和 Worker，并按负载增加实例。不存在一个拥有全部业务库权限的中央 Worker。

Rust 技术组合：Tokio 异步运行时；Axum HTTP/WS；Tower 中间件；Serde 边界类型；SQLx PgPool；reqwest 内部 HTTP 客户端；Redis 异步客户端；async-nats 的 Core NATS/JetStream 客户端；tracing/OpenTelemetry。通过 Cargo workspace 统一开发体验，每个服务独立构建、发布和回滚。共享代码或一个仓库不要求同步发布；公共 API/事件改变必须保持版本兼容。

### 服务通信、授权与一致性

- 对外 HTTP/REST 和 WebSocket；内部首版采用版本化 HTTP，配置超时、连接池和有限重试。只重试具有幂等语义的操作；需要 gRPC 时再针对明确场景增加。
- 跨服务异步协作使用本地 PostgreSQL Outbox + NATS JetStream。不同订阅服务使用独立 durable consumer，同服务多实例在消费者内分担；在线节点投递使用 Core NATS 节点专用 subject（瞬时链路），不把目标节点做成持久广播的竞争消费者。
- 事件包含 `event_id / event_type / version / aggregate_id / aggregate_version / occurred_at / trace_id`。下游幂等、维护聚合版本、处理重试和死信，并保留可重放源事件；JetStream 的 Stream 保留、副本、发布确认与裁剪策略必须验证，业务多服务广播使用 Limits 保留而不是单消费者 WorkQueue。
- Identity 提供会话校验与权限契约。各业务服务独立执行资源授权；Realtime 完成握手身份确认后提交带服务身份的命令，Collaboration 检查当前成员/禁言等业务规则。不能信任浏览器提交的发送者 ID。
- 高频用户展示资料通过缓存或本地事件投影获得，避免每条消息同步查询 Identity。角色与会话撤销需要明确缓存失效及有效期；不将用户展示缓存用于决定房间权限。
- Social 可以消费好友关系变更维护本地可见性投影；敏感读取的权限时效需要定义，必要时向 Collaboration 校验。不能跨库 JOIN 好友表。
- 消息、房间序号、会话状态与 Chat Outbox 在 Collaboration 的同一数据库事务中提交；提交成功再返回持久化 ACK。跨服务更新使用事件和补偿，避免默认使用分布式数据库事务。

### 部署与运行

各服务独立监听、独立镜像、独立健康检查；开发部署可使用 Docker Compose 的服务名通信。生产环境根据需求选择调度平台与服务发现方式，Nacos 不再是框架的强制依赖。

Realtime 按连接和出站流量扩容；Collaboration 按消息与查询负载扩容；Notifications 的任务实例按积压扩容。每个服务限制连接池、异步并发和发送队列，避免单实例过载。统一串联日志、指标与 Trace，验证服务超时、退出清理、事件重放、数据迁移和独立发布兼容性。

## 4. React 前端设计

确定使用 **React + TypeScript + Vite SPA + React Router + TanStack Query + Zustand + Tailwind CSS + shadcn/ui**。shadcn/ui 是唯一主 UI 体系，不同时引入 MUI、Mantine 或 Untitled UI 作为另一套基础组件。核心是登录后的实时应用，当前没有必须采用 SSR 的业务需求；先保持 SPA 部署方式。

shadcn/ui 组件源码由项目维护；统一主题、可访问性与交互规范。消息列表优先对 React Virtuoso 做动态高度、前插历史和滚动定位验证，尚不视为最终采购或依赖决策。Motion、Animate UI、Tiptap 按实际需求和许可核验结果引入；assistant-ui 不在本轮范围。具体依赖版本在工程初始化时核验兼容性并锁定，不继承旧 Vue 应用的依赖版本。

```text
syncwave-web/
  src/
    app/                # Router、Providers、登录后连接生命周期
    pages/              # Chat、Moments、Profile、System
    features/
      auth/
      contacts/
      chat/
      groups/
      moments/
      notifications/
      calls/
      files/
    shared/
      api/              # 生成的 HTTP 类型与客户端
      realtime/         # WS 协议、连接管理、订阅与重连
      rtc/              # WebRTC 引擎
      ui/
      lib/
```

### 状态边界

| 数据类型 | 放置位置 | 例子 |
| --- | --- | --- |
| 服务端权威数据 | TanStack Query | 用户资料、联系人、会话列表、分页历史、动态、群详情 |
| 临时客户端状态 | Zustand 或组件 state | 当前房间、输入草稿、弹窗、通话状态、本地待发送消息 |
| 非序列化资源 | 独立连接服务 / ref | WebSocket、RTCPeerConnection、MediaStream、计时器 |

消息的权威实体只存一份。HTTP 获取的历史与 WS 收到的正式消息更新同一个 Query 缓存；待发送消息单独保存在本地 outbox，按 `client_msg_id` 与正式消息合并。不要同时在 Query、Zustand 和组件 state 保存三套消息列表。

现有 Pinia 的 `chatStore` 混合了消息、联系人、群管理、弹窗和连接相关行为。React 中分别由 feature API、Query hooks、局部 UI state 与实时引擎承接；不按文件逐行翻译。

### 实时与渲染

- 登录会话级建立一个连接管理器；页面只订阅业务事件。切换房间不重建 WS。Token 更新、退出与 Effect 清理要关闭旧订阅、计时器和媒体资源，兼容 StrictMode 的重复建立/清理检查。
- WS 事件直接更新受影响的 Query 项；缺失或不确定时才使对应查询失效，不在每条消息后刷新全部历史和通知。
- 发送消息使用稳定 `client_msg_id`，状态至少有 `sending / persisted / failed`；投递和已读是独立维度。重试复用同一 ID。
- 历史使用游标分页，长消息列表做虚拟滚动；订阅单房间或单条消息需要的数据，避免每条新消息触发整个工作台重渲染。
- 首屏与聊天、动态、通话按路由/功能拆包；文件预览和音视频逻辑按需加载。
- 前后端的 user/room/message ID 都按字符串传输；兼容旧 HTTP 包装 `{code,msg,data}` 时在客户端边界转换。

RTC 引擎中的浏览器 WebRTC 概念可以复用，但必须去掉 Vue `ref` 与 Pinia 依赖。Rust 管理呼叫权限、状态与信令；音视频媒体仍使用 WebRTC。先保持现有小规模 P2P/群 mesh 能力，增加可配置 TURN；大群音视频另行评估 SFU，不在本轮自建 Rust 媒体服务器。

## 5. 聊天可靠性设计

### 写入与 ACK

1. React 生成 `client_msg_id` 并显示待发送消息。
2. Realtime 从认证会话获取发送者，解析有版本的协议，限制报文大小，将命令提交 Collaboration API；内部调用必须有服务身份，不能信任外部传入的用户头。
3. 在数据库短事务之外完成身份确认与 Files 引用资格预检；它们不能取代 Collaboration 的本地资源授权。
4. Collaboration 在同一 PostgreSQL 事务中先锁房间，再按固定次序锁相关成员或关系状态，并在锁内复验成员、禁言和私聊关系；完成幂等检查、分配房间序号、写消息、必要会话状态、持久变更日志和 Outbox。发送、踢人、禁言、退群、解散及相关权限变更遵循同一锁协议。事务内不执行外部网络调用。
5. 事务提交后返回 `message_id / room_seq / server_time / client_msg_id`；Realtime 发送 `persisted` ACK。
6. Collaboration 的 Worker 投递本地 Outbox 事件；失败重试，重复事件按 `event_id` 去重。实时推送是加速路径，数据库与增量同步是恢复依据。

如果 Collaboration 已提交但 ACK 丢失，客户端用相同 `client_msg_id` 重试，Collaboration 返回已经提交的消息；不能再生成一条新消息。相同幂等键但不同内容要返回冲突。

### 消息 ID、序号与已读

- `message_id` 是消息表中的全局唯一标识；首版使用 `bigint GENERATED BY DEFAULT AS IDENTITY` 并显式设置主键，允许迁移时导入经过校验的旧 ID。API JSON 序列化为字符串。Identity 序列允许跳号，不能代表消息提交顺序；外部 ID 不承诺连续。
- `room_seq` 是会话内递增序号；在同一事务中更新房间序号行，例如 `UPDATE chat.rooms SET last_seq = last_seq + 1 WHERE id = $1 RETURNING last_seq`，利用行锁串行化同房间写入。不同房间可以并行。序号更新回滚时随事务回滚，不能以全局 `nextval()` 代替房间顺序。热点大群后续可单独扩展，不先引入分布式 Actor 集群。
- 首版消息表不分区，设置主键 `message_id`，以及唯一约束 `(room_id, room_seq)`、`(room_id, from_uid, client_msg_id)`。若以后原生分区，唯一约束必须包含分区键，需要同时调整主键和幂等设计。
- 已读使用 `last_read_seq`，只允许单调推进；根据客户端实际已展示的消息更新，不能只因为请求了历史就标记房间最新消息全部已读。
- 清除历史使用每成员的可见序号下界；隐藏会话使用成员状态；不删除其他成员的消息。
- 撤回更新消息版本并产生事件，同时使缓存失效或更新缓存。客户端处理撤回、编辑等事件幂等。

### 多节点、多设备与恢复

用户位置记录为多个 `(uid, device_id, connection_id, node_id)` 租约。断线只能移除对应连接，不能覆盖或删除其他节点上的设备位置。心跳续租，节点退出停止接入并清理租约。

Outbox Worker 将可重放的业务事件发布到 NATS JetStream；Realtime 的在线路由 Worker 作为独立 durable consumer，按成员/权限投影和 Redis 租约计算目标节点，再通过 Core NATS 的节点专用 subject 或内部 RPC 做瞬时投递。路由 Worker 属于 Realtime 的部署角色，可与 Gateway 分进程独立扩容，不新增第七个业务服务。业务发布完成不依赖某个节点在线，也不等于下游持久处理完成。Core NATS 节点投递不保存离线堆积；消费者 ACK 只说明该层处理完成，socket 写入成功也不代表用户已收到或已读。

完整同步是首版要求。`room_seq` 用于消息创建排序，房间变更游标用于编辑、撤回等变化；Collaboration 的用户控制变更日志覆盖新房间、成员移除、好友申请、会话隐藏、清除历史及已读变化，Notifications 维护自己的持久游标。跨服务保存组合游标，不宣称跨数据库全局顺序。重连先校准用户控制状态，再补拉可访问房间及通知；失去权限的房间清理本地缓存。

游标协议包含初始快照水位、分页、删除 tombstone、保留期限与 `reset_required` 全量重置。游标必须按同一日志范围的可见提交顺序推进，不能直接使用 PostgreSQL identity/nextval 或最大消息 ID；相关计数行按固定顺序锁定并与日志同事务提交。高扇出群消息不逐成员写完整消息副本，用户控制日志只保存必要控制变化。详见技术架构中的同步规则。

节点瞬时投递不保存离线积压，离线用户依靠数据库补拉，不得无限积压每设备副本。业务消费者在本地事务提交后 ACK JetStream 消息；失败通过延迟 NAK 重投，超过重试上限或不可重试写入应用层失败记录/死信流，并保留可定位的错误原因和重放入口。NATS JetStream 的文件存储、副本、保留与裁剪策略在部署时验证；流被裁剪或丢失造成的缺口仍能从数据库恢复。

每连接采用有界发送队列；慢客户端触发明确的限流或关闭，随后通过序号补拉。群成员按节点聚合推送，减少每消息逐成员查询 Redis。初期保留小群全量推送，大群再根据实测切换为“新消息通知 + 增量拉取”。

### Outbox 边界

消息及对应 Outbox 必须在同一个可提交的数据库事务内写入。发送事件成功与标记 Outbox 成功之间发生崩溃会产生重复投递，因此所有下游都要幂等；不承诺端到端 exactly-once。

业务消费者在本库将 Inbox 唯一事件记录、业务变更和自身 Outbox 同事务提交，提交后才 ACK 对应的 JetStream 消息；外部供应商副作用另设幂等任务，不能假定供应商支持恰好一次。Outbox 发布状态不代表下游确认；源事件在 PostgreSQL 中按明确期限保留，并提供订阅者重放与对账机制，覆盖 NATS JetStream 流数据丢失、裁剪或消费者遗漏后的通知、投影重建。事件乱序按聚合版本检测缺口、暂存或回查，不能直接跳过中间状态。

Collaboration 的 PostgreSQL 数据库使用单消息表，消息与 Chat Outbox 在同一连接事务中提交。其 Worker 可在短事务中通过 `FOR UPDATE SKIP LOCKED` 领取任务并写入租约，随后在事务外进行网络投递；投递完成时按租约更新状态。租约到期的任务可被重新领取，重复投递仍由下游幂等处理。

`SKIP LOCKED` 用于任务领取，不能用于普通历史读取或跳过聊天房间锁来伪造顺序。其他业务服务各自维护本地 Outbox；不能通过一个中央 Worker 跨库处理，也不能假定一个跨库事务自动成立。

## 6. 数据、认证、文件与通知

### PostgreSQL 数据布局

新系统以 PostgreSQL 为业务事实来源，保留 Redis 和 MinIO。五个业务服务分别拥有 `syncwave_identity`、`syncwave_collaboration`、`syncwave_social`、`syncwave_files`、`syncwave_notifications` 数据库，可部署在同一个 PostgreSQL 集群。服务 API 与本服务 Worker 根据实际职责配置数据库角色，数据库迁移使用单独角色。业务引用使用 ID 和明确接口，不建立跨服务外键，不直接跨库 JOIN。

Collaboration 内按 Contacts/Chat 组织 schema，其他数据库根据本服务模块划分。schema 是服务内部组织方式；所有服务是否独立发布、是否拥有独立数据权限才是微服务边界。Realtime 使用 Redis 保存连接租约；用户、消息、通知等业务事实由对应业务服务持久化。

Chat 核心表包括 `rooms`、`room_members`、`messages` 和 `outbox_events`。先将原来的三张 MySQL 物理消息表及归档数据归并为统一消息表；用 `(room_id, room_seq)` 唯一约束的 B-tree 支持会话游标查询，并根据会话列表、用户关联和任务领取的实际 SQL 增加索引。首版不按 `room_id % 3` 手动分表，也不需要 ShardingSphere。

原有“六个月后复制到归档表”的任务不直接复刻。先以统一表提供完整历史，归档与保留期限根据数据规模、备份和产品需求确定。如果后续采用时间分区，需要解决跨分区的消息 ID、房间序号与客户端幂等约束；PostgreSQL 分区表的唯一约束必须包含全部分区键。按房间 hash 分区更方便保留房间相关唯一约束，但不能获得跨多数据库的分布式扩容能力。实际采用哪种分区以压测和维护成本为依据。

### MySQL 到 PostgreSQL 的转换

| 原设计/语义 | 新设计 |
| --- | --- |
| `AUTO_INCREMENT` | `GENERATED BY DEFAULT AS IDENTITY` + 显式主键；插入通过 `RETURNING` 获取 ID |
| `BIGINT UNSIGNED` | 检查实际范围后映射到有符号 `bigint`；超出范围时单独映射，不能直接强转 |
| `DATETIME` / `DATETIME(3)` | 业务时间使用 `timestamptz`；核对旧数据的实际时区后转换，API 输出明确时区 |
| `ON UPDATE CURRENT_TIMESTAMP` | Rust 更新 SQL 显式维护 `updated_at`，插入默认值由数据库设置 |
| JSON / JSON 字符串扩展信息 | 查询所需扩展字段使用 `jsonb`；核心字段仍结构化建列，按实际查询决定 JSONB 索引 |
| `tinyint` 标志或状态 | 真正二值标志转 `boolean`；多值状态转 `smallint` + CHECK，不统一转布尔值 |
| MySQL `_ci` / `_ai_ci` 排序规则 | 明确账号、邮箱和搜索的大小写/重音规则；建立规范化唯一键，导入前排查冲突 |
| `FROM DUAL` 等方言 | 改写为 PostgreSQL SQL；`ON CONFLICT` 结合明确的唯一约束实现并发安全插入 |

所有 ID 仍以字符串暴露给 React。导入显式 ID 后，将 Identity 序列校准到现有最大值之后。旧 `DATETIME` 本身没有时区，不能仅凭连接配置假定每条旧记录都是 UTC 或北京时间；先抽样核对，再统一转换。

点赞使用 `INSERT ... ON CONFLICT (post_id, user_id) DO NOTHING RETURNING ...`，仅在实际插入时增加计数；取消点赞也只在实际删除时减少计数。聊天幂等冲突需要返回原记录，并核对内容；若使用 `DO NOTHING` 遇到并发冲突，应在后续语句中读取已有记录，不假定同一语句的旧快照一定能看到冲突行。

首版使用 PostgreSQL 默认 Read Committed 加行锁和唯一约束维护业务不变量；需要更强隔离的场景单独设计并处理重试。SQLx 使用 PostgreSQL 驱动、`$1` 等参数及数据库类型映射，原 MyBatis XML 不直接作为新 SQL 使用。连接池根据 API/Worker 总实例数规划，避免增加进程后超过数据库连接预算。

### 数据迁移

迁移前检查物理表 ID 碰撞。建立 `(source_table, room_id, legacy_id) -> message_id` 映射，优先利用现有非空 `server_msg_id`；历史消息、回复引用、房间最后消息、成员已读及清除历史边界统一转换。已归档数据也参与对账。历史排序只能按现有可验证的数据确定，不能恢复未记录的原始全局到达顺序。

采用“PostgreSQL 新建结构 → MySQL 一致性快照导出 → staging 导入 → 类型和 ID 转换 → 对账 → 增量/停写切换”的流程。若业务域逐步迁移，对应域切换后以 PostgreSQL 为唯一写入口，跨域读取通过接口适配。聊天及紧密关联的成员、会话状态在切换时统一确定数据归属；不默认双写两个数据库能保持一致。

每项业务采用版本化 migrations；现有 SQL 中的 DROP TABLE 初始化脚本不作为线上升级方案。缓存视为派生数据，新 Rust 缓存使用新版本命名空间，避免误读 Java JSON 类型元数据。

### 认证权限

先兼容旧 Token、接口返回和 BCrypt。React 可先连接旧 Java Auth；Rust 业务在迁移期通过明确的会话校验适配层获得账号及权限，避免依赖 Java 对象序列化的具体形状。最终 Rust Identity 服务使用显式 JSON 会话模型和权限缓存失效规则，其他服务通过其契约校验身份，不访问 Identity 的数据库。

是否改 JWT 是单独决策：当前在线会话撤销及角色更新依赖缓存，首期保留有状态 Token 更直接。WS 握手可以升级为通过 HTTPS 获取短时、一次性连接票据；旧客户端兼容窗口结束后再移除 URL 长期 Token 方式。

权限分两层：功能权限控制可调用的操作；资源权限控制房间成员、动态可见性和文件归属。前端菜单隐藏只改善体验，后端必须独立授权。

### 文件

兼容现有 `/oss/file/upload` 后逐步增加：申请上传、分片上传、完成校验、取消上传、获取授权下载地址。MinIO 通过 S3 适配，明确 endpoint、path-style 与签名行为；小文件流式代理，大文件预签名直传。完成校验后才写可引用的文件记录。

业务消息引用 `file_id`，不以任意公共 URL 作为授权依据。Files 在事务外提供引用预留，业务提交后通过幂等事件确认绑定，失败或超时进入补偿与对账；预留及清理宽限期必须覆盖已提交但确认延迟的情况，不能误删被引用对象。下载由所属业务服务校验资源权限并签发绑定 user/file/resource 的短期许可，Files 验证服务签名后提供下载，避免 Collaboration → Files → Collaboration 回环。短期预签名 URL 允许一个明确撤销窗口；需要立即撤销时使用每次鉴权的代理下载。文件 metadata 与 MinIO 对象操作无法共用数据库事务，需要上传会话状态与孤儿对象清理任务。

### 通知与观测

好友/群邀请的业务事实保存在 Collaboration，提醒记录保存在 Notifications 数据库；Notifications 消费版本化业务事件并经 Realtime 向 React 推送。处理申请通过 Collaboration API，通知服务记录展示状态。迁移期保留旧 SSE 适配端点。邮件和短信由 Notifications 自己的 Worker 执行，失败重试、记录供应商结果；不将 `shutu-message` 误当作 IM 消息队列。

日志和指标串联 `trace_id / event_id / room_id / message_id`；关注连接数、发送队列深度、消息提交延迟、Outbox 延迟、JetStream consumer lag、ack pending、重投递、Stream 存储与副本状态、补拉次数、重试和死信数量。全局参数归 Identity，业务特定参数归所属服务；服务健康与性能观测采用标准观测组件，不复制一个名为 Admin 的监控业务服务。

## 7. 实施顺序与验收

以下 A–D 保留为迁移工作包，不表示必须先完成全部 React 页面才验证 Rust 聊天。实际执行以技术架构的 P0–P5 闸门为准：先冻结契约，再通过最小聊天闭环，之后扩展功能并演练生产数据切换。

### 阶段 A：协议与数据基线

整理现有 HTTP、WS、SSE 契约、错误码、ID 与日期格式；冻结有效行为并记录需要有意修正的差异。核对 Nacos 路由、三张消息物理表、归档、成员边界及密码格式，获取现有负载基线。设计 PostgreSQL schema、约束与 migrations，并核对 unsigned 范围、时间、排序规则及 JSON 转换。

### 阶段 B：React 连接现有 Java

新建 React 应用，先实现登录、布局、聊天列表、私聊、群组、通知、动态、个人中心、文件与通话。客户端兼容旧协议，并补齐 ACK/ERROR、连接清理、断线恢复；此阶段用旧后端验证 React，不同时切换全部后端。

在扩展全部 React 页面或迁移生产数据之前，必须另行通过隔离环境的 Rust 最小聊天闭环：Identity → Collaboration 消息事务与同步日志 → Outbox → NATS JetStream → 路由 → Realtime → React。验证 ACK 丢失、重复发送、Worker/NATS JetStream/Redis/节点重启、并发踢人与发送、断线期间撤回及新群恢复；不是等阶段 D 才首次验证关键机制。旧 Java 不具备的恢复语义不能仅靠前端适配补足。

### 阶段 C：Rust 基础与低耦合业务

建立六个服务的工程骨架、版本化契约、本地 Worker、各服务 PostgreSQL migrations 和数据导入工具，先完成 Files、Social、Identity 等接口，再迁移 Collaboration。Notifications 消费业务事件并迁移提醒功能。Java Gateway 可作为临时路由入口，按路径切换新服务。朋友圈修正重复点赞计数与可见性后建立明确的回归用例。逐域切换数据库写入归属，保留跨域读取适配。

### 阶段 D：聊天整体切换

完成 Collaboration 中 Chat 的 PostgreSQL 事务写入、本地 Outbox Worker、Realtime、消息序号、已读和数据映射。好友、成员和房间授权一起确定写入归属。在隔离环境验证完整链路后，受控停止旧消息入口、排空旧 Stream/Pending、迁移最终增量与对账、校准 ID 序列、切换 HTTP/WS 路由，让客户端重连。

切换需 fence Collaboration 全域写入口，包括好友、群成员、撤回、已读、HTTP/WS、旧消费者和定时任务，不只停止发消息。首选可演练的全域短停写方案；只有明确不停写要求时才增加一致性快照、CDC 位点与最终水位。提前迁移 Social/Notifications 时必须提供旧 Java 事件桥接和历史投影基线。上线前量化可接受的数据损失、恢复时间与回滚截止点；不默认路由切回就是数据回滚。

不能随机按单个用户切换消息写入，否则同一群可能同时由 Java 和 Rust 写入。若生产必须做在线灰度，需要独立设计房间所有权与旧新投递桥接；这会增加成本，应根据实际上线要求选择。

回滚必须覆盖切换后的新增数据与序号映射，不能只恢复网关路由。实施前确定旧系统是否可以读取新写入数据，或准备反向同步和明确的切换窗口。

### 验收重点

- 同一客户端消息重复提交只存在一条，ACK 返回一致。
- 已提交消息在 Worker/NATS JetStream/Redis/Realtime 任一重启后仍可补拉。
- 同房间并发发送有明确序号，重复与乱序推送不造成重复展示。
- 跨节点多设备登录、局部断线、会话退出、Token 刷新和撤销正确。
- 非成员不能读取或发送房间消息；退出/踢出/清除历史与文件授权一致。
- 撤回、通知、点赞、评论等更新不会让缓存和计数长期漂移。
- React 路由切换及 StrictMode 不重复连接；退出释放媒体与计时器；分页与虚拟滚动稳定。
- 历史、归档、回复、未读及清除历史边界迁移前后可对账。
- PostgreSQL 导入后 ID 序列、时区、JSONB、账号唯一性、状态值与外键一致；导入总量和按房间聚合结果可对账。
- 六个服务可独立构建、发布与回滚；API/事件版本兼容；服务账号不能读写其他业务库；各服务 Worker 仅处理自己的任务与 Outbox。
- 使用实际消息大小、群规模、在线连接与硬件压测，随后设定延迟和资源目标；目前不给无依据的并发或性能倍数承诺。

## 8. 技术依据

以下官方资料支持技术能力，具体模块边界与迁移次序是基于本仓库的设计判断：

- [React：从头构建应用与 Vite](https://react.dev/learn/build-a-react-app-from-scratch)
- [React Router：模式选择](https://reactrouter.com/start/modes)
- [TanStack Query：乐观更新](https://tanstack.com/query/latest/docs/framework/react/guides/optimistic-updates)
- [Zustand：选择器与减少重渲染](https://zustand.docs.pmnd.rs/guides/prevent-rerenders-with-use-shallow)
- [Axum：路由、中间件与 WebSocket](https://docs.rs/axum/latest/axum/)
- [SQLx：异步 PostgreSQL 与 SQL 检查](https://github.com/launchbadge/sqlx)
- [NATS：JetStream 概念](https://docs.nats.io/concepts/jetstream)
- [NATS：JetStream Pull Consumer](https://docs.nats.io/learn/jetstream/pull-consumers)
- [NATS：JetStream 保留策略](https://docs.nats.io/learn/jetstream/retention-policies)
- [NATS：ACK 与重投递](https://docs.nats.io/learn/jetstream/acknowledgment)
- [async-nats：JetStream Rust API](https://docs.rs/async-nats/latest/async_nats/jetstream/index.html)
- [Tokio：有界 mpsc 与背压](https://docs.rs/tokio/latest/tokio/sync/mpsc/index.html)
- [tracing：结构化事件与跨度](https://docs.rs/tracing/latest/tracing/)
- [Microsoft：微服务边界、独立部署与数据所有权](https://learn.microsoft.com/en-us/azure/architecture/guide/architecture-styles/microservices)
- [Martin Fowler：微服务的收益与分布式成本](https://martinfowler.com/articles/microservice-trade-offs.html)
- [PostgreSQL：Identity 列](https://www.postgresql.org/docs/current/ddl-identity-columns.html)
- [PostgreSQL：日期与时区](https://www.postgresql.org/docs/current/datatype-datetime.html)
- [PostgreSQL：JSONB](https://www.postgresql.org/docs/current/datatype-json.html)
- [PostgreSQL：ON CONFLICT 与 RETURNING](https://www.postgresql.org/docs/current/sql-insert.html)
- [PostgreSQL：行锁与 SKIP LOCKED](https://www.postgresql.org/docs/current/sql-select.html)
- [PostgreSQL：原生分区与唯一约束](https://www.postgresql.org/docs/current/ddl-partitioning.html)
- [PostgreSQL：schema 与权限](https://www.postgresql.org/docs/current/ddl-schemas.html)
- [PostgreSQL：事务隔离与并发冲突](https://www.postgresql.org/docs/current/transaction-iso.html)
- [reqwest：内部 HTTP 客户端与连接池](https://docs.rs/reqwest/latest/reqwest/)
- [Docker Compose：服务名与网络](https://docs.docker.com/compose/how-tos/networking/)
