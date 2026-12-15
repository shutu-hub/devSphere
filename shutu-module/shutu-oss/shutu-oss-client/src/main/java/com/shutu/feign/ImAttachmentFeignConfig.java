package com.shutu.feign;

import feign.RequestInterceptor;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.context.annotation.Bean;

/**
 * 为内部附件 Feign 注入 X-Internal-Token。
 */
public class ImAttachmentFeignConfig {

    @Bean
    public RequestInterceptor imAttachmentInternalTokenInterceptor(
            @Value("${im.attachment.internal-token:}") String internalToken) {
        return template -> {
            if (internalToken != null && !internalToken.isBlank()) {
                template.header("X-Internal-Token", internalToken);
            }
        };
    }
}
