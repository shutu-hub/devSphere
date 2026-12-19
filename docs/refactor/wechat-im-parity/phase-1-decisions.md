# 微信式基础 IM Phase 1 Lead 裁决记录

日期：2026-12-16；状态：Lead 设计裁决，供 OpenSpec 冻结与实现使用；不代表实现、测试或独立验收完成。输入为 [Phase 1 directives](phase-1-directives.md)、research 01–08、现有 G2/服务代码与两份 owner 设计草案（[Collaboration](design-drafts/collaboration-design.md)、[Files](design-drafts/files-design.md)）。新 OpenSpec/实现若与本记录冲突，先修记录/设计再实现。

## 1. 范围裁决

- **DND（会话免打扰）后置**：没有 Notifications/本地通知链路，保存偏好不会产生实际通知抑制；不交付空开关或无处生效的字段。之后随真实通知能力一起设计。
- **黑名单纳入**：`user_blocks` 独立表；拉黑原子解除好友、双边清理备注、终结未处理申请，解除不恢复关系；被拉黑方不对其暴露显式 `blocked` 状态/错误。
- **表情包 M1**：Unicode emoji（text/plain）；`image`/`file`/`sticker` 消息；服务端个人表情收藏（我的表情，跨端）；最近使用仅本地；允许上传自己的图片成为表情。不做命名 custom emoji/`:shortcode`、多 pack/共享/导入/商店/付费/reaction/iframe。
- **群头像后置**：Files 可用后通过独立迁移增加 `rooms.avatar_file_id`（Nullable BIGINT，无 FK、无元数据/URL），走同一文件 grant/引用生命周期；G2 的“不做群头像”是当时边界，后续以 Files change 修订。
- **好友门禁/仅好友可创建群或邀请**：保留为明确产品策略（WeChat 对齐），精确 3 开源先例不足已由研究会话记录，不宣称行业共识；反向 pending 自动接受同时保留（Stoat 先例）。
- **不做**：语音/视频消息与通话、全文搜索、回复/转发/@提及、群昵称、消息编辑/硬删除、离线推送、RTC、Social、支付/小程序/公众号、公开群/二维码/审批入群、生产部署/提交/推送/归档。
- 现有 `im-no-foreign-keys` 已实现自测；所有后续新迁移无 FK；迁移从 Collaborations version 2 后继续（`0003` 起），Files 从 `0001` 起。

## 2. 服务与所有权

| owner | 事实 | 约束 |
| --- | --- | --- |
| Collaboration | 联系人关系/申请/备注/黑名单；rooms/room_members/messages/room_events；群资料/角色/成员/禁言/转让/解散；置顶；message 内容；用户表情收藏关系 | 不存文件元数据/字节；不跨服务读写；事务内无外部调用 |
| Files | 文件元数据、对象字节/缩略图、file_references 生命周期、上传/下载代理、真实 MinIO | 不拥有房间/消息/收藏资格；不读 Collaboration DB；按服务接口验证；无 FK |
| Identity | 身份/会话/公开资料 | 增加 Files 内部 caller；暂不新增 public 批量资料 API；不存联系人/群事实 |
| Realtime | BFF `/sync`/WS 传输和协议 | 无业务库；不加文件授权/引用事件消费；Router 只能处理现有路由事实 |
| Web/Electron | UI、受控 Main/Preload、文件字节通道、CSP/sandbox | renderer 不持 access token/file grant；不开放任意 URL/文件通道 |
| platform/lead | 服务配置、健康、ID namespace、NATS/MinIO/PG 资源、迁移与验收编排 | 变更走 OpenSpec/证据，不声称 mock 可用 |

## 3. 联系人/群/置顶/消息裁决

