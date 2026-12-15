-- =============================================================================
-- V013 消息收藏（聊天库，增量）
-- 前置：V002（server_msg_id）；V003（成员可见边界）
-- 停写：不需要；新表
-- 回退：关闭 im.message.action.favorite.enabled；保留表与数据
-- 观察：每用户收藏数、列表查询耗时、EXPIRED 比例
-- 说明：不保存正文快照，源消息撤回/删除后列表标记 EXPIRED 且不返回正文
-- =============================================================================

CREATE TABLE IF NOT EXISTS im_message_favorite (
  id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  user_id BIGINT NOT NULL,
  room_id BIGINT NOT NULL,
  message_id BIGINT NOT NULL COMMENT 'server_msg_id',
  source_kind VARCHAR(32) NULL COMMENT '收藏时的消息类型，仅作展示',
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (id),
  UNIQUE KEY uk_user_message (user_id, message_id),
  KEY idx_user_created (user_id, created_at, id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
