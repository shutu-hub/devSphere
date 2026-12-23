# 同频消息能力验收计划（任务 8.1）

日期：2026-12-18（Asia/Shanghai）；对应 [tasks](../../openspec/changes/im-core-capabilities/tasks.md) 8.1（计划冻结）；配套 [消息契约](im-messages-contract.md)、[Options 与处置契约](im-message-options-disposition-contract.md)、[消息主链验收计划](im-message-pipeline-acceptance-plan.md)、[会话验收计划](im-conversations-acceptance-plan.md) 和 [总体验收计划](im-core-capabilities-acceptance-plan.md)。

状态：**8.1 计划冻结；8.2 全部注册内容类型、voice/video 媒体校验与 private_chat 服务端派生已实现并通过真实依赖测试；8.3 简单/批量发送、业务通知、通知副本与策略幂等已实现并通过真实依赖测试；8.4 发送结果/服务端时间、8.5 读取、8.6 用户/物理删除与清除联动、8.7 Redis/PG 读穿与文件/Sticker 来源一致性、8.8 搜索投影队列/Worker/重建/迁移回填、8.9 搜索查询 API、8.10 搜索性能预算/索引重建、8.11 Stream 初始创建、8.12 Stream 片段状态/HTTP 追加读取、8.13 WS 在线流式帧、8.14 Stream 终态持久化/完成读取、8.15 Stream 多客户端/历史/同步/搜索端到端验证、8.16 消息选项到 Push/会话/Notifications 传播已实现并通过真实依赖测试**——8.17-8.18 的完整多客户端矩阵、最终契约/搜索 allowlist 收口尚待实现与本计划执行。任务 8.1 只做契约/清单/计划/OpenSpec 检查和文档证据，不把计划覆盖当运行通过。

**8.2 执行状态（2026-12-19，已勾选）**：真实隔离 151 栈（PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17、MinIO；Identity 3/Collaboration 21/Files **5**/Notifications 3 个迁移）上，Files 媒体上传探针/`duration_ms` 写入与 `voice`/`video` reserve 校验、`room_members.is_private_chat` 会话设置到 11 键 Options 的服务端派生、幂等/冲突指纹已完成。E2E 退出 0：15 条非 Files 新内容（13 持久、2 Ephemeral；7 项非法无副作用，15 类型重试/内容/类型/选项冲突）、5 条 Files 类型（5 条历史/未读、5 个 Files 引用、100ms WAV/1500ms MP4 时长、10 项非法/超限和 3 项媒体 use_kind 不匹配无副作用）、5 个真实 MP3/OGG/M4A/MP4/WebM 样本探针、24 例真实 Options×`private_chat` 矩阵（8 持久消息、8 未读、4 项 `invalid_option` 无副作用）和全部 21 个注册类型的 37 项类型错误/超 64 KiB 拒绝矩阵。Files unit 34/34、Collaboration unit 76/76、Web Files policy 17/17、Web typecheck 退出 0。证据见 任务 8.2 完成报告。8.2 不扩展搜索查询 allowlist；该收口与完整 8.17 压力矩阵归 8.17/8.18。

**8.3 执行状态（2026-12-19，已勾选）**：真实 namespace 147 当前工作树验证简单发送、批量（3 accepted/5 failed、重试/冲突）、业务通知（平台管理员/Identity level-3、11 项负向无副作用、无好友 direct、active/disbanded 群、send_msg×reliability 四组合、11 键 Options、2 个副本、真实 WS/历史/PostgreSQL 5 行、未读 2/0、简单发送）与策略幂等；批量及业务通知 E2E 退出 0，Collaboration unit 75/75。边界：`offline_push=false`、Notifications provider 属 9.x、Identity 无 disabled 用户状态、原通知与普通副本均按 messages 行保存（UI/列表分叉与完整矩阵归 11.3/8.17）。证据见 任务 8.3 REPORT。

**8.6 执行状态（2026-12-19，已勾选）**：真实隔离 149 栈（PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17、MinIO；Identity 3/Collaboration 20/Files 4/Notifications 3 个已应用迁移；真实搜索 Worker、Files Worker、消息主链与双 Gateway）上，用户删除、平台管理员按 ID/按 seq 物理删除、clear/clear-all 与搜索/文件引用/撤回混合 E2E 退出 0（`message_delete_e2e.mjs`）。MSG-DEL-02 覆盖调用者隔离、其他成员/共享序号不变、重复删除幂等、跨房间/非房间/非成员无部分写入、history/by-seq/search/read-state/公开 `/v1/sync`/conversation.changes 排除、真实用户删除事实表与第二设备收敛；MSG-DEL-03 覆盖平台管理员限制、内容擦除、墓碑版本/`room_events` 不变量、search delete 任务/投影清理、重复与跨房间目标无部分写入、Files Worker 真实释放引用；MSG-DEL-04 覆盖 clear/clear-all 后搜索不复活、B 清除不影响 A/C、用户删除事实保留与真实 Redis/SQL 栈；按 ID/按 seq 并发物理删除同一目标只产生一次变化/事件。MSG-DEL-01 的既有撤回实现继续通过内容擦除/历史/search delete 任务回归，既有 WS 无正文 recall 证据仍按对应任务报告。详见 任务 8.6 REPORT。边界：8.7 已完成 Redis/缓存读穿、文件授权/Sticker 来源与 push 资格删除过滤；WS 墓碑实时传播、8.2 媒体/选项缺口、8.17/8.18 完整矩阵与 11.x UI 未包含。

