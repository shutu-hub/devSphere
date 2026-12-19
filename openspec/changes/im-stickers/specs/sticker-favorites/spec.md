# Spec Delta

## Purpose

定义个人表情收藏 M1 的服务端事实：Collaboration 拥有收藏关系、来源资格、版本/墓碑、添加/取消 API、同步 v4 与收藏读授权；Files 拥有字节/元数据/引用生命周期并验证读 grant。收藏不复制文件元数据，Files 引用不替代授权，跨服务通过真实 Files、PostgreSQL、NATS 与失败安全的版本/事件协议协作。

## ADDED Requirements

### Requirement: 收藏表、版本 sequence、墓碑与迁移顺序
Collaboration SHALL 在 G2 `0003`/`0004`、pin `0005` 与 im-files `0006_room_avatar.sql` 之后新增 `0007_sticker_favorites.sql`，创建 `user_sticker_favorites(user_id,file_id,favorite_version,saved_at,removed_at)`、复合主键 `(user_id,file_id)`、DB sequence `user_sticker_favorite_version_seq` 与 runtime/migrator 权限；表 SHALL NOT 有独立行 ID、FK、UUID、触发器或文件元数据/URL/对象列。`favorite_version` SHALL 只来自严格单调的 DB sequence，新操作在本地事务外取值；`favorite_version`/`removed_at` SHALL NOT 出现在收藏 HTTP 响应或 `/sync` 中。取消收藏 SHALL 保留墓碑行与旧的 `saved_at`，设置 `removed_at` 和新版本；再收藏 SHALL 使用更大版本更新同一自然键、清除 `removed_at` 并更新 `saved_at`。本轮 SHALL NOT 自动清理墓碑。迁移 SHALL 只追加，不修改 `0001`–`0006`。

`outbox_events.aggregate_type` SHALL 扩展允许 `user`，并 SHALL 有约束确保 `aggregate_type='user'` 只用于收藏 `file.reference.confirmed`/`file.reference.released` 事件；其它聚合类型/既有事件语义不得改变。runtime 角色只可 DML 该表并对 sequence 有 `USAGE, SELECT`，migrator 显式执行迁移，服务启动 SHALL NOT 自动迁移。

#### Scenario: fresh、升级与重复迁移
- **WHEN** 在真实 PostgreSQL 上分别对空库执行 `0001`→`0007`、对已有 G2/pin/im-files 数据执行 `0006`→`0007`、并重复执行 migrator
- **THEN** 迁移成功且重复执行幂等；旧房间/消息/已读/成员/文件数据保留；`user_sticker_favorites` 只有冻结列与复合主键，FK/UUID 计数均为 0，序列和 runtime 权限存在，migrator/runtime 权限负向得到稳定拒绝

#### Scenario: 缺失前置时阻断
- **WHEN** G2、pin 的迁移版本或 im-files `0006`/Files 服务尚未真实完成时尝试应用 `0007`
- **THEN** 本变更 Apply/验收保持 blocked；不跳过编号、不修改前序迁移、不复制 G2/pin/im-files 功能，也不以 mock Files 证明收藏迁移完成

#### Scenario: 版本墓碑与再次收藏
- **WHEN** 用户添加收藏后取消，再用更高版本重新添加同一 `file_id`
- **THEN** 取消保留同一自然键的墓碑行（`removed_at` 非空、旧 `saved_at` 保留）；重新添加成功时 `favorite_version` 严格大于旧版本、`removed_at` 清空且 `saved_at` 更新；旧版本的延迟写入/事件不能覆盖或复活新状态

#### Scenario: Outbox 聚合约束
- **WHEN** 收藏确认/释放事件以 `aggregate_type='user'` 写入，或其它事件尝试使用 `user`
- **THEN** 收藏确认/释放成功写入且 `aggregate_version` 等于 `favorite_version`；非文件引用事件使用 `user` 被数据库 CHECK 拒绝；room/message 聚合事件保持原样

