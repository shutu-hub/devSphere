-- =============================================================================
-- V007 回填后对账并加唯一/非空约束（聊天库）
-- 前置：回填工具 execute 成功且 blocking 报告为空
-- 阻断：下列校验任一失败则禁止执行后续 ALTER；不能只告警后加约束
-- 回退：约束可 DROP INDEX；数据已回填则不能回到无序号语义
-- =============================================================================

-- ---- 校验：禁止继续的条件（人工或迁移工具必须先跑这些 SELECT）----

-- 1) room_seq / server_msg_id 空值（热表 + 归档，任一 >0 则禁止继续）
SELECT 'null_room_seq_hot_archive' AS check_name, COUNT(*) AS bad
FROM (
  SELECT room_seq FROM dev_sphere_message_0 WHERE room_seq IS NULL
  UNION ALL SELECT room_seq FROM dev_sphere_message_1 WHERE room_seq IS NULL
  UNION ALL SELECT room_seq FROM dev_sphere_message_2 WHERE room_seq IS NULL
  UNION ALL SELECT room_seq FROM dev_sphere_message_archive WHERE room_seq IS NULL
) t;

SELECT 'null_server_msg_id_hot_archive' AS check_name, COUNT(*) AS bad
FROM (
  SELECT server_msg_id FROM dev_sphere_message_0 WHERE server_msg_id IS NULL
  UNION ALL SELECT server_msg_id FROM dev_sphere_message_1 WHERE server_msg_id IS NULL
  UNION ALL SELECT server_msg_id FROM dev_sphere_message_2 WHERE server_msg_id IS NULL
  UNION ALL SELECT server_msg_id FROM dev_sphere_message_archive WHERE server_msg_id IS NULL
) t;

-- 2) (room_id, room_seq) 重复（热表跨分片 + 归档各自）
SELECT 'dup_room_seq' AS check_name, room_id, room_seq, COUNT(*) cnt FROM (
  SELECT room_id, room_seq FROM dev_sphere_message_0 WHERE room_seq IS NOT NULL
  UNION ALL SELECT room_id, room_seq FROM dev_sphere_message_1 WHERE room_seq IS NOT NULL
  UNION ALL SELECT room_id, room_seq FROM dev_sphere_message_2 WHERE room_seq IS NOT NULL
) x GROUP BY room_id, room_seq HAVING COUNT(*) > 1;

SELECT 'dup_room_seq_archive' AS check_name, room_id, room_seq, COUNT(*) cnt
FROM dev_sphere_message_archive
WHERE room_seq IS NOT NULL
GROUP BY room_id, room_seq
HAVING COUNT(*) > 1;

-- 3) (room_id, from_uid, temp_id) 重复（含归档；回填会为缺失 temp_id 写入 legacy: 前缀）
SELECT 'dup_temp' AS check_name, room_id, from_uid, temp_id, COUNT(*) cnt FROM (
  SELECT room_id, from_uid, temp_id FROM dev_sphere_message_0
    WHERE temp_id IS NOT NULL AND temp_id <> ''
  UNION ALL SELECT room_id, from_uid, temp_id FROM dev_sphere_message_1
    WHERE temp_id IS NOT NULL AND temp_id <> ''
  UNION ALL SELECT room_id, from_uid, temp_id FROM dev_sphere_message_2
    WHERE temp_id IS NOT NULL AND temp_id <> ''
  UNION ALL SELECT room_id, from_uid, temp_id FROM dev_sphere_message_archive
    WHERE temp_id IS NOT NULL AND temp_id <> ''
) x GROUP BY room_id, from_uid, temp_id HAVING COUNT(*) > 1;

