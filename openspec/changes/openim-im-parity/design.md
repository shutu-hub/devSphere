# Design

## Context

本设计落实 [proposal](proposal.md) 和 8 个 capability spec，动机、范围和验收边界以 proposal 与 `specs/` 为准；下文只记录影响实现方式的当前事实和决定。功能基线是只读拉取的 `openimsdk/open-im-server` 提交 `a101d85ec16cc21bec60005169725adc1ae5649a` 与其协议 `openimsdk/protocol` `v0.0.73-alpha.20`（提交 `1a91e17bd182dd97e0229c0798f5428dfe2cd2ed`），不是另一个 OpenIM 版本的混合集合。

> **唯一最终版本（2026-12-18 用户指令）**：协议、WS 子协议、`/v1/sync`、内部事件、消息指纹、数据库 schema 和接口字段直接按最终形态实现；不设计旧版本/双版本解码、旧客户端协议拒绝/迁移特例、旧同步 token 重置、旧消息行兼容、旧数据回填或旧证据兼容任务。历史 change、文档和证据只作档案，不作为当前契约、实现或验收要求。当前源码中的旧版本实现和测试必须在其对应任务中直接替换/删除为唯一最终实现，不能保留两套并存。需要清空本地库、合并迁移或切换 live 时先向用户确认。

当前仓库事实：

- [OpenIM 同构消息主链](../im-openim-message-pipeline/proposal.md) 是历史 change：发送接受只等 NATS JetStream 接受，`collaboration-msgtransfer` 在 Redis 分配 `room_seq`/写缓存并向 `to_push`、`to_persist` 分叉，`realtime-push` 向 Gateway 在线投递，`collaboration-msgpersist` 异步落 PostgreSQL；旧消息 Outbox/单 Router 消息路径已退出。当前源码仍含待替换的 v4 客户端/同步旧实现；本变更不把 v4 作为兼容目标，旧分支/旧断言按 2.x 任务删除或改写，旧 v4 证据只作档案。
- 当前 Identity 有真实注册/登录/刷新/登出/票据、基础公开用户查询和内部身份 caller；用户表只有 `id/username/display_name/bio/avatar_url/created_at/updated_at` 等基础字段，没有 `ex`、全局接收设置、应用管理等级、用户命令、客户端配置或系统通知账号。
- 当前 Collaboration 的 `rooms/room_members` 已承载群资料、owner/admin/member 角色、禁言、群主转让、置顶和已读；`room_members` 以 `(room_id, user_id, membership_epoch)` 保存有效成员及 `join_seq/last_read_seq/pinned/preferences_version`。尚无入群申请、群成员全量/增量接口、会话级接收/隐藏/消息保留设置；`messages.content` 有 8192 字节上限，只有文本、图片、文件、Sticker 等少量内容类型，没有发送选项、消息搜索或流式消息状态。
- 当前 Files 已有对象/文件上传、引用、授权和校验边界；没有 OpenIM object 能力中的完整分片/表单上传、上传签名/访问 URL 接口。当前 Realtime 有双 Gateway、在线租约和消息 Push；Notifications 领域已于 9.2 落位独立服务 scaffold、数据库/角色与真实 PostgreSQL/NATS 启动/就绪检查，9.3 已实现 NATS 流/consumer/ACL/ownership，9.4 已实现 Realtime Push 持久离线意图生产，9.5 已实现真实离线意图消费/任务/复核/DLQ，9.6 已实现设备推送令牌/角标公开 API、Identity 会话批量状态与 worker 会话复核；9.7 已实现 FCM/GeTui/JPush 配置校验、HTTP 适配器、响应分类与启用 provider 新任务过滤（真实供应商成功路径缺凭据时 blocked）；真实供应商任务调用与重试等仍未实现。
- Web/Electron 已有认证、聊天、联系人、群、Files、Stickers 和真实打包验证基础；没有本变更新增的扩展消息、广播/搜索/流式/通知/多端资料等界面。旧“微信式基础 IM”阶段明确排除的部分能力（离线推送、通知中心、消息搜索、语音/视频消息等）在本变更中被用户的新范围覆盖，但本变更不包括通话/RTC 本身。
- 仓库没有已归档的 `openspec/specs/` 主规格；历史 change 的实现和未完成项只作档案，不作为当前版本的兼容/迁移前置。当前最终功能按本设计重新校验；历史证据不能视为本轮完成。当前身份/联系人/群/Files 的安全与隐私规则（精确用户名加好友、黑名单不反向暴露、好友门禁、按权限读取）比 OpenIM 的宽松默认值更严格；本设计默认保留这些规则，任何放宽必须单独提出并经用户确认。

实现约束沿用 AGENTS.md 和权威架构文档：Rust/Tokio/Axum/SQLx、PostgreSQL、Redis、NATS JetStream/Core NATS、MinIO、Electron/React；服务之间不共享可写数据库、禁止跨服务 JOIN/写表、无外键；所有新能力必须真实依赖、真实迁移和真实打包 Electron 验证，禁止 mock/内存替身/固定成功。本变更不引入生产部署或对外发布授权。

## Goals / Non-Goals

**Goals:**

- 在八项新 capability 中实现 OpenIM 基线对应的 IM 用户功能，并保持 Syncwave 当前最终功能不回退。
- 把 OpenIM 的模块职责/消息链路映射到现有六类服务域：Identity、Collaboration、Files、Notifications、Realtime、Social；本变更实现其中五个域的 IM 能力，Social 不在范围。
- 以唯一最终协议（当前标识 `syncwave.ws.v5` / `/v1/sync` v5）承载完整客户端契约，同时保留消息接受、Redis 序号、JetStream 分三段和异步 PostgreSQL 持久化语义；不保留旧版本实现或兼容分支。
- 通过 Notifications 服务把离线推送从消息热链和在线 Push 中解耦，使用真实供应商适配、持久任务和可观测失败边界。
- 按最终 schema 提供可验证的迁移/约束/权限；不定义旧数据回填、旧消息行兼容或旧版本迁移；每个能力具备真实依赖下的正确性、权限、故障与性能证据，并由未参与实现的新独立 Agent 验收。

**Non-Goals:**

- 不移植 OpenIM 的 Go 服务实现、MongoDB 文档模型、gRPC/HTTP 路径或 proto/Wire 协议；以功能与链路语义对齐为目标。
- 不包含 OpenIM 独立仓库的 RTC/Meeting、呼叫信令、Social/动态、支付、移动原生客户端或自建媒体服务器；需要时另立变更并拉取对应项目。
- 不实现 OpenIM 的配置中心/热更新、统计报表、Prometheus discovery、JSSDK 兼容接口、客户端日志上传/检索、进程内广播/重启，以及可配置 Webhook/Callback 引擎。
- 不引入 Kafka、MongoDB、外部搜索集群或第二套客户端 UI/缓存框架；不复制 OpenIM 的 Mongo/Redis 键名。
- 不改变已确认的严格隐私规则，不用“对齐 OpenIM”作为扩大用户目录、泄露黑名单或放松好友门禁的理由。
- 不包含生产部署、签名发布、生产数据操作、提交、推送或归档；不把单套本地真实组件验证宣称为生产 HA。

## 模块与服务映射

| OpenIM 模块/能力 | Syncwave owner | 映射说明 |
|---|---|---|
| `rpc/auth`、`rpc/user` | Identity | 账户/会话/多端、资料、设置、客户端配置、用户命令、通知账号、权限等级；在线状态查询代理到 Realtime 的真实租约 |
| `rpc/relation`（friend） | Collaboration | 好友申请、好友、备注、黑名单及全量/增量读取 |
| `rpc/group` | Collaboration | 群资料、入群申请、成员/角色、禁言、转让、解散、全量与增量 |
| `rpc/conversation` | Collaboration | 现有 `room_members` 扩展为按用户的会话状态；会话读取全部走真实成员与设置 |
| `rpc/msg` | Collaboration | 消息操作、扩展类型、搜索、流式消息的权威终态；接受后的异步路径仍由消息主链承担 |
| `openim-msgtransfer`（toRedis/toMongo） | Collaboration Worker | 既有 `collaboration-msgtransfer`（toRedis）和 `collaboration-msgpersist`（toMongo）拆分保留；新增消息处置分类、搜索 outbox/索引和流式终态工作 |
| `openim-msggateway` | Realtime Gateway | WS v5 会话、发送/接收、在线状态订阅、后台状态与在线投递；不拥有业务事实 |
| `openim-push`（在线/离线） | Realtime Push + Notifications | Realtime Push 负责在线目标与离线意图产生；Notifications 新服务负责设备令牌、离线供应商适配和可重试投递 |
| `openim-api` | 各服务自有 HTTP API | 不新增中央 API 服务/BFF；保持服务所有者直接暴露受权 API，内部调用走 `/internal/v1` 和 NATS |
| `rpc/third`（FCM token、角标） | Notifications | 设备推送令牌、应用角标和离线通道；`third` 的日志/Prometheus 不在范围 |
| object API | Files | 分片/表单上传、签名、完成、访问 URL 和对象访问控制；消息附件只引用 Files 身份 |
| `openim-crontask` | 各 owner 服务的后台工作 | 消息保留/销毁、搜索队列、流式终态、通知重试、推送令牌清理等任务按数据库 owner 归属运行，不建跨业务库中央 Worker |
| `openim-cmdutils`、配置、统计、Prometheus、JSSDK、Webhook/Callback、RTC/Meeting | 不生成本轮实现 | 运维/平台集成或独立项目，按 proposal 非目标处理 |

