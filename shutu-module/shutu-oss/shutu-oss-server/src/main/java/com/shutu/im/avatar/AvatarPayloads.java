package com.shutu.im.avatar;

public final class AvatarPayloads {

    private AvatarPayloads() {
    }

    public static String requireImage(byte[] data, String extension, long maxBytes) {
        if (data == null || data.length == 0) {
            throw AvatarStorageException.invalid("file required");
        }
        if (data.length > maxBytes) {
            throw AvatarStorageException.tooLarge("file exceeds maxBytes");
        }
        String detected = detect(data);
        if (detected == null) {
            throw AvatarStorageException.unsupported("only jpeg, png and webp images are allowed");
        }
        if (extension != null && !extension.isBlank() && !detected.equals(extension)) {
            throw AvatarStorageException.unsupported("image extension does not match content");
        }
        return detected;
    }

    public static String contentType(String extension) {
        return switch (extension) {
            case "jpg" -> "image/jpeg";
            case "png" -> "image/png";
            case "webp" -> "image/webp";
            default -> throw AvatarStorageException.unsupported("only jpeg, png and webp images are allowed");
        };
    }

    static String detect(byte[] data) {
        if (data.length >= 3 && (data[0] & 0xFF) == 0xFF && (data[1] & 0xFF) == 0xD8 && (data[2] & 0xFF) == 0xFF) {
            return "jpg";
        }
        if (data.length >= 8
                && (data[0] & 0xFF) == 0x89
                && data[1] == 0x50
                && data[2] == 0x4E
                && data[3] == 0x47) {
            return "png";
        }
        if (data.length >= 12
                && data[0] == 'R' && data[1] == 'I' && data[2] == 'F' && data[3] == 'F'
                && data[8] == 'W' && data[9] == 'E' && data[10] == 'B' && data[11] == 'P') {
            return "webp";
        }
        return null;
    }
}