- 联系人：`friend_requests`（每次尝试新雪花 ID；pending 无序对部分唯一）、`friendships`（规范化无序对）、`contact_remarks`、`user_blocks`；用户对 advisory xact lock（联系人前缀，区别于 `direct:`）。权威集合只走 `/sync` 完整枚举页段（contacts / friend_requests / blocks），不新增无版本 HTTP 列表；写操作走 HTTP。
- 群：复用 `rooms`/`room_members`；新增 `status`/`announcement`/`profile_version`/`mute_all`，role 扩展 `admin`、每 active 群最多一个 owner；保留 `join_seq`/`membership_epoch`。不建群资料/角色表。旧群不追溯检查好友，旧 direct active pair 回填 friendship。
- 群事件：只为成员集合变化写一条 room-level `room.member.changed`（创建用既有 `room.created`；邀请/移除退出/解散）并写必要的 per-user `user_control_events`（解散逐成员 `room.removed`）。角色/个人禁言/转让/全员禁言/群资料/置顶不写 Outbox/控制流/WS 帧；相应 `acl_version`/`profile_version` 递增，服务端发送/操作路径实时校验，客户端通过下一轮 sync/详情/成员列表收敛。Router 对 disbanded 房间返回空成员并 fail-closed。
- 置顶：`room_members` active 行的 `pinned`/`preferences_version`；不建会话偏好表；客户端按 pinned 排序；重入/新 epoch 重置；no-op 不递增版本。`preferences_version` 用于防止迟到摘要覆盖（Lead 确认保留该版本守卫）。DND 不在本轮。
- 群资料/角色/禁言 no-op 不递增版本（Lead 确认）；群名/公告/所有者转让/禁言/退出/转让规则按 owner 草案与旧 G2 平衡后进入 G2 修订。`profile_version`/`acl_version`/`preferences_version` 都是守卫字段，只有值真正变化才递增。
- 错误/隐私：被拉黑方统一通用错误；解散不新增公开 `room_disbanded` 错误，旧成员用既有未找到/非成员错误；文件/消息权限遵循当前可见性，好友解除/拉黑不删除既有单聊历史（仍可读可见历史包括其中的历史文件，但新键/新邀请受好友门禁）；离开/移除/解散/重入后旧消息/撤回/取消收藏由新 grant 拒绝。解除好友/拉黑本身不因 grant 发放拒绝既有 direct 历史的读取，因为双方仍是 active direct 成员。
- 资料获取：联系人/群同步只给 ID/业务字段，不复制公开资料；客户端通过现有 Identity 公开单用户接口按需缓存（暂不加 public batch），若真实性能不达标再立 Identity 变更。不改用户资料为可排序服务端字段。
- 消息内容：保持 `messages.content_type/content`、不新增列/表。冻结四种：`text/plain`（原文本）、`image`、`file`、`sticker`；文件类每条消息恰好一个文件，content 仅为紧凑规范 JSON `{"file_id":"<十进制雪花>"}`，无未知字段/文件名/MIME/尺寸/URL/base64/数组；`messages_content_size` 8192 不变。`image`/`file` 需发送者是文件上传 owner（Files reserve 校验）；`sticker` 需 owner 或当前活跃收藏（Collaboration 校验，Files 以受信内部调用 use_basis 处理）。`image`/`sticker` 还须由 Files 校验为受支持的安全位图类型；`content_type` 是显示语义，不是安全/MIME 依据（`file` 可承载允许的非位图/位图附件）。撤回清 content 保留 content_type/version/行/room_events/Outbox。
- 协议版本：`/v1/sync` 与 room `after_change` 共享 codec，联系人/群/黑名单页段使版本从 v2 升 **v3**；旧 v2 token 明确 reset。收藏页段后升 **v4**。新消息类型使 WebSocket protocol 从 v2 升 **v3**；旧 v2 客户端/帧明确拒绝，不静默丢帧；sync token 不因消息 content_type 单独升版。后续变更在每个切片内冻结不兼容行为。

## 4. Files 与文件引用裁决

