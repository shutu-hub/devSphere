# DevSphere 桌面端 IM 后端迁移与实施方案

- 编写日期：2026-11-25。
- 项目目录：`D:/GitHub/devSphere`。
- 范围：桌面端即时通讯相关后端；复用现有 Java 服务，不迁移原平台全部业务。
- 设计基准：[九张设计图展示页](output/design-showcase/final-20261123/index.html)。
- 前端配套方案：[frontend-electron-im-refactor-plan.md](frontend-electron-im-refactor-plan.md)。
- 实施顺序：先完成基础 IM，再接入公开接待、共同体验、私人 Agent、活动和时间协调。
- 状态：依据源码静态检查编写的实施规划，尚未执行代码重构、数据库迁移、服务运行或业务验收。

> 本次仅新增本文档，不修改业务代码、配置及仓库已有未提交变更。本文涉及的新增文件、字段、接口和迁移脚本均为后续施工说明，不表示已经存在或完成。

## 1. 目标和边界

### 1.1 Electron 与后端的关系

Electron 是桌面客户端，现有 Java 后端继续部署在服务端。桌面通过 HTTPS、WSS 访问认证、聊天和文件服务；不把 Java、MySQL、Redis、Nacos 打包到桌面安装程序中。

```mermaid
flowchart LR
    E[Electron 桌面应用] --> G[HTTPS / WSS 入口]
    G --> A[认证服务]
    G --> C[聊天服务]
    G --> O[文件服务]
    A --> M[(MySQL)]
    C --> M
    O --> M
    C --> R[(Redis)]
    O --> F[私有文件存储]
```

保留现有 Java、Spring、MyBatis Plus、Netty、MySQL、Redis、ShardingSphere 技术路线。第一阶段不另外拆一套微服务，也不整体重写项目。

### 1.2 第一阶段交付

1. 登录、刷新凭证、退出、桌面会话恢复和按设备撤销。
2. 联系人、搜索用户、好友申请、接受和拒绝。
3. 私聊、群聊，以及群资料和成员管理。
4. 文本、代码块、图片、文件、引用回复。
5. 消息持久化、历史分页、搜索、撤回、发送失败重试。
6. 会话列表、未读、显式已读、置顶、免打扰、隐藏和个人历史清空。
7. 断线补偿、多设备同步和跨节点投递。
8. 附件上传、权限、预览、下载及群文件列表。
9. 持久化通知与实时推送。

原平台首页、朋友圈、面试、战情室、API 管理、监控后台不进入本次范围。推荐算法和自主 Agent 执行不属于首期基础 IM 完成条件。

> 2026-12-11 更新：音视频通话后端已作为独立域补齐（会话状态机、信令鉴权、通话记录、未接来电、coturn TURN、历史查询），实现见 `docs/im/call-backend-design.md`，契约见 `docs/im/contracts/`。媒体仍为 P2P + TURN，群聊 mesh 上限 4 人，不引入 SFU 与云 RTC；上述首期范围的其余条目不受影响。

### 1.3 九张设计图的阶段关系

九页均属于桌面产品范围，但“基础 IM 完成”与“九页全部业务完成”是不同里程碑。

| 设计页 | 第一阶段支撑 | 后续业务能力 |
| --- | --- | --- |
| 01 聊天主界面 | 会话、消息、联系人、群资料、群文件、搜索、未读、撤回、免打扰 | AI 摘要、任务提取、周报、AI 托管 |
| 02 社交发现星图 | 搜索用户、最小公开名片、申请联系、建立私聊 | 兴趣、计划、城市、时间筛选与星图关系数据 |
| 03 个人主页 | 最小公开名片、好友关系状态、申请联系 | 故事、相册、音频、兴趣与公开授权 |
| 04 AI 分身公开接待 | 联系真人及真人私聊 | 独立接待会话、授权知识、来源引用 |
| 05 共同体验室 | 双人交流、图片和文件消息 | 体验邀请、双方接受、步骤与材料同步 |
| 06 私人 Agent 工作台 | 身份、附件和事件基础 | 私人会话、草稿版本、结构化草案 |
| 07 活动空间 | 身份、成员和消息基础 | 活动、字段、状态、表格/看板/日历查询 |
| 08 活动详情与讨论 | 消息、引用回复与附件基础 | 活动权限、讨论房间、材料与线程 |
| 09 Agent 约时间 | 通知和显式确认基础 | 忙闲授权、候选时间、邀请预览与发送 |

首期不能宣布九页完整业务已完成。前端负责布局、样式和像素还原；后端验收数据、动作、权限和同步状态。演示内容不能冒充真实推荐、AI 回复或已发送邀请。

## 2. 当前服务与源码结论

### 2.1 可复用模块

| 模块 | 目录 | 职责 |
| --- | --- | --- |
| 聊天 | `devSphere-chat/devSphere-chat-server` | 房间、消息、联系人、通知、Netty、投递 |
| 认证 | `shutu-auth/shutu-auth-server` | 账号验证、凭证、设备会话 |
| 认证客户端 | `shutu-auth/shutu-auth-client` | 批量用户资料内部查询 |
| 文件服务 | `shutu-module/shutu-oss/shutu-oss-server` | 上传、私有存储和文件读取 |
| 文件客户端 | `shutu-module/shutu-oss/shutu-oss-client` | 附件内部协议 |
| 公共安全 | `shutu-commons/shutu-commons-security` | Token 提取、缓存、认证上下文 |
| 网关 | `shutu-gateway` | Nacos 动态路由、HTTP/WS 入口 |

已有消息链路为 Redis Stream 接收、MySQL 落库、WebSocket 推送。可复用存储与连接基础，但需要收敛为一条权限一致、幂等且可恢复的写入链路。

### 2.2 静态检查确认的缺口

以下路径相对项目根目录。

| 文件 | 现状 | 改造要求 |
| --- | --- | --- |
| `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/controller/ChatController.java` | 未见独立已读映射 | 增加显式已读，统一旧接口适配 |
| `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/service/impl/MessageServiceImpl.java` | 查历史会更新已读；部分查询未统一验证成员权限 | 查询只读，权限先行 |
| 同上 | 撤回仅凭消息主键定位，缺少完整广播 | 以房间和规范消息 ID 定位，事务写撤回事件 |
| `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/websocket/service/serviceImpl/WebSocketServiceImpl.java` | XADD 后即 ACK；发送入口未统一好友、成员和附件校验 | 数据库提交后确认，共用命令服务 |
| 同上 | 用户本地有连接时可能跳过其他节点投递 | 覆盖所有在线节点和设备 |
| `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/service/impl/UserLocationServiceImpl.java` | 用户只对应一个节点值 | 改为用户到多连接、多节点的租约 |
| `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/common/listener/MessageStreamListener.java` | 先查后写去重存在竞争；部分解析位于异常处理之外 | 数据库唯一约束，毒消息可恢复 |
| `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/task/MessageRetryTask.java` | 主要处理当前消费者 pending | 接管退出消费者的超时 pending |
| `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/service/impl/RoomServiceImpl.java` | 会话、群操作、系统消息集中；空房间清空可能使用最大整数边界 | 拆分职责，以房间序号清空，空边界为 0 |
| `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/service/impl/UserFriendRelateServiceImpl.java` | 删除好友涉及物理删除共享房间 | 关系状态与个人会话状态分离 |
| `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/service/impl/NoticeMessageServiceImpl.java` | 申请去重和处理存在竞争；通知已读归属约束不完整 | 唯一约束、条件更新、收件人校验 |
| `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/sse/SseServer.java` | 每用户单连接；旧连接回调可能影响新连接 | 连接级管理，桌面优先统一 WS 通知 |
| `shutu-auth/shutu-auth-server/src/main/java/com/shutu/service/Impl/SysUserTokenServiceImpl.java` | 生命周期偏单用户单记录 | 独立桌面会话，按设备撤销 |
| `shutu-module/shutu-oss/shutu-oss-server/src/main/java/com/shutu/controller/OssController.java` | 上传主要返回 URL、大小，整文件读入字节数组 | 私有附件元数据、流式上传和鉴权下载 |

