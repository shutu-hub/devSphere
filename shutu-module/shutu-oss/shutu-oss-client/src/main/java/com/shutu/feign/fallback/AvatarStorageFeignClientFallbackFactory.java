package com.shutu.feign.fallback;

import com.shutu.dto.AvatarStoredDTO;
import com.shutu.feign.AvatarStorageFeignClient;
import lombok.extern.slf4j.Slf4j;
import org.springframework.cloud.openfeign.FallbackFactory;
import org.springframework.stereotype.Component;
import org.springframework.web.multipart.MultipartFile;

@Slf4j
@Component
public class AvatarStorageFeignClientFallbackFactory implements FallbackFactory<AvatarStorageFeignClient> {

    @Override
    public AvatarStorageFeignClient create(Throwable cause) {
        log.warn("AvatarStorageFeignClient fallback type={}", cause == null ? null : cause.getClass().getSimpleName());
        return new AvatarStorageFeignClient() {
            @Override
            public AvatarStoredDTO store(MultipartFile file, long userId, String extension, String contentType) {
                throw new IllegalStateException("avatar storage unavailable");
            }

            @Override
            public void delete(long userId, String objectKey) {
                throw new IllegalStateException("avatar storage unavailable");
            }
        };
    }
}
