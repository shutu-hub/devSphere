-- =============================================================================
-- V010 音视频通话业务表（聊天库，增量）
-- 前置：V004 im_event / im_user_state / im_command
-- 停写：不需要；本表为新增，不改变既有消息链路
-- 回退：关闭应用开关 im.call.enabled=false，保留表与数据供诊断；
--       勿 DROP 已产生的会话/参与者/通话记录消息
-- 观察：im_call_session 中 RINGING 滞留、ACTIVE 静默、im_call_active 残留行、
--       im_event 中 CALL_* 的 PENDING 堆积
-- 说明：本表不进入 ShardingSphere 分片规则，由 sharding-config.yml 的 ds0.* 兜底为单表
-- =============================================================================

CREATE TABLE IF NOT EXISTS im_call_session (
  call_id BIGINT UNSIGNED NOT NULL,
  scope_type VARCHAR(8) NOT NULL COMMENT 'P2P / GROUP',
  room_id BIGINT UNSIGNED NOT NULL COMMENT '通话记录与信令归属的会话',
  group_id BIGINT UNSIGNED NULL COMMENT '仅 GROUP 填群 ID',
  initiator_user_id BIGINT NOT NULL,
  callee_user_id BIGINT NULL COMMENT '仅 P2P 填被叫',
  call_type VARCHAR(8) NOT NULL COMMENT 'AUDIO / VIDEO',
  status VARCHAR(16) NOT NULL COMMENT 'RINGING / ACTIVE / ENDED',
  end_reason VARCHAR(16) NULL COMMENT 'COMPLETED/CANCELLED/REJECTED/MISSED/BUSY/FAILED/LOST',
  ended_by_user_id BIGINT NULL,
  started_at DATETIME(3) NOT NULL,
  answered_at DATETIME(3) NULL,
  ended_at DATETIME(3) NULL,
  duration_seconds INT NULL,
  participant_count INT NOT NULL DEFAULT 0,
  last_signal_at DATETIME(3) NOT NULL,
  state_version BIGINT NOT NULL DEFAULT 1,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
  PRIMARY KEY (call_id),
  KEY idx_pair_live (scope_type, callee_user_id, status),
  KEY idx_group_live (group_id, status),
  KEY idx_initiator (initiator_user_id, started_at),
  KEY idx_reap (status, last_signal_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS im_call_participant (
  call_id BIGINT UNSIGNED NOT NULL,
  user_id BIGINT NOT NULL,
  role VARCHAR(16) NOT NULL COMMENT 'CALLER / CALLEE / MEMBER',
  state VARCHAR(16) NOT NULL COMMENT 'INVITED / JOINED / LEFT / REJECTED / MISSED',
  device_id VARCHAR(64) NULL,
  joined_at DATETIME(3) NULL,
  left_at DATETIME(3) NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
  PRIMARY KEY (call_id, user_id),
  KEY idx_participant_user (user_id, call_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

-- 一人同时只允许一通活跃通话：主键冲突即 CALL_BUSY，天然阻止双向同时呼叫
CREATE TABLE IF NOT EXISTS im_call_active (
  user_id BIGINT NOT NULL,
  call_id BIGINT UNSIGNED NOT NULL,
  updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
  PRIMARY KEY (user_id),
  KEY idx_active_call (call_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
