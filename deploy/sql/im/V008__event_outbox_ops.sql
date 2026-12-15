-- =============================================================================
-- V008 发件箱运维索引与保留策略（聊天库，增量，不改历史消息表）
-- 前置：V004 im_event 已存在
-- 停写：不需要
-- 回退：DROP INDEX uk_session_revoked_dedupe; DROP COLUMN session_revoke_key; DROP INDEX idx_event_created；
--       应用开关 im.event-publisher-enabled=false
-- 保留：PUBLISHED 默认 14 天由应用清理；DEAD 保留人工诊断，不按长度截断 Stream
-- =============================================================================

ALTER TABLE im_event
  ADD INDEX idx_event_created (created_at);

-- SESSION_REVOKED 跨节点幂等：仅该类型生成去重键
ALTER TABLE im_event
  ADD COLUMN session_revoke_key VARCHAR(160)
    GENERATED ALWAYS AS (
      IF(event_type = 'SESSION_REVOKED' AND reference_id IS NOT NULL,
         CONCAT(scope_type, ':', scope_id, ':', reference_id),
         NULL)
    ) STORED,
  ADD UNIQUE KEY uk_session_revoked_dedupe (session_revoke_key);

-- 可选：便于扫描死信
-- 已有 idx_publish (publish_status, next_attempt_at)