1. **下载/预览授权**：采用技术/生产架构的既有原则：由 Collaboration 按当前权威事实签发**短时 file grant**（HMAC，绑定 user/session/file/purpose/expiry；消息/房间/收藏上下文只在签发时按当前事实校验，不进入 Files 端再绑定 message_id/room_id），Files 本地验签并逐请求经 Identity 验访问会话，**不回调 Collaboration**。Lead 冻结 grant TTL 为 **30 秒**（撤权窗口：新 grant 立即按当前事实拒绝，已签 grant 最多 30s；已开始字节流不能追回；要求零窗口则需要另行改用代理鉴权并重设计）。grant/对象 key/URL 不出现在 renderer。后续 im-files 设计冻结响应为 `{"grants":[{"file_id","grant","expires_at"}]}`，grant claims 为 `v/iss/aud/sub/sid/fid/purpose/iat/exp`；`purpose` 取值 `message|room_avatar|sticker_favorite`（最后者为后续收藏接口预留）。
2. **上传**：客户端经 Files 服务端代理单请求流式上传、已知 Content-Length；先 staging/验证、再 final/ready；不做预签名直传、分片/断点、内容去重；失败/取消清理+GC。真实 MinIO 私有 bucket；文件元数据只归 Files；消息/收藏/房间不复制元数据。
3. **发送引用**：对文件类消息，Collaboration 在本地事务外完成预检并**预生成 message_id**，调用 Files reserve（创建 `confirmed_at IS NULL` 的保护引用，含 ref_type/ref_id/scope_id/ref_version），随后在本地事务内复核幂等/权限并写 message/room_events/Outbox 及一条最小文件引用确认事件；提交后由 Outbox Worker 发专用 Files 引用事件，Files 消费者确认；失败/未确认预留在核对后释放。**不采用** Files 消费 message.created/updated 解析消息正文或仅靠一次验证无预留的模式。消息 ID 仅用于新文件类消息的预留；文本路径的现有幂等/生成语义保持。
4. **Files 引用事件**：使用独立 Files 引用 stream/consumer/DLQ，不进入 `events.collaboration.>` 供 Realtime Router 消费。Outbox envelope `schema_version` 继续用 2；扩展 event_type 映射与 `outbox_events.aggregate_type` 允许新增 **`user`**：消息/房间 avatar/scope 事件用现有 `message`/`room` aggregate，`sticker_favorite` 事件用 `aggregate_type='user', aggregate_id=user_id, aggregate_version=favorite_version`。NATS 发布 ACL、Files 消费权限、stream/DLQ、setup 与 Files health 由 platform/Files 变更冻结。
5. **引用生命周期**：撤回消息释放该消息引用；群解散用**该房间 scope release**批量释放 message 和 room_avatar 引用（`scope_type="room"`、`scope_id=room_id`；room_avatar 引用也携带该 scope_id），不逐消息枚举，收藏引用保留；成员退出/移除/删除好友不释放消息引用（授权由 Collaboration grant 即时拒绝新请求）；取消收藏释放 favorite 引用；替换/清空群头像释放旧 room_avatar（后续）。未确认预留经 Collaboration 内部核验+宽限对账；已确认引用释放丢失只会延迟存储回收，不影响授权/读取；GC 先对象后 DB 行、幂等重试、失败安全。
6. **收藏**：关系/资格/跨端状态归 Collaboration；保留 `user_sticker_favorites(user_id,file_id,favorite_version,saved_at,removed_at)` 与 DB 序列版本；Files 引用 `ref_type='sticker_favorite'`, `ref_id=user_id`, `ref_version=favorite_version`；保留 `removed_at` 供版本守卫，不进入活跃列表；离开来源房间/消息撤回/群解散不影响有效收藏，取消后新请求拒绝（旧未过期 grant ≤30s 边界）。最近使用只在客户端本地；允许上传自己的图片成为收藏（Files purpose/owner 校验）；**M1 收藏来源为可见的 `sticker` 消息或本人上传的图片，普通 `image` 消息收藏不在 M1**；不做 pack/商店/命名 custom emoji。收藏同步 token v4。`favorite_version` 由 DB sequence 生成；墓碑清理暂不在本轮自动执行（另行冻结，防版本比较丢失）。
7. **群头像后置**：Files 可用后以独立迁移加 `rooms.avatar_file_id`，写入/授权/生命周期复用同一 grant+reference 机制；不做公开 URL；upload purpose = room_avatar；不预建空字段。
8. **文件限额/编码等**：具体 MIME/像素/帧数/大小/缩略图保留为 Files 变更冻结项；实现前需对齐研究 04 的安全边界（拒绝 SVG/HTML、服务端解码、限尺寸、CSP/attachment/nosniff、私有 bucket），不能以客户端 MIME/文件名/不可猜 ID 当授权。

