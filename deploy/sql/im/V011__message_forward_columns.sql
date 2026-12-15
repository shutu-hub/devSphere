-- =============================================================================
-- V011 消息转发来源字段（聊天库，增量）
-- 前置：V002（room_seq/body_json）
-- 停写：不需要；新增可空列，旧写入链路不受影响
-- 回退：ALTER TABLE ... DROP COLUMN forwarded_from_*（先确认无查询依赖）
-- 观察：转发消息写入量、idx_forwarded_from 命中率
-- 注意：MySQL 8.0 不支持 ADD COLUMN IF NOT EXISTS，执行前请按下面查询确认列不存在
-- =============================================================================

-- 前置检查（应返回 0）：
-- SELECT COUNT(*) FROM information_schema.columns
--  WHERE table_schema=DATABASE() AND column_name='forwarded_from_message_id';

ALTER TABLE dev_sphere_message_0
  ADD COLUMN forwarded_from_message_id BIGINT NULL COMMENT '源消息ID（转发）',
  ADD COLUMN forwarded_from_room_id BIGINT NULL COMMENT '源房间ID（转发）',
  ADD KEY idx_forwarded_from (forwarded_from_room_id, forwarded_from_message_id);

ALTER TABLE dev_sphere_message_1
  ADD COLUMN forwarded_from_message_id BIGINT NULL COMMENT '源消息ID（转发）',
  ADD COLUMN forwarded_from_room_id BIGINT NULL COMMENT '源房间ID（转发）',
  ADD KEY idx_forwarded_from (forwarded_from_room_id, forwarded_from_message_id);

ALTER TABLE dev_sphere_message_2
  ADD COLUMN forwarded_from_message_id BIGINT NULL COMMENT '源消息ID（转发）',
  ADD COLUMN forwarded_from_room_id BIGINT NULL COMMENT '源房间ID（转发）',
  ADD KEY idx_forwarded_from (forwarded_from_room_id, forwarded_from_message_id);

ALTER TABLE dev_sphere_message_archive
  ADD COLUMN forwarded_from_message_id BIGINT NULL COMMENT '源消息ID（转发）',
  ADD COLUMN forwarded_from_room_id BIGINT NULL COMMENT '源房间ID（转发）',
  ADD KEY idx_forwarded_from (forwarded_from_room_id, forwarded_from_message_id);
