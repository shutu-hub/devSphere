# Syncwave Phase 1 Collaboration 服务扩展设计草案

日期：2026-12-16；分支：`refactor`；状态：**设计草案，交 lead 整合后进入 OpenSpec，不是冻结规格，也不是实现或验收结论。**

输入：[Phase 1 设计指令](../phase-1-directives.md)、[微信式基础 IM 执行计划](../../wechat-im-parity-plan.md)、G2 [proposal](../../../../openspec/changes/g2-contacts-groups/proposal.md)/[design](../../../../openspec/changes/g2-contacts-groups/design.md)/[tasks](../../../../openspec/changes/g2-contacts-groups/tasks.md)（只作为输入，本文第 2 节列出修订）、[无外键基线变更](../../../../openspec/changes/im-no-foreign-keys/design.md)、Files owner 并行草案 [files-design.md](files-design.md)（本文 §7 已按该草案对齐；仍是两份未冻结草案）、Collaboration 现有迁移/代码/测试与 Realtime/Web 现有实现，以及 [研究 01](../research/01-contacts.md)、[02](../research/02-groups.md)、[03](../research/03-conversation-actions.md)、[04](../research/04-files-media.md)、[05](../research/05-stickers-emoji.md)、[07](../research/07-schema-perf.md)。

本文只增加本设计草案文件；没有修改业务代码、OpenSpec、迁移、测试、配置、依赖、容器或数据库；没有执行任何性能或集成测试。除 §0.4 记录的 lead 已裁决项外，文中的 DDL、SQL、API、迁移号、索引、版本号都是**候选与建议**，由 lead 评审冻结；文中所有"将/必须"均是待实现的设计义务，不是既成事实。

---

## 0. 结论与范围

### 0.1 主要结论

1. **联系人、群、置顶、消息/撤回、个人表情收藏全部继续归 Collaboration 所有**，不新增联系人/群/收藏服务；Identity 只提供身份、公开资料和用户存在性；Files 拥有文件元数据、对象与字节、文件引用/保存能力；Realtime 不拥有业务库。
2. **联系人表拆为四张事实表**：`friend_requests`、`friendships`、`contact_remarks`、`user_blocks`。每次新申请生成新雪花 ID；未处理申请用无序对部分唯一约束；关系用规范无序对 `(user_low,user_high)`；备注按 owner 私有；拉黑是独立方向事实。黑名单本轮纳入（lead 已定）。
3. **保留 G2 的"反向待处理申请自动接受"**为产品策略；这只在 Stoat 有直接代码先例，OpenIM/Openfire 语义不同，Lead 已要求不得写成三家共识（见 §1.2）。
4. **拉黑采用"原子解除好友 + 清理双方备注 + 终结 pending 申请"的策略**；解除拉黑不恢复好友/备注/pending，必须重新申请。被拉黑方不获得"谁拉黑了我"的查询；**lead 已裁决采用通用失败码，不向被拉黑方暴露拉黑状态（U1）**。拉黑不影响既有单聊历史读取、消息历史、共同群成员关系或群消息。
5. **单聊好友门禁、群创建初始成员仅好友、群邀请仅邀请人的好友**保持为产品策略；好友与拉黑门禁都在事务内读取当前持久事实，不能依赖客户端联系人缓存（证据缺口见 §1.2）。
6. **群不建新表**：`rooms` 追加 `status`、`announcement`、`profile_version`、`mute_all`；`room_members.role` 扩展 `admin`；每个房间最多一个 active owner 用部分唯一索引；群头像继续后置，不保存假 URL、不预留不可用字段。`join_seq`/`membership_epoch` 保持。群创建、邀请、角色、禁言、转让、退出、解散全部由服务层统一校验。
7. **群/联系人/置顶事件做减法，文件引用事件是唯一必要例外**：`user_control_events` 仍只允许 `room.added`/`room.removed`；`room_events` 仍然只服务消息。群资料、全员禁言、角色、禁言、转让、置顶、联系人**不写新 Outbox/控制事件**。`room.member.changed` 只为改变 Router 可投递成员集合的操作写一条房间级事件（邀请、移除/退出、解散）；房间创建已有 `room.created`，不重复写成员事件；不再为每个成员或每个角色/禁言操作重复写 Outbox。解散保留逐成员 `room.removed` 控制事件但只写一条 `room.member.changed`。为对接 Files 草案，文件类消息/撤回/群解散增加最小 `file.reference.confirmed`、`file.reference.released`、`file.scope.released` 事件（普通消息事件和无路由成员事件仍不相干）；这些事件走独立 Files 引用流，不进 Realtime Router；收藏确认/释放需要扩展 `outbox_events.aggregate_type` 支持 `user`（§3.6）。这是对 G2 及最初"零扩展"想法的修订，依据 Files 草案、当前 Router 实际消费字段和 Files ref_version 契约。
8. **会话置顶**在 `room_members` 当前 active 行上加 `pinned` 和 `preferences_version`；不建表；不加免打扰字段/空开关（lead 已定后置）。置顶 API 是目标态幂等 PUT；只在值变化时递增 `preferences_version`；重入新 epoch 默认未置顶。
9. **消息内容**不自建文件表或文件列：继续使用 `messages.content_type`/`content`。冻结 `text/plain`、`image`、`file`、`sticker` 四种消息类型（`image`/`file`/`sticker` 是消息语义，不是 MIME）；文件类消息 `content` 只能是恰好包含 `file_id` 的规范 JSON，不复制名称/MIME/尺寸/URL；请求指纹继续为 `content_type + 0x00 + content` 的 SHA-256。按 Files 草案采用 **reserve→本地事务提交→confirm/release 事件**：文件消息在调用 Files 前预生成 message_id、事务外 reserve、事务内复核并同事务写消息与 `file.reference.confirmed`；撤回在清空 content 同事务捕获旧 file_ids 写 `file.reference.released`；群解散写 `file.scope.released`；事件走独立 Files 引用流。下载/预览走 Collaboration 签发的短时读 grant（Files 本地验证，不回调），不复制元数据、不返回对象 URL。撤回沿用 P1 语义，收藏引用保留。
10. **个人表情收藏关系归 Collaboration**（lead 已裁决保留）：`user_sticker_favorites` 在 `(user_id, file_id)` 之外保留**严格单调的 `favorite_version` 与删除墓碑 `removed_at`**；lead 已裁决使用 Collaboration DB sequence 的 `favorite_version`（Files 草案 §0.4/§9.1 同步记录），`removed_at` 保留版本。不新增行雪花 ID；收藏使用同一 file_id，不复制字节/元数据。保存/取消走 Files reserve/confirm/release 事件，不使用"同步保存授权"或读取回调；跨端通过 `/sync` 活跃收藏页段（lead 已裁决 token v4）；最近使用仅本地。该归属**不构成致命问题**。
11. **版本（lead 已裁决）**：`/v1/sync` 与房间 `after_change` 共享的 token codec 升到 **v3**（联系人/申请/黑名单页段，同时使旧 v2 token 全量 reset；共享版本导致的房间游标 reset 已接受）；个人收藏页段升 **v4**；消息内容类型落地时 WebSocket 协议升 **v3**（所有 v2 客户端被明确拒绝，不静默丢帧）；群/置顶的加性字段不单独升版本。
12. **迁移顺序**：无外键基线变更 `im-no-foreign-keys` 已实现并自测（Identity/Collaboration `0002_remove_foreign_keys.sql` 已存在，当前两库 FK=0；独立最终验收仍待统一复核，见 [证据报告](../../../engineering/evidence/wechat-im-parity/no-foreign-keys/20261216-apply/REPORT.md)）；本文建议 `0003_contacts_and_blocks.sql`、`0004_group_management.sql`、`0005_conversation_pin.sql`、`0006_sticker_favorites.sql`。消息内容类型无 DDL。所有新表无 FK、无 UUID、无触发器、业务 ID 为 BIGINT 雪花/复合自然键。
13. **同步读取边界（lead 已裁决）**：联系人/申请/黑名单/收藏的**权威集合只通过 `/sync` 完整枚举页段**读取，**不新增**独立分页 GET 列表；写操作走 HTTP。这样避免 G2 未决的"HTTP 列表与 sync 完整枚举无版本乱序覆盖"问题。若未来要保留 GET，必须重新设计版本或限制其非权威用途，不属于本轮。
14. **不因功能新增实时 WS 帧**；联系人、拉黑、群资料、角色、禁言、置顶只能通过下一轮 `/sync`、明确操作响应、重连或显式刷新收敛。服务端权限拒绝始终实时生效。对群资料这类非关键路径，正确性足够；延迟和"不即时"必须在 UI 与验收中如实表达（§4.3、§6.5）。
15. 没有新增 Notifications/Social/搜索/语音视频/RTC/群头像/免打扰/命名 custom emoji/pack/商店/分享。没有性能、并发或集成测试结果可宣称；§8、§9 是待执行的验收计划。
16. **本草案已按 Files owner 并行草案与 lead 2026-12-16 裁决对齐**（见 §0.4）：短时 HMAC 读 grant（TTL 30s，不回调）、`file_references` reserve/confirm/release 与独立 Files 引用事件流（schema_version 2、aggregate_type 加 user）、`ref_version`、预生成 message_id、同 file_id 收藏、`scope_id` 仅生命周期定位、单文件消息、Collaboration DB sequence 的 favorite_version 等。剩余仅是 OpenSpec 冻结/实现细节（如墓碑清理、U8）。

### 0.2 已由 lead 固定的前置决策（本文遵循）

- 好友/拉黑/备注/申请归 Collaboration；Files 拥有文件事实、对象、真实 MinIO；Realtime 只做 BFF/WS/路由（phase-1-directives §2）。
- 无外键、BIGINT 雪花 ID、最小复用、无冗余是硬约束；现有 FK 删除已由 `im-no-foreign-keys` 完成（phase-1-directives §4），本设计只追加功能迁移、不修改 `0001`/`0002`。
- 免打扰后置，不设计空开关（phase-1-directives §1.3）；群头像延后（§1.2）；用户表情收藏关系默认 Collaboration（§1.6）。
- 好友门禁、仅好友初始成员/邀请、反向申请处理是产品策略，研究证据不足必须显式记录（phase-1-directives §1.1；research/01 §0.2、§2.6、research/02 §0）。本文不把它们写成三家代码共识。
- Files 新服务、真实 MinIO、服务端代理上传/下载；下载/预览授权必须由拥有消息/群/收藏权限的业务 owner 证明（phase-1-directives §1.5、§3）。
- 当前 P1 不变量（消息幂等 ACK、事务内无外部调用、同步游标、撤回语义、Router fail-closed 等）不得被新功能削弱。
- Files owner 草案已给出短时读 grant、reserve/confirm/release、独立 Files 引用事件流（`design-drafts/files-design.md` §3.5、§4.2-§4.6）；lead 已裁决其关键调用方向与 TTL 30s、schema_version 2、aggregate_type 加 user 等（§0.4），其余细节随 OpenSpec 冻结。本文不再把"每次下载回调 Collaboration"作为候选当前方案。

### 0.3 明确不在本文范围

用户计划 2.3 的非目标全部保持：语音/视频消息与通话、消息搜索、离线/移动推送、邮件/短信、Social/RTC/支付、公开群/二维码/链接/申请审批、群昵称、消息编辑、回复/转发/@提及、硬删除/仅我删除、生产部署、提交/推送/归档；以及 G2 明确排除的群系统消息、自定义角色、全局管理员绕过。

### 0.4 Lead 裁决记录（2026-12-16，优先于本文此前的建议）

以下为 lead 对 Phase 1 Collaboration/Files 设计的明确裁决；下方如有仍写"建议/待冻结"且与本记录冲突的条款，以本记录为准，并已在相关章节同步修正。

1. **下载/预览授权**：Collaboration 按当前权威事实签发 short-lived file grant；Files 验证 grant 并逐请求经 Identity 验会话；**不做每次文件读取回查 Collaboration**。TTL 暂冻结为 **30s**；撤权边界 = 新 grant 立即拒绝、已签发 grant 最多 30s、已开始字节流不可收回。下载回调授权设计**删除**；仅在 §10.2 作为被否决备选记录。
2. **文件引用绑定**：Files **不消费 `message.created`/`message.updated` 解析正文**。新文件类消息：事务外预检 → 预生成 `message_id` → Files reserve（`confirmed_at=NULL`）→ 本地事务写消息 + room/outbox + 一条最小 file-reference confirmed Outbox → 提交 → Worker 发专用 Files 引用事件 → Files confirm；撤回/释放同理。文件引用事件走**独立 Files 引用 stream/consumer**，不进 Realtime Router 消费范围；签名/服务凭证/发布 ACL 由 platform/Files 设计。Outbox envelope `schema_version` 暂保持 **2**，扩展 `event_type` 映射；`aggregate_type` 新增允许 **`user`**（`sticker_favorite` 事件用 `aggregate_type='user'`、`aggregate_id=user_id`、`aggregate_version=favorite_version`；message/room/scope 事件用既有 `message`/`room` aggregate）。这些属于 Files/收藏波次的新增设计，**不改变 Wave 1 联系人/群的无新事件方案**。
3. **群解散**：解散时释放该房间 message 文件引用（scope release，按 `scope_id=room_id` 批量，不逐消息枚举；收藏引用保留；room avatar 后续同房作用域/事件处理）。成员退出/移除/删除好友不释放消息文件引用；授权由 Collaboration grant 拒绝或允许（U14）。此生命周期字段/事件由 Files 波次处理。
4. **收藏**：保留 Collaboration 所有；保留 `user_sticker_favorites` 的 `favorite_version` + `removed_at` 版本/墓碑方案；收藏变更也用 Files reserve/confirm/release 事件，不再使用"同步保存授权"或读取回调。收藏同步 token **v4**；最近使用仅本地。
5. **消息内容与版本**：接受 `text/plain`（原文本）、`image`、`file`、`sticker`；新类型**每条消息恰好一个 `file_id`**，content 为严格紧凑规范 JSON `{"file_id":"<十进制雪花>"}`；`image`/`file` 要求 actor 为上传 owner（Files reserve 校验），`sticker` 允许 owner 或当前 Collaboration 活跃收藏（由 Collaboration 验证并断言给 Files）；无多文件/元数据/URL。WS protocol **v3**；sync token **v3**（联系人/群），收藏 **v4**；共享 sync/room codec 的 v3 全量 reset 接受。
6. **事件最小化**：接受 U7：只有成员集合变化写一条 room-level `room.member.changed`（需要时按用户写控制事件）；角色/禁言/转让/全员禁言/资料只递增 `acl_version`/`profile_version`，不写 Outbox；解散写一条 room-level `member.changed` + per-user control。Router 对 disbanded 房间返回空快照必须测试。
7. **其余裁决**：U1 采用通用错误（被拉黑方不暴露）；U2 保留反向 pending 自动接受；U3 不新增 HTTP 联系人/申请/黑名单/收藏列表，权威集合只走 `/sync`；U4 共享 v3、收藏 v4、接受 reset；U5 三种新类型 + 单 file；U9 不新增公开 `room_disbanded` 错误；U11 先不新增 Identity public 批量接口，由客户端缓存/并发获取既有公开单用户资料并记录风险（测量失败再立项）；U12 先按全局 sync 轮次真实测量 2 MiB 上限；U13 接受成员列表顶层 `acl_version`/跨页重取；U14 文件读取按消息可见性、收藏独立；U15 纳入上传自己的图片成为表情（依赖 Files purpose）；U16 仅旧 direct active pair 回填 friendship，不追溯旧群；U6/U10 按上述第 2/1/4 点更新。U17 的 `favorite_version`+`removed_at` 及 Collaboration DB sequence 来源已被 lead/Files 草案记录为裁决（Files 草案 §0.4/§9.1），墓碑清理策略留在实现细节中冻结。**U8（no-op 是否递增版本、`preferences_version` 既有建议）未被本次裁决明确覆盖，仍待 lead 在 OpenSpec 冻结前确认。**

---

## 1. 证据与门禁

### 1.1 使用的现有代码/研究证据

| 主题 | 现有代码/研究证据（只读引用） |
| --- | --- |
| 现有表/约束 | `syncwave-rust/services/collaboration/migrations/0001_collaboration_init.sql`：`rooms`/`room_pairs`/`room_members`（`:3-60`）、`messages`（`:62-91`）、`room_events`（`:93-109`）、`user_control_events`（`:111-128`）、`outbox_events`（`:137-174`）。 |
| 现有用户对锁与建房 | `services/collaboration/src/service.rs:640-723`（`direct:{low}:{high}` advisory xact lock）；`:604-785` 建房；`:1249-1369` 发送和原键幂等顺序。 |
| 现有成员/发送/撤回/成员快照 | `service.rs:965-1210`、`:1580-1668`、`:1670-1707`、`:1711-1738`。 |
| 现有同步 | `services/collaboration/src/sync.rs:13-14`（v2）、`:41-48`（token 字段）、`:273-278`（响应）、`:323-452`（轮次与分页）。 |
| 现有结构 | `services/collaboration/src/http.rs:80-125`（路由）、`identity.rs:104-135`（事务外用户存在性批量检查）、`outbox.rs:201-213`（subject 映射/schema 版本）、`:374-384`（未知类型失败）。 |
| Realtime 实际消费 | `services/realtime/src/router.rs:34-58`（信封/消息数据）、`:144-236`（事件分支、成员缓存、版本要求）；`internal.rs:186-190`（Router 只反序列化成员 `user_id`/`join_seq`）；`protocol.rs:10`（协议 v2）；`gateway.rs:264-286`（`/sync` 透传）。 |
| Web 约束 | `syncwave-web/src/shared/realtime/protocol.ts:4,17,148-165`（协议 v2、硬编码 `text/plain`）；`shared/api/chat.ts:139-146`（发送硬编码）；`features/chat/model/pending.ts:14,60`（pending 硬编码）；`shared/api/chat-validation.ts:126-134`（sync 只校验两段）；`features/chat/model/rooms.ts:43-83`（当前合并守卫）；`electron/chat-policy.mjs:17-35`（路由白名单）。 |
| 现有测试 | `services/collaboration/tests/migration_contract.rs:20-34`（当前断言表数/应用迁移数）；`tests/room_message_integration.rs:203-244,301,304-314`（创建单聊/群、邀请权限的旧预期）；`tests/schema_contract.rs:25-120`（表清单、无 FK、ID 类型、runtime）。 |
| 无外键基线 | `openspec/changes/im-no-foreign-keys/design.md:25-47` 确认 Collaboration `0002_remove_foreign_keys.sql`；当前 AGENTS 与本设计写作时的工作树确认该变更已实现并自测、两库 FK=0（独立最终验收待统一复核），见 [REPORT.md](../../../engineering/evidence/wechat-im-parity/no-foreign-keys/20261216-apply/REPORT.md)；本设计不重复、不修改该迁移或测试。 |
| Files owner 草案（并行，未冻结） | [files-design.md](files-design.md)：§3.5 短时读 grant、§4.2 预检预留→提交→确认、§4.3 grant 签发、§4.4 引用事件/独立流/对账、§4.5 撤回/解散/收藏释放、§4.6 收藏与 ref_version 要求、§4.8 消息内容/协议、§4.9 Collaboration 待办、§9 未决项。本文 §7 与之对齐，不修改该文件。 |
| G2 输入 | `openspec/changes/g2-contacts-groups/design.md` D2（`:55-103`）、D3（`:105-116`）、D4（`:118-175`）、D5（`:177-202`）、D6（`:204-211`）、D7（`:213-219`）。 |

### 1.2 明确标出的证据不足与产品策略

以下不是三开源代码共识，必须在 OpenSpec/验收中作为产品策略和风险披露：

1. **单聊新消息/新建单聊要求好友**：只有 Stoat 的明确代码；OpenIM 仅可配置 `friendVerify` 且默认 false；Mattermost/Rocket.Chat/Openfire/Tinode 不做此检查（research/01 §2.6、§0.2）。
2. **群创建初始成员与群邀请仅限邀请人的好友**：只有 Stoat 有部分先例；OpenIM/Mattermost/Rocket.Chat/Synapse 不限好友（research/01 §2.6；research/02 §0、§2.3）。
3. **反向待处理申请自动接受**：明确代码只有 Stoat；OpenIM 是两条 pending 并存、接受一侧时把反向也标 accepted；Openfire 用 `ask/recv` 状态（research/01 §2.2、§0.2）。
4. **拉黑同时解除好友/清备注/终结 pending**：Stoat 覆盖关系状态是直接先例；OpenIM/Openfire/Rocket.Chat 等保留好友/成员事实或房间级 flag（research/01 §2.5、§4.4）。本项目选择较严格且门禁最简的策略，属产品规则。
5. **群主转让旧主降为 member、owner 数据库唯一、profile_version、preferences_version**：分别是本地产品/加固选择，不是统一开源行为（research/02 §0；research/03 §0.2、§4.1）。
6. **个人表情收藏归 Collaboration**：这是 lead 的归属决策；外部证据证明收藏是用户级持久关系（Signal Desktop、Telegram Web、TDLib），但没有现成服务端表可照搬（research/05 §6.9）。依赖 Files 的保存/授权能力，见 §7、§10。

### 1.3 三开源门禁与最小性

各新增表/字段的替代方案比较和“为什么不能复用”的证据已在 research/01 §4.2、research/02 §5.2、research/03 §4.1、research/05 §4.2/§6.9、research/07 中给出；本文只做落地选择。没有为任何表/字段添加未证明的查询索引；没有为了“预留”加不可用字段（群头像、免打扰、会话删除、消息编辑、命名表情目录、pack）。

---

## 2. 对 G2 的修订清单

| # | G2 内容 | 结论 | 修订后的设计 |
| --- | --- | --- | --- |
| 1 | Non-Goals 排除黑名单 | **修订** | 黑名单本轮纳入：`user_blocks`、`PUT/DELETE /v1/contacts/blocks/{user_id}`、`/sync.blocks` 页段、申请/单聊门禁/原子解除好友语义（§3.1、§4.1）。 |
| 2 | `0002_contacts.sql`、`0003_group_management.sql` | **修订编号** | 无外键基线 `im-no-foreign-keys` 已实现并占 `0002`；本文建议 `0003` 联系人+拉黑、`0004` 群、`0005` 置顶、`0006` 收藏。不得覆盖/编辑 `0001`、`0002`（§3.7）。 |
| 3 | `friend_requests.updated_at`；未处理无序对唯一 | **修订字段** | 删除 `updated_at`（状态只从 pending 转一次终态，`created_at`/`resolved_at` 足够）；保留每次尝试新雪花 ID、终态幂等行；pending 无序对部分唯一 + 两个 pending 查询索引（§3.1）。 |
| 4 | 反向 pending 自动接受 | **保留，标明产品策略** | 仍为同一事务接受原申请，不插入第二条 pending；SLA 和响应结果明确（§4.1）。 |
| 5 | 联系人 HTTP GET 列表/待处理列表 | **已裁决修订** | 权威集合只读 `/sync` 完整枚举，不新增无版本的 HTTP 分页列表；写操作走 HTTP（U3 已裁决）。 |
| 6 | 已有 direct rooms 迁移补建好友 | **保留** | `0003` 用 `room_pairs`/`rooms.type='direct'` 幂等补建 canonical friendship；不改房间、消息、成员、群（§3.1、§4.2）。 |
| 7 | 群 `rooms` 四字段、`role` 扩展、active owner 部分唯一 | **保留并细化** | CHECK 明确 direct 房间不能使用群字段；owner 仅对 group 要求恰一个（direct 零个），迁移 preflight 失败即中止；不预建 `avatar_file_id`（§3.2、§4.3）。 |
| 8 | 群资料/角色/禁言写成员 Outbox；解散逐成员写 `room.member.changed` | **修订为最小事件** | 只为 Router 需要的"可投递成员集合变化"写一条房间级 `room.member.changed`（邀请、移除/退出、解散；创建只用既有 `room.created`）；角色/禁言/转让/全员禁言/群资料不写 Outbox，群资料/全员禁言仍递增相应版本；解散保留逐成员 `room.removed` 控制事件（§3.6、§6.4）。 |
| 9 | 角色/禁言/全员禁言"写控制事件"歧义 | **明确拒绝** | `user_control_events` 仅 `room.added`/`room.removed`；不扩 CHECK；角色/禁言由 `/sync` 房间摘要（自己角色、禁言、mute_all）和成员列表（acl 版本）收敛（§3.6）。 |
| 10 | API 错误/权限表 | **细化** | 增加 `friendship_required`、`profile_version_conflict`、`acl_version_conflict`、`mute_all_active`、`invalid_content`、`not_group_room`、`contact_request_conflict`、`sticker_favorite_*` 等稳定码；权限矩阵与版本参数见 §4.3、§5.3。 |
| 11 | 仅两个 sync 页段、token v3 | **修订** | v3 增加 `contacts`、`friend_requests`、`blocks` 三段（不含无版本 HTTP 列表）；群字段作为 RoomSummary 加性字段；收藏 v4 页段（lead 已裁决）；旧 v2 token 明确 reset（§6）。 |
| 12 | 单聊好友门禁、群邀请好友：产品策略 | **保留并披露** | 按 lead 决策保留；OpenSpec 必须写"产品策略、非三项目共识"（§1.2）。 |
| 13 | 群成员/角色变化的 UI 收敛 | **细化** | 成员列表响应顶层加 `acl_version`；客户端分页期间版本变化必须丢弃并重取；摘要按 `profile_version`/`preferences_version` 分别守卫；新增自身 `muted_until` 到 membership（§4.3、§6.5、§9）。 |
| 14 | Existing recall / message text-only | **扩展设计** | 新增 image/file/sticker 内容语义（无 DDL），协议 v3；撤回语义不变但要接入 Files 引用释放/收藏保留（§4.5、§7）。 |
| 15 | 黑名单、置顶、表情收藏、文件相关 UI/API | **新增/后置** | 置顶、收藏与文件/图片/表情是新的垂直切片；G2 UI 规格不覆盖这些，Web/Electron 需要新的设计合同与路由白名单（§5、§9、§10）。 |
| 16 | 群禁言/全员禁言/角色修订测试 | **修订** | 现有成员、角色、邀请、Outbox 数量、sync v2 token 测试需要按新规则更新；不得通过删除安全断言求绿（§9.4）。 |