以上为静态发现，不代表全部问题已在运行环境复现。实际数据库结构、Nacos 路由、Redis 版本和部署拓扑必须在实施前核对。

## 3. 核心架构决策

### 3.1 数据库提交后确认发送成功

```mermaid
sequenceDiagram
    participant E as Electron
    participant C as 消息命令服务
    participant D as MySQL
    participant P as 事件发布器
    participant R as Redis Stream
    participant W as WebSocket 节点
    E->>C: 发送消息 + clientMessageId
    C->>C: 校验身份、成员、内容和附件
    C->>D: 事务写消息、房间状态和事件
    D-->>C: 提交成功
    C-->>E: ACK PERSISTED
    P->>D: 领取未发布事件
    P->>R: 发布事件引用
    R->>W: 消费并路由
    W-->>E: MESSAGE_CREATED
```

MySQL 是消息和同步事件的持久化来源。Redis Stream 负责事务提交后的投递，Pub/Sub 可继续负责在线跨节点路由。

| 故障 | 处理 |
| --- | --- |
| 数据库失败 | 返回失败，不发成功 ACK |
| 提交成功、ACK 丢失 | 原客户端消息 ID 重试，返回同一结果 |
| 数据库成功、Redis 不可用 | ACK 表示已保存，数据库事件待发布 |
| Redis 发布后进程退出 | 允许重复发布，以标识和版本去重 |
| 实时推送失败或对方离线 | 通过持久化同步接口恢复 |

实现至少一次投递、幂等写入和可补偿同步，不承诺网络层恰好一次。

### 3.2 HTTP 与 WS 共用写入口

- 新 API 使用 `/im/v1`；新 WS 协议版本为 `2`，不把 API 路径版本与传输协议版本混用。
- HTTP、WS、旧接口、群系统消息均进入统一应用服务。
- Controller 和 Netty Handler 不直接写消息 Mapper。
- 旧消息 Stream 只用于迁移排空，不能长期与新链路并列执行两套落库算法。

### 3.3 事务边界

当前检查到消息分表使用单物理 MySQL 数据源。第一阶段保持消息、房间、幂等记录和事件处于同一物理事务范围。新增非分片表明确注册为 ShardingSphere 单表。

上线前必须用实际配置验证原子性；将来变为多物理数据库时重新设计事务，不默认本地事务仍覆盖全部写入。OSS 与聊天之间不使用跨服务数据库事务。

## 4. 标识、序号与协议

### 4.1 标识分工

| 字段 | 类型 | 用途 |
| --- | --- | --- |
| `clientMessageId` | UUID 字符串 | 客户端重试幂等，映射现有 `temp_id` |
| `messageId` | 十进制字符串 | 对外规范消息 ID，沿用并补齐 `server_msg_id` |
| `messageSeq` | 十进制字符串 | 房间内消息顺序、历史和已读 |
| `eventId` | 字符串 | 单事件去重 |
| `eventSeq` | 十进制字符串 | 同步范围内事件顺序 |
| 旧表 `id` | 内部数据库字段 | 保留存储兼容，不作为新协议全局唯一依据 |

用户、房间、消息、附件和事件 ID 对外均为字符串。前端不得使用 `Number` 转换 64 位 ID。HTTP 与 WS 必须使用同一序列化规则，不能只修 Jackson 而遗漏 Hutool。

事件分两类范围：

- `ROOM`：消息、撤回、群资料及成员变化。
- `USER`：本人会话设置、好友申请、联系人与成员权限变化。

每个范围单独递增事件序号。消息序号无法单独恢复旧消息撤回、免打扰修改等状态。

### 4.2 消息类型

| 新类型 | 旧后端类型 | 说明 |
| --- | --- | --- |
| `TEXT` | 1 | 普通文本 |
| `IMAGE` | 3 | 图片附件 |
| `FILE` | 6 | 文件附件 |
| `CODE` | 文本兼容映射 | 代码正文和语言，不能存成可执行 HTML |
| `SYSTEM` | 新增明确映射 | 结构化入群、退群等系统消息 |

旧撤回类型 `2` 兼容读取，新协议采用状态变更和 `MESSAGE_RECALLED`。旧语音 `4`、视频 `5` 与通话信令保留识别，首期不扩展完整音视频。前端原 FILE=4 的冲突必须在配套实施中修正。

### 4.3 发送与 ACK

```json
{
  "version": 2,
  "requestId": "req-uuid",
  "type": "MESSAGE_SEND",
  "data": {
    "roomId": "10001",
    "clientMessageId": "message-uuid",
    "kind": "TEXT",
    "body": { "text": "验证桌面端发送链路" },
    "replyToMessageId": null
  }
}
```

发送者来自认证上下文，不能信任客户端提交的 `fromUserId`。

```json
{
  "version": 2,
  "requestId": "req-uuid",
  "type": "MESSAGE_ACK",
  "data": {
    "stage": "PERSISTED",
    "roomId": "10001",
    "clientMessageId": "message-uuid",
    "messageId": "205000000000000001",
    "messageSeq": "83",
    "createdAt": "2026-11-25T08:30:00.123Z"
  }
}
```

`PERSISTED` 仅表示服务端已提交，不表示对方在线、已接收通知或已阅读。同一幂等键提交不同正文返回 `IDEMPOTENCY_CONFLICT`。

### 4.4 实时事件

```json
{
  "version": 2,
  "type": "MESSAGE_CREATED",
  "eventId": "205000000000000002",
  "scope": "ROOM",
  "scopeId": "10001",
  "eventSeq": "109",
  "data": {
    "roomId": "10001",
    "messageId": "205000000000000001",
    "messageSeq": "83",
    "messageVersion": 1,
    "clientMessageId": "message-uuid",
    "fromUserId": "9001",
    "kind": "TEXT",
    "status": "NORMAL",
    "body": { "text": "验证桌面端发送链路" }
  }
}
```

客户端按消息版本合并；延迟到达的创建事件不能覆盖更高版本的撤回状态。事件投影读取当前可见状态，避免通过旧事件获取已撤回正文。

### 4.5 错误与游标

```json
{
  "code": "ROOM_ACCESS_DENIED",
  "message": "当前无法访问该会话",
  "requestId": "req-uuid",
  "retryable": false
}
```

至少定义：`AUTH_REQUIRED`、`SESSION_EXPIRED`、`SESSION_REVOKED`、`ROOM_ACCESS_DENIED`、`FRIENDSHIP_REQUIRED`、`MESSAGE_NOT_FOUND`、`MESSAGE_RECALL_EXPIRED`、`ATTACHMENT_NOT_READY`、`ATTACHMENT_ACCESS_DENIED`、`IDEMPOTENCY_CONFLICT`、`INVALID_CURSOR`、`SYNC_RESET_REQUIRED`、`RATE_LIMITED`、`SERVICE_UNAVAILABLE`。

游标绑定版本、范围、房间、边界及筛选条件摘要，并校验签名。Base64 不等于防篡改；游标不代替权限校验。无效游标返回错误，不能返回空页伪装历史结束。

## 5. 数据库方案

### 5.1 原则

