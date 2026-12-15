package com.shutu.cloud;

import org.junit.jupiter.api.Test;

import java.io.ByteArrayInputStream;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;

class MinioUploadIOTest {

    @Test
    void readsFullPayloadEvenWhenAvailableIsZero() throws Exception {
        byte[] payload = new byte[] {1, 2, 3, 4, 5};
        ByteArrayInputStream stream = new ByteArrayInputStream(payload) {
            @Override
            public synchronized int available() {
                return 0;
            }
        };
        assertEquals(0, stream.available());
        assertArrayEquals(payload, MinioUploadIO.readFully(stream));
    }
}
