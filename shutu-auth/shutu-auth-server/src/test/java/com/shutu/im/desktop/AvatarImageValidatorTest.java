package com.shutu.im.desktop;

import org.junit.jupiter.api.Test;

import javax.imageio.ImageIO;
import java.awt.image.BufferedImage;
import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

class AvatarImageValidatorTest {

    private final AvatarImageValidator validator = new AvatarImageValidator(new DesktopAvatarProperties());

    @Test
    void acceptsJpegPngAndWebp() throws Exception {
        ValidatedAvatarImage jpeg = validator.validate(raster("jpg", 2, 3));
        assertEquals("jpg", jpeg.extension());
        assertEquals("image/jpeg", jpeg.contentType());
        assertEquals(2, jpeg.width());
        assertEquals(3, jpeg.height());

        ValidatedAvatarImage png = validator.validate(raster("png", 4, 5));
        assertEquals("png", png.extension());
        assertEquals("image/png", png.contentType());

        ValidatedAvatarImage webp = validator.validate(raster("webp", 1, 1));
        assertEquals("webp", webp.extension());
        assertEquals("image/webp", webp.contentType());
        assertEquals(1, webp.width());
    }

    @Test
    void rejectsEmptyFakeCorruptOversizedAndAnimatedImages() {
        assertEquals("FILE_EMPTY", assertThrows(DesktopSessionException.class,
                () -> validator.validate(new byte[0])).getCode());
        assertEquals("UNSUPPORTED_MEDIA_TYPE", assertThrows(DesktopSessionException.class,
                () -> validator.validate("<svg xmlns=\"http://www.w3.org/2000/svg\"/>".getBytes(StandardCharsets.UTF_8))).getCode());
        assertEquals("UNSUPPORTED_MEDIA_TYPE", assertThrows(DesktopSessionException.class,
                () -> validator.validate("GIF89a".getBytes(StandardCharsets.UTF_8))).getCode());
        assertEquals("IMAGE_DECODE_FAILED", assertThrows(DesktopSessionException.class,
                () -> validator.validate(new byte[] {(byte) 0xFF, (byte) 0xD8, (byte) 0xFF, (byte) 0xD9})).getCode());

        DesktopAvatarProperties tiny = new DesktopAvatarProperties();
        tiny.setMaxBytes(8);
        AvatarImageValidator limited = new AvatarImageValidator(tiny);
        byte[] tooBig = new byte[9];
        tooBig[0] = (byte) 0xFF;
        tooBig[1] = (byte) 0xD8;
        tooBig[2] = (byte) 0xFF;
        assertEquals("FILE_TOO_LARGE", assertThrows(DesktopSessionException.class, () -> limited.validate(tooBig)).getCode());

        assertEquals("IMAGE_DIMENSIONS_EXCEEDED", assertThrows(DesktopSessionException.class,
                () -> validator.validate(pngHeader(100_000, 100_000))).getCode());
        assertEquals("ANIMATED_IMAGE_REJECTED", assertThrows(DesktopSessionException.class,
                () -> validator.validate(animatedWebp())).getCode());
        assertEquals("ANIMATED_IMAGE_REJECTED", assertThrows(DesktopSessionException.class,
                () -> validator.validate(apng())).getCode());
    }

    private static byte[] raster(String format, int width, int height) throws Exception {
        ImageIO.scanForPlugins();
        BufferedImage image = new BufferedImage(width, height, BufferedImage.TYPE_INT_RGB);
        image.setRGB(0, 0, 0x336699);
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        if (!ImageIO.write(image, format, out)) {
            throw new IllegalStateException("no image writer for " + format);
        }
        return out.toByteArray();
    }

    private static byte[] pngHeader(int width, int height) {
        byte[] data = new byte[33];
        byte[] sig = {(byte) 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A};
        System.arraycopy(sig, 0, data, 0, sig.length);
        data[11] = 13;
        data[12] = 'I';
        data[13] = 'H';
        data[14] = 'D';
        data[15] = 'R';
        writeInt(data, 16, width);
        writeInt(data, 20, height);
        data[24] = 8;
        data[25] = 2;
        return data;
    }

    private static byte[] apng() {
        // 8 signature + IHDR(4+4+13+4) + acTL(4+4+8+4)
        byte[] data = new byte[53];
        System.arraycopy(pngHeader(1, 1), 0, data, 0, 33);
        writeInt(data, 33, 8);
        data[37] = 'a';
        data[38] = 'c';
        data[39] = 'T';
        data[40] = 'L';
        return data;
    }

    private static byte[] animatedWebp() {
        byte[] data = new byte[30];
        data[0] = 'R';
        data[1] = 'I';
        data[2] = 'F';
        data[3] = 'F';
        data[8] = 'W';
        data[9] = 'E';
        data[10] = 'B';
        data[11] = 'P';
        data[12] = 'V';
        data[13] = 'P';
        data[14] = '8';
        data[15] = 'X';
        data[16] = 10;
        data[20] = 0x02;
        return data;
    }

    private static void writeInt(byte[] data, int offset, int value) {
        data[offset] = (byte) (value >>> 24);
        data[offset + 1] = (byte) (value >>> 16);
        data[offset + 2] = (byte) (value >>> 8);
        data[offset + 3] = (byte) value;
    }
}
