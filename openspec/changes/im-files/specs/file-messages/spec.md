# Spec Delta

## Purpose

定义 `image`/`file`/`sticker` 文件类消息的内容契约、发送前 Files 预留与本事务确认、撤回和引用生命周期、消息上下文的读授权签发，以及 WebSocket protocol v3 子协议协商与 Realtime/同步边界。消息只引用 file_id，不复制文件元数据；文件字节和对象 URL 永不进入消息、实时帧或同步数据。

## ADDED Requirements

### Requirement: 文件类消息内容契约
消息内容类型 SHALL 保持 `text/plain` 并新增且仅新增 `image`、`file`、`sticker` 三种文件类显示语义；文件类消息的 `content` SHALL 恰好是规范紧凑 JSON `{"file_id":"<十进制雪花>"}`，仅包含 `file_id` 一个键，值为正十进制雪花字符串，不包含空白、未知字段、重复键、数组、URL、base64、文件名、MIME、尺寸或其它客户端元数据。每条文件类消息 SHALL 恰好引用一个文件。请求指纹 SHALL 继续使用 `SHA-256(content_type + 0x00 + content)`；相同 `client_msg_id` 的文件类消息重试 SHALL 发送完全相同的 `content_type` 与 content 字节，不同文件/语义 SHALL 以 `message_conflict` 拒绝。未知内容类型 SHALL 返回 `invalid_content_type`，非法 JSON、多个文件、未知字段或超过既有 8192 字节上限 SHALL 返回 `invalid_content`。本变更 SHALL NOT 为消息增加文件列、消息文件表或从 Files 复制的元数据。

#### Scenario: 合法文件消息内容
- **WHEN** 客户端发送 `content_type=image`、`content={"file_id":"<十进制雪花>"}`（无任何额外键/空白）
- **THEN** 服务端按文件类消息校验并接受该内容形状；消息历史、`last_message`、同步与 WS 消息只携带该规范 content，文件展示元数据必须经 Files 获取

#### Scenario: 非规范或含元数据的内容被拒绝
- **WHEN** 客户端提交带空格/换行、额外键、数字 `file_id`、多文件数组、URL/base64、filename/size/content_type 字段或非法 JSON 的 image/file/sticker 内容
- **THEN** 服务端返回 `400 invalid_content`，不分配消息序号，不写消息/事件，也不调用 Files 预留

#### Scenario: 未知类型与超长内容
- **WHEN** 客户端提交未冻结的 `content_type`，或文件类 content 超过 8192 字节
- **THEN** 服务端分别以 `invalid_content_type` / `invalid_content` 拒绝，不返回成功 ACK

#### Scenario: 同键重试与冲突
- **WHEN** 同一 `(room_id,sender_id,client_msg_id)` 已提交，重试的 `content_type` 与 content 字节完全相同或不同
- **THEN** 相同指纹返回原最小 ACK 且完全跳过 Files 调用；不同指纹返回 `message_conflict`；撤回后仍按原请求指纹处理

### Requirement: 文件消息发送前预留、本地事务与幂等
对 image/file/sticker 新消息，Collaboration SHALL 先校验内容并快速预检查已有幂等键，再在数据库事务外预生成 message_id 并调用 Files 内部 reserve；只有 reserve 成功才进入本地 PostgreSQL 事务。发送资格 SHALL 以当前服务端事实决定：`image`/`file` 只允许文件上传 owner；本变更的 `sticker` 也只允许上传 owner（按 lead 范围，活跃收藏关系及收藏路径由后续 `im-stickers` 交付；Files 侧 favorite 引用/用途接口先就绪，但本变更 Collaboration 不生成 favorite 断言）。Files 校验 ready、用途、owner 与安全位图等自身事实；Collaboration SHALL NOT 仅凭客户端声明、消息 content_type 或 file_id 可猜性授予资格。事务内 SHALL 锁房间、重查原键、重验 active 状态/成员/禁言/好友门禁（适用时），使用预生成 message_id 写消息、room_events 与 `message.created` Outbox，并在同一事务写入最小 `file.reference.confirmed` Outbox；整个数据库事务内 SHALL NOT 有外部网络调用。事务失败或并发同键竞争 SHALL NOT 写消息/确认事件；已预留下的未确认预留在 Files 对账后释放或确认，不能造成越权或永久泄漏。已有同键请求 SHALL 返回原 ACK，不能因文件后来失效、被移除或群解散而调用 Files。

#### Scenario: 文件消息发送成功
- **WHEN** 活跃成员发送一条合法 image 消息，且文件为本人上传、ready 且为安全位图，房间当前允许发送
- **THEN** Collaboration 预生成 message_id、Files reserve 成功、本地事务在同一次提交中写消息、房间序号/变更日志、Router 用 `message.created` Outbox 与 Files 用 `file.reference.confirmed` Outbox；提交后才返回 persisted ACK

