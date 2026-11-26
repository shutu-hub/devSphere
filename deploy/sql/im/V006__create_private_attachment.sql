-- =============================================================================
-- V006 私有附件表（OSS 库 / 与 sys_oss 同库）
-- 执行库：OSS 服务数据源；勿写入公开 URL 作为权限凭证
-- 前置：确认目标库
-- 回退：可 DROP 空表
-- =============================================================================

CREATE TABLE IF NOT EXISTS im_private_attachment (
  attachment_id VARCHAR(64) NOT NULL,
  owner_user_id BIGINT NOT NULL,
  object_key VARCHAR(512) NOT NULL,
  original_name VARCHAR(256) NOT NULL,
  mime_type VARCHAR(128) NULL,
  size_bytes BIGINT NOT NULL DEFAULT 0,
  sha256 CHAR(64) NULL,
  storage_backend VARCHAR(32) NOT NULL DEFAULT 'LOCAL',
  status VARCHAR(32) NOT NULL COMMENT 'UPLOADING/READY/FAILED/DELETED',
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  completed_at DATETIME(3) NULL,
  PRIMARY KEY (attachment_id),
  KEY idx_owner_status (owner_user_id, status),
  KEY idx_object_key (object_key)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='IM私有附件元数据';