## 5. 仍需在对应 OpenSpec/实现冻结的事项

- Files 的最终端口/资源名、MinIO 镜像/桶/凭据、DB/角色 provisioning；Files 的新依赖版本/许可；服务健康检查 MinIO 接入。
- Files grant HMAC 密钥/key id/轮换、TTL 配置精确冻结与测试；Outbox/Files stream/consumer/DLQ 的具体命名/保留/重投窗口。
- 文件大小/像素/帧/缩略图策略；未确认预留对账周期与宽限期；Files GC 批/锁限额。必须实测后写证据。
- 联系人/群 UI 的最终 Surface/交互与共用组件的 register；Realtime/Web 服务的实现/测试契约以 owner 设计草案收敛。
- Identity Files caller、platform `Service::Files`/Files namespace 实例号/health 的真实实现与测试。
- G2 旧规格/tasks 的修订；`im-conversation-pin`、Files、表情、平台前置等 OpenSpec 切片。

## 6. 资源预检与暂定冻结（2026-12-16）

- 主机端口 `19000/19001` 已被其他项目（`family-office-platform-local-dev23-minio-1`）占用，**不得复用**；Files 草案中的该候选值作废。Lead 冻结本项目本地资源：Files HTTP `127.0.0.1:17005`（容器 17005，当前未发布/空闲）；MinIO API `127.0.0.1:29000 -> 9000`、console `127.0.0.1:29001 -> 9001`；仅本项目 compose 卷/网络/容器。最终写入 Files/platform OpenSpec 时以实查空闲为准。
- 本机已有 MinIO 镜像 `minio/minio:RELEASE.2025-07-23T15-54-02Z`（digest `sha256:d249d1fb6966de4d8ad26c04754b545205ff15a62e4fd19ebd0f26fa5baacbc0`）；可复用该镜像运行**本项目独立** MinIO 容器，不连接/复用其他项目 MinIO 数据或凭据。
- Files 使用既有保留的 `IdNamespace::Files = 4`；实例号按平台配置分配，测试用 `IdNamespace::Test` 的独立实例；不得与 Identity/Collaboration/Realtime 实例混用。
- 新增平台 `Service::Files`、数据库 `syncwave_files` 与对应 runtime/migrator 角色、Files 内部 caller token、独立 Files 引用 NATS stream/consumer/DLQ、outbox 发布 ACL、MinIO bucket 与凭据，均由后续 Files/platform/Identity 变更实现，不在本记录中声称已存在。

## 7. Realtime/WebSocket/同步补充裁决

