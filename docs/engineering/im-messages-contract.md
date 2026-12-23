# 同频消息能力契约（任务 8.1）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。对应 [tasks](../../openspec/changes/im-core-capabilities/tasks.md) 8.1；配套 [消息验收计划](im-messages-acceptance-plan.md)、[消息 Options 与处置契约](im-message-options-disposition-contract.md)、[消息主链验收计划](im-message-pipeline-acceptance-plan.md)、[WS v5 契约](im-ws-v5-protocol-contract.md) 和 [OpenSpec im-messages](../../openspec/changes/im-core-capabilities/specs/im-messages/spec.md)。

状态：**任务 8.1 完成**：消息内容类型注册表、Options/处置矩阵、操作端点、搜索契约、流式契约和验收计划首次冻结。**任务 8.2 的全部注册内容类型、voice/video 媒体校验与 private_chat 服务端派生已实现；任务 8.3 的简单发送、批量发送、业务通知、通知副本与策略幂等已实现；任务 8.4 的发送结果与服务器时间、8.5 的消息读取/最大序号端点、8.6 的用户/物理删除与清除联动、8.7 的 Redis/PG 读穿、文件授权与 Sticker 来源一致性、8.8 的搜索投影队列/worker/重建工具/迁移回填、8.9 的搜索查询 API/权限/分页/错误映射、8.10 的搜索性能预算/折叠 gram GIN 索引/重建时延、8.11 的 Stream 初始创建、8.12 的 Stream 片段状态与 HTTP 追加/读取、8.13 的 WS `stream.chunk`/`stream.completed` 在线帧、8.14 的 Stream 终态持久任务/PostgreSQL 终态内容/版本/变更日志/搜索任务/completed、8.15 的流式多客户端端到端/历史/同步/搜索验证、8.16 的消息选项到 Push/会话/Notifications 真实传播已实现**；**8.17-8.18 的消息实现尚未完成**；本文件不是整体实现完成或验收通过声明。当前实现接受全部注册用户消息类型、任务 8.11–8.15 的流式入口/状态/终态/端到端；8.2 的媒体元数据/时长校验和 `private_chat` 服务端派生已完成。完整 8.17 矩阵与 8.18 最终契约（含搜索 allowlist 收口）仍未执行。任务 3.9 的部分选项/内容 E2E、任务 8.1 的文档检查都不替代 8.2-8.18 的真实验证。

**8.2 首次切片状态（2026-12-19，实施中记录；当前已完成，见下）**：已完成 `at_text`、`merge`、`card`、`location`、`quote`、`advanced_text`、`markdown`、`custom_not_trigger_conversation`、`custom_online_only`、`reaction_modifier`、`reaction_deleter`、`typing`、`business_notification` 的内容校验与 Options 分类（普通用户路径拒绝业务通知）；56 例客户端/选项矩阵（含新增 4 类×8 组合）已通过 Rust 单元测试。真实 namespace 145 的当时工作树 E2E 覆盖 15 条消息（13 持久、2 Ephemeral；含 `custom`/`stream`、幂等重试与 `message_conflict`），13 条 PostgreSQL 行和 B 未读 10 已核对。当轮剩余项（voice/video 媒体校验、`private_chat` 服务端派生）已由后续完成切片补齐；Files 类与全部 21 个注册类型的类型错误/超 64 KiB 已在 文件类型与负向矩阵切片 当轮栈验证，`business_notification` 的真实发送/副本由已完成的任务 8.3 验证。首次切片记录见 任务 8.2 工作记录。

**8.2 完成状态（2026-12-19，已勾选）**：voice/video 最终内容仍为规范单键 `{"file_id":"<snowflake>"}`；Files 在真实上传探针中按字节识别音频/视频容器并写入 `duration_ms`（WAV/MP3/Ogg/M4A/AMR/FLAC、MP4/WebM），message `voice`/`video` reserve 拒绝非对应容器、缺少时长、非 owner 或错误目的的文件；`at_text` 及全部新内容类的真实发送/持久化/历史/错误矩阵、Files 全类型和 24 例真实 Options/private_chat 矩阵、幂等/冲突指纹已由独立 151 栈 E2E 验证，详见 任务 8.2 完成报告。服务端不执行媒体转码，只接受已验证容器与时长、无需转码即可播放的格式；不支持/无法探测时长的对象由 Files reserve 拒绝。搜索 allowlist 扩展与 8.17 长窗口/全部类型规模矩阵仍归 8.17/8.18，不在 8.2 勾选范围。

**8.3 完成状态（2026-12-19，已勾选）**：简单发送复用既有接受/幂等/序号/持久化主链；批量发送实现请求级 1..100/唯一键/未知字段/8 MiB 校验、逐项接受与部分失败；业务通知实现平台管理员 + Identity 通知账号资格、真实 sender 身份、无好友 direct/active group 目标、reliability 1/2、`send_msg` 原通知与普通副本规则以及策略幂等。真实 namespace 147 E2E 验证 send_msg×reliability 四组合、11 项负向无副作用、真实 WS/历史/PostgreSQL（5 行）、2 个普通副本、无好友/非成员权限、简单发送和批量 3 accepted/5 failed；详见 任务 8.3 REPORT。边界：业务通知 `offline_push=false`，Notifications provider 属 9.x；Identity 无用户 disabled 状态；通知原消息与副本均以 messages 行保存，UI/列表分叉与完整矩阵归 11.3/8.17。

**8.6 完成状态（2026-12-19，已勾选）**：新增 `0021_message_user_deletions.sql`（并行 RTC 迁移占用 0020 后取下一可用版本）创建无外键 `message_user_deletions` 用户级事实表；`POST /v1/rooms/{room_id}/messages/delete` 在 active 成员与房间锁内校验 1..200 个唯一目标，仅移除调用者视图并写入用户事实和 `conversation.changed`；`POST /v1/admin/messages/physical-delete` 与 `physical-delete-by-seq` 仅平台管理员可用，擦除内容、对 `messages.version/room_events/change_cursor` 写入墓碑版本、加入 search delete 任务并经 Outbox 释放 Files 引用。history、by-seq、after_change、搜索、会话最新/未读、`/v1/sync` 会话与房间页、read-state 均按用户删除和/或墓碑过滤；成功响应为 `{"room_id":"<snowflake>","deleted_count":N,"changed":bool}`，缺失/跨房间目标返回 `404 message_not_found`，非 active 成员返回 `403 not_room_member`，物理删除非管理员返回 `403 message_delete_forbidden`。真实隔离 149 栈（PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17；Identity 3/Collaboration 20/Files 4/Notifications 3 个已应用迁移；搜索 Worker 与 Files Worker 真实运行）E2E 通过：双设备、历史/by-seq/搜索/read-state/公开 `/v1/sync`/conversation changes 收敛，跨房间/越权/不存在目标无部分写入，重复用户/物理删除幂等，按 ID/按 seq 的并发物理删除仅产生一次墓碑与事件，Files worker 真实删除引用，搜索 delete 任务清空，clear/clear-all 后搜索不复活；撤回路径同时确认 search delete 任务/投影清理。详见 任务 8.6 REPORT。边界：8.7 已实现 Redis/缓存读穿、文件授权、Sticker 来源与推送资格删除过滤（见下）；WS 墓碑实时传播、8.2 媒体/选项缺口与 8.17/8.18 矩阵仍未覆盖。

**8.7 完成状态（2026-12-19，已勾选）**：用户删除事实已接入全部剩余读穿边界：file-grants 的 message 上下文以 `EXISTS(message_user_deletions)` 返回拒绝（且 PG 行存在时不会回退到 Redis 缓存），Sticker 来源在 PG 行与 Redis pending 缓存两条路径都检查 `GREATEST(join_seq,min_seq)` 与用户删除，`message_stream` GET/append 拒绝用户删除消息，push-eligibility 以 `message_not_visible` 拒绝、fanout-candidates 排除用户删除成员。物理删除保持 recalled 墓碑/版本、`room_events`、搜索 delete 任务、Files 引用释放与 Sync 墓碑元数据；真实隔离 150 栈（15 个容器；PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17；Collaboration 21 个迁移；Identity 3/Files 4/Notifications 库 3）E2E 退出 0：B 用户删除/clear 后 file-grants 0、C 仍为 1，Files access-url/redirect 无 grant 404、C 的新 grant 200/302，Sticker 来源对 B 403、C 200；物理删除后 A/C grant 0、Sticker 来源 403、stream 404、C 的 `/v1/sync` conversation/rooms 最新消息为 `textTomb` 墓碑（content 空、recalled_by/version 正确），Files 引用与 Outbox 释放正确。msgpersist 停止时 pending image/sticker 仅存 Redis 缓存：C 可见并获得缓存 grant，B 在第二次 clear 后缓存 grant 0、Sticker 来源 403；20 路 B/C 并发 grant 读全部 B=0/C=1；msgpersist 恢复后消息落 PG，B 仍不可见、C 可见，B 的 `/v1/sync` 最新消息仍为 null。详见 任务 8.7 REPORT。边界：短 TTL 内已签发的 Files grant/URL 仍按既有契约不续期（不能追溯撤销）；WS 墓碑实时传播、8.2 媒体/选项缺口、8.17/8.18 矩阵与 11.x UI 未完成。

**7.7 后续状态（2026-12-19）**：会话保留/销毁清理 Worker 已实现（见 任务 7.7 REPORT），按真实到期推进每用户 `min_seq`；本契约 8.9 搜索查询的 `min_seq` 与当前 active 成员过滤已在 7.7 真实用例中验证。用户删除/物理删除已由 8.6 实现（见上），8.7 已完成 Redis/缓存读穿与文件/Sticker/push 读取一致性；销毁/WS 墓碑传播仍归 8.18 与后续 UI 收口。

**8.4 实现状态（2026-12-19）**：`GET /v1/messages/send-status` 与 `GET /v1/messages/server-time` 已按本契约实现。查询只读真实 PostgreSQL `messages`、Redis accepted idempotency 事实和 worker 终态失败记录；不创建幂等键、不触发重发。生产 transfer/persist worker 在已解码的终态冲突进入 DLQ 前写入真实失败状态（保留持久 DLQ 失败载荷并原子移除 accepted 读穿标记）；`persisted` 带真实 `room_seq/message_version`。真实读面/权限集成测试 2/2、真实 server+worker 进程 accepted→persisted→`room_seq_conflict` failed E2E 1/1；详见 任务 8.4 REPORT。

**8.11 实现状态（2026-12-19）**：`stream` 内容类型已可经正常消息主链创建：初始 `content` 必须是规范 JSON 流式信封 `{type,content,packets,end}`，其中 `packets` 为空、`end=false`、无客户端 `deadline`；`type` 为 1..64 字节内容 token，整段内容不超过 64 KiB。Options 分类强制历史/持久化并拒绝 `stream+is_online_only`；初始消息按普通主链写入真实 `messages`（获得 `room_seq`）与 `message_search_tasks`，并受相同幂等指纹、冲突和 active 成员权限约束。真实 server+msgtransfer+msgpersist 进程 E2E 1/1、Collaboration unit 55/55；追加/读取/Redis 流状态与终态（8.12/8.14）以及 WS `stream.chunk`/`stream.completed`（8.13）已在后续任务实现。详见 任务 8.11 REPORT。

