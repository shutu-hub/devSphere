package com.shutu.im.avatar;

import lombok.Data;
import org.springframework.boot.context.properties.ConfigurationProperties;
import org.springframework.stereotype.Component;

@Data
@Component
@ConfigurationProperties(prefix = "im.avatar")
public class AvatarStorageProperties {

    /** 包含 bucket 的客户端访问前缀，例如 https://cdn.example.com/devsphere。 */
    private String publicBaseUrl = "";

    private long maxBytes = 5L * 1024 * 1024;

    private boolean applyPublicPrefixPolicy = true;
}
