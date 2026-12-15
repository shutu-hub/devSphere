package com.shutu.im.desktop;

import lombok.Data;
import org.springframework.boot.context.properties.ConfigurationProperties;
import org.springframework.stereotype.Component;

@Data
@Component
@ConfigurationProperties(prefix = "im.avatar")
public class DesktopAvatarProperties {

    /** 默认 5 MiB。 */
    private long maxBytes = 5L * 1024 * 1024;

    private int maxWidth = 4096;

    private int maxHeight = 4096;

    /** 默认 4096 * 4096。 */
    private long maxPixels = 16_777_216L;
}