**8.12 实现状态（2026-12-19）**：`POST /v1/messages/{message_id}/stream/append` 与 `GET /v1/messages/{message_id}/stream` 已实现。持久化后的 `stream` 消息在首次操作时从真实 PostgreSQL 行惰性建立 Redis 状态（`syncwave:message:stream:{message_id}`，包含初始 type/content、已提交 packets、批次历史、next_index、end_received、deadline、base message version）；未持久化但已有 accepted marker 的消息返回 503 `message_pending_persistence`。追加由真实 sender 在 active 成员/可见性检查后执行乐观 CAS：支持连续 `start_index`、同请求幂等 no-op、范围/内容/end 冲突 `stream_position_conflict`、ended/expired 拒绝、每批 256 项/≤64 KiB/最终信封 ≤64 KiB 限制；成功追加将活动 deadline 刷新为 10 分钟。读取仅允许 active 成员，返回 `message_id/room_id/room_seq/sender_id/client_msg_id/start_index/next_index/packets/end_received/completed/deadline_at/room_acl_version`（未 completed 时省略 `message_version/change_cursor`，completed 当前保持 false，终态由 8.14 更新）。状态在 Redis 中跨真实 Collaboration server 重启保持；`end=true` 或超时只设置/暴露 `end_received`，不写入 `message_stream_terminal_tasks`、不修改 PostgreSQL 终态内容或版本（8.14 负责），WS 帧由后续 8.13 实现。真实并发/乱序/重复/超时/重启 E2E 1/1、Collaboration unit 60/60；详见 任务 8.12 REPORT。

**8.13 实现状态（2026-12-19）**：v5 在线流式帧已接入唯一最终连接路径。`POST /v1/messages/{id}/stream/append` 成功 CAS 后向 Push stage 发布 `stream.chunk`（按服务端当前可见成员广播，包含发送者；帧无 metadata、不按 sender_sync 过滤）；`collaboration-stream-terminal` 在 PostgreSQL 终态事务提交后发布 `stream.completed`（最终规范信封/版本/change_cursor/metadata/time，仅此时可显示完成）；NATS 发布失败仅记录并可由 HTTP stream/历史/同步恢复，不改变持久化提交结果。`realtime-push` 解码并校验两种内部事件，按 `room_seq` 可见成员投递，完成帧在 server metadata 上应用 `is_sender_sync`；Gateway `NodeDelivery` 允许且严格校验两种 v5 帧，未改变现有 room subscription 协议（没有新增客户端命令或订阅帧）。真实 server+msgtransfer+msgpersist+stream-terminal+realtime-push+双 Gateway + PostgreSQL/Redis/NATS/Identity E2E `message_stream_ws_e2e` 1/1（9.14s，4 客户端/2 用户×2 设备，A2 断开 Gateway B 后对 Gateway A 重连，通过 HTTP GET 补齐离线 chunk，随后继续接收 live chunk 与终态帧；end 后未启动终态 worker 时无 stream.completed，启动 worker 后终态帧与 PG 最终内容/version=2/room_events change_cursor/HTTP completed 一致）；Realtime unit 85/85、Collaboration unit 62/62、8.14 正常/故障 E2E 1/1 及 8.12 状态 E2E 1/1 回归。只覆盖 MSG-STREAM 的在线/重连/终态帧子集；8.15 的完整多客户端/历史/同步/搜索/无重复丢失矩阵仍待后续。详见 任务 8.13 REPORT。

**8.16 实现状态（2026-12-19）**：消息选项到 Push、会话和 Notifications 的当前最终联动已通过真实隔离栈 E2E 验证（任务 8.16 REPORT）：HTTP 发送 enter/transfer/persist 后，默认/not_offline_push 消息从真实 Gateway WebSocket 得到 `message.created`（11 键 Options 逐个核对），online-only 得到 `message.ephemeral` 且无 `room_seq`；默认与 not_offline_push 持久化并增加会话 unread/history，online-only 不持久化、不增加 unread；默认消息生成真实 Notifications fanout/intent/task，not_offline_push 与 online-only 均不生成；`offline_push_info` 字段到达 intent，`ios_badge_count` 不进入推送 payload。C 注册了 active JPush token 但因会话 `recv_msg_opt=1` 被排除，D 在真实 Gateway 在线但无 push token，仅 B 获得通知任务；provider 启用为 JPush 本地不可达测试端点，不宣称真实供应商送达。完整 8.2/8.18 内容类型/选项矩阵仍待，未新增生产代码或迁移。

**8.5 实现状态（2026-12-18）**：`GET /v1/rooms/{room_id}/messages/max-seq` 与 `POST /v1/messages/by-seq` 已按本契约实现；消息级/会话级/设置序号已读继续复用 7.5 的 `PUT /v1/conversations/{room_id}/read` 与 `GET /v1/conversations/{room_id}/read-state`，不在 8.5 新造第二套已读接口。真实 `conversation_read_integration`（max-seq Redis 上界/缺失失败、by-seq 持久结果/omitted、成员边界、多设备读态、群消息已读、清除下界和 other-member 隔离）5/5，pin 4/4、sync v5 5/5；8.2、8.17-8.18 仍未实现（8.6/8.7 已完成用户/物理删除、读穿与文件/Sticker 过滤；8.16 已于 2026-12-19 完成，8.8、8.9、8.10、8.13 与 8.15 已实现）。详见 任务 8.5 REPORT。

Syncwave 在线传输使用内容类型字符串。

## 1. 边界与不变量

- Collaboration 拥有消息、消息选项、会话、搜索投影/任务和流式终态；`collaboration-msgtransfer`（序号/推送前处置）和 `collaboration-msgpersist`（异步 PostgreSQL 持久化）继续承担既有主链职责。Realtime 只负责在线 Gateway/Push，Files 拥有对象和引用，Notifications 拥有推送令牌/离线任务；消息服务不跨库写这些服务的数据。
- 发送接受只以持久 NATS JetStream 接受为成功；`message.accepted` 不含 `room_seq`、不表示已持久化/已消费/已离线送达。历史/搜索/同步只读取真实持久化结果；Redis 只承担序号/缓存/在线和流式活动状态，不是最终事实源。
- 消息内容统一 UTF-8，单条最终 `content` 不超过 **65,536 字节**（现有 0008 约束）；元数据上限沿用 WS v5 契约。对象字节、长期对象 URL、Base64 附件不得进入消息内容；媒体/文件消息只保存 Files 身份和受控元数据。
- 所有消息读、拉取、搜索、删除、流式追加和终态更新都必须按调用者当前 active 成员、加入边界、群/会话权限、撤回/删除/清除/销毁和黑名单边界执行；失败返回稳定错误，不伪造空成功、0 序号或假已读。
- 搜索只查询已持久化消息；已接受未持久化、等待流式终态、未授权、已撤回/删除/清除/销毁或索引失败的消息不得伪装为正常搜索结果。流式终态只有 PostgreSQL 提交成功后才算完成。
- 撤回、已读和系统通知由各自的服务端命令或事件处理。客户端不能提交内部消息类型或绕过授权。
- 未在注册表中的 token 在本服务版本返回 `invalid_content_type`；`custom` 是应用自定义载荷的入口。客户端收到未来服务端的新 token 时必须保留原值和可读降级，不能丢弃或改写成另一种类型。

## 2. 内容类型注册表

Token 规则沿用 WS v5：1..64 字节、`[A-Za-z0-9_.:/+-]`、大小写敏感。`typing`、`stream` 是保留语义 token；数值型 token 不注册、不发送、不接受。当前已实现的 `text/plain|image|voice|video|file|sticker|custom` 保留为最终 token，8.2 不得改名；新增类型使用下表的最终 token。`voice`/`video` 的消息内容仍是规范 `{"file_id":"<snowflake>"}` 的单文件引用（任务 10.5）；8.2 已补齐 Files 侧真实容器识别、`duration_ms` 元数据和 message `voice`/`video` reserve 校验（见 §2.3、[Files 契约](im-object-files-contract.md)）。服务端不执行转码，只接受已验证容器与时长、无需服务端转码即可播放的格式；无法解析时长或容器不匹配的对象不得作为 `voice`/`video` 使用。

| 最终 token | 类/处置 | 内容身份与校验 |
|---|---|---|
| `text/plain` | normal/Persistent（`is_online_only` 可临时） | UTF-8 文本，≤64 KiB；保持现有 8.2 前接受形状 |
| `image` | normal/Persistent | 规范化 JSON `{"file_id":"<SnowflakeId>"}`；Files 授权与引用归属 |
| `voice` | normal/Persistent | 同一 Files 引用形状 `{"file_id":"<SnowflakeId>"}`；Files 上传探针识别音频容器并写入真实 `content_type`/`duration_ms`，Files `message/voice` reserve 检查容器、时长、purpose 与 owner；不复制对象内容 |
| `video` | normal/Persistent | 同上；Files 只接受 MP4/WebM 视频容器且必须探测到正时长，不以客户端声明替代真实探测，不把视频字节写入消息 |
| `file` | normal/Persistent | 同一 Files 引用形状；不信任客户端 URL |
| `at_text` | normal/Persistent | 文本内容 + 服务端校验的 `at_user_id_list`/`at_all` 元数据；无合法 @ 目标拒绝 |
| `merge` | normal/Persistent | 结构化合并摘要（canonical JSON）；引用消息身份按当前权限解析，不复制无权正文 |
| `card` | normal/Persistent | canonical JSON 卡片；不执行其中的 URL/脚本 |
| `location` | normal/Persistent | canonical JSON 位置元数据；坐标/标题校验在 8.2 |
| `custom` | normal/Persistent | 应用自定义 UTF-8 字符串或 JSON；服务端不解释为内部命令；不得冒充通知/流式类 |
| — | 内部操作，不作为内容发送 | 撤回由 `POST /v1/rooms/{room_id}/messages/{message_id}/recall` 及 `message.updated` 表达 |
| `typing` | typing/Ephemeral | 不入序号/历史/搜索；在线瞬时投递；无持久化终态 |
| `quote` | normal/Persistent | canonical JSON 引用（含引用消息身份/文本摘要）；目标可见性按当前权限复核，不泄露无权正文 |
| `advanced_text` | normal/Persistent | 文本/受控格式内容；≤64 KiB；服务端不执行 Markdown/HTML/脚本 |
| `markdown` | normal/Persistent | Markdown 文本；客户端安全渲染并降级纯文本 |
| `custom_not_trigger_conversation` | normal/Persistent，不触发会话更新 | 自定义载荷；8.2 强制关闭会话更新/未读/离线标志（见第 3 节） |
| `custom_online_only` | Ephemeral（无论客户端 flag） | 自定义载荷；只在线投递，不写历史/搜索/序号 |
| `reaction_modifier` | normal/Persistent，无未读/离线/会话更新 | 结构化回应修改载荷；保留为持久消息身份供多端/恢复；客户端按回应事件处理 |
| `reaction_deleter` | normal/Persistent，无未读/离线/会话更新 | 与 121 对称的删除载荷 |
| `stream` | Stream/Persistent（必须持久） | 初始内容为流式信封；追加在 HTTP；终态才写最终内容，见 §4.7 |
| `business_notification` | Notification，按通知策略 | 仅业务通知端点；内容为通知 key/data 信封；发送者是受权通知账号/受信服务 |
| `sticker` | normal/Persistent | 现有 Files 引用消息；保留为兼容最终能力，不冒充  `Picture` |

### 2.1 服务/内部类型