### Requirement: 添加收藏 API、来源资格与 Files 预留
用户 Bearer 认证的 `POST /v1/stickers/favorites` SHALL 接受严格 JSON body：必需 `file_id`（十进制雪花字符串），可选 `source_message_id`（十进制雪花字符串）；未知字段、数字 ID、非法 JSON SHALL 返回 400 `invalid_request`。来源只允许：带 `source_message_id` 时，该消息当前对请求者可见（房间 active、请求者 active 成员、`message.room_seq > membership.join_seq`、未撤回）、`content_type='sticker'`、规范 content 的 `file_id` 与请求一致；不带 `source_message_id` 时，Files 必须能把文件证明为请求者本人上传、`purpose='sticker'`、ready 的安全位图。普通 `image` 消息、其它 content_type、不可见/已撤回/内容不匹配来源 SHALL 返回 403 `sticker_favorite_source_not_visible`，不得泄露无关消息存在性。Files 对文件/owner/purpose/安全位图的拒绝 SHALL 按既有稳定 Files reserve 错误映射返回，不插入收藏、不假成功、不泄露其它用户文件。

非活跃→活跃的添加 SHALL 在调用 Files reserve 前分配新的 `favorite_version`，以 `ref_type=sticker_favorite`、`ref_id=user_id`、`scope_id=NULL`、`ref_version=favorite_version`、`actor_user_id=user_id`、`items=[{file_id,use='favorite',use_basis='owner'|'source_visible'}]` 调用 Files；Files 返回成功后才进入本地 PostgreSQL 事务，事务内不再调用 Files/Identity/NATS。事务 SHALL 仅在版本更高时插入/更新收藏行，并在同一事务写 `file.reference.confirmed` 的 `aggregate_type='user'` Outbox；提交后才返回 200 `{"file_id":"...","saved_at":"<UTC RFC3339>"}`。Files 不可用/拒绝或本地事务失败 SHALL 零收藏行、零确认事件，不自动重试；已预留下的未确认 Files 引用由 D4 要求对账。添加成功响应 SHALL NOT 含文件名、MIME、尺寸、URL、对象 key 或 `favorite_version`。同一 `file_id` 不产生重复行。

添加 SHALL 是目标态幂等操作：当前已活跃时直接返回现有 `{file_id,saved_at}`，不重新分配版本、不重新验证来源、不调用 Files、不写事件；目标因并发更高版本已经达成时可返回当前成功，但目标未达到且存在更高版本时 SHALL 返回 409 `sticker_favorite_version_conflict`。并发 add/remove/re-add SHALL 只能让最高版本的状态生效，旧请求不得覆盖或复活；客户端收到 409 后必须从 `/sync` 重读，不自动重试旧动作。

#### Scenario: 从当前可见 sticker 消息添加
- **WHEN** 活跃成员对当前可见、未撤回的 `sticker` 消息提交 `{file_id,source_message_id}`，内容中的 file_id 一致且 Files reserve 成功
- **THEN** 新版本先被 Files 预留；本地事务只写入/更新该用户收藏和同事务确认 Outbox；返回 200 与真实 `saved_at`；消息/房间/已读/序号不被修改，收藏不含文件元数据

#### Scenario: 上传自己的图片成为收藏
- **WHEN** 用户不带 `source_message_id` 提交自己经 Files 上传的 `purpose='sticker'` 安全位图
- **THEN** 本变更以 `use_basis='owner'` 调 Files reserve；Files 验证 owner/purpose/safe-bitmap 后本地事务写收藏并返回真实成功；不自动发送消息

#### Scenario: 普通图片/不可见来源/错误文件被拒绝
- **WHEN** 用户尝试从普通 `image` 消息、已撤回/不可见/非 sticker 消息、file_id 不一致的来源添加，或从非本人/错误 purpose/非安全位图/不可用的文件走 owner 路径，或 Files 不可用
- **THEN** 分别返回稳定的来源/文件/依赖错误（403/404/409/503 映射）；不写收藏/确认 Outbox、不泄露无关消息或文件存在性、不假成功、不回退为图片文件

#### Scenario: 添加幂等与并发版本
- **WHEN** 用户已活跃收藏后重试添加，或同一用户并发执行 add/remove/re-add
- **THEN** 活跃重试直接返回当前 `{file_id,saved_at}` 且不产生新版本/预留/确认；并发操作以最高 `favorite_version` 为最终状态，较低版本不能覆盖；目标未达成的冲突请求返回 409，不产生重复收藏/重复消息/未授权读取