**8.7 执行状态（2026-12-19，已勾选）**：真实隔离 150 栈（15 个容器；PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17、MinIO；Identity 3/Collaboration 21/Files 4/Notifications 库 3 个已应用迁移；Files Worker、搜索 Worker、消息主链、双 Gateway）上，真实双设备 E2E 退出 0（`message_readthrough_e2e.mjs`）。文件授权：B 用户删除/clear 后 file-grants 对 B 为空、C 仍可签发；C 的新 grant 经真实 Files access-url 200/redirect 302，B 无 grant 时两者 404；物理删除后 A/C grant 均为空且 Files 引用/Outbox 释放；用户删除保留共享引用。Sticker 来源：B 用户删除/clear/第二次 Redis-upper clear 后均 403 `sticker_favorite_source_not_visible`，C 在可见时均可添加；物理删除后 C 也 403，B 的拒绝收藏行 0、C 的可见收藏 3。消息读取：B 用户删除后 stream GET 404、A/C 仍 200，物理删除后 A/C 404。离线推送：B 用户删除后 push-eligibility 返回 `ineligible:message_not_visible`、C 仍 eligible，fanout-candidates 排除 B 并保留 C。Sync：物理墓碑后 C 的 conversation/rooms 最新消息为 content 空、version/recalled_by 正确的 textTomb 墓碑。Redis/PG pending 读穿：msgpersist 停止时 pending image/sticker 仅存 Redis，C 可见并取得缓存 grant，B clear 后 B grant/Sticker 来源拒绝、C 仍可；20 路 B/C 并发 grant 读全部 B=0/C=1；msgpersist 恢复后消息落 PG，B 历史仍为空、C 可见，B 的 `/v1/sync` 最新消息仍为 null。详见 任务 8.7 REPORT。边界：已签发 ≤30s Files grant/URL 不追溯撤销且不续期；WS 墓碑实时传播、8.2 媒体/选项缺口、8.17/8.18 完整矩阵与 11.x UI 未包含。

**7.7 后续状态（2026-12-19）**：会话保留/销毁清理 Worker 已实现（见 任务 7.7 REPORT），通过真实到期推进每用户 `min_seq`；8.9 搜索查询与 10.x 文件授权的 `min_seq` 过滤在 7.7 真实用例中验证。用户删除/物理删除已由 8.6 实现，8.7 已完成读穿与文件/Sticker/push 读取一致性；销毁/WS 墓碑传播仍归 8.18 与后续 UI 收口。

**8.4 执行状态（2026-12-19）**：`GET /v1/messages/send-status` 与 `GET /v1/messages/server-time` 已实现。真实 PostgreSQL/Redis/Identity 的 [message_status_integration.rs](../../syncwave-rust/services/collaboration/tests/message_status_integration.rs) **2/2** 覆盖 accepted/persisted/failed/not_found、真实服务端时间与毫秒一致性、未认证/非法 query、跨用户隔离、查询不创建幂等键、失败状态覆盖 accepted 及 accepted marker 清理、损坏状态 503；真实 server+`collaboration-msgtransfer`+`collaboration-msgpersist` 进程的 [message_send_status_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_send_status_e2e.rs)（ignored）**1/1** 覆盖真实 accepted→persisted→`room_seq_conflict` failed、worker `message_persist_poison` 日志与真实 server-time。证据见 任务 8.4 REPORT。真实 Redis/PostgreSQL 容器级停机 HTTP 503 留给 12.3；失败查询状态为 Redis 运维记录，持久失败载荷由 DLQ 保存。

**8.11 执行状态（2026-12-19）**：`stream` 初始规范信封已进入正常消息主链。真实 server+msgtransfer+msgpersist 进程的 [message_stream_create_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_create_e2e.rs) **1/1** 覆盖初始信封/选项拒绝、超限 413 `payload_too_large`、非成员权限一致性、真实接受→真实 worker 持久化（`room_seq=1/version=1`）、同键幂等重试、同键不同内容冲突、搜索任务写入及真实成员 history 读取；Collaboration unit **55/55**（含规范信封负向样例）。该证据只覆盖 `MSG-STREAM-01` 的初始创建/持久化前置与 `MSG-REG-01` 的 Stream 子集；追加/读取/位置幂等/超时后续由 8.12 完成，终态/WS 在线帧由 8.14/8.13 完成，完整多客户端矩阵仍由 8.15 继续，不声明 MSG-STREAM-01/02/03/04 完整通过。详见 任务 8.11 REPORT。

**8.12 执行状态（2026-12-19）**：HTTP Stream 追加/读取和 Redis 状态机已实现：持久化 Stream 行首次访问惰性建立 Redis 状态，真实 active 成员/可见性/原 sender 校验，连续 start_index、批次历史幂等、位置/内容/end 冲突、ended/expired、10 分钟活动 deadline、每批和最终信封 64 KiB 限制、非持久化 accepted 的 503 pending；Redis 状态在真实 server 重启后恢复。真实 server + 真实 PostgreSQL/Redis/Identity 的 [message_stream_state_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_state_e2e.rs) **1/1**（8.38s）覆盖真实 HTTP 并发 CAS（一成功一冲突）、同请求并发幂等、乱序、重复、超限 413、由真实 11 分钟前 created_at 推导的 expired、真实 server 重启和后续 end/ended；Collaboration unit **60/60**。该证据使用真实 PostgreSQL fixture 持久 Stream 行（8.11 已独立验证真实发送→接受→worker 持久化），并额外验证未持久化 accepted marker 的 503 pending；只覆盖 `MSG-STREAM-02` 的 HTTP/Redis 并发、乱序、重复、超时与限制及 `MSG-STREAM-01` 的初始状态/追加/读取部分，不覆盖 WS `stream.chunk`/`stream.completed`、终态任务/PostgreSQL 终态内容/completed、Gateway 端到端或 MSG-STREAM-04。终态任务与 completed 由 8.14 实现，WS 流式帧由 8.13 实现，完整多客户端矩阵由 8.15 继续；详见 任务 8.12 REPORT。

