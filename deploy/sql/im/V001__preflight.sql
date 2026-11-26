-- =============================================================================
-- V001 只读预检（聊天库）
-- 执行库：聊天业务库（含 dev_sphere_message_0..2 / archive / room 等）
-- 前置：MySQL 8.0+；只读账号或事务中执行后 ROLLBACK
-- 重试：可重复执行
-- 锁表：无 DDL，影响可忽略
-- 回退：无需回退
-- 阻断：任一条检查返回 cnt>0 或缺失分表时，禁止继续 V002+
-- =============================================================================

SELECT VERSION() AS mysql_version;

SELECT table_name
FROM information_schema.tables
WHERE table_schema = DATABASE()
  AND table_name IN (
    'dev_sphere_message_0','dev_sphere_message_1','dev_sphere_message_2',
    'dev_sphere_message_archive','dev_sphere_room','dev_sphere_user_room_relate',
    'dev_sphere_user_friend_relate','dev_sphere_room_friend','dev_sphere_room_group',
    'dev_sphere_notice_message'
  )
ORDER BY table_name;

-- 缺失物理分表
SELECT 'missing_shard' AS check_name, expected.tbl, IF(t.table_name IS NULL, 1, 0) AS bad
FROM (
  SELECT 'dev_sphere_message_0' AS tbl UNION ALL
  SELECT 'dev_sphere_message_1' UNION ALL
  SELECT 'dev_sphere_message_2'
) expected
LEFT JOIN information_schema.tables t
  ON t.table_schema = DATABASE() AND t.table_name = expected.tbl;

-- 同房间同发送者重复 temp_id（跨热表）
SELECT 'dup_temp_id' AS check_name, room_id, from_uid, temp_id, COUNT(*) AS cnt
FROM (
  SELECT room_id, from_uid, temp_id FROM dev_sphere_message_0 WHERE temp_id IS NOT NULL AND temp_id <> ''
  UNION ALL
  SELECT room_id, from_uid, temp_id FROM dev_sphere_message_1 WHERE temp_id IS NOT NULL AND temp_id <> ''
  UNION ALL
  SELECT room_id, from_uid, temp_id FROM dev_sphere_message_2 WHERE temp_id IS NOT NULL AND temp_id <> ''
  UNION ALL
  SELECT room_id, from_uid, temp_id FROM dev_sphere_message_archive WHERE temp_id IS NOT NULL AND temp_id <> ''
) x
GROUP BY room_id, from_uid, temp_id
HAVING COUNT(*) > 1;

-- 跨分表相同自增 id 出现（提示不能只靠 id 唯一定位）
SELECT 'cross_shard_pk_overlap' AS check_name, a.id, COUNT(*) AS cnt
FROM (
  SELECT id FROM dev_sphere_message_0
  UNION ALL SELECT id FROM dev_sphere_message_1
  UNION ALL SELECT id FROM dev_sphere_message_2
) a
GROUP BY a.id
HAVING COUNT(*) > 1
LIMIT 100;

-- 归档与热表 server_msg_id 冲突
SELECT 'archive_hot_server_msg_conflict' AS check_name, h.server_msg_id, COUNT(*) AS cnt
FROM (
  SELECT server_msg_id FROM dev_sphere_message_0 WHERE server_msg_id IS NOT NULL
  UNION ALL SELECT server_msg_id FROM dev_sphere_message_1 WHERE server_msg_id IS NOT NULL
  UNION ALL SELECT server_msg_id FROM dev_sphere_message_2 WHERE server_msg_id IS NOT NULL
) h
JOIN dev_sphere_message_archive a ON a.server_msg_id = h.server_msg_id
GROUP BY h.server_msg_id;

-- 数据量
SELECT 'row_counts' AS check_name,
  (SELECT COUNT(*) FROM dev_sphere_message_0) AS m0,
  (SELECT COUNT(*) FROM dev_sphere_message_1) AS m1,
  (SELECT COUNT(*) FROM dev_sphere_message_2) AS m2,
  (SELECT COUNT(*) FROM dev_sphere_message_archive) AS archive_cnt,
  (SELECT COUNT(*) FROM dev_sphere_room) AS rooms;
