package com.shutu.im.desktop;

import org.springframework.stereotype.Component;

import javax.imageio.ImageIO;
import javax.imageio.ImageReader;
import javax.imageio.stream.ImageInputStream;
import java.awt.image.BufferedImage;
import java.io.ByteArrayInputStream;
import java.nio.charset.StandardCharsets;
import java.util.Iterator;

/**
 * 用文件头识别 JPEG、PNG、WebP，先检查尺寸和动画标记，再只解码第一帧。
 * 动画、APNG 和多帧图片直接拒绝，避免无限制解码。
 */
@Component
public class AvatarImageValidator {

    private static final byte[] PNG_SIG = {
            (byte) 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A
    };

    private final DesktopAvatarProperties limits;

    public AvatarImageValidator(DesktopAvatarProperties limits) {
        this.limits = limits;
    }

    static {
        ImageIO.scanForPlugins();
        ImageIO.setUseCache(false);
    }

    public ValidatedAvatarImage validate(byte[] data) {
        if (data == null || data.length == 0) {
            throw DesktopSessionException.fileEmpty("file required");
        }
        if (data.length > limits.getMaxBytes()) {
            throw DesktopSessionException.fileTooLarge("file exceeds maxBytes");
        }
        String format = detect(data);
        if (format == null) {
            throw DesktopSessionException.unsupportedMedia("only jpeg, png and webp images are allowed");
        }
        Frame frame = switch (format) {
            case "jpeg" -> jpegFrame(data);
            case "png" -> pngFrame(data);
            case "webp" -> webpFrame(data);
            default -> null;
        };
        if (frame == null || frame.width <= 0 || frame.height <= 0) {
            throw DesktopSessionException.imageDecode("image decode failed");
        }
        if (frame.animated) {
            throw DesktopSessionException.animated("animated images are not allowed");
        }
        assertBounds(frame.width, frame.height);
        decodeOneFrame(data, frame.width, frame.height);
        return new ValidatedAvatarImage(data, extension(format), contentType(format), frame.width, frame.height);
    }

    private void assertBounds(int width, int height) {
        long pixels = (long) width * (long) height;
        if (width > limits.getMaxWidth() || height > limits.getMaxHeight() || pixels > limits.getMaxPixels()) {
            throw DesktopSessionException.imageDimensions("image dimensions exceed limit");
        }
    }

    private static void decodeOneFrame(byte[] data, int expectedWidth, int expectedHeight) {
        try (ImageInputStream input = ImageIO.createImageInputStream(new ByteArrayInputStream(data))) {
            if (input == null) {
                throw DesktopSessionException.imageDecode("image decode failed");
            }
            Iterator<ImageReader> readers = ImageIO.getImageReaders(input);
            if (!readers.hasNext()) {
                throw DesktopSessionException.imageDecode("image decode failed");
            }
            ImageReader reader = readers.next();
            try {
                reader.setInput(input, true, true);
                BufferedImage image = reader.read(0);
                if (image == null) {
                    throw DesktopSessionException.imageDecode("image decode failed");
                }
                if (image.getWidth() != expectedWidth || image.getHeight() != expectedHeight) {
                    throw DesktopSessionException.imageDecode("image decode failed");
                }
            } finally {
                reader.dispose();
            }
        } catch (DesktopSessionException ex) {
            throw ex;
        } catch (Exception ex) {
            throw DesktopSessionException.imageDecode("image decode failed");
        }
    }

    static String detect(byte[] data) {
        if (data.length >= 3 && (data[0] & 0xFF) == 0xFF && (data[1] & 0xFF) == 0xD8 && (data[2] & 0xFF) == 0xFF) {
            return "jpeg";
        }
        if (data.length >= PNG_SIG.length && startsWith(data, PNG_SIG)) {
            return "png";
        }
        if (data.length >= 12
                && data[0] == 'R' && data[1] == 'I' && data[2] == 'F' && data[3] == 'F'
                && data[8] == 'W' && data[9] == 'E' && data[10] == 'B' && data[11] == 'P') {
            return "webp";
        }
        return null;
    }

    private static Frame jpegFrame(byte[] data) {
        int i = 2;
        while (i + 1 < data.length) {
            if ((data[i] & 0xFF) != 0xFF) {
                return null;
            }
            while (i < data.length && (data[i] & 0xFF) == 0xFF) {
                i++;
            }
            if (i >= data.length) {
                return null;
            }
            int marker = data[i] & 0xFF;
            i++;
            if (marker == 0xD9 || marker == 0xDA) {
                return null;
            }
            if (marker == 0x01 || (marker >= 0xD0 && marker <= 0xD7)) {
                continue;
            }
            if (i + 1 >= data.length) {
                return null;
            }
            int segLen = ((data[i] & 0xFF) << 8) | (data[i + 1] & 0xFF);
            if (segLen < 2 || i + segLen > data.length) {
                return null;
            }
            if (isSof(marker)) {
                if (segLen < 7) {
                    return null;
                }
                int height = ((data[i + 3] & 0xFF) << 8) | (data[i + 4] & 0xFF);
                int width = ((data[i + 5] & 0xFF) << 8) | (data[i + 6] & 0xFF);
                return new Frame(width, height, false);
            }
            i += segLen;
        }
        return null;
    }

    private static boolean isSof(int marker) {
        return marker >= 0xC0 && marker <= 0xCF && marker != 0xC4 && marker != 0xC8 && marker != 0xCC;
    }

