-- =============================================================================
-- V014 消息翻译缓存（聊天库，增量）
-- 前置：V002（server_msg_id、body_json）
-- 停写：不需要；新表
-- 回退：关闭 im.message.action.translate.enabled；保留表（可定期清理）
-- 观察：缓存命中率、Provider 调用次数与耗时、超长拒绝比例
-- 说明：content_hash 为源文本 sha256，正文变化即自然失效
-- =============================================================================

CREATE TABLE IF NOT EXISTS im_message_translation (
  message_id BIGINT NOT NULL COMMENT 'server_msg_id',
  target_language VARCHAR(16) NOT NULL,
  provider VARCHAR(32) NOT NULL,
  provider_version VARCHAR(32) NOT NULL,
  content_hash CHAR(64) NOT NULL COMMENT '源文本 sha256',
  source_language VARCHAR(16) NULL,
  translated_text TEXT NOT NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (message_id, target_language, provider, provider_version, content_hash),
  KEY idx_translation_created (created_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
