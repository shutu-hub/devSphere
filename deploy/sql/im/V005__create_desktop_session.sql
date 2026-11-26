-- =============================================================================
-- V005 桌面会话表（认证库 / 与 sys_user_token 同库）
-- 执行库：认证服务数据源（含 sys_user_token），不是聊天分片库（若库分离请在认证库执行）
-- 前置：确认目标库；保留 sys_user_token 语义
-- 回退：可 DROP 空表
-- =============================================================================
-- 活跃会话唯一性：
-- MySQL UNIQUE 允许多个 NULL，故不能用 UNIQUE(user_id, device_id, revoked_at)。
-- 使用生成列：仅活跃行 active_flag='Y'；撤销后为 NULL，可保留多条历史。
-- =============================================================================

CREATE TABLE IF NOT EXISTS im_desktop_session (
  session_id VARCHAR(64) NOT NULL,
  user_id BIGINT NOT NULL,
  device_id VARCHAR(128) NOT NULL,
  device_name VARCHAR(128) NULL,
  access_token_hash CHAR(64) NOT NULL,
  refresh_token_hash CHAR(64) NOT NULL,
  access_expires_at DATETIME(3) NOT NULL,
  refresh_expires_at DATETIME(3) NOT NULL,
  revoked_at DATETIME(3) NULL,
  active_flag CHAR(1) GENERATED ALWAYS AS (CASE WHEN revoked_at IS NULL THEN 'Y' ELSE NULL END) STORED,
  version BIGINT NOT NULL DEFAULT 1,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  last_seen_at DATETIME(3) NULL,
  PRIMARY KEY (session_id),
  UNIQUE KEY uk_user_device_active (user_id, device_id, active_flag),
  KEY idx_refresh_hash (refresh_token_hash),
  KEY idx_user (user_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='桌面端设备会话';

-- 活跃：同一 (user_id, device_id) 仅一条 active_flag='Y'。
-- 已撤销：active_flag NULL，UNIQUE 允许多条历史。刷新须 CAS 更新 version。
