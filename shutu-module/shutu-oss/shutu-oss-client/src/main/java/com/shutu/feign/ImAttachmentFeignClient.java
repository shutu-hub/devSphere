package com.shutu.feign;

import com.shutu.dto.ImAttachmentDTO;
import com.shutu.feign.fallback.ImAttachmentFeignClientFallbackFactory;
import org.springframework.cloud.openfeign.FeignClient;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.RequestParam;

import static com.shutu.commons.tools.constant.ServiceConstant.SHUTU_OSS_SERVER;

/**
 * IM 私有附件内部查询（聊天侧校验 READY + 所有者）。
 */
@FeignClient(
        name = SHUTU_OSS_SERVER,
        contextId = "ImAttachmentFeignClient",
        fallbackFactory = ImAttachmentFeignClientFallbackFactory.class,
        configuration = ImAttachmentFeignConfig.class
)
public interface ImAttachmentFeignClient {

    @GetMapping("/internal/im/v1/attachments/{attachmentId}")
    ImAttachmentDTO getMetadata(@PathVariable("attachmentId") String attachmentId,
                                @RequestParam(value = "ownerUserId", required = false) Long ownerUserId);
}