#### Scenario: 非 owner 或失败的文件消息
- **WHEN** 发送者不是文件上传 owner（image/file 或本变更的 sticker），文件未 ready/被删除/类型不符，或 Files reserve 拒绝/不可用
- **THEN** 服务端返回稳定不可用或依赖错误，不分配消息序号、不写消息/room_event/Outbox/已读；不向客户端泄露其他用户文件是否存在

#### Scenario: 已提交同键不再调用 Files
- **WHEN** 发送者用同一 `client_msg_id` 重试已经提交的文件消息，即使该文件后来已被撤回引用释放或房间已解散
- **THEN** 快速预检查在调用 Files 前返回原 ACK；不同指纹返回 `message_conflict`

#### Scenario: 并发同键与失去资格
- **WHEN** 同一文件消息的两个请求并发到达，或 Files reserve 后发送者被禁言/移出/好友门禁变化导致本地事务失败
- **THEN** 最多一个请求写消息/确认事件；失败请求不写任何本地消息/Outbox，无 ACK 丢失时由 Files 对账处理其未确认预留；任何失败都不产生未授权读取

#### Scenario: 事务内无外部调用
- **WHEN** 检查消息发送的数据库事务边界并模拟 Files/Identity 在事务期间不可用
- **THEN** 事务只使用已取得的 reserve 结果与本地数据库，不发起 Files 网络调用；Files 不可用时在事务开始前即返回依赖错误或保留幂等 ACK

#### Scenario: sticker 收藏路径边界
- **WHEN** 非 owner 尝试发送 sticker，而服务端当前不存在活跃收藏事实（smoke 场景属于 im-stickers 未交付）
- **THEN** 该发送被拒绝，Files 引用表或上传 owner 都不能被当作收藏资格；本变更不声称活跃收藏 sticker 发送已完成

### Requirement: 撤回、成员/解散生命周期与读授权拒绝
撤回 SHALL 沿用既有语义：仅发送者、可见、active 成员、无管理员代撤，清空 content、保留 `content_type`、递增消息 version、写既有 `message.updated` Outbox；若旧消息为文件类，同一事务 SHALL 捕获旧 file_id 并写 `file.reference.released`（消息新版本）。撤回 SHALL NOT 改变请求指纹或删除收藏引用（收藏本变更不实现）。新文件读授权 SHALL 只在当前持久事实仍允许时签发：消息存在、所在房间 active、请求者当前 active 成员且消息在其 `join_seq` 之后、消息未撤回、content 当前确实引用该 file_id；成员移除/退出、群解散、消息撤回或重入后旧消息不可见时，新的 grant 请求 SHALL 被拒绝。成员退出/移除、好友删除/拉黑 SHALL NOT 释放消息文件引用（direct 既有历史在 active 单聊成员间继续可读）；群解散 SHALL 生成房间范围释放，批量释放该房间 message 与 room_avatar 引用，但保留用户级收藏引用。群解散 SHALL NOT 逐消息枚举、不得改变历史消息正文。新 grant 的拒绝是即时的；已签发 grant 最多在 30s TTL 内继续有效，已经开始的字节流不因 revoke 中断。

#### Scenario: 撤回文件消息
- **WHEN** 文件类消息发送者成功撤回该消息
- **THEN** content 被清空、`content_type` 保留、version 递增，同一事务写 `message.updated` 与 `file.reference.released`；之后新 grant 请求被拒绝，旧 grant 在剩余 TTL 内至多有效 30s

#### Scenario: 成员移除或退出后新 grant 被拒
- **WHEN** 用户不再 active 成员或已退出，尝试为群内旧消息中的文件请求 grant，或用户在群解散后尝试读取文件
- **THEN** grant 端点即时拒绝签发，Files 不会收到新 grant；消息引用不被成员退出/移除事件释放；群解散仅由房间 scope release 回收引用

#### Scenario: 解除好友不撤销既有单聊历史文件读取
- **WHEN** 一段既有 active direct 房间中的好友关系解除后，双方作为 active direct 成员请求历史消息文件 grant
- **THEN** 历史仍可读，grant 按消息可见性/active 成员签发；新文件消息发送仍受 G2 好友门禁限制，Files 引用不因解除好友被释放

#### Scenario: 重入与旧消息不可见
- **WHEN** 用户被移除后重新加入群聊，其新 `join_seq` 晚于旧消息
- **THEN** 对新读取旧消息文件请求不签发 grant，旧消息正文/文件名/尺寸/URL 不进入失败响应或推送

