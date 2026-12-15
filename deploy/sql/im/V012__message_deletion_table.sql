-- =============================================================================
-- V012 个人消息删除标记（聊天库，增量）
-- 前置：V002/V003（server_msg_id、min_visible_seq）
-- 停写：不需要；新表，旧链路无引用
-- 回退：关闭 im.message.action.delete.enabled；表可保留（不参与外键）
-- 观察：每用户删除量、历史/搜索查询耗时（删除集合内存过滤的成本）
-- 说明：个人删除只影响本人可见性，不修改消息行与 room.last_message_seq
-- =============================================================================

CREATE TABLE IF NOT EXISTS im_message_deletion (
  user_id BIGINT NOT NULL,
  message_id BIGINT NOT NULL COMMENT 'server_msg_id',
  room_id BIGINT NOT NULL,
  deleted_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (user_id, message_id),
  KEY idx_deletion_room (room_id, user_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