- **版本分线**：Wave 1 只把 sync/room token codec `v2→v3`（联系人/申请/黑名单页段；旧 v2 token 明确 reset）；WS 仍 v2（无新帧类型）。Wave 3 在启用 `image`/`file`/`sticker` 时升级 WS protocol `v2→v3`；Wave 4 收藏页段再把 token `v3→v4`。WS 不 v3 提前。
- **WS v3 版本协商**：升级前使用 `Sec-WebSocket-Protocol: syncwave.ws.v3` 子协议 gate；缺失/错误在升级前返回 HTTP 400 `unsupported_protocol`，不消费 ws ticket、不写租约；帧内 `version` 仍校验，新客户端须确认 101 子协议和 `connection.ready.version=3` 后才进入 ready。保持 `wst2` ticket 前缀（票据格式与 protocol 版本分离）；旧客户端不得“已连接但静默丢帧”。
- **Router 消费面**：仅现有 4 类 collaboration 事件，filter `events.collaboration.>`、schema 2、DLQ 语义保持不变；Files 引用事件走独立 stream。角色/禁言/转让/全员禁言不写 Outbox 不影响路由；变化后消息事件携带新的 `acl_version` 触发快照刷新；只有成员集合变化写单条房间级 `room.member.changed`。解散时 `membership-snapshot` 按 `rooms.status` 返回空成员 + 当前 `acl_version`（非 404/500）。接受 Router 缓存加固：成员事件强制刷新，刷新失败/版本不足时驱逐缓存并 fail-closed（不以旧缓存继续投递）。不承诺零撤销窗口，按既有版本/租约语义测试。
- **同步 BFF**：Realtime 对新增页段/v3/v4 token 以 JSON 透传、不复制业务解析；`reset_required` 映射保持。Sync BFF 读取上限与 Electron Main 2 MiB cap 必须用真实最坏满页测量，任何超限明确失败/不截断、不推进游标；采用稳定的 `sync_response_too_large` 类错误（BFF 生成，保留 cursor，是否 502 由 OpenSpec 冻结），不误报可用。真实测量已确认 2 MiB 最坏合法页可达（控制字符转义/消息页），BFF 稳定返回 **502 `sync_response_too_large`**（无 token/无页段）；客户端须保留旧集合/同一 cursor 并有界递减页 limit 重试（最小 1，不得无限重试/推进 cursor/截断），最小 limit 仍失败才向用户显示真实错误。当前不新增 `/v1/sync` 的 HTTP 客户端版本 gate（旧客户端由 v3 token reset 与同窗口升级处理）；Wave 3 的 WS gate 覆盖旧 v2 客户端。
- **Files 引用事件**：独立 stream/consumer/DLQ（候选名 `SYNCWAVE_FILES_REF_EVENTS` / `events.files.file_reference.>`）；平台 provisioning，Collaboration 负责 outbox event_type/subject 映射，Files 负责消费者；outbox 用户仅获新前缀 publish 权限；Router 的 expected_subject 不扩展、不订阅该 stream。Wave 1/2 不强制 Outbox Worker 启动时校验 Files stream；Wave 3 启用文件事件前必须 provisioning 并做真实 NATS 权限/误投负向测试。
- **暂不预优化**：Router 500 成员 fanout Redis 读取、Gateway 文件消息 Files reserve 的 5s 超时、BFF 页预算等先按真实代表数据/并发测量；不达标再做 pipeline/超时/预算调整，不预建新缓存/投影。共享内容解析样例仅作测试夹具/文档，不新建业务共享 crate；混合部署窗口原则上整体重启 Router+Gateways，失败经 sync 恢复，不承诺零窗口双版本。

## 8. im-files 规划裁决（2026-12-16）

以下冻结 [im-files](../../openspec/changes/im-files/proposal.md) 的默认与跨草案整合；实现前若调整数值/接口必须同步其 spec/tasks/验收计划并重新校验：