---

## 3. 数据模型

所有新增表/列：无 FK、无触发器、无数据库函数；时间 `timestamptz`；业务 ID 为 `bigint`（传输为十进制字符串）；关系表不为"每表一个 id"添加冗余雪花 ID（Phase 1 计划 §3.1）。现有 `0001` 保持不变；`0002` 删 FK 由 [im-no-foreign-keys](../../../../openspec/changes/im-no-foreign-keys/design.md) 负责。

### 3.1 联系人、备注、拉黑（建议迁移 `0003_contacts_and_blocks.sql`）

```sql
-- 候选 DDL；最终字段/约束由 lead 在 OpenSpec 冻结。
CREATE TABLE friend_requests (
    id bigint PRIMARY KEY,
    requester_id bigint NOT NULL,
    target_id bigint NOT NULL,
    message text NOT NULL DEFAULT '',
    status text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    resolved_at timestamptz,
    CONSTRAINT friend_requests_status
        CHECK (status IN ('pending', 'accepted', 'rejected', 'cancelled')),
    CONSTRAINT friend_requests_no_self CHECK (requester_id <> target_id),
    CONSTRAINT friend_requests_message_len CHECK (char_length(message) <= 200),
    CONSTRAINT friend_requests_resolved_shape
        CHECK ((status = 'pending') = (resolved_at IS NULL))
);

-- 未处理申请：无序用户对最多一条；终态不参与，允许重新发起新 ID。
CREATE UNIQUE INDEX friend_requests_pending_pair
    ON friend_requests (LEAST(requester_id, target_id), GREATEST(requester_id, target_id))
    WHERE status = 'pending';

-- 两个方向的待处理列表/同步页；按新到旧由客户端处理，不依赖排序方向。
CREATE INDEX friend_requests_pending_incoming
    ON friend_requests (target_id, id) WHERE status = 'pending';
CREATE INDEX friend_requests_pending_outgoing
    ON friend_requests (requester_id, id) WHERE status = 'pending';

CREATE TABLE friendships (
    user_low bigint NOT NULL,
    user_high bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_low, user_high),
    CONSTRAINT friendships_order CHECK (user_low < user_high)
);

-- 反向联系人页：PK 只覆盖 user_low 前缀。
CREATE INDEX friendships_high_low ON friendships (user_high, user_low);

CREATE TABLE contact_remarks (
    owner_id bigint NOT NULL,
    friend_id bigint NOT NULL,
    remark text NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, friend_id),
    CONSTRAINT contact_remarks_no_self CHECK (owner_id <> friend_id),
    CONSTRAINT contact_remarks_len CHECK (char_length(remark) BETWEEN 1 AND 60)
);

CREATE TABLE user_blocks (
    owner_id bigint NOT NULL,
    blocked_id bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, blocked_id),
    CONSTRAINT user_blocks_no_self CHECK (owner_id <> blocked_id)
);

-- lead 裁决：仅旧 direct active pair 补建好友；不追溯旧群，不复活已离开/非 active 成员对。幂等。
INSERT INTO friendships (user_low, user_high, created_at)
SELECT p.user_low, p.user_high, p.created_at
FROM room_pairs p
JOIN rooms r ON r.id = p.room_id AND r.type = 'direct'
WHERE EXISTS (
          SELECT 1 FROM room_members ml
          WHERE ml.room_id = p.room_id AND ml.user_id = p.user_low AND ml.left_at IS NULL
      )
  AND EXISTS (
          SELECT 1 FROM room_members mh
          WHERE mh.room_id = p.room_id AND mh.user_id = p.user_high AND mh.left_at IS NULL
      )
ON CONFLICT (user_low, user_high) DO NOTHING;

-- runtime 沿用 0001 的表级 DML 授权方式（SELECT/INSERT/UPDATE/DELETE）；不给 DDL。
GRANT SELECT, INSERT, UPDATE, DELETE
    ON friend_requests, friendships, contact_remarks, user_blocks
    TO syncwave_collaboration_runtime;
```

说明与约束语义：

- `friend_requests.id` 是每次申请尝试的稳定雪花 ID；申请被拒/取消/接受后行保留供同 ID 幂等重放；新尝试插入新行、新 ID，旧 ID 永不指向新尝试（research/01 §4.2）。`resolved_at` 与状态形状由 CHECK 保障；不需要 `updated_at`。
- pending 无序对唯一是数据库层最后防线；所有关系写操作仍先加用户对 advisory lock 再复验状态（§4.7）。唯一索引冲突应返回稳定冲突，不能吞掉重试成 pending。
- `friendships` 一条规范对即对称事实；`user_low < user_high` 必须由服务按 `min/max` 规范化，不能依赖客户端。`created_at` 表示当前关系建立时间；迁移补建使用 `room_pairs.created_at` 作为历史占位，测试/文档必须说明它不是真实加好友时间（research/01 §4.2 说明 2）。**lead 裁决仅旧 direct active pair 回填**：必须同时存在两个 active 成员，才补 friendship；旧群、已退出/非 active 对不补，不追溯检查旧群既有非好友成员；回填幂等。
- `contact_remarks` 只在当前关系存在时有行；空备注通过删除行表示。解除好友/拉黑删双方备注；不存在"备注指向非好友"的合法状态。备注只返回给 owner，绝不进入对方/profile/public。
- `user_blocks` 为独立方向事实；主键 `(owner_id, blocked_id)` 支持 owner 列表和任意方向门禁（两次 PK 点查或对称查询）。不建 `blocked_id` 反向索引，因为本轮没有"谁拉黑了我"的查询，公开该查询也违反隐私建议。没有 `unblocked_at`/软删除/审计表；解除即删除自身行。
- **不变量**（在关系对锁事务内维护，另加孤儿审计）：(a) 有 friendship 时不存在任一方向 block；(b) 有 block 时不存在任一方向 pending 或 friendship；(c) remark 的双方存在 friendship。`contact_remarks`/`user_blocks` 的 owner/blocked 用户存在性由 Identity 写前检查（无 FK）。
- 索引与查询一一对应：`friendships` PK + 反向索引；`friend_requests` PK + 3 个索引；`contact_remarks`/`user_blocks` PK。没有额外索引；`friendships` 两方向合并的查询形态见 §8.1。
- `friend_requests` 终态历史与重试数据会随尝试增长；本轮不设过期清理/限流，作为容量与反滥用债务记录（§10）。

### 3.2 群字段、角色与 owner（建议迁移 `0004_group_management.sql`）

```sql
ALTER TABLE rooms
    ADD COLUMN status text NOT NULL DEFAULT 'active',
    ADD COLUMN announcement text NOT NULL DEFAULT '',
    ADD COLUMN profile_version bigint NOT NULL DEFAULT 1,
    ADD COLUMN mute_all boolean NOT NULL DEFAULT false;

ALTER TABLE rooms
    ADD CONSTRAINT rooms_status CHECK (status IN ('active', 'disbanded')),
    ADD CONSTRAINT rooms_announcement_len CHECK (char_length(announcement) <= 500),
    ADD CONSTRAINT rooms_profile_version_positive CHECK (profile_version >= 1),
    ADD CONSTRAINT rooms_direct_group_fields CHECK (
        type = 'group'
        OR (status = 'active' AND announcement = '' AND profile_version = 1 AND mute_all = false)
    );

ALTER TABLE room_members DROP CONSTRAINT room_members_role;
ALTER TABLE room_members
    ADD CONSTRAINT room_members_role CHECK (role IN ('owner', 'admin', 'member'));

-- 每个 active 群/房间最多一个 owner；不保证至少一个（由事务/测试保证）。
CREATE UNIQUE INDEX room_members_active_owner
    ON room_members (room_id) WHERE role = 'owner' AND left_at IS NULL;
```

落地 preflight（迁移内显式校验，失败即中止且不静默修复）：

```sql
-- 仅 group 必须有且恰有 1 个 active owner；direct 必须没有 active owner。
-- 任一不满足：RAISE EXCEPTION（具体 SQL 由实现以真实 PG 测试冻结）。
SELECT r.id, r.type, count(m.*) FILTER (WHERE m.role = 'owner' AND m.left_at IS NULL) AS owners
FROM rooms r
LEFT JOIN room_members m ON m.room_id = r.id AND m.left_at IS NULL
GROUP BY r.id, r.type
HAVING (r.type = 'group' AND count(m.*) FILTER (WHERE m.role = 'owner' AND m.left_at IS NULL) <> 1)
    OR (r.type = 'direct' AND count(m.*) FILTER (WHERE m.role = 'owner' AND m.left_at IS NULL) <> 0);
```

字段评审（lead 要求最终评审）：

| 字段 | 结论 | 理由 |
| --- | --- | --- |
| `status` | 保留 | 解散是群终态；仅关闭成员后无法区分"空群/全部退出"和"已解散"；所有业务读写和成员快照应对非 active 房间 fail-closed。direct 永远 active。 |
| `announcement` | 保留，上限 500 字符 | 群资料是可编辑事实，不能写成消息/room_events；只在房间详情返回，不进入房间目录摘要和 sync 大文本。 |
| `profile_version` | 保留 | 群名/公告/未来头像的并发 CAS 与客户端守卫；不混用 `acl_version`、`last_seq`、`last_change_seq`。 |
| `mute_all` | 保留 | 全员发送禁言是房间状态，不能与个人 `muted_until` 或解散状态混用；仅 group 可使用。 |
| `avatar_file_id` | **不加** | 群头像延后；Files 可用后独立迁移加 nullable bigint，不存 URL/元数据，`profile_version` 递增，并走 Files 引用预留/读 grant 验证（§7）；本轮没有 API/字段。 |
| 群角色/资料表 | **不建** | 固定 `owner/admin/member`；群资料在 rooms、角色在成员 epoch 行；复用现有表。 |

补充规则：

- `owner` 唯一索引是"至多一个"；"至少一个"由创建/转让/退出/移除/解散事务与测试保证。direct 房间不设 owner、成员不可变；群 owner 不能直接退出，必须先转让或解散。
- 迁移前必须执行 preflight；若旧数据不满足，迁移失败。不能自动补 owner、删除历史角色或修改消息。新群创建至少 1 名其他成员；`room_members_active_pair`、`room_members_active_user_idx`、`room_members_room_idx` 保留。
- 不新增 `member_count`、unread_count 等物化字段；成员上限 500，`count(*)` 走 active 索引即可（research/02 §5.2、research/07 §3.7）。不新增角色/禁言索引；角色/禁言仍按 `(room_id,user_id)` active 行读写。
- 现有 runtime 表级 DML 授权自动覆盖新列；owner 索引由 migrator 创建。迁移锁/维护窗口按 im-no-foreign-keys 的锁注意事项执行。
- 群头像、通知免打扰、群昵称、自定义角色明确不做。

### 3.3 会话置顶（建议迁移 `0005_conversation_pin.sql`）

```sql
ALTER TABLE room_members
    ADD COLUMN pinned boolean NOT NULL DEFAULT false,
    ADD COLUMN preferences_version bigint NOT NULL DEFAULT 1;
ALTER TABLE room_members
    ADD CONSTRAINT room_members_preferences_version_positive CHECK (preferences_version >= 1);
```

- 只加这两个字段，不加 `notifications_muted`（lead 已定免打扰后置；没有 Notifications 链路时保存该字段不会产生任何实际通知抑制，不能交付空开关）。
- `pinned` 只在当前 active membership 行上生效；`left_at` 历史行也会带默认值，但所有偏好查询必须 `left_at IS NULL`。重入获得新 epoch 新行，置顶/版本默认重置；旧摘要不能复活旧置顶。
- 不新增索引：置顶排序由客户端在完整目录上做，服务端 `GET /v1/rooms` 仍按 `(last_activity_at DESC, id DESC)`，`/sync` 目录仍按 `r.id`；不为置顶建计数/排序表。
- `preferences_version` 是版本守卫，不是物化计数。必要性：置顶变更不递增 `acl_version`、不写 Outbox/控制流；同一 epoch 内 HTTP 置顶响应和 `/sync` 摘要可能乱序到达。没有它时，一个较早读取的 sync 摘要（旧 `pinned`）在较晚到达时会在客户端覆盖刚成功的置顶；现有 `mergeRoomSummary` 只按 `membership_epoch`/`acl_version` 守卫，无法防住。建议保留该字段；若 lead 否决，必须给出等价的客户端串行化/丢弃旧快照证明（未决项 U8）。
- 版本只在目标值真正变化时递增（§4.4）；读响应把 `pinned`、`preferences_version` 放进 `membership`（不是房间顶层），因为它是 per-user 偏好。

### 3.4 个人表情收藏（建议迁移 `0006_sticker_favorites.sql`）

```sql
CREATE SEQUENCE user_sticker_favorite_version_seq AS bigint;

CREATE TABLE user_sticker_favorites (
    user_id bigint NOT NULL,
    file_id bigint NOT NULL,
    favorite_version bigint NOT NULL,
    saved_at timestamptz NOT NULL DEFAULT now(),
    removed_at timestamptz,
    PRIMARY KEY (user_id, file_id),
    CONSTRAINT user_sticker_favorites_version_positive CHECK (favorite_version > 0),
    CONSTRAINT user_sticker_favorites_removed_shape
        CHECK (removed_at IS NULL OR removed_at >= saved_at)
);

GRANT SELECT, INSERT, UPDATE, DELETE
    ON user_sticker_favorites
    TO syncwave_collaboration_runtime;
GRANT USAGE, SELECT ON SEQUENCE user_sticker_favorite_version_seq
    TO syncwave_collaboration_runtime;
```

- 复合自然键，不加独立雪花 ID（收藏关系没有独立于 `(user,file)` 的生命周期，不能被外部引用）。Files 草案要求 `ref_type='sticker_favorite'`、`ref_id=user_id` 的 `ref_version` 必须严格单调，且同一引用重绑/释放乱序时不能误释放新状态；因此需要 `favorite_version`。删除后重新收藏必须得到更大的版本，所以保留删除墓碑 `removed_at` 仅用于版本/状态守卫，**不把它当同步 changelog**：`/sync` 只读取 `removed_at IS NULL` 的活跃行，集合完整替换；墓碑的清理与 Files 引用对账一起另案冻结，本轮不自动清理（否则旧版本请求可把已删除收藏重新插回并破坏 Files 版本比较）。
- 版本分配：lead 已裁决使用 Collaboration DB sequence 的 `favorite_version`（Files 草案 §0.4/§9.1 同步记录）。每次收藏新增/删除请求在**本地事务之外**从 `user_sticker_favorite_version_seq` 取一个严格递增版本（PostgreSQL 序列不随事务回滚，空号允许），新增时先以该版本调用 Files reserve（§7.4），随后本地事务仅在 `incoming_version > current_version`（无行时插入）时改变状态并写 confirmed/released 事件；并发请求提交顺序与版本顺序不一致时，旧版本请求得到稳定版本冲突/幂等结果，不能覆盖新版本。删除/重新收藏同理。序列仅提供版本，不是实体 ID；若 OpenSpec 要替换序列，必须提供等价严格单调版本来源（例如 per-user 持久版本行），不能用时间戳/时间排序 Snowflake 作为"严格"保证。
- `file_id` 是 Files 文件 ID，无 FK、无文件元数据副本；收藏使用**同一 file_id**，不复制字节/元数据/对象（Files 草案 §0.1/§4.6）。`saved_at` 用于展示排序（客户端可排序），不参与 Files 引用版本。`favorite_version` 不暴露给 UI/同步（同步只给 `file_id`/`saved_at`）；Files reserve/confirm/release 与内部核验使用它。
- 不建按 `file_id` 的反向索引：收藏授权按 `(user_id,file_id)` 点查；Files 的生命周期保护由 Files 自己持 `sticker_favorite` 引用，不从 Collaboration 反查（§7.4）。若未来 Files 对账需要按用户/文件范围枚举，再基于真实查询另设计。
- 不设产品数量上限（与 pin 一致，外部实现也各异；若 lead 要上限，需冻结数值、错误码和事务计数，不预建计数表）；不做命名 custom emoji 目录、pack、共享、导入、商店、付费、reaction。Unicode emoji 仍是 `text/plain`，最近使用仅本地（无服务端表/接口/同步）。

### 3.5 消息内容类型（无 DDL）

沿用 `messages.content_type`/`content`；不新增列/表。**新的消息语义冻结为**：

| `content_type` | 语义 | `content` |
| --- | --- | --- |
| `text/plain` | 普通文本（**既有唯一类型，兼容不变**） | 原样文本字符串（继续受 8192 字节上限） |
| `image` | 图片消息 | 恰为 `{"file_id":"<十进制雪花 ID>"}` 的规范 JSON 字符串 |
| `file` | 文件/附件消息 | 同上 |
| `sticker` | 表情图片消息 | 同上 |

- `image`/`file`/`sticker` 是**消息显示语义**，不是 MIME；MIME、文件名、大小、宽高、缩略图、对象 key、URL 全部由 Files 拥有并在读取时返回，消息中一律不存。按 Files 草案 reserve 的 `use` 语义：`image`/`file` → `use='image'`/`use='file'`（Files 校验 ready/purpose='message'/actor 为 owner）；`sticker` → `use='sticker'`（owner 或活跃收藏，`use_basis='favorite'` 由 Collaboration 验证并断言；Files 要求安全位图）；不得仅凭客户端声称文件资格。Files 的 image/file 校验不含独立位图类别强校验（由 Files 元数据与后续解码决定）：本设计按 lead 裁决接受三个消息显示类型，image/file 的具体展示必须始终以 Files 返回的安全元数据/内容类型为准，不能靠可伪造的 content_type 做安全判断；若未来要求严格 image/file kind 校验，需 Files 补能力，不在本轮偷偷假设。
- 新类型的 `content` 必须严格等于紧凑 JSON 对象，仅有一个键 `file_id`，值为严格十进制正雪花字符串；禁止未知字段、重复键、空白、URL、base64、文件名/尺寸/MIME、多文件数组。服务端应解析后按冻结结构重新序列化比较，拒绝不规范形态，避免 JSON 歧义和把客户端元数据写进消息。**lead 已裁决每条消息恰好引用一个 file_id**；Files reserve API 虽然支持多个 file ID，但消息合同不使用多文件数组，不预实现 `file_ids` 形状。
- 既有 `text/plain` 行的 content/constraints 不变；`messages_content_type_len`（1–64）和 `messages_content_size`（8192 字节）足以承载新 JSON，不需要扩列/改 CHECK/加索引。`content_type` 不加数据库 CHECK（类型白名单属于可演进的协议语义，由代码校验和协议版本约束）。
- 请求指纹保持 `SHA-256(content_type + 0x00 + content)`（`service.rs:368-374`），文件消息的文件授权/验证不进入指纹；重试必须发送完全相同的 `content_type` 和 content 字节。相同 `client_msg_id` 但不同文件/语义仍是 `message_conflict`。
- `message.updated` 撤回后 `content=''`、`content_type` 保留；撤回不改变 request_hash/幂等身份；读取顺序是先判 `recalled_at` 再解析 content。
- 没有 `messages.file_id`、没有 `message_files` 表（Files 拥有 file_references）、没有 `custom_emojis`、`sticker_packs`/商店。消息事件仍保留现有 `message.created`（供 Router/协议）；文件引用生命周期走新 Files 引用事件（§3.6、§7.2），Files 不再需要解析消息正文来建立引用。
- 新消息类型是**可观察协议扩展**：需要新 WebSocket 协议版本（§6.3），不能只改 HTTP。组字段/置顶/联系人字段是加性字段，不需要新 WS 帧/协议帧；协议帧结构不变。

### 3.6 现有事件/约束审计与最小扩展方案

这是本次最容易出错的地方。以当前代码为准：

| 现有对象 | 当前约束/消费者 | 本次决定 |
| --- | --- | --- |
| `user_control_events`（`0001:111-128`） | `event_type IN ('room.added','room.removed')`；`room_id NOT NULL`；每用户 `control_seq`；Sync 控制页段；`membership_epoch`/`acl_version` 字段。 | **不扩展类型/约束**。联系人/申请/黑名单/收藏/置顶/群资料/角色/禁言/转让**不写**该表。仅成员加入/移除/解散/退出写 `room.added`/`room.removed`。群资料等通过 `/sync` 房间摘要/详情和图/成员版本收敛。 |
| `room_events`（`0001:93-109`） | `message_id NOT NULL`、仅消息变更日志（`message.created`/`message.updated`）；`after_change` 依赖连续 change_seq；`room_events_message_idx`。 | **不用于任何非消息事件**。群资料/成员/角色/置顶/收藏/好友事件不进入；避免可空 message_id、伪系统消息和破坏 after_change 语义。 |
| `outbox_events`（`0001:137-174`） | `aggregate_type IN ('room','message')`；`schema_version` 必须为 2；Outbox Worker 只发布已映射的 4 种事件类型，未映射直接 failed；Router durable consumer 过滤 `events.collaboration.>`，只认识 4 种事件类型（Router `router.rs:81-89`）。 | **群/联系人/置顶仍不新增事件；按 lead 裁决与 Files 草案新增 3 个文件引用生命周期事件**：`file.reference.confirmed`、`file.reference.released`、`file.scope.released`。消息文件确认/撤回/群解散分别用现有 `message`/`room` aggregate_type；收藏确认/释放需要 0006 显式扩展 aggregate_type CHECK 为 `('room','message','user')`（aggregate_id=user_id、aggregate_version=favorite_version）。Outbox Worker 需扩展 `event_type` subject 映射，发布到**独立 Files 引用流**（如 `events.files.file_reference.>`）；平台负责 stream/consumer/DLQ/ACL；Router 不订阅该流，不得把新事件发到 `events.collaboration.>`。**lead 裁决 schema_version 暂保持 2**；Files consumer 按同一 envelope 版本校验，不升级以避免 Router 同步变更。 |
| `room.member.changed`（现有） | Router 只校验 `data.room_id == aggregate_id`，用 `aggregate_version`（=acl_version）刷新成员快照；不读 role/mute/operation。Web 不直接消费该事件。 | 只为"可投递成员集合变化"写：邀请、移除/退出、解散各写一条；创建已有 `room.created`，不再写 member.changed。角色/禁言/转让/全员禁言不写；Router 不依赖它们。解散写一条 `operation:"disbanded"` 的房间级事件。 |
| `room.created`（现有） | 含 initial members 数组；Router 用于预热成员快照。 | 保持一次创建一条；群创建仍写；群资料/角色不在创建后另发。 |
| Router 成员快照（`service.rs:1711-1738`） | 返回 `acl_version` + active `user_id/role/membership_epoch/join_seq/muted_until`；Router 实际只反序列化 `user_id`/`join_seq`（`internal.rs:186-190`）。 | 扩展读取 `rooms.status`：非 active 房间返回**空成员**（仍带当前 acl_version）；不改变响应字段/Realtime 结构。Router 无需理解 `admin`、`muted_until`、`mute_all`、profile 或 pin。 |
| 逐成员 `room.member.changed` | G2 曾要求角色/成员/转让/解散逐成员写；当前唯一消费者 Router 不需要。 | **lead 已裁决最小集合（U7）**：解散只写一条 room 级 `room.member.changed` + 每成员控制事件；角色/转让/禁言不写。写入量降低，行为更容易验证；不再保留逐成员 Outbox 作为默认。 |

