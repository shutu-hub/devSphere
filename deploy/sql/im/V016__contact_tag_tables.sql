-- =============================================================================
-- V016 联系人标签（聊天库，增量）
-- 前置：V003（关系状态）
-- 停写：不需要；新表
-- 回退：关闭 im.contact.tag.enabled；保留表与数据
-- 观察：每用户标签数、标签关联行数、好友列表按标签查询耗时
-- 说明：SPECIAL_CARE 作为系统标签实现"特别关心"分类，与普通标签共用一套关联表
-- =============================================================================

CREATE TABLE IF NOT EXISTS im_contact_tag (
  id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  user_id BIGINT NOT NULL COMMENT '标签归属者',
  name VARCHAR(32) NOT NULL,
  color VARCHAR(16) NULL,
  sys_key VARCHAR(32) NULL COMMENT '系统标签键，如 SPECIAL_CARE，不可删除',
  sort_order INT NOT NULL DEFAULT 0,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
  PRIMARY KEY (id),
  UNIQUE KEY uk_user_name (user_id, name),
  UNIQUE KEY uk_user_sys (user_id, sys_key),
  KEY idx_user_sort (user_id, sort_order, id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS im_contact_tag_rel (
  user_id BIGINT NOT NULL COMMENT '归属者，冗余便于按人查询',
  tag_id BIGINT UNSIGNED NOT NULL,
  contact_user_id BIGINT NOT NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (user_id, tag_id, contact_user_id),
  KEY idx_contact (user_id, contact_user_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
