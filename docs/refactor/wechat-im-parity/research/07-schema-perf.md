# 07 Schema、无外键、索引与查询性能调研

日期：2026-12-16；角色：Phase 0 schema/perf 调研 Agent；状态：**研究输入，未改业务代码、迁移或 OpenSpec。** 本文是 [微信式基础 IM 执行计划](../../wechat-im-parity-plan.md) 第 4、6 节的输入，不是最终设计或验收结论。

本 brief 回答跨功能问题：现有 PostgreSQL schema 的外键/索引/查询基线、无外键（no-FK）迁移及完整性替代、以及代表性种子数据、`EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`、P99 与 Wave 门禁的可执行方案。功能级表设计由各功能调研 brief 与 lead 在 Phase 1 冻结。

## 0. 结论摘要

- **当前 P1 有且仅有 10 个内部 FK**：Identity 4 个、Collaboration 6 个；已通过运行中的 PostgreSQL `pg_constraint` 只读确认（含真实约束名，见 §3.1）。没有发现其他 FK。按用户新规则必须全部移除；建议作为 **Phase 1 独立的 forward-only schema 规范迁移**（Identity `0002`、Collaboration `0002`）先于/独立于功能迁移执行，**不把删 FK 和功能建表混在同一迁移**。
- **删 FK 的风险不是索引**：PostgreSQL 不会因 FK 自动建引用列索引，删 FK 也不会删除现有 PK/唯一/普通索引；风险在**级联删除、RESTRICT 语义、数据库拒绝孤儿写入、以及被 FK `FOR KEY SHARE` 锁掩盖的并发行为**。必须以显式事务/清理顺序、业务校验、唯一/部分唯一/CHECK 约束和孤儿检查测试替代；不引入触发器式伪 FK。
- **必须同步改测试**：Identity `schema_contract` 有 3 处用 FK 拒绝缺失用户/设备，Collaboration `schema_contract` 有 3 处用 FK 拒绝孤儿 message/room_event/control_event；Identity `auth_integration` 的 `DELETE FROM users` 清理依赖 `ON DELETE CASCADE`。这些现有断言在删 FK 后会失败或静默留下孤儿（详见 §4.4）。
- **最重要且必须由 lead 在 Phase 1 决策的 schema 阻塞点**（不是本 brief 的功能设计）：
  1. `user_control_events` 只允许 `room.added`/`room.removed`，`room_id` 也非空；`outbox_events.aggregate_type` 只允许 `room`/`message`，Outbox Worker 对未知 `event_type` 直接 `mark_failed`。若好友、联系人、群资料、置顶/免打扰要进入现有 `/sync`/实时链路，必然要扩展这些事件约束与同步游标，而不能“新增字段即自动同步”。
  2. 置顶/免打扰若放入 `room_members`，会绑定 `membership_epoch`，离群重入可能丢状态；若独立存，则需说明为何不能复用及新表自然键。现有 `ROOM_SUMMARY_SELECT`/`/sync` 目录也没有可表达置顶排序和跨设备变更的版本/事件。
  3. 联系人/好友列表若按 Identity 的显示名排序，Collaboration 不能跨库 JOIN；不能为了排序把 Identity 资料复制进 Collaboration。必须由 lead 明确排序键或接受分页后排序/本地排序的语义。
- **现有热路径索引基本到位**：消息历史与幂等键、成员列表、同步 control 序列已有唯一/部分唯一/主键索引支持。实测（小数据）中 `messages_room_seq_unique`、`messages_sender_client_unique`、`room_members_active_pair`、`user_control_events_pkey` 均被使用。
- **优先复验的风险查询**是 `list_rooms` 与 `/sync` 的 room directory：两者都按用户做 `rooms JOIN room_members`，再按 `r.last_activity_at` 或 `r.id` 排序分页，现有没有同时覆盖“用户过滤 + rooms 排序”的复合索引；当前小库计划选择了 `Seq Scan rooms + Hash Join + Sort`。必须用代表性种子（含重用户、冷用户、少量房间用户）做真实 `EXPLAIN`，再决定补索引、改查询或有依据地接受例外。
- **索引清理候选**（不得在删 FK 迁移顺手删除）：`room_members_room_idx`（是主键最左前缀）、`room_events_message_idx`、`outbox_aggregate_idx`、`user_control_events_room_idx` 当前无运行时读查询使用；Identity 的 `devices_user_id_idx`、`sessions_active_user_idx`、`sessions_device_id_idx` 也未被当前运行时 SELECT 使用（但未来显式清理可能用得到）。保留所有唯一/部分唯一约束；任何删除都要独立证据与批准。
- **代表性种子与证据目前不存在**：现有 dev 数据只有 Identity 72 用户、Collaboration 38 房间/574 活跃成员/854 消息；本次只读 `EXPLAIN` 只验证计划形状，**不作为性能门槛通过证据**。本轮没有、也不允许为了调研而写入种子数据。
- 现有 S2/S3 预算脚本 (`syncwave-rust/tests/fixture/{auth,collaboration}_budget.mjs`) 多数接口只要求 20 个样本，单线程为主，且协作脚本在意外状态时立即抛出中止；**不满足新计划的 1/5/10 并发 × 每接口每档 ≥1000 有效样本**，Wave 验收只能使用升级后的 harness。

## 1. 证据基线与只读方法

### 1.1 开源仓库与 commit

所有开源证据来自本地 `research/repos/` 工作树；每个项目下列路径/行号均以表中 HEAD 为准。

| 项目 | 本地目录 | HEAD commit | 备注 |
| --- | --- | --- | --- |
| Mattermost | `research/repos/mattermost` | `ce27e4da8945d784d206881b4c2b8a0807f8ec8b` | 2026-12-15；PostgreSQL 迁移与 sqlstore |
| OpenIM | `research/repos/open-im-server` | `a101d85ec16cc21bec60005169725adc1ae5649a` | 2026-11-10；MongoDB 存储 |
| Synapse | `research/repos/element-synapse` | `6ac8a08d0d47d9a09cbcdbda2b1f9d78bf4b9619` | 2026-12-14 的较新 Synapse 树；本地 `research/repos/synapse` 为 2023 年旧快照，未用于最新结论 |
| Zulip | `research/repos/zulip` | `03386f8f584a1008ac816459200108138d2b923c` | 2026-12-15；Django/PostgreSQL |
| Rocket.Chat | `research/repos/Rocket.Chat` | `ba1d9c409e0cdbcf538b7cc58ccf973ea3b0bbf9` | 2026-12-15；MongoDB |

### 1.2 只读边界与本次实际执行内容

- 只读源码、迁移、模型、查询代码；没有修改业务代码、OpenSpec、tasks、AGENTS、README、Cargo 或配置，没有 commit/push。
- 只对现有运行中 PostgreSQL 做只读 `SELECT`、`pg_constraint`/`pg_indexes` 检查与 `EXPLAIN`；**没有运行任何 DDL、DML、迁移、Redis/NATS 命令**，没有启动/停止/删除容器、卷或数据库。
- `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` 只用于 `SELECT`；对 Outbox 的 `UPDATE ... FOR UPDATE SKIP LOCKED` 只执行了不带 `ANALYZE` 的 `EXPLAIN (FORMAT JSON)`（不执行语句），下文明确标注。
- 运行环境仅用于计划形状核对：PostgreSQL 17.11，`shared_buffers=128MB`、`work_mem=4MB`、`max_connections=100`、`random_page_cost=4`、`effective_cache_size=4GB`、默认隔离级别 `read committed`，WSL 8 CPU / 约 5.9GB 内存。**这不是最终性能环境，数据也不是代表性规模。**
- 只读快照行数：Identity `users=72, user_credentials=72, devices=72, sessions=72`；Collaboration `rooms=38, room_pairs=5, room_members=911（其中 left_at IS NULL 574）, messages=854, room_events=917, user_control_events=750, user_sync_counters=41, outbox_events=1972（全部 published）`。这些数据来自已有开发/测试状态，**不是本报告生成的数据**。
- 本轮不产生、也不声称产生 P99 测量值或代表性规模 EXPLAIN 证据。§5 是后续执行方案。

## 2. 开源实现证据

### 2.1 Mattermost（PostgreSQL；HEAD `ce27e4da…`）

| # | 主题 | 代码证据 | 观察 |
| --- | --- | --- | --- |
| MM-1 | 外键策略 | `server/channels/db/migrations/README.md:59-61`；`docs/develop/contribute/more-info/server/schema-migration-guide.md:76,82,121` | 明确建议“避免 FK”；添加 FK 取 `SHARE ROW EXCLUSIVE`，只有 SELECT 可并发；`NOT VALID` 只是绕开扫描，不能替代 FK 的目的，社区不建议。 |
| MM-2 | FK 实际使用 | `server/channels/db/migrations/postgres/000053_create_retention_policies.up.sql:25,35`；`000149_create_recaps.up.sql:31`；`000236_add_permissions_column_and_grants_table.up.sql:20` | `migrations/postgres` 共 490 个 SQL（含 up/down），含 `REFERENCES`/`FOREIGN KEY` 的 up 迁移只有这 3 个文件；默认是 application-side 完整性。 |
| MM-3 | 主键/自然键与键集分页 | `server/channels/db/migrations/postgres/000020_create_posts.up.sql:2-8`；`000080_posts_createat_id.up.sql:1`；`server/channels/store/sqlstore/post_store.go:1573-1640` | 应用分配 ID 作为 PK；同步/分页用 `(CreateAt, Id)` 或 `(UpdateAt, Id)` 双列游标和 `LIMIT`，并特意保留冗余下界让索引范围从游标开始；没有 OFFSET。 |
| MM-4 | 活/已删混合分页 | `post_store.go:1642-1681` | 未删/已删走两条查询再按 `(CreateAt, Id)` 合并；在 `REPEATABLE READ` 只读事务中共享快照，避免已删 post 被漏掉或重复。`DeleteAt` 是 bigint 时间戳列（`000020…:5`），用 `DeleteAt = 0` 过滤（如 `post_store.go:1596-1598`）。 |
| MM-5 | 冗余计数与版本/派生字段 | `post_store.go:326-343`；`server/channels/store/sqlstore/reaction_store.go:374-404`；`post_store.go:575,792` | `Channels.TotalMsgCount/TotalMsgCountRoot` 在消息事务提交**之后**另起语句更新（失败只 warning），所以计数可漂移；`Posts.HasReactions` 在反应事务内维护；回复数则按需子查询计算，不落库。说明“可接受最终一致的展示计数”与“事务不变量”必须区分。 |
| MM-6 | 搜索/排序索引 | `000020_create_posts.up.sql:23-32`；`post_store.go:1596-1598` | 消息按 channel/deleteat/createat 建组合索引，全文使用独立的 GIN `to_tsvector` 索引；业务查询不会用 `LIKE` 冒充搜索。 |
| MM-7 | 跨服务/文件引用 | `000020_create_posts.up.sql:7,18,34` | `UserId`/`ChannelId` 按值引用，无 FK；`fileids` 为字符串列；文件元数据在独立实体中。显示跨域引用可以按 ID 值组合，而不把元数据复制进消息。 |