1. 先核对实际 DDL，不能用仓库导出脚本覆盖现有数据库。
2. 每张实际消息分表均执行增量变更。
3. 先清理重复，再加唯一约束。
4. 回填任务可暂停、续跑、对账。
5. 不删除重建历史消息表。
6. 完成回填前不开放依赖完整序号的新同步协议。

### 5.2 现有表调整

| 表 | 字段和约束 |
| --- | --- |
| `dev_sphere_message_0..2` | 增加 `room_seq`、`message_version`、结构化正文、`search_text`、撤回时间；唯一 `(room_id, room_seq)`，唯一 `(room_id, from_uid, temp_id)` |
| 消息归档表 | 补齐规范 ID、房间序号和版本；主键/唯一键不能只依赖分表自增 `id` |
| 房间表 | `last_message_seq`、`last_event_seq`、`last_message_server_id`、房间状态 |
| 用户房间关系表 | 成员状态、加入边界、已读序号、可见边界、隐藏、置顶、免打扰、版本；唯一 `(user_id, room_id)` |
| 好友关系表 | 关系状态及业务唯一键；好友与群联系人键包含关系类型 |
| 私聊关系表 | 保留成对用户唯一键和关系状态，不删除共享房间 |
| 群资料表 | 群状态、资料版本，`room_id` 唯一；群名长度与客户端一致 |
| 通知表 | 处理状态、业务幂等键；状态统一为 `PENDING/ACCEPTED/REJECTED/CANCELLED` |

### 5.3 新增表

#### `im_command`

用于建群、接受申请等创建业务实体的操作幂等。

```text
id
actor_user_id
client_mutation_id
action
payload_hash
result_json
created_at
UNIQUE(actor_user_id, client_mutation_id)
```

记录与业务写入同事务完成。消息发送依靠消息表的发送者、房间、客户端消息 ID 唯一约束，幂等键明确限定在该房间。

#### `im_event`

同时承担范围同步记录与数据库发件箱。

```text
event_id
scope_type                 ROOM / USER
scope_id
event_seq
event_type
reference_id
reference_version
audience_json
payload_json
publish_status
publish_attempts
next_attempt_at
lease_owner
lease_until
created_at
UNIQUE(scope_type, scope_id, event_seq)
INDEX(publish_status, next_attempt_at)
```

事件优先保存引用和状态变化；输出时执行当前权限和消息状态投影。事件保留期与消息保留期分开配置。

#### `im_user_state`

```text
user_id                    PRIMARY KEY
last_event_seq
updated_at
```

#### `im_message_attachment`

```text
id
room_id
message_id
attachment_id
owner_user_id
name
mime_type
size_bytes
sha256
created_at
UNIQUE(room_id, message_id, attachment_id)
```

附件引用与消息在聊天数据库同事务提交。

#### OSS 私有附件表

```text
attachment_id
owner_user_id
object_key
original_name
mime_type
size_bytes
sha256
storage_backend
status                     UPLOADING / READY / FAILED / DELETED
created_at
completed_at
```

存储对象和所有权，不把 URL 当权限凭证。

#### 桌面会话表

```text
session_id
user_id
device_id
device_name
access_token_hash
refresh_token_hash
access_expires_at
refresh_expires_at
revoked_at
version
created_at
last_seen_at
```

新增桌面表，保留管理端原 Token 表语义。Token 继续使用不透明随机值，无需改 JWT。

### 5.4 历史回填

1. 检查热表、归档表和重复标识。
2. 为缺失规范 ID 的数据分配新 ID。
3. 按房间合并热冷历史，以旧时间及明确的稳定次序回填 `room_seq`。
4. 保留旧 ID 映射；定位不能跨房间只凭旧主键。
5. 转换最后消息、已读和个人清空边界；核对旧边界是否唯一可解释。
6. 无法唯一解释的历史边界单独列出，采用经确认的保守策略，不能静默猜测。
7. 对账后加唯一及非空约束。

历史数据如果已经覆盖或丢失，需要备份和数据恢复处理，回填程序不能凭空恢复。

## 6. 业务规则

### 6.1 会话与成员状态

| 操作/状态 | 新消息 | 历史 | 列表 |
| --- | --- | --- | --- |
| 隐藏 | 继续接收 | 可访问 | 暂时隐藏，新消息可恢复 |
| 清空历史 | 继续接收 | 仅清空边界之后 | 保留 |
| 删除个人会话 | 继续接收 | 按个人清空边界 | 隐藏并清空个人可见范围 |
| 退出/被移出群 | 不再接收 | 首期撤销群历史访问 | 同步失效状态 |
| 删除好友 | 禁止继续私聊发送 | 保留本人已有历史 | 显示关系结束 |

清空使用 `min_visible_seq`，不删除其他人的消息。空房间边界是 0，不能使用 `Long.MAX_VALUE`。隐藏不是退出群聊。

### 6.2 已读与未读

- 历史、搜索、同步均不更新已读。
- 显式阅读命令更新 `read_seq=max(old,new)`，不得超过当前最新消息序号。
- 发消息不能自动把此前未读的对方消息标为已读。
- 已读同步给本人其他设备。
- 未读排除本人消息，应用加入和清空边界，系统消息计数策略统一。
- 首期群阅读状态不要求展开逐消息完整阅读名单。

### 6.3 群权限

- 群主修改资料、移除成员、解散群；首期不增加复杂管理员角色。
- 普通成员只能邀请自己的好友，重复邀请幂等。
- 群主退出前先转让或解散；未实现转让时明确返回错误。
- 新成员默认只看加入后的消息，产品变更时另行定义。
- 移除后消息、搜索、事件和附件权限同时失效。
- 成员变化、系统消息、事件同事务完成。

### 6.4 撤回、引用、搜索

- 默认两分钟撤回窗口，配置化，仅发送者撤回自己的普通消息。
- 使用 `roomId + messageId`，增加消息版本并写事件，重复撤回幂等。
- 历史、搜索、引用和附件统一反映撤回，不通过旧缓存或事件泄漏原文。
- 引用必须指向同房间内本人可见消息；不能跨房间引用绕过权限。
- 搜索限定已授权房间，文本/代码首期采用受限分页查询，错误不能吞成无结果。
- 首期“待回复”规则为私聊最后一条有效人工消息来自对方且之后本人未回复；群待回复另行定义，不引入 AI 推断。

## 7. API 清单

下面为服务路径，外部前缀以 Nacos 实际路由为准。

### 7.1 会话与消息

| 方法 | 路径 | 作用 |
| --- | --- | --- |
| GET | `/im/v1/conversations` | 会话分页，全部/未读/待回复 |
| GET | `/im/v1/conversations/{roomId}` | 详情及权限 |
| PATCH | `/im/v1/conversations/{roomId}/preferences` | 置顶、免打扰、隐藏 |
| POST | `/im/v1/conversations/{roomId}/clear` | 个人历史清空 |
| POST | `/im/v1/conversations/{roomId}/read` | 显式已读 |
| POST | `/im/v1/messages` | HTTP 发送 |
| GET | `/im/v1/rooms/{roomId}/messages` | 历史游标分页 |
| GET | `/im/v1/rooms/{roomId}/messages/{messageId}` | 定位消息 |
| POST | `/im/v1/rooms/{roomId}/messages/{messageId}/recall` | 撤回 |
| GET | `/im/v1/rooms/{roomId}/search` | 分页搜索 |
| GET | `/im/v1/rooms/{roomId}/files` | 可见附件列表 |

历史响应包含 `items`、`nextCursor`、`hasMore`。页大小有服务端上限；会话列表按置顶、活跃时间和稳定房间 ID 排序，增量事件更新可能移动列表项，客户端按房间 ID 合并。

### 7.2 联系人、通知、群

