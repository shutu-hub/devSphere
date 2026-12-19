# G2 Collaboration 运行时 SQL 清单与 EXPLAIN 证据

日期：2026-12-16；范围：G2 新增/受影响的 Collaboration 运行时 SQL（联系人/黑名单、群资料/角色/禁言/转让/解散、好友门禁、sync v3 页段、成员列表/snapshot）。
证据：`logs/explain-raw.txt`（原始 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` 输出）、`logs/explain-summary.json` / `logs/explain-summary.md`、补充 `logs/explain-gap-raw.txt` / `logs/explain-gap-summary.json` / `logs/explain-gap-summary.md`（S31–S50）、`logs/explain-seed-counts.txt`（种子行数）、`scripts/explain_seed.sql`、`scripts/explain_queries.sql`、`scripts/explain_queries_gap.sql`。

## 1. 执行环境与种子

- 真实 PostgreSQL 17（项目自有 `syncwave-s1-20261215-postgres-1` 容器），在同一个项目 Collaboration 数据库内创建**临时 schema `g2_explain`**，按 0001→0004 迁移建表并 seed，全部 EXPLAIN 完成后 `DROP SCHEMA g2_explain CASCADE`；未改动项目 `public` 业务数据。
- 种子规模（`scripts/explain_seed.sql`，实际行数见 `logs/explain-seed-counts.txt`）：50,000 个用户 ID、20,000 rooms、300,000 active room_members（含 20,000 owner）、251,000 friendships（含用户 50000 的 1,000 好友）、100,000 contact_remarks、100,120 friend_requests（10,120 pending，含用户 45000 的 61 incoming + 60 outgoing）、100,100 user_blocks、1,000,000 messages（20,000 房间 × 50 条）；执行 `ANALYZE`。
- 查询以代码中等价 SQL + 代表参数执行（参数以同类型常量替换，保持索引表达式/部分索引谓词一致）；共 **51 条** EXPLAIN（S1–S30 + S8b + S31–S50），所有大表/主要查询无 `Seq Scan`、无无界排序并命中预期索引。S39/S40 在补充运行中为 `room_pairs` 增加 20,000 行代表性数据后命中 `room_pairs_pair_unique` / `room_pairs_pkey`。
- 限制：EXPLAIN 为单次真实执行计划采样（执行时间见 summary），不等同容量或 SLO；完整 P99/并发预算由后续 G2 性能脚本证据单独记录。

## 2. SQL 清单

图例：EXPLAIN 列指 `logs/explain-summary.md` 的 label；"同形"表示与已 EXPLAIN 语句同一索引/计划形状。

### 2.1 联系人/黑名单（`services/collaboration/src/contacts.rs`）

| ID | 入口/函数 | SQL 形态 | 访问路径/预期索引 | EXPLAIN |
| --- | --- | --- | --- | --- |
| C1 | 所有联系人写 `lock_contact_pair` | `SELECT pg_advisory_xact_lock(hashtextextended($1,0))` | 无表锁；用户对事务锁前缀 `contacts:` | 无表 |
| C2 | `friendship_exists`（申请/备注/接受/群门禁/单聊门禁） | `SELECT EXISTS (SELECT 1 FROM friendships WHERE user_low=$1 AND user_high=$2)` | `friendships_pkey` / `friendships_high_low` 点查 | S5 |
| C3 | `block_exists`（申请/备注/接受/block） | `SELECT EXISTS (... user_blocks WHERE (owner_id=$1 AND blocked_id=$2) OR (owner_id=$2 AND blocked_id=$1))` | `user_blocks_pkey` 双向点查 | S7 |
| C4 | `send_friend_request` / `respond_friend_request` | `SELECT ... FROM friend_requests WHERE status='pending' AND LEAST(requester_id,target_id)=$1 AND GREATEST(...)=$2 [FOR UPDATE]` | `friend_requests_pending_pair` 部分唯一索引 | S6 |
| C5 | accept（含反向自动接受） | `UPDATE friend_requests SET status='accepted', resolved_at=now() WHERE id=$1 AND status='pending' RETURNING ...` | `friend_requests_pkey` | S15 |
| C6 | 建立好友 | `INSERT INTO friendships (user_low,user_high) VALUES ($1,$2) ON CONFLICT DO NOTHING` | PK 插入 | S19 |
| C7 | 新申请 | `INSERT INTO friend_requests (...) VALUES (...) RETURNING ...` | PK 插入 | S28 |
| C8 | `respond_friend_request` 预读 | `SELECT requester_id,target_id FROM friend_requests WHERE id=$1` | PK 点查 | S42 |
| C9 | `respond_friend_request` 锁内复读 | `SELECT ... FROM friend_requests WHERE id=$1 FOR UPDATE` | PK 行锁 | S43 |
| C10 | reject/cancel 终态 | `UPDATE friend_requests SET status=$1, resolved_at=now() WHERE id=$2 AND status='pending' RETURNING ...` | PK | S44 |
| C11 | 备注删除/清空 | `DELETE FROM contact_remarks WHERE owner_id=$1 AND friend_id=$2` | `contact_remarks_pkey` | S45 |
| C12 | 备注 upsert | `INSERT INTO contact_remarks ... ON CONFLICT (owner_id,friend_id) DO UPDATE SET remark=..., updated_at=now()` | PK upsert | S17 |
| C13 | 解除好友 | `DELETE FROM friendships WHERE user_low=$1 AND user_high=$2` | PK | S18 |
| C14 | 解除好友/拉黑清双方备注 | `DELETE FROM contact_remarks WHERE (owner_id=$1 AND friend_id=$2) OR (owner_id=$2 AND friend_id=$1)` | PK 双向 | S46 |
| C15 | 拉黑确保行 | `INSERT INTO user_blocks (owner_id,blocked_id) VALUES ($1,$2) ON CONFLICT DO NOTHING` | PK upsert | S20 |
| C16 | 拉黑终结 pending | `UPDATE friend_requests SET status=CASE WHEN requester_id=$1 THEN 'cancelled' ELSE 'rejected' END, resolved_at=now() WHERE status='pending' AND LEAST(...)=$2 AND GREATEST(...)=$3` | `friend_requests_pending_pair` | S16 |
| C17 | 解除拉黑 | `DELETE FROM user_blocks WHERE owner_id=$1 AND blocked_id=$2` | PK | S27 |
| C18 | Identity 存在性（写前、事务外） | Identity 内部 `POST /internal/v1/users/batch`（HTTP，不是 SQL） | 真实外部调用；503 时不写 | 非 SQL |

### 2.2 群管理与好友门禁（`services/collaboration/src/service.rs`）

| ID | 入口/函数 | SQL 形态 | 访问路径/预期索引 | EXPLAIN |
| --- | --- | --- | --- | --- |
| G1 | `lock_room`（建房/群操作/发送/撤回/已读） | `SELECT type AS kind, name, last_seq, acl_version, status, announcement, profile_version, mute_all FROM rooms WHERE id=$1 FOR UPDATE` | `rooms_pkey` 行锁 | S31 |
| G2 | `ensure_active_member` 状态检查 | `SELECT status FROM rooms WHERE id=$1` | `rooms_pkey` | S32 |
| G3 | `active_member` | `SELECT membership_epoch, role, join_seq, last_read_seq, muted_until, (...) FROM room_members WHERE room_id=$1 AND user_id=$2 AND left_at IS NULL` | `room_members_active_pair` 部分唯一索引 | S11 |
| G4 | 成员上限计数 / 详情 member_count | `SELECT count(*) FROM room_members WHERE room_id=$1 AND left_at IS NULL` | `room_members_room_idx` 或 `room_members_active_pair` | S14 |
| G5 | 重入 epoch | `SELECT COALESCE(MAX(membership_epoch),0)+1 FROM room_members WHERE room_id=$1 AND user_id=$2` | `room_members_pkey` 前缀范围 | S33 |
| G6 | 邀请/建房成员插入 | `INSERT INTO room_members (room_id,user_id,membership_epoch,role,join_seq,last_read_seq) VALUES (...) RETURNING ...` | PK 插入；active pair 唯一索引检查 | S29 |
| G7 | 群 acl 递增 / 解散 / mute_all | `UPDATE rooms SET acl_version=acl_version+1 WHERE id=$1`；`UPDATE rooms SET status='disbanded', acl_version=... WHERE id=$1` | `rooms_pkey` | S34（acl+1）/ S25 |
| G8 | 控制事件 | `INSERT INTO user_sync_counters ... ON CONFLICT DO UPDATE ... RETURNING`；`INSERT INTO user_control_events (...) VALUES (...)` | `user_sync_counters_pkey` upsert；`user_control_events_pkey` 插入 | S30（计数器）、S35（控制事件） |
| G9 | Outbox 源事件 | `INSERT INTO outbox_events (...) VALUES (...)` | `outbox_events_pkey`；既有 S3/S4 SQL 未变 | S36（补充）、既有证据 |
| G10 | 移除/退出/解散关闭成员 | `UPDATE room_members SET left_at=now() WHERE room_id=$1 AND user_id=$2 AND membership_epoch=$3 AND left_at IS NULL` | `room_members_active_pair` | S23 |
| G11 | 任免角色 | `UPDATE room_members SET role=$1 WHERE ... RETURNING ...` | `room_members_active_pair` | S21 |
| G12 | 个人禁言/解禁 | `UPDATE room_members SET muted_until=$1 WHERE ... AND muted_until IS DISTINCT FROM $1 RETURNING ...` | `room_members_active_pair` | S22 |
| G13 | 禁言 no-op 读取成员视图 | `SELECT ... FROM room_members WHERE room_id=$1 AND user_id=$2 AND membership_epoch=$3 AND left_at IS NULL` | active pair / PK | S37 |
| G14 | 解散读取 active 成员（升序加锁） | `SELECT user_id, membership_epoch FROM room_members WHERE room_id=$1 AND left_at IS NULL ORDER BY user_id ASC FOR UPDATE` | `room_members_room_idx` + Sort（成员 ≤500） | S38 |
| G15 | 群资料更新 | `UPDATE rooms SET name=$1, announcement=$2, profile_version=profile_version+1 WHERE id=$3` | `rooms_pkey` | S24 |
| G16 | 全员禁言切换 | `UPDATE rooms SET mute_all=$1, acl_version=acl_version+1 WHERE id=$2` | `rooms_pkey` | S25 |
| G17 | 群主转让 | 先 `UPDATE room_members SET role='member' WHERE room_id=$1 AND user_id=$2 AND membership_epoch=$3 AND left_at IS NULL`，再 `UPDATE room_members SET role='owner', muted_until=NULL WHERE ...` | `room_members_active_pair`；顺序保证 active owner 唯一索引 | S26（两条） |
| G18 | 成员列表 | `SELECT user_id, role, membership_epoch, join_seq, muted_until, joined_at FROM room_members WHERE room_id=$1 AND left_at IS NULL AND ($2::bigint IS NULL OR user_id>$2::bigint) ORDER BY user_id ASC LIMIT $3` + `SELECT acl_version FROM rooms WHERE id=$1` | `room_members_room_idx`；`rooms_pkey` | S9 / S48 |
| G19 | 房间摘要/详情/目录（`ROOM_SUMMARY_SELECT`） | `rooms JOIN room_members ... LEFT JOIN LATERAL (messages ... ORDER BY room_seq DESC LIMIT 1)`；新增 `status/mute_all/profile_version/announcement/muted_until` 与 `r.status='active'` 过滤 | `room_members_active_user_idx`、`rooms_pkey`、`messages_room_seq_unique`；`rooms_activity_idx` 用于既有列表排序 | S8 / S8b |
| G20 | 群创建初始成员好友批量校验 | `SELECT count(*) FROM friendships f JOIN unnest($1::bigint[],$2::bigint[]) wanted(user_low,user_high) ON ...` | `friendships` PK/`friendships_high_low` 批量点查（≤499 对） | S13（50 对形状） |
| G21 | direct 建房 pair 查找 | `SELECT room_id FROM room_pairs WHERE user_low=$1 AND user_high=$2` | `room_pairs_pair_unique` / PK | S39 |
| G22 | 单聊新键好友门禁 | `SELECT user_low,user_high FROM room_pairs WHERE room_id=$1` + C2 friendship exists | `room_pairs_pkey` + friendships 索引 | S40 / S5 |
| G23 | send_message 房间更新/消息/事件/已读 | 既有 S3 SQL 未变（新增 `room.status/mute_all/kind` 读取经 G1） | 既有 S3/S5 证据 | 既有 |
| G24 | 群创建批量成员/控制事件 | 既有 S3 创建路径 SQL；新增批量好友校验与 1 条 room.created | 既有 | 既有 |

### 2.3 sync v3（`services/collaboration/src/sync.rs`）

| ID | 入口 | SQL 形态 | 访问路径/预期索引 | EXPLAIN |
| --- | --- | --- | --- | --- |
| Y1 | `/internal/v1/sync` contacts 段 | 两个方向 `UNION ALL`（各 `limit+1`，用户 ID keyset）外层 `ORDER BY user_id LIMIT limit+1`，`LEFT JOIN contact_remarks` 按 `(owner_id,friend_id)` | `friendships` PK（低侧）、`friendships_high_low`（高侧）、`contact_remarks_pkey` | S1 / S2 |
| Y2 | friend_requests 段 | incoming/outgoing 两个 partial index 分支各 `limit+1`，外层按 id keyset 取页；仅 `status='pending'` | `friend_requests_pending_incoming`、`friend_requests_pending_outgoing` | S3 |
| Y3 | blocks 段 | `SELECT blocked_id, created_at FROM user_blocks WHERE owner_id=$1 AND blocked_id>$2 ORDER BY blocked_id LIMIT $3` | `user_blocks_pkey` 范围扫描 | S4 |
| Y4 | 既有 control/rooms 段 | 未改 SQL；rooms 摘要新增字段与 active 过滤经 `ROOM_SUMMARY_SELECT` | 既有 + G19 | 既有 |
| Y5 | token codec | HMAC-SHA256 v3 签名/校验（无 SQL） | — | 非 SQL |

### 2.4 Router 成员快照（`membership_snapshot`）

| ID | SQL | 路径 | EXPLAIN |
| --- | --- | --- | --- |
| R1 | `SELECT acl_version,status FROM rooms WHERE id=$1 FOR SHARE` | `rooms_pkey` + share lock；非 active → 返回空 members | S41 |
| R2 | `SELECT user_id,role,membership_epoch,join_seq,muted_until FROM room_members WHERE room_id=$1 AND left_at IS NULL ORDER BY user_id ASC` | `room_members_room_idx` + Sort（≤500） | S12 |

## 3. 迁移/DDL 验证（非运行时 SQL）

- `migration_contract` 4 用例（真实 PG 17）：既有库升级+重复迁移（`_sqlx_migrations` 4 条，FK=0，UUID=0，新增 4 表、owner 部分唯一索引、runtime DML grant、联系人孤儿/不变量检查）、fresh 临时库（migrator 建库迁移 + runtime 真实连接/DDL 拒绝）、legacy v2 库升级（仅 active direct pair 回填 2 条 friendship、历史房间/消息/时间不变、admin 角色可用、owner 唯一索引拒绝第二个 owner、direct 群字段 CHECK 拒绝）、0004 preflight 失败事务回滚（无 rooms.status/无角色 CHECK 变更/无 owner 索引/行不变）。证据见根目录 `logs/` 与报告。
- 项目 dev 库实际升级成功：`_sqlx_migrations` = 4；`friendships` 回填 19 条 = 既有 19 个 active direct pair；FK=0、UUID=0；runtime 表级 DML grants 维持、无 TRUNCATE/DDL。

### 3.1 补充 EXPLAIN（S31–S50，同一种子 + 20,000 room_pairs 代表性数据）

| label | SQL 要点 | 结果 |
| --- | --- | --- |
| S31 | rooms PK FOR UPDATE（lock_room） | LockRows / `rooms_pkey` |
| S32 | `SELECT status FROM rooms WHERE id=$1` | Index Scan / `rooms_pkey` |
| S33 | MAX(membership_epoch) 点范围 | Result / `room_members_pkey` |
| S34 | `UPDATE rooms SET acl_version=acl_version+1 WHERE id=$1` | ModifyTable / `rooms_pkey` |
| S35 | 控制事件 INSERT | ModifyTable（PK 插入） |
| S36 | Outbox INSERT | ModifyTable（PK 插入） |
| S37 | 成员视图按 (room,user,epoch,left_at IS NULL) | Index Scan / `room_members_active_pair` |
| S38 | 解散 active 成员升序 FOR UPDATE | LockRows / `room_members_room_idx`（无大表 Seq Scan） |
| S39 | `room_pairs` 按规范 pair 查找 | Index Scan / `room_pairs_pair_unique` |
| S40 | `room_pairs` 按 room 查找 | Index Scan / `room_pairs_pkey` |
| S41 | 成员快照 rooms FOR SHARE | LockRows / `rooms_pkey` |
| S42 | 好友申请按 id 预读 | Index Scan / `friend_requests_pkey` |
| S43 | 好友申请按 id FOR UPDATE | LockRows / `friend_requests_pkey` |
| S44 | 好友申请终态 UPDATE | ModifyTable / `friend_requests_pkey` |
| S45 | 单条备注 DELETE | ModifyTable / `contact_remarks_pkey` |
| S46 | 双方备注 DELETE | ModifyTable / `contact_remarks_pkey`（BitmapOr 点查） |
| S47 | room exists 检查 | Result / `rooms_pkey` |
| S48 | rooms acl_version 点查 | Index Scan / `rooms_pkey` |
| S49 | rooms last_change_seq 点查 | Index Scan / `rooms_pkey` |
| S50 | 新好友申请 INSERT | ModifyTable（PK + pending pair 唯一索引检查） |

## 4. 剩余验证（未在本轮完成，不伪造）

1. 完整 G2 性能预算中的 1/5/10 并发档、每接口 ≥1000 有效样本 P50/P95/P99、吞吐、资源、锁等待/连接由后续 G2 性能脚本与 follow-up 报告单独记录（见 `followup-20261216/`）。
2. 2 MiB `/sync` 最坏页与 Realtime BFF 上限由 Realtime owner 的真实验证覆盖（本轮 Collaboration 侧仅校验 v3 页段形状/分页/旧 token reset）。
3. 500 成员群解散/共享成员同时解散等写放大/锁等待的真实耗时与容量数据未做单独预算测量；功能与事件数量已在真实集成测试中验证。