### Requirement: 取消收藏、墓碑、释放 Outbox 与并发
用户 Bearer 认证的 `DELETE /v1/stickers/favorites/{file_id}` SHALL 仅作用于请求者自己的收藏。当前已取消或不存在时 SHALL 幂等返回 204，不分配版本、不写事件；当前活跃时 SHALL 分配更高 `favorite_version`，在本地事务条件设置 `removed_at` 与该版本，并在同一事务写 `file.reference.released` 的 `aggregate_type='user'` Outbox，提交后返回 204。取消 SHALL NOT 删除文件字节/文件元数据/Files 对象、删除原消息、清空其它用户收藏或直接访问 Files HTTP；对象释放由 Files 按引用/GC 规则处理。并发条件下，活跃→取消若被更高版本取代且当前仍活跃，SHALL 返回 409 `sticker_favorite_version_conflict`；已由并发取消或版本更高但目标已不活跃返回 204，不重复写 release。取消后任何新收藏读 grant、从收藏发送或收藏 verify 以当前事实拒绝；旧版本释放事件不得删除更高版本的引用或取消新收藏。

#### Scenario: 取消收藏的正确墓碑与释放事件
- **WHEN** 用户取消一个当前活跃的收藏
- **THEN** 收藏行保留自然键，`favorite_version` 更大且 `removed_at` 非空；同一事务出现 `file.reference.released` Outbox（aggregate_type=user、aggregate_id=user_id、aggregate_version=favorite_version）；返回 204；文件对象/原消息保留

#### Scenario: 取消幂等与并发重新收藏
- **WHEN** 用户重复取消，或取消与另一设备重新收藏并发
- **THEN** 已取消状态重复取消返回 204 且无新版本/释放事件；更高版本的重新收藏不被旧释放覆盖；当前仍为更高活跃版本时冲突请求返回 409，客户端同步重读，不自动重试

#### Scenario: 取消后的资格与旧 grant
- **WHEN** 取消成功后，同一用户的新 grant 请求/发送 sticker/verify 请求到达，或持有取消前签发 grant 的请求仍在 TTL 内
- **THEN** 新请求立即被拒绝或省略；旧 grant 至多剩余 30s 可用（已开始字节流不中断），Files 不因引用表行或旧 grant 推断收藏；不读取已取消权限的元数据/字节

### Requirement: Files 收藏引用、事件消费、verify 与 GC 生命周期
Files SHALL 在既有 `file_references` 模型中接受并保护 `sticker_favorite` 引用：`ref_id=user_id`、`scope_id=NULL`、`ref_version=favorite_version`；reserve 按版本规则幂等/高版本覆盖/低版本冲突，确认只更新匹配预留，释放只删除严格更高版本引用。Files SHALL 接受/校验本变更所需的 `use_basis`：收藏引用的 `owner`/`source_visible` 与 `sticker` 消息引用的 `favorite`；`owner` 路径校验文件 owner、`purpose='sticker'`、ready 与安全位图，`source_visible` 信任受信 Collaboration 的消息可见性断言但校验文件自身 ready/安全位图，`favorite` 信任受信 Collaboration 的当前收藏断言并校验 ready/安全位图，Files SHALL NOT 回调 Collaboration 验证资格。若 im-files 交付的实现缺上述 reserve 行为、Files worker 收藏 verify、Files 事件消费/Outbox 聚合支持或 grant purpose 验证，本变更 SHALL 将缺口作为明确跨服务任务补齐或标记 blocked，不得用假引用/假确认/跳过来通过。

添加确认/取消释放 Outbox SHALL 为 `schema_version=2`、`aggregate_type='user'`、`aggregate_id=user_id`、`aggregate_version=favorite_version`，payload 仅需最小引用身份/版本/`file_ids`，不含消息正文/文件元数据/URL/对象 key。Outbox Worker SHALL 将收藏 `confirmed`/`released` 发布到独立 Files 引用事件流，不发布到 `events.collaboration.>`；Router/Realtime SHALL NOT 订阅或解析它们，也不产生 WS 帧。Files 消费重复/乱序/迟到事件 SHALL 幂等安全；`file.scope.released` 只释放 message/room_avatar 范围引用，SHALL NOT 删除 `sticker_favorite`。Bulk/scope 释放和收藏 release 必须保持 Files 最终引用与用户当前收藏事实一致，但不能替代 Collaboration 的授权判断。