| 方法 | 路径 | 作用 |
| --- | --- | --- |
| GET | `/im/v1/contacts` | 联系人 |
| GET | `/im/v1/users/search` | 用户搜索 |
| GET | `/im/v1/users/{userId}/card` | 最小公开名片 |
| POST | `/im/v1/contact-requests` | 申请 |
| POST | `/im/v1/contact-requests/{id}/accept` | 接受 |
| POST | `/im/v1/contact-requests/{id}/reject` | 拒绝 |
| PATCH | `/im/v1/contacts/{userId}/remark` | 备注 |
| DELETE | `/im/v1/contacts/{userId}` | 结束关系 |
| GET | `/im/v1/notices` | 分页通知 |
| POST | `/im/v1/notices/{id}/read` | 本人通知已读 |
| POST | `/im/v1/groups` | 建群 |
| GET / PATCH | `/im/v1/groups/{roomId}` | 群资料 |
| GET / POST | `/im/v1/groups/{roomId}/members` | 成员列表/邀请 |
| DELETE | `/im/v1/groups/{roomId}/members/{userId}` | 移除 |
| POST | `/im/v1/groups/{roomId}/leave` | 退出 |
| POST | `/im/v1/groups/{roomId}/dissolve` | 解散 |

创建及申请处理携带 `clientMutationId`。接受申请在同事务完成状态、双向联系人、私聊房间和用户事件。

### 7.3 同步与附件

| 方法 | 路径 | 作用 |
| --- | --- | --- |
| GET | `/im/v1/sync/bootstrap` | 同步基线 |
| GET | `/im/v1/sync/user-events` | 用户事件增量 |
| GET | `/im/v1/rooms/{roomId}/events` | 房间事件增量 |
| POST | `/im/v1/attachments` | OSS 私有上传 |
| GET | `/im/v1/attachments/{id}` | 本人上传元数据 |
| GET | `/im/v1/rooms/{roomId}/messages/{messageId}/attachments/{id}/download` | 鉴权下载 |

## 8. 逐文件施工方式

### 8.1 路径约定

本章及后续文件表采用目录别名，避免长路径遮蔽职责。每个条目均表示一个具体文件，不是笼统模块。

| 别名 | 绝对目录 |
| --- | --- |
| `CHAT` | `D:/GitHub/devSphere/devSphere-chat/devSphere-chat-server` |
| `CJ` | `D:/GitHub/devSphere/devSphere-chat/devSphere-chat-server/src/main/java/com/shutu` |
| `CR` | `D:/GitHub/devSphere/devSphere-chat/devSphere-chat-server/src/main/resources` |
| `CT` | `D:/GitHub/devSphere/devSphere-chat/devSphere-chat-server/src/test/java/com/shutu` |
| `AUTH` | `D:/GitHub/devSphere/shutu-auth/shutu-auth-server` |
| `AJ` | `D:/GitHub/devSphere/shutu-auth/shutu-auth-server/src/main/java/com/shutu` |
| `OSS` | `D:/GitHub/devSphere/shutu-module/shutu-oss/shutu-oss-server` |
| `OJ` | `D:/GitHub/devSphere/shutu-module/shutu-oss/shutu-oss-server/src/main/java/com/shutu` |
| `OCJ` | `D:/GitHub/devSphere/shutu-module/shutu-oss/shutu-oss-client/src/main/java/com/shutu` |
| `SEC` | `D:/GitHub/devSphere/shutu-commons/shutu-commons-security/src/main/java/com/shutu/commons/security` |
| `ROOT` | `D:/GitHub/devSphere` |

为减少影响原业务，新增桌面 IM 入口集中到 `CJ/im`。实体和 Mapper 继续复用现有表对应类。服务依赖保持单向，避免旧服务委托新服务后被新服务反向调用。

### 8.2 协议与模型：新增

| 文件 | 怎样写 |
| --- | --- |
| `CJ/im/protocol/ImRequests.java` | 嵌套请求 record：发送、撤回、已读、设置、建群、邀请、好友申请/处理；字符串 ID；Bean Validation；长度、数量上限 |
| `CJ/im/protocol/ImViews.java` | 消息、会话、成员、联系人、通知、附件、游标页、Bootstrap 和事件页；不直接返回实体 |
| `CJ/im/protocol/ImWsFrame.java` | 版本、requestId、类型、eventId、scope、eventSeq 和数据，区分请求、响应、事件 |
| `CJ/im/protocol/ImEventType.java` | 创建消息、撤回、已读、设置、成员、群资料、申请、关系变化枚举 |
| `CJ/im/protocol/ImErrorCode.java` | 统一业务错误及可重试属性 |
| `CJ/im/protocol/ImProtocolCodec.java` | 统一 JSON 和时间；校验帧和未知类型；旧数字映射；旧 data 字符串与新对象适配 |
| `CJ/im/protocol/ImExceptionHandler.java` | HTTP 异常统一响应；WS 复用错误模型；日志含请求标识，不含凭证和完整聊天正文 |

```java
public record SendMessage(
    String roomId,
    String clientMessageId,
    String kind,
    MessageBody body,
    String replyToMessageId
) {}

public record ReportRead(String messageSeq) {}

public record UpdatePreferences(
    Boolean pinned,
    Boolean muted,
    Boolean hidden,
    String clientMutationId
) {}
```

`MessageBody` 在协议模型内定义受控结构，不能任意 Map 直接入库。

### 8.3 Controller：新增

| 文件 | 怎样写 |
| --- | --- |
| `CJ/im/controller/ImConversationController.java` | 列表、详情、设置、清空、已读；身份取 `SecurityUser` |
| `CJ/im/controller/ImMessageController.java` | 发送、历史、定位、搜索、撤回、文件；限制查询大小 |
| `CJ/im/controller/ImContactController.java` | 联系人、用户搜索、名片、申请、处理、通知 |
| `CJ/im/controller/ImGroupController.java` | 建群、资料、成员和状态操作 |
| `CJ/im/controller/ImSyncController.java` | Bootstrap、用户和房间增量；游标错误明确返回 |
| `CJ/im/controller/ImAttachmentDownloadController.java` | 房间/消息/附件鉴权后流式响应，不接受对象存储路径 |

Controller 仅做认证上下文读取、协议校验和应用服务调用，不编排多步 SQL。

### 8.4 应用服务：新增

| 文件 | 怎样写 |
| --- | --- |
| `CJ/im/application/ImMessageCommandService.java` | 统一发送/撤回，事务写消息、房间、附件引用、事件；唯一冲突在事务外边界回查结果 |
| `CJ/im/application/ImMessageQueryService.java` | 热冷历史、单条、搜索、文件；先权限；查询不更新已读 |
| `CJ/im/application/ImConversationService.java` | 排序、未读、待回复、设置、清空、显式已读；批量取用户资料和统计，避免 N+1 |
| `CJ/im/application/ImContactService.java` | 申请状态机、接受/拒绝、备注、关系结束；条件更新与唯一约束 |
| `CJ/im/application/ImGroupService.java` | 群权限、成员状态；系统消息进入内部统一提交，不直接独立 save |
| `CJ/im/application/ImSyncService.java` | 一致同步基线、范围增量、成员失效、过期重置 |
| `CJ/im/application/ImEventService.java` | 在调用方事务内分配范围序号和插事件，不提前推送 |
| `CJ/im/application/ImCommandService.java` | 操作者、mutationId、payloadHash 幂等和结果回放 |
| `CJ/im/application/ImAttachmentService.java` | 内部校验 OSS 所有者、状态和元数据；保存引用；下载权限和内部引用查询 |

关键接口形态：

