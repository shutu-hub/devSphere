package com.shutu.im.config;

import com.shutu.im.protocol.ImCursorCodec;
import com.shutu.im.protocol.ImProtocolCodec;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.context.annotation.Bean;
import org.springframework.context.annotation.Configuration;

@Configuration
public class ImProtocolConfiguration {

    @Bean
    public ImProtocolCodec imProtocolCodec() {
        return new ImProtocolCodec();
    }

    @Bean
    public ImCursorCodec imCursorCodec(
            @Value("${im.cursor.hmac-secret:devsphere-im-cursor-secret}") String secret) {
        return new ImCursorCodec(secret);
    }
}