**8.13 执行状态（2026-12-19）**：v5 在线流式帧已实现：Collaboration append 在 Redis CAS 成功后发布 `stream.chunk`（按当前可见成员广播，包含发送者；无 metadata），`collaboration-stream-terminal` 仅在 PostgreSQL 终态事务提交后发布 `stream.completed`（最终信封/版本/change_cursor/metadata/时间；NATS 失败只记录，不阻塞持久化终态）；`realtime-push` 严格解码校验并按 `room_seq` 可见成员/完成帧 sender_sync 投递，Gateway `NodeDelivery` 允许并校验两种 v5 帧；未新增客户端命令或订阅帧，断线缺口通过 HTTP stream 读取恢复。真实 server+msgtransfer+msgpersist+stream-terminal+realtime-push+双 Gateway + PostgreSQL/Redis/NATS/Identity 的 [message_stream_ws_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_ws_e2e.rs) **1/1**（9.14s，4 客户端/2 用户×2 设备）覆盖真实创建/持久化、3 个 chunk 在线交付、A2 断开 Gateway B 后经 Gateway A 重连并 HTTP 补齐离线 chunk、继续接收 live chunk、end 后终态 worker 未启动时无 `stream.completed`、启动 worker 后终态帧与 PG 最终内容/version=2/change_cursor/HTTP completed 一致。Realtime unit **85/85**、Collaboration unit **62/62**；8.14 终态正常/故障 E2E **1/1** 与 8.12 状态 E2E **1/1** 回归。只覆盖 `MSG-STREAM-01` 的在线帧与终态后帧部分、`MSG-STREAM-04` 的双 Gateway/多客户端/断线 HTTP 恢复/完成帧子集；8.15 仍负责完整历史/同步/搜索/无重复丢失矩阵。详见 任务 8.13 REPORT。

**8.14 执行状态（2026-12-19）**：Stream 终态持久任务已实现：`end=true` 追加在成功返回前写入真实 PostgreSQL `message_stream_terminal_tasks`，Redis 活动索引发现超时流并写入同一任务；`collaboration-stream-terminal` 在单个本地事务中更新最终信封/消息版本/房间变更序号与活动时间/`room_events(stream.completed)`/搜索任务，成功后删除任务，失败按有界退避重试。`GET /v1/messages/{id}/stream` 仅在 PostgreSQL 提交后返回 `completed=true`、`message_version` 与真实 `change_cursor`；Redis 状态键丢失时可从持久终态任务恢复 packets 且不提前报告完成。真实 server/worker + PostgreSQL/Redis/Identity 的 [message_stream_terminal_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_terminal_e2e.rs) **1/1**（约 7.8s）覆盖 ended/expired、worker 停止与重启、真实 PG 版本冲突重试、Redis 状态键丢失恢复、历史/搜索任务/房间摘要与完成读取；宿主机协调真实容器停止/启动的 [message_stream_terminal_fault_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_terminal_fault_e2e.rs) **1/1**（约 46.3s 回归）覆盖 PostgreSQL/Redis/NATS 故障和重启，Redis 停机期间 PostgreSQL 终态仍提交、Redis 恢复后超时调度恢复、NATS 停机期间持久化仍完成。8.12 状态测试 **1/1** 回归；Collaboration unit **62/62**。该执行覆盖 `MSG-STREAM-03` 的持久任务/PG 终态/版本与变更日志/搜索任务/超时与故障重试/`completed` 读取部分；8.13 随后已实现 WS `stream.completed`/`stream.chunk`、双 Gateway 多客户端与断线恢复，8.15 仍负责完整历史/同步/搜索/无重复丢失矩阵，不能把 8.14 的持久化结果当作完整 WS 矩阵交付通过。详见 任务 8.14 REPORT。

**8.15 执行状态（2026-12-19）**：在真实隔离 116 栈（PostgreSQL 17.11、**13 个迁移**、NATS 2.11、Redis 7.4、MinIO、Identity、Files）上，[message_stream_ws_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_stream_ws_e2e.rs) 的真实双 Gateway 多客户端 E2E 已扩展并运行（4 客户端/2 用户×2 设备，真实 `collaboration-server`、`msgtransfer`、`msgpersist`、`stream-terminal`、`search-worker`、`realtime-push`、两个 `realtime-gateway`）：覆盖真实初始 Stream 创建与 `message.created` 推送、3 个 `stream.chunk` 在线交付、A2 断开 Gateway B 后在 Gateway A 重连并通过 HTTP stream 补齐离线 chunk、`end` 后终态 Worker 未启动时无完成帧、终态提交后的 `stream.completed`、发送者/成员的历史读取、`/v1/sync` 双 Gateway 与另一成员同步一致、终态后的搜索 Worker 与 `POST /v1/messages/search`，并逐客户端断言 chunk/completed **恰一次**（无重复/丢失）而非仅检查存在。本次测试 **1/1**（10.71s），marker：`stream_full_matrix_e2e=ok ... initial_create_push=true reconnect_http_recovery=true active_chunk_counts_exact=true offline_chunk_not_replayed=true completed_count_exact=true history_a=true history_b=true sync_gateway_a=true sync_gateway_b=true sync_b_user=true search_worker=true search_after_terminal=true final_version=2 final_content_match=true`；原 8.13 marker 仍在同一真实流程中，旧的 8.13 报告作为档案保留。回归：8.14 终态正常 E2E **1/1**（8.90s）、8.12 状态 E2E **1/1**（9.42s）、8.9 搜索 API E2E **1/1**（12.89s）、Collaboration unit **69/69**、Realtime unit **85/85**、migration_contract 在 13 迁移栈上通过；`final-validation-driver.log` `driver_exit_code=0`。Post-test PG 状态：目标 `messages.version=2`、最终信封 packets=`["Hel","lo ","world"]`、`room_events` 有 `message.created`(change_seq=1) 与 `stream.completed`(change_seq=2)、目标终态任务 0、`message_search_documents` 目标 1 条、搜索任务 0。边界：post-test 另有 1 个非目标终态任务，来自随后运行的 8.12 状态回归的 `state-one-*` 夹具（目标任务为 0；未清理该回归夹具）；完整 8.17 长窗口/500 成员/50 发送者消息矩阵、用户删除/销毁/保留（8.6/8.7）、完整客户端 UI（11.x）和最终独立验收仍未完成。详见 任务 8.15 REPORT。