```java
MessageView send(Actor actor, SendMessage request);
MessageView recall(Actor actor, String roomId, String messageId,
                   String clientMutationId);
CursorPage<MessageView> history(Actor actor, String roomId,
                                String cursor, int limit);
void reportRead(Actor actor, String roomId, String messageSeq);
```

`Actor` 定义为应用层不可变身份上下文，包含 userId、sessionId、deviceId，不使用请求正文身份。

发送算法：

1. 规范化内容并计算请求摘要。
2. 查相同房间/发送者/clientMessageId；内容相同回放，不同报冲突。
3. 校验正文、附件状态、类型和引用。
4. 事务锁房间，重新确认成员/好友及房间状态。
5. 分配规范 ID、messageSeq，插消息，唯一键兜底。
6. 同事务保存附件引用和幂等结果所需摘要。
7. 更新房间最后消息和活跃时间。
8. 分配 eventSeq 并插事件。
9. 提交后 ACK。

事务方法通过 Spring 代理调用，避免同类自调用导致事务或异步注解失效。可以用独立事务组件或显式事务模板。远程 OSS/用户调用放在锁前，事务内只验证不可变结果与本地权限。

群与联系人多资源写入采用统一锁顺序：房间后按用户 ID 排序锁用户状态，避免反向锁死。

### 8.5 领域规则：新增

| 文件 | 怎样写 |
| --- | --- |
| `CJ/im/domain/ImAccessPolicy.java` | `requireReadableRoom`、`requireSendableRoom`、`requireGroupOwner`、`requireVisibleMessage`、`requireAttachmentAccess`；所有入口共用 |
| `CJ/im/domain/ImBodyValidator.java` | 文本、代码、附件数量、类型、大小、引用和 JSON 嵌套限制 |
| `CJ/im/domain/ImIdGenerator.java` | 规范消息/事件 ID；唯一节点配置，时钟回拨处理 |
| `CJ/im/domain/ImCursorCodec.java` | 签名游标及上下文绑定，版本升级与过期检查 |

### 8.6 新增持久化

| 文件 | 怎样写 |
| --- | --- |
| `CJ/im/persistence/ImEventRecord.java` | 映射事件，不直接作为 API 视图 |
| `CJ/im/persistence/ImEventMapper.java` | 范围查询、插入、发布租约、成功/失败更新 |
| `CR/mapper/ImEventMapper.xml` | 范围序号分页与条件租约 SQL；多节点不靠进程内锁 |
| `CJ/im/persistence/ImCommandRecord.java` | 命令键、摘要和结果 |
| `CJ/im/persistence/ImCommandMapper.java` | 操作者和幂等键查询、插入 |
| `CR/mapper/ImCommandMapper.xml` | 唯一冲突处理，查询不能跨用户 |
| `CJ/im/persistence/ImUserState.java` | 用户事件序号 |
| `CJ/im/persistence/ImUserStateMapper.java` | 幂等初始化、锁行、递增 |
| `CR/mapper/ImUserStateMapper.xml` | 同事务用户范围序号分配 |
| `CJ/im/persistence/ImAttachmentReference.java` | 消息附件及不可变元数据 |
| `CJ/im/persistence/ImAttachmentReferenceMapper.java` | 房间/消息/附件定位和内部引用查询 |
| `CR/mapper/ImAttachmentReferenceMapper.xml` | 按消息序号分页文件，遵守可见边界 |

### 8.7 修改现有实体

| 文件 | 怎样改 |
| --- | --- |
| `CJ/model/entity/Message.java` | 增加序号、版本、结构化正文、摘要和撤回字段，JSON TypeHandler；保留兼容字段 |
| `CJ/model/entity/MessageArchive.java` | 热冷规范字段一致，归档键不只依赖旧主键 |
| `CJ/model/entity/Room.java` | 消息/事件序号、规范最后消息和状态 |
| `CJ/model/entity/UserRoomRelate.java` | 成员、加入、已读、清空边界、偏好和版本，旧 isDeleted 仅兼容 |
| `CJ/model/entity/UserFriendRelate.java` | 关系状态与业务键 |
| `CJ/model/entity/RoomGroup.java` | 群状态、版本、名称和头像约束 |
| `CJ/model/entity/NoticeMessage.java` | 结构化申请状态、业务键，不再用混杂自然语言当状态 |

### 8.8 修改现有 Mapper

| 文件 | 怎样改 |
| --- | --- |
| `CJ/mapper/MessageMapper.java` | 房间+规范 ID、序号分页、幂等和搜索方法 |
| `CR/mapper/MessageMapper.xml` | 消息 SQL 带 room_id；不能依赖旧主键跨分表唯一 |
| `CJ/mapper/RoomMapper.java` | 锁行、序号和最后消息更新 |
| `CR/mapper/RoomMapper.xml` | 事务内锁定；旧消息不能覆盖新状态 |
| `CJ/mapper/UserRoomRelateMapper.java` | 单调已读、成员更新、批量会话/未读 |
| `CR/mapper/UserRoomRelateMapper.xml` | 带本人条件，应用加入、清空和已读边界 |
| `CJ/mapper/NoticeMessageMapper.java` | 收件人读更新和申请条件更新 |
| `CR/mapper/NoticeMessageMapper.xml` | 处理必须状态 PENDING，已读必须收件人 |
| `CJ/mapper/MessageArchiveMapper.java` | 带房间/序号归档查询、幂等插入和对账 |
| `CR/mapper/MessageArchiveMapper.xml` | 如需自定义 SQL 则新增，保留规范 ID 和版本 |

### 8.9 旧接口收敛

| 文件 | 怎样改 |
| --- | --- |
| `CJ/controller/ChatController.java` | 会话、历史、搜索、撤回适配新服务；补旧前端已读兼容映射 |
| `CJ/controller/GroupChatController.java` | 群操作进入 ImGroupService |
| `CJ/controller/FriendController.java` | 备注和删除进入新联系人服务 |
| `CJ/controller/NoticeMessageController.java` | 申请通知进入新服务；旧 GET 已读仅兼容，新接口 POST |
| `CJ/service/impl/MessageServiceImpl.java` | 去掉查历史自动已读；委托新查询/命令 |
| `CJ/service/impl/RoomServiceImpl.java` | 委托会话/群服务，停止独立插系统消息 |
| `CJ/service/impl/UserFriendRelateServiceImpl.java` | 停止删除共享房间，转换状态 |
| `CJ/service/impl/NoticeMessageServiceImpl.java` | 去掉提交前推送，以事务事件驱动 |

## 9. WS、多节点和事件逐文件方案

### 9.1 连接与认证

| 文件 | 怎样改 |
| --- | --- |
| `CJ/websocket/NettyServer.java` | 端口、路径、心跳、帧大小、缓冲配置化；业务执行器；完整关闭生命周期 |
| `CJ/websocket/Handler/AuthHandler.java` | 精确路径 /ws；桌面 Header 认证，旧参数脱敏兼容；绑定用户/会话/设备/过期时间 |
| `CJ/websocket/Handler/WebSocketServerHandler.java` | 新旧帧分发、结构化错误、PONG；数据库/Redis/远程调用移出 event loop |
| `CJ/websocket/service/WebSocketService.java` | 区分本地投递、全设备路由、会话断连 |
| `CJ/websocket/service/serviceImpl/WebSocketServiceImpl.java` | 共用命令服务；本地与跨节点扇出；检测可写性和慢连接，不无限堆积 |
| `CJ/websocket/adapter/WSAdapter.java` | 新旧 DTO 转换，禁止生成缺消息/房间 ID 的伪聊天事件 |
| `CJ/service/impl/UserLocationServiceImpl.java` | 多连接租约；断开仅删自身，节点失联自动过期 |
| `CR/scripts/remove_user_location.lua` | 按连接及租约条件删除，防旧连接删新位置 |
| `CJ/sse/SseServer.java` | 保留旧端兼容，改连接级管理；旧连接回调不能删除新连接 |