职责边界：

- **Identity** 拥有用户/账户、会话/设备、资料、公开用户查询策略、全局接收设置、用户命令、客户端配置、系统通知账号和权限等级。用户资料只有一个可写 owner；其他服务不保存可写副本。
- **Collaboration** 拥有关系、群、成员、消息、消息选项、会话状态、已读/清除、消息删除/撤回、搜索投影和流式终态。消息接受后的持久化、序号和推送仍按现有消息主链分工。
- **Files** 拥有对象、上传会话、分片、文件元数据、引用、授权和访问 URL；消息、房间、Sticker、头像只保存文件身份/受控引用。对象内容不进入 PostgreSQL 消息表。
- **Realtime** 拥有 Gateway、在线租约、连接前后台状态和在线推送目标；Redis 中的在线/订阅状态是派生事实；Realtime 不拥有业务数据库。在线状态查询/订阅的公共入口由 Identity/Realtime 按合约暴露，权威状态来自 Realtime。
- **Notifications** 拥有设备推送令牌、离线推送任务、供应商调用/重试记录和角标状态。它不拥有消息、成员或会话权威数据，只通过受权内部查询/事件读取必要事实。
- 搜索投影留在 Collaboration 的数据库/worker 中（可重建、无外部搜索集群）；如未来独立成服务，必须先经新的变更冻结 API 边界。
- 不新增 Integration/Social 服务；所有跨域资料读取使用公开/内部受权 API 或版本化事件，不存在跨服务数据库访问或外键。

## Decisions

### D1：以功能语义对齐，不复刻 Go/Mongo/Wire；保留现有 ID 与安全边界

采用 OpenIM 基线的公开模块/API 行为作为功能清单，但不复制 Go 结构、Mongo 文档、OpenIM 的 `conversationID` 字符串编码或 proto 映射。Syncwave 继续使用 BIGINT Snowflake ID、现有房间/用户/消息身份和自有 HTTP/WS 契约；会话对外使用现有房间 ID 作为关联标识，不引入第二套会话 ID 体系。OpenIM 模块的字段概念映射到现有表已有字段（如 `nickname`↔`display_name`、`faceURL`↔`avatar_url`、`createTime`↔`created_at`），新增概念使用前向迁移。

OpenIM 的宽松默认策略（全站用户/群发现、谁拉黑谁的可见性、无需好友的单聊/邀请等）不自动采用；现有安全策略默认优先，差异在设计/验收中明确记录。基线中的内容类型和选项名称/语义是参考，但 Syncwave 的 canonical content type 仍使用可读字符串，映射表由真实协议/客户端测试固化。

### D2：服务所有权按现有六域扩展，Notifications 是已规划域的真实落地

在现有服务内增加能力，不新建第七个业务域；Notifications 作为已规划服务首次落地（9.2 已完成 scaffold/数据库/角色与启动就绪检查），拥有自己的 PostgreSQL 数据库、迁移、执行角色、服务身份、健康检查和后台 worker。它的生产依赖必须真实（NATS 消费、真实供应商配置或明确 blocked），不能以返回成功的空壳启动。

每个服务只写自己的数据库。Identity 查询在线状态、Notifications 读取成员/接收设置、Collaboration 读取用户公开资料都必须用受权内部 HTTP 或版本化事件；禁止直接 SQL 跨库。所有新表/字段继续遵守无外键、BIGINT ID、索引/锁/连接池/运行时角色规范。Realtime 继续不建业务数据库，在线/路由状态只用 Redis/Core NATS，持久业务状态归 owner 服务。

### D3：唯一最终客户端协议与统一同步

本变更为唯一最终版本实现客户端协议与同步，不定义版本升级、旧协议接受窗口或双版本解码：

- WebSocket 只实现当前最终协议（`syncwave.ws.v5`）；消息接受/序号/持久化语义不变。保留 `message.accepted`、`message.created`、`message.updated` 等最终核心字段并扩展消息元数据；新增服务端帧承载 online-only/Typing 消息（如 `message.ephemeral`）、流式块/完成和在线状态更新，客户端帧增加在线状态订阅/取消订阅和后台状态命令。非当前契约帧按统一输入校验拒绝，不设旧版本拒绝/迁移分支或专项旧版本测试向量。
- `/v1/sync` 按唯一最终版本（v5）实现：现有目录/控制、联系人、申请、黑名单、房间/成员变更和贴纸收藏片段继续存在，并加入最终权威集合片段：本人资料/设置、群/入群申请摘要、按用户会话设置与列表、通知接收设置等。消息历史仍是按房间的 after_change/history，不做全量同步；搜索索引和推送令牌不经 `/sync` 全量枚举。token 是不透明组合游标；不保留旧 token 的兼容/重置分支，过期/非法 token 按统一恢复语义返回 `reset_required`，不读取旧格式。当前 v4 同步实现是待替换旧代码，由 2.4/2.6 直接替换为最终实现并删除旧分支/测试。
- HTTP 公共接口继续按服务 owner 放在各服务现有 `/v1` 资源风格下，内部接口在 `/internal/v1`，不新增中央 BFF/API 网关；具体端点表在实现前随对应 capability 的契约测试固定下来。内部事件使用 NATS JetStream，在线状态/瞬时提示使用 Core NATS；不使用 gRPC、OpenIM discovery 或 Go 进程内广播。
- 不实现旧/新双协议兼容；旧客户端协议、旧同步 token 和旧协议证据只作档案，不能替代最终契约验收。当前 Web/Electron 客户端与服务端必须按同一最终契约修改，不能长期保留旧客户端。

### D4：保留消息主链语义，但用 OpenIM 的消息选项分类扩展它

消息主链的发送接受只能以持久队列 PubAck 为成功、`room_seq` 由 Redis 序号阶段分配、三条 JetStream 阶段、按房间有序和异步 PostgreSQL 持久化这些语义不改。新增内容类型与选项需要先经过允许列表和语义分类，再决定是否进入序号/缓存/持久化路径：

- 引入 OpenIM 消息 Options 的受控集合（`history`、`persistent`、`offlinePush`、`unreadCount`、`conversationUpdate`、`senderSync`、`isNotPrivate`、`isNotNotification`、`isSendMsg` 等，以基线实际消费的键为准）。客户端可以声明允许的发送选项，服务端必须重新计算/限制安全相关与服务端管理的选项，不能信任客户端直接关闭通知、绕过持久化或伪造服务端标记。
- 序号/推送阶段先做**消息处置分类**：历史/持久消息沿现有路径分配 `room_seq`、写缓存、发布 `to_push` 和 `to_persist`；非历史/仅在线/临时消息不分配会话序号、不写历史/搜索/消息持久化，只以持久队列接受后经在线推送发送一次性通知（Typing 等）。系统通知/业务通知按基线的通知与历史组合处理；确需历史的通知走持久路径。分类以 OpenIM `msgprocessor`/`msgtransfer` 对 Options 的真实组合语义为基准，所有实际客户端组合都有真实测试，不能只按内容类型猜测。
- 非历史消息的“接受”语义仍只代表对应持久 JetStream 队列已接受，不承诺 PostgreSQL 历史；现有消息主链中“所有已接受消息最终持久化”的断言必须按此扩展为“所有已接受的消息按其消息处置契约到达终点”。这通过更新被本变更扩展的 `im-openim-message-pipeline` 规格/验收实现，不能静默改变持久消息的既有断言。
- 消息新增发送元数据：发送者平台、`at_user_id_list`、`attached_info`、`ex`、`offline_push_info`、选项/处置和客户端格式版本等；内容仍由内容类型注册表校验。`messages.content` 目前的 8192 字节限制需要迁移为有明确全局/类型上限（本设计取 64 KiB 为候选全局上限，最终以协议/数据库/推送测试固定），文件/语音/视频只存 Files 引用和必要元数据，不把对象内容塞进消息。
- 幂等指纹继续以 `(room_id, sender_id, client_msg_id)` 为键，直接使用覆盖内容与影响语义发送选项的唯一最终指纹；不定义旧指纹公式/旧消息行兼容或双版本核对，不能因升级把原消息重试误判为冲突。
- 消息事件/持久化事件增加新字段和处置信息，内部事件只使用唯一最终 schema；不实现旧事件双版本解码或旧字段兼容，事件被接受后按其最终契约到达终点，绝不允许静默丢字段。消息表保留最终 `messages` 主键、唯一约束和 `(room_id, room_seq)` 序号；字段/检查约束用显式最终迁移。
- 新增操作（批量/简单/业务通知、撤回/删除/清除、已读、搜索、流式终态）建立在新主链之上。物理删除、用户清除和消息销毁不能破坏房间序号唯一性和同步恢复：物理删除使用不可恢复的内容擦除加删除事件/序号墓碑，清理缓存/搜索/文件引用；用户清除和保留策略使用按用户的下界，不用全局删除其他用户仍可见的消息。