**8.8 执行状态（2026-12-19）**：消息搜索投影与持久索引任务 Worker 已实现。迁移 0012 为 `message_search_tasks` 增加 `attempts/available_at/last_error_code/updated_at`、2 个 CHECK 与可用索引，并为全部当前最终消息写入版本任务（活跃→upsert，已撤回→delete）；`collaboration-search-worker` 消费持久任务，从普通文本/递归 JSON 字符串值/文件身份/终态 stream 的 `content` 与拼接 `packets` 提取可搜索文本，版本守卫避免旧任务覆盖新版本，未完成 stream 不投影，delete/recall/缺失消息删除投影，失败记录 attempts/last_error_code 并有界退避；`collaboration-search-rebuild` 重建当前最终消息任务并清理孤儿任务/投影，不提供新 HTTP 管理端点。真实 113 栈 12 个迁移上，`migration_contract` **5/5**（含新增 0012 回填测试）、`schema_contract` **1/1**、[message_search_worker_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_search_worker_e2e.rs) **1/1**（0.69s，真实 `collaboration-search-worker`/`collaboration-search-rebuild`，覆盖文本/JSON/文件、stream 终态门控、delete/recall、陈旧版本、版本待定重试、Worker 停止/重启、重建、孤儿清理和 5 文档计数）、8.14 终态 E2E **1/1**（7.93s）回归；Collaboration unit **65/65**；workspace check、任务文件 Rustfmt、clippy exit 0。该执行覆盖 `MSG-SEARCH-01` 的投影/JSON/中文关键字数据基础、`MSG-SEARCH-02` 的撤回投影移除子集、`MSG-SEARCH-03` 的持久队列/重试/重构，以及 `MSG-SEARCH-04` 的终态后索引门控；搜索查询 API、完整权限/分页/错误映射仍归 8.9，性能/EXPLAIN/重建时限仍归 8.10；未来撤回/删除生产端任务接线与读穿一致性仍归 8.6/8.7。详见 任务 8.8 REPORT。

**8.9 执行状态（2026-12-19）**：`POST /v1/messages/search` 已实现并接入外部认证路由：严格 JSON 字段校验（query 1..512 字节、room_ids 1..100 唯一、content_types 1..50 唯一、RFC3339 from/to、limit 1..100 默认 50、未知字段/空列表/越界/重复/非法游标 400）；结果从 `message_search_documents` 连接权威 `messages`，要求版本与类型一致、当前 active 房间/成员、加入边界、清除 min_seq、未撤回，且应用调用者自身黑名单；隐藏会话不删历史；不可读/已解散/不存在 room_ids 不泄露；排序 `(created_at DESC,message_id DESC)`，`ms1` 游标绑定调用者，from inclusive/to exclusive；查询失败映射 503 `search_unavailable`。真实 114 栈（12 迁移）上 [message_search_api_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_search_api_e2e.rs) **1/1**（11.44s，真实 server/Identity/PostgreSQL/搜索 worker，4 用户/4 房间/23 条消息，21→22 文档；覆盖全 8 搜索类型、5 文件身份、JSON 值/键排除、中文/德语 ß/希腊大小写、房间/成员/加入/离开/解散/拉黑/清除/撤回、分页与时间过滤、18 组非法请求、索引延迟和真实权限失败 503/恢复），8.8 Worker 回归 **1/1**（0.67s）、8.14 终态回归 **1/1**（7.96s）、migration_contract **5/5**、schema_contract **1/1**、Collaboration unit **70/70**。覆盖 `MSG-SEARCH-01` 全部过滤/排序/分页/非法请求，`MSG-SEARCH-02` 的成员/加入/清除/撤回/拉黑/房间状态子集，`MSG-SEARCH-03` 的查询依赖失败 503，以及 `MSG-SEARCH-04` 的终态 stream 可搜、未完成 stream 不投影；用户删除/物理删除/销毁（8.6/8.7/8.18）、隐藏会话专项 E2E 与 8.10 性能/EXPLAIN 尚未完成；7.7 保留清理已实现并在 7.7 用例中验证搜索的 min_seq 过滤，未来删除/撤回生产端接线归相应任务。详见 任务 8.9 REPORT。