Files worker SHALL 对超过 horizon 的未确认 `sticker_favorite` 预留调用 Collaboration 内部 verify（仅受信 Files caller，≤50 批量）：active 当且仅当当前行存在于原 `ref_version` 且活跃；active 则确认，明确 inactive 且版本未被更高状态取代则释放；verify 失败/超时/不可用不得释放、确认或伪造。Files GC SHALL 永不删除仍有有效收藏预留/确认引用的文件；取消后 release 成功且没有 message/room_avatar 等其它引用的文件，才按既有宽限/先对象后 DB 行的失败安全规则回收；发送过的 sticker 的 message 引用和收藏引用分别独立。Files SHALL NOT 用 `file_references` 行替代收藏/消息授权，也不从收藏表/消息内容复制数据。

#### Scenario: 收藏引用从预留到确认/释放
- **WHEN** 成功添加收藏、随后取消，再以更高版本重新收藏，Files 依次收到对应 reserve/confirm/release/更高版本 reserve
- **THEN** Files 仅在版本匹配时确认，仅在 release 严格高于存储版本时删除；旧 release 不能删除新版本；对象在任意有效预约/确认引用存在期间受保护；重复/乱序事件不产生错误状态

#### Scenario: 离开来源房间、消息撤回或群解散
- **WHEN** 活跃收藏的来源消息被撤回、用户离开/被移出群，或群被解散
- **THEN** 收藏行/墓碑/有效引用不被删除，`file.scope.released` 不触及 `sticker_favorite`；收藏仍可通过当前活跃事实签发读 grant/发送（文件本身可用时）；原消息/房间权限仍按原规则拒绝旧消息

#### Scenario: 未确认预留的 verify/对账与失败
- **WHEN** Files reserve 成功但本地事务失败、确认事件丢失，或 Files worker verify 返回 active/inactive、超时/不可用/版本竞争
- **THEN** 未确认引用在 horizon 前保护文件；active 被确认；明确 inactive 且未被更高版本取代的版本被释放；故障/不可用不释放也不假确认；旧事件不能覆盖更高版本

#### Scenario: 收藏与 Files 引用分离及 GC
- **WHEN** 文件存在已确认收藏引用、仅发送历史 message 引用、或两者都已释放并超过宽限
- **THEN** 任何有效引用存在时 GC 不删除对象/行；无引用且满足 Files 规则后先删对象再删 DB 行；Files 行不授予收藏资格，取消后新读取被 Collaboration 拒绝；无重复字节副本或文件元数据复制

### Requirement: 从收藏发送 sticker 与 owner/favorite 资格扩展
在既有文件消息发送流程上，`content_type='sticker'` 新消息 SHALL 允许两类资格：发送者是文件上传 owner，或发送者对 `file_id` 有当前活跃收藏；`image`/`file` SHALL 继续只允许上传 owner。发送预检未命中同键时，Collaboration SHALL 在事务外查询当前活跃收藏决定 `use_basis='favorite'`（否则 `owner`），以 `ref_type=message`、`ref_id=message_id`、`scope_id=room_id`、`ref_version=1`、`items=[{file_id,use='sticker',use_basis}]` 调 Files reserve；Files 必须支持并校验 `use_basis='favorite'`（不可回查 Collaboration，不要求文件 owner），同时保留 owner 路径。若取消收藏与发送并发，本地消息事务内 SHALL 复验活跃收藏仍存在；若 basis 为 favorite 且复验失败，SHALL NOT 写消息/序号/`room_events`/`message.created`/确认 Outbox，不得在事务内回退调用 Files 或伪造 owner 资格。若 Files reserve 或资格失败，SHALL NOT 写消息或推进房间状态；未确认预留由 Files 对账。成功提交 SHALL 使用既有消息内容规则、请求指纹、并发同键/幂等、撤回、历史/同步/WS v3 语义；每条消息仍只含一个规范 `file_id`，不新增文件元数据列/字段、URL、base64 或新的 WS 协议/帧。

