package com.shutu.im.attachment;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.*;

class ImPrivateAttachmentExceptionTest {

    @Test
    void errorBodyContract() {
        ImPrivateAttachmentException.ErrorBody body =
                ImPrivateAttachmentException.accessDenied("x").toErrorBody("rid");
        assertEquals("ATTACHMENT_ACCESS_DENIED", body.code());
        assertEquals("rid", body.requestId());
        assertFalse(body.retryable());
        assertTrue(ImPrivateAttachmentException.unavailable("y").isRetryable());
    }
}