### 2.2 OpenIM（MongoDB；HEAD `a101d85e…`）

| # | 主题 | 代码证据 | 观察 |
| --- | --- | --- | --- |
| OI-1 | 主键/分桶模型 | `pkg/common/storage/model/msg.go:24-37,112-133`；`pkg/common/storage/database/mgo/msg.go:24-35` | 消息不是一条一个大文档，而是每个会话每 100 条一个 `MsgDocModel`（`doc_id = conversationID + ":" + (seq-1)/100` 的整数桶），`msgs` 数组按 seq 下标访问；数据库只给 `doc_id` 建唯一索引。序列到文档/下标的映射由应用计算。 |
| OI-2 | 会话置顶/免打扰与用户态 | `pkg/common/storage/model/conversation.go:21-39`；`pkg/common/storage/database/mgo/conversation.go:34-56` | 每用户每个会话一行：唯一 `(owner_user_id, conversation_id)`；`IsPinned`、`RecvMsgOpt`、`MaxSeq`、`MinSeq` 都在用户态会话行。说明“置顶/免打扰是用户-会话状态”，不是群本身属性。 |
| OI-3 | 好友/备注/置顶自然键 | `pkg/common/storage/model/friend.go:22-33`；`pkg/common/storage/database/mgo/friend.go:38-59,61-85` | 好友关系按 owner 存；唯一 `(owner_user_id, friend_user_id)`，`Remark`、`IsPinned` 在关系行；按 `is_pinned DESC, _id ASC` 排序；版本日志按 owner 增量写。这为私有备注、置顶和 owner 级同步提供了直接对照（拉黑在独立集合，未在此处引用）。注意该模型会让对等关系存两份，需在同一逻辑操作中一致维护。 |
| OI-4 | 唯一键缺口与读改写的并发风险 | `pkg/common/storage/database/mgo/seq_user.go:14-25,117-125` | `seq_user` 的 `(user_id, conversation_id)` 索引**不是唯一**，而读取已读 seq 后再 upsert；`SetUserReadSeq` 先读后写、没有原子 `$max`，存在并发回退/重复风险。我们的 `last_read_seq` 用条件 `GREATEST` 更新，并且必须让自然键有 DB 唯一约束；不能照搬缺失唯一索引的模式。 |
| OI-5 | 版本日志/无多文档事务 | `pkg/common/storage/database/mgo/version_log.go:20-40,60-76` | 每个 owner 一条版本日志，唯一 `d_id`；写日志用“更新失败→插入→遇重复键重试”的乐观流程。在 HEAD 的 Go 源码搜索 `WithTransaction`/`StartSession`/`StartTransaction`/`BeginTransaction` 无命中，多集合操作不是数据库事务。可借鉴“版本化变更”，但不能借鉴我们核心消息事务的弱化。 |
| OI-6 | 批量写入与唯一索引 | `pkg/common/storage/database/mgo/group_member.go:33-53`；`pkg/common/storage/database/mgo/msg.go:232-254` | 群成员用唯一 `(group_id,user_id)`；已读标记用 `BulkWrite`；消息写入按 doc 批量。说明服务层批量可减少 round trip，但集合级唯一索引仍是并发底线。 |
| OI-7 | 外键/引用 | 无 SQL 迁移；`pkg/common/storage/model/msg.go:54-77` 等模型 | MongoDB 不含 FK；用户、会话等按 ID 字符串在业务层关联；跨集合完整性依靠写入路径和版本日志。 |

### 2.3 Synapse（Matrix；HEAD `6ac8a08d…`）

| # | 主题 | 代码证据 | 观察 |
| --- | --- | --- | --- |
| SY-1 | FK 增量迁移的代价 | `synapse/storage/schema/main/delta/79/04_mitigate_stream_ordering_update_race.py:38-69`；`delta/78/03event_extremities_constraints.py:39,44-56` | 在大表迁移中先 `DROP CONSTRAINT`，再以 `NOT VALID` 重新添加 FK，并由后台更新验证/清理；新 extremities 表的 FK 还使用 `DEFERRABLE INITIALLY DEFERRED` 兼容旧版本写入顺序。FK 本身会变成迁移和滚动的运营约束。 |
| SY-2 | 删除顺序与 FK | `synapse/storage/databases/main/purge_events.py:53-103` | 因为部分表有指向 `events`/`rooms` 的 FK，room purge 必须按 child-first 顺序删除，注释明确列出“必须最后删 rooms”；去掉 FK 后仍需要在清理流程显式维护这个顺序。 |
| SY-3 | Token/键集分页 | `synapse/storage/schema/main/delta/28/events_room_stream.sql:39`；`synapse/storage/databases/main/stream.py:152-215,884-898` | `events_room_stream on events(room_id, stream_ordering)` 支撑按 room 的流序范围；分页用 `(topological_ordering, stream_ordering)`/`stream_ordering` 的边界条件（如 `(6,7) >= (...)`），`ORDER BY stream_ordering ... LIMIT ?`；没有 OFFSET。 |
| SY-4 | 幂等自然键 | `synapse/storage/schema/main/delta/58/19txn_id.sql:36-58` | `event_txn_id` 用唯一 `(room_id, user_id, token_id, txn_id)` 对同一事务 ID 去重，同时唯一 `event_id`；并含 `ON DELETE CASCADE` FK。说明幂等键应是数据库唯一约束，不只是应用查重。 |
| SY-5 | 部分索引与搜索 | `schema/main/delta/88/01_add_delayed_events.sql:33`；`delta/69/01device_list_oubound_by_room.sql:56-57`；`schema/main/delta/25/fts.py:34-42`；`databases/main/search.py:288-306` | 对 `state_key IS NOT NULL`、`NOT converted_to_destinations` 建部分索引；搜索走独立的 `event_search` 表与 `USING gin(vector)` 索引路径，索引以 `CREATE INDEX CONCURRENTLY` 后台重建。 |
| SY-6 | 冗余计数与水位 | `schema/main/delta/40/event_push_summary.sql:35-57` | `event_push_summary` 保存每用户/房间的通知计数，`event_push_summary_stream_ordering` 单行表保存已聚合的 `stream_ordering` 水位。计数是派生数据，用单调水位标记覆盖范围，而不是以为它天然等于实时真相。 |
| SY-7 | 核心表与 FK 边界 | `schema/main/delta/28/events_room_stream.sql`、`delta/58/19txn_id.sql`、`delta/78/03event_extremities_constraints.py` | 新模块使用 FK 约束内部关系，但旧的 `events`/`rooms` 核心事件流并不能全部靠 FK 表达；这也支持“核心写入靠事务/唯一约束，FK 只是部分模块的额外防线”。 |

### 2.4 Zulip（PostgreSQL/Django；HEAD `03386f8f…`）

| # | 主题 | 代码证据 | 观察 |
| --- | --- | --- | --- |
| ZU-1 | FK 与迁移锁成本 | `zerver/models/messages.py:25-39`；`docs/subsystems/schema-migrations.md:328-379`；`docs/subsystems/database-concurrency.md:65-97` | 核心 `Message` 的 sender/recipient/realm 等是 CASCADE FK；文档明确 FK 列默认添加会取 `ACCESS EXCLUSIVE`，推荐 `db_constraint=False` + `NOT VALID` 两步；FK 检查会让子表插入取得 `FOR KEY SHARE`，与 `FOR UPDATE` 冲突，所以建议用 `FOR NO KEY UPDATE`（除非要删除父行/改 key）。这说明 FK 的锁行为与我们的房间级串行化是两回事；删 FK 后消息顺序仍依赖后者的显式保留。 |
| ZU-2 | 部分唯一与部分索引 | `zerver/migrations/0372_realmemoji_unique_realm_emoji_when_false_deactivated.py:12-18`；`migrations/0746_alter_channelfolder_unique_together_and_more.py:17-25`；`zerver/models/messages.py:518-520,578-651` | 只对未停用/未归档记录做唯一（部分唯一），`UserMessage` 唯一 `(user_profile, message)`，并按 flags 建大量部分索引（starred/mentioned/unread/...）。与我们 `room_members_active_pair`、`sessions_active_user_idx` 同思路：活跃语义用部分约束，而不是全表可空唯一。 |
| ZU-3 | 键集分页/锚点 | `zerver/lib/narrow.py:1241-1324,1505-1512`；`zerver/models/messages.py:188-273` | 消息读取使用 anchor + `id__lte`/`id__gte` + `order_by` + slice，没有 OFFSET；注释说明要沿 `zerver_usermessage (user_profile_id, message_id)` 索引做锚点和分页，避免 PostgreSQL 跨 outer join 使用 `zerver_message.id` 导致扫描用户全部历史。 |
| ZU-4 | 派生计数与对账 | `zerver/models/streams.py:48`；`zerver/lib/stream_subscription.py:326-336,339-372,375-399`；`zerver/management/commands/update_subscriber_counts.py:22-27` | `Stream.subscriber_count` 是派生字段：通常在订阅变更同一事务内用 `F("subscriber_count") + delta` 更新，但管理命令说明“计数可能因竞态而不准”，每日 cron 校正。可借鉴：若引入物化计数，必须定义事务更新、幂等变更和对账/修复。 |
| ZU-5 | 批量、锁与事务边界 | `zerver/actions/message_flags.py:45-64`；`zerver/actions/message_send.py:1230` | 已读标记用 `select_for_update()` + 每批 2000 行的子查询再 `UPDATE`，在 `transaction.atomic(durable=True)` 中；发送消息用 `bulk_create` 批量落库。比逐行 N+1 更适合大批量，但批大小和锁范围要按事务/延迟预算冻结。 |
| ZU-6 | 删除/保留语义 | `zerver/models/messages.py:129-164` | 归档消息在 `ArchiveTransaction`/`ArchivedMessage` 中暂存后再永久删除；不是简单 `deleted_at` 布尔列。说明“保留/清理”是独立生命周期，不应塞进消息查询的万能软删除字段。 |
| ZU-7 | 数据倾斜影响计划 | `zerver/models/messages.py:61-74` | 注释记录了 DM 的“空 topic”占多数导致 PostgreSQL 假设一般频道消息大部分在 general chat、从而选错 topic 索引并做低效扫描，最后改用特殊字符的 DM topic。提醒我们：**种子数据必须包含真实倾斜并 `ANALYZE`，否则计划不可信。** |

### 2.5 Rocket.Chat（MongoDB；HEAD `ba1d9c40…`）

