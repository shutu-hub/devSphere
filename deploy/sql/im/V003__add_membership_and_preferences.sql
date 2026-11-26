-- =============================================================================
-- V003 成员/偏好/关系/通知兼容字段（聊天库）
-- 前置：V002；旧程序忽略新列仍可运行
-- 回退：回填前可 DROP 新列；加唯一约束前可重跑
-- =============================================================================

ALTER TABLE dev_sphere_user_room_relate
  ADD COLUMN membership_status VARCHAR(32) NOT NULL DEFAULT 'ACTIVE' COMMENT 'ACTIVE/LEFT/REMOVED' AFTER is_deleted,
  ADD COLUMN membership_version BIGINT NOT NULL DEFAULT 1 COMMENT '成员版本' AFTER membership_status,
  ADD COLUMN joined_message_seq BIGINT NOT NULL DEFAULT 0 COMMENT '加入后可见起点(seq)' AFTER membership_version,
  ADD COLUMN read_seq BIGINT NOT NULL DEFAULT 0 COMMENT '已读消息序号' AFTER joined_message_seq,
  ADD COLUMN min_visible_seq BIGINT NOT NULL DEFAULT 0 COMMENT '个人清空可见边界' AFTER read_seq,
  ADD COLUMN pinned TINYINT NOT NULL DEFAULT 0 COMMENT '置顶' AFTER min_visible_seq,
  ADD COLUMN muted TINYINT NOT NULL DEFAULT 0 COMMENT '免打扰' AFTER pinned,
  ADD COLUMN hidden TINYINT NOT NULL DEFAULT 0 COMMENT '隐藏' AFTER muted,
  ADD COLUMN prefs_version BIGINT NOT NULL DEFAULT 1 COMMENT '偏好版本' AFTER hidden;

ALTER TABLE dev_sphere_user_friend_relate
  ADD COLUMN relationship_status VARCHAR(32) NOT NULL DEFAULT 'ACTIVE' COMMENT 'ACTIVE/ENDED' AFTER remark,
  ADD COLUMN relation_biz_key VARCHAR(128) NULL COMMENT '业务幂等键' AFTER relationship_status;

ALTER TABLE dev_sphere_room_friend
  ADD COLUMN relationship_status VARCHAR(32) NOT NULL DEFAULT 'ACTIVE' COMMENT '与 status 并存兼容' AFTER status;

ALTER TABLE dev_sphere_room_group
  ADD COLUMN group_status VARCHAR(32) NOT NULL DEFAULT 'ACTIVE' COMMENT 'ACTIVE/DISBANDED' AFTER delete_status,
  ADD COLUMN profile_version BIGINT NOT NULL DEFAULT 1 COMMENT '资料版本' AFTER group_status;

ALTER TABLE dev_sphere_notice_message
  ADD COLUMN process_status VARCHAR(32) NULL COMMENT 'PENDING/ACCEPTED/REJECTED/CANCELLED' AFTER process_result,
  ADD COLUMN biz_idempotency_key VARCHAR(128) NULL COMMENT '申请幂等键' AFTER process_status;