### D5：会话状态扩展现有 `room_members`，搜索/流式/删除各有独立派生责任

不在当前阶段引入第二张“会话成员表”。现有 `room_members` 已是按用户/房间的真实成员、已读和置顶事实，且有 `membership_epoch`、`join_seq`、`last_read_seq`、`pinned`、`preferences_version`；在上面前向增加会话设置列（接收选项、附加信息、私聊标记、扩展、消息销毁/保留字段、隐藏/删除标记、最小可读边界等），会话列表/全量/增量从活动成员+房间+设置派生。未读、群 @ 状态、最大序号和最新消息从消息事实派生，不存储第二套可写状态；用户状态变化复用用户级 change log 供增量失效。离开成员的旧行保留历史但不参与活动读取，重新加入创建新 epoch、使用新成员默认值；不把“删除会话”误实现为删除成员关系。

`room_members.last_read_seq` 仍是已读权威；已读上界继续使用消息主链当前的 Redis 序号与持久化边界，不能用滞后的房间摘要。清除消息/隐藏会话放活动成员行并形成按用户可见边界；新合法消息按当前成员/版本重新显示会话。消息保留/销毁由会话设置和按范围的后台清理实现，确保历史、搜索、推送/离线通知一致；具体时间/选项组合以基线测试固定，客户端侧 burn 语义与服务器强制边界分开记录。

消息搜索是本变更唯一新增的派生索引：在 Collaboration 数据库建可重建的搜索投影和持久索引任务队列，由独立搜索 worker 消费。消息持久化/更新事务只写索引任务（不调用搜索网络、不在接受热路径），worker 异步建/删索引；搜索只查询已持久化消息，查询时仍按当前成员/权限/清除/销毁过滤。缺少索引或 worker 失败不能永久丢失搜索数据，必须可重试、可重建并不泄露未授权内容。不使用外部搜索集群；8.10 已以真实 9,007 房间/80,128 消息语料、12 个真实 EXPLAIN 和 1/5/10 并发实际查询固定为不可变折叠 1/2/3-gram 的 GIN 数组索引（迁移 `0013`、无 `pg_trgm` 扩展）加物化候选 CTE，索引大小/重建时延与 P50/P95/P99 门槛见消息验收计划。

流式消息以 Stream 类型的持久消息建立身份；活动片段状态使用 Redis（与现有消息缓存/序号共享持久化前提），追加按起始位置/幂等约束校验并通过 v5 在线增量帧推送；结束时写入可重试的持久终态任务并把最终内容、版本、变更日志、搜索任务和文件引用一致性更新到 PostgreSQL。终态只通过专用流式完成路径更新，不开放通用消息编辑 API。服务重启、终态写入失败或连接中断必须能恢复/重试，最终内容不能只存在 Redis 或浏览器内存。

### D6：身份资料、角色和在线状态各有单一 owner

Identity 扩展 `users` 的公开/受权字段和设置（`ex`、全局接收设置、管理等级等），新增用户命令/客户端配置等表；不与其他服务共享可写投影。公开资料查询按权限和现有隐私策略返回；全站目录/模糊用户列表不作为默认开放的客户端能力。系统通知账号是真实用户身份记录，不能让普通用户自行提升；`app_manager_level` 初始化和提升只能由迁移/受控种子、受信服务或明确管理操作完成，管理 API 必须有专门权限检查，不能从客户端请求体直接赋值。

在线状态归 Realtime：连接租约与前台/后台状态是权威，Identity 的查询/订阅接口只代理/投影真实状态。状态订阅采用 Gateway 本地订阅表 + Core NATS 瞬时提示 + 订阅时重新读取租约，断线/重连必须重新校准；Core NATS 丢失不能导致长期假在线，状态不能用可写数据库副本代替。会话撤销/强制下线必须同时停止后续建连和在线目标资格。多端会话/设备状态保存于 Identity，Realtime 只校验票据/会话有效性。

公共资料更新不做跨服务写副本；其他服务展示资料时通过 Identity 受权读取（可按需短缓存，但必须能及时刷新/失效），消息中的发送者身份只作为发出时的展示快照，不能据此改写当前用户资料。此选择牺牲少量查询性能换取单一事实和安全性；如后续为高频展示加缓存，必须使用版本/失效契约并进入验收。

### D7：离线推送采用 durable intent + 独立 Notifications，不阻塞消息热链与在线 Push

Realtime Push 完成当前成员/权限快照与在线/离线目标判定后，对满足消息 `offlinePush` 选项且没有合格前台在线目标的用户/平台发布离线推送意图；意图是一个新的 JetStream 持久流（消息创建分片一致或按目标用户分片，最终由实现固定 `Nats-Msg-Id` 幂等键），不直接调用供应商。Push 在确认 `to_push` 前保证离线意图已持久化；意图发布失败沿用现有失败/重试/DLQ/重放路径，不能静默丢离线通知。没有离线目标时不产生意图。

Notifications 消费离线意图流，按自有分片所有权/心跳运行；在真正调用供应商前，通过 Collaboration/Identity/Realtime 的受权内部接口复核当前成员/ACL 版本、用户/会话接收设置和在线状态，规则失败即跳过/安全失败。它只从自己的数据库读取推送令牌并持久化任务/尝试，不直接访问其他业务库。意图/任务带消息、目标用户/平台和受限的离线摘要，不携带文件内容或与推送无关的完整消息正文；任何供应商内容都不能超出消息 OfflinePushInfo/隐私策略。离线通知任务用独立重试/终态/DLQ，供应商故障不得阻塞发送接受、Redis 序号、PostgreSQL 持久化或在线 Push；重复处理以消息+目标+设备/平台的唯一幂等键和供应商幂等能力约束。

Notifications 按 OpenIM 基线源码中实际存在的供应商适配（FCM、GeTui、JPush 等；不新增基线不存在的 APNs 原生实现）构建真实 HTTP 供应商调用；配置/凭据缺失时对应真实送达验收标 blocked 或明确排除，禁止 mock。角标/后台状态由真实设备状态和未读规则驱动，失败可重试。新建的 NATS 流/consumer/ACL、服务身份、数据库和 runtime 角色进入部署/setup/健康检查与验收；复用现有消息分片所有权模式，不把 Notifications 变成中央业务写者。

任务 9.5 已按 D7 落地离线意图消费：Notifications `notifications-worker` 取得分片所有权后从真实 `SYNCWAVE_NOTIFICATION_INTENTS` 消费，校验 `version/event_type/intent_id/created_at/data`（整数字段、平台非空/去重/升序、受限 `offline_push`、无正文/令牌/未知字段、room shard 一致），事务写入 `notification_intents` 与每 active token 一个 `notification_tasks` 后 ACK；`(message_id,target_user_id)` 和 `(intent_id,token_id)` 唯一约束保证重复 publish/intent/重启不重复任务。迁移 `0002` 给 intent 表追加 nullable `shard` 与 `offline_push`，并把 envelope `created_at`（clamp 到不超过当前时间）与 worker `received_at` 中较早者作为 10 分钟受限窗口锚点；无 token 记 `no_target`，malformed 先持久失败记录并发布 NATS DLQ 后 ACK，超时 intent 同样有 `notification_dead_letters` 与真实 NATS DLQ。任务复核包括 Identity 全局接收设置、Collaboration 当前成员/房间/recv/清除隐藏/撤回/双方黑名单和消息状态、Realtime 当前 user/device/session/platform 租约；明确的权限/设置/前台/令牌失效落 `skipped`，依赖失败/`pending` 不写 attempts 并在窗口内重试，窗口超时落 `failed`/`skipped(provider_precheck_timeout)`。新增内部受权边界：Identity `SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN` 仅访问 `receive-settings`；Collaboration `POST /internal/v1/notifications/push-eligibility` 仅 Notifications caller 并可返回逐项 `eligible|ineligible|pending`；Realtime `POST /internal/v1/presence/notification-targets` 仅 Notifications caller 并只返回请求目标的 `online/foreground`。这些接口读取当前事实、失败 fail-closed，不返回 token/connection ID/请求外设备或消息正文。9.5 不调用 provider、不实现 session status batch/令牌/角标 API（9.6）、provider 适配（9.7）和 provider 任务租约/重试/DLQ replay（9.8）；7.7 保留销毁和 8.6 用户消息删除仍未实现，9.5 不伪称覆盖它们。真实栈、隔离脚本与证据见 [任务 9.5 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-intent-processing/REPORT.md)。