### Requirement: 文件读授权签发（消息上下文）
Collaboration SHALL 提供仅面向 Electron Main/受信客户端的 `POST /v1/file-grants`：请求最多 50 项，每项 `file_id` 与消息上下文；Collaboration 必须在当前持久事实中逐项验证后，只为允许项返回短时 file grant 与 `expires_at`，拒绝项 SHALL 直接省略，不返回文件存在性、文件元数据或其它用户信息。grant SHALL 用独立于 sync token/服务 token 的 HMAC 密钥签名，至少绑定 issuer、audience、user、session、file、purpose（本能力为 `message`）、iat/exp，TTL 上限 30s；请求级上下文（具体 message_id）在签发时校验，grant 为文件级用途凭证，不在 Files 端再次绑定具体 message_id。Collaboration SHALL NOT 为文件读取调用 Files 或为每次读取回调；Files 本地验证 grant 与 Identity 当前会话。grant 不得进入 URL、消息 content、WS 帧或 renderer。每次新操作请求新 grant；本变更不缓存跨操作授权。

#### Scenario: 活跃成员取得消息文件 grant
- **WHEN** 当前 active 成员为一条未撤回、在其 join_seq 之后且确实引用该 file_id 的文件类消息请求 grant
- **THEN** 返回该项 `file_id`、签名 grant 和不超过 30s 的 `expires_at`；Files 验证后可按 purpose=message 读取

#### Scenario: 不允许项的省略
- **WHEN** 请求包含不可见消息、已撤回消息、已解散房间、非成员/旧 join_seq、文件不属于该消息或超出单次 50 项的项
- **THEN** Collaboration 不返回相应 grant，也不向调用者区分文件不存在/无权限；不会调用 Files、不会签发伪造或永久凭证

#### Scenario: 撤销后的签发窗口与无回调
- **WHEN** 用户请求新 grant 前消息被撤回、成员被移除或群被解散；或在已签发 grant 的 30s 内 Collaboration 不可用
- **THEN** 新请求即时拒绝签发；已经签发的未过期 grant 在 TTL 内仍可被 Files 本地验证而不回调 Collaboration；TTL 到期后失败；已开始字节流不承诺中断

#### Scenario: grant 泄露边界
- **WHEN** 检查请求 URL、响应消息、WS 帧和 renderer 可用数据
- **THEN** grant 只在响应 body 交回 Main 并只经 `X-Syncwave-File-Grant` 请求头发往 Files，不出现在其它位置

### Requirement: Files 引用事件与 Outbox 隔离
文件类消息发送 SHALL 与消息本地事务同提交最小 `file.reference.confirmed` Outbox（ref_type=message、ref_id=message_id、scope_id=room_id、ref_version=1、file_ids=[file_id]），撤回 SHALL 同事务写 `file.reference.released`（ref_version=新消息 version）。Outbox envelope `schema_version` SHALL 保持 2；Outbox Worker SHALL 将 `file.reference.confirmed`/`file.reference.released`/`file.scope.released` 映射到独立 Files 引用 stream 的 subject，绝不写 `events.collaboration.>`。Router/Sync 消费者 SHALL NOT 订阅或解析 Files 引用事件，Realtime Router 仍只处理既有消息/房间事件；Files 事件不得包含消息正文、文件名、MIME、URL、字节或其它元数据。Outbox Worker 的未知 event_type/subject 映射 SHALL 失败而非静默丢弃；Files 引用 stream 未 provisioning 时启动/启用 SHALL 可见失败，不能把事件改投 Collaboration stream 作为降级。

#### Scenario: 消息创建产生同事务双 Outbox
- **WHEN** 文件类消息发送本地事务提交
- **THEN** 事务中同时存在 `message.created` 与 `file.reference.confirmed` 两条 Outbox；Router 只接收/处理前者，Files 只接收后者

#### Scenario: 撤回产生释放事件
- **WHEN** 文件类消息成功撤回
- **THEN** 同一事务存在既有 `message.updated`（无 content）与 `file.reference.released`；Files 按新版本释放 message 引用，Router 不因文件引用事件产生新帧

#### Scenario: Outbox 发布隔离与缺失 stream
- **WHEN** Outbox Worker 启动时 Files 引用 stream/ACL 缺失，或尝试把文件事件发布到 Collaboration 事件前缀
- **THEN** 启动/发布失败可见（无静默降级），消息事务本身已提交但 Files 确认事件可被重试；Router 不会因未知文件事件进入 poison/DLQ

#### Scenario: 事件与消息载荷无元数据
- **WHEN** 检查 `file.reference.*` Outbox 与 NATS 消息、消息 WS 帧和同步 payload
- **THEN** 文件事件只含引用身份/版本/file_ids 等最小字段，消息只含 file_id；无文件名、MIME、尺寸、对象 key 或 URL