-- 4) 仍为空/空白 temp_id：必须阻断（否则 uk_room_from_temp 对 NULL 不生效）
SELECT 'blank_temp_id_hot_archive' AS check_name, COUNT(*) AS bad
FROM (
  SELECT temp_id FROM dev_sphere_message_0 WHERE temp_id IS NULL OR temp_id = ''
  UNION ALL SELECT temp_id FROM dev_sphere_message_1 WHERE temp_id IS NULL OR temp_id = ''
  UNION ALL SELECT temp_id FROM dev_sphere_message_2 WHERE temp_id IS NULL OR temp_id = ''
  UNION ALL SELECT temp_id FROM dev_sphere_message_archive WHERE temp_id IS NULL OR temp_id = ''
) t;
ALTER TABLE dev_sphere_message_0
  MODIFY COLUMN room_seq BIGINT NOT NULL,
  MODIFY COLUMN server_msg_id BIGINT NOT NULL,
  MODIFY COLUMN temp_id VARCHAR(64) NOT NULL;
-- 仅当以上 bad/cnt 全为 0 时执行：
-- 先 NOT NULL，再 UNIQUE。MySQL UNIQUE 允许多个 NULL，未加 NOT NULL 会留下未定义身份/序号。
-- 索引添加幂等：已存在则跳过（与 ImSchemaMigrator.addUniqueIndex 一致），可安全重跑。

-- helper: 仅当索引不存在时 ADD UNIQUE KEY
-- 用法：CALL 等价逻辑内联（避免依赖存储过程 / DELIMITER）



SET @idx := (SELECT COUNT(*) FROM information_schema.statistics
  WHERE table_schema = DATABASE() AND table_name = 'dev_sphere_message_0' AND index_name = 'uk_room_seq');
SET @sql := IF(@idx = 0,
  'ALTER TABLE dev_sphere_message_0 ADD UNIQUE KEY uk_room_seq (room_id, room_seq)',
  'SELECT 1');
PREPARE stmt FROM @sql; EXECUTE stmt; DEALLOCATE PREPARE stmt;

SET @idx := (SELECT COUNT(*) FROM information_schema.statistics
  WHERE table_schema = DATABASE() AND table_name = 'dev_sphere_message_0' AND index_name = 'uk_room_from_temp');
SET @sql := IF(@idx = 0,
  'ALTER TABLE dev_sphere_message_0 ADD UNIQUE KEY uk_room_from_temp (room_id, from_uid, temp_id)',
  'SELECT 1');
PREPARE stmt FROM @sql; EXECUTE stmt; DEALLOCATE PREPARE stmt;

ALTER TABLE dev_sphere_message_1
  MODIFY COLUMN room_seq BIGINT NOT NULL,
  MODIFY COLUMN server_msg_id BIGINT NOT NULL,
  MODIFY COLUMN temp_id VARCHAR(64) NOT NULL;

SET @idx := (SELECT COUNT(*) FROM information_schema.statistics
  WHERE table_schema = DATABASE() AND table_name = 'dev_sphere_message_1' AND index_name = 'uk_room_seq');
SET @sql := IF(@idx = 0,
  'ALTER TABLE dev_sphere_message_1 ADD UNIQUE KEY uk_room_seq (room_id, room_seq)',
  'SELECT 1');
PREPARE stmt FROM @sql; EXECUTE stmt; DEALLOCATE PREPARE stmt;

SET @idx := (SELECT COUNT(*) FROM information_schema.statistics
  WHERE table_schema = DATABASE() AND table_name = 'dev_sphere_message_1' AND index_name = 'uk_room_from_temp');
SET @sql := IF(@idx = 0,
  'ALTER TABLE dev_sphere_message_1 ADD UNIQUE KEY uk_room_from_temp (room_id, from_uid, temp_id)',
  'SELECT 1');
PREPARE stmt FROM @sql; EXECUTE stmt; DEALLOCATE PREPARE stmt;

ALTER TABLE dev_sphere_message_2
  MODIFY COLUMN room_seq BIGINT NOT NULL,
  MODIFY COLUMN server_msg_id BIGINT NOT NULL,
  MODIFY COLUMN temp_id VARCHAR(64) NOT NULL;

SET @idx := (SELECT COUNT(*) FROM information_schema.statistics
  WHERE table_schema = DATABASE() AND table_name = 'dev_sphere_message_2' AND index_name = 'uk_room_seq');