任务 9.6 已按 D7 增加公开令牌与角标 API：`notifications-server` 通过真实 Identity `sessions/verify` 校验当前 access session，提供 `GET /v1/push/tokens`、`PUT|DELETE /v1/push/tokens/{provider}`、`GET|PUT /v1/push/badge`；令牌以 UTF-8 1..4096 字节、无控制字符校验，域分隔 SHA-256 存入 `push_tokens.token_hash`，响应/日志不返回 token 明文。同一会话同 provider 同 token 幂等，换 token/provider 将旧行置 revoked；跨会话/用户冲突返回 409，旧会话经 Identity 批量状态证明已失效后才允许安全重绑并将旧行置 invalid；唯一索引竞争重读当前绑定，DELETE 幂等 204 并保留历史行。provider 启用由 `SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS` 控制（未设置/空白全部禁用，未知/重复/空段启动失败），校验顺序 known → 平台支持 → 启用；真实 provider 凭据、适配器和禁用旧 token 的任务处理仍归 9.7/9.8。角标按认证得到的 user/device/session upsert `push_device_states.badge_count` 0..1,000,000，不跨设备复制、不修改未读/已读事实。Identity 将 Notifications 加入 `sessions/verify`，并新增 Notifications-only `POST /internal/v1/auth/sessions/status-batch`（请求精确 `{"sessions":[{user_id,device_id,session_id,platform}]}` 1..1000、session_id 唯一；响应同序 `{"sessions":[{session_id,active}]}`，active 要求 session 存在/未撤销/refresh 未过期且 user/device/platform 全部匹配；该路由 256KiB、其他路由仍 64KiB，数据库失败 503）。worker 在本地 token 绑定复核后、global receive-settings 前调用该批量接口；active=false 的 token 置 invalid、对应 task 置 skipped(`push_token_invalid`)，依赖失败立即返回并保留 intent `received`。9.6 不新增迁移，不改变 WS v5 `presence.background`/Realtime 租约协议；真实栈、脚本与证据见 [任务 9.6 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-token-badge/REPORT.md)。

任务 9.7 已按 D7 增加真实 provider 配置、HTTP 适配器与结果分类：server/worker 都以 `SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS` 为启用边界并校验 FCM credentials file/auth URL、GeTui push URL/app key/master secret/intent/channel、JPush push URL/app key/master secret/push intent、iOS production/sound；禁用 provider 忽略其配置，启用但缺失或非法配置启动失败。FCM 本地 service-account RS256 JWT 换 OAuth token 后调用 HTTP v1 单设备 send；GeTui SHA-256 sign 换 auth token 后调用 `/push/single/cid`；JPush 使用 Basic `appKey:masterSecret` 与 registration_id 单设备 send；凭据/token/完整响应不进入日志或证据。适配器把 HTTP 状态与 provider 错误码映射为 `success|retryable|permanent|invalid_token|unknown` 及稳定内部错误码，FCM/GeTui 鉴权 token 只在内存缓存并按鉴权失败/失效码单次刷新；worker `ensure_intent` 仅对启用 provider 的 active token 建 task，禁用 provider 不产生新任务，9.7 仍不调用 provider、不写 `notification_attempts`，该接线和旧任务跳过/重放归 9.8。token API 在 9.6 通用校验之外对 fcm/getui/jpush 要求可打印 ASCII。真实 provider 成功、真实响应分类和真机结果因无凭据/设备在证据中记为 blocked，不以 dummy/mock 求绿；真实栈、脚本与证据见 [任务 9.7 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-providers/REPORT.md)。

任务 9.8 已实现 provider 任务派发与恢复：worker 为每个 owned shard 启动独立 task dispatcher，按 `SYNCWAVE_NOTIFICATIONS_TASK_DISPATCH_INTERVAL_MS` 首次间隔后调度 intent processed 的 due pending/retry_wait（attempts<max）及过期 leased task，并对 provider 未启用的已排队旧任务写 skipped(provider_not_configured) 且不写 attempt。每次调用前完整复核当前 token 绑定/Identity sessions status-batch/global receive-settings/Collaboration push-eligibility/Realtime notification-targets；pending/依赖失败按 sweep 重排且不消耗 attempt，任务窗口超时落 skipped(provider_precheck_timeout) 并写 task DLQ。条件 claim 写 lease 与递增 attempt 并插入 `notification_attempts`；success、invalid_token（置 token invalid）、permanent、retryable/unknown 分类决定终态/退避；退避为初始值指数翻倍上限加确定性 0..20% jitter，默认 6 次/5s/1h，success 清 last_error，失效 lease 的未完成 attempt 记 unknown 并可重排或终态。终态任务先写 `notification_dead_letters` 再发布 NATS DLQ（DB 为事实源，NATS 失败记录日志），快照仅含受限 ID/尝试/分类/原因。新增受信 `notifications-ops`（受信 runtime DB 角色、无 HTTP）：`stats` 输出 intent/task/attempt/DLQ/replay/积压/provider 延迟/任务年龄统计，`replay` 按原 task/intent 幂等重置（保留 attempt 历史、不新建消息/序号、调用前复核），`discard` 幂等丢弃 open DLQ；普通用户无入口，畸形 intent DLQ 仅可丢弃。telemetry filter 增加 `syncwave_notifications=info`；真实 provider 凭据/真机结果仍 blocked，9.8 E2E 用本地 JPush 协议 stub 做确定性任务状态机验证（并非真实供应商验收）。详细契约见 [Notifications 契约](../../../docs/engineering/openim-notifications-contract.md) 与 [9.8 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-task-retry/REPORT.md)。

任务 9.9 在不新增 production 代码、接口、迁移或 schema 的前提下，用真实依赖故障 E2E 验证离线通知与消息主链解耦：全新隔离 125 栈启动真实 `collaboration-msgtransfer`/`msgpersist`、`realtime-push`、`notifications-worker` 与真实 Realtime Gateway；通过真实 Identity 注册/登录三个用户（发送者、在线 Web 接收者、仅 iOS 离线目标），经真实好友/群 API 建群并由发送者发送三条真实消息。Notifications worker 只启用 jpush，JPush 推送 URL 指向本地已释放且未监听的端口，真实 HTTP 适配器得到连接失败并记录 `retryable/provider_unavailable/connect`，未使用返回固定成功的 stub。断言三条消息的 accepted ACK 均成功且不包含 `room_seq`，Collaboration PostgreSQL 中三条消息真实持久化且 `room_seq=1,2,3`，在线接收者经真实 Gateway WebSocket 接收到全部 `message.created` 帧；第一条消息先产生 provider 失败任务并保持 `retry_wait`（attempts=1、无成功 attempt），第二条和第三条在该故障与积压仍在时仍完成接受、持久化和在线 Push；最终离线目标三条任务全部处于 `retry_wait`，三条 provider attempt 均为 `provider_unavailable`。测试只使用真实 Notifications SQL fixture 写入一个 active jpush token；消息、会话、成员、在线 presence 和真实 WebSocket 帧均由真实服务产生。真实 FCM/GeTui/JPush 凭据与真机仍 blocked，9.10 保留；该自测不替代 9.11 最终独立验收。详细证据见 [9.9 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-decoupling/REPORT.md)。

任务 9.10 按任务允许的环境 blocked 路径收尾：当前 `.env`/进程环境未配置真实 FCM credentials file/auth URL、GeTui 或 JPush 凭据，Windows 宿主 `adb devices` 未发现连接设备且无 iOS 设备工具，未提供真实目标设备/token。因此没有真实供应商 HTTP 请求、真实响应或设备送达结果，也没有用 9.8 的本地 JPush 协议 stub 或 9.9 的未监听端口故障注入冒充真实送达。任务 9.10 不新增 production 代码、接口、schema 或迁移，不启动服务栈；真实 FCM/GeTui/JPush 凭据、真实设备与 `NTF-PROV-01/03` 验收保持 **blocked**，需在提供真实凭据和目标设备后重新执行。详细环境证据与 blocked 边界见 [9.10 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-real-delivery/REPORT.md)。

