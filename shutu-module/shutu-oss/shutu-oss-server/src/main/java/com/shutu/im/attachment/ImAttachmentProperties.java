package com.shutu.im.attachment;

import lombok.Data;
import org.springframework.boot.context.properties.ConfigurationProperties;
import org.springframework.stereotype.Component;

@Data
@Component
@ConfigurationProperties(prefix = "im.attachment")
public class ImAttachmentProperties {

    /** 私有附件本地根目录（服务端路径，不对外暴露） */
    private String localRoot = "./data/im-attachments";

    /** 单文件上限字节数，默认 50MiB */
    private long maxBytes = 50L * 1024 * 1024;

    /**
     * 内部接口共享密钥。未配置或为空时拒绝全部内部调用。
     */
    private String internalToken = "";
}