结论与最小扩展方案：

- **Wave 1/2**（联系人、黑名单、群、置顶）不需要任何 `user_control_events`/`room_events`/`outbox_events` 的 DDL 扩展，也不新增事件类型/Outbox。`room.member.changed` 只按 §3.6 的成员集合变化写；角色/禁言/转让/全员禁言/资料/置顶/联系人无新事件。
- **Wave 3**（Files 与文件消息）对接 Files 草案需要新增 3 个 Outbox 事件类型、Outbox Worker subject 映射、独立 Files 事件流/durable consumer/DLQ/NATS ACL/setup 与读 grant 密钥；消息文件事件使用既有 `aggregate_type='message'`，群解散 scope 事件使用 `aggregate_type='room'`，**无需 Collaboration 表 DDL**（Outbox Worker 代码和平台 provisioning 是真实改动）。这些事件不进入 Router。
- **Wave 4**（个人收藏）在 0006 中扩展 `outbox_events.aggregate_type` CHECK 加入 `user`（收藏确认/释放事件 aggregate_id=user_id、aggregate_version=favorite_version）、新增收藏版本/墓碑/序列；仍需 Files 独立流消费（lead 已裁决采用）。**没有新的收藏事件就无法使用 Files 预留/确认/释放协议**；若 lead 未来否决新事件流，则 Files owner 必须改契约（例如收窄 Router filter 后共用流，或另设计引用注册/清理），不能用"继续解析 message.created"冒充已解决。
- 不允许把新文件事件发到 `events.collaboration.>`：Router 当前 durable consumer 过滤全部该前缀，解析未知 event_type 会 poison 并写 Realtime DLQ；也不允许只改 Outbox Worker 不改 provision/ACL。Router 继续只消费它现有的 4 种事件，保持其故障语义不变。
- **lead 已裁决（U6）**：`file.*` 事件使用同一 schema_version=2 envelope、扩展 event_type 映射、独立 Files subject/stream；不把 schema_version 升到 3，避免 Router 同步变更。Files consumer 按该 envelope 版本接受；若未来升级版本必须一起设计 Router/Collaboration/Files，不能单边改。

### 3.7 迁移编号、顺序与完整性

1. 前置已实现并自测（独立最终验收待统一复核）：`im-no-foreign-keys` 完成 Identity/Collaboration `0002_remove_foreign_keys.sql` 与现有测试/清理更新，当前两库 FK=0（证据见 §1.1）；本设计的功能迁移不得重新引入 FK，也不把删 FK 内容混入 `0003`–`0006`。
2. 本文预计（从 `0002` 之后顺延）：
   - `0003_contacts_and_blocks.sql`：四张表、索引、约束、runtime grant、direct 好友回填。
   - `0004_group_management.sql`：rooms 四字段/CHECK、role CHECK 扩展、active owner 部分唯一索引、preflight。
   - `0005_conversation_pin.sql`：room_members.pinned/preferences_version。
   - `0006_sticker_favorites.sql`：收藏表（含 favorite_version/removed_at）、版本序列、runtime 表/序列 GRANT，以及 `outbox_events.aggregate_type` CHECK 扩展加入 `user`（收藏引用事件）；依赖 Files 契约冻结。若 lead 决定以其他方式实现收藏 ref_version/事件，则编号与迁移内容相应调整，但不能把收藏版本藏进无版本的时间戳字段。
   - 消息内容类型与 Files 引用事件（Wave 3）：**0 个 Collaboration DDL 迁移**（消息 content_type 继续可存；`message.created` 等既有列足够）；需要 Outbox Worker/配置/平台 provisioning 与 Files 服务迁移。
3. 迁移文件只追加，不编辑 `0001`/`0002`；SQLx migrator 显式执行；runtime 无 DDL；不自动在服务启动时迁移。
4. 升级验证：fresh DB（0001→0006）与已有 P1 数据库升级；重复 migrator 无副作用；迁移前后 `pg_constraint`/`pg_indexes`/grants 快照；所有新表 FK 计数 0；UUID 列 0；旧表数据行/消息序号/已读不变；`user_control_events`/`room_events` 约束未意外扩展；`outbox_events` 仅按 0006 设计允许 `user` aggregate_type，其他 CHECK 保持不变；新增序列仅 runtime USAGE/SELECT 权限（不授予 DDL）。
5. 无 FK 的完整性责任（服务事务 + 数据库约束 + 审计/测试）：
   - `friendships`/`friend_requests` 的用户 ID 存在性在写前经 Identity 内部 API 验证；Identity 不可用返回 503 且零写入；没有 user-delete API 的当前阶段不存在并发删除，未来用户删除必须新增显式清理契约（record debt）。
   - `contact_remarks`/`user_blocks` 的孤儿检查：`LEFT JOIN friendships`/pending/block 关系；测试写入前后检查。
   - group owner 不变量：active group 恰一 owner、direct 零 owner；迁移 preflight 失败即中止；事务/并发测试保障。
   - 收藏/文件的跨服务引用：Files 校验 file 存在/可用；Collaboration 收藏行永不复制元数据；Files `file_references` 只作生命周期保护而非授权；真实 Files/MinIO 集成测试覆盖。lead 已裁决 `scope_id=room_id` 仅作消息解散生命周期定位、`favorite_version`+墓碑方案（§0.4）；版本来源/实现细节随 OpenSpec 冻结。
6. 迁移之外不得用触发器、影子关系表或通用完整性框架；runtime 不能删除其他服务事实或执行 DDL。任何违反映射在测试/监控里记录但不能静默修复。
7. 迁移 preflight 失败属于合法阻断（`failed/blocked`），不得通过放宽 CHECK、删除 owner 行或清空测试数据求绿。

---

## 4. 权限、状态、事务与并发

### 4.1 联系人状态机与拉黑/备注/解除

关系写操作统一顺序：**Identity 存在性（事务外）→ 用户对 advisory xact lock（前缀 `contacts:`）→ 锁内读取/复验 block/friendship/pending → 写关系事实 → 提交**。锁前缀必须与 direct 建房已有 `direct:` 前缀不同；contact 路径不获取任何房间锁、不调用 Identity/HTTP/NATS/Redis。锁 key 规范化函数所有入口共用（`min/(max`）。

**申请状态机（按当前用户对）**：

| 当前事实 | 动作 | 结果 |
| --- | --- | --- |
| 任一方向存在 block | A 向 B 发申请 | 拒绝（lead 已裁决通用 `friend_request_unavailable`，不泄露被谁拉黑），不产生/修改申请、好友、备注。 |
| A/B 已是好友 | A 向 B 发申请 | 返回 `already_friends`，不建申请、不改关系/备注、不建房。 |
| A→B 有 pending | A 再发同向申请 | 返回原申请（原 ID、原 message、原 created_at）；不更新附言、不插新行。 |
| B→A 有 pending | A 向 B 发申请（反向） | 同事务把 B→A 置 `accepted`/`resolved_at` 并插入 canonical friendship；不插 A→B pending；响应 `accepted`。 |
| 无关系/无 pending/无 block | A 向 B 发申请 | 插入新 pending，新雪花 ID；响应 pending。 |
| pending | 目标 B accept | pending→accepted + resolved_at + friendship（同事务）；只在这一转换中建立关系。 |
| pending | 目标 B reject | pending→rejected + resolved_at。 |
| pending | 发起者 A cancel | pending→cancelled + resolved_at。 |
| 终态 | 同终态动作重试 | 幂等成功返回当前终态；**不重新建立 friendship**（特别地，旧的 accepted 行在解除好友后重放不会把好友加回来）。 |
| 终态 | 不同终态动作 | 稳定 `contact_request_conflict`（409）；不改变状态。 |
| 任意 | 无关用户操作 | 看不到请求：404；目标/发起者角色不匹配：403。 |

补充：

- 发送申请先把目标存在性/非自己校验（事务外 Identity）；目标不存在、自己、非法附言长度、Identity 不可用分别返回稳定 400/404/503。重复 pending 的返回不更新附言（research/01 §4.3）。
- 行动作先按请求 ID 读取不可变的 `(requester_id,target_id)` 再取对锁；取锁后重新读状态并用 `WHERE id=$1 AND status='pending'` 条件更新；`rows_affected=0` 时按锁内状态判定幂等/冲突。避免"接受与取消/拒绝"并发双写；unique 索引兜底。
- 接受前必须复验无任一方向 block，作为 fail-closed 防御；正常不变量下 block 已终结 pending。接受与建立关系、拒绝/取消与 resolved_at 都在同一事务。
- 接受不自动创建单聊房间；不复制用户资料；不写消息、room_events、user_control_events、outbox、user_sync_counters。
- 申请附言上限 200 字符；附言/备注/状态都是普通文本，不解析 HTML/URL；发送成功后同设备如要立即更新权威集合，触发一轮新的 `/sync`（不造第二套本地联系人事实；见 §6.1）。
- 终态行保留、同步/公开 API 不返回终态历史；客户端重试旧 ID 只用于幂等/冲突，不当作"现在仍是好友"的证据（例如解除好友后重放 accepted 返回 200 但不能重建关系）。UI 的当前关系必须读 `/sync` 联系人集合。

**解除好友**：用户对锁 → 若存在规范 friendship 删除；删除双方 `contact_remarks`；不触碰 block、rooms/room_members/room_pairs、消息、已读、群成员、Outbox。无 friendship 时为幂等无副作用成功。任何用户都可解除自己的好友（对称事实，任一方删除即双方不再是好友）。旧的"接受请求"行保留 accepted；关系已消失。

**私有备注**：用户对锁 → 验证当前 friendship（并满足无 block 不变量）→ 非空 1–60 字符 upsert `(owner_id,self,friend_id)`；空字符串删除行；返回本人可见的 remark。非好友/block/不满足返回稳定失败且无写入；其他人永远读不到。备注不写 Identity、不进入对方同步/公开资料。

**拉黑**（关键产品规则，采用推荐方案）：

- `PUT /v1/contacts/blocks/{user_id}`：目标必须真实存在、非自己；用户对锁事务内按顺序执行：**插入/确保 block 行（ON CONFLICT 幂等）→ 删除 canonical friendship → 删除双方 contact_remarks → 终结该用户对的所有 pending 申请**（blocker 是 requester 则 cancelled，blocker 是 target 则 rejected，`resolved_at=now()`），提交。重复拉黑同事务重新确保这些不变量（幂等/自愈），不产生第二条 block。
- 不删除/不修改：rooms、room_members、room_pairs、messages、已读、群成员关系、Outbox、控制流、Realtime 路由。**被拉黑方仍可读既有单聊历史**（与解除好友相同）；拉黑不隐藏共同群或历史文件（§7.2）。
- `DELETE /v1/contacts/blocks/{user_id}`：只删除自己的 block 行；幂等；**不恢复** friendship/备注；不恢复陈旧 pending（终态已终结）。若对方仍有一个方向的 block，用户对仍不能加好友；必须双方都解除且重新发起申请。
- 被拉黑方不获得"谁拉黑了我"的读取能力；`user_blocks` 列表只返回 owner 自己的行。对方只能观察到关系消失和写入失败。**lead 已裁决**：申请统一返回通用 `friend_request_unavailable`（不返回 `blocked` 代码），不提供显式阻塞状态。
- 关系门禁采用"block 事务原子删 friendship"的不变量：单聊新消息/新单聊/群创建/邀请只检查 friendship；block 行本身在发送路径不额外查询，避免热路径多一次随机读。只有发送申请路径需要显式检查任一方向 block（因为申请不以 friendship 为前提）。如果 lead 选择"拉黑但保留好友"的替代策略，则必须在上述四条路径显式检查 block，并在联系人页隐藏被拉黑关系，本设计不默认采用（§10 备选 A2）。
- 拉黑与申请并发：同一 `contacts:` 对锁线性化；谁先提交由锁顺序决定。block 先提交则接受/申请看到终态/block 并拒绝；接受先提交则关系短暂建立随后被 block 删除，最终无好友。测试必须覆盖。

**并发与锁检查点**：同一用户对的发送/接受/拒绝/取消、解除、备注、拉黑/解除拉黑全部串行；不同用户对不互相阻塞（哈希碰撞只会多串行，不会破坏正确性）。关系 path 不取房间锁，direct 建房 path 取 `direct:` 锁但不取 `contacts:` 锁；friendship 读取按房间事务的可见性线性化（见 §4.2）。

### 4.2 好友/拉黑门禁对既有路径的影响

| 路径 | 规则 | 备注/幂等 |
| --- | --- | --- |
| 新建 direct 房间 `POST /v1/rooms` | **新**（`room_pairs` 无该对）必须在交易内存在 canonical friendship；否则 `friendship_required`（403），不创建房间/成员/事件。 | 已存在 direct 房间：按 G2 返回已有房间（不要求当前仍是好友/block 状态），历史可读；旧单聊可由迁移回填好友保持可写。 |
| 单聊新消息新键 | 在 room 锁内、原 `client_msg_id` 幂等检查之后、写入之前，验证当前 active 成员、房间 active、禁言/个人 mute、以及双方当前 friendship；失败 `friendship_required`（403）且不分配 `room_seq`、不写消息/事件/Outbox/已读。 | 群消息不要求好友；direct 房间历史可读；重新加好友/解除拉黑并重新成为好友后新键恢复。 |
| 群创建初始化成员 | 创建者必须与每个初始成员当前是 friendship；不存在/非好友/自己/重复/超过 499 名其他成员/名字非法全部拒绝，零房间/成员/事件写入。 | 被邀请初始成员不要求相互是好友；不追溯检查旧群已有非好友成员；最多 500 个 active 成员。 |
| 群邀请 `POST /v1/rooms/{id}/members` | active 群、active 邀请人、目标非 active 成员、与邀请人当前 friendship、总数 <500；新 epoch、`join_seq=room.last_seq`、`last_read_seq=join_seq`。 | 邀请立即生效无需确认；已 active 返回 `member_exists`；同事务写 `room.added` 控制/计数器/一条 `room.member.changed`。 |
| 群消息 | 仅 active 群成员/角色/禁言规则；不要求好友。 | 解除好友/拉黑不影响已在群内的成员关系、发消息或读历史。 |
| 原 `client_msg_id` 同名重试 | **先**在锁内按 `(room_id,sender_id,client_msg_id)` 查原消息；同指纹直接返回原最小 ACK（即使此后解除好友、拉黑、被移除、被禁言、房间解散或文件不可用）；不同指纹 `message_conflict`；只有新键才做本表门禁。 | 这是 P1 不变量，也是新门禁必须保持的 ACK 语义。发送文件类新消息时，必须先做这次快速原键预检查再调用 Files，避免因文件已失效/被 GC 而拒绝已提交消息的 ACK（§4.5）。 |
| 撤回/已读/历史读取 | 好友/拉黑不增加限制；仍按 active 成员、可见性、原发送者等现有规则。 | 拉黑/解除好友不是房间成员变化，不触发 Router 变更。 |

线性化说明（必须写进验收）：

- 好友解除/拉黑事务只取联系人锁、不取房间锁；房间发送/建房/邀请事务读 friendship 但不取联系人锁。两者并发时以读到的提交状态线性化：若解除/拉黑**已提交**后才读到，则新键拒绝；若读到时关系仍有效（解除尚未提交），该请求可按旧关系成功，不能追溯撤销。不能为了"提交时仍为好友"在房间路径获取联系人锁（会制造死锁顺序）；本设计明确接受"读取时点"线性化。
- direct 建房/已有房间：非好友新建失败；已有 pair 仍可打开历史；block 不删除/不隐藏 direct 房间的成员与历史。新消息仍被门禁拒绝。重新成为好友（解除 block 后重新申请/接受）恢复新键发送，旧房间直接可用（已有 room_pairs 返回）。
- 群邀请的 friend 校验在 room 锁内读取本服务 `friendships`；群创建/邀请不取联系人锁。解除好友/拉黑与邀请/建群并发按提交可见性线性化，测试必须接受两种合法结果之一且无半写。
- 旧群中既有非好友成员不追溯移除；新邀请仍受邀请人好友限制。
- 被拉黑/解除好友后仍能读取共享群与单聊历史；不删除/隐藏双方消息/文件。UI 必须如实展示单聊只读原因，不伪造"发送成功"。

### 4.3 群权限矩阵、生命周期与版本

**统一权限矩阵**（服务层单一函数，HTTP/WS 内部发送共用；无全局管理员绕过）：

| 操作 | owner | admin | member | 约束 |
| --- | --- | --- | --- | --- |
| 查看/读取/发送 | 是 | 是 | 是 | active group；发送受个人 mute/全员 mute_all；personal mute 对所有角色生效（owner 不可被个人禁言）；owner/admin 不受 mute_all 限制；direct 不适用群禁言。 |
| 邀请自己的好友 | 是 | 是 | 是 | 邀请人 active；目标 active 非成员且与邀请人是好友；总数 ≤500；新 epoch/join_seq。 |
| 修改群名/公告 | 是 | 是 | 否 | `expected_profile_version`；仅 group；成功后只按实际变化增 `profile_version`；不写消息/序列/room_events/acl。 |
| 移除成员 | 是（不能移除 owner） | 仅 member（不能移除 admin/self 以外） | 否 | 目标 active、epoch 校验；admin 不能移除其他 admin 或 owner。 |
| 个人禁言/解除禁言 | 是（不能禁言 owner） | 仅 member | 否 | owner 可禁言 admin；admin 不能禁言 admin/owner；`expected_epoch`；禁言只影响新消息键。 |
| 任免 admin | 是 | 否 | 否 | 目标 active、非 owner；`expected_epoch`；不能通过此接口授予 owner。 |
| 全员禁言 | 是 | 否 | 否 | 仅 group；`expected_acl_version`；不改变成员集合。 |
| 转让群主 | 是 | 否 | 否 | 目标 active 非 owner；`expected_acl_version`；旧 owner→member；清目标个人禁言；房间锁内先降旧主再升新主。 |
| 退出 | 否（先转让/解散） | 是 | 是 | 非 owner；自身 epoch 校验；关闭当前 epoch。 |
| 解散 | 是 | 否 | 否 | 仅 group active；`expected_acl_version`；终态。 |
| 置顶 | 是 | 是 | 是 | 任何 active 成员（direct/group 均可）；独立 pinned/preferences_version。 |

**权限/状态版本定义**（客户端守卫与 sync 合并必须一致）：

- `membership_epoch`：同一用户每次加入（含重入）新行递增；角色/禁言/转让不改；旧 epoch 写入/操作必须失败。`join_seq` 在加入时取 `rooms.last_seq`，重入不能读取旧周期隐藏/加入前历史。
- `acl_version`：只在影响权限/角色/成员集合/房间状态时递增：成员 add/remove/leave、admin 任免、个人 mute/unmute、owner transfer、mute_all 变更、解散、群创建初始化值 1。direct 房间加好友/拉黑不改房间 acl。群资料变更不增；消息/已读不改；快照/路由以它 fail-closed。
- `profile_version`：仅群名/公告（未来群头像）实际变化递增；初始 1；direct 固定 1；不改变 acl/成员/消息序列/活动时间。
- `preferences_version`：仅当前成员的 pinned 目标值变化递增；初始 1；与 acl/epoch 独立。
- `last_seq`/`last_change_seq`：仅消息写入/撤回/消息日志推进（保留现有 P1 语义）；群资料/角色/禁言/置顶/解散均不改。
- `last_activity_at`：仅消息活动（现有写入路径）更新；群管理/置顶/资料不更新，排序不跳变。

**各操作事务语义**（除查询外均在 `rooms FOR UPDATE` 下，锁内复验）：

- **群创建**：事务外验证所有成员存在；事务内一次批量验证所有初始成员与创建者 friendship（禁止逐成员 N+1）、重新校验输入；插入 active group（name 验证）、owner+member（epoch=1, join_seq=0, last_read_seq=0）、每个成员一条 `room.added` 控制/计数器（按 user_id 升序）、一条 `room.created` Outbox；提交返回。初始成员上限 499 + owner ≤500；至少 1 名其他成员。不设置角色/全员禁言等额外事件。
- **邀请/加入**（无公开自助加入；邀请即加入）：`rooms FOR UPDATE`；群 active；调用者 active；目标非 active；邀请人与目标 friendship；active 成员数（SELECT count(*) WHERE left_at IS NULL）<500；目标当前最大 epoch+1；插入新成员 `role='member'`、`join_seq=rooms.last_seq`、`last_read_seq=join_seq`；`acl_version+1`；目标 `user_control_events.room.added`（计数）；一条 `room.member.changed`；提交。邀请不需要目标确认，不产生申请/审批。已 active 目标返回 `member_exists` 409；非好友/非成员/满员等失败零写入。重入必须新 epoch 且看不到旧历史。
- **个人禁言/解禁**：校验目标 active、目标 epoch、调用权限（owner 可对 admin/member；admin 只能对 member；owner 不可被禁言）；`UPDATE room_members SET muted_until=... WHERE room_id/user_id/epoch/left_at IS NULL`；仅在实际值变化时 `acl_version+1`；不写 Outbox/控制事件（按 §3.6）。个人 mute 对 role 无豁免（owner 不可被 muted；admin 被 owner 禁言后也不能发）；全员禁言只豁免 owner/admin。只拒绝新 `client_msg_id`，原 ACK 不变。
- **任免 admin**：仅 owner；目标 active、非 owner、目标 epoch；目标角色只允许 admin/member；同目标值视为 no-op（不增 acl）；成功后 `acl_version+1`。不写 Outbox/控制事件；目标可读性/路由集不变（Router 不读 role）。权限撤销（降级）在服务端立即生效。
- **群主转让**：仅 owner；`expected_acl_version` 与当前相等；目标 active 非 owner（事务内锁房重验）；先更新旧 owner 为 member，再更新目标为 owner 并清 `muted_until`；`acl_version+1`；不写 Outbox/控制事件（成员可投递集合未变）。`owner` 唯一部分索引要求此更新顺序；任何一步失败整体回滚，绝不产生双 owner/无 owner。目标若已是 owner（只有调用者自己）不允许。
- **退出/移除**：非 owner 可退出自己；owner 不能退出。移除由 owner（不能移除 owner/自己；可移除 admin/member）或 admin（只能移除 member）执行；目标 active、epoch 匹配；`UPDATE left_at=now()`；`acl_version+1`；目标 `room.removed` 控制/计数器；一条 `room.member.changed`。admin 自己调用"移除自己"等价于退出（允许）；admin 不能移除其他 admin；owner 不能移除自己（错误）。重入新 epoch。
- **全员禁言**：仅 owner、仅 group；`expected_acl_version`；`mute_all` 目标值相同为 no-op（不增 acl），变化则更新并 `acl_version+1`；不写 Outbox/控制事件；发送路径在房间锁内按当前 `mute_all` + 调用者当前角色检查，owner/admin 可发，普通成员新键被拒（`mute_all_active` 403），原 ACK 不变。群摘要/详情/sync 返回 `mute_all`；无 WS 帧。
- **群资料修改**：仅 group、owner/admin；`expected_profile_version`；body 至少一个字段（name/announcement）；name 1–60、公告 0–500；值相同为 no-op；变化时只递增 `profile_version`，不改 acl/last_seq/last_change_seq/last_activity_at，不写 room_events/Outbox/控制事件，不产生系统消息。返回更新后的 RoomDetail。direct 调用 `not_group_room`。
- **解散**：仅 owner、group active、`expected_acl_version`；房间锁内：按 user_id 升序读取全部 active 成员并加锁/更新为 `left_at=now()`；置 `rooms.status='disbanded'`、`acl_version+1`；为每个 active 成员推进 `user_sync_counters` 并插入 `room.removed` 控制事件；写一条 `room.member.changed`（`operation:"disbanded"`, aggregate_version=acl_version）；不删行、不碰消息/房间事件/已读/群关系，不推进 `last_seq`/`last_change_seq`/`last_activity_at`；提交。之后所有业务读写（成员、消息、邀请、资料、加入）都失败；群不可恢复/不可再加入。历史数据保留但成员无法通过业务接口访问。
- **所有群操作**都先检查房间 `status='active'`，但**原消息 ACK 查找除外**（§4.2）。`ensure_active_member` 需要同时验证 `rooms.status`（读路径可单查询/快照），避免异常数据下失效。
- **无全局管理员绕过**；不新增 `is_admin` 或 Identity 功能权限。Future platform moderation 需另立规格。

**Router/Realtime**：群变更中只有成员集合变化写一条 `room.member.changed`；Router 依据 `room_id` 与 `aggregate_version=acl_version` 拉取当前快照（`router.rs:182-194,238-300`）。`MembershipMember` 只反序列化 `user_id/join_seq`，`role='admin'`、`muted_until` 等不会破坏它；不要要求 Router 理解角色/禁言。`membership_snapshot` 读取 active 成员并对非 active 房间返回空成员；解散后 Router 不再向任何成员路由。`message.created` 的 `room_acl_version` 继续让 Router 校验快照版本（`router.rs:195-211`）；`message.updated` 仍拒绝携带 `content`（`router.rs:213-224`），撤回事件保持原形态。现有 Router/Worker 的 schema_version=2 不变。