任务 9.11 完成 Notifications 运维收口：新增健康/运维手册，整理配置/密钥模板、NATS setup/启动顺序、`/health/ready` required probes、worker 无 HTTP 健康观测、SIGTERM/SIGKILL 重启与 ownership 接管、provider 故障/task DLQ/replay/discard 和迁移/备份/回滚流程；更新 server/worker/ops/migrate 与 development env 模板的 secret 注入说明和 runbook 指针。新增真实 `nats_setup_idempotency_e2e` 重跑 `nats_p1_setup` 两次，验证 stream/16 个 `notification-intent-<shard>` consumer/ACL 配置保持；在隔离 126 栈复跑真实依赖/启动、NATS、worker ownership、intent/task 重启恢复与 server/worker API 测试。未修改 production 代码、接口、schema、迁移、NATS setup 代码或 ACL；真实 FCM/GeTui/JPush 凭据/设备仍按 9.10 blocked。全 workspace 编译检查因并发无关 `syncwave-realtime` 变更未在本任务完成，任务范围检查与 [9.11 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-operations/REPORT.md) 中的外部失败说明均保留。详细配置/运维边界见 [Notifications 健康/运维手册](../../../docs/engineering/openim-notifications-runbook.md)。

### D8：对象存储 API 归 Files，附件与消息的跨域一致性沿用现有引用边界

OpenIM object 能力的等价接口在 Files 服务实现：分片/表单上传初始化与完成、分片限制/大小查询、上传签名、访问 URL、对象重定向和必要的会话持久化；对象内容仍由真实 MinIO 保存。上传会话和分片状态持久化，重复完成/缺片/过期/孤儿有明确终态和清理；短时访问 URL 必须绑定对象/有效期/权限，不能泄露长期存储凭据。授权综合成员、消息/文件引用、撤回/删除/销毁/清除和文件状态；无权限的 URL 签发和对象访问被拒绝。

消息附件只保存 Files 身份和受控元数据；消息发送/接受到持久化的读穿、Files 引用确认/释放和 Files Worker 对账继续使用现有跨服务接口，不把消息和文件状态合并为跨库事务。消息销毁/清除/物理删除影响对象引用的规则由 Files owner 决定，不允许其他服务直接删除 Files 表或回收对象。既有文件消息、头像、Sticker 来源的授权和引用语义是回归边界。

### D9：关系/群/会话功能按服务事务扩展，不新建控制事件路由器

好友申请、好友/黑名单、群资料/成员/角色/禁言/入群申请和会话设置各自在 Collaboration 本地事务中维护，状态机和并发冲突用数据库约束/锁与幂等操作保证；权限校验使用当前成员/角色/版本，不缓存未校验的客户端状态。成员/资料的投影以现有成员快照/读取接口按版本获取，消息/推送侧继续 fail-closed，不新增依赖旧单 Router 的控制事件链。

这些非消息权威状态的跨设备收敛使用 `/v1/sync` v5 及其版本化全量/增量读取；不新增一条常驻房间/关系实时广播流作为事实来源。在线状态/通知分别按 D6/D7 有自己的瞬时/持久通道；资料展示按 D6 查最新公开资料，其他视图通过同步/增量在有限窗口收敛。若后续需要更实时的非消息提示，应以独立能力重新评估，而不是把旧的单 Router 重新引入。

### D10：客户端 v5 以单 SPA、单一正式缓存和扩展消息注册表承载全部功能

Web/Electron 继续使用现有 React/TypeScript/Vite、shadcn/ui、Tailwind、TanStack Query、Zustand、Electron 安全边界，不引入第二套 UI/表单/缓存/状态库。v5 WS 事件、HTTP 历史/读取和 `/v1/sync` v5 的正式实体必须合并到同一权威缓存；发送待发只以 `client_msg_id`/`message_id` 关联，接受后按真实阶段更新。新增资料/联系人/群/会话/通知/搜索/流式页面使用同一路由和 feature-first 结构；设计合同、主题 token、键盘/焦点、ARIA、对比度、reduced-motion 和真实空/错误/加载态继续生效。

消息渲染采用可扩展类型注册表：已知基线类型有明确 composer/renderer，位置/卡片/合并/引用/语音/视频/文件等都有真实交互与降级；未知/自定义类型保留可读回退而不是丢弃。媒体录制/选择/播放/上传使用真实浏览器/Electron 权限和设备错误，不伪造成功。搜索界面只显示受权结果并可定位会话/上下文；流式消息显示确认片段/结束/重连恢复；群/联系人/会话管理暴露真实角色、审批、禁言、置顶/免打扰、清除/删除等状态。客户端与服务端必须同时实现唯一最终协议，不能以旧版本 Web/后端作为最终证据。

### D11：数据 schema 直接按最终形态迁移

所有 DDL 都是各服务独立迁移，无外键，直接建立唯一最终 schema：Identity 增加用户资料/设置/角色/命令/配置表；Collaboration 扩展 `room_members`、`rooms`、关系/群/消息/会话字段并增加入群申请、搜索投影/队列、流式终态/墓碑等表；Files 增加对象上传会话/分片所需表或列；Notifications 新建独立数据库、runtime/migrator 角色和迁移。不得修改已应用的历史迁移文件。

不定义旧数据回填、旧消息行兼容、旧内容类型/旧同步历史迁移或双版本 schema 任务；最终 schema 的默认值、约束和负向测试只验证当前最终契约。迁移/发布/失败停止/恢复策略按阶段验收计划执行；需要清空本地库、合并迁移或切换 live 时先向用户确认。

## Risks / Trade-offs

- [全量范围过大、依赖关系多] → 按 capability 分阶段冻结契约/验收和证据；Phase 0 对账现有未完成变更；不把路线图当成实现完成，不用某一能力的通过替代其他能力。
- [单版本边界] → 客户端/服务端/测试只按唯一最终契约实现和验证；旧版本代码/断言直接替换或删除，旧证据只作档案；不保留兼容分支或旧版本拒绝/迁移特例。
- [消息处置分类改变主链假设] → 以 OpenIM Options 的真实组合建立分类表并做矩阵测试；更新被扩展的主链规格；所有分类都不能静默丢消息或重号；只对明确非历史消息取消持久化承诺。
- [离线推送与在线/消息热链解耦不足或丢失] → 离线意图 durable、Notifications 独立消费/重试、投递前重新校验权限与设置；Push 故障可重试/重放；供应商失败标 blocked 而不是 mock。
- [搜索索引延迟或泄露已删/撤回内容] → 索引只在持久化后从持久任务构建；查询时按权威权限/清除/销毁过滤；可重建、可观测；不允许用搜索作为写入前置条件。
- [流式终态/临时状态丢失] → 终态写入可重试持久任务，Redis 持久化作为缓存前提；超时恢复和重启验收；不引入通用消息编辑后门。
- [更严格隐私与 OpenIM 宽松默认冲突] → 默认保留更严格规则，差异列入设计与验收；需要放宽时由用户确认，不能暗中扩大可见性。
- [供应商凭据、真实移动端或真实媒体设备不可用] → 实现真实适配但将缺少外部条件的验收项明确 blocked；禁止 mock/固定成功；不把 Windows Electron 预览宣称为移动端完成。
- [历史文档与旧证据] → 旧 change/实现/证据只作档案，不作为当前兼容、实现或验收要求；当前版本验收必须是唯一最终契约的新证据；不影响未授权提交/归档。
- [多服务新数据库/NATS 资源和运维复杂度] → 明确角色/连接池/资源上限、健康检查、告警/指标和回放 runbook；新增服务和流必须进入真实依赖检查与失败矩阵，不能空壳。
- [PostgreSQL 搜索索引和 64 KiB 消息上限的压力] → 真实语料/索引、EXPLAIN 和 P99/容量预算；必要时用可重建投影/分段存储，不能以无限大消息或内存临时方案过关。

## Migration Plan

1. **Phase 0（旧版本清理与基线）**：只读检查旧实现/旧规范/旧证据并标记归档；删除或替换旧协议/同步/指纹/事件/兼容测试分支，记录当前最终版本的契约与数据基线；历史 change 不再作为兼容前置，也不把历史任务静默勾完成。
2. **最终 schema 迁移**：按服务建立当前最终迁移，在本机/验收环境先备份并执行；验证约束、无外键和 runtime/migrator 权限。不执行旧数据回填/旧行兼容/旧 token 迁移；需要清空本地库、合并迁移或切换 live 时先确认。
3. **Notifications 与 NATS**：建立 Notifications 数据库/runtime/migrator、服务入口/健康检查、消息推送所需 NATS 用户/ACL、离线意图流/消费者和 setup/运行脚本；真实供应商配置与凭据作为外部前置。
4. **唯一最终协议交付**：在同一窗口交付唯一最终 Gateway/服务/客户端与测试，不保留旧版本分支或旧 token 处理；完成核心消息、在线状态、流式、离线意图和同步的全链路验收。内部消息事件只按最终 schema 生产/消费，不丢失已接受消息。
5. **按 capability 逐阶段应用**：Identity/资料与状态、联系人、群、会话、消息扩展/搜索/流、Notifications/离线、Files/object、客户端 UI；每个阶段先冻结该阶段端点/DDL/事件/UI 细节与验收计划，再实现、自测、缺陷修复和证据。
6. **回滚**：迁移优先回退服务/禁用新增入口或恢复备份；唯一客户端/服务端契约必须整体回退并更新测试，不保留混跑；不得通过删除/覆盖既有数据回滚。恢复操作和证据按阶段验收计划执行；生产回滚不在本变更授权内。