- **迁移/依赖顺序**：G2（0003/0004）→ pin（0005）→ `0006_room_avatar.sql`（Collaboration）→ 后续 `im-stickers` 收藏迁移（预计 0007）；G2/pin 未完成时 im-files 不能宣称 Apply/通过，计划已设门禁。Files 自库从 `0001` 起，独立 runtime/migrator 角色。
- **读 grant**：采用文件级 `{"grants":[{"file_id","grant","expires_at"}]}` + 无 context claims 方案；上下文只在 Collaboration 签发时校验，TTL≤30s，Files 不回调。独立 `SYNCWAVE_FILES_READ_GRANT_SECRET`，claims `v/iss/aud/sub/sid/fid/purpose/iat/exp`；注册/浏览器不接触 grant。
- **引用事件/room scope**：采用 `file.reference.confirmed`、`file.reference.released`、`file.scope.released`，envelope `schema_version=2`；Files 独立 stream `SYNCWAVE_FILES_REF_EVENTS`（`events.files.file_reference.>`）、DLQ `SYNCWAVE_FILES_REF_DLQ`、durable `files-reference-reconciler`，outbox 发布 ACL/平台 provisioning。群解散 `scope_type="room"` 同时释放 message 与 room_avatar；room_avatar 引用 `scope_id=room_id`；不释放 sticker_favorite；成员/好友变化不释放引用。确认只更新既有预留，释放只删除严格更新版本；事件处理失败持久 DLQ 后 ACK；Router 不订阅/不解析 Files 流。
- **收藏边界**：本变更 Files 支持 `sticker_favorite` 内部 ref/purpose 接口，但不交付 Collaboration `user_sticker_favorites` 表/API/UI/sync v4/收藏 verify/E2E；本变更文件消息中 sticker 使用 owner-only（自有上传）；活跃收藏 sticker 发送、收藏页段与最近使用归 `im-stickers`（后续迁移 0007）。不得用 Files 引用表代替收藏授权。
- **数值/策略默认**：接受目前设计默认：message 文件 25MiB、sticker/room_avatar 5MiB；安全位图单边 ≤8192px、总像素 ≤16,777,216、动画帧 ≤120、累计解码像素 ≤67,108,864；缩略图重编码 PNG 长边 ≤320、生成失败不阻塞原安全位图 ready（`has_thumbnail=false`）；未确认对账 horizon=1h、未绑定宽限 24h、已释放宽限 7d、GC/worker 周期 5min；原始图片保留 EXIF/GPS 作为已记录隐私债务，缩略图去元数据；病毒扫描/配额/用户删除不在本轮。
- **UI/CSP**：允许为 Main 受控安全位图预览将 renderer/Main CSP 仅扩为 `img-src 'self' data: blob:`，不得放宽 connect-src/导航/权限/沙箱；仅 Files 验证的安全位图可经有界字节→Blob URL 预览，普通文件只经保存对话框/附件下载。允许为 Files/表情 UI 按官方 shadcn 生成并登记所需组件（Files 预计 Popover/Progress；具体由 Web 在实现前更新 UI 合同）。Web 实现前必须增补 G2 群资料/Contacts Groups UI 合同的群头像与文件/表情接缝，不能沿用“群头像后置/无字段”作为最终状态；`im-files` 不修改 G2 既有 change，但 Files UI 合同/验收必须记录 supersession。
- **错误层次**：Files 外部读 `file_not_found`/`file_grant_expired`（统一未授权/删除不可区分；过期签名绑定有效可区分）；上传 `payload_too_large`/`length_required`/`image_invalid`/`unsupported_media_type` 等；Main 对 renderer 使用稳定 `file_unavailable`/`file_too_large` 等映射，不泄露对象/路径/内部错误。验收按层断言。
- **HTTP 旧客户端风险**：本变更只对 WS 做 v3 子协议 gate；HTTP `/sync`/历史不新增客户端版本 header，依赖同窗口发布；不得宣称所有旧 HTTP 客户端已拒绝，残余风险进入验收报告。若要求 HTTP 层拒绝，需另立设计/批准。
- **平台资源**：Files `127.0.0.1:17005`；MinIO `127.0.0.1:29000/29001`、镜像 digest `sha256:d249d1fb6966de4d8ad26c04754b545205ff15a62e4fd19ebd0f26fa5baacbc0`；独立 `syncwave_files` 库/角色、MinIO bucket/最小权限用户、Identity Files caller、Service::Files/健康探针、NATS streams/DLQ、outbox ACL 均由 platform/lead/Identity 在 im-files 中真实实现与验收。不得使用其它项目 19000/19001。