SET @sql := IF(@idx = 0,
  'ALTER TABLE dev_sphere_message_2 ADD UNIQUE KEY uk_room_seq (room_id, room_seq)',
  'SELECT 1');
PREPARE stmt FROM @sql; EXECUTE stmt; DEALLOCATE PREPARE stmt;

SET @idx := (SELECT COUNT(*) FROM information_schema.statistics
  WHERE table_schema = DATABASE() AND table_name = 'dev_sphere_message_2' AND index_name = 'uk_room_from_temp');
SET @sql := IF(@idx = 0,
  'ALTER TABLE dev_sphere_message_2 ADD UNIQUE KEY uk_room_from_temp (room_id, from_uid, temp_id)',
  'SELECT 1');
PREPARE stmt FROM @sql; EXECUTE stmt; DEALLOCATE PREPARE stmt;

-- 归档：规范 ID + 房间序号，不靠跨表自增 id；server_msg_id / room_seq / temp_id 均须非空后再加唯一
ALTER TABLE dev_sphere_message_archive
  MODIFY COLUMN room_seq BIGINT NOT NULL,
  MODIFY COLUMN server_msg_id BIGINT NOT NULL,
  MODIFY COLUMN temp_id VARCHAR(64) NOT NULL;

SET @idx := (SELECT COUNT(*) FROM information_schema.statistics
  WHERE table_schema = DATABASE() AND table_name = 'dev_sphere_message_archive' AND index_name = 'uk_room_message_id');
SET @sql := IF(@idx = 0,
  'ALTER TABLE dev_sphere_message_archive ADD UNIQUE KEY uk_room_message_id (room_id, server_msg_id)',
  'SELECT 1');
PREPARE stmt FROM @sql; EXECUTE stmt; DEALLOCATE PREPARE stmt;

SET @idx := (SELECT COUNT(*) FROM information_schema.statistics
  WHERE table_schema = DATABASE() AND table_name = 'dev_sphere_message_archive' AND index_name = 'uk_room_seq');
SET @sql := IF(@idx = 0,
  'ALTER TABLE dev_sphere_message_archive ADD UNIQUE KEY uk_room_seq (room_id, room_seq)',
  'SELECT 1');
PREPARE stmt FROM @sql; EXECUTE stmt; DEALLOCATE PREPARE stmt;

SET @idx := (SELECT COUNT(*) FROM information_schema.statistics
  WHERE table_schema = DATABASE() AND table_name = 'dev_sphere_message_archive' AND index_name = 'uk_room_from_temp');
SET @sql := IF(@idx = 0,
  'ALTER TABLE dev_sphere_message_archive ADD UNIQUE KEY uk_room_from_temp (room_id, from_uid, temp_id)',
  'SELECT 1');
PREPARE stmt FROM @sql; EXECUTE stmt; DEALLOCATE PREPARE stmt;

SET @idx := (SELECT COUNT(*) FROM information_schema.statistics
  WHERE table_schema = DATABASE() AND table_name = 'dev_sphere_user_room_relate' AND index_name = 'uk_user_room');
SET @sql := IF(@idx = 0,
  'ALTER TABLE dev_sphere_user_room_relate ADD UNIQUE KEY uk_user_room (user_id, room_id)',
  'SELECT 1');
PREPARE stmt FROM @sql; EXECUTE stmt; DEALLOCATE PREPARE stmt;

SET @idx := (SELECT COUNT(*) FROM information_schema.statistics
  WHERE table_schema = DATABASE() AND table_name = 'dev_sphere_room_group' AND index_name = 'uk_room');
SET @sql := IF(@idx = 0,
  'ALTER TABLE dev_sphere_room_group ADD UNIQUE KEY uk_room (room_id)',
  'SELECT 1');
PREPARE stmt FROM @sql; EXECUTE stmt; DEALLOCATE PREPARE stmt;

-- 注意：MySQL 允许多个 NULL temp_id；唯一约束对 NULL 不冲突。
-- 应用层发送必须提供 clientMessageId。