**群资料无实时事件时的 UI/sync 收敛评估**：

- 正确性足够：所有写操作（发消息、群管理、文件下载授权）由服务端按当前持久状态复验；旧客户端/旧缓存不可能越权成功。角色被降级/被移除后写操作返回稳定 403/404；禁言/全员禁言发送返回 stable 4xx；群解散后无 active 成员可访问。
- 展示收敛：下一轮 `/sync` 房间目录返回 `name/status/mute_all/profile_version` 和当前用户 `role/muted_until`；打开群详情读取 `announcement`；成员列表带 `acl_version`（新增）用于合并。`profile_version`/`acl_version`/`preferences_version` 守卫防止旧 HTTP/sync 覆盖新值。客户端应在打开群信息、收到版本变化、操作 409/403 后刷新，不能伪造即时广播。
- 延迟：正常校准（现有实现约每 30s 窗口）或重连/手动刷新后可见；没有联系人/群资料/置顶实时帧，也没有通知推送。对"必须即时推送给所有成员"的需求，需未来真实 Notifications 消费者与新的协议设计，不在本轮。UI 必须显示 loading/error/stale 态，并在错误后重新读取真实状态；不得用假系统消息或本地预测角色。
- 成员列表分页一致性：只加 `acl_version` 到响应顶层仍不保证跨页一致。客户端必须在分页收集期间发现版本变化时**丢弃本地已收集页并重新获取当前摘要/成员**（成员最多 500，成本有界）；不能用不同 acl 版本的成员页混合覆盖。详见 §5.2、§9。
- 房间目录的顺序/最新消息仍由 sync 轮次刷新；群资料更新不会把群顶到会话列表顶部（不推进 last_activity），符合资料不是消息。

### 4.4 会话置顶语义

- API：`PUT /v1/rooms/{room_id}/pin`，body `{ "pinned": bool }`；只允许当前 active 成员（房间必须存在且 active；使用当前 active 行）；不需要 owner/admin，也不使用 `expected_epoch`/`acl_version`。成员 UPDATE 同时以 `EXISTS (SELECT 1 FROM rooms WHERE id=$1 AND status='active')` 或事务内只读检查 fail-closed（不取房间行锁）。
- 写 SQL 形态（候选，单语句原子，仅锁成员行、不取房间行锁）：

```sql
UPDATE room_members
   SET pinned = $3,
       preferences_version = preferences_version +
           CASE WHEN pinned IS DISTINCT FROM $3 THEN 1 ELSE 0 END
 WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL
RETURNING membership_epoch, pinned, preferences_version;
```

  若返回 0 行，按是否存在房间返回 `room_not_found`/`not_room_member`（读取可见性判断，不在写事务内假成功）。`rooms.status` 的 active 属性由 active 成员关系/解散事务保证；如实现另做读检查，可在同一事务的同一语句/快照中校验，但不引入房间行锁依赖。
- 目标态幂等：重复设置同值返回当前值、不递增版本；值改变才递增 `preferences_version`。丢失响应可以安全重试；并发设备最终由提交顺序/版本收敛（最后提交的变更胜出，不保证跨设备请求先后）。
- 不改变 `acl_version`、`last_seq`、`last_change_seq`、`last_activity_at`、`last_read_seq`、`has_unread`；不写 `room_events`/`user_control_events`/Outbox/控制流；不产生 WS 帧；不触发 Router 快照。pin 不影响发送/已读/撤回。
- 重入语义：偏好位于 active membership；移除后重入得到新 epoch、新行、默认 `pinned=false/preferences_version=1`。客户端摘要合并必须先比较 `membership_epoch`：新 epoch 接受全部新摘要；同 epoch 再按 `preferences_version` 接受置顶/版本；旧 epoch 的旧摘要必须丢弃。pin 的 HTTP 响应也按相同版本规则合并，防止旧 sync 页覆盖新设置。
- 查询：摘要已 join `room_members`，只增加 select 列；点更新走 `room_members_active_pair`/PK。服务端列表/`/sync` 排序不变；客户端在完整房间目录上按 `pinned DESC, last_activity_at DESC, id DESC` 排序。无置顶上限、无 per-device 投影、无免打扰字段/API/UI。
- 主要失败场景：非成员/已移除/房间不存在/非 active 房间拒绝且零副作用；移除与 pin 并发由成员行条件更新/行锁线性化（pin 先成功随后行被移除，或移除先提交导致 pin 更新 0 行）；重入的新行不被旧请求命中（旧请求在移除后 `left_at IS NULL` 不匹配；若在移除前已提交则随旧行结束）。pin 不获取房间锁，不会与"房间锁→成员行"路径形成环（§4.7）。

### 4.5 消息内容与撤回语义

保留 P1 全部不变量；扩展内容类型与 Files 边界。

**发送顺序（HTTP `/v1/rooms/{room_id}/messages` 与 WS 内部发送共用同一 service 函数）**：

1. 校验 `client_msg_id` 形状/长度、总 content 字节 ≤8192、`content_type` 在冻结集合内；对 image/file/sticker 解析并严格校验规范 JSON 与 `file_id` 雪花字符串；计算 `request_hash`（`content_type` + `0x00` + content）。未知类型 → `invalid_content_type` 400；非法结构/元数据/超长 → `invalid_content` 400。
2. **快速原键预检查**（对 image/file/sticker **必须**；text/plain 可跳过，读已提交，不加房间锁）：按 `(room_id,sender_id,client_msg_id)` 查已存在行；同指纹立即返回原最小 ACK，不同指纹返回 `message_conflict`，**完全跳过 Files 调用**。这是为了让已提交消息（包括文件）在文件失效、被移除/解散后仍返回原 ACK；权威判定仍在事务内。
3. 对 image/file/sticker 且预检查未命中：在调用 Files 前**预生成消息雪花 ID**（文件消息必须；未使用 ID 直接作废）并确定 room_id。按 [Files 草案 §4.2](files-design.md) 在事务外调用 `POST /internal/v1/files/references/reserve`：`ref_type='message'`、`ref_id=预生成 message_id`、`scope_id=room_id`、`ref_version=1`、`actor_user_id=sender`、`items=[{file_id, use, use_basis}]`。`use` 为 `image`/`file`/`sticker` 三者之一，与 content_type 一致；`use_basis`：`image`/`file` 只能 `owner`，`sticker` 在本事务外先查当前活跃收藏决定 `favorite`，否则 `owner`（事务内还要复验收藏，见第 5 步）。Files 校验 ready/用途/owner/可信业务断言并创建未确认预留（预留即保护对象）；失败 403/404/409/503 或不可用 → 零 Collaboration 写入，不自动重试。
4. 开始 PostgreSQL 事务；`SELECT ... FROM rooms WHERE id=$1 FOR UPDATE`（即使房间 disbanded 也要能读到）；**先**重查原键（锁内权威幂等）：同指纹返回 ACK，异指纹 `message_conflict`；只有新键继续。若并发请求在此刻才发现同键命中，之前预生成的 ID/预留没有确认事件，交给 Files 对账释放，不写消息/引用/确认。
5. 新键检查：房间 status active、active 成员、个人 mute、direct 房间 friend gate（§4.2）、群 mute_all/角色（按房间锁内读取值）；若消息为 `sticker` 且以 `use_basis=favorite` 使用文件，还要在同一本地事务复验该用户对该 file_id 的收藏仍活跃（防预检后被取消；失败不写消息，预留交 Files 对账）。再次验证内容格式（不重新调用 Files）。group 消息不受好友门禁影响。
6. 使用预生成 message_id（text/plain 可仍在事务内生成）；`UPDATE rooms SET last_seq=last_seq+1,last_change_seq=last_change_seq+1,last_activity_at=now() ... RETURNING`；插入 messages（含 request_hash/content_type/content）；插入 room_events `message.created`；更新发送者 last_read_seq；插入 Outbox `message.created`（Router/协议用，schema v2，含既有字段）；**文件消息在同一事务额外插入 `file.reference.confirmed`**（ref_type='message', ref_id=message_id, scope_id=room_id, ref_version=1, file_ids=[file_id]）。提交后才返回 persisted ACK；整个 PG 事务内零外部调用。
7. Outbox Worker 将 `file.reference.confirmed` 发布到**独立 Files 引用流**（§7.2）；Files consumer 把已有预留 `confirmed_at=now()` 并设置绑定时间。Files 不再消费/解析 `message.created` 正文；预留保护、确认事件和 Files 对账共同覆盖确认延迟/消费者故障（§7.2）。文件读取走 Collaboration 短时读 grant（§7.3）。

**校验/指纹/幂等细节**：

- 文件元数据（name/MIME/size/width/height/URL/缩略图）禁止出现在消息 content；服务端不信任客户端文件声明；权限与存在性只认 Files 验证结果。
- 同一 `client_msg_id` 同指纹重试只产生一条消息、原 ACK、一个 Router 消息 Outbox 与至多一个 Files 确认事件/消息引用；同键不同 `content_type`/content/file_id 返回 409。并发同键请求可能在 Files 留下未被确认的预留（没有对应消息/确认），由 Files 对账核验后释放；不同键引用同一 file_id 时按消息生成新 id/seq，是否允许二次绑定由 Files 使用授权/上限决定（见 §7）。
- 新键校验失败（好友/禁言/权限/收藏并发取消）不分配 `room_seq`、不写消息/事件/Outbox/已读；Files 事务外的 reserve 可能已创建未确认预留，但没有确认事件/消息引用，Files worker 会在 horizon 后通过 Collaboration verify 核验并释放；只要预留存在文件就暂时受保护，失败不会丢对象/产生越权。
- 指纹与撤回：撤回后 `request_hash` 不变；旧键同指纹重试返回原 ACK；撤回不改变 `content_type`；`version+1`、`recalled_at/by`、`updated_at` 更新；现有 sender-only、可见、active 成员、无时限、无管理员代撤、无物理删除全部保留（`service.rs:1580-1668`）。
- **撤回清空 content**：撤回事务在读旧 `MessageView` 时捕获文件类 content 中的 `file_ids`，然后才 `content=''`、version+1、写 room_events 与既有 `message.updated`；若旧消息含文件，**同事务**写 `file.reference.released`（ref_type='message', ref_id=message_id, ref_version=新 message.version, file_ids）。Files consumer 按版本释放 message refs；Collaboration 不直接删文件、不在撤回事务调用 Files。Files 释放可延迟；读 grant 签发在看到 `recalled_at` 后即拒绝，不依赖 Files 清理速度；已签发旧 grant 的 TTL 30s 边界按 §7.3。
- **收藏保留**：已收藏文件由 Files 的 `sticker_favorite` 引用保护；撤回只释放 `message` 引用事件，不释放/删除收藏引用（Files 草案 §4.5/§4.6）。消息被撤回不删除收藏行；收藏 grant 只依据 Collaboration 活跃收藏关系。
- **兼容 P1**：`messages` 无新列；现有 text/plain 的解析/指纹/历史/已读/撤回/after_change/S5 同步语义不改；`message.updated` Outbox 仍不带 content，Router 仍拒绝带 content 的更新事件（`router.rs:213-224`）。`last_message` 摘要直接沿用 message content_type/content；文件预览/元数据由 Files 读取，房间目录摘要不复制元数据。

**WS/history/after_change/sync**：

- 历史 `MessageView`、`after_change`、`/sync` 房间摘要的 last_message 已包含 `content_type`/`content`，服务端返回形状不变（新内容类型只是新值）；`messages` 列表 SQL 不变。无新同步维度、无 per-file 游标。
- **WS 协议需升级**：当前服务端/客户端硬编码协议 v2 且客户端只接受 `text/plain`（`protocol.ts:17,148,165`）；新类型会使旧客户端整帧丢弃，违反"不能静默丢帧/丢字段"。建议在启用 image/file/sticker 的同一发布窗口把 WebSocket 协议升到 **v3**：所有帧版本字段=3，服务端拒绝 v2 客户端，客户端只接受 v3；`message.send` 形状不变（content_type/content 仍为字符串），协议升级是因为可观察内容语义集合变化，不是帧结构变化。旧 v2 客户端不得继续连接/发送，不能通过"服务端只给自己解析新类型"制造半套兼容。ws-ticket 格式前缀变化不在本次范围，沿用现有票据机制。
- **新增 Files 事件不改变消息协议**：`file.reference.*`/`file.scope.released` 只走 Outbox → 独立 Files 流；不进入客户端 WS/`/sync`、不增加消息版本号；Router 只处理 `message.created`/`message.updated` 等既有事件。
- 历史/同步 token 不需要为消息内容类型单独升版本；但必须在同一发布窗口升级客户端（`/sync` 旧客户端若仍能读取历史，会把新 JSON 显示成普通文本；不提供兼容保证）。所有支持客户端在协议 v3 下解析新类型；新/旧服务版本不混用（协调发布）。
- **pending**：Web 的待发记录必须持久化 `contentType` 与原始 `content`（当前 `pending.ts:14,60` 固定 `text/plain`，`chat.ts:139-146` 固定发送）；重试原样发送，不自动重发、不在上传失败时发半条消息；已提交但结果未知的消息用原 `client_msg_id` 重试。`createPending` 接收并保存 contentType；旧 pending 记录以 text/plain 迁移/保留；对文件消息本地渲染可从 content 提取 file_id，字节由 Files 授权加载，不在 pending 中复制文件元数据/字节到消息。
- Room summary/last_message 解析器（`chat-validation.ts` 等）要接受新 content_type；`MessageView` 仍只保证字符串 content，新客户端应对 image/file/sticker 的 content 做形状校验或显示占位，避免把畸形数据渲染为可信内容。服务端已保证内容合法。

### 4.6 个人表情收藏语义

- **保存收到的 sticker**：请求必须带来源上下文（例如 `source_message_id` + `file_id`）；Collaboration 验证来源消息存在、属于当前用户可读的房间（active 成员且 `message.room_seq > membership.join_seq`）、未撤回、`content_type='sticker'`、content 中的 file_id 与请求一致。随后分配一个严格增加的 `favorite_version` 并在本地事务外调用 Files reserve：`ref_type='sticker_favorite'`、`ref_id=user_id`、`scope_id=NULL`、`ref_version=favorite_version`、`actor_user_id=user_id`、`items=[{file_id, use='favorite', use_basis='source_visible'}]`（本地上传路径用 `owner`，由 Files 验证上传者）。Files 创建未确认预留后，本地事务条件写入收藏行（仅当版本更高；已活跃且版本不旧则幂等）并写 `file.reference.confirmed`（ref_type=sticker_favorite, ref_id=user_id, ref_version=该版本, file_ids=[file_id]）；Files 不可用/拒绝不插入收藏。**收藏使用同一 file_id，不复制字节/元数据/有效新 ID**。禁止仅凭客户端任意 file_id 收藏（必须来源可见或 Files 所有权/保存资格验证）。
- **上传自己的图片成为表情**（lead 已裁决纳入，依赖 Files `purpose` 能力）：客户端经 Files 上传 `purpose='sticker'`（或允许的安全图片 purpose；Files 负责解码/像素/帧数/格式/大小校验），Files 返回 file_id；再走收藏接口的 `owner` 路径，由 Files reserve `use_basis=owner` 校验上传者，本地写收藏版本并确认。此路径不发消息。是否把 image 消息作为收藏来源不在本次裁决范围内，M1 先限可见 sticker 消息与自有上传。
- **删除**：`DELETE` 按 `(user_id,file_id)` 幂等；请求分配一个比当前更高的 `favorite_version`，本地事务条件 `UPDATE ... SET removed_at=now(), favorite_version=new WHERE removed_at IS NULL AND favorite_version < new`；成功后同事务写 `file.reference.released`（ref_type=sticker_favorite, ref_id=user_id, ref_version=new, file_ids=[file_id]）。删除提交成功后新的下载/预览 grant 不再签发（已签发旧 grant 在 30s 内仍可被 Files 接受、已开始流不可收回，§7.3）；Files 释放引用后宽限 GC。若并发新版本已提交则返回稳定版本冲突（客户端重读 sync），不删除旧/新中间状态。不删除原始消息，不影响其他用户收藏，不删除文件对象直到 Files 无其他引用/其他文件引用过宽限。
- **跨设备同步**：只读取 `removed_at IS NULL` 的活跃行；`/sync` 新页段（lead 已裁决 token v4，`sticker_favorites`）完整枚举 `file_id`/`saved_at`，删除项在下一轮集合缺失；客户端只在页段完成后原子替换。**墓碑仅用于 Files 版本/并发守卫，不是对外集合同步机制**；不把版本/removed 暴露给客户端。`saved_at` 用于展示排序。收藏变更不写 `user_control_events`/`room_events`；写 Files confirmed/released Outbox（aggregate_type=user）但不推送 WS/`/sync` 即时事件，也不推进房间已读/未读或置顶。
- **离开房间后仍可读**：读 grant 中的 `sticker_favorite` 上下文只检查 Collaboration 活跃收藏关系，不依赖原房间/消息可见性；离开/被移除/群解散后仍允许（Files 的 favorite 引用保护对象）。重新加入新 epoch 不会删除收藏。
- **撤回后保留**：消息撤回只写 message 引用的 release 事件，不删除收藏行/`sticker_favorite` 引用；收藏仍可下载/发送。原消息内容清空后来源上下文失效，但收藏列表仍有效。
- **发送收藏的表情**：客户端用收藏/同步得到的 file_id 发 `sticker` 消息；§4.5 发送流程以活跃收藏行决定 `use_basis=favorite`，Files reserve 校验 ready/用途/位图并信任已验证调用方断言；新目标房间的发送权限仍由当前房间/成员规则检查。Collaboration 不改消息格式、不存 pack/shortcode/URL。
- **删除/去重**：用户可从收藏删除；再次保存同一来源/文件会分配更高版本（tombstone 保留版本历史）并重新 reserve/confirm；不建命名目录/多 pack/共享/商店。最新使用仅本地（按账号隔离，服务端无最近使用表/API/同步）；不把最近当收藏。
- **可行性结论**：Collab 拥有收藏关系**可行且不构成致命问题**；它把"收藏列表/可见性/跨端同步"放在 Collaboration，把"文件事实、引用生命周期、字节、读 grant 验证"放在 Files。lead 已裁决收藏权限归属、`favorite_version`/`removed_at` 方案、reserve/confirm/release 事件、读 grant 30s；Files 草案要求 `ref_version`，本文用严格递增版本分配满足。剩余实现细节是严格递增版本来源（建议序列）与事件流 provision；没有发现必须改派收藏归属的致命问题。若未来 Files 不提供 `sticker_favorite` 引用/读 grant，则"离开/撤回后仍可读"无法成立，需重新设计。

### 4.7 锁顺序与死锁避免（汇总）

| 路径 | 锁/顺序 | 禁止/说明 |
| --- | --- | --- |
| 联系人所有写（申请/接受/拒绝/取消/备注/解除/拉黑/解除拉黑） | 事务外 Identity 存在性 → `pg_advisory_xact_lock(hashtextextended('contacts:'||low||':'||high, 0))` → 读写关系表 | 不取房间锁，不取 `direct:` 锁；不查其他服务；加锁后复验状态。与 direct 建房并发按可见性线性化。 |
| Direct 建房 | `direct:{low}:{high}` advisory lock → 查 room_pairs → 若新建则插入 rooms/pairs/members/事件 | 不取 contacts 锁；已存在房间直接返回。 |
| 消息发送/撤回/已读/群成员操作/资料/角色/禁言/全员禁言/转让/解散 | `rooms FOR UPDATE` → 成员行/消息行/关系只读 → 更新成员/房间 → 控制/Outbox | 不取 contacts 锁，不取 direct 锁（建房路径在新房间上无锁）；成员更新用行/条件；`FOR UPDATE` 保持。 |
| 群创建 | 无既有 room 锁 → Identity 存在性在事务外 → 事务内一次批量 friendship 验证 + 插 rooms/members/events | 成员数上限 500；逐用户控制写入按 user_id 升序或 set-based。 |
| 群解散 | room 锁 → 读取/排序 active 成员 → 关闭成员/房间状态 → 逐用户控制/计数器（user_id 升序）→ 一条 Outbox | 不允许在持有多个用户计数器锁时再获取其他房间锁；计数器更新顺序必须全局统一，避免两群解散/建房共享用户时死锁。 |
| 置顶 | 先读房间 active 状态（不取锁）→ 仅 `room_members` active 行 UPDATE（行锁）；不取 room 锁 | 读状态后若房间并发解散，解散的 room 锁/成员行关闭先于或后于 pin 的成员行锁线性化；不在成员行更新后再取 room 锁，避免与"room 锁→成员行"路径形成环。 |
| 同步/读取 | `REPEATABLE READ READ ONLY` 快照；读关系/房间/消息 | 无锁；不在事务内调用外部服务。 |
| 文件 reserve / 读 grant / 引用核验 | reserve 在 PG 事务外；本地事务内只写 file 确认/释放 Outbox 行（不持 Files 行锁）；读 grant 与内部 verify 只读 Collaboration 事实，签名/查询不调用 Files；Files 锁顺序由 Files 草案负责 | 事务内不调用 Identity/Files/NATS/Redis；reserve 失败不写业务事实，未确认预留由 Files 对账；读 grant 不做网络调用。 |
| 收藏版本/本地写入 | 事务外 `nextval` 取版本并调用 Files reserve（新增时）；本地事务按 (user_id,file_id) 行版本条件更新 + 写确认/释放 Outbox | 不用跨越网络调用持有 PG 事务/行锁；并发旧版本被条件更新拒绝，返回稳定冲突；Files reserve 产生的未用预留由对账处理。 |
| Router 成员快照 | `rooms FOR SHARE` + active 成员读（自动提交快照） | 不反向调用其他服务；房间状态检查 fail-closed。 |

- 用户 ID 升序作为所有"多用户"控制事件/计数器写入的确定性顺序（群创建/解散）；单个邀请只写一个用户。并发两个群解散共享成员时按相同顺序拿 `user_sync_counters` 行，避免交叉死锁。锁内所有读取使用一致顺序：room → member/counter（升序）→ outbox；不回读/锁其他房间。
- 群 owner 转让依靠 room 锁串行，且同一事务先降旧 owner 再升新 owner；owner 部分唯一索引每个语句检查"至多一个"，中途零 owner 在事务内允许、提交前必须一 owner。
- 写路径不自动重试输入/权限/冲突；未知结果不盲目重发。只有现有 Outbox/JetStream 重试机制用于事件发布。不允许使用触发器补偿跨表/跨服务一致性。
- 并发证明测试：好友对并发申请/接受/取消/拉黑、备注与解除、群转让/解散/移除/禁言与发送、群创建/邀请与解除好友、置顶与移除/重入、同 client_msg_id 并发发送、文件 reserve→本地提交→确认/释放乱序、收藏同文件并发加/删/重加、群解散 scope release 与并发撤回、文件 grant 被撤销前后边界。真实 PostgreSQL、多连接/多 HTTP 请求、真实 Files/NATS；不得用内存锁或 mock 替代。

---

## 5. API 与错误

统一沿用 `/v1`、Identity Bearer 认证、`{error:{code,message,request_id}}` 错误格式、ID 十进制字符串、UTC 时间、默认/最大分页 limit（50/100）。所有 body 校验长度和字段；路径 ID 必须是正雪花字符串。新增路由不绕过认证；内部 Files 路由使用服务间凭证（§7）。

### 5.1 联系人/黑名单 API

**lead 已裁决不新增分页 GET 列表**，权威集合只读 `/sync`（§6.1）；没有每用户联系人版本时不得把临时 GET 结果作为客户端正式缓存来源。以下为写/动作 API：