    private static Frame pngFrame(byte[] data) {
        if (data.length < 24 || !startsWith(data, PNG_SIG)) {
            return null;
        }
        if (readInt(data, 8) != 13 || !chunkType(data, 12, "IHDR")) {
            return null;
        }
        int width = readInt(data, 16);
        int height = readInt(data, 20);
        boolean animated = false;
        int pos = 8;
        int chunks = 0;
        while (pos + 8 <= data.length && chunks < 128) {
            int chunkLen = readInt(data, pos);
            if (chunkLen < 0) {
                return null;
            }
            if (chunkType(data, pos + 4, "acTL")) {
                animated = true;
            }
            if (chunkType(data, pos + 4, "IEND")) {
                break;
            }
            long next = (long) pos + 12L + chunkLen;
            if (next > data.length || next < pos) {
                break;
            }
            pos = (int) next;
            chunks++;
        }
        return new Frame(width, height, animated);
    }

    private static Frame webpFrame(byte[] data) {
        if (data.length < 12) {
            return null;
        }
        Integer width = null;
        Integer height = null;
        boolean animated = false;
        int pos = 12;
        int chunks = 0;
        while (pos + 8 <= data.length && chunks < 64) {
            String tag = new String(data, pos, 4, StandardCharsets.US_ASCII);
            int size = le32(data, pos + 4);
            if (size < 0) {
                return null;
            }
            int payload = pos + 8;
            if ("VP8X".equals(tag) && payload + 10 <= data.length) {
                int flags = data[payload] & 0xFF;
                if ((flags & 0x02) != 0) {
                    animated = true;
                }
                width = 1 + ((data[payload + 4] & 0xFF)
                        | ((data[payload + 5] & 0xFF) << 8)
                        | ((data[payload + 6] & 0xFF) << 16));
                height = 1 + ((data[payload + 7] & 0xFF)
                        | ((data[payload + 8] & 0xFF) << 8)
                        | ((data[payload + 9] & 0xFF) << 16));
            } else if ("VP8 ".equals(tag) && width == null && payload + 10 <= data.length) {
                if ((data[payload] & 0x01) != 0) {
                    return null;
                }
                if ((data[payload + 3] & 0xFF) != 0x9D
                        || (data[payload + 4] & 0xFF) != 0x01
                        || (data[payload + 5] & 0xFF) != 0x2A) {
                    return null;
                }
                width = ((data[payload + 6] & 0xFF) | ((data[payload + 7] & 0xFF) << 8)) & 0x3FFF;
                height = ((data[payload + 8] & 0xFF) | ((data[payload + 9] & 0xFF) << 8)) & 0x3FFF;
            } else if ("VP8L".equals(tag) && width == null && payload + 5 <= data.length) {
                if ((data[payload] & 0xFF) != 0x2F) {
                    return null;
                }
                int bits = (data[payload + 1] & 0xFF)
                        | ((data[payload + 2] & 0xFF) << 8)
                        | ((data[payload + 3] & 0xFF) << 16)
                        | ((data[payload + 4] & 0xFF) << 24);
                width = (bits & 0x3FFF) + 1;
                height = ((bits >>> 14) & 0x3FFF) + 1;
            } else if ("ANIM".equals(tag) || "ANMF".equals(tag)) {
                animated = true;
            }
            long next = (long) pos + 8L + size + (size & 1L);
            if (next > data.length || next < pos) {
                break;
            }
            pos = (int) next;
            chunks++;
        }
        if (width == null || height == null) {
            return null;
        }
        return new Frame(width, height, animated);
    }

    private static String extension(String format) {
        return switch (format) {
            case "jpeg" -> "jpg";
            case "png" -> "png";
            case "webp" -> "webp";
            default -> throw DesktopSessionException.unsupportedMedia("only jpeg, png and webp images are allowed");
        };
    }

    private static String contentType(String format) {
        return switch (format) {
            case "jpeg" -> "image/jpeg";
            case "png" -> "image/png";
            case "webp" -> "image/webp";
            default -> throw DesktopSessionException.unsupportedMedia("only jpeg, png and webp images are allowed");
        };
    }

    private static boolean startsWith(byte[] data, byte[] prefix) {
        if (data.length < prefix.length) {
            return false;
        }
        for (int i = 0; i < prefix.length; i++) {
            if (data[i] != prefix[i]) {
                return false;
            }
        }
        return true;
    }

    private static boolean chunkType(byte[] data, int offset, String type) {
        if (offset < 0 || offset + 4 > data.length) {
            return false;
        }
        return type.equals(new String(data, offset, 4, StandardCharsets.US_ASCII));
    }

    private static int readInt(byte[] data, int offset) {
        if (offset < 0 || offset + 4 > data.length) {
            return -1;
        }
        return ((data[offset] & 0xFF) << 24)
                | ((data[offset + 1] & 0xFF) << 16)
                | ((data[offset + 2] & 0xFF) << 8)
                | (data[offset + 3] & 0xFF);
    }

    private static int le32(byte[] data, int offset) {
        if (offset < 0 || offset + 4 > data.length) {
            return -1;
        }
        return (data[offset] & 0xFF)
                | ((data[offset + 1] & 0xFF) << 8)
                | ((data[offset + 2] & 0xFF) << 16)
                | ((data[offset + 3] & 0xFF) << 24);
    }

    private record Frame(int width, int height, boolean animated) {
    }
}