| 处理 |
|---|
| 离线推送内容分类名，不是消息内容 token；不进入消息注册表，不作为 `message.send` 输入 |
| 内部已读回执路径；使用会话已读/read-state API 与事件，不存为用户消息，不接受客户端 content_type |
| 由各能力 owner 通过其正式事件/控制面/同步路径产生，不是客户端消息 token。业务通知 2001 是唯一通过消息专用端点发送的通知类型；未来若把某一 owner 通知改为持久聊天消息，必须先更新本注册表、OpenSpec 和真实测试 |

### 2.2 八个 capability 的覆盖关系

| capability | 相关消息类型/编号 | 最终归属与约束 |
|---|---|---|
| `im-identity` | 1303 UserInfoUpdated、1304 UserStatusChange、1305-1307 UserCommand*、1308 UserSubscribeOnlineStatus | 身份 owner 产生系统事件；不是用户可发送消息；状态/资料更新走 Identity 事件与 sync |
| `im-relationships` | 1201-1210 好友/黑名单/备注通知 | Relationships owner 产生；走关系/同步事件；不新增客户端消息 token |
| `im-groups` | 1501-1520 群生命周期/成员/角色通知，1651-1652 超级群/删除通知 | Groups owner 产生；走群/同步/消息更新事件；不接受客户端通知 token |
| `im-conversations` | 1300 ConversationChange、1701-1704 ConversationPrivate/Unread/Clear/Delete | Conversations owner 产生；通过控制事件/同步/会话 API 体现 |
| `im-messages` | §2 的 101-143、2001、2101-2103、2200、2500 | 本契约冻结；消息操作/搜索/流式/业务通知；内部操作码不等同于可发送 token |
| `im-object-files` | 102-105、`sticker` 的 Files 身份，Files 引用/释放事件 | Files 拥有对象/上传/引用/授权；消息只存身份；不通过消息搜索读取对象内容 |
| `im-notifications` | 2001 BusinessNotification、离线推送选项/意图、1400 OANotification 若启用 | 受权通知账号/受信服务 + Notifications 服务；消息热链不直接调用供应商；离线状态/令牌归 9.x |
| `im-client` | 101-143 的渲染/输入、113/119/120 的在线/不触发语义、121-122 的回应、143 流式、未知 token 降级 | 客户端注册表与规则由 11.3 实现；未知 token 保留；不得用客户端声明绕过服务端分类 |

### 2.3 8.2 内容形状与错误

本节冻结 8.2 新增内容类型的最终客户端形状；现有 `text/plain`、Files 类、`custom` 和 `stream` 保持第 2 节/§4.7 的形状不变。结构化内容必须是紧凑、字段顺序如下、无额外字段/空白/重复键的规范 JSON；客户端输入经反序列化后重新序列化必须与原文逐字节相等。

| 内容 token | 内容形状与边界 | 当前服务端处置 |
|---|---|---|
| `at_text` | UTF-8 文本，≤64 KiB；v5 metadata 必须带非空 `at_user_id_list` 或 `at_all=true`（对应 active 成员资格仍按现有 @ 规则复核） | 无合法 @ 目标返回 `invalid_mention`；正常消息，`is_online_only=true` 可按普通规则临时化 |
| `advanced_text` / `markdown` | 原始 UTF-8 文本，≤64 KiB；服务端不执行 Markdown/HTML/脚本 | 正常用户消息；不设 JSON 信封 |
| `typing` | UTF-8 文本，≤64 KiB（当前协议测试向量 `{}` 仍是合法文本） | 始终 Ephemeral；不得写历史/搜索/序号 |
| `merge` | `{"title":string,"message_ids":[SnowflakeId,...]}`；`title` 1..200 个 Unicode 字符；`message_ids` 1..100 个唯一 SnowflakeId 字符串 | normal/Persistent；服务端不复制/不自动展开被引用正文；客户端解析目标必须走受权消息 API |
| `card` | `{"title":string,"description":string,"url":string}`；`title` 1..200 字符，`description` 0..2000 字符，`url` 0..2048 字节 | normal/Persistent；服务端只校验/存储规范 JSON，不执行 URL 或脚本 |
| `location` | `{"description":string,"longitude":number,"latitude":number}`；`description` 0..500 字符，经度 -180..180、纬度 -90..90，数值为有限 JSON 数字 | normal/Persistent；整数或小数坐标均按规范 JSON 接受 |
| `quote` | `{"message_id":SnowflakeId,"text":string}`；`text` 0..4096 字节 | normal/Persistent；`text` 是发送方摘要，服务端不复制被引用消息正文；引用目标解析必须经受权消息 API |
| `reaction_modifier` / `reaction_deleter` | `{"message_id":SnowflakeId,"reaction":string}`；`reaction` 1..128 字节 | normal/Persistent；强制关闭未读/离线/会话更新（见 §3），当前不在服务端自动聚合回应状态 |
| `custom_not_trigger_conversation` / `custom_online_only` | 同 `custom` 的 UTF-8 字符串或 JSON，≤64 KiB；服务端不解释为命令 | 分别按 §3 强制持久但不触发会话更新 / 始终 Ephemeral |
| `business_notification` | `{"key":string,"data":string}`；`key` 为 1..128 字节可打印 ASCII 标识，`data` 为 UTF-8 字符串，整段 ≤64 KiB | 仅允许业务通知端点；普通用户 `message.send`/批量路径返回 `invalid_content_type`。业务通知端点/副本规则由 8.3 实现 |

错误映射：`at_text` 无 @ 目标为 `invalid_mention`；新注册类型的非规范/类型错误/超过 64 KiB 为 `invalid_content`；`text/plain` 超限保持 `invalid_request`；`stream` 超限保持 413 `payload_too_large`；未注册、数值型或仅服务端内部 token 为 `invalid_content_type`。

8.2 边界收口：上述内容分类、Options 强制规则、真实主链发送/持久化/历史/在线帧/Typing/仅在线/不触发/回应、`custom`/`stream`、幂等/冲突指纹、`business_notification` 内容校验已实现；批量发送、业务通知真实发送与发送副本规则已由 8.3 实现并勾选；Files 类与全部注册类型的类型错误/超限、voice/video 真实媒体容器/`duration_ms`/use_kind 校验、24 例真实 Options×private_chat 组合和 `private_chat` 服务端派生已由 8.2 完成切片验证（任务 8.2 完成报告）。搜索查询 allowlist 扩展、完整 56 类内容/选项组合、500 成员/长窗口压力和最终规格断言清理仍归 8.17/8.18，不在本节冒充完成。

## 3. Options 与处置矩阵

有效 Options 仍是 3.2 冻结的 **11 个布尔键**（`is_not_notification`、`is_send_msg`、`is_history`、`is_persistent`、`is_offline_push`、`is_unread_count`、`is_conversation_update`、`is_sender_sync`、`is_not_private`、`is_sender_conversation_update`、`is_reaction_from_cache`）。客户端只能提供 `is_online_only`/`not_offline_push` 两个开关以及 v5 metadata 字段；服务端重算，客户端不能直写 Options。协议中另有 `senderNotificationPush` 常量，但固定源码 通知默认选项 没有生产者/消费者；Syncwave 不接收、不发出这个第 12 个键，不对客户端开放。

通用规则（完整 11 键结果以 [选项契约](im-message-options-disposition-contract.md) 和机器夹具为准）：

- 普通用户消息默认 11 键有效值为 true；省略 Options 仍等价于 true。`not_offline_push=true` 只强制 `is_offline_push=false`；私聊 `private_chat=true` 强制 `is_not_private=false`。
- `is_history=false` 的消息是 Ephemeral：不分配 `room_seq`、不写 Redis 历史/消息缓存、不写 PostgreSQL 消息/搜索/房间摘要，只走消息接受→持久队列→`message.ephemeral` 在线路径。Ephemeral 的 `is_persistent/is_offline_push/is_unread_count/is_sender_sync/is_conversation_update/is_sender_conversation_update` 等服务端重算值不得被客户端伪造。
- `stream + is_online_only=true` 永远 `invalid_option`；`stream` 必须持久。
- 现有 24 个普通/typing/stream × 客户端 flag × private_chat 组合和 8 个通知策略组合继续是机器可读基线；8.2 已把 `custom_not_trigger_conversation`、`custom_online_only`、`reaction_modifier`、`reaction_deleter` 各 8 个客户端/private_chat 组合加入同一矩阵（56 个客户端案例，另有 8 个通知策略案例）；8.17 继续扩展真实压力矩阵。以下内容类别的强制额外规则是 8.1 的最终补充：

| 内容类 | 强制处置/额外 Options |
|---|---|
| normal（101-110、114、117、118 等） | 按普通用户规则；`is_online_only=true` 时变 Ephemeral；其他键按客户端 flag/私聊重算 |
| `custom_not_trigger_conversation`（119） | 仍为 normal/Persistent；客户端 `is_online_only=true` 不会把这些强制持久类降级为 Ephemeral；服务端额外强制 `is_unread_count=false`、`is_offline_push=false`、`is_conversation_update=false`、`is_sender_conversation_update=false`；`is_history/is_persistent/is_sender_sync` 保持普通默认 |
| `custom_online_only`（120） | 无论客户端 flag 都是 Ephemeral；按 typing 的七项临时覆盖处理，不得写历史/搜索/序号 |
| `reaction_modifier`/`reaction_deleter`（121/122） | normal/Persistent；客户端 `is_online_only` 不降级为 Ephemeral；强制 `is_unread_count=false`、`is_offline_push=false`、`is_conversation_update=false`、`is_sender_conversation_update=false`；保留历史/持久化/发送方同步 |
| `typing`（113） | 始终 Ephemeral；七项临时覆盖；无持久事实 |
| `stream`（143） | 始终 Persistent；保留历史/持久化/发送方同步；禁止 `is_online_only` |
| `business_notification`（2001） | 通知策略：`is_not_notification=false`；`is_send_msg` 由 `send_msg` 决定；`is_unread_count` 随 `send_msg`；`reliability_level` 为可靠通知时 `is_history/is_persistent=true`；`is_offline_push` 仅由受权通知配置/策略决定；其余按通知默认值 |

通知副本规则：当 `is_not_notification=false` 且 `is_send_msg=true` 时，通知路径必须产生一条普通消息副本；副本按普通消息默认选项再叠加原通知的 `offlinePush`/`unreadCount`，原通知副本的 `offlinePush`/`unreadCount` 清为 false。业务通知、系统通知的存储/投递实现（8.3/9.x）必须遵守；分类器本身只返回原 Options；业务通知的副本生产已在任务 8.3 的真实发送路径实现并验证，系统通知/9.x 仍需遵守同一规则。

## 4. 操作端点

以下为最终 HTTP/WS 操作面。既有端点保持已冻结字段；新端点的请求/响应是 8.1 的最终形态。HTTP 4xx/5xx 使用稳定错误对象 `{error:{code,message}}`；批量结果中的逐项错误使用同一 code/message 形状。

