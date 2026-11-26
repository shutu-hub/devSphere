-- =============================================================================
-- V004 事件/命令/用户状态/附件引用（聊天库）
-- 前置：V003
-- ShardingSphere：新表为单表，需在 sharding-config.yml 的 SINGLE 规则覆盖范围内
--   当前配置含 `ds0.*`，新建表默认按单表路由；上线前用 IT 验证
-- 回退：可 DROP 空表；有数据后需备份
-- =============================================================================

CREATE TABLE IF NOT EXISTS im_command (
  id BIGINT NOT NULL AUTO_INCREMENT,
  actor_user_id BIGINT NOT NULL,
  client_mutation_id VARCHAR(64) NOT NULL,
  action VARCHAR(64) NOT NULL,
  payload_hash CHAR(64) NOT NULL,
  result_json JSON NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (id),
  UNIQUE KEY uk_actor_mutation (actor_user_id, client_mutation_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='IM写操作幂等';

CREATE TABLE IF NOT EXISTS im_event (
  event_id BIGINT NOT NULL,
  scope_type VARCHAR(16) NOT NULL COMMENT 'ROOM/USER',
  scope_id BIGINT NOT NULL,
  event_seq BIGINT NOT NULL,
  event_type VARCHAR(64) NOT NULL,
  reference_id VARCHAR(64) NULL,
  reference_version INT NULL,
  audience_json JSON NULL,
  payload_json JSON NULL,
  publish_status VARCHAR(32) NOT NULL DEFAULT 'PENDING',
  publish_attempts INT NOT NULL DEFAULT 0,
  next_attempt_at DATETIME(3) NULL,
  lease_owner VARCHAR(128) NULL,
  lease_until DATETIME(3) NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (event_id),
  UNIQUE KEY uk_scope_seq (scope_type, scope_id, event_seq),
  KEY idx_publish (publish_status, next_attempt_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='IM事件与发件箱';

CREATE TABLE IF NOT EXISTS im_user_state (
  user_id BIGINT NOT NULL,
  last_event_seq BIGINT NOT NULL DEFAULT 0,
  updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
  PRIMARY KEY (user_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='用户事件水位';

CREATE TABLE IF NOT EXISTS im_message_attachment (
  id BIGINT NOT NULL AUTO_INCREMENT,
  room_id BIGINT NOT NULL,
  message_id BIGINT NOT NULL,
  attachment_id VARCHAR(64) NOT NULL,
  owner_user_id BIGINT NOT NULL,
  name VARCHAR(256) NOT NULL,
  mime_type VARCHAR(128) NULL,
  size_bytes BIGINT NOT NULL DEFAULT 0,
  sha256 CHAR(64) NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (id),
  UNIQUE KEY uk_room_msg_att (room_id, message_id, attachment_id),
  KEY idx_room_msg (room_id, message_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='消息附件引用';