#### Scenario: 非 owner 用活跃收藏发送 sticker
- **WHEN** 用户对某 `file_id` 有当前活跃收藏但不是 owner，在允许发送的房间提交新的 `sticker` 消息
- **THEN** 事务外以 `use_basis='favorite'` 成功 reserve 文件；事务内复验收藏仍活跃后写消息与 message 引用确认；请求成功且消息 content 仅为 `{"file_id":"..."}`；不要求该用户是文件 owner

#### Scenario: owner 路径与无资格拒绝
- **WHEN** owner 未收藏该文件发送 sticker、或既非 owner 又无活跃收藏的用户发送 sticker/image/file
- **THEN** owner 按 owner 路径成功；无资格用户在 Files reserve/当前事实处被稳定拒绝且不写消息/序号/Outbox；`image`/`file` 仍只接受 owner

#### Scenario: 发送与取消并发及同键重试
- **WHEN** 以收藏资格发送的请求与取消收藏并发，或已提交消息用同 `client_msg_id` 同内容/不同内容重试
- **THEN** 收藏已不活跃时本次发送失败、不写消息；同键同内容已提交的重试完全跳过 Files 并返回原 ACK（即使之后取消/撤回/解散）；不同内容/类型返回冲突；撤回按既有语义释放 message ref，收藏 ref 按自身生命周期处理

#### Scenario: 发送不改变协议/数据范围
- **WHEN** 检查新增发送路径的消息、同步、WS、Outbox 与数据库
- **THEN** 仍是 `text/plain|image|file|sticker`、每条文件消息一个 file_id、WS protocol v3 无新帧、无文件元数据/收藏版本/`source_message_id` 进入消息；无新增消息列/表/收藏缓存

### Requirement: 收藏读 grant 与来源房间无关的读取授权
`POST /v1/file-grants` SHALL 支持 item `{"file_id":"...","context":{"kind":"sticker_favorite"}}`，仍使用用户 access token、≤50 项与 im-files 的请求/响应/签名契约；Collaboration SHALL 仅依据当前用户活跃 `user_sticker_favorites` 行签发 claim `purpose='sticker_favorite'`，与来源房间成员/消息/好友状态无关，拒绝/非活跃项省略且不调用 Files、不返回 metadata/存在性。Files SHALL 验证 grant 格式/签名/issuer/audience/user/session/file/purpose/expiry 与当前 Identity 会话、文件 ready/未删除且为安全位图，SHALL NOT 回调 Collaboration、用 `file_references` 行推断收藏或信任客户端声明；过期/错绑定/无权限统一按 im-files 错误层次处理，不读取对象。已签发 grant 至多 30s 有效；取消收藏/当前事实变化后新 grant 请求立即拒绝，已开始字节流不撤回。

#### Scenario: 有效活跃收藏独立于来源房间读取
- **WHEN** 用户对文件有活跃收藏，即使来源消息已撤回、用户已离开来源群或群已解散，Main 通过用户会话为该 context 请求 grant 并经 Files 读取
- **THEN** Collaboration 只查当前活跃行并签发 `purpose='sticker_favorite'` grant；Files 验证签名/当前会话/安全位图/文件可得后允许读取；不要求来源房间关系，不复制收藏列表/文件元数据

#### Scenario: 非活跃/取消/错绑定被拒绝
- **WHEN** 无收藏、已取消、不属于当前用户/会话/文件、签名错误/过期、文件删除或非安全位图，或使用另一用途 grant 请求
- **THEN** Collaboration 对无活跃项省略/拒绝；Files 不读取 MinIO/不返回字节，对过期单文件 grant 返回 im-files 定义的 401 `file_grant_expired`，其余不可用统一且不泄露存在性；不使用引用表或旧的收藏缓存放行

#### Scenario: 取消后的撤销窗口与 Files 无回调
- **WHEN** 用户取消收藏后立即请求新 grant，或在取消前取得 grant 并在 30s TTL 内请求读取
- **THEN** 新 grant 请求被拒绝；取消前 grant 最多剩余 30s 可用（已开始流不追回）；停止 Collaboration 时，Files 在有效 grant/TTL 内仍能本地验证而不回调 Collaboration；旧数据不延长授权或伪造成功