| 操作 | 方法与路径 | 授权/语义 |
|---|---|---|
| 单条发送 | `POST /v1/rooms/{room_id}/messages`；WS `message.send` 等价 | 认证 active 成员；body 现有 `client_msg_id/content_type/content/metadata`；返回 `AcceptedAck`（无 `room_seq`）；详见 §2-§3 和引擎契约 |
| 批量发送 | `POST /v1/messages/batch-send` | 认证用户；逐项目标会话权限；1..100 项、唯一 `(room_id,client_msg_id)`；部分成功显式结果；见 §4.1 |
| 业务通知 | `POST /v1/messages/business-notification` | 平台管理员调用、逐项验证通知账号资格；`sender_id` 为真实通知账号；见 §4.2 |
| 发送结果 | `GET /v1/messages/send-status?room_id=&client_msg_id=` | 发送者本人查询；返回 accepted/persisted/failed/not_found；不得把未持久化报成持久化；见 §4.3 |
| 服务端时间 | `GET /v1/messages/server-time` | 认证用户；只返回服务端时钟 |
| 历史/范围读取 | `GET /v1/rooms/{room_id}/messages` | 现有 `before_seq`/`after_seq`/`after_change`/`limit` 历史与 after_change；只读权限内持久结果 |
| 最新序号 | `GET /v1/rooms/{room_id}/messages/max-seq` | 返回 `{room_id,max_seq}`；`max_seq=max(Redis 当前序号, persisted last_seq)`；Redis/读取失败返回状态错误，不伪造 0 |
| 按序号集合读取 | `POST /v1/messages/by-seq` | body `{room_id, seqs}`，1..200 个唯一正整数；按 seq 升序返回权限内持久消息，缺失/不可见项不返回或显式 omitted；见 §4.4 |
| 消息已读/会话已读/设置已读序号 | `PUT /v1/conversations/{room_id}/read` | 沿用 7.5 最终目标 all/sequence/messages；`target=messages` 逐条校验归属/可见/未撤回/序号边界，整体成功或拒绝 |
| 已读/最大序号查询 | `GET /v1/conversations/{room_id}/read-state` | 沿用 7.5；返回 effective min、max、last_read、unread、版本；批量会话读取可由 `/v1/conversations` 既有分页结果取得，不新造旧接口 |
| 撤回 | `POST /v1/rooms/{room_id}/messages/{message_id}/recall` | 既有原发送者撤回；完成撤回写 message.updated 等主链语义；撤回/未持久化错误保持 `message_pending_persistence` |
| 用户删除消息 | `POST /v1/rooms/{room_id}/messages/delete` | 仅影响调用者本人视图；body `{message_ids}` 1..200 唯一；幂等/用户边界；不物理删共享消息；见 §4.5 |
| 物理删除（消息身份） | `POST /v1/admin/messages/physical-delete` | 平台管理员；body `{room_id,message_ids}` 1..200 唯一；擦除内容/保留序号墓碑，影响所有用户；文件引用交 Files owner |
| 物理删除（序号） | `POST /v1/admin/messages/physical-delete-by-seq` | 平台管理员；body `{room_id,seqs}` 1..200 唯一；同上；不得复用序号 |
| 清除会话/全部 | `POST /v1/conversations/{room_id}/clear`、`POST /v1/conversations/clear-all` | 沿用 7.6 的用户下界语义；8.6 需验证与搜索/物理删除/文件引用的联动 |
| 搜索 | `POST /v1/messages/search` | 认证用户；关键字/类型/时间/会话范围、游标分页；只返回权限内持久结果；见 §4.6 |
| 流式追加/结束 | `POST /v1/messages/{message_id}/stream/append` | 仅原发送者；起始位置/包列表/end；幂等或 409；见 §4.7 |
| 流式读取 | `GET /v1/messages/{message_id}/stream` | active 成员；读取片段、结束状态和完成态；见 §4.7 |

### 4.1 批量发送

请求（`deny_unknown_fields`）：

```json
{
  "items": [
    {
      "room_id": "123",
      "client_msg_id": "opaque-id",
      "content_type": "text/plain",
      "content": "hello",
      "metadata": {}
    }
  ]
}
```

- `items` 1..100；每项目标必须是当前用户有发送权限的 active 会话；`(room_id,client_msg_id)` 在请求内唯一。项内容/含义校验、@ 权限、禁言、好友/群边界、私聊权限、文件授权、幂等指纹、队列接受均与单条发送一致。请求级未知字段/超限/重复的整个请求 400，不做部分受理。
- 通过请求级校验后逐项独立处理：合法且被队列接受的项返回 `{"room_id","client_msg_id","ok":true,"accepted":AcceptedAck}`；不合法/无权限/冲突/依赖失败的项返回 `{"room_id","client_msg_id","ok":false,"error":{"code","message"}}`，不产生该项的消息/序号/推送（依赖失败时只允许其真实可重试错误，不得报告 success）。响应 200，`items` 保持输入顺序，另返回 `accepted_count/failed_count`。
- 批量接受不是事务：已接受项不能因其他项失败回滚；相同批次重试按每项原始幂等键收敛。逐项部分失败不授权向失败目标写入消息；结果中的 `accepted` 不含 `room_seq`。
-  `batch_send_msg` 是管理员广播；本契约按 OpenSpec 的“逐目标权限”把它实现为同一认证操作者的逐会话发送。通知账号的批量/广播能力归业务通知/Notifications（9.x）；不得借批量端点绕过通知账号资格。
- JSON 中的 SnowflakeId 一律为十进制字符串（如 `"room_id":"123"`、`"sender_id":"20001"`）；数值型 ID 不是本 API 的最终形状。
- **实现状态（2026-12-19，已完成）**：`POST /v1/messages/batch-send` 已在真实 Identity/Collaboration/Gateway/PG/Redis/NATS 上验证部分成功/权限/幂等/冲突/请求级负向；业务通知切片已由任务 8.3 收口。最终报告见 任务 8.3 REPORT；批量切片过程记录见 批量工作记录。

### 4.2 业务通知

请求（`deny_unknown_fields`）：

```json
{
  "sender_id": "20001",
  "recv_user_id": "30001",
  "client_msg_id": "business-1",
  "key": "order.changed",
  "data": "{\"order_id\":123}",
  "send_msg": false,
  "reliability_level": 2
}
```

- `recv_user_id` 与 `recv_room_id` 必须恰好提供一个（均为 SnowflakeId；`recv_room_id` 表示 active 群目标）。`key` 为 1..128 字节可打印标识；`data` 为 UTF-8 字符串，最终通知内容不超过 64 KiB。`client_msg_id` 必填并用于幂等；`send_msg` 布尔，`reliability_level` 为 1（ `UnreliableNotification`）或 2（`ReliableNotificationNoMsg`，历史/持久化）；其他值返回 `invalid_request`。
- 调用者必须是平台管理员；协作服务通过 Identity 的真实通知账号资格接口复核 `sender_id`（等级/真实记录），失败返回 `notification_sender_forbidden`，普通用户不能用 `sender_id` 冒充通知账号。通知展示身份必须是该真实通知账号，不是管理员调用者。
- 通知内容类型固定为 `business_notification`；`key/data` 封装为规范 JSON，消息 Options 按上面的通知策略计算。`send_msg=true` 的普通消息副本规则按第 3 节执行；通知本身不因 `send_msg` 变成两条无身份消息。目标不存在/非 active 用户返回 `notification_target_not_found`；群目标不存在/非 active 返回 `room_not_found`；无权限发送者不产生任何通知/副本/序号/推送。
- 成功返回 `AcceptedAck`；如需发送结果，仍通过 §4.3 与后续真实持久化/通知任务核对，不能把 accepted 当已离线送达。
- 当前实现与边界（2026-12-19，已完成）：省略 `send_msg` 默认 false，省略 `reliability_level` 默认 1；业务通知消息使用 `sender_platform="system"`、`client_format_version=2`，客户端不提交 metadata。`send_msg=true` 时原通知清除 `is_offline_push`/`is_unread_count`，普通副本按 normal 全 true 叠加原通知策略，均由同一接受/幂等主链保存；同键改变 `send_msg`/`reliability_level` 返回 `message_conflict`。离线通知策略当前固定 `offline_push=false`，Notifications provider/真实离线送达属 9.x；`recv_user_id` 以真实 Identity 用户存在性作为 active 判定；通知原消息与副本均以 messages 行保存，UI/列表分叉与完整矩阵归 11.3/8.17。见 业务通知工作记录 与 任务 8.3 REPORT。

### 4.3 发送结果与服务端时间

- `GET /v1/messages/send-status?room_id=<SnowflakeId>&client_msg_id=<OpaqueId>` 只允许该消息的发送者查询（或用受信内部调用复核发送者）；响应：

```json
{
  "room_id": 123,
  "client_msg_id": "opaque-id",
  "state": "accepted|persisted|failed|not_found",
  "message_id": 456,
  "room_seq": 9,
  "message_version": 1,
  "failure_code": null,
  "server_time": "2026-12-18T00:00:00Z"
}
```

- `persisted` 只在 PostgreSQL 已有该消息时返回，并可带真实 `room_seq/message_version`；`accepted` 表示持久队列已接受但尚未持久化，必须回到 Redis accepted/idempotency 事实，不能凭猜测；`failed` 只在存在真实终态失败记录时返回 `failure_code`；`not_found` 表示没有接受/持久化/失败事实。依赖状态读失败返回 503 `message_state_unavailable`，不能伪装为 not_found。检查查询自身不得创建新幂等键或触发重发。
- `GET /v1/messages/server-time` 返回 `{server_time: RFC3339Nano, server_time_ms: integer}`，时间来自服务端时钟；不得回显客户端时间。客户端只用于校准，不将客户端时间写入消息事实。
- **8.4 实现边界（2026-12-19）**：状态读取顺序为 PostgreSQL persisted、Redis worker 终态失败记录、Redis accepted idempotency、otherwise `not_found`；`server_time` 使用同一服务端时钟实例生成。`accepted` 只在真实 `IdempotencyRecord.state=accepted` 时返回，处于 claim/ready 但尚未得到持久队列接受的事实不冒充 accepted。失败状态由 `message_transfer`/`message_persist` worker 在已解码消息的终态冲突进入持久 DLQ 前记录，DLQ 仍保留持久失败载荷；当前成功/失败状态都受 Redis 运维状态 TTL 约束，读取失败一律 503。临时/仅在线消息不会成为 persisted，其状态按当前事实保持 accepted 至 TTL。

### 4.4 读取、序号与已读

- `GET /v1/rooms/{room_id}/messages` 继续是历史的权威读面；`before_seq/after_seq/limit` 和 `after_change` 不能同时混用；权限/加入边界/撤回/删除/清除/销毁/文件引用过滤按既有及本契约执行。
- `GET /v1/rooms/{room_id}/messages/max-seq` 返回 `max_seq=max(Redis current, rooms.last_seq)`，并校验 active 成员及房间 active；Redis 或 DB 失败 fail-closed，不返回伪造 0/enriched 序号。它只用于读取边界/客户端校准，不等于该序号的消息已经持久化。
- `POST /v1/messages/by-seq` 的 `seqs` 为 1..200 个唯一正整数；响应为 `{"messages":[MessageView...],"omitted_seqs":[integer...]}`，`messages` 按 seq 升序、`omitted_seqs` 按数值升序列出不可见/不存在项；不得泄露加入前、他人会话或已清除消息。
- 已读接口唯一最终形态是 7.5 的 `PUT /v1/conversations/{room_id}/read`（`target=all|sequence|messages`）和 `GET /v1/conversations/{room_id}/read-state`；消息级已读只能通过 `target=messages`，不能绕过 room_seq/成员/撤回边界。已读单调与多端收敛沿用 7.5 证据。

### 4.5 删除与清除边界