| 方法与路径 | 用途 | 关键语义/返回 |
| --- | --- | --- |
| `POST /v1/contacts/requests` | 发申请 | body `{target_id, message?}`；创建新 pending 返回 201，响应 `{outcome:"pending"\|"accepted"\|"already_friends", request: FriendRequestView\|null}`；重复原 pending/反向自动接受/已好友按 §4.1，返回 200；block 拒绝；不自动建房/建备注。 |
| `POST /v1/contacts/requests/{id}/accept` | 目标接受 | 成功 200 `{request, friendship_created: bool}`；仅 pending 转换且无 block 时建立 friendship；同终态重试 200 `friendship_created=false`；不同终态 409 `contact_request_conflict`；无关用户 404，角色不符 403。 |
| `POST /v1/contacts/requests/{id}/reject` | 目标拒绝 | 200 `{request}`；幂等同终态，不同终态冲突；无关系副作用。 |
| `POST /v1/contacts/requests/{id}/cancel` | 发起者取消 | 200 `{request}`；仅发起者；幂等同终态，不同终态冲突。 |
| `PATCH /v1/contacts/{user_id}` | 设置/清空私有备注 | body `{remark: string}`，空字符串清除；返回 `{user_id, remark: string\|null}`；必须当前好友（否则 `friendship_required` 403）；长度 1–60 或空；仅本人可见。 |
| `DELETE /v1/contacts/{user_id}` | 解除好友 | 204；对称删关系+双方备注；204 幂等；不动房间/历史/群/block/pending 历史。 |
| `PUT /v1/contacts/blocks/{user_id}` | 拉黑 | 204；目标存在/非自己；原子解除好友、清备注、终结 pending；幂等；不删除历史/房间/群；保护隐私。 |
| `DELETE /v1/contacts/blocks/{user_id}` | 解除拉黑 | 204；只删自己的 block；幂等；不恢复好友/备注/pending；对方仍 block 时仍受限制。 |

`FriendRequestView` 候选字段：`{id, requester_id, target_id, message, status, created_at, resolved_at}`。方向由当前用户在 requester/target 中的位置或相等判断；不返回对方公开资料/备注。`outcome`/`friendship_created` 允许客户端不把"幂等重放 accepted"误解为当前好友（当前关系始终以 `/sync` 为准）。

错误建议：自我/非法输入 400 `invalid_request`；目标不存在 404 `user_not_found`（或沿用内部码，冻结前统一）；Identity 不可用 503 `dependency_unavailable`；被 block/不能发 403 `friend_request_unavailable`（lead 已裁决通用错误，不暴露拉黑状态）；申请冲突 409 `contact_request_conflict`；备注要求好友 403 `friendship_required`；越权角色 403 `forbidden`；无关请求 404 `contact_request_not_found`。实际 404/403 信息泄露模型需在契约测试固定。

### 5.2 群 API

| 方法与路径 | 用途 | 关键语义/返回 |
| --- | --- | --- |
| `POST /v1/rooms`（既有） | 创建 direct/group | direct：1 名其他成员且好友；已存在 direct 则返回已有；group：name 1–60、1–499 名其他成员、全为创建者好友；返回 RoomDetail（含新字段）；创建失败零写入。不新增通用建房幂等键（G2 边界保留）。 |
| `GET /v1/rooms`（既有） | 房间列表 | 仍按 `(last_activity_at DESC, id DESC)` 分页；返回新摘要字段（含 pinned/preferences_version/muted_until/status/mute_all/profile_version）。不按置顶在服务端排序。 |
| `GET /v1/rooms/{id}`（既有） | 房间详情 | active 成员可读；含 `announcement`、新摘要字段、现有 member_count；非 active 房间拒绝；现 room status active 校验。 |
| `GET /v1/rooms/{id}/members`（既有） | 成员列表 | active 成员；加上响应顶层 `acl_version`；客户端跨页版本一致性规则；支持 admin role。 |
| `POST /v1/rooms/{id}/members`（既有） | 邀请 | 任意 active 成员邀请自己的好友；新 epoch/join_seq；201 返回成员；失败零写入；不需要 acl 请求参数（重复 active 为 `member_exists`）。 |
| `DELETE /v1/rooms/{id}/members/{user_id}?expected_epoch=`（既有） | 退出/移除 | 权限矩阵+epoch；self=退出，owner 不可退出；admin 仅 member、owner 可 admin/member；目标 owner 不能移除；204。 |
| `PATCH /v1/rooms/{id}/members/{user_id}`（既有） | 个人禁言/解禁 | body `{muted_until, expected_epoch}`；权限矩阵；实际值变化才增 acl；无 Outbox；失败零写入；返回成员视图。direct 保持 `direct_members_immutable`。 |
| `PATCH /v1/rooms/{id}/members/{user_id}/role` | 任免 admin/member | 仅 owner；body `{role:"admin"\|"member", expected_epoch}`；目标 active 非 owner；同值 no-op；成功 acl+1；返回成员视图；direct 拒绝；不能通过此接口设 owner。 |
| `PATCH /v1/rooms/{id}` | 修改群名/公告 | 仅 group owner/admin；body `{expected_profile_version, name?, announcement?}`（至少一项）；版本冲突 409；值相同 no-op；成功只增 profile_version；返回 RoomDetail；无消息/系统提示。direct 返回 `not_group_room`。 |
| `POST /v1/rooms/{id}/owner-transfer` | 群主转让 | 仅 owner；body `{target_user_id, expected_acl_version}`；目标 active 非 owner；旧 owner→member、目标→owner 且清个人禁言；acl+1；返回 RoomDetail；失败零写入。 |
| `PUT /v1/rooms/{id}/mute-all` | 全员禁言 | 仅 owner；body `{mute_all: bool, expected_acl_version}`；实际值变化才增 acl；无 outbox；返回 RoomDetail；direct 拒绝。 |
| `DELETE /v1/rooms/{id}?expected_acl_version=` | 解散 | 仅 group owner；active；acl 匹配；status=disbanded+关闭全部 active 成员+acl+1+逐成员控制+一条 member.changed；204；终态不可恢复。 |
| `PUT /v1/rooms/{id}/pin` | 置顶 | body `{pinned: bool}`；任意 active 成员；返回 `{room_id, pinned, preferences_version}` 或更新后的摘要 membership；幂等；不写事件。 |

- 群操作的版本参数统一：群资料用 `expected_profile_version`；owner-transfer/mute-all/disband 用 `expected_acl_version`；角色/禁言的成员级并发用 `expected_epoch`；邀请不加 expected 参数（目标 active 状态冲突）；置顶不加。冲突返回 409 + 当前 state 可通过后续 GET/sync 获取，不自动重试。
- 期望版本不匹配必须返回稳定 409 且零写入；丢失响应后的相同请求可能得到冲突/权限失败（例如转让后旧 owner 已不是 owner；解散后用户已非成员）。服务端不承诺这些 CAS 操作的跨重试幂等；客户端不自动重试未知结果，应刷新权威状态。角色/禁言/置顶/好友动作按各自的幂等规则（同终态/同目标值）。
- `GET /v1/rooms` 与 `/sync` 的房间摘要返回 `RoomSummary`；客户端验证器需要接受并校验新字段；旧客户端忽略加性字段但不保证新语义。
- 成员列表分页客户端的实现契约：在客户端当前已知 `acl_version` 与响应顶层不一致时，不应用该页；若收集多页期间任一页版本不同/更高，丢弃已收集结果并重新读取房间摘要与第一页。接口本身不承诺跨页快照；成员上限 500 使重取有界。可选实现改为一次返回全量成员或提供 `expected_acl_version` 条件请求，但需 lead 冻结，不作为默认。
- `not_group_room` 建议用于群专用操作遇到 direct 的情况（状态码 409/400 由 HTTP 契约冻结）；member add/remove/mute 的 direct 现状保留 `direct_members_immutable`，避免无证据地改变已有错误码。
- 群解散后旧成员访问按 `not_room_member`/`room_not_found` 失败（成员已关闭）；**lead 已裁决不新增公开 `room_disbanded` 错误**（U9）；客户端通过 `room.removed` 控制事件和 owner 操作响应得知解散，不伪造"群仍存在"。

### 5.3 消息 API（既有路径扩展）

- `POST /v1/rooms/{room_id}/messages`：body 现有 `{client_msg_id, content_type, content}`；允许类型集合扩展为 `text/plain|image|file|sticker`；错误码增加 `invalid_content_type`（既有 400）、`invalid_content`（400）、`mute_all_active`（403）、`friendship_required`（403）、Files reserve 失败映射的稳定码（403/404/409/503，不泄露其他用户文件存在性）；保留 `muted`、`message_conflict`、`not_room_member`、`room_not_found`、`dependency_unavailable` 等。不新增消息行/API 形态。文件消息在新键时会**预生成 message_id 并先调用 Files reserve**；同键预检查命中时不调用 Files；Files 预留但本地未提交/未确认的预留交由 Files 对账。
- WS `message.send` 帧形状不变（content_type/content 字符串），但协议版本升 v3（§4.5、§6.3）；Gateway 发送路径复用同一 Collaboration 内部 API，不需要独立内容校验。
- `GET /v1/rooms/{room_id}/messages`（history/after_change）与 `/v1/sync` 的 MessageView/last_message 已含 content_type/content；没有新字段/新 token 版本（仅客户端解析升级）。
- `POST /v1/rooms/{room_id}/messages/{message_id}/recall` 既有，语义不变；不改 content_type/请求指纹/ACK 身份；返回值含清空后的 content。无管理员代撤。
- **短时读 grant**：新增外部 `POST /v1/file-grants`（用户 access token；候选路径，Files 草案 §3.5/§4.3）。body `{items:[{file_id, context:{kind:"message", message_id}|{kind:"sticker_favorite"}|...（room_avatar 后置）}]}`，最多 50 项；Collaboration 按当前持久事实逐项检查（message：active 成员/房间 active/join_seq/未撤回/content 引用该 file_id；sticker_favorite：活跃收藏行；不检查好友门禁，因为解除好友/拉黑不撤销历史读取），只为允许项签发 `v1` HMAC grant（请求头 `X-Syncwave-File-Grant`；claims 至少 `iss=collaboration, aud=files, sub=user_id, sid=session_id, fid=file_id, purpose=message|sticker_favorite, iat/exp`）；拒绝项统一省略，避免枚举存在性。签名密钥为独立 `SYNCWAVE_FILES_READ_GRANT_SECRET`（与 sync token/服务 token 不复用），**lead 已裁决 TTL 暂冻结为 30s**。Files 本地验证 Identity 会话/grant，不回调 Collaboration；新请求在撤权后立即拒绝签发，已签发 grant 最多 30s 内可用，已开始字节流不可中断。`room_avatar` 仅在未来群头像切片启用。

### 5.4 收藏 API

| 方法与路径 | 用途 | 关键语义 |
| --- | --- | --- |
| `POST /v1/stickers/favorites` | 保存来源 sticker 或自己的图片为收藏 | body 候选 `{file_id, source_message_id?}`；带 `source_message_id` 时验证当前可见的 sticker 消息、content_type/file_id 一致；不带时按当前用户自有/可用文件经 Files reserve `owner` 验证；分配 `favorite_version` 并调用 Files reserve（ref_type=sticker_favorite, ref_id=user_id, use=favorite, use_basis=source_visible/owner），本地版本条件写入并写 confirmed 事件；返回 `{file_id, saved_at}`；同一 file_id 不复制，幂等；Files 不可用不插入收藏；并发版本冲突稳定 409。 |
| `DELETE /v1/stickers/favorites/{file_id}` | 取消收藏 | 204 幂等（已收藏→删除、已删除→幂等）；分配更高 favorite_version → 本地设 removed_at/版本 + 同事务写 released 事件；不删除文件对象/原消息；之后新签发的读 grant 被拒（旧 grant 的 TTL 边界见 §7.3）；并发新版本冲突稳定 409。 |

- 不新增收藏 GET 列表（读取走 `/sync` v4 页段）；不提供 per-device 最近使用；不做目录/pack/shortcode。收藏同步只返回活跃行；`favorite_version`/`removed_at` 是内部版本/并发守卫。
- 其他用户不能保存/引用不可见消息中的文件；不能通过猜测 file_id 绕过（必须经过消息可见性验证或 Files 所有权验证）。
- 图片上传/文件读取 API 属 Files；本轮 Collaboration 不定义其上传接口。读 grant 签发见 §5.3；Files 下载/预览本身由 Files 验证 grant 与 Identity。

### 5.5 错误码汇总（新增/语义相关候选）

| code | HTTP | 场景/说明 |
| --- | --- | --- |
| `friendship_required` | 403 | 新 direct 房间/单聊新键/备注等需要当前好友但不存在；被拉黑/解除统一不泄露差异。 |
| `friend_request_unavailable` | 403 | 任一方向被 block 时申请失败（lead 已裁决通用码，不返回 blocked 状态）。 |
| `contact_request_conflict` | 409 | 申请终态不同动作冲突。 |
| `contact_request_not_found` / `forbidden` | 404 / 403 | 无关用户不可见/角色不允许。 |
| `invalid_request` | 400 | 自己、长度、未知字段、非法 ID 等（可按现有映射细分）。 |
| `user_not_found` | 404 | 联系人目标/拉黑目标不存在（或沿用 `invalid_member`；冻结前统一）。 |
| `not_group_room` | 409（待冻结） | 群专用操作遇到 direct 房间。 |
| `profile_version_conflict` / `acl_version_conflict` | 409 | CAS 版本不匹配。 |
| `mute_all_active` | 403 | 全员禁言下普通成员发新消息；与个人 `muted` 区分。 |
| `invalid_content` / `invalid_content_type` | 400 | 新消息内容结构/类型非法。 |
| Files reserve 映射（如 `file_unavailable`/`file_reference_conflict`/`file_reference_forbidden`/`dependency_unavailable`） | 403/404/409/503 | 发送者无权/不可用/状态冲突；不泄露其他用户文件存在性；由 Files 实际错误稳定映射，不能把未知 Files 错误当成功。读 grant 端点拒绝项省略，不返回存在性细节。 |
| `sticker_favorite_*`（如 `sticker_favorite_source_not_visible`、`sticker_favorite_version_conflict`、`sticker_favorite_limit`） | 403/409 | 来源不可见、版本落后/并发冲突、上限（若 lead 设限）；不暴露无关消息。 |
| `room_disbanded` | 不返回 | lead 已裁决不新增公开错误；旧成员按 `not_room_member`/`room_not_found`，解散由控制事件/owner 响应表达（U9）。 |
| 既有 `member_exists`、`room_member_limit`、`membership_epoch_conflict`、`owner_cannot_leave`、`owner_cannot_be_removed`、`owner_cannot_be_muted`、`direct_members_immutable`、`forbidden`、`not_room_member`、`room_not_found` 等 | 保持 | 新权限矩阵继续使用；错误码不得静默改为成功。 |

具体 HTTP 状态码与错误 message 在 HTTP 契约测试冻结；所有错误格式含 request_id，不返回 SQL/内部堆栈。

### 5.6 内部 API/Files 调用（摘要）

按 Files 草案与 lead 裁决对齐后，跨服务接口如下（关键方向已裁决，函数/字段细节随 OpenSpec 冻结；服务间凭证不是用户 token）：

- **Collaboration → Files（内部）**：`POST /internal/v1/files/references/reserve`（Files 服务发放的 Collaboration caller token）：字段/semantics 见 Files 草案 §3.2/§4.2；用于消息文件、收藏的预留；本文设计不得在 PG 事务内调用它。Files 草案不提供内部 confirm/release HTTP，确认/释放走 Outbox 事件。
- **Files → Collaboration（内部）**：`POST /internal/v1/file-references/verify`（Files worker 的 Collaboration caller token）供 Files worker 对未确认预留对账；输入 ≤50 条引用身份/版本，按 Collaboration 当前事实返回 active/current version 等最小布尔/版本信息，不返回正文/展示元数据。当前只支持 message/sticker_favorite；room_avatar 后置。
- **Collaboration → 外部**：`POST /v1/file-grants`（用户认证）用于消息/收藏的短时读 grant 签发；`POST /v1/rooms/{id}/messages` 等业务流程内部调用 Files reserve。
- **不提供**每次下载回调 Collaboration 的内部接口；Files 读取不回调，只验证短时 grant（Files 草案 §3.5）。**不需要** Collaboration 直接调用 Files 的 save-for-sticker/release-save HTTP 接口；收藏通过 reserve/confirm/release 事件完成。
- **Outbox Worker → NATS**：新增 `file.reference.confirmed`/`file.reference.released`/`file.scope.released` 的 subject 映射与独立 Files stream 发布；需 lead/platform 冻结 stream/consumer/DLQ/ACL。

---

## 6. 同步、事件与版本

### 6.1 `/v1/sync` token v3 与完整枚举页段

现有 sync（`sync.rs`）在单个 `REPEATABLE READ READ ONLY` 事务中读取：用户控制序列（`upper`）、控制事件、房间目录；token 为 HMAC 签名，绑定 user/device/session 和本轮的 `upper`/分段进度；页预算 `limit` 1–100；`control`/`rooms` 各自分页并共同决定轮次结束（`sync.rs:323-452`）。新设计：

- 新 token 版本（lead 已裁决 **v3**；收藏 v4）内部字段在现有基础上增加：
  - `contacts_after: Option<SnowflakeId>`, `contacts_done: bool`
  - `friend_requests_after: Option<SnowflakeId>`, `friend_requests_done: bool`
  - `blocks_after: Option<SnowflakeId>`, `blocks_done: bool`
  - （收藏落地时 v4 加 `sticker_favorites_after`/`done`）
- token 仍不透明、HMAC-SHA256 防篡改、绑定身份和设备会话；解析不到/篡改/v2 旧 token 按现有 `reset_required`（sync scope）处理；room `after_change` token 也因共享版本导致旧 v2 token 返回 `reset_required`（room scope），客户端重取历史基线。**lead 已裁决接受**共享 codec v3 全量 reset（U4）；不拆分 sync/room 独立版本。
- 一次请求返回多个页段；每个未完成页段最多 `limit` 个条目（服务端用 `limit+1` 判 `has_more`），全部在同一读快照中；各段 `has_more` 合并决定本轮是否完成。既有优先级不变：`upper` 是控制事件上限，新一轮从当前 `upper` 推进控制增量并**完整枚举**目录/联系人/申请/黑名单（及 v4 收藏）。
- 轮次算法（与现有语义对齐）：
  1. 无 token 或上一 token 已完成：从当前 `upper` 开始新一轮；控制从覆盖下界开始，房间目录从空、联系人/申请/黑名单各从空开始（完整枚举）。
  2. 带 token 且未完：按 token 中每个段自己的 cursor/done 继续；已 done 的段返回空且 `has_more=false`；未 done 的段从 cursor 继续。
  3. 所有段完成（control/rooms/contacts/friend_requests/blocks/收藏）后，下一次调用开启新一轮。`upper` 校验/覆盖范围（`control_coverage`）、不在 token 中暴露时间戳、无 per-device 投影。
- 服务端查询建议（候选；完整枚举页，按 Snowflake 升序，cursor `COALESCE($2,0)` 以免 OR 破坏索引）：
  - `contacts`：`friendships` 两方向用 `UNION ALL` 各取 `limit+1` 后外层合并/去重（规范对不会重复）、按 peer ID keyset；分支分别命中 `friendships` PK 与 `friendships_high_low`；外层 `LEFT JOIN contact_remarks` 按主键；每行最多 `2*(limit+1)`。响应 `{user_id, remark, created_at}`。
  - `friend_requests`：两个方向（`target_id=$1` 与 `requester_id=$1`）不能直接由同一个普通索引处理，使用两条 partial index 分支 `UNION ALL`（incoming/outgoing）各 `limit+1`、外层按 `id` 排序/取页；响应 `{id, requester_id, target_id, message, status, created_at}`。只返回 pending；终态历史不进入 sync。
  - `blocks`：`SELECT blocked_id, created_at FROM user_blocks WHERE owner_id=$1 AND blocked_id > COALESCE($2,0) ORDER BY blocked_id LIMIT $3`，PK 范围扫描；响应 `{user_id, created_at}`。
  - 收藏（v4）：`SELECT file_id, saved_at FROM user_sticker_favorites WHERE user_id=$1 AND removed_at IS NULL AND file_id > COALESCE($2,0) ORDER BY file_id LIMIT $3`，PK；响应 `{file_id, saved_at}`。墓碑/`favorite_version` 不进入同步；删除表现为下一轮完整集合缺失。
- 响应形状候选（在 v3 中；v4 再加 `sticker_favorites`）：

```json
{
  "token": "v3.…",
  "control": { "items": [], "has_more": false },
  "rooms": { "items": [], "has_more": false },
  "contacts": { "items": [{ "user_id": "…", "remark": null, "created_at": "…" }], "has_more": false },
  "friend_requests": { "items": [{ "id": "…", "requester_id": "…", "target_id": "…", "message": "", "status": "pending", "created_at": "…" }], "has_more": false },
  "blocks": { "items": [{ "user_id": "…", "created_at": "…" }], "has_more": false }
}
```

  实际字段名/是否包含 `status` 由 OpenSpec 冻结；关键点是页段独立、完整枚举、不加入用户公开资料（没有 display_name/avatar/username）。用户资料由客户端经 Identity 公开接口/既有缓存按需解析；这避免跨服务读取/复制与事务内外部调用。
- 新段采用"**完整集合替换**"：客户端在某个页段 `has_more=false` 前不得删除未出现的项；该页段完成后才用完整集合原子替换权威 Query 集合；中途失败/取消/非法响应保留旧集合与旧进度；新轮次开始时重置各段累加缓冲，不提前清空 UI。旧集合的缺失只能在一轮完整枚举后解释为删除（解除好友、取消/拒绝、解除拉黑、删除收藏）；写操作成功响应不直接充当无版本权威列表更新（推荐触发新同步轮次，或只用 HTTP 响应做提示，最终以完整页段为准）。
- 完整枚举与 mid-round 变化：因为每个请求是独立读快照，一个新轮次的集合可能不是严格时间点快照；后续轮次继续收敛。不能返回假空、提前 done 或把中途失败页当成"没有更多"。控制/房间目录现有增量语义不变（解除/移除由控制事件或重置）；联系人/申请/黑名单/收藏以完整枚举消除无 changelog 的问题。
- 轮次与延迟说明：所有较慢的段会延长全局轮次；极端多联系人/收藏用户需要更多页（每页最多 `limit`），期间房间目录的新增量会推迟到下一轮。**lead 已裁决先按全局轮次实现并真实测量 2 MiB 上限**（U12）；如测量不满足再另立分节独立轮次/更大页预算设计，不暗改轮次语义或截断响应。
- 旧 token/不可兼容：v2 前缀/版本直接返回 `reset_required`；Realtime BFF 继续透传 `/v1/sync` 的 `reset_scope=sync` 错误（不涉及新业务规则），新的 room token 版本导致的 `reset_required(room)` 由 Collaboration 的 `after_change` 接口返回；客户端两处均需处理。不能静默把旧 token 当空状态。服务和 Electron/Web 同一窗口发布，旧客户端明确重置。
- 安全：所有段仍由 internal `/sync` 接收 Realtime BFF 带的 user/device/session header 并由 Collaboration HMAC token 绑定；不暴露设备级存储/游标。Realtime BFF 透传 JSON（`gateway.rs`/`internal.rs` 无 schema 解析），但 2 MiB 响应上限与客户端 2 MiB cap 需用代表性数据（大房间摘要 + 各段满页 + 长附言）验证；必要时由 lead 调整页/响应预算，不能截断。新增段不写 contact 事件、不推进 control/room 序列。

### 6.2 客户端合并规则（必须随 API 版本交付）

- 联系人/申请/黑名单/收藏：只读完整 `/sync` 页段（§6.1）；不使用无版本 HTTP 分页结果覆盖；推荐提供一个统一的"新轮次/page accumulator"纯 reducer，具有失败保留、页段完成替换、新轮次重置、reset/重连清理的测试。账号切换/退出/重连遵循现有会话取消与清理语义。
- RoomSummary 合并增加三个独立守卫（候选伪码；以 Web owner 实现/测试为准）：
  - `membership_epoch` 增大：新成员周期，接受全部新成员字段（pin 重置、role/mute、join_seq/last_read_seq）；旧 epoch 拒绝。
  - 同 epoch：`acl_version` 更低拒绝；`acl_version` 更高或相等时接受 `role`、`muted_until`、`mute_all`、`status` 等 ACL 字段（以及 `name` 仅当 `profile_version` 不旧）；`last_read_seq` 保持 max；`last_seq`/`last_change_seq` keep max；`last_message` 按现有 seq/version 规则；`last_activity_at` 取较晚。
  - `profile_version` 独立：只接受不旧于当前资料的 name/announcement；迟到的群资料响应不能覆盖新资料。
  - `preferences_version` 独立：同 epoch 只接受不旧于当前版本的 pinned；迟到的 sync 摘要/HTTP 响应不能覆盖新置顶；新 epoch 默认结构可被接受。
  - 成员列表页顶层 `acl_version` 与当前不一致时丢弃并重取（§5.2）。