**8.10 执行状态（2026-12-19）**：新增前向迁移 `0013_message_search_grams.sql`，用不可变 `syncwave_search_fold`/`syncwave_search_document_grams`/`syncwave_search_query_grams` 生成折叠后的 1/2/3-gram 数组并建立 `message_search_documents_grams_idx` GIN 索引；不启用 `pg_trgm` 扩展、不新增表/外键/触发器/数据回写，只向 `syncwave_collaboration_runtime` 授予三个函数 EXECUTE。查询改为物化候选 CTE（按内容类型/房间预过滤并强制 GIN gram 包含）后连接权威 `messages`/`rooms`/`room_members` 做版本/类型/成员/加入/清除/撤回/黑名单守卫和精确折叠 `strpos` 复核，保持 8.9 的语义、排序和 `ms1` 游标；CTE 防止多房间成员场景退化为扫描全部消息/投影。真实 115 栈（`collaboration_migrations=13`）上，[message_search_performance_e2e.rs](../../syncwave-rust/services/collaboration/tests/message_search_performance_e2e.rs) 的语料/重建测试真实播种 **9,007 房间、80,128 消息（72,116 text/plain、8,012 custom JSON）、72,056 房间成员**，重建工具入队 80,164（含 36 条既有正确性夹具）后由真实 Worker 构建 80,128 条基准投影；`PERF_REBUILD enqueued=80164 enqueue_ms=1666 worker_ms=340440 total_ms=342106 docs=80128 pending_tasks=0`，随后真实 `REINDEX INDEX CONCURRENTLY` 耗时 12,768ms，GIN 索引 10,297,344 字节（整个 `message_search_documents` 索引 20,627,456 字节、表 31,342,592 字节）。查询测试注册真实 Identity 用户并加入全部基准房间（基准房间成员 81,063；运行后栈总计 9,013 房间/80,164 消息/81,071 成员，含 36 条正确性夹具）后，对 12 种查询形状在 1/5/10 并发各采样 2,400 次（每形状 200 次，合计 7,200 次，0 失败）；三层整体 P50/P95/P99 分别为 **7.031/35.025/40.415ms、9.818/50.394/57.122ms、17.713/57.741/67.462ms**（预算为每层 P95 ≤80ms、P99 ≤100ms），最慢单形状（broad，3,815 命中）在 c=10 的 P95/P99 为 70.822/77.432ms；真实 HTTP 端到端含 Identity 与 PostgreSQL，吞吐 104.9/369.9/467.9 rps。保存了 12 个 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`：全部使用 `message_search_documents` 索引（11 个使用 `message_search_documents_grams_idx`，单房间过滤使用 `message_search_documents_room_created_idx`），`message_search_documents`/`messages`/`rooms`/`room_members` 均无 Seq Scan；运行期间 `docs_seq_scan_delta=0`、`grams_idx_scan_delta=6373`、锁等待上限 0。资源：栈内 c=1/5/10 服务端 CPU 24.66%/98.19%/128.08%、最大 RSS 27,140/29,804/32,048 KB、PG 连接上限 5/8/8、active 上限 2/6/6；宿主机 Docker stats 在基准标记窗口各 11 次采样，测试容器最大 CPU 179.18%/内存 79.13MiB，PostgreSQL 最大 CPU 405.13%/内存 204.2MiB。8.10 自测通过；本计划的 8.10 预算与实测值对照见 §3.7 后的冻结块和 任务 8.10 REPORT。用户删除/物理删除/销毁（8.6/8.7/8.18）和未来撤回生产端的搜索谓词仍归相应任务；7.7 保留清理已推进并验证搜索的 min_seq 可见性过滤；完整 1/5/10 分钟/500 成员/50 发送者矩阵仍归 8.17；未执行独立最终验收。

**8.16 执行状态（2026-12-19）**：真实隔离 140 栈（Identity/Collaboration/双 Realtime Gateway/Notifications server+worker/消息 Worker；PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17；迁移 3/15/3）上运行真实 E2E（任务 8.16 REPORT）：HTTP 发送的 default/not_offline_push/online_only 三种消息在真实 Gateway WebSocket 得到 `message.created`/`message.created`/`message.ephemeral`，11 键 Options 与预期完全一致；默认与 not_offline_push 持久化、B/C unread 各 +2、B history +2，online_only 不持久化/不增加未读；默认消息产生真实 Notifications `fanout_targets=1`、target B、JPush task 1，not_offline_push 与 online_only 均为 0；B/C 都注册 active JPush token，C 因 `recv_msg_opt=1`、D 因无 token、A 因发送者被排除；`offline_push_info` 的 title/desc/ex/sound 到达 intent，badge 不进入推送 payload。provider 为真实 JPush 适配器启用但 URL 指向不可达本地测试地址，**不宣称真实送达**；完整 8.2/8.18 内容类型/选项矩阵、UI/性能/故障仍待。本轮无生产代码/迁移变化。

**8.5 执行状态（2026-12-18）**：`GET /v1/rooms/{room_id}/messages/max-seq` 与 `POST /v1/messages/by-seq` 已实现并通过真实 PG/Redis/Identity/组消息读取测试；`MSG-PULL-01/02`、`MSG-READ-01` 的新增执行证据见 任务 8.5 REPORT。8.2、8.17-8.18 的场景仍未实现/执行（8.6 用户/物理删除与 8.7 读穿已完成；8.16、8.8、8.9、8.10、8.13 与 8.15 已实现）；本计划的冻结不等于整体通过。

## 1. 范围与证据规则

- 本计划覆盖 8.2-8.18 的最终消息能力：全部注册内容类型与发送选项、简单/批量/业务通知、发送结果/服务器时间、历史/序号/已读、撤回/删除/清除、搜索投影/API/重建、流式创建/追加/终态、推送/通知选项联动，以及真实故障/重启/性能和最终矩阵。8.16 已完成消息选项到 Push/会话/Notifications 传播及目标过滤；Notifications 的完整 provider 送达仍由 9.x 提供，8.1 只在消息侧规定选项/契约，不能把缺失的 Notifications 真实供应商当作已实现。
- 所有实现任务必须使用真实 PostgreSQL（迁移 0011 及后续消息相关迁移）、真实 Redis、真实 NATS JetStream、真实 Files/MinIO（涉及文件/媒体）、真实 Identity（涉及发送者/接收者/权限）和真实 Gateway/WS v5；涉及通知时使用真实 Notifications/供应商或按环境记 blocked。禁止 mock、内存替身、固定成功、SQLite、跨服务数据库访问、伪造供应商结果。
- 每个场景必须保存 revision/迁移版本、环境/端口、fixture 用户/房间/序号、命令/退出码、原始日志、SQL/事务结果、成功/失败分母和限制；不得记录密码、token、DSN、对象密钥或真实文件字节。失败/未执行项保持 failed/blocked，不被其他通过项抵消。
- 8.2 之前已有的少量类型/主链证据只能作为回归基线；不能冒充 8.2-8.18 的全矩阵通过。旧的 v4/旧 token/旧消息行不作为测试依据。独立验收由未参与实现的 Agent 执行；本计划不授权提交、推送、归档、部署、清库或切换 live。

## 2. 需求与场景映射

Requirement 标题与 [im-messages spec](../../openspec/changes/im-core-capabilities/specs/im-messages/spec.md) 逐条对应：

| Requirement | 验收场景 |
|---|---|
| 扩展发送选项与内容类型安全接入消息主链 | MSG-REG-01、MSG-OPT-01/02、MSG-SEND-01、MSG-FAIL-01 |
| 消息内容类型完整支持 | MSG-REG-01/02、MSG-OPT-01/02、MSG-E2E-01 |
| 简单/批量发送、业务通知与发送结果查询 | MSG-SEND-01/03/04、MSG-BATCH-01/02、MSG-BIZ-01/02/03 |
| 消息拉取、历史、序号与已读 | MSG-PULL-01/02、MSG-READ-01、MSG-FAIL-01 |
| 撤回、删除、清除与权限传播 | MSG-DEL-01/02/03/04 |
| 消息搜索 | MSG-SEARCH-01/02/03/04、MSG-PERF-01 |
| 流式消息创建、追加、读取与终态持久化 | MSG-STREAM-01/02/03/04、MSG-FAIL-01 |

## 3. 可执行场景

### 3.1 注册表、内容与选项

- **MSG-REG-01**：8.2 的真实发送/接受/持久化/历史读取逐一覆盖 `text/plain`、`image`、`voice`、`video`、`file`、`at_text`、`merge`、`card`、`location`、`custom`、`typing`、`quote`、`advanced_text`、`markdown`、`custom_not_trigger_conversation`、`custom_online_only`、`reaction_modifier`、`reaction_deleter`、`stream`、`business_notification` 和既有 `sticker`；每个类型至少覆盖合法样例、类型错误内容、超 64 KiB、历史/未读/推送处置符合契约。非法/未注册/数值型/内部 token 返回 `invalid_content_type` 且无消息/序号/搜索/推送副作用；未知 token 客户端保留（真实客户端 11.3 另行验证）。
- **MSG-REG-02**：同一 `(room_id,sender_id,client_msg_id)` 的内容/选项指纹覆盖新增类型和本契约强制的字段；同键不同内容、不同类型、不同影响选项返回 `message_conflict`；合法重试幂等，不生成第二条消息/序号。
- **MSG-OPT-01**：在真实主链上跑普通/typing/stream × `is_online_only`/`not_offline_push` × private_chat 的 24 组合及 11 个 Options 键，核对 accepted/created/ephemeral、无序号/有历史/未读/推送行为；`stream+is_online_only` 等非法组合在入队前拒绝且无副作用。
- **MSG-OPT-02**：验证本契约的额外内容类强制规则：`custom_not_trigger_conversation` 不产生会话更新/未读/离线；`custom_online_only` 只在线；reaction 两型无未读/离线/会话更新但可经历史恢复；`typing` 无历史；stream 必持久；通知 `is_send_msg` 副本按规则。真实多端/历史/搜索/推送都不能把临时消息误持久化或把强制 false 变成 true。
- **MSG-OPT-03**：验证 `senderNotificationPush` 不被客户端提交、不被服务端作为第 12 键输出；服务端 Option 对象始终恰好 11 键，客户端伪造 server fields 被拒。

### 3.2 发送、批量、业务通知、结果与时间

- **MSG-SEND-01**：认证 active 成员通过 HTTP 和 WS v5 真实发送合法单条消息，NATS 接受前不 ACK；`message.accepted` 不含 `room_seq`；随后真实 Redis 序号/JetStream/PostgreSQL/`message.created` 收敛；非历史/typing 只出现 `message.ephemeral`，不写历史/搜索/序号。
- **MSG-SEND-02**：相同幂等键的 ACK 丢失重试、并发发送和重新查询不产生重复消息；已持久化后查询不返回不存在的伪装状态；服务器时间接口只返回真实时钟；客户端提交时间不成为权威 `created_at`。
- **MSG-SEND-03**：发送结果接口覆盖 accepted（队列已接受、PG 尚无）、persisted（PG 已落库并带真实 seq/version）、failed（真实终态失败记录）、not_found（没有任何事实）四态；依赖不可用返回 503，不得把状态读失败当 not_found。
- **MSG-BATCH-01**：请求 1..100 项、唯一 `(room_id,client_msg_id)`、请求级未知字段/超限/重复整体 400；合法+无权限+不存在房间+禁言+内容非法等混合请求保持输入顺序逐项结果，合法项真实接受、失败项无消息/序号/搜索/推送，顶层结果不含伪造 success 或 `room_seq`。
- **MSG-BATCH-02**：批量部分接受后重试、并发重复批次、单项幂等冲突、某目标失败期间其余目标成功，结果可收敛且不重复；跨用户目标不得被写入。
- **MSG-BIZ-01**：平台管理员经真实 Identity 检验通知账号资格后发送业务通知；无资格 `sender_id`、冒充通知账号、缺管理员权限、未知字段/缺失 key/data 全拒绝且无消息/副本/序号/推送；通知展示身份为真实通知账号。
- **MSG-BIZ-02**：`send_msg=false/true`、`reliability_level=1/2` 的真实选项/持久化/通知副本/未读行为符合选项矩阵；`send_msg=true` 的普通副本规则在真实通知链路可见，且不产生假成功/重复可见身份。协议常量 3 在未更新契约前必须拒绝且无副作用。
- **MSG-BIZ-03**：业务通知仅一个目标（用户或 active 群）成功；目标缺失/非 active 返回稳定错误；不能同请求同时指定用户和群；内容/选项边界按契约。

### 3.3 读取、序号与已读

- **MSG-PULL-01**：真实 Redis current 与 PG last_seq 不一致时，`max-seq` 返回两者较大者；Redis/DB 缺失或故障返回稳定错误而非 0；它不把尚未持久化消息当作 persist 结果。
- **MSG-PULL-02**：历史按 `before_seq/after_seq` 与 `after_change` 分页无重复/遗漏；`by-seq` 1..200 唯一序号按升序返回权限内消息，跨房间/加入前/撤回/用户删除/清除/销毁/无权限项不泄露；越界/重复/超限整体拒绝。
- **MSG-READ-01**：消息级/会话级/设置序号三种已读目标在真实多端、成员移除、撤回、清除和 Redis 上界下保持单调，已读不得越过 max-seq；`read-state` 与实际未读/最大序号一致，失败不伪造已读清零。

### 3.4 撤回、删除、清除与跨能力边界

- **MSG-DEL-01**：既有撤回对已持久化消息成功并仅经 `message.updated` 发无正文更新；未持久化返回可重试；非发送者/已移除/已撤回边界稳定；撤回后历史/搜索/同步/缓存都不返回原内容。
- **MSG-DEL-02**：用户删除按调用者隔离，其他成员消息/序号/未读数/直读结果不变；重复删除幂等，跨房间/越权/不存在目标不产生部分写入；删除后历史/by-seq/search/同步均排除，其他设备收敛；真实用户删除事实持久化（不是只删缓存）。
- **MSG-DEL-03**：平台管理员按消息 ID/按 seq 物理删除：内容擦除、序号墓碑保留且不复用、search 投影/任务/事件处理、重复/部分越权/非管理员拒绝；普通成员/群主无权调用物理删除；文件引用释放经 Files owner 事件而非消息服务直接删对象。
- **MSG-DEL-04**：7.6 的 clear/clear-all 与用户删除/物理删除/搜索/历史/文件引用混合时，其他用户仍可见的共享事实不被误删，清除后搜索不复活，文件引用生命周期与墓碑一致；真实 Redis current 上界、并发锁序和无部分失败验证。

### 3.5 搜索

- **MSG-SEARCH-01**：真实 PostgreSQL 搜索投影/worker 上验证关键字（含中文/大小写折叠/JSON 字符串值）、`content_types`、`room_ids`、`from/to`、游标分页和稳定 `(created_at DESC,message_id DESC)` 排序；非法 query/未知类型/超限/未知字段/反向时间整体 400。
- **MSG-SEARCH-02**：越权房间、非 active 成员、加入边界、拉黑、用户清除/删除、撤回、物理删除、销毁/保留过期、隐藏会话边界下搜索无泄露；已接受未持久化/未完成流式不出现；失败（索引/worker/PG/Redis）返回 503 而不是空成功。
- **MSG-SEARCH-03**：索引任务持久化、重试、worker 重启、索引删除/重建、回填和可观察计数；删除后索引不永久泄漏，重建后结果与权威消息一致；重建期间权限过滤仍生效。
- **MSG-SEARCH-04**：流式消息只在 PostgreSQL 终态提交后进入搜索；终态失败/重试/重启期间不伪索引；终态完成后可搜到最终 content/packets 文本且不含对象内容。

### 3.6 流式消息

- **MSG-STREAM-01**：真实 Gateway/Redis/PostgreSQL 上创建 stream 身份（初始空 packets/end=false），以相同身份追加、读取、结束；WS `stream.chunk` 与 HTTP 读取一致，`stream.completed` 只在 PG 终态后出现；初始/终态 content 信封、64 KiB 边界、无 room_seq 的 ACK 与最终真实 seq/version 均核对。
- **MSG-STREAM-02**：并发/乱序/重复追加、相同 `start_index` 重试、内容/位置冲突、end 后的追加、10 分钟超时、缺片/越过当前位置、packets 超限均按 `stream_position_conflict/stream_ended/stream_expired/payload_too_large` 稳定拒绝或幂等返回，无部分写入/错误终态。
- **MSG-STREAM-03**：终态任务在 8.14 中真实写入 PostgreSQL；消息版本/变更日志/搜索任务/文件引用/房间摘要同一本地事务成功；任务重试、worker 重启、Redis 丢失/恢复后最终收敛；PG 未提交前 completed 不变化、WS 不发 completed；Redis 故障不得让已接受 stream 身份永久丢失。
- **MSG-STREAM-04**：真实双 Gateway/多客户端下验证 stream 增量、重连、缺口补齐、完成帧和最终历史/同步/搜索一致；客户端不得把 chunk.end 当终态或把 completed 提前展示。

### 3.7 故障、性能与最终矩阵

- **MSG-FAIL-01**：真实 NATS 不可用/重启、Redis 序列/流状态不可用、PostgreSQL 重启/写入失败、Files 授权/引用不可用、进程崩溃与重投：接受/拒绝/重试边界与持久化不丢不重，不伪造成功/空历史/已读；同一最终契约无旧版本分支。
- **MSG-PERF-01**：8.10 在真实语料上冻结搜索预算，保存 EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)、索引大小/重建时延、P50/P95/P99、成功率、SQL/锁/连接与资源；不得以未命中索引/全表扫描/OFFSET 无界分页或内存替身替代。
- **MSG-PERF-02**：8.17 运行真实完整类型/选项矩阵及 500 成员群、50 发送者持续 10 分钟、重复/冲突/ACK 丢失场景；输出成功率/P50/P95/P99/资源/错误/恢复分母与时间窗口，失败项不因其他通过项抵消。
- **MSG-E2E-01**：真实 HTTP→NATS JetStream→Redis 序号→Gateway v5→PostgreSQL→历史/同步/搜索/推送/通知（可用的真实供应商）完整链路覆盖所有注册类型、临时/持久/流式、ACL/黑名单/清除/删除/销毁和多端收敛；可缺失的外部供应商单列 blocked，不得以 mock 填充。
- **MSG-SPEC-01**：8.18 更新受新内容类型、临时消息、搜索、流式、强制选项和唯一最终契约影响的规格/验收断言；旧 v4/旧版本断言按当前契约删除或改写，`openspec validate` 严格通过；旧证据仅保留档案，不当作当前验收。

**8.10 搜索性能预算（2026-12-19 冻结，MSG-PERF-01）**：

- **真实语料**：确定性生成并持久化到真实 PostgreSQL 的 **9,007 房间 / 80,128 消息**（72,116 `text/plain`、8,012 `custom` JSON）以及每个房间 8 个基准成员（1 个 owner + 7 个成员，基准种子成员 72,056）。查询测试再以真实 Identity 用户加入全部基准房间，使查询时基准房间成员为 81,063。后续任何 8.10 复验不得低于当前项目基线（≥9,007 房间、80,128 消息、68,099 成员），不得用内存搜索替身或缩减语料。
- **查询负载**：真实 `POST /v1/messages/search`（真实 server、Identity、PostgreSQL、搜索投影和 GIN 索引），1/5/10 并发各 **2,400** 个真实调用（12 个查询形状 × 每形状 200 个），合计 7,200 个；成功率必须 100%、失败数 0。12 个形状为 `rare`、`common`、`unicode`（`同频`）、`casefold`（`strasse`/`straße` 折叠）、`broad`（3,815 命中）、`token`、`short-two`（`qz`）、`short-one`（`Ω`）、`type-filter`、`room-filter`、`time-filter`、`cursor`（`limit=10` 的第二页）。每层整体（12 个形状合并）**P95 ≤ 80ms、P99 ≤ 100ms**，逐形状 P50/P95/P99、吞吐、成功率必须报告；查询使用真实游标/行比较，不使用 OFFSET。观察窗口是每层 2,400 次真实调用；完整 1/5/10 分钟、500 成员/50 发送者持续矩阵仍由 8.17 执行。
- **EXPLAIN / 索引**：必须保存 12 个形状的 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`（真实 PostgreSQL JSON，不手写计划）。`message_search_documents`、`messages`、`rooms`、`room_members` 不得出现 Seq Scan；多房间/无房间过滤查询必须使用 `message_search_documents_grams_idx`，单房间 `room_ids` 过滤可使用现有 `message_search_documents_room_created_idx`（不得全表扫描）；索引必须存在并对 `syncwave_collaboration_runtime` 可用。`message_search_documents` 的统计 `seq_scan` 增量必须为 0，并记录 grams 索引扫描增量。
- **重建预算**：从基准投影为空开始，通过真实 `collaboration-search-rebuild` 入队并由一个真实 `collaboration-search-worker` 消费到 80,128 个基准文档，`total_ms ≤ 600,000ms`（10 分钟；含真实入队和 Worker 消费）；`REINDEX INDEX CONCURRENTLY message_search_documents_grams_idx` 的 `index_ms ≤ 60,000ms`；重建后的 grams GIN 索引 `≤ 67,108,864` 字节（64MiB）。既有正确性夹具产生的额外消息必须如实报告，但不得改变基准 80,128 文档的断言。
- **资源/SQL/锁/连接**：每个并发层记录真实 server 子进程 CPU 与最大 RSS、`pg_stat_activity` 连接数/active 数、`pg_locks`/锁等待上限、`pg_stat_user_tables`/`pg_stat_user_indexes` 扫描增量，并用宿主机 `docker stats` 在基准标记窗口采样测试容器与 PostgreSQL 容器的 CPU/内存；同时记录环境、二进制哈希和真实执行命令。锁等待上限、连接数和资源数值必须与原始日志一致，不得用环境内自测替代外部资源采样。
- 以上阈值与分母是按当前真实语料和硬件冻结的 8.10 门槛；后续 8.10 自测或独立复验不得降低、删项或改用更小语料。验收报告必须逐项对照本块和实测值；任一项不达标即 8.10 失败，其他通过项不能抵消。

## 4. 预算、分母与退出条件

- 普通/核心接口的真实调用量、1/5/10 并发档、500 成员/50 发送者/10 分钟窗口、1/5/10 分钟观测、搜索/流式/通知性能延续 [验收标准](acceptance-standard.md)、[消息主链验收计划](im-message-pipeline-acceptance-plan.md) 和总体验收计划；8.10/8.17 在真实语料/硬件上冻结精确阈值后不得降低或删项。任何新 SQL 必须有真实数据 SQL/EXPLAIN/锁/连接证据。
- 每个场景记录成功/失败/跳过分母；权限拒绝、幂等重复、未持久化、故障重试和 blocked 分别计数；不接受“零错误”来源未知的汇总数字。独立验收 Agent 必须重新执行关键真实子集，并核对实现者自测结论；结论只能是 `passed / failed / blocked`。
- 8.1 退出条件仅为：内容类型/选项/端点/搜索/流式/错误码/验收计划文档齐全、OpenSpec 严格校验、文档链接与 8 个 capability 覆盖检查通过，且 8.2-8.18 未被勾选或冒称通过。8.2-8.18 各自必须有真实依赖实现、测试/证据和独立验收，不以本计划的冻结替代。
