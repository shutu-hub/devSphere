package com.shutu.feign.fallback;

import com.shutu.dto.ImAttachmentDTO;
import com.shutu.feign.ImAttachmentFeignClient;
import lombok.extern.slf4j.Slf4j;
import org.springframework.cloud.openfeign.FallbackFactory;
import org.springframework.stereotype.Component;

@Slf4j
@Component
public class ImAttachmentFeignClientFallbackFactory implements FallbackFactory<ImAttachmentFeignClient> {

    @Override
    public ImAttachmentFeignClient create(Throwable cause) {
        return (attachmentId, ownerUserId) -> {
            log.warn("ImAttachmentFeignClient fallback attachmentId={} cause={}",
                    attachmentId, cause == null ? null : cause.getMessage());
            return null;
        };
    }
}