- 这些规则必须配纯 reducer 测试（乱序、相等版本、跨 epoch、失败页、多字段同时变化、未知字段/旧协议拒绝）和真实双设备 Electron 验证；不能只凭"通常会刷新"。
- `RoomSummary` 加性字段：`status`、`mute_all`、`profile_version`；`membership` 加 `pinned`、`preferences_version`、`muted_until`（自身）；`RoomDetail` 加 `announcement`。不把 announcement 放入目录/sync 页；字段可见性只对 active 成员。
- 新消息类型：新客户端协议 v3 解析并渲染；`content_type` 白名单 + canonical content 校验在服务端，客户端至少要有对畸形 file content 的 fail-safe 展示；`MessageView`/历史/after_change/`/sync` 的 validator 需接受新类型。pending 记录 contentType；`message.updated` 撤回优先于内容解析。
- Message content 的 Files 元数据/字节由客户端向 Files 请求，按消息上下文授权；不把 Files 元数据复制进消息缓存作为正式消息字段（可作为可丢弃读取视图）。最近使用/表情选择器状态仅本地。
- Electron Main 路由白名单要加入本设计的新 Collaboration 路径和（未来）Files 受控路径；不得开放任意 URL、内部路由、原始 IPC；renderer 不持 token；CSP/sandbox/contextIsolation/CSP hash 不降级。

### 6.3 版本矩阵（lead 已裁决，细节随 OpenSpec 冻结）

| 可观察变化 | 版本/兼容动作 | 旧客户端/旧 token |
| --- | --- | --- |
| 联系人/申请/黑名单页段 + token 字段 | `/sync` token **v3**（共享 codec，房间 after_change token 同版本） | v2 任何 token → `reset_required`（sync/room），客户端真实重建；不静默当空。Realtime/Electron 同窗口升级。 |
| 群字段、pin 字段、消息内容校验（服务端权限/错误码） | 群/pin 为加性 JSON 字段，无独立同步版本；错误码兼容扩展 | 旧客户端忽略新字段但不能依赖新语义；同一发布窗口升级。新消息类型由下一行强制。 |
| `image`/`file`/`sticker` 消息类型 | WebSocket 协议 **v3**（所有帧 version=3；拒绝 v2）；`/sync` token 不需要额外升级；`outbox` schema_version 仍 2 | v2 客户端不可连接/被明确拒绝，不静默丢帧；HTTP 旧客户端不应在生产窗口保留；提供协调升级窗口。 |
| 个人收藏页段 | `/sync` token **v4**（lead 已裁决） | v3 token → reset；旧客户端无收藏页段；无独立 WS 协议升级。 |
| room after_change/旧 token | 与 sync 共享 token codec 版本 | v2 room token reset；客户端重新取基线；lead 已裁决接受共享 v3 全量 reset（U4）。 |
| Files/收藏引用 | 按 Files 草案与 lead 裁决（reserve/confirm/release、独立 Files 流、读 grant TTL 30s）；不改变消息行 schema | 未实现 Files 前不启用 image/file/sticker 发送；不提供假接口。 |

说明：上面同一行内的 `token` 与 `WS protocol` 是两个独立可观察语义；不要把"群资料无 WS 帧"误解为不需要协议 v3 处理消息内容。版本常量实现集中在服务端 `sync.rs`、`protocol.rs` 与客户端 `protocol.ts`；测试必须断言旧版本明确失败/重置，不允许旧客户端静默接收陌生类型或旧 token 被当作最新状态。

### 6.4 事件/Router 消费表与 ACL 版本

| 操作 | `user_control_events` | `outbox_events` | Router 实际影响 |
| --- | --- | --- | --- |
| 好友申请/接受/拒绝/取消、备注、解除、拉黑/解除 | 无 | 无 | 无；对应集合通过 `/sync` 完整枚举收敛。 |
| direct 建房、group 创建 | 每 active 成员一条 `room.added` | direct/group 各一条 `room.created`（含 members） | Router 预热/刷新成员快照；后续消息按 join_seq。 |
| 邀请 | 目标 `room.added` | 一条 `room.member.changed`，`aggregate_version=acl_version` | 刷新成员快照；新成员可被路由，消息按 join_seq 过滤；旧 epoch 历史行不再是 active 成员。 |
| 退出/移除 | 目标 `room.removed` | 一条 `room.member.changed` | 刷新快照，被移除用户不再被投递；消息发送服务端拒绝。 |
| 角色任免、个人禁言、owner 转让 | 无 | 无（lead 已裁决） | Router 不消费 role/mute；成员集合未变，无路由影响；服务端写权限立即按 DB 复验。acl_version 仍递增用于客户端/其他守卫。 |
| 全员禁言、群资料 | 无 | 无 | 不影响可投递集合；发送服务端检查/客户端经 sync；Router 只按消息事件携带的 room_acl_version 校验/刷新。 |
| 解散 | 每个 active 成员 `room.removed`（升序计数器） | 一条 `room.member.changed`（`aggregate_version=acl_version`，operation=disbanded）与一条 `file.scope.released`（aggregate_type=room, aggregate_id=room_id, aggregate_version=acl_version；scope_type=message, scope_id=room_id, 同事务） | Router 取快照（room status 非 active → 空成员），停止投递；客户端 sync 控制移除；Files 按 scope 分批释放该房间 message 引用（不删收藏引用），不逐消息枚举。 |
| 发送文件类消息 | 无 | 同一事务写 `message.created`（既有，Router/协议）与 `file.reference.confirmed`（新，Files 流） | Router 仍按 message.created 投递；Files consumer 确认 message 引用预留；文本消息不写 file 事件。 |
| 撤回 | 无 | 同一事务 `message.updated`（既有，无 content；带 recalled_at/by）与（若含文件）`file.reference.released`（ref_type=message, ref_version=新 message.version, file_ids） | Router 转发更新帧；Files 按版本释放 message 引用；收藏引用不变。 |
| 置顶 | 无 | 无 | 无；偏好版本随 `/sync` 房间摘要。 |
| 收藏增/删 | 无 | `file.reference.confirmed`/`file.reference.released`（aggregate_type=user, aggregate_id=user_id, aggregate_version=favorite_version, ref_type=sticker_favorite, ref_id=user_id） | 不进 Router；Files consumer 确认/释放 sticker_favorite 引用；`/sync` v4 页段只读活跃收藏，授权走读 grant。 |

Router 关键约束：

- 对 `room.created`/`room.member.changed`，Router 只验证 `data.room_id == aggregate_id`，用 `aggregate_version`（归一化 `.max(1)`）作为 required_acl 拉成员快照；不要求逐成员事件（`router.rs:183-194`）。
- 对 `message.created` 校验 `room_id/room_seq/room_acl_version > 0`；按 active 成员且 `join_seq < room_seq` 投递；房间快照版本不足会回源（`router.rs:195-212,238-300`）。新内容类型不改变这些字段/验证。
- 对 `message.updated` 校验 `message_id/aggregate_version`、`room_seq`、`room_acl_version`，并**明确拒绝 data 中的 `content`**（`router.rs:213-224`）；撤回 payload 保持不含 content，带 metadata。不要为了 Files 加 content。
- `MembershipMember` 目前只反序列化 `user_id/join_seq`（`internal.rs:186-190`）；新增 `role='admin'` 不会破帧。不要假设 Router 会读取/执行角色、禁言、mute_all、profile、pin。成员快照仍返回 role/muted_until（现有维护），可用于未来消费者，但本轮不作为路由依据。
- `membership_snapshot` 需读取房间 active 状态并对 non-active 返回空成员（`service.rs` 修改；Realtime response 结构不变）。这样即使解散事件乱序/延迟，Router 以最新 acl 快照 fail-closed。
- 不为 Router 新增 WS 帧/控制事件类型/它消费的 Outbox 类型。新增的 `file.*` 引用事件只进独立 Files 流，Router 不订阅、不扩展 `expected_subject`，仍对现有流中的未知类型 fail-closed；不得把这些新事件发到 `events.collaboration.>`。不得只往 Outbox 插入未映射类型（Worker 会直接标 failed）。Outbox Worker 的 `subject_for`/stream 启动检查需按新流扩展；平台 provision/ACL 同步更新。
- `outbox_events` 的 `aggregate_type` 仅在 0006 按 §3.6 增加 `user`（收藏引用事件）；`event_type` 长度、scheduler/claim 机制保持不变。Outbox Worker/Redis/NATS 的现有可靠性约束不因本设计改变；新事件需要 Files durable consumer/DLQ，平台 provisioning 不在业务服务内隐式创建。
- lead 已裁决采用最小成员事件集合（U7）：不再为角色/禁言/转让写成员事件；若未来有真实消费者需求，按 Outbox 真消费者原则另设计并测量。

### 6.5 无实时事件时的 UI/同步收敛判定

- 联系人/申请/拉黑、群资料/角色/禁言/全员禁言、置顶、收藏：无新增实时事件/WS 帧。正确性由 `/sync` 完整枚举/版本守卫、房间/成员读取和操作响应保证；数据变化对其它设备"最终一致"，以轮次完成/重连为准。UI 在 loading/error/冲突时重新读取权威来源，不造假、不自动把失败当成功、不把旧快照当最新。
- 群资料没有实时事件时，其他成员的当前视图更新延迟到下一次同步轮次或打开详情/刷新；角色的权限效果（被降级后不能操作）在服务端立即生效。群解散的成员界面主要经由 `room.removed` 控制事件和 sync 控制段；Router 立即 fail-closed；两者都不依赖实时资料帧。就 Phase 1 的范围，这种收敛足够；如果产品要求群公告/角色/新朋友即时推送，必须等真实 Notifications/消费者设计，不在本轮添加伪实时机制。
- 成员列表补充 `acl_version` 和客户端分页失效规则是这一结论的一部分：只靠 `/sync` 摘要不足以在成员列表数据上守卫并发角色/禁言变更（现有成员列表只按 epoch 合并）。**lead 已裁决接受**成员列表顶层 `acl_version` 与跨页重取（U13）。
- 连接/重连/校准：不因置顶/联系人/群资料操作重连 WS；这些操作不推进消息恢复游标；页面操作失败不自动伪重试；客户端不新增第二缓存（TanStack Query 正式实体 + Zustand 本地 UI 状态）。

---

## 7. 与 Files 的契约（Collaboration 侧）

前提与对齐：Files owner 已产出并行草案 [files-design.md](files-design.md)（**未冻结**，`services/files` 仍为占位）。本节的调用方向、字段与约束按该草案对齐：**reserve → 本地提交 → confirm/release 事件**、短时读 grant（Files 本地验证、不回调 Collaboration）、独立 Files 引用事件流、`ref_version`、预生成 message ID、收藏 ref_id=user_id/同一 file_id。两份草案须由 lead 在 OpenSpec 中一起冻结；若 lead 修订 Files 草案，本文相应条目必须同步修订，不能一边按旧契约实现。Files 未提供前，image/file/sticker 发送与收藏必须返回依赖不可用/未启用（或服务不暴露入口），不得假成功、建假表或写半条消息。

### 7.1 所有权与数据边界

| 事实 | owner | Collaboration 保存 | 不保存/不做 |
| --- | --- | --- | --- |
| 文件字节、对象存储、MIME/名称/大小/尺寸/缩略图、上传校验、文件状态、`file_references`（message/room_avatar/sticker_favorite）、对象保留/GC、读 grant 验证 | Files | 仅 `file_id`（消息 content/收藏行）和最小引用事件 | 文件名/MIME/size/URL/宽高/缩略图/对象 key；不访问 Files DB；不在消息/房间表复制元数据；不直接调 MinIO。 |
| 文件→消息引用的 `scope_id=room_id` 等定位副本 | Files（生命周期定位器） | Outbox 传递最小 ref_type/ref_id/scope_id/ref_version/file_ids | 副本只用于解散按范围释放，**不是授权/可见性事实**；不据此建 Collaboration 反向文件表/JSON GIN。需 lead 明确批准该业务定位副本（Files 草案 §9-4）。 |
| 消息可见性/历史/加入前隐藏/撤回/解散/成员撤销、好友门禁 | Collaboration | messages/rooms/members/room_events 及当前读事实 | Files 不读消息/房间表，不凭引用表/文件 ID 证明可见性；不把好友门禁事实复制到 Files。 |
| 收藏关系/收藏版本/删除墓碑/跨端同步 | Collaboration（lead 默认） | user_sticker_favorites（+favorite_version/removed_at） | 不存文件元数据；不存 pack/shortcode；不另建 Files 收藏列表。 |
| 读授权事实与凭证签发 | Collaboration | `POST /v1/file-grants` 按当前事实签发短时 grant | Files 不回调 Collaboration 做单次下载；Collaboration 不代理文件字节。 |
| 文件保存资格（owner/ready/用途/位图安全）与 `sticker_favorite` 引用生命周期 | Files（owner 事实）+ Collaboration（来源可见/收藏断言） | reserve 的 `use_basis` 断言、收藏关系与版本 | 不把 Files 保存引用当下载许可；不把上传者身份当永久读权限。 |

### 7.2 消息附件流程与引用生命周期

1. **上传（Files owner）**：用户经 Files 上传（`purpose=message`/`sticker`；Files 负责认证、Content-Length、嗅探、解码/位图/帧数/大小限制、对象写入与 ready 状态）；Collaboration 不参与上传、不接收文件字节、不存上传会话。
2. **发送前预检与预生成**：Collaboration 校验请求；对 image/file/sticker 的**新键**先做原键幂等预查；未命中时预生成 `message_id`（Snowflake，未使用作废），确定 `room_id`，并在事务外调用 `POST /internal/v1/files/references/reserve`（见 Files 草案 §3.2/§4.2）：`ref_type='message'`、`ref_id=message_id`、`scope_id=room_id`、`ref_version=1`、`actor_user_id=sender`、items 含 file_id/use/use_basis（use 与 content_type 一致为 image/file/sticker；image/file 的 use_basis=owner，sticker 活跃收藏→favorite 否则 owner）。Files 校验 ready/用途/owner/可信业务断言并创建未确认 `file_references` 预留；**预留即保护对象**，即使确认尚未到也不会被 GC。Files 4xx/5xx/不可用 → 不发消息、零 Collaboration 写入，不自动重试。**禁止在 Collaboration PG 事务内调用 Files。**
3. **本地事务**：锁房间（`rooms FOR UPDATE`）→ 锁内权威幂等（已存在同键则同指纹返回原 ACK/异指纹 409；此前预留不再确认，由对账释放）→ 权限/禁言/好友/房间状态 → 若 `use_basis=favorite` 则复验当前活跃收藏 → 校验 content 规范；写 messages/room_seq/room_events/更新发送者 read，同事务写 `message.created`（Router/协议）与 **`file.reference.confirmed`**（ref_type=message, ref_id=message_id, scope_id=room_id, ref_version=1, file_ids）。提交后才返回 persisted ACK；事务内零外部调用。
4. **确认事件与 Files 消费**：Outbox Worker 把 `file.reference.confirmed` 发布到独立 Files 引用流（§3.6；单独 stream/consumer/DLQ/ACL，不进 Router）。Files consumer 按自然键+version 把预留 `confirmed_at=now()`、设置 `files.bound_at`；确认只更新已有预留，不创建引用。若确认事件丢失/延迟，Files worker 通过下条对账与 Collaboration 内部 verify 修复；若 Files worker 长时间不可用，预留仍保护对象（延迟释放/确认，不会误删/越权）。
5. **读取**：消息历史/同步只含 file_id；客户端（经 Main）向 Collaboration 申请 `POST /v1/file-grants` 短时 grant（message 上下文），再由 Files 验证 Identity/grant 并读取元数据/缩略图/字节（§7.3）。Files 不消费消息正文、不解析 content；Collaboration 不代理字节。
6. **撤回**：现有撤回语义不变；在清空 content 前从旧消息捕获 file_ids；同一事务写既有的 `message.updated`（不含 content）和 **`file.reference.released`**（ref_type=message, ref_id=message_id, ref_version=新 message.version, file_ids）。Files consumer 按版本（>`ref_version` 才删除旧引用）释放 message 引用；被收藏/其他消息引用的文件继续保留；旧 grant 到期前仍可能被使用，之后由读事实拒绝（§7.3）。不改变 room_seq/room_events/version 的既有语义。
7. **群解散**：解散事务不逐消息枚举；同事务写一条 **`file.scope.released`**（scope_type='message', scope_id=room_id），Files worker 按 `(scope_id, file_id)` 分批删除该房间 message 引用；不删除 `sticker_favorite` 引用；群头像（未来）按同房作用域/事件在 Files 后续波次设计，并另行 release。读 grant 在解散后拒绝，新请求的授权即时性不依赖 Files 清理速度。
8. **成员移除/退出/解除好友/拉黑**：不写 Files 释放事件；消息/文件仍属于历史，Files 引用保留；读 grant 按当前成员/join_seq/房间状态/好友政策拒绝或允许（§7.3、U14）。拉黑/解除好友不删除既有单聊历史（含文件）读取权限，也不影响收藏读取；只阻止新消息与相关申请。
9. **对账/失败恢复**：Files worker 周期性（Candidate horizon 由 Files/lead 冻结）选出未确认过期预留，调用 Collaboration **内部** `POST /internal/v1/file-references/verify`（§5.6）核验：消息存在、房间 active、未撤回且 content 仍引用该 file_id → active；收藏活跃且版本匹配 → active；否则不活跃。Collaboration 只返回布尔/当前版本，不返回正文/元数据。Files 对结果用版本守卫确认或释放；Collaboration 不可用/超时则 fail-safe 不释放，等下轮。已确认引用的释放事件丢失只造成容量保留而非越权，Phase 1 以持久 Outbox + durable consumer + DLQ/监控保证，不声称已实现全量 release 对账。
10. **不可用/GC**：Files 不因一次预检失败/解析失败/消费者延迟删除被引用文件；文件失效后消息保留（message 版本/room_seq 不变），客户端显示不可用占位。未来若加消息编辑/删除，必须定义重新引用/释放事件，不能沿用本轮逻辑。

### 7.3 下载/预览授权（关键安全边界）

按 Files 草案 §3.5/§4.3：**Collaboration 签发短时读凭证，Files 本地验证，不在每次下载回调 Collaboration**。Collaboration 不能以 file_id 不可猜、引用表存在、上传者身份或客户端声明替代当前权限事实；Files 不能在验证失败/超时时放行，也不返回对象 URL/key。

- **端点**：候选 `POST /v1/file-grants`（Collaboration 外部，用户 access token 经 Identity 验真）。请求 `{items:[{file_id, context:{kind:"message", message_id} | {kind:"sticker_favorite"} | {kind:"room_avatar", room_id（后置）}}]}`，≤50 项；逐项按**当前 Collaboration DB 事实**判定，仅返回允许项的 grant；拒绝项统一省略/相同错误，避免存在性枚举。不得调用 Files/其他外部服务；该接口是读路径，无写事务。
- **grant 语义**（对齐 Files 草案 §3.5）：`X-Syncwave-File-Grant: v1.<payload>.<HMAC-SHA256>`，请求头传递，不进 URL/日志；claims 至少含 `v/iss=aud=files/sub=user_id/sid=session_id/fid=file_id/purpose/iat/exp`；独立密钥 `SYNCWAVE_FILES_READ_GRANT_SECRET`（不与 sync token/服务 token 复用），**lead 已冻结 TTL 为 30s**。Files 每次文件请求仍向 Identity 验证当前会话并与 `sub/sid` 比对；文件 read grant 仅证明 Collaboration 已按业务事实允许某用户在某用途上下文中读取该 file，Files 不读取 Collaboration DB、不缓存授权。
- **授权粒度**：grant 绑定 `fid/user/session/purpose/TTL`，不绑定具体 `message_id`；Collaboration 只在签发时按请求中的 message_id 验证该消息可见性和 file_id 引用，之后有效期内同一文件的该 purpose 读取可复用 grant（Files 无法区分消息）。这属于已选文件级 grant 模型的边界；如需按消息逐一失效必须另改 grant 载荷与 Files 验证契约（并重新评估 TTL/Range），不能在验收中假称按消息撤销。
- **判定矩阵**（文件名/大小不参与）：

| 上下文 | 允许条件 | 拒绝/撤销与新请求 |
| --- | --- | --- |
| message（`message_id` + `file_id`） | 消息存在；房间 active；请求者是房间当前 active 成员；`message.room_seq > membership.join_seq`；消息非撤回；`content_type` 为文件类且 content 中 file_id 等于请求 file_id。 | 非成员、已移除/退出、曾离开后重入（旧 seq ≤ 新 join_seq）、房间解散、撤回、file_id 不属于该消息 → 拒绝。解除好友/拉黑**不**额外撤销活跃成员的既有单聊历史读取（与 §4.2/§7.4 一致）；新消息仍被门禁拒绝。 |
| sticker_favorite（`file_id`） | `user_sticker_favorites` 有 `(user_id,file_id)` 且 `removed_at IS NULL`；不要求任何房间成员身份。 | 未收藏/已取消收藏 → 拒绝；离开原房间、消息撤回、群解散不撤销收藏；重新收藏后新请求恢复允许。 |
| room_avatar（未来） | 房间 active、用户当前 active 成员、`rooms.avatar_file_id = file_id`（按当前 `profile_version` 判断）。 | 群解散/被移除/旧头像/替代后的旧文件拒绝；本轮不实现、不把 `avatar_file_id` 字段预先加入。 |
| 上传者未绑定预览 | Files 自身对当前用户上传且尚未绑定的文件按 Files 规则预览；不需要读 grant。 | 绑定后（`bound_at` 非空）上传者也不再凭身份豁免，必须取得 Collaboration grant；被移除成员读取已发文件也拒绝（除非另有活跃收藏）。 |

- **撤销边界（必须写进验收）**：Identity 会话撤销由 Files 每次请求验证即时拒绝；消息撤回/成员移除/解散/收藏取消后 **Collaboration 新签发 grant 立即拒绝**；已签发 grant 在 30s TTL 内对**新请求**仍可用，已经开始的字节流无法收回。这是 lead 裁决的边界；"每次文件读取回调 Collaboration"**已被明确否决**，仅在 §10.2 保留为被否决备选，不得实现或宣称即时撤权。
- 读 grant 覆盖文件**元数据、缩略图、原文件字节及 Range/重试**；Files 必须每次请求验证 Identity 会话与 grant，不允许仅 file_id、不允许公开 URL/对象 key、不允许把 grant 放入 WS/`/sync`/消息载荷。客户端经 Electron Main 申请 grant 和读文件，renderer 不持 access token/grant。

其他场景（真实集成测试必须覆盖）：解除好友/拉黑不撤销既有单聊历史（含文件）读取、不撤销已有活跃收藏读取，但阻止新消息/新邀请；离开群/被移除/重入后旧消息文件按 join_seq/成员拒绝；撤回后新 grant 拒绝；解散后消息文件拒绝、收藏仍可读；跨端同用户会话各自签发；群头像（未来）仅当前值。`favorite_version`/墓碑的变化不直接进入 grant payload；grant 只验证活跃收藏和当前事实。

### 7.4 表情收藏的文件保存/引用与可行性