## 9. im-stickers 规划裁决（2026-12-16）

以下冻结 [im-stickers](../../openspec/changes/im-stickers/proposal.md) 的规划默认；实现前若改值/接口必须同步其 spec/tasks/验收计划并重新校验：

- **迁移/数据**：Collaboration `0007_sticker_favorites.sql`（在 G2 0003/0004、pin 0005、im-files 0006 之后）采用 `user_sticker_favorites(user_id,file_id,favorite_version,saved_at,removed_at)` 复合自然键、无行 ID/FK/UUID/触发器/文件元数据副本；`user_sticker_favorite_version_seq` 提供严格递增版本；`removed_at` 为墓碑且本轮不自动清理；扩展 `outbox_events.aggregate_type` 允许 `user` 且 user 仅用于 file.reference confirmed/released（事件 schema_version=2）。runtime/migrator 权限与真实迁移/约束负向测试纳入任务。
- **收藏 API/来源**：`POST /v1/stickers/favorites`（严格 body，`file_id`，可选 `source_message_id`）与 `DELETE /v1/stickers/favorites/{file_id}`；目标态幂等，非活跃→活跃/活跃→非活跃才分配版本并调用 Files/写 Outbox；来源只允许当前可见、未撤回、`content_type='sticker'` 且 file_id 匹配的消息，或本人上传的 `purpose=sticker` 安全位图（owner 由 Files 校验）；普通 `image` 消息不纳入 M1；不提供 GET 收藏列表，集合权威来源为 sync v4 完整枚举；来源不可见统一 403 `sticker_favorite_source_not_visible`，并发更高版本未达目标态 409 `sticker_favorite_version_conflict`，不自动重试。M1 不设收藏数量上限/限流是已接受风险，不在实现中偷偷加业务上限或假成功。
- **版本/同步**：`/v1/sync` 与 room `after_change` 共享 codec 升 v3→v4，新增必填 `sticker_favorites` 页段（`file_id/saved_at` keyset、完整枚举、仅活跃）；旧 v3/更早 token 一律 reset；WS 保持 im-files v3、不新增收藏帧；写后仍驱动完整同步轮次，不依赖无版本写响应更新权威集合。
- **Files 侧所有权/接口缺口**：im-files 先交付 Files 服务与 `sticker_favorite` 引用/grant purpose 基础；以下由 im-stickers 明确修改/测试（不得假设 im-files 已实现）：Files reserve 对收藏/发送的 `use/use_basis` 校验（`favorite`、`owner|source_visible` 等，按交付接口核对拼写）、Files worker 对收藏未确认预约的 verify/对账、Files 事件消费与 Outbox Worker 对 `aggregate_type='user'` 收藏事件的接受/发布、Files 读 grant 对 `purpose=sticker_favorite` 的真实路径；若涉及 Files schema/迁移缺口，必须由 lead 另行授权并记录 blocked，不以 Collaboration 0007 替代 Files 迁移。
- **发送/读取授权**：发送 sticker 由 im-files 的 owner-only 扩展为 owner 或当前活跃收藏（事务内复验收藏，发出时的 `use_basis=favorite`）；收藏 grant context `{kind:"sticker_favorite"}` 只依据当前活跃收藏，不依赖来源房间成员/消息可见性；取消后新 grant/新发送立即拒绝，旧 grant ≤30s 边界；已发送 message ref 与活跃收藏 ref 独立并存；发送/撤回/成员变化/群解散不删除收藏，取消收藏不删文件对象/消息。Files verify 只用于对账，不能作为读/发送授权。
- **UI/安全**：composer 表情入口、内置 Unicode emoji、静态本地最近使用（按账号隔离、不同步）、我的表情只来自 v4 sync 完整页段；来源消息菜单只对已确认未撤回 sticker 消息提供保存；自上传图片经 Files `purpose=sticker` 上传→收藏→sync，不自动发消息；不从普通 image 消息收藏；不得预填假收藏/假缩略图/假已收藏；Main 只新增 POST/DELETE 收藏 JSON 路由，renderer 仍不接触 Bearer/grant/Files/internal/对象 URL；CSP 仅沿用 im-files 已批 `blob:` 图片预览；Web 实现前更新 UI 合同，覆盖加载/空/错误/权限/409/文件不可用/离线上传失败与无障碍。
- **验收**：沿用 im-files/pin/G2 的种子规模、真实 PG/Redis/NATS/MinIO/Identity/Collaboration/Realtime/Electron、全受影响 SQL 的 EXPLAIN 与 1/5/10 档 ≥1000 样本 P99、故障/重启两轮、取消/重加/发送/读撤销并发测试；G2/pin/im-files 前置未完成时 im-stickers Apply/验收保持 blocked，不复制或假完成前序链路。

