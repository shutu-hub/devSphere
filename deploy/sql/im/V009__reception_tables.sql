-- =============================================================================
-- V009 公开接待业务表（聊天库，增量）
-- 前置：V004 im_event / im_command；V003 membership
-- 停写：不需要
-- 回退：关闭应用开关 im.reception.enabled=false；保留表与数据供诊断；
--       勿 DROP 已产生的会话/审计/room/message/im_event
-- 观察：im_reception_session 队列长度、WAITING 滞留、agent.active_assignments、im_event PENDING
-- =============================================================================

CREATE TABLE IF NOT EXISTS im_reception_point (
  id BIGINT UNSIGNED NOT NULL,
  name VARCHAR(64) NOT NULL,
  avatar VARCHAR(512) NULL,
  description VARCHAR(512) NULL,
  status VARCHAR(16) NOT NULL DEFAULT 'OPEN',
  timezone VARCHAR(64) NOT NULL DEFAULT 'UTC',
  queue_limit INT NOT NULL DEFAULT 100,
  agent_concurrency_limit INT NOT NULL DEFAULT 5,
  welcome_message VARCHAR(1024) NULL,
  allowed_message_kinds VARCHAR(128) NOT NULL DEFAULT 'TEXT,IMAGE,FILE,CODE',
  allow_attachments TINYINT(1) NOT NULL DEFAULT 1,
  config_version BIGINT NOT NULL DEFAULT 1,
  created_by BIGINT NOT NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
  PRIMARY KEY (id),
  KEY idx_point_status_updated (status, updated_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS im_reception_agent (
  id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  reception_point_id BIGINT UNSIGNED NOT NULL,
  user_id BIGINT NOT NULL,
  role VARCHAR(16) NOT NULL DEFAULT 'AGENT',
  status VARCHAR(16) NOT NULL DEFAULT 'OFFLINE',
  capacity INT NOT NULL DEFAULT 5,
  active_assignments INT NOT NULL DEFAULT 0,
  authorization_status VARCHAR(16) NOT NULL DEFAULT 'ACTIVE',
  state_version BIGINT NOT NULL DEFAULT 1,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
  PRIMARY KEY (id),
  UNIQUE KEY uk_point_user (reception_point_id, user_id),
  KEY idx_agent_user (user_id, authorization_status),
  KEY idx_agent_point_status (reception_point_id, status, authorization_status)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS im_reception_session (
  session_id BIGINT UNSIGNED NOT NULL,
  reception_point_id BIGINT UNSIGNED NOT NULL,
  visitor_user_id BIGINT NOT NULL,
  room_id BIGINT UNSIGNED NOT NULL,
  status VARCHAR(16) NOT NULL,
  priority INT NOT NULL DEFAULT 0,
  assigned_agent_id BIGINT NULL,
  state_version BIGINT NOT NULL DEFAULT 1,
  subject VARCHAR(256) NULL,
  metadata_json JSON NULL,
  queue_entered_at DATETIME(3) NULL,
  assigned_at DATETIME(3) NULL,
  last_activity_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  closed_at DATETIME(3) NULL,
  expire_at DATETIME(3) NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
  PRIMARY KEY (session_id),
  UNIQUE KEY uk_room (room_id),
  KEY idx_visitor_created (visitor_user_id, created_at),
  KEY idx_queue (reception_point_id, status, priority, created_at, session_id),
  KEY idx_agent_live (assigned_agent_id, status),
  KEY idx_point_closed (reception_point_id, closed_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

-- 同一访客在同一接待点仅允许一个非 CLOSED/EXPIRED 活跃会话
CREATE TABLE IF NOT EXISTS im_reception_session_active (
  reception_point_id BIGINT UNSIGNED NOT NULL,
  visitor_user_id BIGINT NOT NULL,
  session_id BIGINT UNSIGNED NOT NULL,
  PRIMARY KEY (reception_point_id, visitor_user_id),
  UNIQUE KEY uk_active_session (session_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS im_reception_audit (
  id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  session_id BIGINT UNSIGNED NULL,
  reception_point_id BIGINT UNSIGNED NOT NULL,
  actor_user_id BIGINT NOT NULL,
  action VARCHAR(64) NOT NULL,
  from_status VARCHAR(16) NULL,
  to_status VARCHAR(16) NULL,
  reason VARCHAR(512) NULL,
  request_id VARCHAR(64) NULL,
  client_mutation_id VARCHAR(64) NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (id),
  KEY idx_audit_session (session_id, id),
  KEY idx_audit_point (reception_point_id, created_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