- **与 Files 草案对齐的模型**：Files 以 `ref_type='sticker_favorite'`、`ref_id=user_id`、`ref_version=favorite_version` 保护收藏文件；收藏使用**同一 file_id**，不复制对象/字节/元数据；Files 不拥有收藏关系/列表/同步。Collaboration 负责收藏资格（来源消息当前可见，或 Files 验证用户为文件 owner）、favorite_version、删除墓碑、跨端同步与外部读 grant 签发。**lead 已裁决 M1 纳入上传自有图片成为表情；消息来源按本设计先限可见的 `sticker` 消息**（可以保存收到的表情）。Files 草案也允许安全 image 消息/图片收藏，但本次裁决未扩展到 image 来源；如产品要允许，必须另列决定/变更，不能在实现时偷偷放宽。
- **加入顺序（reserve → 本地提交 → confirm）**：① 读来源消息和当前成员/可见性（或上传 owner 路径）② 分配严格增加的 `favorite_version` ③ 事务外调用 Files reserve：`ref_type='sticker_favorite'`, `ref_id=user_id`, `scope_id=NULL`, `ref_version=favorite_version`, `actor_user_id=user_id`, items=[{file_id, use='favorite', use_basis='source_visible'（来源消息）或 'owner'（自有上传）}] ④ 本地事务按版本条件写收藏行并写 `file.reference.confirmed`（aggregate_type=user, aggregate_id=user_id, aggregate_version=favorite_version, ref_type=sticker_favorite, ref_id=user_id, file_ids=[file_id]）⑤ 提交后 Outbox Worker 发布到独立 Files 流，Files 把该预留确认。若 Files 失败/不可用，不插入收藏；若本地提交失败，留下未确认 Files 预留，由 Files worker 调 Collaboration verify 核验后释放（无收藏行 → 不活跃）。禁止先写收藏再异步让 Files 绑定（Files GC 会删对象）。
- **Favorites version/tombstone**：**lead 已裁决**使用 Collaboration DB sequence 的 `favorite_version` 与 `removed_at`（Files 草案 §0.4/§9.1 同步记录）。`favorite_version` 来自严格递增序列（§3.4），由本地事务条件 `incoming_version > stored_version` 防止旧请求覆盖新状态；新增/删除事件都带版本，Files 用 `ref_version` 比较。删除设置 `removed_at` 并保留行作为版本墓碑，`/sync` 仅返回 `removed_at IS NULL` 的行；重新收藏分配更高版本、清除 `removed_at`，重新 reserve/confirm。旧 confirm/release 事件/旧客户端请求不能复活或删除新状态；并发版本冲突返回稳定 409，客户端须以 `/sync` 重读，不自动重试。墓碑保留/清理策略是实现细节，本轮不自动清理（否则旧事件/旧请求可复活状态）；若不用序列必须提供等价严格单调来源，不能用时间戳冒充。
- **取消收藏与权限**：删除收藏后在本地提交时即从活跃集合移除；之后新签发的读 grant 拒绝（乐观：已签发 ≤TTL 旧 grant 仍可被 Files 验证，边界同 §7.3）；同事务写 `file.reference.released`（ref_type=sticker_favorite, ref_id=user_id, ref_version=新版本, file_ids）。Files 删除 `sticker_favorite` 引用；若文件仍被其他 message/favorite 引用则保留，无引用后过 Files 宽限 GC。删除收藏不影响原消息/其他用户收藏/文件对象。
- **发送收藏的表情**：§4.5 的发送流程在 `use_basis` 以当前活跃收藏决定 favorite（否则 owner），并在本地事务复验收藏；Files reserve 以 `use='sticker'` 建新的 message 引用。收藏者离开原房间后仍可向有发送权限的新房间发送该收藏；接收者按 message read grant 读取。不得以 Files 保存引用本身直接绕过当前房间/发送权限。
- **上传自己的图片成为表情**：**lead 已裁决纳入**（依赖 Files `purpose='sticker'` 能力）。客户端经 Files 上传 `purpose='sticker'`（Files 完整解码/限制）；Collaboration 走 owner 路径 reserve（use='favorite', use_basis='owner'）并写收藏版本/confirm。不经过消息；文件未发送也未收藏前按 Files 未绑定宽限处理。若 Files 暂不支持该 purpose，则先不交付该入口（不是 schema 前置）。
- **删除/去重/最近**：不复制收藏/文件；不建命名目录、多 pack、共享、商店、导入或最近使用服务端表；最近使用仅客户端本地（按账号隔离）。收藏文件原消息被撤回/离开房间/群解散后仍可读取（活跃收藏 grant/`sticker_favorite` 引用）；文件不可用时仅显示占位，不篡改消息/收藏版本。
- **可行性结论**：收藏关系/同步归 Collaboration **可行且无致命问题**；Files 草案明确承担 `sticker_favorite` 引用与读 grant 验证，两者拼合可以满足"离开房间/撤回后仍可读、取消收藏后不再授权、不复制文件元数据"。lead 已裁决 (a) 收藏归属/版本墓碑方案、(b) reserve/confirm/release 与独立事件流、(c) 读 grant 30s TTL；剩余 OpenSpec 细节是严格递增版本来源（建议序列）与是否未来允许 image 消息收藏（当前 M1 不纳入）。如果 Files 不提供 `sticker_favorite` 或读 grant，则"收藏跨端持久可读"无法成立，必须修改 Files 能力/改派归属。
- 不复制文件字节到 Collaboration；不新建平行图片存储/对象桶；不在 Outbox/Redis/消息里发文件元数据/URL；Outbox 只带 id/type/version/最小 file_ids。

### 7.5 跨服务认证、配置与故障

- **配置/凭据（候选，键名由 lead/platform 冻结）**：Collaboration 侧需要 (a) Files internal URL + Files 颁给 Collaboration 的 reserve caller token；(b) 与 Files 共享的读 grant HMAC 密钥（独立，不复用 sync token/服务 token）；(c) 验证 Files worker 调内部 verify 接口所需的 caller token；(d) 若 Outbox Worker 需校验新 Files stream，对应 stream 名/凭据。不得使用用户 access token 调内部路径；不得把 token/grant 给 renderer；Electron Main/Preload 对 Files 路由做窄校验、大小/取消控制。全部为 Wave 3/4 依赖，Wave 1/2 不新增。
- **平台 provisioning**：Files 引用事件独立 stream（候选 `SYNCWAVE_FILES_REF_EVENTS`/`events.files.file_reference.>`）、Files durable consumer、Files DLQ、`outbox` 用户新 publish 权限、Files 用户 NATS 权限、setup 入口，必须由 platform/lead 纳入，不在 Collaboration 服务内隐式创建。Files 服务/数据库/角色/MinIO、Identity Files caller token、Files 读 grant 验签与 Identity 会话验证由 Files/平台实现；当前 Files 仅是边界占位，本文不假设已有。
- **失败语义**：Files reserve 在事务外失败/超时 → 发送/收藏返回稳定错误，零 Collaboration 业务写入；Files reserve 成功但本地事务回滚/权限失败 → 无确认事件，预留保留至 Files worker 对账 verify 后释放；确认/释放事件由持久 Outbox/JetStream 重试，乱序/重复由自然键+版本守卫；确认/释放事件丢失只造成受保护对象保留或需对账的未确认预留（不造成越权），必须由指标/日志/DLQ 可见。Files 读取对 Identity/grant 验证失败、过期、缺 grant、无会话均 fail-closed（不读 MinIO、不返回字节；过期 401/不存在 404/依赖 503 按 Files 契约），不回调、不缓存长期授权。跨系统不承诺 exactly-once。
- **读取撤权（lead 已裁决）**：grant TTL 固定 30s；不限制 Range/重试在有效期内复用同一 grant（Files 需支持），旧 grant 在 TTL 内继续被接受，已开始字节流不可中断。新 grant 在消息撤回/成员移除/解散/收藏取消后立即拒绝。"每次文件读取回调 Collaboration"是**被否决备选**，仅记录于 §10.2，不作为待决策项；验收不得要求即时撤权。
- **安全/内容边界**：上传大小/类型/像素/帧/解码/缩略图/安全头由 Files 负责；Collaboration 不信任客户端 MIME/尺寸/URL；消息/收藏/房间/Outbox 不复制文件元数据；无对象 URL、无预签名直传、bucket 私有；空文件/SVG/HTML/伪装 MIME 等由 Files 拒绝；无新文件字节通道进入 Collaboration。
- **配额/限流/病毒扫描**：本轮不做病毒扫描/全局限流/配额；Files 必设上传格式/大小/像素/帧上限，超出必须拒绝。无上限/无配额作为风险记录，加入需独立设计与运维。
- **所有权边界**：跨服务没有 FK、没有跨库 JOIN、没有共享可写表；只能在事务外用带认证 API/Outbox/读 grant 合作。Collaboration 不调用 MinIO；Files 不调用 Collaboration 做下载授权；Files worker 只在 GC 对账时调用 Collaboration 内部 verify。
- **Files 服务上线前**：不得切换新消息类型/启用收藏接口；新迁移/功能不得建假 Files 表或假文件 ID。Group avatar 仍后置（独立变更加 `avatar_file_id` 与读 grant 上下文）。

---

## 8. 查询、索引、EXPLAIN 与性能验收

以下全部为**待执行计划**；本设计没有执行任何 EXPLAIN/P99/并发测量，也没有声称已通过。证据最终按 `docs/engineering/evidence/wechat-im-parity/<wave>/<attempt>/` 保存（原始 JSON/JSONL、脚本、环境、revision、退出码、seed hash、失败分母、清理/重建记录）。

### 8.1 新/受影响的运行时 SQL 清单（候选）

| ID | 触发/入口 | SQL 形态（可展开分支） | 预期索引/计划要点 |
| --- | --- | --- | --- |
| C1 | 用户对锁 | `SELECT pg_advisory_xact_lock(hashtextextended($1,0))` | 无表；只锁对。 |
| C2 | 发送/接受/拒绝/取消申请、备注、拉黑、解除 | 按 request PK 读状态；按 `status='pending' AND LEAST(...)=... AND GREATEST(...)=...` 查 pending；按 PK 查 friendship；条件更新/插入/删除 | `friend_requests_pkey`、`friend_requests_pending_pair`（表达式谓词必须一致，否则 Seq Scan 风险）、`friendships_pkey`、`contact_remarks_pkey`、`user_blocks_pkey`。 |
| C3 | 申请列表/黑名单/联系人 sync 页 | §6.1 的两方向 UNION ALL 各取局部 limit+1；pending incoming/outgoing UNION ALL；blocks PK 范围 | 每个分支走对应索引并受局部 LIMIT；外层小排序；不得全表扫/无界排序。 |
| C4 | 单聊发送好友门禁 | 房间锁后查 `room_pairs` 后 canonical friendship 存在性（或单次 join 点查） | `room_pairs_pkey` + `friendships_pkey`；热路径 2 次点查；保持原 ACK 查询优先。 |
| C5 | 新建 direct 好友门禁 | 查 `room_pairs` 无后，按 canonical pair 查 friendship | `room_pairs_pair_unique`、`friendships_pkey`；失败零写。 |
| C6 | 群创建初始成员好友校验 | 以数组批量 canonical pair 查 friendships，计数=成员数；禁止逐成员循环 | `friendships_pkey` 点查/批量；成员 ≤499；Identity 批量 ≤100 在事务外。 |
| C7 | 群邀请好友校验 | 单对 `friendships_pkey` 点查 | 不取联系人锁；按读到的提交状态线性化。 |
| C8 | 群创建/邀请/解散的控制/计数器写入 | 每用户 `user_sync_counters` upsert + `user_control_events` insert；group create/disband 可 set-based/批量；需保持升序锁顺序 | 主键/索引；500 成员解散/建房事务锁等待、时长、WAL、连接池测量；必要时批量化/拆分，不改变每用户控制语义。 |
| G1 | 房间锁/房间摘要/详情 | `rooms FOR UPDATE` 增加 status/mute_all/profile_version 读取；`ROOM_SUMMARY_SELECT` 增加列；`GET /rooms` 仍按 `(last_activity_at,id)`；`/sync` 目录按 id keyset | `rooms_pkey`、`rooms_activity_idx`、`room_members_active_user_idx`、lateral `messages_room_seq_unique`；重用户/冷用户/高成员分布复核，现有 Seq Scan/Sort 风险必须记录/批准。 |
| G2 | 成员列表/快照 | `room_members` active pair、成员请求/快照读；成员列表附响应 acl_version 同快照读 | `room_members_active_pair`/`room_members_active_user_idx`；快照 ≤500；不得 N+1。 |
| G3 | 角色/禁言/转让/全员禁言/资料/解散 | room 锁 + 成员条件 UPDATE + 房间 UPDATE；转让顺序更新两行；owner partial unique index；解散另写 `file.scope.released` Outbox | `rooms_pkey`、`room_members_active_pair`/`room_members_pkey`、`room_members_active_owner` 维护成本；≤500 active；disband 每条 Outbox 插入量/大小测量。 |
| P1 | 置顶 | §4.4 单条 `UPDATE room_members ... WHERE active` | `room_members_active_pair`/PK 点更新；不取 room 锁。 |
| M1 | 发送文本/direct/group/file 消息 | 原键预检查/锁内幂等唯一键；room lock/UPDATE last_seq/acl；INSERT message/room_event/outbox；发送者 read update；文件消息预生成 message_id（Files reserve 是事务外外部调用不计 SQL）+ 同事务 `file.reference.confirmed` | 既有 `messages_sender_client_unique`、`messages_room_seq_unique`、主键；新内容类型不改变查询计划；direct 加 C4；group 加 mute_all/role 判定；文件消息多一条 Outbox 插入；热点 JSON P99 ≤50ms、SQL 点查/索引 ≤5ms。 |
| M2 | 历史/after_change/撤回/已读/消息文件引用释放 | 既有索引（`messages_room_seq_unique`、`room_events_pkey`、`messages_pkey`）；撤回同事务额外一条 `file.reference.released`；撤回前读取旧 content 捕获 file_ids | 回归不变；不得因消息内容类型/文件事件改变扫描/排序；撤回行/日志/两个 Outbox 事务保持；idempotent recalled 不重复写事件。 |
| S1 | `/v1/sync` 新段 | §6.1 SQL + 既有 control/rooms | 每段索引 LIMIT；单读快照；总响应 P99；页大小；旧索引扫描/排序回归。 |
| F1 | 收藏新增/删除/版本 | 事务外 `nextval('user_sticker_favorite_version_seq')` 分配版本；`INSERT ... ON CONFLICT` 或 `UPDATE ... WHERE removed_at IS NULL AND favorite_version < $v`；墓碑；同事务 file confirmed/released | `user_sticker_favorites_pkey`、版本序列；不建 file 反向索引；并发版本/锁定等待/事务时长测量；Files reserve 是外部调用耗时单列。 |
| F2 | 外部读 grant 签发（message/sticker_favorite） | 每项查 messages PK/rooms PK/room_members active_pair/content 解析，或 favorites PK/removed_at；只读事实；HMAC 本地签名；不查 Files | 每请求最多 50 项；P99 <100ms（命中同一房间可批处理但不引入 N+1）；匿名/无权统一省略；无 DB 写、无外部调用。 |
| F3 | Files worker 内部引用 verify | 最多 50 项引用：message PK + 房间 active + content file_id + 未撤回；favorite PK + active/版本；不查 Files；只返回布尔/版本 | 仅 Files worker 凭证可调；文件 worker 对账路径；不为每项单独打 N+1（批量 bounded 读取）。 |
| O1 | Outbox Worker 新 Files 事件 | 既有 claim/publish SQL 扩展到新事件 subject 映射与独立 Files stream；消息文件确认/撤回/解散/收藏事件 | 仍按既有 pending 索引/lease；新 stream 投递成功才算 published；`file.*` 不进入 Router；stream/ACL 缺失时启动/健康检查 fail-closed。 |

未在新功能中新增索引：`rooms.status/profile_version/mute_all`、`room_members.role/muted_until`、`rooms.avatar_file_id`、`messages.content_type`、`user_blocks.blocked_id`、收藏反向索引均无真实查询先例，不预建。现有 `room_members_room_idx`、`room_events_message_idx`、`outbox_aggregate_idx`、`user_control_events_room_idx` 等清理不在本设计顺手删除（research/07 §3.3；需单独证据/批准）。

### 8.2 重点计划风险

- **`list_rooms`/`/sync` 房间目录**：调研已发现当前小库计划为 `Seq Scan rooms + Hash Join + Sort`，没有覆盖"用户成员过滤 + rooms 排序"的一体化跨表索引（research/07 §3.6）。本设计新增 active 过滤/字段/页段后仍存在该风险；必须用代表性种子（重用户/冷用户、2 万房间）重跑 EXPLAIN/ANALYZE。不得因为新功能就顺带添加无证据索引；若大表 Seq Scan 不满足门禁，按项目规则先尝试查询改写/种子复验，或由 lead 批准具体索引/例外，并记录原因。不复制 `last_activity_at` 到成员表、不建跨表索引伪方案。
- **联系人两方向 union/排序**：表达式唯一索引和双方向索引必须被 EXPLAIN 证明命中；确保查询谓词与索引表达式/部分谓词完全一致；热用户/冷用户/空结果/深页分别验证；大用户不得用无界 OFFSET。
- **群创建/解散 500 成员写放大**：两个大事务按 user_id 升序更新 counter/control；并发解散/建房共享用户时锁等待与死锁风险必须实测；必要时 set-based SQL，禁止为了性能删除每成员控制事件（同步删除需要）或加入未验证的 Outbox 逐成员事件。测量 P50/P95/P99、锁等待、连接池、WAL、失败/回滚。
- **sync 响应大小/轮次延迟**：Realtime BFF 2 MiB 读取上限（`services/realtime/src/internal.rs:8,224-239`）与 Electron Main 2 MiB cap（`chat-policy.mjs:5`）需用大房间摘要+所有页段满页+最长附言/备注的真实数据测试；不得截断/吞掉多余段。全局轮次在超大联系人/收藏列表时延迟房间目录下一轮（§6.1）；作为已知取舍测量，必要时另案设计。
- **联系人资料获取与排序（U11 风险）**：sync 联系人页段只含 user_id/remark，不复制资料；Web 用既有公开单用户接口（`GET /v1/users/{id}`）做有界并发请求与 TanStack Query 缓存，首屏/滚动可能出现 N+1 请求，且服务端没有按显示名排序。客户端的并发上限、缓存、loading/error 与排序规则必须在 Wave 1 UI 设计中冻结，并在真实 1/5/10 并发/1000 样本与冷热缓存下测量；若测量失败再立项 Identity owner 的 public 批量接口。不得为规避测量而复制资料进 Collaboration。
- **新增 Files 集成风险**：读 grant 的签名端点/密钥/TTL 30s 与 Files worker verify、独立 Files 事件流 stream/consumer/DLQ/ACL、Outbox Worker 新 event_type 映射均为 Wave 3/4 的新依赖；必须真实 provision 并测负向权限、consumer 停机/积压/重放、30s 撤权边界和 Files MinIO 不可用；没有这些证据前不得宣称新文件/收藏功能可用，Wave 1 不受影响。
- **新消息类型/文件引用**：图片/文件消息仍走消息写入事务，不得因为 prepare/reserve 在事务外而把 Files 调用放进 PG 事务；文件预检/reserve 失败或超时不得写消息；文件消息写两个 Outbox 行（既有 message.created + Files confirm）且与业务数据同事务；热点发送 P99 需覆盖预生成 ID、direct friend gate/group mute_all 判定、原键 ACK 分支、同键并发/未确认预留和 Files 预留耗时（外部调用单列）。撤回的 message.updated + file release、解散的 scope release 也须计入事务/Outbox 写放大测量。读 grant 签发是新的外部 JSON 读取接口，需单独测 1/5/10 档、多文件项被拒/混合/重复等情况，确认未引入 N+1。
- **P99/seed 验收**：以 research/07 §5 的代表性种子为最低规模，并补充本设计的表数据（至少：5 万用户、2 万房间、100 万消息、30 万 active 成员、25 万 canonical 好友关系、100 万 outbox published/10k pending 等；新增约 10 万 friend_requests（含 pending/终态与重申请）、10 万 contact_remarks、5 万 user_blocks、≥5 万 pinned active 行、≥5 万收藏分布到冷/热用户，其中含墓碑/版本与 5k 文件样本；含 500 成员群、重用户/冷用户、跨房间文件/收藏样本、带文件消息/撤回/解散房间的引用分布；Files 10 万文件及按 Files 设计的相关引用由 Files owner 准备）。所有表/索引/统计信息、VACUUM/ANALYZE、清理/重建必须记录；新表 seed 的分布要覆盖空/极值/泄漏边界；文件引用事件流消费/对账的耗时与队列深度也纳入恢复观察。
- **验证方法**：每条新/改 SQL 在代表性数据、真实参数和真实事务边界下保存 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；写语句只在隔离 perf 库执行（完整真实事务或 BEGIN…ROLLBACK 的 DML），读可 read-only 会话；记录 Plan/Execution Time、扫描方式、索引、loops、buffer、排序方法/落盘、Heap Fetches、Rows Removed。禁止用简化查询/小样本/只读估算通过；禁止在共享 dev 数据上灌百万级种子。动态覆盖率用 `log_statement`/`pg_stat_statements` 对账静态清单，未登记 SQL 视为失败。证据绑定 revision/seed hash。
- **性能门槛**：JSON 接口 P99 <100ms；热点接口（发送/ACK、联系人/群资料/成员/会话/置顶、读 grant 签发等）≤50ms；DB 点查/唯一键/索引范围 P99 ≤5ms；多表列表/同步页 ≤10ms。所有新增/受影响 HTTP/WS/内部接口按 1/5/10 并发工作者、每档每接口 ≥1000 个**有效样本**（预热后统计，逐场景/分支单独报告，失败计入分母）；保留原始 JSONL 与计算脚本。文件字节传输不套 JSON 门槛，由 Files 单独测首字节/吞吐/取消/失败；元数据/授权 JSON（含 `/v1/file-grants`）仍按上述门槛；Files reserve 的 HTTP 耗时由 Files/联调单独测量并计入端到端，不把它藏进 JSON P99。数据库/接口不达标先优化 SQL/索引/事务/模型并复验，不降低断言。
- **查询清单交付**：实现前/后每个 query_id 关联服务、源文件、参数/分支、SQL/hash、索引、seed 场景、计划和证据路径；`/sync`、Outbox Worker、成员快照、权限检查、Files 引用核验/读 grant 签发、健康探针/测试 fixture 分开列出。本设计给出功能级清单，不作为已完成清单。

---

## 9. 测试、验收、迁移与实现顺序

### 9.1 真实依赖与测试矩阵（全部待执行；不得 mock 获取通过）

- **真实 PostgreSQL**：空库→最新、已有 P1 库升级、重复迁移无副作用；约束负向（自关系、重复 pending 无序对、状态/时间形状、备注/附言/公告长度、role CHECK、owner 部分唯一、direct group 字段约束、FK 数 0、UUID 0、runtime DDL 拒绝）；数据回填/行数/消息序号/已读不变；并发用真实多连接/多 HTTP 请求（两个以上），不用内存锁替身。
- **真实 Identity**：注册/登录/会话/用户存在性检查真实链路；Identity 不可用时申请/拉黑/建房/邀请返回 503 且零写入；公开资料读取不复制进 Collaboration；生产测试账号通过真实注册/登录取得。
- **真实 Redis/NATS/JetStream**：Outbox Worker、Router、成员快照/ACL fail-closed、消费重放/重复/故障/重启；群增删成员/解散/角色变化后 Router 是否按失败关闭停止投递；Redis（Realtime 租约）故障/恢复回归；消息事件/路由协议 v3 与旧 v2 拒绝（Ws/Gateway/Router 集成）。Wave 3/4 另需真实 Files 引用 stream/durable consumer/DLQ/ACL：确认/释放乱序/重复/重放、consumer 停机超保留期/对账、无确认预留、禁止 Files 事件误入 Router、`outbox`/Files NATS 权限负向测试；Outbox Worker 对未知/新事件类型的失败语义与现有 4 类事件隔离。
- **真实 Files/MinIO（Wave 3/4）**：上传/下载/元数据/缩略图服务端代理字节流（1KiB/1MiB/10MiB 等 Files 门槛由 Files 冻结）；文件消息预生成 message_id→Files reserve→本地提交→confirm；撤回/解散/收藏 release；未确认预留给 Files worker verify 对账；读 grant 签发 + Files 验签/Identity 会话验证（含 TTL/过期/用户/会话/文件不匹配/会话撤销/授权拒绝/Range/取消）；删除/移除/离开/重入/解散/收回/取消好友/收藏的 grant 与允许矩阵；收藏保存/取消/跨端/撤回保留/离开可读/版本与墓碑并发；真实 MinIO 不 mock S3 客户端；CSP/安全头/无 URL 泄露。Files 自身测试由其 owner 执行，本清单是跨服务集成面。
- **真实 Electron/Web**：按环境注记从真实打包 Electron、普通 ACL 临时路径运行，保持 Chromium sandbox（不加 `--no-sandbox`）；双账号/双设备或双会话：联系人/申请/拉黑/备注、好友门禁、群创建/管理/角色/禁言/转让/退出/解散、置顶、撤回、图片/文件/表情、收藏、同步/重连/账号切换/StrictMode；安全测试（renderer 无 token、CSP、路由白名单、非法路径/query/body 拒绝、401 单飞刷新、受控 Files 下载/取消）。
- **故障/恢复**：Identity 不可用；Collaboration 重启/提交后响应丢失；PG 连接/锁超时；NATS/JetStream/Outbox Worker/Router 故障与恢复；Redis 故障；Files/MinIO 故障（Wave 3/4）；旧 token/reset、慢客户端、非法/截断页面、重复/乱序事件；所有失败结果如实在报告中记录，不能用其他通过项抵消。
- **独立验收**：实现完成后由未参与实现的新独立 Agent 按验收标准复核；`passed/failed/blocked`；证据绑定最终 revision/工作树、环境、命令退出码、原始样本；不自动授权提交/推送/归档/生产。

### 9.2 功能验收清单（对应 §4 规则）