| # | 主题 | 代码证据 | 观察 |
| --- | --- | --- | --- |
| RC-1 | 集合索引 | `packages/models/src/models/Messages.ts:41-79` | 消息索引有 `(rid,ts,_updatedAt)`、`ts`、`u._id`，`unread`、thread、pinned、mentions、files 等 sparse/partial 索引；索引按真实查询组合建，不是“每个字段一个索引”。 |
| RC-2 | 计数与版本 | `packages/models/src/models/Rooms.ts:562-576,888-918`；`apps/meteor/server/lib/messages/insertMessage.ts:34-45` | `usersCount`、`msgs` 用 `$inc` 更新；`insertMessage` 先 `Messages.insertOne` 再 `Rooms.incMsgCountById`，两者不在同一事务。计数可漂移，说明展示性冗余计数不能作为权限/排序正确性的依据。 |
| RC-3 | 软删除/回收站 | `packages/models/src/models/BaseRaw.ts:382-415,423-456` | 可选 trash 集合保存 `_deletedAt` 和 `__collection__`；删除分多步（先写 trash 再删主集合），失败可回滚 trash 项。这是重量级通用机制，不适合作为我们所有实体的默认删除策略。 |
| RC-4 | 分页 | `packages/models/src/models/BaseRaw.ts:298-311`；`apps/meteor/server/api/lib/messages.ts:10-33`；`apps/meteor/server/api/v1/chat.ts:1044-1045` | 通用 API 返回 `cursor + totalCount`，调用者大量使用 `skip: offset, limit: count`；消息历史也是 offset 分页。大规模深翻页不可照搬。 |
| RC-5 | 搜索索引运维 | `apps/meteor/server/startup/ensureMessagesTextIndex.ts:28-86` | 全文索引由启动任务根据环境变量决定 drop/create，日志明确提示大库可能耗时数分钟。搜索索引应独立管理，不能和业务 DDL 混在一起。 |
| RC-6 | 唯一/稀疏索引 | `packages/models/src/models/Rooms.ts:40-46,107-124` | 房间名 unique+sparse（只对存在该字段的文档唯一）；按字段存在性建 partial index。说明“私有/可空/稀疏”的唯一性需要条件索引，不能用普通唯一键替代。 |
| RC-7 | 跨文档引用 | `packages/models/src/models/Messages.ts:53-54` 等 | 消息以 `file._id`/`files._id` 引用文件集合，无跨集合 FK；MongoDB 没有 FK，完整性由写服务负责。 |

### 2.6 对照结论

1. **外键**：大型 IM 的 PostgreSQL 侧并不统一依赖 FK；Mattermost 明文反对以避免锁/长验证，Synapse 只在部分较新表加并付出 NOT VALID/删除顺序代价，Zulip 用 FK 但需要专门处理迁移锁和 `FOR KEY SHARE` 竞争。结论：无 FK 的方向与成熟实现一致，但必须把 FK 提供的完整性替换成显式约束/测试；不能“删了就算”。
2. **主键/自然键**：通用做法是稳定 ID 主键 + 业务自然键唯一约束（idempotency key、room_seq、recipient/user 对、active membership）。MongoDB 项目同样通过唯一索引实现；OpenIM `seq_user` 缺少唯一索引的案例说明自然键不唯一会直接破坏并发正确性。
3. **部分唯一/条件索引**：对“活跃、未停用、未归档、待处理、某种状态”的事实使用部分唯一/部分索引；对只读展示状态（置顶排序、会话列表）使用稀疏/部分索引。新增索引必须对应真实查询；没有证据时不应添加或删除。
4. **分页**：以 token/锚点的键集分页为主（Mattermost、Synapse、Zulip、OpenIM 按 seq）；Rocket.Chat 的 `skip/offset` 是反面样本。我们的 rooms、messages、members、control 序列、outbox 已经使用 keyset；新功能必须延续，禁止无界 OFFSET、无限 `IN`/OR。
5. **冗余计数/版本字段**：合法前提是“同一事务的派生更新 + 明确的单调版本/水位 + 可对账”。Mattermost/Rocket.Chat 的展示计数可容错/最终一致；Zulip `subscriber_count` 仍有每日校正；Synapse 有流序水位和聚合。我们的 `last_seq`、`last_change_seq`、`acl_version`、`membership_epoch`、`message.version`、Outbox `claim_generation` 承担事务/路由不变量，**不可当普通冗余字段删除**；新增物化计数/统计要么证明查询收益，要么不做。
6. **批量/锁/事务**：核心事实必须在本地事务中一起写；批量写入可降低 round trip（Zulip），但批大小、锁范围和失败处理要明确。FK 检查带来的 `FOR KEY SHARE` 锁和级联行为在删 FK 后消失；我们的 room 行锁仍是消息序列化的核心，不因删 FK 而降级。
7. **时间/软删除**：时间戳列（Mattermost bigint ms、我们 timestamptz）和状态时间（如 `left_at`）比通用布尔软删除更能表达事实；归档/保留应与正常查询分离（Zulip ArchiveTransaction）。新表的保留/删除策略要单独设计，不能默认加通用软删除列。
8. **跨服务引用**：开源实现对用户/文件等跨域事实用 ID 值引用，不依赖跨库 FK（Mongo 项目本身无 FK；Mattermost 的 user/channel/file 引用也无 FK）。我们的 10 个 FK 全是同库内部 FK；跨服务用户引用本来就靠 Identity API 校验，无法且不应改成 FK。
9. **搜索**：Mattermost、Synapse、Zulip、Rocket.Chat 都把全文搜索放在独立索引/表（GIN/text index）或搜索专用配置中，与业务查询表分离；本计划明确排除消息全文搜索，**不得为了“预览”加 `content LIKE` 或 GIN 索引**；未来如纳入需单独架构与调研。

## 3. 当前 schema 与查询审计

### 3.1 现有 10 个外键（运行库只读确认）

约束名来自 `pg_constraint` 实际输出；行号来自迁移文件。

| 约束名 | 子表.列 → 父表.列 | ON DELETE | 迁移位置 |
| --- | --- | --- | --- |
| `user_credentials_user_id_fkey` | `user_credentials.user_id` → `users.id` | CASCADE | `syncwave-rust/services/identity/migrations/0001_identity_init.sql:26` |
| `devices_user_id_fkey` | `devices.user_id` → `users.id` | CASCADE | 同上 `:41` |
| `sessions_user_id_fkey` | `sessions.user_id` → `users.id` | CASCADE | 同上 `:54` |
| `sessions_device_id_fkey` | `sessions.device_id` → `devices.id` | CASCADE | 同上 `:55` |
| `room_pairs_room_id_fkey` | `room_pairs.room_id` → `rooms.id` | RESTRICT | `syncwave-rust/services/collaboration/migrations/0001_collaboration_init.sql:26` |
| `room_members_room_id_fkey` | `room_members.room_id` → `rooms.id` | RESTRICT | 同上 `:35` |
| `messages_room_id_fkey` | `messages.room_id` → `rooms.id` | RESTRICT | 同上 `:64` |
| `room_events_room_id_fkey` | `room_events.room_id` → `rooms.id` | RESTRICT | 同上 `:94` |
| `room_events_message_id_fkey` | `room_events.message_id` → `messages.id` | RESTRICT | 同上 `:97` |
| `user_control_events_room_id_fkey` | `user_control_events.room_id` → `rooms.id` | RESTRICT | 同上 `:114` |

身份库 4 个 + 协作库 6 个 = **10 个**。两库的其余约束都是 PK/UNIQUE/CHECK，无其他 FK。

### 3.2 当前主键/规范键

| 表 | 主键 / 规范唯一键 | 说明 |
| --- | --- | --- |
| `users` | PK `id`；UNIQUE `username` | 用户名精确查找的唯一来源；无显示名索引（本轮无模糊目录需求）。 |
| `user_credentials` | PK `user_id`（兼一对一） | 删除 FK 后仍是身份凭证一对一约束；PK 不可丢。 |
| `devices` | PK `id` | 当前无按 device 的运行时读查询。 |
| `sessions` | PK `id` | token 验证按 session PK；`sessions_active_user_idx`、`sessions_device_id_idx` 未被当前 SELECT 使用。 |
| `rooms` | PK `id` | `rooms_activity_idx (last_activity_at DESC, id)` 是房间列表游标的目标索引，但受 membership 过滤影响，见 §3.6 与 §6.8。 |
| `room_pairs` | PK `room_id`；UNIQUE `(user_low, user_high)`，CHECK low<high | 两个约束都必要：一房间一对、一对只有一房间；直接会话去重由唯一键 + advisory lock 双保险。 |
| `room_members` | PK `(room_id, user_id, membership_epoch)`；部分唯一 `(room_id, user_id) WHERE left_at IS NULL` | 重新加入保留 epoch 历史；活跃唯一约束不可删除。 |
| `messages` | PK `id`；UNIQUE `(room_id, room_seq)`；UNIQUE `(room_id, sender_id, client_msg_id)` | 真实身份/顺序/幂等键；都需要 DB 唯一保证。 |
| `room_events` | PK `(room_id, change_seq)` | 消息变更日志；另有无当前运行时查询的 `room_events_message_idx`。 |
| `user_control_events` | PK `(user_id, control_seq)` | 用户控制流；另有仅测试使用的 `user_control_events_room_idx`。 |
| `user_sync_counters` | PK `user_id` | 控制序列水位。 |
| `outbox_events` | PK `id` | 聚合/事件类型字段是普通列（当前 CHECK `aggregate_type IN ('room','message')`），无 FK。 |

### 3.3 当前索引使用审计

`pg_indexes` 确认索引与迁移一致。按当前运行时查询（§3.4）分类：

| 表 | 索引 | 当前状态 / 结论 |
| --- | --- | --- |
| `users` | `users_pkey`、`users_username_key` | 必需；PK 用于批量 hydration，唯一索引用于精确用户名查找。 |
| `user_credentials` | `user_credentials_pkey` | 必需。 |
| `devices` | `devices_pkey`、`devices_user_id_idx` | PK 必需；`devices_user_id_idx` 仅 FK cascade/未来清理，当前无运行时读。 |
| `sessions` | `sessions_pkey`、`sessions_active_user_idx`、`sessions_device_id_idx` | PK 必需；后两个当前无运行时读，主要服务 FK cascade/未来 session 管理。保留到显式清理/会话列表设计确定。 |
| `rooms` | `rooms_activity_idx` | 房间列表游标的目标索引；小数据计划未选它，必须代表性数据复验。 |
| `room_pairs` | `room_pairs_pkey`、`room_pairs_pair_unique` | 都是正确性约束；pair_unique 被直接会话查重使用。 |
| `room_members` | `room_members_pkey`、`room_members_active_pair`（部分唯一）、`room_members_active_user_idx`（部分）、`room_members_room_idx` | 前三个必需/核心；**`room_members_room_idx` 是 PK 的最左前缀，且活跃查询有 active_pair 可选，属高置信冗余候选**，但不在删 FK 迁移里删。 |
| `messages` | `messages_pkey`、`messages_room_seq_unique`、`messages_sender_client_unique` | 全部必需（PK、顺序、幂等）。 |
| `room_events` | `room_events_pkey`、`room_events_message_idx` | PK 用于同步；`room_events_message_idx` 当前无运行时查询/测试引用，候选清理/或等未来“按消息查变更”需求。 |
| `user_control_events` | `user_control_events_pkey`、`user_control_events_room_idx` | PK 用于 bounds/范围查询；room_idx 仅当前测试按 room 计数使用，无生产查询，候选/等 room 清理设计。 |
| `user_sync_counters` | `user_sync_counters_pkey` | 必需。 |
| `outbox_events` | `outbox_events_pkey`、`outbox_pending_idx`、`outbox_aggregate_idx` | pending 部分索引被 claim 计划使用；`outbox_aggregate_idx` 当前仅测试聚合查询使用，候选清理/等运维查询。 |