- **用户删除** `POST /v1/rooms/{room_id}/messages/delete`：仅从调用者本人可见/history/search 中移除指定持久消息；不减少其他成员消息、不改变 `rooms.last_seq`、不重用序号；重复删除为 no-op；目标缺失/非本房间/无 active 成员返回稳定 404/403，越权目标不得被部分写入。必须记录用户级删除事实并让 history/by-seq/search/read-state 一致，不能只删 Redis 缓存。消息序号墓碑/共享事实保留；具体用户删除表/迁移由 8.6 冻结并在实现前补真实 PG 测试。
- **物理删除**：仅平台管理员端点；按消息 ID 或 seq 二选一，1..200 个唯一目标。目标是不可恢复的内容擦除与持久删除事件/序号墓碑，保留消息身份/序号不重用，更新 version/change_cursor/room_events/同步，清理搜索投影/任务，并按 Files 引用 owner 规则释放文件；不能在消息服务直接删 Files 表/对象。重复目标幂等；无权限返回 `message_delete_forbidden`；跨会话/跨用户目标不得被部分处理。
- 两个删除端点的成功响应为 `{"room_id":"<snowflake>","deleted_count":N,"changed":bool}`：`deleted_count` 为已验证目标数，`changed` 表示本次是否写入新用户删除事实/墓碑或产生新事件；空列表、超过 200、重复目标或非法 seq 返回 `400 invalid_request` 且无部分写入。用户删除的目标缺失/非本房间返回 `404 message_not_found`，非 active 成员返回 `403 not_room_member`；物理删除非平台管理员返回 `403 message_delete_forbidden`，目标缺失/跨房间返回 `404 message_not_found`。
- **清除会话/全部**沿用 7.6 的按用户下界、active 成员锁序、idempotent/no-op 与真实 Redis 当前序号上界；8.6 必须补验证清除后的搜索排除、用户删除/物理删除混合以及文件引用生命周期，不允许清除后搜索复活。
- 删除/撤回/清除后的内容不得经 history、by-seq、search、同步/推送、WS `message.updated` 或缓存重新出现；文件引用释放与消息墓碑在同一业务边界内通过 Outbox/受权事件收敛，不能用跨库事务假装原子。

### 4.6 消息搜索

`POST /v1/messages/search` 请求：

```json
{
  "query": "关键字",
  "room_ids": [123],
  "content_types": ["text/plain"],
  "from": "2026-12-18T00:00:00Z",
  "to": "2026-12-19T00:00:00Z",
  "cursor": "opaque",
  "limit": 50
}
```

