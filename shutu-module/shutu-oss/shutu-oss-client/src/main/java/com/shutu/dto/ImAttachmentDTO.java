package com.shutu.dto;

import lombok.Data;

/**
 * IM 私有附件内部元数据契约。不暴露磁盘绝对路径和长期公开 URL。
 * 阶段一：仅冻结模型，业务接口待阶段二实现。
 */
@Data
public class ImAttachmentDTO {

    /** 对外字符串 ID */
    private String attachmentId;

    private String ownerUserId;

    private String objectKey;

    private String originalName;

    private String mimeType;

    private Long sizeBytes;

    private String sha256;

    private String storageBackend;

    /**
     * UPLOADING / READY / FAILED / DELETED
     */
    private String status;

    private String createdAt;

    private String completedAt;
}