- 联系人：申请新建/重复/反向/已好友/不存在/自己/附言长度/block 拒绝；接受/拒绝/取消授权与终态幂等；接受与取消/拒绝并发、反向请求与 block/接受并发；旧 ID 不影响新尝试；备注隔离与清空；解除好友对称删除关系/双方备注、历史/群不受影响；拉黑原子解除/清备注/终结 pending、重复/解除幂等、解除不恢复、被拉黑方隐私、拉黑后申请/新单聊失败、群聊/历史不受影响；block 与接受/邀请/单聊并发；所有失败零副作用。
- 门禁：direct 新房间非好友拒绝；已有 direct 打开不因非好友失败；单聊新键好友/拉黑/禁言/移除均已拒绝且无 seq/消息/事件/Outbox/已读；原键重试在好友解除/拉黑/移除/禁言/解散/文件失效后仍返回原 ACK；不同指纹 409；群消息不受好友约束；群创建/邀请非好友拒绝；旧群既有非好友成员保留；UI 错误映射真实。
- 群：创建初始成员/好友/上限/空成员/非法名；邀请任何 active 成员与好友/非成员/非好友/已成员/上限/新加入历史地板/重入新 epoch；角色矩阵三角色逐操作；admin 不能管理 admin/owner；owner 不可被移除/禁言/退出；个人禁言解禁/角色/全员禁言对发送的影响及原 ACK；转让顺序/清目标禁言/唯一 owner/并发 target 移除或退出/解散；移除/退出/重入/旧 epoch；解散原子关闭/控制事件/单条 member.changed/失败回滚/终态不可加入；群资料版本/no-op/不产生消息/不推进序列/活动时间；direct 群操作拒绝；无全局管理员绕过；Router 成员快照/ACL version/解散空快照/角色 admin 不破坏 Router。
- 同步/版本：v2 token reset（sync 与 room）；v3/v4 页段独立进度/完成/新轮次/中途失败保留旧集合/完整枚举替换/跨设备；联系人变化不写控制/Outbox/不推进消息/已读；群资料/角色/禁言/置顶通过下一轮 sync + 详情/成员列表收敛；页面/响应形状版本校验；旧协议 v2 WS 拒绝；pending 跨刷新 contentType；账号切换/连接清理/重连不丢/不重复。
- 置顶：任意 active 成员 direct/group；非成员/已移除/重入/房间不存在拒绝；目标态幂等/no-op 版本不增；值变化版本单调；跨设备/乱序 HTTP+sync 不覆盖新值；不写 acl/last_seq/last_activity/room_events/outbox/控制；不影响已读/未读/发送；重入重置；无免打扰字段。
- 消息/文件（Wave 3 起）：新类型白名单/规范 JSON/元数据/URL/未知字段/大小；**每条消息恰好一个 file_id，多文件数组必须拒绝**；text/plain 全量回归；同键指纹/文件重试/不同内容冲突；原 ACK 优先且同键预检查不调用 Files；预生成 message_id 与并发同键/未确认预留；Files reserve 失败/超时零业务写入；reserve→确认→绑定与 remove/GC/confirm 延迟；撤回/解散释放 event 与 message.updated/member.changed 同事务完整性；Files 拒绝重复/乱序/旧版本事件；历史/after_change/sync/last_message 新类型；撤回清 content 保留 type/version/行/日志/Outbox，无管理员代撤；读 grant 与 Files 授权矩阵（active/join_seq/重入/移除/撤回/解散/拉黑/解除好友/跨端/移除后收藏）；WS 协议 v3 与 v2 拒绝；pending/待发重试内容一致；无文件元数据副本；`file.reference.*`/`file.scope.released` 不进入 WS/`/sync`/Router。
- 收藏（Wave 4）：来源 sticker 可见性/撤回/删除/非成员拒绝（允许来源范围另冻结）；自上传/所有权；Files reserve/confirm/release 与未确认预留；favorite_version 严格递增、版本冲突、墓碑不进入同步、重加/并发加删/跨设备；Files `ref_id=user_id` 版本守卫/重复事件；读 grant 只依据活跃收藏、删除后新 grant 立即拒绝、旧 grant TTL；跨端页段完整替换/删除传播；离开房间/撤回/群解散仍可读；取消收藏发送权失效；Files 回收失败不越权；收藏文件可再发 sticker；最近使用本地不同步；无 pack/custom emoji/商店/分享；真实 MinIO/Files 集成。
- 性能/安全：按 §8 的 seed/EXPLAIN/并发/原始样本；所有新增/修改路由的白名单（Electron Main）、CSP/沙箱/对比度/键盘/焦点（UI 切片）；日志无 token/PII；runtime 权限与孤儿检查；静态/构建/lint/clippy/test/build；命令退出码和失败证据。

### 9.3 现有测试/夹具影响（实现时按新规则更新，不删安全断言）

- `services/collaboration/tests/room_message_integration.rs` 现在直接以任意用户建房/加群/邀请并断言 owner-only（`:203-244,301,304-314`）；新规则要求先通过真实好友流程建立 friendship，再验证好友门禁、成员邀请权限和角色矩阵。已有单聊历史/消息/已读/撤回/并发用例保留并更新前置条件；不能用直接 SQL 跳过好友规则来制造"通过"（fixture 只可准备合法前置事实）。
- `tests/schema_contract.rs` 表清单需纳入新表、新列/约束/部分唯一索引、无 FK/UUID、runtime 权限；`migration_contract.rs`/Identity 相关迁移契约按新增迁移更新 `_sqlx_migrations` 计数；no-FK 变更的清理顺序/孤儿测试不回归。
- `tests/fixture/collaboration_budget.mjs`、S5/S6 真实 E2E/预算脚本依赖旧 API/旧 token/旧好友门禁；需按本设计与 lead 新验收预算升级；旧 20 样本脚本不能作为新门禁证据。
- Web `protocol.test.mjs`/`pending.test.mjs`/`rooms.test.mjs`/`sync.test.mjs`/`chat-validation`/Electron policy 测试需覆盖协议 v3、新增 sync 段、RoomSummary 字段/合并守卫、`pending.contentType`、禁用 DND/未实现类型的 fail-safe 等；既有 CSP/沙箱/401/重连/长历史/虚拟列表回归全部保留。
- 不允许通过放宽 DB 约束/删除失败断言/把失败页当空/关闭好友门禁让旧测试变绿；更新必须与 OpenSpec/规格同窗口冻结。

### 9.4 迁移/启动/权限检查

- 迁移：显式 migrator 角色执行；runtime 角色无 DDL 权限；新表/列的 GRANT 在迁移内；不自动迁移；fresh、升级、重复执行、错误 preflight 均留真实 PG 证据；索引/约束/行数/消息序列/权限快照前后对比；无新外键/触发器。
- 启动：Wave 1/2 无新增服务依赖/端口/容器；沿用现有 PG/Identity/Realtime 配置和 sync token secret（版本变化不新增秘密）。Wave 3/4 启用 Files 前，新增 Files 内部 base URL/service 凭证等配置须由 lead/platform 冻结；缺配置时新消息类型/收藏 fail-closed（依赖不可用），不启动假服务。健康探针不报告未启用能力为可用。
- 权限：runtime 只能 DML 自己的库/表；migrator 单独；Files 服务独立 DB/角色/迁移；Realtime 无业务库；无跨服务 DB 访问/跨库 JOIN；日志/配置不泄露服务 token；Electron renderer 不持 token、不开放任意 URL IPC。
- 无新 Cargo/npm 依赖（Wave 1/2）；Files 的新依赖由 Files owner；不改变 UI 框架/TanStack Query/Zustand 边界。

### 9.5 实现顺序与依赖（与 Wave 计划对齐）

1. **前置（已实现并自测，独立最终验收待统一复核）**：`im-no-foreign-keys`（Identity/Collaboration 0002 清理 FK）已完成并真实回归；新功能迁移编号据其冻结（`0003` 起）。
2. **Wave 1 服务端**：`0003_contacts_and_blocks` → 联系人/黑名单 API/锁/同步 token v3/门禁、direct 回填；`0004_group_management` → 群字段/权限/生命周期/事件最小化/成员列表 acl_version。建议单一 owner 合并处理，不把共享房间/消息事务并行拆开；先跑 P1/S6 回归再扩展。
3. **Wave 1 跨切面**：Realtime（BFF `/sync` 透传新段、版本 reset；无需业务规则）、Web/Electron（sync 解析/完整枚举 reducer、RoomSummary 合并守卫、Main 路由白名单、联系人/群 UI），以及真实 PG/Identity/NATS/Redis/Electron 测试与预算。
4. **Wave 2**：`0005_conversation_pin`、pin API/同步/客户端排序/防 DND 回归；重跑 sync/list_rooms 风险查询。
5. **Wave 3**：Files 新服务/MinIO/上传下载/读 grant/引用/消费者与独立事件流 provisioning 先行真实可用；随后 Collaboration 修改发送路径（预生成 message_id、Files reserve、本地事务写消息+confirm、撤回 release、解散 scope release）、消息内容类型与协议 v3、读 grant 签发端点、待发 contentType、真实文件 UI；消息无 DDL；旧文本/撤回/同步全量回归；Router 不消费 Files 事件。
6. **Wave 4**：`0006_sticker_favorites`（favorite_version/removed_at/序列、outbox aggregate_type 加 user、runtime 授权）、收藏 API/Files reserve/confirm/release、读 grant 的 sticker_favorite 上下文、sync v4 页段、表情选择/收藏/本地上传/最近使用 UI；Files 集成确认（不得用假保存接口）；真实 MinIO/Electron 集成、安全/性能与最终回归。
7. 每个切片：OpenSpec proposal/design/specs/tasks/验收计划 → 冻结 → 实现 → 自测 → 独立验收；最终整体仍由未参与实现的新独立 Agent 复核并交用户审核。本文不授权提交/推送/归档/生产部署。

### 9.6 证据落点与完成态

- 计划目录：`docs/engineering/evidence/wechat-im-parity/<wave>/<attempt>/`（用户计划 §9；实现时由相应 owner/验证 owner 建）。应包含：`environment.md`（revision/工作树指纹、OS/硬件、PG/Redis/NATS/MinIO 版本、配置/连接池、seed hash、VACUUM/ANALYZE、观察窗口）、`schema/`（迁移命令/退出码、约束/索引/grants 前后快照、孤儿/权限检查）、`sql/`（query manifest、EXPLAIN JSON、静态/动态对账）、`perf/`（原始 JSONL、计算脚本、逐接口×并发档汇总、资源/锁/连接/恢复）、`REPORT.md`（结论/passed/failed/blocked、失败分母、限制、失效条件）。本次设计不创建这些文件，也不声称存在这些证据。
- 证据必须绑定真实执行时的 revision/环境；环境/实现变化后旧证据失效。独立验收不因本文设计详尽而视为通过。

---

## 10. 未决项与备选方案

### 10.1 裁决状态与剩余未决项（截至 2026-12-16 lead 裁决）

| # | 议题 | 状态与结论/影响 |
| --- | --- | --- |
| U1 | 被拉黑方是否能得到显式 `blocked` 错误，申请失败是否只返回通用错误 | **已裁决**：采用通用错误（`friend_request_unavailable`），被拉黑方不暴露；黑名单只对 owner 可见。 |
| U2 | 是否保留 G2 的反向 pending 自动接受 | **已裁决保留**；OpenSpec 仍须明确标注这是产品策略，只有 Stoat 直接先例，不是三家共识。 |
| U3 | 是否保留独立 HTTP GET 联系人/申请/黑名单/收藏分页列表 | **已裁决不新增**；权威集合只走 `/sync` 完整枚举，写只走 HTTP；如未来要 GET 需另设计版本，不属于本轮。 |
| U4 | sync token v3 是否与 room token 共享版本（导致旧 after_change 全部 reset），收藏是否升 v4 | **已裁决**：共享 codec v3，接受 sync/room 全量 reset；收藏升 v4。 |
| U5 | 新消息内容类型集合、每条消息文件数、image/file 位图类别校验 | **已裁决**：接受 `text/plain` + `image`/`file`/`sticker`，每条恰好一个 `file_id`，规范紧凑 JSON；image/file 由 Files reserve 校验 ready/purpose='message'/上传 owner，sticker 允许 owner 或当前 Collaboration 活跃收藏（Collaboration 验证并断言，Files 要求安全位图）；无多文件/元数据/URL。剩余实现注意：Files reserve 不单独验证 image 与 file 的位图类别强校验，客户端必须以 Files 安全元数据/类型为准，不能依赖可伪造的 content_type 做安全判断；若需严格 kind 校验要 Files 补能力。 |
| U6 | Files 引用事件通道 | **已裁决**：独立 Files 引用 stream/consumer，不进 Router；新事件 `file.reference.confirmed`/`file.reference.released`/`file.scope.released`，reserve→提交→confirm/release；Outbox schema_version 暂保持 2，扩展 event_type 映射；aggregate_type 新增 `user`；Worker 映射/平台 provisioning/ACL 由 platform/Files 设计；不消费 message.created/updated 解析正文。 |
| U7 | 群 `room.member.changed` 是否保留逐成员或角色/禁言事件 | **已裁决**：最小事件集合，只有成员集合变化写一条 room-level `member.changed` + 需要的 per-user control；角色/禁言/转让/全员禁言/资料不写 Outbox；解散一条 room-level + per-user control；Router disbanded 快照为空须测试。 |
| U8 | 是否接受 `preferences_version`/profile/ACL 等版本字段及 no-op 不递增规则 | **未裁决，仍待 lead**：本次 2026-12-16 裁决清单未覆盖。本文按建议保留 `preferences_version`、profile/acl 版本及 no-op 不递增（§3.3、§4.3、§4.4）；若 lead 否决 preferences_version，须提供等价客户端串行化/丢弃迟到快照证明，不能用"通常刷新"代替，并在 OpenSpec 冻结前明确 no-op 行为。 |
| U9 | 解散后的错误码 `room_disbanded` 是否暴露 | **已裁决不新增**：旧成员按 `not_room_member`/`room_not_found`，由控制事件/owner 响应/sync 表达解散。 |
| U10 | 收藏跨端/文件引用跨服务契约 | **已裁决**：收藏归 Collaboration；Files reserve `ref_type='sticker_favorite'`/`ref_id=user_id`/`ref_version=favorite_version`、读 grant 30s、同 file_id 不复制、reserve/confirm/release；不再使用同步保存授权/读取回调。剩余 OpenSpec 实现细节见 U17/U18（U18 TTL 已定）。 |
| U11 | 联系人资料显示与批量公开资料 | **已裁决**：不新增 Identity public 批量接口；客户端用既有公开单用户资料接口做缓存/有界并发获取，并记录 N+1/延迟/无服务端显示名排序风险；真实测量失败再立项。数据不复制进 Collaboration。 |
| U12 | 全局 sync 轮次延迟与 2 MiB 响应上限 | **已裁决**：先按全局轮次并真实测量 2 MiB 上限；如不达标另立分节独立轮次/页预算设计；不截断、不静默丢段。 |
| U13 | 成员列表顶层 `acl_version` 与跨页重取 | **已裁决接受**。 |
| U14 | 文件读取策略（离开/移除/重入/撤回/解散/拉黑/解除好友/收藏） | **已裁决**：文件读取按消息可见性、收藏独立；成员退出/移除/重入旧消息/撤回/解散拒绝，解除好友/拉黑不撤销既有历史可读（消息可见性仍在）；旧 grant 在 30s 内有效、已开始流不可收回。 |
| U15 | 上传自己的图片成为表情、收藏来源、上限/限流 | **已裁决纳入自有图片上传成为表情（依赖 Files purpose）**；M1 收藏来源先限可见 `sticker` 消息 + 自有上传（image 消息来源未在本次裁决扩展到，如需另立）；不设 pin/favorite 上限、不做限流/自动清理（记录风险）。 |
| U16 | 旧数据迁移与旧客户端 | **已裁决**：仅旧 direct active pair 回填 friendship，不追溯旧群；旧群现有成员保留；旧客户端不兼容需同窗口升级；旧证据不替代新基线验证。 |
| U17 | `favorite_version` 严格单调来源与墓碑清理 | **已裁决**：使用 Collaboration DB sequence 的 `favorite_version`（Files 草案 §0.4/§9.1 同步记录）+ 行级版本条件更新 + `removed_at` 墓碑，删除/重加取更大版本；不能用时间戳/随机/未验证 Snowflake 顺序冒充"严格"。墓碑本轮不自动清理（清理会破坏旧事件/旧请求守卫），清理策略作为实现细节随 OpenSpec 冻结。 |
| U18 | 读授权机制、TTL 与撤权窗口 | **已裁决**：Collaboration 按当前事实签发短时 HMAC grant，Files 本地验证并逐请求经 Identity 验会话；不做每次读取回查；TTL 暂冻结 30s；新 grant 在撤权后立即拒绝、已签 grant 最多 30s、已开始字节流不收回。"每次文件读取回调 Collaboration"是被否决备选（§10.2）；密钥形态/轮换和 Range 复用需实现验收；不得宣称即时撤权。 |

### 10.2 主要备选方案比较（未采用/条件采用）

| 决策点 | 备选 | 优点/代价 | 结论 |
| --- | --- | --- | --- |
| 联系人读路径 | 无版本 HTTP 分页 + `/sync` 完整枚举 | HTTP 方便，但无联系人版本时乱序/旧页会覆盖已删除联系人；需要额外版本/客户端串行化 | lead 已裁决只走 sync（U3）；HTTP 读取为被否决备选。 |
| 反向申请 | 两条 pending 保留（OpenIM 式）/返回冲突不自动接受 | 无需自动接受语义，但破坏"无序对最多一条 pending"的协议简化并导致双方等待；冲突方案用户体验差 | 保留自动接受，披露证据。 |
| 拉黑 | 保留好友但显式禁用申请/单聊/邀请（OpenIM/Rocket.Chat 式） | 联系人列表/消息权限判断复杂、可能出现"好友发不了消息"隐式状态 | 采用原子解除好友+清理备注/pending；若 lead 选保留好友，需加显式 block 门禁并重做测试/UI。 |
| 群成员事件 | 每成员 `room.member.changed`（G2 原文）或每个角色/禁言写 Outbox | 未来消费者能看到细粒度事件，但写放大明显且当前 Router 不消费 | 采用房间级仅成员集合变化；未来真实消费者另立。 |
| 群禁言/资料/角色 | 写系统消息/room_events/WS 帧 | 即时/可见性好，但伪造消息/推进 seq/破坏语义且无本轮通知链路 | 只走 sync/详情/操作响应。 |
| 置顶存储 | 独立 `conversation_preferences` 表；客户端本地；rooms JSON | 独立表可保留跨重入；但本轮按 active 成员生命周期，增加 join/清理/孤儿责任；本地违反跨端 | 采用 room_members 两列；如未来要离群保留或会话删除，另设计表/迁移。 |
| token 版本 | 拆分 sync/room 版本，避免房间游标全 reset | 减少客户端重取；改 codec/双版本测试，复杂 | lead 已裁决共享 v3 并接受全量 reset（U4）；拆分不采用。 |
| 消息内容类型 | 单一 `file` 类型由 Files 元数据决定 display；HTTP-only 启用不升协议 | 更少消息分支/无需协议升级，但旧客户端会显示错误/丢帧或需读 Files 才知渲染 | lead 已裁决 image/file/sticker + 单 file + 协议 v3（U5）；单类型/不升协议不采用。 |
| 文件引用绑定 | 独立 Files 事件流 + reserve/confirm/release；收窄 Router filter 后共用 collaboration stream；Files 反向查询/同步预登记 | 独立流清晰不污染 Router，但需平台 provisioning/ACL/outbox 扩展；共用流需改运行中的 Router/setup；反向查询违背 Files 拥有引用/增加跨服务热路径 | lead 已裁决独立 Files 流与三类新事件（U6）；不采用共用流/反向查询；不再用 message.created/updated 冒充引用事件。 |
| 收藏归属 | 全部放 Files 用户文件/引用列表；或全放 Collaboration | Files 持有文件自然但收藏关系/可见性跨消息房间；全放 Collaboration 关系清晰但仍需 Files 引用/读 grant | lead 已裁决混合分工（关系/版本/同步 Collaboration；文件事实/引用/字节 Files）及 reserve/confirm/release（U10）；不采用纯 Files/纯 Collaboration。 |
| 收藏同步 | 独立增量日志/墓碑/游标 | 精细增量，但需新表/版本/事件/清理与偏移恢复，外部证据不足以证明本轮规模需要 | 采用 `/sync` v4 完整枚举 + 删除缺失；若真实规模证明不够再另立设计。 |
| 群资料实时 | 新增 WS 帧/Notifications 消费者 | 即时，但本轮无通知消费者/协议；会超出 lead 范围 | 只走 sync，接受延迟并如实呈现。 |
| 群头像 | 现在加 `avatar_file_id` 或裸 URL | 满足用户长期目标，但 Files 未冻结、裸 URL 无授权/生命周期；会引入不可用字段 | 后置到 Files 可用后的独立迁移/设计；本设计不保存假头像。 |
| 读授权 | **被否决备选**：Collaboration 每次下载回调 Files；对比选定：短时 grant + Files 验签 | 回调即时撤权但增加跨服务依赖/RTT、违反技术架构的"业务服务签发、Files 验证"方向；短时 grant 有 TTL 撤权窗口 | lead 已裁决短时 grant + TTL 30s + Files 本地验证（U18）；每次回调仅作被否决记录，不得实现。 |
| 收藏版本 | favorite_version+墓碑+序列 vs 时间戳/行删除/独立收藏 ID 改 Files ref_id | 版本/墓碑保证 Files 乱序安全；时间戳不可靠，行删除无法防旧版本复活；独立收藏 ID 需改 Files 契约 | lead 已裁决 Collaboration DB sequence 的 favorite_version + removed_at（U17）；墓碑清理策略为 OpenSpec 实现细节。 |

### 10.3 建议回报 lead 的最重要未决点

大部分跨服务/产品问题已由 lead 2026-12-16 裁决（§0.4、§10.1）。仍需在 OpenSpec 冻结前确认/实现的剩余点：

1. **U8（唯一未被本次裁决覆盖的旧 U 项）**：`preferences_version` 等版本字段是否接受，以及群资料/全员禁言/角色 no-op 是否不递增版本。本文按建议设计（§3.3、§4.3、§4.4），但需要 lead 明确才能与 G2 原文"成功后递增"统一。
2. **U17 实现细节**：`favorite_version` 使用 Collaboration DB sequence + `removed_at` 已裁决（Files 草案同步记录）；仍需在 OpenSpec 冻结墓碑保留/清理策略与迁移细节（本轮不自动清理）。
3. **U11 风险测量**：联系人/申请目标/群成员资料由客户端对既有公开单用户接口做缓存与有界并发获取；不得复制进 Collaboration。该方案已裁决，但 N+1/首屏 P99 与显示名排序风险必须进入 Wave 1 预算，测量失败再立项批量接口。
4. **U5 的剩余安全细节**：Files reserve 接受 image/file/sticker 用途并校验 owner/purpose；image/file 的位图类别强校验不在本轮 Files 能力内，本设计按显示语义使用 content_type 且以 Files 安全元数据为准。若 lead 要求服务端严格 image/file kind 校验，需要 Files 增加 kind 校验能力，否则应在验收明确"content_type 不是安全依据"。
5. **收藏来源扩展（产品未决定）**：M1 只支持明确 `sticker` 消息 + 自有上传成为收藏；Files 草案允许安全 image 消息收藏，若产品要纳入需另立决定/验收，不得在实现时顺手扩大。
6. **平台/Files 待办（非产品决策，但阻塞 Wave 3/4 验收）**：独立 Files 引用 stream/consumer/DLQ/ACL/setup、Outbox Worker 新 event_type subject 映射、读 grant 密钥/调用路由、Identity Files caller token、Files 服务/DB/MinIO/ref_versions/对账；这些必须真实 provision 并负向测试，当前尚不存在。

---

## 附：快速证据索引（只读引用，不代表本设计已执行）

- 现有 schema 约束/表结构：`syncwave-rust/services/collaboration/migrations/0001_collaboration_init.sql`。
- 现有发送/幂等/撤回/同步/Router 代码：`service.rs`、`sync.rs`、`outbox.rs`、`services/realtime/src/{router,internal,protocol,gateway}.rs`、`syncwave-web/src/{shared/realtime/protocol.ts,features/chat/model/pending.ts,features/chat/model/rooms.ts,electron/chat-policy.mjs}`（行号见 §1.1）。
- 联系人/群/置顶/文件/表情/性能研究结论与代码证据：`../research/01-contacts.md`（§4.2-§4.8）、`02-groups.md`（§5-§6）、`03-conversation-actions.md`（§4）、`04-files-media.md`（§5、§6、§9）、`05-stickers-emoji.md`（§4、§6.9）、`07-schema-perf.md`（§3-§5）。
- 无外键前置：`openspec/changes/im-no-foreign-keys/design.md`；G2 输入：`openspec/changes/g2-contacts-groups/design.md`。
- 用户范围/不变量：`docs/refactor/wechat-im-parity-plan.md`、`docs/refactor/wechat-im-parity/phase-1-directives.md`、`AGENTS.md`。

> 本文是 Phase 1 Collaboration owner 设计草案；所有实现、迁移、协议、索引、预算、测试和证据仍需 lead 在 OpenSpec 中冻结后，由获得授权的实现/验证 Agent 在真实依赖上执行和证明。