## 阶段契约与验收计划索引

任务 4.1 已冻结 Identity 阶段的端点、字段、权限矩阵、DDL、UI 与真实依赖验收计划，作为后续 4.2-4.10 及相关 11.x UI 实现的前置；任务 5.1 已冻结关系链端点、字段、状态机、权限、迁移与真实依赖验收计划；任务 6.1 已冻结群组端点、字段、角色-权限矩阵、状态机、迁移与真实依赖验收计划；任务 7.1 已冻结会话端点、字段、排序、清除/隐藏/保留策略、0011 迁移计划与验收用例。其他 capability 的契约索引用各自冻结任务补充。索引本身不是实现或验收通过声明。

| capability | 契约与验收计划 | 冻结范围 | 状态 |
|---|---|---|---|
| `openim-identity` | [Identity 契约](../../../docs/engineering/openim-identity-contract.md)、[Identity 验收计划](../../../docs/engineering/openim-identity-acceptance-plan.md) | 用户/资料/设置、多端会话、通知账号与管理等级、在线状态查询/订阅、内部 caller 权限、DDL、UI 和真实依赖验收用例/预算 | 4.1 契约已冻结；4.2 迁移 0003 已实现，并在任务 4.4 的受控备份/恢复验证后应用到本地开发库；4.3 多端会话/受控登出/强制下线/撤销已实现并通过真实 PostgreSQL/Redis 集成自测；4.4 公开资料/批量/账户检查/受权检索/并发更新已实现并通过真实 PostgreSQL/Redis 集成自测（请求体上限 64 KiB）；4.5 全局接收设置/用户命令/客户端配置与隔离/分页已实现并通过真实 PostgreSQL/Redis 集成自测（21/21，含 1/5/10 并发与命令上限）；4.6 系统通知账号/管理等级/内部发送者资格已实现并通过真实 PostgreSQL/Redis 集成自测（25/25，含账户无凭据与交互状态冲突）；4.7 在线状态查询与 Gateway presence 订阅/取消/更新已实现，并通过私有真实 NATS、真实双 Gateway、真实 PostgreSQL/Redis 的端到端自测（含多设备、跨节点更新、断线、会话撤销与重连）；4.8 其他服务资料/设置读取（内部 users/batch 与 users/receive-settings）已实现并通过真实 PostgreSQL/Redis 集成自测（27/27；9.6 后 `auth_integration` 29/29，新增 Notifications caller `sessions/status-batch`、256KiB 边界与强制下线/撤销覆盖）及跨库/资料副本审计；4.9-4.10 与相关 UI 未完成 |
| `openim-relationships` | [关系链契约](../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../docs/engineering/openim-relationships-acceptance-plan.md) | 好友申请/好友/私有备注/黑名单的端点、字段、状态机、权限/隐私、分页与增量游标、迁移（0009）与验收；批量导入仅平台管理员且仅本人；UI 入口映射 | 5.1 契约/验收计划已冻结；5.2 前向迁移 0009 已实现并在本地开发库应用，真实 PG 全量/升级/数据保留/约束/索引/权限/无外键测试通过；5.3 好友申请查询/计数/详情与生命周期已实现，接受/反向收敛写双方 friend insert 日志；5.4 好友列表/指定好友/ID 快照/`isFriend`/增量 changes 已实现，并补齐已有写路径的 friend insert/update/delete（接受、反向、备注、解除好友、拉黑删除好友；block 自身日志已在 5.6 补齐），真实 PG/Identity 快照/分页/失败/重启式应用实例测试通过（完整 contacts 的既有 block 历史用例仍受 live msgtransfer v1/v2 未切换影响）；5.5 私有备注/解除好友既有语义回归、批量导入与批量备注更新已实现，Identity 新增仅 Collaboration caller 的平台管理员 allowlist 窄内部校验，真实跨服务 PG/Identity 覆盖管理员/越权/逐行部分非法/pending 收敛/历史日志与同值无事件；5.6 黑名单读面/分页/指定/全量/增量、block 自身 insert/delete 事件、隐私与原子清理已实现，真实 PG 测试覆盖（含 block/accept/remove/request/unblock 并发）并修复 changes 的 `change_seq` 文本排序缺陷，完整 contacts 既有消息历史用例仍受 live msgtransfer 影响（7 passed/1 failed）；5.8 真实 PG 并发/隐私/会话撤销与响应安全测试已实现，前端关系数据契约已冻结（非 UI 实现）；5.7 真实 Gateway `/v1/sync` v5 关系片段验收已完成（双设备/节点切换/失败/撤销）；REL-PERF-03 的 2MiB/规模仍归 12.4；相关 UI（11.5/11.7/11.13/11.15）未实现；最新完整 contacts 既有消息历史用例仍受 live msgtransfer 影响（8 passed/1 failed） |
| `openim-groups` | [群组契约](../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../docs/engineering/openim-groups-acceptance-plan.md) | 创建/加群申请/成员/角色/禁言/资料/公告策略/退出解散、全量与增量读取、群内成员资料/好友策略、版本/权限/隐私、迁移（0010）与真实依赖验收；标出 G2 扩展项 | 6.1 契约/权限矩阵/状态机/迁移与验收计划已冻结；6.2 迁移 0010 已实现并通过真实 PostgreSQL 迁移/回填/约束/权限/无外键验证，已应用本地开发库（migration_contract 4/4、schema_contract 1/1、既有 18 表计数保持、FK=0）；6.3 群创建/资料查询/修改/扩展策略/HTTP 群列表过滤/真实群头像创建已实现，真实 PG/Identity 新用例 1/1、真实 Files 群头像创建 1/1、既有 avatar 回归 1/1、sync v3 2/2；6.4 入群申请/接受/拒绝/查询/计数与 pending 收敛已实现，真实 PG/Identity 新用例 6/6、完整 group_management 8 passed/2 failed（旧消息 ACK/room_seq）、sync v3 2/2；6.5 成员列表/指定成员/批量/IDs/增量/批量增量/成员资料/群摘要与 member_acl_version 维护已实现，真实 PG/Identity 新用例 4/4、完整 group_management 12 passed/2 failed（同一旧失败）、sync v3 2/2、500 成员分页；6.6 邀请模式/角色与生命周期已实现，真实 PG/Identity 新用例 3/3、完整 group_management 15 passed/2 failed（同一旧失败）、sync v3 2/2；6.7 禁言/公告/群策略及群内成员加好友已实现，真实 PG/Identity 新用例 2/2、定向 contacts 回归 2/2、当前完整 group_management 19 passed/0 failed（6.7 已将两个旧群用例的旧 ACK/room_seq 断言改为当前最终契约）、sync v3 2/2；6.8 成员快照 status/profile_version/成员 epoch 与 Realtime Push/Router fail-closed 已实现，Realtime lib 81/81、真实双 Gateway/Push E2E 1/1、完整 group_management 19/19 回归通过；6.9 唯一最终 `/v1/sync` v5 token、groups/group_members/group_join_requests、group-ids/group-changes 已实现，`sync_v5_integration` 5/5、lib 54/54、group_management 19/19、pin 3/3、Web typecheck/定向 validation 通过；6.10 真实群端到端（头像/Files、邀请与申请审批、角色/禁言、WS v5、消息主链+Push、历史持久化、踢出/退出/转让/解散）已在隔离真实栈通过脚本与 DB 核对；6.11 群权限/隐私/并发负向矩阵已实现，完整 group_management 20/20、scoped fmt/workspace check/目标 clippy 通过；6.4-6.9/6.11 测试在隔离真实 PG/Redis/NATS/Identity 栈执行，6.10 在并行的隔离 Social Moments 完整真实栈执行（live 容器因 WSLService 重启停止，未重启 live）；2.4/2.5 其余最终集合、Web/Electron v5 全量迁移与群管理 UI（11.6/11.13/11.15）未实现 |
| `openim-conversations` | [会话契约](../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../docs/engineering/openim-conversations-acceptance-plan.md) | 按用户会话列表/排序/全量/增量、设置字段、已读/未读/min-max 边界、清除/隐藏/删除、保留销毁、内部 owner/推送候选、0011 迁移与验收；用户状态复用 change log，maxSeq/unread/groupAt 由消息派生 | 7.1 契约与验收计划已冻结；7.2 0011 迁移已实现并通过真实 PG migration_contract 4/4、schema_contract 1/1、备份恢复和隔离库应用验证（列 174→184、迁移 10→11、FK=0、成员默认值完整）；7.3 会话读面已实现并通过真实多设备排序/置顶/分页/owner/update-all/changes 测试（测试环境复用真实 Social Identity/Redis/NATS 与隔离迁移 0011 PG），7.4 PATCH 会话设置已实现：字段/范围/本人/权限/版本冲突、读只读字段拒绝、并发与多端收敛、旧 pin 路由删除与 Web/Main 客户端迁移，真实后端回归与 Web 单测通过；7.5 已读/read-state/Redis 当前序号上界已实现并通过真实多端、回退/越界、并发与失败测试，旧 read 路由删除、Web/Main 已读调用迁移；7.6 清除/隐藏/clear-all/batch 更新已实现并通过真实并发、部分结果与 DB 回滚测试；保留清理、内部推送候选、sync 会话片段及完整 UI 仍属 7.7-7.9/11.7 |
| `openim-messages` | [消息契约](../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../docs/engineering/openim-messages-acceptance-plan.md) | 最终内容类型注册表、Options/处置矩阵、简单/批量/业务通知、结果/时间、读取/已读、撤回/删除/清除、搜索、流式与验收计划 | 8.1 契约/验收计划已冻结（全部 OpenIM 内容 token、11 键选项与内容类覆盖、端点/错误码、搜索/流式最终语义、8 capability 映射）；8.5 已按最终契约实现 `GET /v1/rooms/{room_id}/messages/max-seq` 与 `POST /v1/messages/by-seq`，并复用 7.5 已读目标/read-state，真实 max-seq/by-seq/多设备/成员边界/清除下界测试 5/5；8.4 已按最终契约实现 `GET /v1/messages/send-status`（accepted 来自真实 Redis idempotency 事实、persisted 来自 PostgreSQL、failed 来自真实 worker 终态失败记录并保留 DLQ、not_found；查询不创建幂等键或触发重发）与 `GET /v1/messages/server-time`，真实读面/权限测试 2/2、真实 server+worker 进程 accepted→persisted→room_seq_conflict failed E2E 1/1；8.11 已让 Stream 初始规范信封进入主链创建、真实 worker 持久化（`room_seq=1/version=1`）、幂等与权限一致（真实 server+msgtransfer+msgpersist E2E 1/1）；8.12 已实现 Stream HTTP 追加/读取、连续 start_index 与幂等批次/位置冲突、ended/expired、10 分钟活动 deadline 和 Redis 状态，真实并发/乱序/重复/超时/真实 server 重启恢复 E2E 1/1、unit 60/60；8.14 已实现 Stream 终态任务、PostgreSQL 最终内容/版本/变更日志/搜索任务、completed 读取、Redis 状态丢失恢复和超时/失败重试（真实 server/worker E2E 1/1、真实 PG/Redis/NATS 容器故障协调 E2E 1/1、unit 62/62；见 [任务 8.14 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase8/20261219-message-stream-terminal/REPORT.md)）；8.13 已实现 v5 `stream.chunk`/`stream.completed` 在线帧、Realtime Push/Gateway 严格校验以及真实双 Gateway 多客户端断线 HTTP 恢复（真实 server/workers/Push/双 Gateway + PostgreSQL/Redis/NATS/Identity E2E 1/1；见 [任务 8.13 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase8/20261219-message-stream-ws/REPORT.md)）；8.8 已实现消息搜索投影队列/Worker、重试状态、重建工具与迁移 0012 回填（真实 PG 迁移、worker 重启/重试、重建与计数 E2E；见 [任务 8.8 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase8/20261219-message-search-projection/REPORT.md)）；8.9 已实现 `POST /v1/messages/search` 查询 API、输入校验、游标分页、成员/加入/清除/撤回/黑名单过滤和 `search_unavailable` 错误映射（真实 server/Identity/PostgreSQL/搜索 worker E2E 1/1；见 [任务 8.9 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase8/20261219-message-search-api/REPORT.md)）；8.10 已实现搜索性能预算、折叠 gram GIN 索引、12 个 EXPLAIN 与真实 1/5/10 并发 7,200 次查询/重建时延验证（见 [任务 8.10 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase8/20261219-message-search-performance/REPORT.md)）；8.15 已在真实双 Gateway、4 客户端/2 用户×2 设备流程中覆盖历史、双 Gateway `/v1/sync`、终态后搜索与 chunk/completed 恰一次计数（见 [任务 8.15 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase8/20261219-message-stream-e2e/REPORT.md)）；8.2-8.3、8.6-8.7、8.16-8.18 内容类型/批量/业务通知/删除/选项联动/完整矩阵/规格收口尚未实现；既有 0008 搜索/终态 schema 和 7.6 清除边界是起点；不得把任务 3.9 的部分 E2E 当作 8.2-8.18 通过 |
| `openim-object-files` | [对象/文件契约](../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../docs/engineering/openim-object-files-acceptance-plan.md) | OpenIM object 的分片/表单/签名/完成/访问 URL/重定向/清理，文件身份/上传会话/授权/引用/GC 与既有 Files 回归 | 10.1 契约/验收计划已冻结（third.proto RPC 最终映射、purpose 限制/分片计算、24h 会话、10min upload/30s access URL、Files owner 与 MinIO 字节事实、完整错误码/权限/消息引用场景）；10.2 已实现 `0003_object_upload_sessions.sql` 上传会话迁移（15 列/9 CHECK/2 UNIQUE/GC 索引/runtime 仅 DML；真实 PG migration_contract 3/3、schema_contract 1/1，既有 files/references 行保持）；10.3 已实现 multipart/form 对象上传、签名、上传状态/取消、access URL 与 302 redirect（真实 MinIO + Identity/PostgreSQL HTTP E2E；对象集成 7/7、HTTP 1/1）；10.4 已实现过期上传会话 GC/孤儿清理、真实 Files/MinIO/Identity 对象访问授权与 URL TTL、真实 Identity 会话撤销拒绝、真实 Collaboration 消息/成员移除/撤回 grant 拒绝与 Files access-url/redirect（session cleanup 2/2、授权 2/2、授权 HTTP 1/1、Collaboration 对象授权 1/1；消息删除/清除/销毁接口与对应场景未实现）；10.5 已把 `voice`/`video` 接入消息文件类型与 Files `message` reserve（真实 Identity/PG/Redis/NATS/Files/MinIO + 真实 msgtransfer/msgpersist/outbox/Files worker 分阶段 E2E；image/voice/video/file 各 2 条并发接受、预持久化 verify 503 保持引用、Redis 读穿 grant/内容读取、outbox 确认、逐消息撤回释放且其他引用保留；Files 消息附件 reserve 集成 1/1；files unit 30/30、collaboration unit 54/54）；10.6 已在全新隔离 Files/Collaboration 数据库与空 NATS 流上通过 Files 全量回归（unit 30/30、integration 32/32，覆盖上传/授权/verify/GC/引用/NATS 事件/Sticker 收藏）及当前 Collaboration 房间头像、Sticker 来源、文件消息真实回归（avatar 2/2、object grant 1/1、真实 worker Outbox E2E 2/2，另复用 10.5 文件消息分阶段 E2E）；旧同步 ACK 套件未作为当前通过证据；10.7 已以宿主机协调器真实停止/启动隔离 MinIO 容器，完成停机/恢复故障矩阵、上传取消/过期清理与 9 个未授权/未认证请求全拒（`unauthorized_successes=0`），新增默认 ignored 的真实协调测试 1/1，并定向回归 object upload/authorization/session cleanup/GC 等 19/19（完整 OBJ-FAULT-01 其他维度、性能/并发/EXPLAIN 与最终独立验收仍未完成）；未新建第二服务或对象事实源 |
| `openim-notifications` | [通知契约](../../../docs/engineering/openim-notifications-contract.md)、[通知验收计划](../../../docs/engineering/openim-notifications-acceptance-plan.md) | 独立 Notifications 边界/数据库、push token/角标、离线意图 JetStream/ACL/ownership、权限复核（会话/接收/消息/在线）、真实 FCM/GeTui/JPush、任务/重试/DLQ/重放与验收 | 9.1 契约/验收计划已冻结（服务边界、push_tokens/push_device_states/intents/tasks/attempts/dead_letters 迁移计划、离线意图信封/流/consumer/ACL/owner、令牌/角标 API、调用前复核链、provider 配置/支持矩阵/结果分类、默认重试/DLQ/重放和完整错误码/验收场景）；9.2 已实现服务 scaffold/独立数据库/角色、真实 PostgreSQL/NATS 启动与迁移、required `notifications_schema` 就绪探针（见 [任务 9.2 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-scaffold/REPORT.md)）；9.3 已实现 `SYNCWAVE_NOTIFICATION_INTENTS`/`SYNCWAVE_NOTIFICATION_DLQ` 流、`notification-intent-<shard>` durable consumer、NATS ACL、`nats_p1_setup` 与 server/worker 启动/readiness 校验、`notifications-worker` Redis 分片所有权键（见 [任务 9.3 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-intent-ownership/REPORT.md)）；9.4 已实现 Realtime Push 持久离线意图生产、确定性幂等键、失败重试/DLQ/重放（见 [任务 9.4 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-push-offline-intents/REPORT.md)）；9.5 已实现离线意图消费、持久任务/幂等状态机、调用前复核与 DLQ（见 [任务 9.5 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-intent-processing/REPORT.md)）；9.6 已实现公开设备 token/角标 API、Identity 会话批量状态与 worker 会话复核（见 [任务 9.6 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-token-badge/REPORT.md)）；9.7 已实现 FCM/GeTui/JPush 配置校验、HTTP 适配器、响应分类与启用 provider 新任务过滤（见 [任务 9.7 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-providers/REPORT.md)；真实供应商成功路径缺凭据时 blocked）；9.8 已实现 provider 任务派发/attempt/退避/终态/DLQ/受信重放与 ops 统计（见 [任务 9.8 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-task-retry/REPORT.md)）；9.9 已通过真实隔离 125 栈故障 E2E 验证 provider 不可用/retry_wait 积压时消息接受、room_seq、持久化与在线 Push 仍通过（见 [任务 9.9 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-decoupling/REPORT.md)）；9.10 因环境缺少真实 FCM/GeTui/JPush 凭据与目标设备，按任务允许的 blocked 路径收尾（不是真实送达通过；见 [任务 9.10 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-real-delivery/REPORT.md)）；9.11 已完成 Notifications 运维手册、配置/密钥模板、NATS setup 幂等与重启/消费者恢复验证（任务范围；见 [任务 9.11 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-operations/REPORT.md)）；依赖 Identity/Collaboration/Realtime 的新增内部接口已随 9.5/9.6 增加并经真实 E2E 验证 |
| `openim-client` | [客户端契约](../../../docs/engineering/openim-client-contract.md)、[客户端验收计划](../../../docs/engineering/openim-client-acceptance-plan.md) | Electron/React 单 SPA 的路由/页面、TanStack Query 唯一正式缓存与 Zustand 本地状态、消息注册表/媒体/流式、搜索/通知设置/在线/同步、无障碍、Electron 安全与真实打包验收 | 11.1 契约/验收计划已冻结（HashRouter 路由/页面清单、唯一 Query/本地 IndexedDB 边界、消息类型/媒体/流式/通知/搜索/同步/待发阶段、a11y/安全/打包、禁止第二套 UI/缓存或 mock 数据）；11.2 参考 Web/Electron 的 WS v5、`/v1/sync` v5、消息结果与正式缓存合并已完成真实依赖/打包 E2E 自测（[任务 11.2 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase11/20261219-ws5-sync-cache/REPORT.md)）；11.3-11.15 的真实页面/媒体权限/搜索/流式/通知/性能/打包 E2E 与独立验收尚未实现；现有 S6/G2/Files/Stickers/Moments 仅作回归基线 |