**重要**：PK/UNIQUE 索引即使没有显式 SELECT 也不能按“未使用”删除，因为它们承担唯一/外键历史语义（FK 删后唯一语义仍在）。候选清理只针对显式非唯一索引，且要有代表性 EXPLAIN 对比、受影响测试和 lead 批准。Index 快照应在删 FK 迁移前后比对（`pg_indexes` 不变）。

### 3.4 运行时 SQL 清单（按查询族）

本次在源码中检索到约 76 个 `sqlx::query*` 调用点：Identity `src/store.rs` 17 个；Collaboration `service.rs` 45、`sync.rs` 5、`outbox.rs` 7；`crates/platform/src/health.rs` 2 个（身份/协作共享探针）。这只是调用点计数，不是去重语句数；动态 `format!`、常量拼接和可选参数分支需在清单中展开。完整清单在后续 Wave 维护（§5.2）。

| 查询族 | 入口/代码位置 | 访问路径与事务边界 |
| --- | --- | --- |
| Identity 注册/登录/刷新/登出/WS ticket 校验/资料读写 | `services/identity/src/store.rs:92-443` | 注册：`users` + `user_credentials` 同事务；登录按 `users_username_key`、credentials PK；会话创建 `devices`+`sessions` 同事务；access/refresh/WS 校验都按 `sessions` PK；`sessions FOR UPDATE` 用于 refresh 轮换。批次用户查询 `id = ANY($1)`，Identity 上限 100（`services/identity/src/http.rs:637-651`；调用端 chunk 100 见 `services/collaboration/src/identity.rs:105-135`）。 |
| Identity 健康/元数据 | `crates/platform/src/health.rs:147`、`health.rs:119`；`services/collaboration/src/outbox.rs:440-443` | `SELECT 1` 与启动时 `pg_roles` 元数据检查；不查业务表。 |
| 房间列表/房间详情/同步目录 | `services/collaboration/src/service.rs:16-51`（`ROOM_SUMMARY_SELECT`）、`:878-920`、`:570-594`；`sync.rs:405-415` | `rooms JOIN room_members`（用户过滤）+ LATERAL 取最新一条消息；排序分别为 `(last_activity_at,id)` 与 `r.id`；需要重点验证用户过滤+排序的索引支持。 |
| 活跃成员/锁房间/房间摘要 | `service.rs:424-457`、`:557-568`、`:1711-1738` | `rooms FOR UPDATE`（成员/消息/已读/撤回写路径）或 `FOR SHARE`（路由器快照）；活跃成员用部分索引；读快照/`REPEATABLE READ READ ONLY` 用于消息历史与同步。 |
| 成员列表 | `service.rs:922-963` | `room_members WHERE room_id = ? AND left_at IS NULL AND user_id > cursor ORDER BY user_id LIMIT ?`；部分唯一索引支持。 |
| 创建房间/加成员/移除/禁言 | `service.rs:604-785`、`:965-1183` | 一组房间行锁 + 校验 + 成员写入 + `acl_version` 自增 + control/outbox 事件；群创建最多 500 成员时，成员 INSERT 和 control event 逐行循环（`:744-755`、`:838-845`）。 |
| 发消息/幂等/序列 | `service.rs:1249-1369` | 锁 room → 查/验幂等唯一键 → 更新 `rooms.last_seq/last_change_seq/last_activity_at` → INSERT message → room_event → 更新 sender read_seq → outbox；单事务。 |
| 消息历史 / after_change | `service.rs:1371-1578` | `messages` 按唯一 `(room_id, room_seq)` 做 keyset；`room_events` 按 PK `(room_id, change_seq)`；`ANY($2)` 最多 `limit+1` 个 message id（上限 101）；读事务只读。 |
| 撤回/已读 | `service.rs:1580-1707` | 撤回锁 room 后 `messages ... FOR UPDATE`；更新消息/room counter/room_event/outbox；已读锁 room 后更新活跃成员。 |
| `/sync` 控制序列 | `sync.rs:297-400` | `user_sync_counters` PK、`user_control_events` PK 做 MIN/MAX 与范围；`REPEATABLE READ READ ONLY`；token 绑定 `upper/control_seq/...`。 |
| Outbox Worker | `outbox.rs:222-426` | 领取：`outbox_events` 部分 `pending` 索引 + `FOR UPDATE SKIP LOCKED`；按 worker/generation 条件更新；未知 event type/unsupported schema version 直接标记 failed。 |
| 其他关键写路径 | `service.rs:474-540` | `user_sync_counters` upsert、control event、outbox insert 与业务写同事务；`pg_advisory_xact_lock(hashtextextended('direct:low:high',0))` 在直接会话创建事务内串行化同一对用户。 |

### 3.5 新功能会触及的表/约束/查询

| 功能族 | 现有受影响对象 | 需要 lead 冻结/补充的计划检查 |
| --- | --- | --- |
| 好友/联系人/备注/拉黑 | Identity `users`（精确查找 + 批量 hydration）；新表；若需要同步/实时，`user_control_events`/`outbox_events` 的 CHECK 与事件类型 | 好友关系自然键唯一（对等关系的规范化 key 或 owner 级双写，需二选一并测试）；待处理请求与历史/重申请的部分唯一语义；列表按 `(owner, 排序键)` 的 keyset；不得跨库 JOIN 显示名；新增用户外部 ID 只能经 Identity API 校验。 |
| 群资料/角色/成员/禁言/转让/解散 | `rooms`（名称/类型、群公告/头像等候选新字段、`acl_version`）、`room_members`（`role` CHECK 目前仅 `owner`/`member`，`muted_until`，加入新角色/全员禁言）、`ROOM_SUMMARY_SELECT`、`list_members`、成员写路径、`membership_snapshot`、control/outbox 事件 | 角色变化/全员禁言必须更新相应版本/ACL 并进入同步/路由；群资料变更需决定变更事件与 `/sync` 表达能力；群创建 500 成员的逐行写入纳入实测；`room_members_role`、`outbox_aggregate_type`、`user_control_events.event_type` 等 CHECK 需要迁移。 |
| 会话置顶/免打扰 | `room_members`（或独立用户-房间状态表）、`ROOM_SUMMARY_SELECT`、`list_rooms`、`/sync` 目录/token | 明确 store 生命周期：放 `room_members` 会随 `membership_epoch` 在离群重入时丢失；若独立表须有自然唯一键与清理责任。跨设备可见必须有事件/版本或目录重拉规则；置顶排序会改变房间列表查询计划，必须用代表性种子重做 `EXPLAIN`；现有 `has_unread` 派生字段不要改成计数列。 |
| 文件/图片（Files 服务） | `messages.content`/`content_type`（文件引用，不复制文件元数据）；`rooms` 群头像可能引用文件；`users.avatar_url` 现有文本字段；未来 Files 独立 DB | Files 是新服务、独立库与迁移；Collaboration 只保存 `file_id`（及必要业务上下文）。跨服务校验（存在性、归属、绑定/清理）必须通过内部 API/事件，不能在消息事务内做外部网络调用；不能加跨库 FK。文件元数据 P99 按 JSON 门槛，字节上传/下载另设门槛（本轮未冻结）。 |
| 表情包/自定义表情 | `messages` content type/content；表情包/收藏/最近使用新表（若冻结）；可能引用 Files | 新表按 owner/自然键唯一与 keyset；不得把文件 URL/元数据复制进消息；若用户级收藏/最近使用需同步，同样触及 `user_control_events`/`outbox_events`/`/sync` 扩展问题。 |
| 全文搜索（明确不在本轮） | 当前 `messages` 无 GIN/tsvector 搜索索引 | 不新增 `LIKE '%'` 或全文索引；如未来需要，按开源证据走独立搜索投影/索引与运维方案。 |
| 全局 | `outbox_events`、`user_control_events`、`messages.content` 长度 CHECK、`rooms`/`room_members` CHECK | 新事件类型/聚合类型/角色枚举/状态机是 schema 变更，必须有迁移、3 个开源对照、查询清单和真实测试；`outbox.rs` 的 `subject_for`/`mark_failed` 行为意味着新事件类型不加映射会被 worker 直接丢弃为 failed。 |

**具体 schema 阻塞点**：
- `room_members_role CHECK IN ('owner','member')`（Collaboration 迁移 `:46`）——群管理员、转让等必然需要扩展。
- `rooms.last_seq/last_change_seq/last_activity_at` 的更新点在发消息/撤回路径；`acl_version` 在成员/禁言等权限变化路径递增。群资料/角色若要被在线路由、客户端同步感知，需要设计并记录版本递增/事件策略。
- `outbox_events.aggregate_type CHECK IN ('room','message')`（`:158`）与 `room_events` 只表达消息（`message_id` 非空，`:97`）意味着好友/群资料/设置事件不能强行塞入现有消息事件表。
- `user_control_events.room_id NOT NULL`、`event_type CHECK IN ('room.added','room.removed')`（`:114-125`）意味着用户级好友/设置同步如果复用该表，需要一次明确的 schema 迁移和 token 兼容设计。

### 3.6 只读 EXPLAIN 实测（小数据，仅验证计划形状）

以下均由只读 SQL 会话对现有 dev 数据实际执行 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；参数按代码 SQL 形状用字面量/带类型的 NULL 替代可选游标。**数据规模远低于代表性规模；这些数值不能作为 DB/P99 门槛或 Wave 验收证据。**