会话认证不能仅握手检查：撤销事件及时断连，周期校验补偿丢失事件；过期不得继续发送。旧 RTC 信令也必须做关系和参与者权限限制，不能形成任意用户转发通道。

### 9.2 新增事件组件

| 文件 | 怎样写 |
| --- | --- |
| `CJ/im/messaging/ImOutboxPublisher.java` | 数据库租约领取，发布到独立 `im:event:v2`，成功更新状态，失败退避 |
| `CJ/im/messaging/ImEventStreamListener.java` | 事件引用消费、权限投影和路由；处理后 XACK，失败保留待恢复 |
| `CJ/im/messaging/ImEventProjector.java` | 当前状态投影，处理撤回、加入、清空和权限失效，不盲发旧 payload |

### 9.3 现有消息机制收敛

| 文件 | 怎样改 |
| --- | --- |
| `CJ/config/RedisStreamConfig.java` | 新旧流分开；建组同时建流；只忽略 BUSYGROUP，其他失败报告 |
| `CJ/config/RedisPubSubConfig.java` | 节点路由订阅及生命周期 |
| `CJ/common/listener/RouteMessageListener.java` | 仅投本机，防路由循环；不记录完整正文 |
| `CJ/common/listener/MessageStreamListener.java` | 排空旧流，解析放入异常边界，进入统一幂等写入 |
| `CJ/common/listener/PrivateMessageListener.java` | 排查旧触发链，收敛防重复 |
| `CJ/common/listener/GroupMessageListener.java` | 同上，系统消息不绕事务 |
| `CJ/common/listener/DlqMessageListener.java` | 统一死信落库，成功后确认，解析失败也可诊断 |
| `CJ/common/listener/DeadLetterQueueListener.java` | 合并重复机制，停止仅打印即确认的独立链路 |
| `CJ/task/MessageRetryTask.java` | 全消费组 pending 接管，按 Redis 版本使用自动认领或兼容方案 |
| `CJ/config/NodeConfig.java` | 节点/消费者唯一，可追踪；防旧租约误认新节点 |

Stream 清理考虑 pending 与补偿期，不粗暴按长度删除未处理数据。发布成功不代表接收方已读。

### 9.4 缓存

优先完成数据库正确性再优化。已有缓存需遵守：不把 64 位 Snowflake 转浮点 score；使用可安全表示的房间序号或字符串有序方案；更新按消息标识替换；撤回及权限失效缓存；缓存异常不得返回伪空历史。

## 10. 断线同步

Bootstrap 返回：

```text
currentUser
capabilities
userEventWatermark
conversations[]
  roomId
  membershipStatus
  membershipVersion
  latestMessageSeq
  roomEventWatermark
  readSeq
  minVisibleSeq
  pinned / muted / hidden
noticeSummary
```

Bootstrap 是一致快照：在同一数据库快照内读取用户水位、会话和房间水位，避免不同查询时点产生缺口。第一阶段明确账号会话数量和群规模上限，超限报错，不静默截断；后续大规模场景再设计快照分页。

客户端流程：

1. 建立认证连接，暂存实时事件。
2. 获取 Bootstrap 一致基线。
3. 重建联系人、权限和会话状态。
4. 对本地缓存房间拉取范围事件增量。
5. 拉取用户范围增量。
6. 合并暂存事件，按 ID/版本去重。
7. 当前房间按需补历史。
8. 真正展示并阅读后才显式上报已读。

增量页包含 `items/nextCursor/hasMore/upperBound`；即使过滤无权事件也推进扫描边界。事件过期返回 `SYNC_RESET_REQUIRED`，客户端重新 Bootstrap 和按需重建缓存。历史消息不随事件过期一起消失。

## 11. 认证逐文件方案

| 文件 | 怎样写 |
| --- | --- |
| `AJ/controller/DesktopSessionController.java` | 新增桌面登录、刷新、当前退出、设备列表、设备撤销 |
| `AJ/service/DesktopSessionService.java` | 签发、轮换、注销和撤销接口 |
| `AJ/service/Impl/DesktopSessionServiceImpl.java` | 复用账号密码/验证码；每设备独立；刷新 CAS；清缓存并发布失效事件 |
| `AJ/model/entity/DesktopSessionEntity.java` | 会话映射，Token 仅存哈希 |
| `AJ/model/dto/DesktopSessionDTO.java` | 登录、刷新、设备与凭证响应；明确刷新幂等参数 |
| `AJ/dao/DesktopSessionDao.java` | 哈希查找、版本更新和撤销 |
| `AUTH/src/main/resources/mapper/DesktopSessionDao.xml` | 刷新检查未撤销/未过期/版本；退出只当前会话 |
| `SEC/cache/TokenStoreCache.java` | 会话/设备/过期上下文，兼容旧缓存；新 Token 可用摘要作为缓存 key |
| `SEC/user/UserDetail.java` | 可选会话字段，不破坏旧调用 |
| `SEC/utils/TokenUtils.java` | Header 为桌面标准；保持旧裸值/Bearer/参数兼容，日志脱敏 |
| `AJ/service/Impl/SysUserTokenServiceImpl.java` | 核查旧 Token 替换缓存；旧退出不误撤销独立桌面会话 |

刷新响应丢失必须有确定语义：相同刷新请求在短重试窗口回放同一轮换结果，或明确重新登录。不可无条件重用旧 Refresh Token。会话失效事件加速断连，周期校验补偿丢失。

## 12. 私有附件逐文件方案

### 12.1 流程与事务

```text
上传 → OSS READY → 聊天校验所有者和状态
     → 消息事务写附件引用 → 接收者通过消息上下文鉴权下载
```

上传成功但消息失败可重试；聊天引用是使用事实。孤儿清理前查询聊天引用，查询失败跳过删除，避免异步标记延迟导致误删。

### 12.2 文件

| 文件 | 怎样写 |
| --- | --- |
| `OJ/controller/ImAttachmentController.java` | IM 私有流式上传和本人元数据；返回 attachmentId |
| `OJ/controller/InternalImAttachmentController.java` | 内部元数据校验和私有流读取；服务认证；网关禁止外部访问 |
| `OJ/entity/ImAttachmentEntity.java` | 所有者、key、名称、类型、大小、哈希、状态 |
| `OJ/dao/ImAttachmentDao.java` | 插入、完成/失败条件更新 |
| `OSS/src/main/resources/mapper/ImAttachmentDao.xml` | 带所有者和原状态，不接受客户端对象路径 |
| `OJ/service/ImAttachmentStorageService.java` | 上传、读取、删除、校验接口 |
| `OJ/service/impl/ImAttachmentStorageServiceImpl.java` | 服务端算哈希、实际大小/图片尺寸校验、半成品清理 |
| `OJ/cloud/PrivateImObjectStorage.java` | 私有目录/bucket 的存储适配，独立于公开 URL 语义 |
| `OCJ/dto/ImAttachmentDTO.java` | 内部元数据，不暴露磁盘绝对路径和长期公开地址 |
| `OCJ/feign/ImAttachmentFeignClient.java` | 元数据内部查询；下载流可用专用流式 HTTP 客户端，避免默认解码器整文件缓存 |
| `OJ/task/ImAttachmentCleanupTask.java` | 超时半成品和确认无引用文件；引用查询失败不删除 |
| `OJ/config/LocalFileResourceConfig.java` | 保留原公开映射兼容；私有 IM 目录置于该映射之外 |