### Requirement: WebSocket protocol v3 与子协议协商
启用文件类消息的同一发布窗口 SHALL 将 WebSocket 协议升级为 v3：客户端必须提供 `Sec-WebSocket-Protocol: syncwave.ws.v3`；Gateway SHALL 在升级前、且在解析/消费 WS ticket 和写入租约之前验证该子协议，缺失、错误、v2 或非法（包括未按约定精确提供 v3）SHALL 返回 HTTP 400 `unsupported_protocol`，不得消费 ticket、不写 Lease。成功升级的 101 SHALL 回显选中的 `syncwave.ws.v3`；`connection.ready` 与所有帧的 `version` SHALL 为 3；帧版本错误 SHALL 按既有协议错误关闭（1008），不得静默处理。客户端 SHALL 同时验证 101 子协议、ready version=3 和帧版本，不兼容时进入终止协议状态、不循环重连。Gateway 与 Router 的协议版本 SHALL 在同一发布中一致升到 3，混合版本节点投递 SHALL fail-closed；ticket 前缀继续使用既有 `wst2`，协议版本不改变 ticket 格式。不得新增 WS 帧类型；文件引用事件只走 Files stream，不进入 WS。旧的 `/sync` token（v2）由 G2 的 v3 共享 codec 拒绝，本变更新消息类型不升 `/sync` token；本变更不新增 HTTP `/sync` 的客户端版本 gate，旧 HTTP 客户端残留风险必须在发布窗口与验收证据中如实记录。

#### Scenario: 正确 v3 握手
- **WHEN** 新客户端使用有效 ticket 并提供 `Sec-WebSocket-Protocol: syncwave.ws.v3` 连接
- **THEN** Gateway 返回 101 并回显 v3 子协议；`connection.ready.version=3`，所有帧 version=3，客户端确认后才进入 ready；旧 wst2 ticket 格式仍可用

#### Scenario: 缺失/错误/v2 子协议在消费票据前拒绝
- **WHEN** 客户端不带子协议、只提供 v2/错误名称或非法协议头尝试升级
- **THEN** 返回 HTTP 400 `unsupported_protocol`，同一 ticket 未被消费、Redis 未写租约、Identity/消息路径未被调用；后续合法 v3 升级仍可使用该 ticket（按既有一次性语义）

#### Scenario: 旧 v2 客户端明确拒绝
- **WHEN** 旧客户端不提供 v3 子协议，或发送 version=2 的帧
- **THEN** 前者在升级前 400 失败，后者被关闭并不被处理；不会出现“已连接但静默丢帧”或成功 ready

#### Scenario: 混合 Gateway/Router 版本
- **WHEN** Gateway 与 Router 使用不一致的协议版本进行节点消息投递
- **THEN** 投递 fail-closed，不把 v3 帧写成 v2 或反之；日志/指标记录低基数协议错误，不产生假成功

#### Scenario: 文件类消息经 WS 收发
- **WHEN** v3 客户端经 WS 发送/接收一条 image/file/sticker 消息
- **THEN** Gateway 不解析文件 content，Collaboration 共用发送服务完成校验/预留；Router/客户端只收到既有消息帧形状、content_type/content 与 version=3，不出现新帧或文件元数据

### Requirement: Router 与同步边界
Realtime Router SHALL 继续只处理既有 `message.created`/`message.updated`/`room.*` 事件，不订阅 Files 引用 stream、不解析消息 content 中文件字段、不发出文件字节或文件元数据；新内容类型 SHALL 作为既有 MessageView 的 content_type/content 透传。`/v1/sync` 与 room after_change token 继续使用 G2 的 v3 共享 codec，本变更 SHALL NOT 新增加密页段或升 v4；新消息类型与文件内容 SHALL 通过既有消息/last_message 字段收敛，客户端 validator 必须校验新类型，不能把未知类型静默当纯文本。`MessageView`、WS 消息、`last_message` 和同步响应 SHALL NOT 新增文件名称/MIME/大小/URL/缩略图字段；房间头像新增字段由 room-avatar 能力定义。所有历史、同步与 WS 客户端的读取顺序 SHALL 先判撤回再解析 content 形态。

#### Scenario: 新消息类型经同步/历史透传
- **WHEN** 客户端从 history 或 `/v1/sync` 读取已提交的 image/file/sticker 消息
- **THEN** 得到既有 MessageView 结构和规范 content，不出现文件元数据字段或新同步 token 页段；撤回消息先按撤回处理，不被解析为可读文件

#### Scenario: Router 不因文件事件或内容改变
- **WHEN** Files 流产生确认/释放/范围释放事件，或文件类消息内容到达 Router
- **THEN** Router 不消费文件事件、不因文件内容新增路由字段/分支，仍按 active 成员/版本/房间事件路由既有消息帧

#### Scenario: 未知内容与畸形旧客户端处理
- **WHEN** 客户端遇到既非四种已知类型、或新类型 content 非规范 JSON
- **THEN** 客户端显示安全不可用占位而非把 JSON 当文本/HTML 或静默丢失；服务端在写入前已拒绝此类未知/畸形内容
