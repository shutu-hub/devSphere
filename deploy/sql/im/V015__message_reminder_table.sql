-- =============================================================================
-- V015 消息提醒（聊天库，增量）
-- 前置：V002（server_msg_id）；V004（im_event 供 MESSAGE_REMINDER_DUE）
-- 停写：不需要；新表
-- 回退：关闭 im.message.action.reminder.enabled；保留表与数据
-- 观察：PENDING 滞留数、扫描耗时、到期未触发比例
-- 说明：调度用条件更新抢占，多节点不会重复推送
-- =============================================================================

CREATE TABLE IF NOT EXISTS im_message_reminder (
  reminder_id BIGINT UNSIGNED NOT NULL,
  user_id BIGINT NOT NULL,
  room_id BIGINT NOT NULL,
  message_id BIGINT NOT NULL COMMENT 'server_msg_id',
  remind_at DATETIME(3) NOT NULL,
  status VARCHAR(16) NOT NULL DEFAULT 'PENDING' COMMENT 'PENDING/FIRED/CANCELLED',
  fired_at DATETIME(3) NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
  PRIMARY KEY (reminder_id),
  UNIQUE KEY uk_user_message_at (user_id, message_id, remind_at),
  KEY idx_due (status, remind_at),
  KEY idx_user_status (user_id, status, remind_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
