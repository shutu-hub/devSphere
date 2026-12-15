package com.shutu.cloud;

import java.io.IOException;
import java.io.InputStream;

public final class MinioUploadIO {

    private MinioUploadIO() {
    }

    public static byte[] readFully(InputStream inputStream) throws IOException {
        if (inputStream == null) {
            return new byte[0];
        }
        try (inputStream) {
            return inputStream.readAllBytes();
        }
    }
}