| 查询 | 实际计划要点 | 执行时间（单次） | 实际行数/说明 |
| --- | --- | --- | --- |
| 房间列表（用户 `650775154338570240`，首 51 条） | `Limit → Sort(quicksort, memory) → Nested Loop Left → Hash Join`；用户侧 `Index Scan room_members_active_user_idx`；房间侧 `Seq Scan rooms`；LATERAL 为 `Limit → Index Scan messages_room_seq_unique Backward`，loops=21 | 0.370 ms（Planning 2.007 ms） | 21 行；小库下未使用 `rooms_activity_idx`，需重用户/冷用户/大数据复验 |
| `/sync` 目录（同用户，`ORDER BY r.id`） | 同上结构，额外 `Sort(r.id)`；`Seq Scan rooms`；LATERAL loops=21 | 0.415 ms（Planning 1.651 ms） | 21 行；无用户排序复合索引支持，需复验 |
| 消息历史（room `650775180578144256`，反向 51 条） | `Limit → Index Scan messages_room_seq_unique Backward` | 0.091 ms | 51 行；索引范围扫描符合预期 |
| 成员列表（room 同上，`ORDER BY user_id LIMIT 51`） | `Limit → Index Scan room_members_active_pair Forward` | 0.104 ms | 2 行；符合预期 |
| 活跃成员查询（room+user） | `Index Scan room_members_active_user_idx`（非 active_pair） | 0.081 ms | 1 行；小数据下计划选择不稳定，scale 后需确认 |
| 消息幂等查询（room+sender+client_msg_id） | `Index Scan messages_sender_client_unique` | 0.071 ms | 1 行；符合预期 |
| `/sync` 控制事件范围（用户 `650775160445476864`，51 条） | `Limit → Index Scan user_control_events_pkey` | 0.313 ms | 51 行（该用户共 266 条控制事件） |
| `/sync` MIN/MAX 覆盖范围 | `Result → Limit → Index Only Scan user_control_events_pkey` | 0.070 ms | 1 行；使用索引仅扫描，种子后注意 visibility map/Heap Fetches |
| Identity 用户名精确查询 | `Seq Scan users` | 0.057 ms | 1 行；users 仅 72 行，不能说明索引（应使用 `users_username_key`） |
| Identity 批量 `id = ANY($1)` | `Seq Scan users` | 0.012 ms | 1 行；同上，小表不具代表性 |
| Outbox claim（与代码同形的 UPDATE CTE） | 仅 `EXPLAIN`（**未执行**）：`ModifyTable → Limit → LockRows → Index Scan outbox_pending_idx`，内侧 `outbox_events_pkey` | 未执行 | 验证 partial index 被使用；未产生写执行时间 |

局限：小表计划可能翻转（例如活跃成员查询未选 active_pair、用户名查询 Seq Scan）；`EXPLAIN ANALYZE` 单次时间不是 P99；没有写入执行证据；没有代表性数据；没有 `auto_explain` 并发 SQL 样本。

### 3.7 新索引优先级与避免冗余字段

**现有表最需要先做代表性 EXPLAIN、再决定是否加索引的对象**：

1. `rooms`/`room_members` 的房间列表与 `/sync` 目录访问路径：按用户过滤后按房间活动时间或 `r.id` 排序。当前既没有“用户成员关系 + rooms 排序键”的一体化索引，也不能用一条单表索引直接完成 join 排序；数据倾斜下可能需要覆盖索引、查询改写（首页/深页两段式）或经测量后接受现有计划。**优先级最高，未测量前不加索引、不把 `last_activity_at` 物化到 `room_members`。**
2. Wave 1 新建的好友申请/好友关系/备注/拉黑表：这是接下来新增索引最多的域；需要自然键唯一（对等关系的规范化 pair 或 owner 级双写二选一）、待处理/历史状态的部分唯一、按 owner 的列表/请求箱 keyset 索引。它们应随新表迁移一起设计并由功能 brief 提供 3 开源证据。
3. Wave 2 置顶/免打扰存储：若采用独立用户-房间状态表，需要唯一自然键和按用户/置顶顺序的查询索引；若放 `room_members`，先证明现有 `(user_id) WHERE left_at IS NULL` 足够并解决 epoch 生命周期与同步，再决定是否扩展索引。
4. Files 服务新库（Wave 3）：文件 ID 主键、对象 key 唯一、所有者的文件列表索引等由 Files 设计冻结；Collaboration 侧**不需要**为文件元数据设计索引，除非出现“按文件反查消息”的真实查询，且那应先走 Files 服务/事件投影设计。
5. 表情/贴纸新表（Wave 4）：按 owner/自然键唯一与列表 keyset 建最小索引，不预建搜索索引。

**当前 P1 表不需要新增索引的热路径**（已由现有索引支撑，除非代表性 EXPLAIN/P99 显示回归）：`users` 精确用户名与批量 PK；`user_credentials` PK；`sessions` PK；`messages` 的 `(room_id, room_seq)` 与 `(room_id, sender_id, client_msg_id)`；`room_events` 的 `(room_id, change_seq)` 及 `(room_id, message_id, change_seq DESC)`（后者当前无查询，但保留待清理决策）；`user_control_events` / `user_sync_counters` 的 user 维度主键；Outbox pending 部分索引。不要为了“可能有搜索/排序”预建 `display_name`、`content`、`last_message` 等索引。

**避免冗余字段（本轮明确）**：
- 不在 `rooms` 或 `room_members` 上添加 `member_count`：群成员上限 500，现有 `count(*)` 走部分索引/小范围读取即可；新增计数要维护事务不变量和修复机制，除非有代表性查询证据。
- 不在房间/成员行复制 `last_message` 内容或文件元数据/URL：现有 LATERAL 按 `messages_room_seq_unique` 取最新一条；复制正文会与撤回/编辑一致性冲突，复制文件元数据会违反 Files owner 边界。
- 不添加 `unread_count`：现有 `has_unread`/`last_seq > last_read_seq` 派生语义已与 `room_seq`/`last_read_seq` 同事务维护；额外计数只增加漂移面。
- 不在好友关系里复制 Identity 的 `display_name`/`username` 作为权威字段（排序需要本地快照时必须冻结过期/修正规则，当前不建议）。
- 不用通用 `deleted_at` 布尔列替代已有的状态/时间（`left_at`、`revoked_at`、`recalled_at`、`muted_until`）；新生命周期先定义状态机和时间字段，不默认新建“万能软删除”。
- 保留并依赖现有事务不变量字段：`rooms.last_seq/last_change_seq/acl_version/last_activity_at`、`room_members.join_seq/last_read_seq/membership_epoch`、`messages.version`、`outbox claim_generation`；这些不是可随意去掉的冗余列。新增物化字段/计数只有在“查询收益经 EXPLAIN 证明、同事务维护且可对账”时才合法。

## 4. 无外键迁移与完整性替代

### 4.1 推荐迁移（仅草案，未执行）

独立 forward-only 迁移，不修改既有迁移；保留所有 PK/UNIQUE/CHECK/索引。迁移内按显式真实约束名删除，**不用 `IF EXISTS` 掩盖漂移**；当前 pre-release 可直接在事务内执行。未来若表上已有大量数据/在线流量，删除约束需要 `ACCESS EXCLUSIVE` 元数据锁（快速但会阻塞），应在低峰或维护窗口执行并监控锁等待。

建议 Identity `syncwave-rust/services/identity/migrations/0002_remove_foreign_keys.sql`：

```sql
ALTER TABLE user_credentials DROP CONSTRAINT user_credentials_user_id_fkey;
ALTER TABLE devices           DROP CONSTRAINT devices_user_id_fkey;
ALTER TABLE sessions          DROP CONSTRAINT sessions_user_id_fkey;
ALTER TABLE sessions          DROP CONSTRAINT sessions_device_id_fkey;
```

建议 Collaboration `syncwave-rust/services/collaboration/migrations/0002_remove_foreign_keys.sql`：

```sql
ALTER TABLE room_pairs            DROP CONSTRAINT room_pairs_room_id_fkey;
ALTER TABLE room_members          DROP CONSTRAINT room_members_room_id_fkey;
ALTER TABLE messages              DROP CONSTRAINT messages_room_id_fkey;
ALTER TABLE room_events           DROP CONSTRAINT room_events_room_id_fkey;
ALTER TABLE room_events           DROP CONSTRAINT room_events_message_id_fkey;
ALTER TABLE user_control_events   DROP CONSTRAINT user_control_events_room_id_fkey;
```

迁移顺序建议：Phase 1 先执行该 schema 规范迁移及配套测试，再允许任何新功能迁移；每个服务独立迁移、独立验证。新功能迁移不得包含任何 `REFERENCES`/`FOREIGN KEY`。注意：旧 `0001` 迁移文件会永久保留 FK 文本（forward-only 历史），因此自动化门禁不能简单 grep 全部迁移文件后就断言当前 schema；**以迁移后的 `pg_constraint` 和新增迁移 diff 为准**。

### 4.2 迁移前/后验证

迁移前：FK 覆盖的关系应为 0（因为 FK 在且当前写入路径遵守约束）；`session_device_owner_mismatch` 不由 FK 保证，单独观察。

```sql
-- Identity：除了 FK 已覆盖的关系，还检查设备归属一致性（FK 本身并不保证这一条）
SELECT 'user_credentials→users' AS check_name, count(*) FROM user_credentials c
  LEFT JOIN users u ON u.id = c.user_id WHERE u.id IS NULL
UNION ALL
SELECT 'devices→users', count(*) FROM devices d
  LEFT JOIN users u ON u.id = d.user_id WHERE u.id IS NULL
UNION ALL
SELECT 'sessions→users', count(*) FROM sessions s
  LEFT JOIN users u ON u.id = s.user_id WHERE u.id IS NULL
UNION ALL
SELECT 'sessions→devices', count(*) FROM sessions s
  LEFT JOIN devices d ON d.id = s.device_id WHERE d.id IS NULL
UNION ALL
SELECT 'session_device_owner_mismatch', count(*) FROM sessions s
  JOIN devices d ON d.id = s.device_id WHERE d.user_id <> s.user_id;

-- Collaboration
SELECT 'room_pairs→rooms' AS check_name, count(*) FROM room_pairs p
  LEFT JOIN rooms r ON r.id = p.room_id WHERE r.id IS NULL
UNION ALL
SELECT 'room_members→rooms', count(*) FROM room_members m
  LEFT JOIN rooms r ON r.id = m.room_id WHERE r.id IS NULL
UNION ALL
SELECT 'messages→rooms', count(*) FROM messages m
  LEFT JOIN rooms r ON r.id = m.room_id WHERE r.id IS NULL
UNION ALL
SELECT 'room_events→rooms', count(*) FROM room_events e
  LEFT JOIN rooms r ON r.id = e.room_id WHERE r.id IS NULL
UNION ALL
SELECT 'room_events→messages', count(*) FROM room_events e
  LEFT JOIN messages m ON m.id = e.message_id WHERE m.id IS NULL
UNION ALL
SELECT 'room_event_message_room_mismatch', count(*) FROM room_events e
  JOIN messages m ON m.id = e.message_id WHERE m.room_id <> e.room_id
UNION ALL
SELECT 'user_control_events→rooms', count(*) FROM user_control_events e
  LEFT JOIN rooms r ON r.id = e.room_id WHERE r.id IS NULL;
```

迁移前记录这些结果与 `pg_indexes` 快照；若 FK 覆盖的检查出现非零，先调查并修复，再执行删 FK；owner mismatch 本就不由 FK 覆盖，若出现应先记录并决定修复责任，但不要把它误认为 FK 已保证。不要把“FK 不覆盖的更强不变量”误以为已由 FK 保证。