## 10. G2 性能负载分类裁决（2026-12-17）

- 依据 G2 followup 的 48,000 样本原始运行与 `verify-performance` 干净窗口复现（clean1–3、独立 invite1/2、send1）：G2 原 4 项 core target miss 中 `rooms.list@10` 在干净窗口 3/3 达标；`messages.send@5` 与 `rooms.members.invite@10` 主要受同一房间 `rooms FOR UPDATE` 行锁串行、5 连接池、Outbox/Router 竞争与共享主机尾部影响；`invite@10` 在同房间合并场景多次超 50ms，独立房间/组的接口场景可达标。
- **分类不降低数值门槛**：核心接口目标（P99≤50ms）适用于 **(A) 独立房间/用户/群的接口级容量场景**；**(B) 单热房间并发压力**为额外的已冻结压力必测类别，单独报告 P99、吞吐、锁等待/连接池/Outbox 积压与容量限制，B 类结果不得被 A 类替代、不得隐藏或删除，B 类超出 50ms 时不宣称满足核心目标。G2 服务顺序一致/room_seq 语义不得为压指标而弱化。
- 最终验收/最终报告必须同时列出 A/B 两类、对应 workload、v4/最终 revision 复验和失败分母；A 类不达标仍按失败处理，B 类作为容量限制进入风险/限制与用户审核。Verification 的 SQL 查询级 P99 方法（perf 专用 PostgreSQL 日志/span 等）必须记录开销与局限，不能用 HTTP 延迟替代 SQL 预算。
- **后台维护查询类 C**：Files GC 候选/未确认对账扫描等后台批量维护查询使用独立预算 P99≤50ms（100k files/195k refs 种子）；当前 `gc_ready_unbound` 37.974ms、`gc_ready_released` 21.340ms 记录为类 C 内，不改变在线点查/列表/SQL 预算，也不能用于替代在线类的达标结论。若 GC 影响在线延迟或超出预算，需优化并复验。

## 11. 群聊布局参考（2026-12-17 用户补充）

- 用户提供群聊/群基本信息布局截图（保存为 `docs/engineering/reference/wechat-group-chat-layout-reference.png`）并要求群聊消息和群聊天基本信息参考该布局设计；新增 [im-group-chat-layout](../../openspec/changes/im-group-chat-layout/proposal.md)（Web-only、UI 合同/验收计划已冻结并 validate）。
- 布局方向：宽桌面群聊主区 + 常驻右侧群信息栏；真实群名/成员数、成员搜索/头像网格/添加/移出、群名/公告/群头像、现有角色/禁言/转让/退出/解散；960–1279px 可收起面板/Sheet，390px 全屏 Sheet；沿用现有壳层、shadcn 主题与数据/版本/权限合同；不改后端/API/迁移/同步 v4/WS v3。
- 参考图中当前产品范围外的项目不实现、不显示假入口：群二维码、查找聊天内容、入群审批、群聊备注、我在本群的昵称、语音/视频、麦克风/截图等。若用户后续要求这些真实能力，另立含后端数据/权限/调研的变更；本次仅参考布局并保留真实功能。