通用 `OssController`、`UploadDTO` 保持原业务，不直接改成 IM 专用。

首期下载采用鉴权代理：认证用户、房间、消息可见边界、附件关系、撤回状态通过后再流式输出。退出群或撤回阻止后续下载；已保存到用户本机的文件无法远程收回。

## 13. 网关、配置和归档

| 文件/配置 | 怎样改 |
| --- | --- |
| `ROOT/shutu-gateway/src/main/java/com/shutu/gateway/route/NacosRouteDefinitionRepository.java` | 核查动态刷新与非法配置报告，不硬编码开发地址 |
| `ROOT/deploy/nacos/gateway-im.example.json` | 新增无密钥路由示例：认证、聊天、OSS、WS，明确内部接口不对外 |
| Nacos `gateway.json` | 实际外部前缀、目标服务、WS Upgrade 和路由顺序；不冒充已核实的线上值 |
| 实际 TLS 入口 | WSS、超时、请求大小和连接上限；按现有部署工具落实 |
| `CJ/im/config/ImProperties.java` | 类型化限制、心跳、撤回、事件保留、附件和重试配置 |
| `CJ/im/config/ImSchedulingConfig.java` | 明确调度启用和专用线程，确保补偿任务执行 |
| `CJ/config/ThreadPoolConfig.java` | 有界业务线程池、拒绝策略及指标 |
| `CR/bootstrap.yml` | 环境配置和灰度开关，保留现有未提交修改 |
| `CR/sharding-config.yml` | 新单表注册、房间分片、归档路由和实际约束验证 |
| `CJ/config/ShardingDataSourceConfig.java` | 保留已有资源加载修复，验证事务使用同一逻辑数据源 |
| `CHAT/pom.xml` | 统一 MyBatis Plus 版本来源，加入必要验证和集成测试依赖，不任意升级全部框架 |
| `CJ/task/MessageArchiverTask.java` | 归档保留规范 ID/序号/版本，源删除带分片键，失败可恢复 |
| `CJ/service/impl/MessageArchiveServiceImpl.java` | 归档幂等、热冷查询一致、错误不吞成无历史 |

已检查配置中见 `@EnableAsync`，未确认聊天运行上下文已启用调度；实施时核实 `@EnableScheduling`。归档事务能力通过实际 ShardingSphere 测试后再开启。

## 14. 数据迁移文件

本次未确认项目统一生效的迁移工具，先规划版本 SQL 和可审查回填程序，接入现有发布流程。

| 文件 | 内容 |
| --- | --- |
| `ROOT/deploy/sql/im/V001__preflight.sql` | 只读检查分表、重复关系/标识、归档冲突和数据量 |
| `ROOT/deploy/sql/im/V002__add_message_sequence_fields.sql` | 热冷表和房间增加可空迁移字段 |
| `ROOT/deploy/sql/im/V003__add_membership_and_preferences.sql` | 成员、可见、已读和设置 |
| `ROOT/deploy/sql/im/V004__create_im_event_and_command.sql` | 事件、用户状态、幂等及附件引用 |
| `ROOT/deploy/sql/im/V005__create_desktop_session.sql` | 认证库桌面会话 |
| `ROOT/deploy/sql/im/V006__create_private_attachment.sql` | OSS 私有附件 |
| `ROOT/deploy/sql/im/V007__validate_and_add_constraints.sql` | 回填后对账、唯一及非空约束 |
| `CJ/im/migration/ImLegacyMessageBackfillJob.java` | 按房间分批回填，dry-run、进度和续跑；默认不自动运行 |
| `ROOT/docs/im-backend-migration-runbook.md` | 备份、停写、排空、执行、对账、灰度和回退 |

## 15. 九页后续场景逐文件方案

基础 IM 之后在现有聊天部署单元内增加业务包，先不增加微服务数量。每个包保持独立业务状态与权限。

### 15.1 公开主页与发现

| 文件 | 内容 |
| --- | --- |
| `CJ/desktop/discovery/DiscoveryController.java` | 意图、计划、城市、时间和分页条件 |
| `CJ/desktop/discovery/DiscoveryService.java` | 明确规则筛选排序，节点与兴趣/计划连接原因，不伪造匹配分 |
| `CJ/desktop/discovery/PublicProfileController.java` | 本人编辑与访客公开视图区分 |
| `CJ/desktop/discovery/PublicProfileService.java` | 字段公开范围，私有内容不进入发现或公开 AI |
| `CJ/desktop/discovery/PublicProfileModels.java` | 兴趣、故事、媒体、可见范围及请求视图 |
| `CJ/desktop/discovery/PublicProfileMapper.java` | 公开资料扩展保存与查询 |
| `CR/mapper/PublicProfileMapper.xml` | 批量公开查询，不直接输出完整 UserDetail |

### 15.2 公开 AI 接待

| 文件 | 内容 |
| --- | --- |
| `CJ/desktop/host/PublicHostController.java` | 访客接待会话、问题、回复和联系真人 |
| `CJ/desktop/host/PublicHostService.java` | 开关、访客隔离和回复生命周期 |
| `CJ/desktop/host/PublicKnowledgeService.java` | 只检索明确授权公开内容，来源与版本可追踪 |
| `CJ/desktop/host/PublicHostModels.java` | 会话、回复、引用和授权版本 |
| `CJ/desktop/host/PublicHostMapper.java` | 会话、消息和来源关系 |
| `CR/mapper/PublicHostMapper.xml` | 查询同时约束访客与被访问者 |
| `CJ/desktop/agent/AgentModelClient.java` | 模型供应商、超时、取消、流式协议，密钥仅服务端 |

公开接待不读取私人 Agent 历史。撤销授权后阻止新检索并处理缓存引用。

### 15.3 共同体验

| 文件 | 内容 |
| --- | --- |
| `CJ/desktop/experience/ExperienceController.java` | 创建、邀请、接受、拒绝、步骤、结束 |
| `CJ/desktop/experience/ExperienceService.java` | 双方接受后激活，业务参与者映射聊天房间 |
| `CJ/desktop/experience/ExperienceModels.java` | 参与者、邀请、步骤、材料、roomId 和版本 |
| `CJ/desktop/experience/ExperienceMapper.java` | 状态持久化和条件更新 |
| `CR/mapper/ExperienceMapper.xml` | 重复接受不创建多个房间，旧步骤不覆盖新步骤 |

“继续私聊”遵守联系人规则，不自动添加好友。

### 15.4 活动空间与讨论

| 文件 | 内容 |
| --- | --- |
| `CJ/desktop/activity/ActivityController.java` | 创建、列表、详情、字段和状态 |
| `CJ/desktop/activity/ActivityService.java` | 活动、成员权限、讨论房间关联 |
| `CJ/desktop/activity/ActivityDiscussionController.java` | 按活动权限进入统一 IM 命令 |
| `CJ/desktop/activity/ActivityModels.java` | 属性、成员、字段、材料、讨论根消息和版本 |
| `CJ/desktop/activity/ActivityMapper.java` | 同一活动实体支持表格/看板/日历筛选 |
| `CR/mapper/ActivityMapper.xml` | 授权查询与版本更新 |

表格、看板和日历不建三套活动实体。线程增加明确的 `threadRootMessageId`，引用回复不自动等于完整讨论线程。

### 15.5 私人 Agent 与时间协调

