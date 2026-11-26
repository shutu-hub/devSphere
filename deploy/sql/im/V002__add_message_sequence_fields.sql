-- =============================================================================
-- V002 消息/房间可空迁移字段（聊天库）
-- 前置：V001 预检通过；旧程序仍可读写（新列可空）
-- 执行顺序：对每张物理分表 + archive + room 增量 ADD
-- 重试：建议用 ImSchemaMigrator（按 information_schema 跳过已存在列）
-- 锁表：InnoDB ONLINE DDL（ADD 可空列）通常短暂 metadata lock；低峰执行
-- 回退：可 DROP COLUMN（回填前）；回填后不可简单回退
-- 注意：禁止 DROP/重建消息表；禁止只依赖分表自增 id 作为全局唯一
-- =============================================================================

-- 热表 0
ALTER TABLE dev_sphere_message_0
  ADD COLUMN room_seq BIGINT NULL COMMENT '房间内消息序号' AFTER server_msg_id,
  ADD COLUMN message_version INT NOT NULL DEFAULT 1 COMMENT '消息版本' AFTER room_seq,
  ADD COLUMN body_json JSON NULL COMMENT '结构化正文' AFTER content,
  ADD COLUMN search_text VARCHAR(1024) NULL COMMENT '搜索文本' AFTER body_json,
  ADD COLUMN recalled_at DATETIME(3) NULL COMMENT '撤回时间' AFTER status;

ALTER TABLE dev_sphere_message_1
  ADD COLUMN room_seq BIGINT NULL COMMENT '房间内消息序号' AFTER server_msg_id,
  ADD COLUMN message_version INT NOT NULL DEFAULT 1 COMMENT '消息版本' AFTER room_seq,
  ADD COLUMN body_json JSON NULL COMMENT '结构化正文' AFTER content,
  ADD COLUMN search_text VARCHAR(1024) NULL COMMENT '搜索文本' AFTER body_json,
  ADD COLUMN recalled_at DATETIME(3) NULL COMMENT '撤回时间' AFTER status;

ALTER TABLE dev_sphere_message_2
  ADD COLUMN room_seq BIGINT NULL COMMENT '房间内消息序号' AFTER server_msg_id,
  ADD COLUMN message_version INT NOT NULL DEFAULT 1 COMMENT '消息版本' AFTER room_seq,
  ADD COLUMN body_json JSON NULL COMMENT '结构化正文' AFTER content,
  ADD COLUMN search_text VARCHAR(1024) NULL COMMENT '搜索文本' AFTER body_json,
  ADD COLUMN recalled_at DATETIME(3) NULL COMMENT '撤回时间' AFTER status;

ALTER TABLE dev_sphere_message_archive
  ADD COLUMN room_seq BIGINT NULL COMMENT '房间内消息序号' AFTER server_msg_id,
  ADD COLUMN message_version INT NOT NULL DEFAULT 1 COMMENT '消息版本' AFTER room_seq,
  ADD COLUMN body_json JSON NULL COMMENT '结构化正文' AFTER content,
  ADD COLUMN search_text VARCHAR(1024) NULL COMMENT '搜索文本' AFTER body_json,
  ADD COLUMN recalled_at DATETIME(3) NULL COMMENT '撤回时间' AFTER status;

ALTER TABLE dev_sphere_room
  ADD COLUMN last_message_seq BIGINT NOT NULL DEFAULT 0 COMMENT '最后消息序号' AFTER last_msg_id,
  ADD COLUMN last_event_seq BIGINT NOT NULL DEFAULT 0 COMMENT '房间事件序号' AFTER last_message_seq,
  ADD COLUMN last_message_server_id BIGINT NULL COMMENT '最后规范消息ID' AFTER last_event_seq,
  ADD COLUMN room_status VARCHAR(32) NOT NULL DEFAULT 'ACTIVE' COMMENT '房间状态' AFTER last_message_server_id;

-- 非唯一索引（唯一约束在 V007）
ALTER TABLE dev_sphere_message_0 ADD INDEX idx_room_seq (room_id, room_seq);
ALTER TABLE dev_sphere_message_1 ADD INDEX idx_room_seq (room_id, room_seq);
ALTER TABLE dev_sphere_message_2 ADD INDEX idx_room_seq (room_id, room_seq);
ALTER TABLE dev_sphere_message_archive ADD INDEX idx_room_seq (room_id, room_seq);