迁移后验证：
1. 每个服务库 `SELECT count(*) FROM pg_constraint WHERE contype='f' AND connamespace='public'::regnamespace` 为 0；`pg_constraint` 中 PK/UNIQUE/CHECK 数量与迁移前相同或不含预期的丢失；`pg_indexes` 快照无意外差异。
2. 新 schema 测试验证所有唯一/部分唯一/CHECK 仍在；角色/grants 不变（runtime 仍不能 DDL、不能跨库连接）。
3. 重跑全部真实集成测试，并用 §4.2 的孤儿检查（测试写入前后）验证；新增服务的跨服务引用通过 API/事件负向测试验证。
4. 重复执行迁移（sqlx migrator 幂等路径）与 fresh-DB 全量迁移两条路径都要在 `migration_contract` 中验证；更新 `_sqlx_migrations` 预期计数（当前两服务测试都断言 `applied == 1`，见 `services/identity/tests/migration_contract.rs:30-34`、`services/collaboration/tests/migration_contract.rs:30-34`）。

### 4.3 FK 提供的语义如何替代

| FK 提供的能力 | 替代方案 | 边界/测试 |
| --- | --- | --- |
| 拒绝引用不存在内部父行 | 所有写入只走服务层事务；写前锁/查父行（现有 `lock_room`、`ensure_active_member`、`room_exists` 等）；唯一约束兜底竞争 | 关键写路径的服务级负向测试；测试/运维 SQL 禁止直接写入伪造关系；每 Wave 的孤儿检查。 |
| ON DELETE CASCADE（Identity 用户删除时清 credentials/devices/sessions） | 未来若实现账户删除，必须在单一事务显式按顺序删除：先 sessions（可按 device_id 用 `sessions_device_id_idx` 删除，包括已撤销会话；不能只用仅覆盖 active 的部分索引），再 devices（`devices_user_id_idx`）、user_credentials（PK）、users；或明确禁止硬删除并改为可保留 ID 的停用/墓碑 | 当前 runtime 没有用户删除 API；不能保持“DELETE users 自动清子表”的假象。任何未来硬删除需专门 OpenSpec/测试。 |
| ON DELETE RESTRICT（删除 room/message 前阻止被引用） | 当前 runtime 不硬删除 rooms/messages（消息撤回是 UPDATE）；如未来需要解散/保留清理，须在本地事务显式按顺序删除 `room_events`→`messages`→`room_members`/`user_control_events`/`room_pairs`→`rooms`，或更好采用墓碑 + 同步 reset 语义，避免静默破坏游标覆盖 | 先设计 room 生命周期和 `/sync` reset 规则，不能只“把 FK 删掉”。 |
| FK 校验隐含的 `FOR KEY SHARE` 锁与级联 | 不需要替代；删 FK 去掉额外父行锁。但房间级 `FOR UPDATE` 仍负责消息/成员序列化；不要因为删 FK 就把 `FOR UPDATE` 改成弱锁，除非有并发测量与安全性论证（Zulip 文档也只在“不删除/不改 key”时推荐 `FOR NO KEY UPDATE`） | 并发发送、踢人/禁言、撤回、加入/离开、重入 epoch 的真实并发回归。 |
| 数据库层跨表一致性 | 不引入触发器（会增加隐藏写放大、锁与迁移复杂度，且 FK 本身已被用户规则排除）；使用本地事务 + 唯一/部分唯一/CHECK + 真实负向测试 + 运维/测试孤儿审计 | 不新增通用完整性服务/第二缓存；不跨服务数据库 JOIN。 |

**不允许的做法**：用触发器模拟 FK、用应用级轮询/补偿掩盖非事务写入、因“无 FK”而弱化事务或唯一约束、把跨服务 ID 复制成第二份权威资料/硬编码存在性。跨服务用户引用继续由 Identity 内部 API 在实际写前校验（现有 `ensure_users_exist` 在事务前 chunk 100 调用，见 `services/collaboration/src/identity.rs:105-135`、`service.rs:542-555`）；跨服务文件引用在 Files API 校验，不在消息事务内做外部网络调用。注意校验-写入之间存在未来用户/文件被删除的窗口；本轮不做用户/文件硬删除（文件生命周期需 Wave 3 设计），这正是无 FK 下必须明确的规则。

### 4.4 必须同步修改的现有测试（交服务 owner；本 brief 不改）

- `services/identity/tests/schema_contract.rs:204-209`（credential 对不存在 user）、`:230-235`（device 对不存在 user）、`:311-322`（session 对不存在 device）用 `expect_fail` 断言 FK 拒绝；删 FK 后这些会变成成功写入，必须移除/改写为“服务负向测试 + 孤儿检查”，不要保留已失效断言。
- `services/collaboration/tests/schema_contract.rs:396-405`（message 对不存在 room）、`:448-455`（room_event 对不存在 message）、`:506-513`（control_event 对不存在 room）同理。
- `services/identity/tests/auth_integration.rs:357-363` 的 `oracle_cleanup` 只执行 `DELETE FROM users`，依赖 CASCADE 清理 credentials/devices/sessions；删 FK 后必须显式按依赖顺序清理（并验证重复运行不积累数据）。
- 现有 Collaboration 测试/夹具直接 `DELETE FROM room_events`、`DELETE FROM messages`（`services/collaboration/tests/room_message_integration.rs:1808,1849`）；删 FK 后这些直接 DML 更容易留下孤儿，必须在测试结束后校验孤儿数或用真实业务撤回/事务回滚。
- 不要把“直接 SQL 写入非法关系”的 DB 负向测试改成断言成功；改为验证 service/API 拒绝并由测试 SQL 检查孤儿。schema_contract 应新增 FK 数为 0（规范化后）与索引快照断言。
- 上述测试更新必须与 0002 迁移同一变更/同一验收证据，不可只让 schema 测试变红后删断言；旧证据按计划失效。

## 5. 代表性种子、EXPLAIN、P99 与 Wave 门禁

### 5.1 代表性种子数据（当前不可执行，依赖后续 schema 冻结）

计划最低规模：**5 万用户、2 万房间、100 万消息、30 万成员关系、25 万好友关系、10 万文件**；只能提高不能降低。建议的最低落地分布如下（具体生成器由 Verification/Perf owner 在后续 Wave 实现并留证）：

| 数据集 | 最低规模 | 必须包含的分布/极端点 | 生成方式/不变量 |
| --- | --- | --- | --- |
| Identity `users` / `user_credentials` | 50,000 用户 | 精确用户名查找账号；热点账号；若干重用户与冷用户；用户名/显示名/头像长度边界 | 可直接 SQL 批量生成，但保留至少一组通过真实 HTTP 注册登录得到的压测账号；若复用预计算 Argon2 哈希，只能用于隔离的测试库并写清 fixture 性质。不变量：唯一用户名、BIGINT Sonyflake 格式。 |
| 其他 Identity | `devices`/`sessions` 支撑压测账号与少量用户，不替代 5 万用户下限 | 活跃/已撤销 session、过期 refresh、已删除设备引用场景 | 真实注册/登录得到的会话优先；如果批量造 session，保持 `sessions.user_id` 与 `devices.user_id` 一致，作为未来显式清理测试的样本。 |
| `rooms` | 20,000 | 直接会话 + 群；至少 1 个 500 成员群；含无消息、少量消息、长期活跃、冷房间；群名/类型边界 | 直接会话与 group 都覆盖；`room_pairs` 只给直接会话；`rooms.last_seq`/`last_activity_at` 与消息一致。 |
| `room_members` | ≥300,000 活跃关系 | 重用户（如数百至上千房间）、普通用户、刚加入/已离开成员；`membership_epoch>1` 的重入历史 | 活跃数量≥30 万；可以有额外 left 行；满足 `last_read_seq BETWEEN join_seq AND room.last_seq`、活跃唯一。每个群的活跃成员数不得超过现有上限 500。 |
| `messages` + `room_events` | 1,000,000 消息；事件与消息一致（至少 1,000,000 条；召回消息有对应 update 事件） | 热点房间（如 20 万条）、深历史房间、短/中/接近 8KiB 内容、少量撤回/不同 content type、有/无文件引用 | seq 连续递增并与 room.last_seq 对齐；id 使用真实 Snowflake 布局/生成器，预留测试 instance/time 口径避免与在线写服务生成的 ID 相撞；不得用 1..N 小整数冒充。 |
| 好友关系（Wave 1 冻结后） | 250,000 关系对（对等关系若双写则为 500,000 行；须写清计量单位） | 双向接受/解除/拉黑/备注/置顶；请求待处理/已处理；重复申请历史 | 使用冻结后的自然键/部分唯一；禁止双写不一致；不能把备注暴露给对方。 |
| 文件（Wave 3、Files 服务） | 100,000 文件记录 | 不同大小/状态/所有者；未绑定/已绑定/删除中；授权负向样本 | 独立 Files DB；对象元数据与对象存储目录一致；对象实际存在；跨服务引用只存 ID；与 Collaboration 无 FK。 |
| Outbox/同步 | Outbox 约 1,000,000 published + 10,000 pending + 少量 failed/过期 claim；`user_control_events` 与成员加入/移除一致（约数十万）；`user_sync_counters` 每活跃用户一行 | 待领取/重试/失败/超时 claim；大 published 历史；同步 control 序列缺口/裁剪样本 | 保持 `outbox_events` CHECK/租约不变量；worker 运行时需保证 pending 队列行为与测量场景隔离；`user_control_events` 的 event_type 仅用当时合法值。 |

生成与运行建议：
1. **专用 perf 环境/库**：不要向现有 dev 或真实生产库灌入百万级数据。在后续 Wave 中创建独立 PostgreSQL 库/角色与独立服务配置（真实迁移/真实角色），每次 attempt 从迁移重建；种子生成脚本的 commit/hash/seed 参数固定并记录。当前 Phase 0 不启动/停止容器、不写库。
2. **生成方式**：使用受版本控制的确定性批量脚本（推荐 PostgreSQL set-based/`COPY` 到刚迁移的 perf 库，脚本可由 psql/SQL 执行；避免 100 万次 HTTP/Argon2）。这只能生成物理上合法的种子；**业务不变量必须显式校验**，不能以“表能插入”替代。热点压测账号使用真实注册/登录，其他用户可批量生成。
3. **加载后处理**：执行 `VACUUM (ANALYZE)` 或等待 autovacuum 稳定（记录 `last_vacuum/last_analyze/reltuples`），因为 `Index Only Scan`（如 sync bounds 的 MIN/MAX）和计划都会受 visibility map/统计影响；记录 `pg_stat_user_tables`。避免在性能测量窗口内 autovacuum 意外切换计划。
4. **查询矩阵**：每个查询须覆盖计划分支（首页/深页、NULL/非 NULL 游标、有/无成员、有/无消息、用户 ID 大小、房间类型）。除上述最低规模外，增加**少量但极端**的行（500 成员群、20 万消息房间、重用户、无好友/大量好友）以暴露排序、N+1、锁竞争；不能用头部平均值掩盖尾部。
5. **数据清理/复验**：性能运行前后重建或清理 perf 库，不以外键级联为清理手段；记录清理 SQL/结果；清理重建后重跑关键 P99 与计划。现有 dev 数据不会被本计划修改。
6. **阻塞项**：好友（Wave 1）、文件（Wave 3）、表情包（Wave 4）数据集依赖对应 schema 与 Files 服务设计冻结；在它们出现前不得声称已满足最低种子规模。身份/协作基础数据可以先覆盖已有表，但最终门槛以功能对应数据齐全为准。