- `query` 1..512 UTF-8 字节；匹配为 Unicode 大小写折叠后的**子串**匹配，不做强制词干化/语言猜测；索引实现可选择 PostgreSQL 全文/trigram/投影方案。8.9/8.10 已用 PostgreSQL `lower()` + 常见 full-fold 展开的不可变函数、折叠后的 1/2/3-gram GIN 数组索引（迁移 `0013`）和精确折叠 `strpos` 复核实现并验证子串语义；查询以物化候选 CTE 强制 gram 索引候选，再连接权威版本/类型/成员/清除/撤回/黑名单守卫。搜索文本从最终持久化 `content` 的文本/JSON 字符串值递归提取；文件/媒体消息只含 Files 身份/受控元数据，不读取或索引对象字节；流式消息只在终态持久化后把最终信封的 `content` 与 `packets` 文本纳入。
- `room_ids` 省略表示调用者全部有权会话，否则 1..100 个唯一 ID；`content_types` 省略表示全部可搜索注册 token，否则 1..50 个唯一已注册 token；`from` inclusive / `to` exclusive（RFC3339），`from < to`；`limit` 1..100，默认 50；`cursor` 为不透明分页游标。结果按 `(created_at DESC, message_id DESC)` 稳定排序，返回 `{messages:[MessageView], next_cursor?}`；字段错误/超限/未知字段整体 400。若实现需要 `total`，只能是真实计数，不能估算伪造。
- 查询时按当前 active 成员/ACL、加入边界、用户清除最小序号、用户删除、撤回、物理删除、销毁/保留过期、黑名单和消息可见性过滤；隐藏会话不自动删历史，搜索仍服从其消息可见性边界；已接受未持久化、无权限、索引失败/任务未完成的未落库结果不得出现。
- 搜索索引是 Collaboration 的可重建派生投影，只由持久化/删除/终态任务异步维护；索引/worker 失败必须可重试、可重建、可观测。查询依赖不可用返回 503 `search_unavailable`，不得把故障返回空结果。8.8 已实现最终消息搜索投影、持久任务队列的重试状态、`collaboration-search-worker` 和 `collaboration-search-rebuild`、迁移 0012 的当前消息回填；8.9 已实现 `POST /v1/messages/search` 的查询、字段校验、权限/可见性过滤、游标分页和 `search_unavailable` 错误映射；8.10 已用 9,007 房间/80,128 消息真实语料、12 个 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`、1/5/10 并发各 2,400 次真实查询和真实重建/REINDEX 冻结查询与重建时限（详见验收计划 8.10 预算与任务 8.10 报告）。

### 4.7 流式消息

- **创建**：`POST /v1/rooms/{room_id}/messages` 或 WS `message.send`，`content_type=stream`。初始 `content` 是规范 JSON 流式信封：

```json
{"type":"text","content":"","packets":[],"end":false}
```

`packets` 初始必须为空，`end` 必须为 false；`deadline` 不在初始内容中，由服务端产生。初始消息按持久主链获得 `room_seq` 并写入 history/search 任务（终态前流式正文尚未完成）；`stream+is_online_only` 拒绝。**8.11/8.12/8.13/8.14/8.15 实现边界（2026-12-19）**：创建路径已按上述初始信封与 Options 约束接入真实主链；8.12 已实现追加/读取端点、Redis stream 状态与 10 分钟活动 deadline；8.13 已实现 `stream.chunk`/`stream.completed` 在线帧以及真实双 Gateway 多客户端断线 HTTP 恢复；8.14 已实现 `end=true`/超时后的终态任务、PostgreSQL 最终信封/版本/变更日志/搜索任务更新、`completed`/`message_version`/`change_cursor` 读取以及失败重试；8.15 已在真实双 Gateway、4 客户端/2 用户×2 设备上完成历史、双 Gateway `/v1/sync` 与终态后搜索的真实端到端一致性及 chunk/completed 恰一次验证（见 §14）。

- **追加**：`POST /v1/messages/{message_id}/stream/append`，body `{"start_index":0,"packets":["..."],"end":false}`。仅原发送者、消息仍为 stream 且未终结；`packets` 每个字符串 UTF-8，最多 256 项且本批 UTF-8 合计 ≤65,536 字节；`end=false` 时至少 1 项，`end=true` 时允许空数组。追加必须按 `start_index` 连续：`start_index == 已提交 next_index` 时追加；`start_index < next_index` 且请求范围/内容/end 与已提交完全一致时为幂等 no-op；内容或位置不一致返回 409 `stream_position_conflict`；`start_index > next_index` 也拒绝。已结束再追加返回 409 `stream_ended`，超过活动截止返回 409 `stream_expired`；任何拒绝不得部分写入。整个终态信封（含 `packets`/content 文本）不得超过 64 KiB，超限 413 `payload_too_large`。
- **状态/读取**：`GET /v1/messages/{message_id}/stream?start_index=0&limit=256`（active 成员）返回 `{message_id,room_id,room_seq,sender_id,client_msg_id,start_index,next_index,packets,end_received,completed,deadline_at,message_version?,change_cursor?,room_acl_version}`；`packets` 从请求索引起最多 256 项且总字节 ≤64 KiB；`completed=false` 时不得提供伪造终态 content；`end_received` 只表示发送方结束或超时已冻结，不表示已持久化；`completed=true` 必须来自 PostgreSQL 终态/消息视图。读取/状态依赖失败返回 503 `message_state_unavailable`，`start_index` 超界 400。
- **生命周期**：创建/每次成功追加刷新活动截止，活动超时为 **10 分钟**（ `StreamTimeoutEnd`）；超时后不再接受追加，按已提交片段调度终态（客户端看到 `end_received=true`，最终 completed 只在持久化成功后为 true）。`end=true` 或超时写入 `message_stream_terminal_tasks`（已有表）并异步把最终信封写入 PostgreSQL、递增消息版本/变更游标/搜索任务/文件引用一致性；失败可重试，不把 Redis 片段或连接态当成终态。终态成功前 `message.created`（初始流消息）可存在但不得对外发送 `stream.completed`/completed=true；8.13 已实现仅在 PostgreSQL 终态事务提交后发送 `stream.completed`；历史/同步/搜索的完整收敛已由 8.14/8.15 验证（见 §14）。

### 4.8 错误码

所有错误使用稳定小写下划线 code；HTTP 错误体为 `{"error":{"code","message"}}`，批量逐项错误同样使用 code/message。消息内容/选项/权限的既有 WS v5 错误码继续有效；本契约新增或明确的映射如下（`retryable` 表示调用者可在相同幂等语义下稍后重试，不表示可以更换 `client_msg_id`）：

| code | HTTP | retryable | 产生条件/端点 |
|---|---:|---|---|
| `invalid_request` | 400 | false | 请求级形状/范围/重复/未知字段、批量超限、非法游标或搜索时间等 |
| `invalid_content_type` | 400 | false | token 未注册、为内部/服务用途、`stream+is_online_only` 外不允许的保留用法或大小写/语法非法 |
| `invalid_content` | 400 | false | 类型专属载荷解析/字段/语义校验失败；不是 Files 授权失败 |
| `invalid_option` | 400 | false | Options 组合不允许；入队前拒绝且无副作用 |
| `invalid_mention` | 400 | false | @ 目标不存在/非成员/无权限/私聊 @all |
| `payload_too_large` | 413 | false | 内容/流式终态/元数据超过本契约上限；原始帧超过传输限制按现有 WS 关闭 |
| `file_unavailable` | 409 | false | Files 身份/授权/引用不可用；不泄露他人文件存在性 |
| `friendship_required` | 403 | false | 单聊好友门禁拒绝 |
| `muted` | 403 | false | 禁言/全员禁言拒绝 |
| `not_room_member` | 403 | false | 非 active 成员 |
| `room_not_found` | 404 | false | 会话不存在/不可见、群目标不存在 |
| `message_not_found` | 404 | false | 消息不存在或当前不可见（不泄露他人消息） |
| `message_not_visible` | 403 | false | 消息存在但当前成员/边界不可见 |
| `message_recall_forbidden` | 403 | false | 非原发送者撤回 |
| `message_delete_forbidden` | 403 | false | 用户删除越权或物理删除非平台管理员/目标越界 |
| `message_conflict` | 409 | false | 同 `client_msg_id` 内容/选项指纹冲突 |
| `message_in_progress` | 503 | true | 接受/结果处理尚未完成 |
| `message_pending_persistence` | 503 | true | 撤回/读取需要已持久化事实但消息尚未落库 |
| `message_queue_unavailable` | 503 | true | 持久队列不可用，未接受 |
| `message_state_unavailable` | 503 | true | Redis/PG 状态/序号/流状态不可用 |
| `read_seq_regression` | 409 | false | 已读回退 |
| `read_seq_out_of_range` | 409 | false | 已读超过真实可读上界 |
| `notification_sender_forbidden` | 403 | false | 调用者/`sender_id` 无通知账号资格或身份冒充 |
| `notification_target_not_found` | 404 | false | 业务通知用户目标不存在或非 active |
| `stream_forbidden` | 403 | false | 非原发送者追加流式消息 |
| `stream_position_conflict` | 409 | false | `start_index` 越界/位于已提交区间但范围、内容或 end 不一致 |
| `stream_ended` | 409 | false | 流式已结束/已终结后继续追加 |
| `stream_expired` | 409 | false | 超过活动截止后再追加 |
| `search_unavailable` | 503 | true | 搜索索引/worker/PG 查询依赖失败；不得伪装空结果 |
| `invalid_cursor` | 400 | false | 搜索/列表分页游标无法解析或不属于当前查询 |
| `dependency_unavailable` | 503 | true | 必要依赖暂时不可用 |
| `internal_error` | 500 | true | 服务端内部临时失败，不代表成功 |

`message_search_tasks`/`message_search_documents`、`message_stream_terminal_tasks` 的 worker 失败以持久任务重试/终态/DLQ 表示，不通过改变请求错误码或伪造成功来隐藏。具体 HTTP 状态映射在 8.2-8.10 实现中必须与上表一致；8.18 只会删除/改写旧版本断言，不会降低本表。

## 5. 数据与实现计划

- 8.1 不修改 Rust/DB/NATS/Redis 代码，不新增迁移；现有 `messages`、`message_search_documents`、`message_search_tasks`、`message_stream_terminal_tasks`（0008）和 0011 会话边界是后续实现的起点。8.2 负责全部内容验证/呈现身份，8.3 负责批量/业务通知/发送结果，8.4/8.5 负责发送状态/读取，8.6/8.7 负责删除/清除与读穿，8.8 已实现搜索投影/持久 worker/重建/迁移回填，8.9 已实现搜索 API，8.10 已实现搜索性能预算/索引重建，8.11-8.15 负责流式全链，8.16 已实现消息选项到 Push/会话/Notifications 传播与目标过滤，8.17-8.18 负责完整矩阵/规格收口。
- 不得以删除测试、放宽断言、旧 v4 兼容、未授权 mock 或把未实现项标 blocked 来宣称本契约实现完成；任务 8.1 的通过只代表上述最终契约和验收计划已经冻结。
- 需要用户明确授权的操作（清库、合并迁移、切 live、提交/推送/归档/部署）不在本任务范围。

## 6. 参考与交付边界

- 既有选项/分类与主链： [Options 契约](im-message-options-disposition-contract.md)、[分发契约](im-message-dispatch-contract.md)、[持久化契约](im-message-persist-contract.md)、[指纹 v2 契约](im-message-fingerprint-v2-contract.md)、[WS v5 契约](im-ws-v5-protocol-contract.md)。
- 既有会话： [会话契约](im-conversations-contract.md)、[会话验收计划](im-conversations-acceptance-plan.md)。
- 本契约不覆盖 RTC/通话、语音视频采集、对象分片上传、Electron UI、真实供应商推送和独立最终验收；这些分别由 9.x/10.x/11.x/12.x 执行。 系统通知码与全部 capability 的归属在本契约第 2.2 节冻结；若后续新增内容类型/通知码或改变 Options，必须先更新本契约、OpenSpec 和相关验收计划，不能静默增加。

## 7. 8.4 实现状态（2026-12-19）

- **端点与实现**：新增 `GET /v1/messages/send-status?room_id=&client_msg_id=` 与 `GET /v1/messages/server-time`。请求必须带有效 Identity 会话 Bearer；发送结果只按当前认证发送者查询，其他用户对同一 `room_id/client_msg_id` 只能得到自己的 `not_found`，不会泄露消息状态。查询只读 PostgreSQL 和 Redis，不创建幂等键、不触发重发；未知 query 参数与非法 `client_msg_id` 返回 `invalid_request`，`server-time` 不接受客户端时间参数。
- **状态来源**：`persisted` 来自真实 PostgreSQL `messages` 行（返回 `id/room_seq/version`）；`accepted` 来自 Redis `IdempotencyRecord.state=accepted`；`failed` 来自 Redis 终态失败记录（含 worker 的真实 `failure_code`）；其余为 `not_found`。读取 PG 或 Redis 错误均返回 503 `message_state_unavailable`，不以空结果替代失败。
- **失败记录写入**：`message_transfer` 和 `message_persist` 在已解码消息的终态冲突进入 DLQ 时，先通过真实 Redis 状态写入失败记录（包含 `message_id/failure_code/failed_at`，TTL 与幂等状态一致），并原子移除 accepted 读穿标记；随后继续既有 DLQ 发布与 ACK 流程。DLQ 持久失败载荷仍是运维重放/追溯的持久记录；查询失败的 Redis 状态只是发送结果运维视图。无法解码、无法取得发送者键的 poison 事件不生成可查询的失败记录。
- **真实依赖验证**：[message_status_integration.rs](../../syncwave-rust/services/collaboration/tests/message_status_integration.rs) 使用真实 PostgreSQL/Redis/Identity、真实路由和真实 MessageStore，覆盖四态、真实 `server_time`（含 RFC3339Nano/毫秒一致性）、未认证 401、非法/未知 query 400、跨用户隔离、查询不创建幂等键、失败状态优先于 accepted、accepted marker 清理以及损坏状态 503；不可达真实 Redis store 在服务层 fail-closed。该测试 **2/2**。
- **真实 worker E2E**：[message_send_status_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_send_status_e2e.rs)（默认 ignored）启动当前 `collaboration-server`、`collaboration-msgtransfer`、`collaboration-msgpersist` 真实进程，使用真实 PostgreSQL/Redis/NATS JetStream/Identity；验证 accepted→persisted（真实 `room_seq=1/version=1`）→以真实 `room_seq` 冲突触发的 failed（`failure_code=room_seq_conflict`，worker 日志 `message_persist_poison`）、not_found、访问范围与真实服务端时间。该测试 **1/1**，日志见 任务 8.4 REPORT。
- **边界**：8.4 只实现发送结果/服务端时间；当时不覆盖 8.2/8.3、8.6-8.18 的完整内容类型、批量/业务通知、删除/搜索/流式/选项矩阵（后续 8.11 已单独实现 Stream 初始创建，见 §8）。未新增数据库迁移或生产数据表；failed 状态依赖 Redis 运维状态的 TTL 与可用性（DLQ 保留持久载荷），真实 Redis/PostgreSQL 容器停机下的 HTTP 503 仍归 12.3 故障矩阵。ACL 拒绝/时钟注入/并发重试等完整矩阵、性能预算与最终独立验收不在本轮。

## 8. 8.11 实现状态（2026-12-19）

- **内容校验**：`stream` 初始内容必须是紧凑、规范字段顺序的 JSON 信封 `{"type":"...","content":"...","packets":[],"end":false}`；`type` 为 1..64 字节内容 token，`packets` 初始为空、`end` 初始为 false，拒绝未知字段（含客户端 `deadline`）、非规范 JSON、重复键与错误类型，超过 64 KiB 的初始内容在入队前返回 413 `payload_too_large`；`stream+is_online_only` 仍由 Options 分类在入队前拒绝为 `invalid_option`。结构/语义错误映射为 `invalid_content`。`typing` 在 8.11 时曾返回 `invalid_content_type`，8.2 已按注册表接入为始终 Ephemeral 的合法类型。
- **主链与权限**：Stream 初始消息经与普通消息相同的 Idempotency 指纹、冲突和 active 成员权限路径接受；`message_transfer`/`message_persist` 复用同一内容校验并强制历史/持久 Options，不产生 ephemeral/无序号分支。真实发送写入 `messages`（真实 `room_seq`、`version=1`）并插入 `message_search_tasks`；重复请求保持同一 `message_id`，同键不同内容返回 `message_conflict`，非成员与普通文本消息得到同一权限错误且无消息副作用。
- **真实依赖验证**：[message_stream_create_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_create_e2e.rs)（默认 ignored）启动当前 `collaboration-server`、`collaboration-msgtransfer`、`collaboration-msgpersist` 真实进程，使用真实 PostgreSQL/Redis/NATS JetStream/Identity；验证非法初始信封/超限 413/非法选项被拒、非成员权限一致性、真实接受→真实 worker 持久化→真实 history 读取、幂等冲突与搜索任务写入。该测试 **1/1**；Collaboration unit **55/55**。日志见 任务 8.11 REPORT。
- **边界**：本任务只实现 Stream 初始创建、规范校验、主链接受、序号/持久化与普通权限/幂等一致性；未实现 8.12 的追加/读取/Redis stream 状态/位置冲突/活动 deadline，未实现 8.13 的 WS 流式帧，未实现 8.14/8.15 的终态持久任务、终态内容更新与多客户端端到端。8.2 的其他内容类型、8.6-8.10 的删除/搜索等仍未实现；无新增迁移、依赖或 live 变更。

## 9. 8.12 实现状态（2026-12-19）

- **端点**：实现 `POST /v1/messages/{message_id}/stream/append`（请求 `start_index/packets/end`，未知字段拒绝）与 `GET /v1/messages/{message_id}/stream?start_index=&limit=`（active 成员读取，`limit` 1..256，超界 `start_index` 400）。两者使用真实 Identity Bearer 和外部认证路由；没有独立 Gateway/WS 路径。
- **状态与恢复**：持久化后的 Stream 消息在首次读取/追加时从 PostgreSQL 初始消息建立 Redis 状态（key `syncwave:message:stream:{message_id}`）；状态含初始 type/content、已提交 packets、批次历史、next_index、end_received、deadline 与 base message version。状态 TTL 使用现有 message idempotency TTL，服务重启后从 Redis 恢复；未持久化但 accepted marker 存在的消息返回 503 `message_pending_persistence`，不会伪造 room_seq 或状态。读取/追加先按当前 active 成员、消息可见性和（追加的）原发送者校验，Redis CAS 失败会重读重试，超过上限返回可重试错误。
- **追加语义**：每批最多 256 项（`end=false` 时至少 1 项，`end=true` 允许空数组）、每批 packets UTF-8 字节和 ≤64 KiB、整个规范终态信封（含 type/content/packets 和 JSON 开销）≤64 KiB，超限 413 `payload_too_large`。`start_index < next_index` 且 (start,len,end,packets) 与历史已提交批次完全一致时幂等 no-op；同位置不同内容/长度/end、越位或跳号返回 409 `stream_position_conflict`；end 后新追加 409 `stream_ended`，deadline 后 409 `stream_expired`。成功追加将 deadline 刷新为当前时间 +10 分钟；超时读取返回 `end_received=true`，但状态不因一次失败追加而改写。
- **读取语义**：返回真实 `message_id/room_id/room_seq/sender_id/client_msg_id`、请求的 `start_index`、真实 `next_index`、请求范围 packets、`end_received`、`completed`、`deadline_at` 和当前 `room_acl_version`；非 completed 时省略 `message_version/change_cursor`，completed 当前固定为 false。非 active 成员 403 `not_room_member`，非 sender 追加 403 `stream_forbidden`，join/min 可见边界之外的 active 成员 403 `message_not_visible`，消息不存在/非 Stream/已撤回返回 404 `message_not_found`。
- **真实依赖验证**：[message_stream_state_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_state_e2e.rs)（默认 ignored）启动真实当前 `collaboration-server`，使用真实 PostgreSQL/Redis/Identity；通过真实数据库 role 播种持久 Stream 行（8.11 已独立验证真实发送→接受→worker 持久化），额外通过公开 HTTP 接受一条未持久化 Stream 验证 503 pending；覆盖权限/可见性、真实请求并发 CAS（一成功一冲突）、同请求并发幂等、乱序、重复、超限 413、seed 的 11 分钟过期消息 `stream_expired`、真实 server 重启后 Redis 状态恢复与继续追加/end/ended。该测试 **1/1**（8.38s）；Collaboration unit **60/60**（含状态转换/边界/状态损坏 fail-closed 测试）。
- **边界**：本任务不实现 `end=true` 或超时后写入/消费 `message_stream_terminal_tasks`、最终 PG 内容/版本/change_cursor/search 任务更新和 completed=true（8.14），不实现 WS `stream.chunk`/`stream.completed` 与订阅/恢复（8.13/8.15），不实现 Gateway 流式端到端、并发性能/容量、完整 3.9/8.17 矩阵或最终独立验收。未在真实 Redis 数据丢失/过期后验证未终态 packets 的恢复；未新增数据库迁移、依赖或 live 变更。

## 10. 8.14 实现状态（2026-12-19）

- **终态任务与超时发现**：`end=true` 追加成功提交 Redis 状态后，在返回成功前把规范终态信封、基础消息版本与完成时间写入 PostgreSQL `message_stream_terminal_tasks`，并在 Redis 状态中标记 `terminal_scheduled`；活动状态索引 `syncwave:message:stream:active` 由初始化和每次 CAS 原子维护，Worker 按 deadline 发现超时流并写入同一持久任务。任务插入失败时追加返回可重试错误，不伪装成功；重试同一结束批次会在幂等路径补写任务。
- **终态事务**：`collaboration-stream-terminal` 在单个 PostgreSQL 事务中更新 `messages.content`/`version+1`、`rooms.last_change_seq+1`/`last_activity_at`、写入 `room_events(event_type=stream.completed, message_version=新版本)`、删除旧版本搜索任务并写入新版本 `message_search_tasks(upsert)`，成功后删除终态任务。终态任务在 PostgreSQL 提交前不会删除；Worker 重启或连接故障时任务保留，按有界指数退避重试。Stream 内容不是文件引用类型，终态事务不生成 Files 引用/Outbox 事件。
- **完成读取**：`GET /v1/messages/{message_id}/stream` 只在 PostgreSQL 消息版本高于状态基础版本且 `content` 是规范 `end=true` 信封时返回 `completed=true`、真实 `message_version` 和该版本 `room_events` 的 `change_cursor`；Redis `end_received`/超时本身只表示已冻结，不表示持久完成。Redis 状态键丢失但 PostgreSQL 终态任务存在时，读取从该任务恢复 packets/end 视图但保持 `completed=false`，直到 Worker 提交；Worker 提交后即使 Redis 状态缺失也可从 PostgreSQL 终态消息重建读取状态。
- **真实依赖验证**：隔离 111 栈（全新 Collaboration PostgreSQL 11 个迁移、16 分片 NATS、真实 Identity/Redis/Files）上，[message_stream_terminal_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_terminal_e2e.rs) **1/1**（约 7.8s）启动真实 `collaboration-server` 与 `collaboration-stream-terminal`，覆盖结束/超时/停止与重启 Worker、真实 PostgreSQL 版本冲突的重试、Redis 状态键丢失后从终态任务恢复、最终历史/版本/change log/搜索任务/房间摘要和 `completed` 读取。宿主机协调器驱动的 [message_stream_terminal_fault_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_terminal_fault_e2e.rs) **1/1**（约 34.4s）真实停止/启动 PostgreSQL、Redis、NATS 容器：PG 故障后重试收敛、Redis 停机期间 PG 终态仍提交、Redis 恢复后超时调度恢复、NATS 停机期间持久化仍完成。8.12 的 [message_stream_state_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_state_e2e.rs) **1/1** 回归通过；Collaboration unit **62/62**。workspace check、Collaboration scoped fmt check 与 Integration Clippy 通过（Collaboration 既有 lib 19 个警告保留）；workspace-wide fmt 检查当时命中与本任务无关的文件格式差异（`cargo-fmt-all-check.log`，本任务未修改这些文件），因此本任务门禁只记录 `syncwave-collaboration` 范围格式检查，详情见任务证据报告。
- **边界**：8.13 已实现 v5 WS `stream.chunk`/`stream.completed`、双 Gateway 多客户端与在线结束帧，并通过断线 HTTP 恢复 E2E；8.15 仍负责完整历史/同步/搜索/无重复丢失矩阵。本任务的 NATS 故障测试只证明持久化不依赖 NATS；WS 结束帧由后续 8.13 证据验证，不属于本任务的故障测试结论。Redis 数据完全丢失后，已写入 PostgreSQL 终态任务的结束流可恢复并收敛，但丢失前未结束流的未持久 packets 以及已丢失的批次幂等历史不会凭空重建；未设置独立终态 DLQ，失败任务持续按退避重试直至成功或人工处理。未新增数据库迁移；未重启/切换 live 服务、未触碰用户数据。

## 11. 8.8 实现状态（2026-12-19）

- **迁移 0012 与回填**：`0012_message_search_worker.sql` 为 `message_search_tasks` 增加 `attempts/available_at/last_error_code/updated_at`、非负/错误码长度 CHECK 与 `(available_at, created_at, message_id)` 索引，并为当前最终 `messages` 逐条写入当前版本任务（`recalled_at IS NULL` → `upsert`，否则 → `delete`）；既有同键任务通过 `ON CONFLICT` 保留。迁移不新增表、外键、UUID、触发器或旧版本兼容分支；回填对象是当前唯一最终版本的消息行。
- **投影与文本提取**：`collaboration-search-worker` 通过 durable `message_search_tasks` 任务（`FOR UPDATE SKIP LOCKED`）维护 `message_search_documents`，不调用搜索查询 API，不修改权威 `messages`。`message_search_documents.content` 保存从最终 `content` 提取的可搜索文本：普通文本原样；JSON 递归取字符串值（键和数字不索引）；文件/媒体类只取 `file_id` 等受控字符串，不读取对象字节；`stream` 仅在规范 `end=true` 终态版本后提取 `type`/`content`/拼接后的 `packets` 文本，`end=false` 初始流消息不进入搜索投影；同时按 `message_version` 版本守卫，旧任务不会覆盖新版本。
- **删除/陈旧/重试/恢复**：`operation=delete`、`recalled_at` 已置位或 message 缺失时删除投影；旧版本任务跳过并删除任务行；任务版本领先于消息版本的暂态条件记录 `attempts/last_error_code=message_search_version_pending` 并按有界指数退避重试。Worker 重启从 PostgreSQL 继续；没有独立搜索 DLQ/人工终止状态。
- **重建工具**：`collaboration-search-rebuild` 做一次事务内的运维重建：删除无对应消息的孤儿任务和孤儿投影，按当前最终 `messages` 重新入队（已存在同键任务时重置 attempts/available_at/last_error_code），由 Worker 异步重建；不提供新的 HTTP 管理端点，不改消息表。
- **真实依赖验证**：隔离 113 栈（全新 Collaboration PostgreSQL **12 个迁移**、16 分片 NATS、真实 Identity/Redis/Files）上，`migration_contract` **5/5**（含新增 0012 迁移回填真实 PG 测试）、`schema_contract` **1/1**、[message_search_worker_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_search_worker_e2e.rs) **1/1**（0.69s，真实 `collaboration-search-worker` 与 `collaboration-search-rebuild` 进程；覆盖文本/递归 JSON/文件身份提取、未完成 stream 不投影、stream 终态重投影、delete/recall 移除、陈旧版本跳过、真实版本待定重试、Worker 停止/重启持久化、投影丢失后重建、孤儿清理与任务/文档计数，Worker 不改 message）、8.14 终态 E2E **1/1**（7.93s）；Collaboration unit **65/65**；workspace check、任务文件 Rustfmt、Collaboration clippy exit 0（既有 lib 19 个警告保留）。包级 fmt 观察仍命中与本任务无关的 `stickers.rs` 与 `tests/message_pipeline_v5_e2e.rs` 格式差异（exit 1，非本任务门禁；未修改这些文件）。详见 任务 8.8 REPORT。
- **边界**：搜索查询 API/权限/分页/错误与 `search_unavailable` 映射仍属 8.9；真实语料查询/重建性能、EXPLAIN、索引大小与延迟预算仍属 8.10（随后由 §13 完成）。用户删除/物理删除/清除/未来撤回路径对搜索任务的完整生产端接线与读穿一致性仍由 8.6/8.7 完成（本任务 Worker 已支持 delete 任务，迁移 0012 也为既有 recalled 行生成删除任务）；本任务未新增客户端 UI，未执行最终独立验收，未切换 live。

## 12. 8.9 实现状态（2026-12-19）

- **端点与请求校验**：实现 `POST /v1/messages/search`（外部认证路由）。请求 `deny_unknown_fields`：`query` 必填 1..512 UTF-8 字节且拒绝 NUL；`room_ids` 省略表示全部有权会话，否则 1..100 个唯一 SnowflakeId（请求 JSON 使用十进制字符串）；`content_types` 省略表示全部可搜索注册 token，否则 1..50 个唯一 token（当前搜索集合为 `text/plain/image/voice/video/file/sticker/custom/stream`）；`from`/`to` 为 RFC3339、from 包含/至多排他且 `from < to`；`limit` 1..100，默认 50；`cursor` 为不透明游标。字段错误、重复/空列表、未知 content type、非法时间、超限和未知字段返回 400；非法或跨用户游标返回 `invalid_cursor` 400；无 Bearer 返回 401 `unauthorized`。响应 `{messages:[MessageView], next_cursor?}`，无 `total`，末页省略 `next_cursor`；不返回搜索文本或投影内部字段。
- **匹配与版本**：查询只从 `message_search_documents` 连接权威 `messages`，要求 `m.version = d.message_version`、`d.content_type = m.content_type`、`m.recalled_at IS NULL`，只返回当前搜索内容类型。关键字以 PostgreSQL `lower()` 和常见 Unicode full-fold 扩展（如 `ß/ẞ→ss`、终态 `ς→σ`、`µ`、`ſ`、兼容连字及常见希腊符号变体）对投影文本和查询做子串匹配，不使用语言猜测/词干化，不用 LIKE 通配符；JSON 键/数字不进入投影，文件类型只索引受控身份字符串，stream 只索引终态正文和拼接 packets。
- **权限与可见性**：只连接 `r.status='active'` 且 `rm.left_at IS NULL` 的当前 active 成员，并强制 `m.room_seq > GREATEST(rm.join_seq, rm.min_seq)`（加入边界与用户清除下界）。调用者自己的黑名单会从自己的结果中排除其拉黑发送者的消息；被他人拉黑不会反向过滤或暴露给被拉黑方（其历史可见性不变）。`room_ids` 中无权/不存在/已解散房间不返回行也不提供存在性 oracle。隐藏会话不删除历史，搜索按同一消息可见性边界执行。用户删除/物理删除/销毁（8.6/8.7/8.18）及未来撤回路径的生产端字段尚未实现，须由相应任务扩展该查询谓词；7.7 的保留/销毁清理已通过推进本用户 `min_seq` 接入本查询的可见性下界并在 7.7 真实测试中验证；已接受未持久化消息没有 `messages`/投影行，不会出现；索引延迟期间当前消息仅延迟可见，不伪造。
- **分页与排序**：结果按 `(created_at DESC, message_id DESC)` 稳定排序；游标编码调用者 ID、末行 `created_at` 微秒与 message_id（`ms1`），换调用者使用返回 `invalid_cursor`。分页使用严格行比较，不用 OFFSET；查询时重新执行当前权限/版本/清除/撤回/黑名单过滤。`from` inclusive / `to` exclusive 使用消息 `created_at`。
- **依赖失败与错误**：搜索 SQL/连接/解码失败统一映射 503 `search_unavailable`（内部只记录 `message_search_query_unavailable`，不伪装空数组）；Identity 认证本身不可用仍按外部认证的 `dependency_unavailable`。真实 PostgreSQL runtime SELECT 权限撤销会使查询返回 503，恢复权限后立即恢复 200。
- **真实依赖验证**：隔离 114 栈（全新 Collaboration PostgreSQL **12 个迁移**、真实 Redis/NATS/Identity/Files）上，[message_search_api_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_search_api_e2e.rs) **1/1**（11.44s）启动真实 `collaboration-server`/`collaboration-search-worker`，用真实 Identity 注册 4 个用户、真实 PostgreSQL 播种 4 个房间与 23 条持久消息/durable task，覆盖：5 文件身份/全部 8 搜索类型、JSON 字符串值与键排除、中文/德语 ß/希腊大小写、房间/成员/加入边界/已离开/已解散/未授权房间、黑名单正向过滤与反向隐私、稳定分页/游标/跨用户游标、from/to 边界、18 组非法请求、撤回与清除查询时过滤、真实 503 权限失败及恢复、持久化后未消费任务不可见、Worker 重启消费后可见；Marker：`message_search_api_e2e=ok initial_docs=21 final_docs=22 page_messages=5 content_types=8 file_types=5 room_scope=true blacklist=true blacklist_privacy=true join_boundary=true left_member=true disbanded_room=true clear=true recalled=true index_delay=true search_unavailable=true invalid_requests=true`。回归：8.8 搜索 Worker/重建 E2E **1/1**（0.67s）、8.14 终态 E2E **1/1**（7.96s）、`migration_contract` **5/5**、`schema_contract` **1/1**、Collaboration unit **70/70**；workspace check、任务文件 Rustfmt、任务相关 Clippy exit 0（既有 lib 19 个警告保留）。包级 fmt 观察仍只命中未由本任务修改的 `stickers.rs` 与 `tests/message_pipeline_v5_e2e.rs`（exit 1，非门禁）。
- **边界**：8.10 仍负责真实语料/EXPLAIN/索引/查询与重建时限（随后由 §13 完成）；本任务查询用 casefold SQL 表达式，当时尚未建立可索引的折叠列/全文或 trigram 索引，不能作为性能验收。未逐码点审计全部 Unicode casefold 特殊映射（已覆盖常见展开并在真实 PG 验证 ß/ẞ、希腊大小写、中文、ligature 单元测试）；未对已接受未持久化消息单独构造消息主链 E2E（其无权威行/投影行，搜索不返回）。用户删除/物理删除/销毁（8.6/8.7/8.18）及未来撤回任务生产端接线仍归相应任务；7.7 的保留清理已推进并验证搜索的 `min_seq` 可见性过滤；隐藏会话不删除历史；客户端搜索 UI 归 11.x。未新增迁移/依赖、未执行最终独立验收、未切换 live。

## 13. 8.10 实现状态（2026-12-19）

- **迁移与索引**：新增 [0013_message_search_grams.sql](../../syncwave-rust/services/collaboration/migrations/0013_message_search_grams.sql)，定义 `syncwave_search_fold(text)`（`lower` + 24 个常见 full-fold 替换）、`syncwave_search_document_grams(text)`（折叠文本的去重 1/2/3-gram 数组）和 `syncwave_search_query_grams(text)`（查询长度 ≤2 用整串，否则 trigram 数组）；三函数为 `LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE`，撤销 PUBLIC EXECUTE 并只授予 `syncwave_collaboration_runtime`。建立 `message_search_documents_grams_idx`：`USING GIN (public.syncwave_search_document_grams(content))`。迁移不创建扩展（不依赖 `pg_trgm`）、表、外键、触发器或 UUID，不重写现有投影；对空库和新栈迁移一次即生效。真实 `migration_contract` **6/6** 覆盖 0013 的函数语义/权限/GIN 索引/实际应用；`schema_contract` **1/1**。
- **查询与计划**：`MESSAGE_SEARCH_SQL` 在权威连接前加入 `WITH matched AS MATERIALIZED (...)`：按 `content_type`/可选 `room_ids` 预过滤，先以 `syncwave_search_document_grams(d.content) @> syncwave_search_query_grams($8)` 和折叠 `strpos` 生成精确候选，再以原有版本/类型/active 房间/active 成员/`room_seq > GREATEST(join_seq,min_seq)`/撤回/黑名单条件连接 `messages`，继续按 `(created_at DESC,id DESC)` 排序并使用原 `ms1` 游标和 `limit+1`。物化 CTE 是保证多房间成员场景仍走 GIN 的必要条件：无 CTE 时真实 high-fanout 调用者会使 PostgreSQL 选择 room_members/messages + 主键回表（实际 200ms 级计划），而不是 grams GIN；本任务在真实 80k 语料上验证了修正后的计划。12 个查询形状均保存 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；`message_search_documents`/`messages`/`rooms`/`room_members` 无 Seq Scan，11 个形状使用 `message_search_documents_grams_idx`，单房间 `room_ids` 形状使用已有 `message_search_documents_room_created_idx`。`message_search_documents` 的基准期 `seq_scan` 增量为 0（`docs_seq_scan_delta=0`），并记录 grams 索引扫描增量。查询不增加 OFFSET、不降级为内存过滤。
- **语料与重建**：8.10 的 [message_search_performance_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_search_performance_e2e.rs) 在全新 115 栈（13 迁移）上以确定性种子持久化 **9,007 房间、80,128 消息（72,116 text/plain、8,012 custom JSON）、72,056 基准成员**；查询阶段真实 Identity 用户加入全部基准房间后基准成员为 81,063。`collaboration-search-rebuild` 入队 80,164（含 36 条既有正确性夹具），一个真实 `collaboration-search-worker` 将基准投影构建至 80,128 文档且任务归零：`enqueue_ms=1666, worker_ms=340440, total_ms=342106`；随后真实 `REINDEX INDEX CONCURRENTLY message_search_documents_grams_idx` 为 12,768ms；重建后 grams GIN 索引 10,297,344 字节、`message_search_documents` 索引合计 20,627,456 字节、表 31,342,592 字节。预算为 total ≤600,000ms、REINDEX ≤60,000ms、grams 索引 ≤67,108,864 字节，全部达标。
- **真实 API 延迟**：真实 server + Identity + PostgreSQL + GIN 索引 + 真实 HTTP 客户端上，1/5/10 并发各 2,400 次（12 个查询形状 ×每形状 200 次，共 7,200 次、0 失败）；三层整体 P50/P95/P99 为 **7.031/35.025/40.415ms、9.818/50.394/57.122ms、17.713/57.741/67.462ms**（预算每层 P95 ≤80ms、P99 ≤100ms）。吞吐为 104.9/369.9/467.9 rps；最慢的 `broad` 形状（`commonword`，3,815 命中）在 c=10 的 P95/P99 为 70.822/77.432ms。查询时记录栈内 server CPU/RSS 24.66%/98.19%/128.08% 与 27,140/29,804/32,048KB、PG 连接上限 5/8/8、active 上限 2/6/6、锁等待上限 0，并由宿主机 Docker stats 在基准窗口采样测试容器/PostgreSQL 的 CPU/内存（最大 179.18%/79.13MiB 与 405.13%/204.2MiB）；完整原始记录见 任务 8.10 REPORT。
- **边界与残余**：本任务只实现搜索性能预算、真实语料验证、索引/EXPLAIN/重建时延和查询物化候选策略；用户删除/物理删除/销毁（8.6/8.7/8.18）及未来撤回生产端对搜索谓词的扩展仍归相应任务；7.7 的保留清理已推进并验证搜索的 `min_seq` 可见性过滤；1/5/10 分钟、500 成员/50 发送者持续矩阵和完整多客户端矩阵仍归 8.17；未执行最终独立验收，未新增客户端搜索 UI。8.10 的真实性能验证是当前实现的独立自测，不改变 8.9 的接口语义；包级 fmt 观察仍只命中未修改的 `stickers.rs` 与 `tests/message_pipeline_v5_e2e.rs`（exit 1，非门禁），本任务文件 Rustfmt、workspace check、Clippy（既有 19 个 lib 警告保留）均通过；`social-it`/live 未触碰，未提交/推送/归档/部署。

## 14. 8.15 实现状态（2026-12-19）

- **测试范围**：[message_stream_ws_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_ws_e2e.rs) 的原 8.13 真实流程在任务 8.15 中扩展为完整多客户端矩阵：真实 `collaboration-server`、`msgtransfer`、`msgpersist`、`stream-terminal`、`search-worker`、`realtime-push` 与两个 `realtime-gateway`；真实 PostgreSQL 17.11（13 迁移）、Redis 7.4、NATS 2.11、Identity、Files；4 个真实 WS v5 客户端（A/B 两用户各两设备，跨两个 Gateway）。覆盖初始 Stream 创建与 `message.created` 推送、3 个 `stream.chunk` 在线帧、A2 断开 Gateway B 后在 Gateway A 重连并用真实 HTTP stream 补齐离线 chunk、end 后的前置无完成帧、终态 Worker 启动后的 `stream.completed`、最终信封/版本/游标/metadata。
- **新增验证**：逐客户端断言 `stream.chunk` 的 `start_index=0/1/2` 与 `stream.completed` 恰一次（`chunk_count`/`event_count`），防止重复或丢失；真实 A 与 B 的历史读取均返回最终信封、`content_type=stream`、`version=2`；通过 Gateway A 与 Gateway B 的公开 `GET /v1/sync` 分别以 A 和 B token 读取，`rooms` 项的 `last_change_seq`、`last_message.id/content/version` 与最终状态一致；终态 Worker 提交后启动真实 `collaboration-search-worker`，以真实 HTTP `POST /v1/messages/search`（query=`world`、room 过滤）等待并验证目标消息最终内容/版本。旧的 8.13 marker 保留在同一真实流程中，旧 8.13 报告作为档案。
- **真实结果**：消息流 E2E **1/1**（10.71s），最终 marker 为 `stream_full_matrix_e2e=ok ... history_a=true history_b=true sync_gateway_a=true sync_gateway_b=true sync_b_user=true search_worker=true search_after_terminal=true final_version=2 final_content_match=true`（另有原 8.13 marker）；回归 8.14 终态正常 E2E **1/1**（8.90s）、8.12 Stream 状态 E2E **1/1**（9.42s）、8.9 搜索 API E2E **1/1**（12.89s）、Collaboration unit **69/69**、Realtime unit **85/85**。Post-test PostgreSQL：目标消息 `version=2`、最终 packets `["Hel","lo ","world"]`、`room_events` 含 `message.created`(change_seq=1) 与 `stream.completed`(change_seq=2)、目标终态任务 0、目标搜索文档 1 条、全部搜索任务 0；post-test 另有 1 个非目标终态任务，来自随后运行的 8.12 状态回归夹具（目标消息终态任务为 0；未清理该回归夹具）。`cargo check --workspace --locked`、任务文件 Rustfmt、Collaboration+Realtime Clippy 通过；包级 fmt 观察仅命中未由本任务修改的 `stickers.rs`、`message_pipeline_v5_e2e.rs` 与 `services/realtime/src/push.rs`（exit 1，非本任务门禁；未修改这些文件）。
- **边界**：本任务只扩展真实多客户端流式 E2E 与证据，无生产代码、迁移、依赖或 live 变更；完整 8.17 长窗口/500 成员/50 发送者消息矩阵、8.2/8.3/8.6/8.7 剩余消息能力、客户端 UI 与最终独立验收仍未完成。未提交/推送/归档/部署；未触碰 `social-it` 或 live。详见 任务 8.15 REPORT。
