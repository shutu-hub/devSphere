package com.shutu.feign;

import com.shutu.dto.AvatarStoredDTO;
import com.shutu.feign.fallback.AvatarStorageFeignClientFallbackFactory;
import org.springframework.cloud.openfeign.FeignClient;
import org.springframework.http.MediaType;
import org.springframework.web.bind.annotation.DeleteMapping;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RequestPart;
import org.springframework.web.multipart.MultipartFile;

import static com.shutu.commons.tools.constant.ServiceConstant.SHUTU_OSS_SERVER;

@FeignClient(
        name = SHUTU_OSS_SERVER,
        contextId = "AvatarStorageFeignClient",
        fallbackFactory = AvatarStorageFeignClientFallbackFactory.class,
        configuration = AvatarStorageFeignConfig.class
)
public interface AvatarStorageFeignClient {

    @PostMapping(value = "oss/internal/im/v1/avatars", consumes = MediaType.MULTIPART_FORM_DATA_VALUE)
    AvatarStoredDTO store(@RequestPart("file") MultipartFile file,
                          @RequestParam("userId") long userId,
                          @RequestParam("extension") String extension,
                          @RequestParam("contentType") String contentType);

    @DeleteMapping("oss/internal/im/v1/avatars")
    void delete(@RequestParam("userId") long userId, @RequestParam("objectKey") String objectKey);
}