### Requirement: `/sync` v4 收藏完整枚举与 WS v3 边界
`/v1/sync` 与房间 `after_change` 共享的 token codec SHALL 从 v3 升为 v4，并 SHALL 在同步 token 中增加收藏页段进度（`sticker_favorites_after`/done 语义）；旧 v3/更早 sync 与 room token SHALL 明确返回 reset 语义，不得当成空/最新。同步响应 SHALL 增加必填 `sticker_favorites` 页段：items 为 `{file_id, saved_at}`（十进制雪花、UTC RFC3339）、`has_more`；只返回 `removed_at IS NULL` 的行，按 `file_id` keyset/`limit+1` 枚举，页大小沿用现有 limit；不返回 `favorite_version`/`removed_at`/文件元数据。收藏集合的权威读取只走该页段，SHALL NOT 新增 HTTP GET 收藏列表、第二同步/轮询服务或收藏 WS 帧；WebSocket SHALL 保持 im-files 的 protocol v3。客户端 SHALL 只在完整轮次对应页段 `has_more=false` 后原子替换收藏集合，失败/取消/非法页保留旧集合和进度；删除通过集合缺失收敛，v4 reset 后从新轮次重建。收藏变化经下一完整 `/sync` 轮次跨端收敛，写操作可驱动新轮次但不预写权威集合；Realtime BFF 只透传，不新增收藏规则/WS 帧，不消费 Files 引用事件。

#### Scenario: v4 收藏页完整枚举
- **WHEN** 客户端用 v4 token 请求 `/v1/sync`，用户有多页活跃收藏并含已取消墓碑
- **THEN** 响应包含 `sticker_favorites` 的 `{file_id,saved_at}`/`has_more` 页；仅活跃行按 file_id 顺序/游标枚举且完整轮次无重复/漏项；墓碑、`favorite_version`、文件元数据不出现；各段在只读快照轮次完成

#### Scenario: 旧 token reset 与客户端完整替换
- **WHEN** 旧 v3/更早 sync token 或 room after_change token 被使用，或 v4 收藏页中途失败/取消/非法
- **THEN** 服务端返回 reset 语义而非空成功；新客户端从完整新轮次重建，失败/不完整页保留旧集合和进度，只有 `has_more=false` 才替换；不得用部分页或写响应拼成第二权威列表

#### Scenario: 无收藏 HTTP 列表/WS 帧
- **WHEN** 检查 HTTP 路由、WS 帧类型与 Realtime/BFF 行为
- **THEN** 不存在收藏 GET 列表、收藏专用/第二同步端点或收藏 WS 帧；WS 仍 v3；Realtime 不订阅/解析 Files 收藏事件、不产生帧；BFF 透传 v4 响应并在 2MiB 限制下按既有显式失败规则处理，不静默截断

### Requirement: 权限隔离、最小错误与隐私保护
收藏 API 的请求者身份 SHALL 只来自经过验证的 Bearer 会话；SHALL NOT 接受客户端伪造 user_id、服务 token 或管理员旁路。用户只能读取/修改自己的收藏与自己的 grant；收藏不提供跨用户/群共享/公开目录。来源/文件/版本错误 SHALL 使用稳定码且不区分无关消息/文件是否存在；404/403 不返回其它用户文件元数据/存在性。日志、指标、Outbox、同步、消息与错误 SHALL NOT 泄露 token、grant、Authorization、文件字节、文件名/MIME、对象 key/URL、数据库连接串或本地路径。Files reserve/verify 只接受受信服务调用；客户端不能调用内部收藏 verify/reserve 路径。任何内部故障/超时 SHALL 映射为真实失败，不得伪造成功/空集合。

#### Scenario: 跨用户和未认证访问
- **WHEN** 未认证用户、另一用户或伪造 user_id/服务 token 的请求调用添加/取消/收藏 context grant 或内部 verify
- **THEN** 请求被认证/权限层拒绝；另一用户不能查看/修改/删除收藏或读取其文件；管理员无隐藏旁路；内部 verify 只接受受信 Files caller

#### Scenario: 最小信息与隐私
- **WHEN** 检查错误响应、同步集合、Outbox payload、日志/指标、消息与 Electron renderer
- **THEN** 收藏读写不泄露无关存在性、文件元数据/URL/对象 key、token/grant/Authorization、文件字节/本地路径或收藏版本/墓碑；敏感数据不出现在日志/指标标签；Files 引用/收藏缓存不被当作授权或成功证据
