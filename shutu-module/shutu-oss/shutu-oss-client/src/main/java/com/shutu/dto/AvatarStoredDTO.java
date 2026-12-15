package com.shutu.dto;

import lombok.Data;

@Data
public class AvatarStoredDTO {

    private String objectKey;
    private String publicUrl;
    private String contentType;
    private Long sizeBytes;
}