### 5.2 如何枚举所有运行时 SQL

1. **静态清单（主）**：在每个服务 `src/` 上收集全部 SQL 调用点：`sqlx::query`/`query_as`/`query_scalar`/`query` 及 SQL 常量（`USER_COLUMNS`、`MESSAGE_COLUMNS`、`ROOM_SUMMARY_SELECT` 等），展开 `format!` 和可选分支；以“展开常量 + 参数分支后的语句”为一条记录，不按调用点粗略合并。示例：
   - `list_messages` 的 after 分支、before/首页分支分别列出；
   - `list_rooms` 的 cursor NULL/非 NULL 分支；
   - `sync` 的首同步/带 token/range/dir 分支；
   - outbox claim 的 SQL 与事务控制语句、advisory lock、`SELECT 1`、启动 `pg_roles` 检查单独列出；
   - 测试/fixture SQL 单列支持清单，不混入运行时清单；迁移 DDL 不做 EXPLAIN，只做 schema/索引审查。
   - 本次静态计数：Identity `src/store.rs` 17 个、Collaboration `service.rs` 45 + `sync.rs` 5 + `outbox.rs` 7、平台 health 2 个调用点（约 76 个）；这只是起点，以展开后的完整清单为准。
2. **清单字段**：`query_id`、服务、源文件:行/常量、参数/分支、SQL 文本或规范化 hash、调用入口（HTTP/WS/内部 API/Worker/Startup/Health）、涉及表、预期索引、代表性 seed 场景、允许的计划（禁止节点/例外）、证据路径、owner。任何新增/修改 SQL 的 PR 必须先增加/更新条目；无条目不得进入 Wave 完成态。
3. **动态覆盖率（辅）**：在专用 perf 环境运行完整真实测试（正常、负向、并发、故障恢复、Worker、内部 API），同时打开 PostgreSQL `log_statement='all'` / SQLx 语句日志（若增加，使用 perf 专用构建，不能把日志开销带入 P99 运行）；用 `pg_stat_statements` 记录调用次数/queryid。将规范化语句与静态清单对账：**出现未登记 SQL 即门禁失败**。注意 `pg_stat_statements` 是聚合计数，不能替代语句级 P99。
4. **SQL 证据采集与延迟测量分离**：P99 运行使用正常日志级别/无 auto_explain；另起一轮用于 `auto_explain`（或未来的 SQLx span 插桩）采集计划与实际执行时长，避免测量开销污染 P99。本次检查未见 SQL statement logging/auto_explain 配置，后续需要由 perf 工具/环境实现，Phase 0 不修改业务代码。
5. **覆盖声明**：本轮只做了静态 grep 与源码审阅 + 少量只读 EXPLAIN；未声称已枚举全部运行时 SQL 或覆盖动态分支。清单是 Phase 1/各 Wave 的强制产物。

### 5.3 生产 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` 证据

- 每个清单条目在代表性种子库上，用真实参数（包括真实 user/room/message/游标）执行：
  - 读查询：`EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) <exact SQL>`，可在 `default_transaction_read_only=on` 会话中运行。
  - 写查询：**只能在隔离 perf 库**执行 `EXPLAIN ANALYZE`（会真实写入）；用 `BEGIN; <必要前置数据>; EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) <DML>; ROLLBACK;` 或运行完整真实事务后恢复快照。不能对真实/共享开发库运行。Phase 0 未执行任何写语句的 ANALYZE。
  - 并发下写语句的单条 EXPLAIN 不代表锁等待；必须结合真实并发 API 测试、`pg_stat_activity`/`pg_locks` 与 P99。
- 原始 JSON 文件原样保存（不得只存手写结论），每份记录 query_id、参数、seed 版本、分支、环境、命令、退出码；从 JSON 解析并记录顶层 `Planning Time`、`Execution Time`、节点树/`Actual Loops`/`Actual Rows`/扫描方式/索引名/排序方式/缓冲区（Shared Hit/Read、Temp Read/Written）/`Sort Method`/`Heap Fetches`。
- 必备场景：§5.1 的所有分布；首页与深页、冷用户与重用户、有/无成员/消息、群成员上限、索引边界/空结果；并至少在 seed 重建后再跑一次核心计划，防止计划依赖陈旧统计。
- 当前小数据只读结果见 §3.6；它们只说明索引在最低层存在和被使用，**不能替代代表数据证据**。`EXPLAIN` 的对象是实际 SQL 与真实参数，禁止用简化查询/假参数/小表通过。

**计划检查（建议的机器门禁）**：
- 声明必须使用的索引的查询：检查计划节点出现预期索引；`Rows Removed by Filter`/`Recheck` 异常大、`Actual Loops` 与返回行同阶放大（N+1 式相关子查询）要查明；房间列表 LATERAL 当前是有 LIMIT 的每行一次索引查找，允许，但须记录 loops 与页面上限。
- 大表（>10,000 行）出现 `Seq Scan`/`Parallel Seq Scan` 必须有例外记录（原因、数据下界、替代方案、批准人）；否则失败。
- 禁止外部磁盘排序（`Sort Space Type: Disk`，特别是无界结果）；允许受 LIMIT 的 `top-N heapsort`/内存排序，但须记录。
- 禁止无界 OFFSET（静态 SQL 检查）；结果必须受 keyset/LIMIT 限制。
- 每个新增/变化索引必须关联具体 query_id、EXPLAIN 和 P99；不得仅因“数据量小”跳过计划检查；不得降低阈值。计划的索引选择随数据规模变化，必须用最终代表性种子复验。

### 5.4 P99 测量方法和阈值口径

现有 harness 的差距：
- `syncwave-rust/tests/fixture/auth_budget.mjs:151-170` 仅 100 次/档刷新并测幂等；`:206-215` 普通接口最低 20 次。
- `tests/fixture/collaboration_budget.mjs:81-92` 的 `measured()` 在非预期状态立即 `throw`，会截断后续样本分母；多数操作每接口 20 次。它们可作为 S2/S3 历史证据，但**不能作为新计划的门禁证据**。

建议流水线（真实依赖、无 mock）：
1. **入口与依赖**：真实服务进程、真实 PostgreSQL/Redis/NATS/JetStream/MinIO（涉及文件时）、真实账号/房间/消息；压测客户端与服务在同一主机 loopback（记录硬件/虚拟化/容器配置），不包含渲染与外部网络。
2. **warm-up**：服务和连接池已启动，每个场景/接口先做不计入样本的 warm-up（建议至少 200 次/worker 或 ≥30 秒，取更长者；写接口用独立 warm-up 房间/账号避免污染测量房间）；确认数据库/Redis 缓存自然预热但不跳过任何真实查询。记录 `shared_buffers` 命中、服务连接池配置。
3. **并发档**：对每个接口/场景按 **1、5、10 个持续工作者**分别测量；共 3 档。使用独立 perf 账号/数据；写操作使用不同 `client_msg_id`/对象，不自动重试、不客户端合并、不启缓存替身。
4. **样本量**：每个接口 × 每档至少 **1000 个有效样本**（总样本，不是每 worker）；同一接口若有不同计划分支/场景（首页 vs 深页、冷 vs 热、不同房间/用户），分别记录，不能让容易的路径稀释困难路径。每个样本记录：场景、tier、worker、起始/结束单调时间、耗时 ns/ms、状态码/操作结果、是否有效。至少保留原始 JSONL 样本与计算脚本，不只保留汇总。
5. **时间边界**：从发出请求前到完整响应体读取结束（HTTP）；WS 的 persisted ACK/推送按客户端观察到完整帧的路径单独定义并记录；内部 API 从调用方发起至完整响应结束。包含 JSON 序列化与反向代理/服务框架开销，不包括 Electron 渲染和外部 ISP。禁止用浏览器/内存 mock 替代。
6. **失败口径**：所有尝试都计入成功率分母；任何非预期状态、超时、连接错误、取消、响应 schema 不符都是失败并记录。正常接口成功率为 100% 才可能通过；负向/故障场景单独报告预期状态，不混入正常 P99；不使用自动重试掩盖延迟。`measured()` 这类遇错即抛的脚本必须升级为先记录再在末尾门禁失败。
7. **百分位定义**：排序后按 nearest-rank：索引 `min(n-1, max(0, ceil(q*n)-1))`（与现有 `auth_budget.mjs:66-70` 一致）；报告样本数、成功率/状态分布、P50/P95/P99、min/max/吞吐、错误、CPU/内存、Postgres 连接/锁等待/死锁、Outbox/队列深度（适用时）。1000 样本的 P99 是排序后第 990 个值。
8. **阈值**（沿用计划，不自行降低）：
   - 全部新增/受影响 JSON HTTP/WS/内部接口：**P99 < 100 ms**；
   - 热点接口（发送/ACK、好友/群资料与会话/联系人/成员列表、置顶/免打扰等）：**P99 ≤ 50 ms**；每个 Wave 冻结热点清单，不能用“非热点”把已点名接口移出；
   - DB 点查/唯一键/索引范围：**SQL P99 ≤ 5 ms**；多表列表/同步页：**SQL P99 ≤ 10 ms**。SQL P99 需在实际并发下按 query_id 采集（`auto_explain` 或 perf 专用 SQLx span；不得用 HTTP 总延迟代替，也不得用单次 EXPLAIN 代替 P99）；
   - 文件字节上传/下载：不套 JSON 门槛；另测首字节、有效吞吐、失败/取消/重连，门槛在真实 MinIO 环境测量后由 lead 冻结；文件元数据/授权接口仍按 JSON 门槛。
9. **复验**：在数据清理/重建后重复验证核心计划与 P99；记录 run 绑定 revision、seed hash、环境、命令退出码、原始样本；结果不达标先改查询/索引/事务/模型，不能降低断言或用缓存命中/小数据通过。当前未实测 P99，不报告任何 P99 数值。

### 5.5 每个 Wave 的门禁（no-FK / 索引 / 计划 / 性能）

**公共门禁（每个 Wave 都必须满足；独立验证由验证/验收角色执行）**：