## 验收与外部前置

- 每个 capability 的验收计划在 Apply 前按现有 `docs/engineering/acceptance-standard.md` 和项目开发规范补全；至少覆盖真实 PostgreSQL/Redis/NATS JetStream/MinIO/Identity/Files/Gateway/Notifications、v5 WS 与 `/v1/sync`、权限/隐私、并发/幂等、重启/断连/DLQ/重放、迁移和多端收敛。
- 任务 12.1（2026-12-19）已完成八类 capability 验收计划审计：当前 **44 个 Requirement / 133 个 Scenario** 均有计划覆盖，八份计划均有 Apply 前冻结记录；阶段门槛、capability 内故障/恢复、并发/规模预算、blocked 规则与证据路径均在计划中定位，跨服务故障矩阵统一由任务 12.3 执行。审计不修改冻结计划，不替代 capability 实现或最终独立验收；详见 [任务 12.1 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase12/20261219-acceptance-plans/REPORT.md)。本轮结束时 OpenSpec 进度为 **83/126**（task_id=115 done=true）。
- 任务 11.2（2026-12-19）已完成参考 Web/Electron 的 WS v5、`/v1/sync` v5、消息结果与正式缓存合并的真实依赖自测：隔离 128 栈 + 当前打包 Electron 通过 19 个 E2E 文件/25 个测试（18 个真实后端文件/24 个测试；1 个本地协议 fixture），类型检查与 Web 单测 123/123 通过；完整 CLI-* UI、无障碍/性能和最终独立验收仍归 11.3-11.15，旧版本清理归 2.6/2.7/11.16。详见 [任务 11.2 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase11/20261219-ws5-sync-cache/REPORT.md)。本轮结束时 OpenSpec 进度为 **84/126**（task_id=100 done=true）。
- 任务 2.3（2026-12-19）已完成 WS v5 客户端 `message.send` metadata 与认证设备平台到 Collaboration 的转发、严格字段解析和真实双 Gateway 标准 WS 客户端验证：full/minimal metadata、accepted/created、room_seq 1→2、online-only ephemeral、撤回 updated、协议 1008 与语义 invalid_request 连接保留；Realtime lib 98/98、Collaboration lib 70/70。流式/presence 继续由既有 8.13/8.15/4.7 真实双 Gateway 证据覆盖；未改参考 Web/Electron 或 `/v1/sync`，详见 [任务 2.3 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase2/20261219-ws-v5-frame-dispatch/REPORT.md)。本轮结束时 OpenSpec 进度为 **85/126**（task_id=10 done=true）。
- 任务 2.6（2026-12-19）已完成参考 Web/Electron 与 Gateway 协议解析器的当前最终 v5 收口：删除旧版本握手/帧专用拒绝向量、`message.persisted`/旧版本解析器测试分支，以及参考客户端旧本地 ACK 与缺失 `contentType` 的兼容迁移；保留通用非当前版本/非法输入拒绝。Web typecheck exit 0、Web 单测 123/123、Node v5 契约 3/3、Realtime lib 98/98、Rustfmt 与真实服务构建通过；真实隔离 130 栈双 Gateway 当前协议集成 2/2。既有的 11.2 打包 Electron 仅作 Main 协议 fixture 补充回归（1/1），不作为当前包最终验收。任务 2.7 的同步测试/验收清理见下一条；11.16 的最终客户端入口清理仍未完成。详见 [任务 2.6 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase2/20261219-ws-v5-final-parser-cleanup/REPORT.md)。本轮结束时 OpenSpec 进度为 **86/126**（task_id=13 done=true）。
- 任务 2.7（2026-12-19）已完成协议/同步测试与验收计划的当前最终契约清理：Web 同步/协议单测、聊天/Sticker E2E 断言与 Realtime BFF sync 测试改用 v5/通用非当前输入，删除 v2/v3/v4 token 与旧 ACK/待发迁移断言；Identity/Conversations/Message pipeline 验收计划中的旧 v4 token、v3/v4 拒绝与旧本地迁移测试要求已更新。真实隔离 131 栈双 Gateway E2E **2/2** 覆盖发送接受、序号、持久化、推送和 `/v1/sync` v5 两轮；PostgreSQL 核对 2 条消息（seq 1..2、1 条撤回）与 `rooms.last_seq=2`。Web typecheck、Web 单测 123/123、Realtime lib 98/98、Rustfmt 通过。未改生产代码/迁移，服务二进制哈希与任务 2.6 一致；详见 [任务 2.7 REPORT](../../../docs/engineering/evidence/openim-im-parity/phase2/20261219-sync-final-contract/REPORT.md)。本轮结束时 OpenSpec 进度为 **87/126**（task_id=14 done=true）。
- 核心热点和规模场景沿用并扩展既有消息主链预算：真实群/多设备、500 成员群与 500 在线设备、50 发送者持续 10 分钟的发送/推送/持久化/同步/搜索压力，消息类型/选项矩阵和重复/冲突/ACK 丢失；新增会话、联系人、群、通知和文件接口按普通/核心接口的真实调用量、1/5/10 并发档及 1/5/10 分钟窗口形成逐阶段 P50/P95/P99、成功率和资源/SQL 证据。具体定量门槛在每阶段冻结的验收计划中给出，不得低于当前标准。
- 离线供应商（FCM/GeTui/JPush 等）使用可用真实凭据和目标设备验证；没有凭据、真实目标设备或外部网络条件的项标为 `blocked`，不以 mock/假成功补位。媒体录制、摄像头/麦克风权限、通知权限和真实打包 Electron 在 Windows 预览环境按真实设备/权限路径验证，缺少设备条件的项同样标 blocked。
- 每个阶段产生绑定被测 revision、环境、命令、退出码、fixture、输出和观察窗口的证据；最终由未参与实现的新独立 Agent 复核并给出 `passed/failed/blocked`。既有的 `im-openim-message-pipeline` 证据在其范围外不能替代本变更；消息主链在 v5 下必须重跑受影响验收。
