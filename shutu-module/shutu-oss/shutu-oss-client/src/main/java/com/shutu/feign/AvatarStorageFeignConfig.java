package com.shutu.feign;

import feign.RequestInterceptor;
import feign.codec.Encoder;
import feign.form.spring.SpringFormEncoder;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.context.annotation.Bean;

/**
 * 头像内部 Feign 的 multipart 编码和 X-Internal-Token。不要加到组件扫描里。
 */
public class AvatarStorageFeignConfig {

    @Bean
    public Encoder avatarFeignFormEncoder() {
        return new SpringFormEncoder();
    }

    @Bean
    public RequestInterceptor avatarInternalTokenInterceptor(
            @Value("${im.attachment.internal-token:${IM_INTERNAL_TOKEN:}}") String internalToken) {
        return template -> {
            if (internalToken != null && !internalToken.isBlank()) {
                template.header("X-Internal-Token", internalToken);
            }
        };
    }
}