| 门禁 | 检查内容 | 通过条件 / 证据 |
| --- | --- | --- |
| G1 Schema 规范 | 新迁移只使用无 FK；检查 `pg_constraint`；PK/UNIQUE/CHECK/部分唯一/索引未丢失；BIGINT 业务 ID，无 UUID；字段/表有 3 个开源证据 + “为何不能复用” + 替代比较；新表/字段按“最小字段”审查 | 新增迁移中没有 `REFERENCES`/`FOREIGN KEY`（只看新增 diff；旧 0001 文本是历史）；迁移后 FK 计数为 0；fresh DB 迁移 + 既有 DB 升级都通过；schema_contract/迁移测试更新；角色/runtime 权限不变。 |
| G2 Query 清单 | 所有新增/变化运行时 SQL 加入清单；测试/fixture SQL 单列；`/sync`/Worker/内部 API/健康探针纳入；无未登记运行时 SQL | 清单条目覆盖分支与参数；动态捕获（`log_statement`/`pg_stat_statements`）与静态清单对账通过；任何未登记 SQL 视为失败。 |
| G3 EXPLAIN/计划 | 代表性种子（§5.1 最低规模与倾斜分布）；各 query_id 的原始 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；计划规则检查 | 证据绑定 revision/seed hash/环境/命令/退出码；无未批准大表 Seq Scan、无无界 OFFSET、无外部磁盘排序；预期索引与 buffer/loops 记录；新增/变化索引均有对应 EXPLAIN；异常已登记且 lead 批准。 |
| G4 性能 | 受影响/新增接口按 1/5/10 档、每档每接口 ≥1000 有效样本；真实依赖；正常场景成功率 100%；阈值满足；资源/锁/连接指标记录 | raw JSONL 样本 + 计算脚本 + 汇总；P99 达标（JSON/热点/SQL/文件字节各自口径）；清理重建后复验；不达标不得标 passed。 |
| G5 回归/安全/边界 | 原有核心链路回归；权限拒绝/跨服务/并发/幂等/撤销/重启/失败恢复；无跨服务数据库访问或共享库；runtime 最小授权 | 真实 PostgreSQL/Redis/NATS/JetStream/MinIO/Electron 证据；负向测试断言；孤儿检查 0；无绕过安全边界；失败/阻断如实记录。 |
| G6 独立验收 | 未参与实现的新 Agent 按验收标准复核；证据绑定最终工作树 | 仅 `passed/failed/blocked`；失败/阻塞不能相抵；passed 不自动授权提交/发布/归档。 |

**Wave 重点**：

| Wave | 必须额外重点验证 |
| --- | --- |
| Phase 1 schema 冻结（Wave 1 前） | 完成 0002 删 FK 迁移与测试更新；冻结整体模型/同步事件/自然键/索引；冻结种子与 perf harness 方案；现有 10 个 FK 变 0。 |
| Wave 1 联系人与群 | 联系人/好友表自然键与部分唯一（待处理/历史/重申请）；群角色 CHECK 扩展；500 成员群创建写入路径（当前逐行循环，见 `service.rs:744-755,838-845`）实测与必要批量化；`users` 精确查找/批量 hydration 计划；`/sync`/Outbox 事件约束扩展决定；好友/群页列表 P99 ≤50ms；不复制 Identity 资料；所有新查询无 FK。 |
| Wave 2 会话状态与消息交互 | 置顶/免打扰存储生命周期、同步事件、排序查询计划；`list_rooms`/`/sync` 目录的重用户/冷用户 EXPLAIN；发送/ACK、历史、撤回 P99；不得新增无界 OFFSET/N+1；不得修改已有 `last_read_seq` 语义。 |
| Wave 3 Files 与图片/文件 | Files 独立库/迁移/角色/真实 MinIO；10 万文件种子；跨服务文件引用校验/越权/失败清理；Collaboration 不复制文件元数据、无跨库 FK；元数据 P99；字节传输独立门槛（真实 MinIO 测量后冻结）；消息 `content` 编码/大小边界。 |
| Wave 4 表情包与最终整合 | 新表自然键/索引/keyset；文件引用复用；同步/Outbox/`/sync` 兼容；全量回归、故障恢复、安全/可访问性、真实 Electron；最终独立验收；旧 S2–S5 预算证据（多数 20 样本）不能替代新门槛。 |
| 任意 Wave 中的索引变更 | 只对清单中的查询增加/调整索引；用同 seed 对比前后 EXPLAIN/P99；若删除候选索引（§3.3）必须单独变更与批准，不与功能/删 FK 混做。 |

### 5.6 证据目录与可复现性

建议沿用计划：`docs/engineering/evidence/wechat-im-parity/<phase-or-wave>/<attempt>/`（Phase 0 以后实现；不修改当前证据）。每个 attempt 至少包含：
- `environment.md`：revision/工作树指纹、提交/未提交状态、OS/硬件、PostgreSQL/Redis/NATS/MinIO 版本与配置、服务连接池、PG 关键参数、seed 脚本 hash 与参数、表/索引大小与行数、VACUUM/ANALYZE 时间、观察窗口；
- `schema/`：迁移命令与退出码、`pg_constraint`/`pg_indexes` 前后快照、孤儿检查、负向测试；
- `sql/`：query manifest、静态/动态对账、每个 query_id 的原始 EXPLAIN JSON、参数与分支、计划检查结果；
- `perf/`：raw JSONL 样本、计算脚本、逐接口×档位汇总（P50/P95/P99、成功率分母、错误/状态、吞吐、资源、SQL/锁/连接）、清理/重建记录；
- `REPORT.md`：结论、失败/阻塞与限制；证据必须绑定被测 revision；环境/实现变化后旧证据失效。
- 本文 §3.6 的小数据 EXPLAIN 只是研究观察，**不是**上述目录的验收证据；后续需重新采集。

## 6. 风险、未决问题与不建议照搬

1. **同步事件是最大跨功能 schema 风险**：`/sync` 当前 token/目录围绕 room membership/消息内容；好友、群资料、置顶/免打扰、表情包/收藏等若需要跨设备，需要新增或扩展控制事件/Outbox 事件/游标字段。`user_control_events` 仅允许 room.added/removed、`room_id` 非空；`outbox_events.aggregate_type` 仅 room/message；Outbox worker 对未知事件类型直接失败（`outbox.rs:201-209,380-383`）。在 lead 冻结前，不应新增依赖这些路径的 UI/接口，也不能假设新增字段会自动同步。
2. **置顶/免打扰生命周期未决**：放 `room_members`（随 epoch 重入丢失）还是独立用户-房间状态表（需要新自然键/清理责任）；两者都影响房间列表排序索引和同步。需与 Wave 2 调研/冻结一起决定，避免现在拍脑袋加字段。
3. **联系人列表排序与 Identity 资料边界未决**：不能跨库 JOIN `users.display_name`；若按名称排序，可能要求本地排序键快照（重复/过期风险）或调整 API 排序契约。当前 `users` 的精确用户名索引与批量 PK 查询足够查找，但没有模糊搜索/显示名索引（符合本轮限制）。
4. **群资料/角色变更的可见性与 ACL 版本**：`acl_version` 目前由成员/禁言路径递增；角色、转让、全员禁言、群资料变更若影响在线路由/成员页面，需要明确的版本/事件规则。Router membership snapshot 返回 acl_version/membership_epoch；不能只改表不通知同步/实时消费者。
5. **删 FK 后的测试与夹具责任**：§4.4 六个 `expect_fail` 断言、`oracle_cleanup` 的 cascade、直接 DELETE 夹具都会受影响；服务 owner 必须与迁移一起更新测试，否则会出现“测试变红后删断言”或“测试通过但留孤儿”。当前 Phase 0 不能改代码/测试，只提出风险。
6. **硬删除/保留/清理政策缺口**：用户删除、群解散、消息/文件保留尚未实现/未冻结。无 FK 下这些路径不能依赖 CASCADE/RESTRICT；必须显式事务顺序或墓碑 + reset。当前 runtime 无 rooms/messages 硬删除，建议先保持这样。
7. **性能证据不达标风险**：当前所有 EXPLAIN 是小数据、只读、单次；P99 未测量；用户/好友/文件等规模数据未生成；Files 服务未实现。任何 Wave 若声称性能通过却只有小数据、20 样本的历史预算或 mock，应判定无效/blocked。最终性能环境需支持 PG 配置/资源记录与 auto_explain/SQLx span 方案。
8. **房间列表/同步目录索引风险**：现有索引没有覆盖“用户成员过滤 + room 排序”的访问路径；数据倾斜（重用户、冷用户）可能导致实际计划与 §3.6 差异很大。先以代表性 seed 测量，再决定是否：(a) 查询改写/两段式首页+深页；(b) 增加 membership 侧覆盖索引；(c) 在证明前不做任何物化。不要直接把 room.last_activity_at 复制到 room_members，除非有 EXPLAIN/P99 证据并定义事务更新/对账责任。
9. **候选索引清理风险**：`room_members_room_idx` 等高置信冗余候选也要按 §3.3 独立评估；删除索引会影响写入成本/计划，必须留 EXPLAIN 对比与 lead 批准，不要混入删 FK 迁移。
10. **跨服务校验窗口**：Identity 存在性检查在事务前 chunk 调用；未来用户删除/文件删除与写入存在竞态。本轮不引入用户硬删除，文件绑定/清理需 Wave 3 设计；跨服务写入不能加数据库事务或 FK，需要幂等/失败恢复边界（在事务内不调用外部网络）。
11. **种子 ID 冲突与不可回滚**：种子若伪造固定小整数 ID 会污染顺序语义并与在线 Sonyflake 生成 ID 冲突；必须使用一致 ID 布局/预留 instance 或明确隔离实例。种子写入自身不能在 Phase 0 执行；后续每个 attempt 的清理/恢复必须纳入证据。
12. **“三开源实现”证据覆盖**：本 brief 的 5 个项目在 schema/查询模式上证据充分；具体功能（好友申请状态机、群禁言、文件授权、表情包）仍需功能 brief 各自达到 3 个项目至少 3 条真实代码证据后才能冻结。本 brief 不能替代那些功能证据。

## 附：本次实际只读观察的命令口径

- `pg_constraint`/`pg_indexes` 查询、行数统计与 `EXPLAIN` 均通过运行中 PostgreSQL 的只读 SQL 会话执行；未写入任何数据/结构，未连接或修改 Redis/NATS。本文档不包含任何密码或连接串。工作树只读克隆的 HEAD 已在 §1.1 记录。
- §3.6 的 SQL 形状直接取自 `service.rs`、`sync.rs`、`store.rs`、`outbox.rs` 的当前查询（只用字面量/带类型 NULL 替换绑定参数）。没有执行任何 `EXPLAIN ANALYZE` 的 DML；没有生成种子，也没有输出任何声称的 P99 数值。
- 现有 S2–S5 历史证据（含旧 UUID 阶段与旧预算脚本）与本 brief 的小数据 EXPLAIN 均不能作为新 Wave 的门禁依据；新计划要求的代表性种子、1/5/10 档 ≥1000 样本与真实环境证据仍需在 Phase 1/Wave 实施阶段取得。