| 文件 | 内容 |
| --- | --- |
| `CJ/desktop/agent/PrivateAgentController.java` | 本人会话、草稿、版本、显式执行 |
| `CJ/desktop/agent/PrivateAgentService.java` | 私人对话和结构草稿，创建活动走独立确认命令 |
| `CJ/desktop/agent/AgentDraftModels.java` | 草稿、来源、版本、工具状态和确认 |
| `CJ/desktop/agent/AgentDraftMapper.java` | 所有者约束和乐观版本 |
| `CR/mapper/AgentDraftMapper.xml` | 所有 SQL 带所有者，保存草稿不创建活动 |
| `CJ/desktop/agent/SchedulingController.java` | 候选时间、授权反馈、预览和显式发送 |
| `CJ/desktop/agent/SchedulingService.java` | 忙闲汇总、候选计算、预览版本和发送幂等 |
| `CJ/desktop/agent/SchedulingModels.java` | 时区、候选、来源、授权、预览和邀请状态 |
| `CJ/desktop/agent/SchedulingMapper.java` | 协调任务、授权和结果 |
| `CR/mapper/SchedulingMapper.xml` | 版本及幂等条件，重复执行不重复邀请 |

```text
草稿保存 ≠ 活动创建
活动创建 ≠ 邀请发送
时间可用 ≠ 确认参加
邀请预览 ≠ 邀请已发送
```

### 15.6 后续迁移

| 文件 | 内容 |
| --- | --- |
| `ROOT/deploy/sql/im/V101__public_profile_and_discovery.sql` | 公开资料、兴趣、故事、媒体授权、发现计划 |
| `ROOT/deploy/sql/im/V102__public_host.sql` | 接待、消息、知识引用和授权版本 |
| `ROOT/deploy/sql/im/V103__shared_experience.sql` | 邀请、参与者、步骤、材料、房间 |
| `ROOT/deploy/sql/im/V104__activity_workspace.sql` | 活动、成员、字段、材料、讨论 |
| `ROOT/deploy/sql/im/V105__private_agent_and_scheduling.sql` | 私人会话、草稿、协调、忙闲授权和邀请 |

对应阶段才实施，不让基础 IM 上线依赖全部扩展。AI 功能还需要供应商、额度、取消、超时和授权撤销验收，不能只接一个生成接口即宣告完成。

## 16. 测试文件与验收

### 16.1 集成测试

| 文件 | 必测内容 |
| --- | --- |
| `CT/im/MessageCommandIT.java` | 并发幂等、正文冲突、事务回滚、ACK 丢失重试 |
| `CT/im/MessageQueryIT.java` | 历史不改已读、热冷分页、清空与加入边界 |
| `CT/im/RoomAccessIT.java` | 非成员发送/搜索/同步/下载被拒绝，移除立即失效 |
| `CT/im/ContactAndGroupIT.java` | 并发接受、建群重试、群权限和成员变化 |
| `CT/im/OutboxRecoveryIT.java` | Redis 停止、发布崩溃、重复与 pending 接管 |
| `CT/im/SyncRecoveryIT.java` | 离线期间新增/撤回/清空/移除/设置恢复，游标重置 |
| `CT/im/MultiNodeWebSocketIT.java` | 同用户多节点多设备，旧连接回调，慢连接 |
| `CT/im/ShardingTransactionIT.java` | 实际分片下消息/房间/事件原子性，归档不覆盖 |
| `AUTH/src/test/java/com/shutu/DesktopSessionIT.java` | 多设备、刷新竞争、按会话退出、撤销和过期 |
| `OSS/src/test/java/com/shutu/ImAttachmentIT.java` | 越权、伪造元数据、中断、大小和孤儿清理 |

事务、Stream、分片验证使用真实 MySQL、Redis 或 Testcontainers 等效环境。Mock 不能证明这些性质。实施时使用项目实际测试插件执行集成测试，不让 `*IT` 因默认命名规则未被运行。

### 16.2 按页面动作验收

| 操作 | 完成条件 |
| --- | --- |
| 打开聊天 | 本人可见会话、头像、最后消息、未读一致 |
| 发送和重试 | 数据库一条，各设备规范 ID 一致 |
| 代码块 | 文本/语言保真，不能执行 HTML，搜索可用 |
| 图片/文件 | 上传引用下载闭环，其他房间无权获取 |
| 历史滚动 | 分页不重漏，不自动清未读 |
| 群文件 | 只列可见消息范围附件 |
| 设备 A 阅读 | B 同步本人已读 |
| 撤回 | 在线即时，离线重连也保持撤回 |
| 接受申请 | 状态、双向关系、唯一私聊一致 |
| 隐藏和空房间清空 | 权限正确，未来消息仍可见 |
| 被移除 | 发送、历史、搜索、同步、附件均失效 |
| 免打扰 | 持久化并多端同步，消息仍保存 |
| 退出设备 | 当前失效，其他设备独立有效 |

视觉按原九图由前端验收，本表不证明像素一致。公开接待、体验、Agent、活动和时间协调分别增加真实业务验收，不使用固定成功响应代替。

## 17. 实施阶段

### 阶段一：协议与迁移准备

冻结 ID、序号、ACK、错误和游标；编写预检/增量迁移；对账热冷数据；统一前端消息类型和字符串 ID；定义认证与附件协议。

完成条件：接口可供前端开发，迁移在数据库副本通过，没有未解释的标识冲突。

### 阶段二：单节点基础闭环

完成认证、联系人、群聊、文本图片文件、历史、已读、搜索、撤回、会话设置和群文件。

完成条件：两个真实测试账号完成聊天页基本操作，历史与未读互不误改，无固定成功数据。

### 阶段三：可靠投递与多端

数据库发件箱、新事件流、多节点、多设备、接管、Bootstrap、增量、撤销和附件权限。

完成条件：通过断网、重试、节点退出、Redis 暂停，重复不重复落库，离线可恢复撤回与权限变化。

### 阶段四：场景连接

公开名片申请联系、体验双方接受、活动讨论权限接入；未实现能力返回真实状态。

完成条件：不同业务进入 IM 的身份、房间与权限正确，不把演示功能标为上线。

### 阶段五：九页扩展

按第 15 节实现公开接待、私人草稿、活动空间、线程和协调。逐项验收公开/私人隔离、授权、确认和幂等。

## 18. 灰度、切换与回退

建议配置：

```yaml
im:
  api-v1-enabled: true
  protocol-v2-enabled: true
  database-first-send-enabled: true
  event-publisher-enabled: true
  legacy-ingress-enabled: true
  public-host-enabled: false
  private-agent-enabled: false
  activity-enabled: false
```

1. 备份和只读预检。
2. 添加兼容字段、新表和索引。
3. 在明确停写窗口回填，或采用另行验证的在线迁移。
4. 排空旧 Stream 和 pending，再切旧入口委托统一命令服务。
5. 测试账号开放新协议，消息、事件、未读、附件对账。
6. 扩大灰度。
7. 不再依赖后再移除旧写链路。

回退关闭新入口和新增业务开关，保留消息与事件。新结构产生数据后，不能直接降回完全不识别新数据的旧程序；保留已支持新结构的兼容服务版本。数据库降级与业务代码回退分开编写步骤。

## 19. 最终交付与首期完成标准

实施完成应交付：

1. 基础 IM 后端与旧接口兼容。
2. 桌面认证会话、设备管理和撤销。
3. 私有附件上传、引用、预览和鉴权下载。
4. HTTP、WS、同步接口与错误码文档。
5. 增量 SQL、回填工具、对账和迁移手册。
6. 真实 MySQL/Redis/分片集成测试结果。
7. 两账号、多设备、多节点验收记录。
8. 九页能力状态与后续依赖清单。

首个里程碑为第 01 张聊天页的基础业务真实可用，并让其余八页复用身份、联系人、消息、附件和通知。随后用独立业务状态实现公开接待、共同体验、私人 Agent、活动与时间协调。

本文是实施计划，不是代码完成或运行验收证明。
