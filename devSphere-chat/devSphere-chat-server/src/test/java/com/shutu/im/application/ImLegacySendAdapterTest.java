package com.shutu.im.application;

import com.shutu.im.protocol.ImIdRules;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.*;

class ImLegacySendAdapterTest {

    @Test
    void uuidTempIdPreserved() {
        String uuid = "11111111-1111-1111-1111-111111111111";
        assertEquals(uuid, ImLegacySendAdapter.toClientMessageId(uuid));
    }

    @Test
    void nonUuidTempIdMapsStable() {
        String a = ImLegacySendAdapter.toClientMessageId("client-temp-1");
        String b = ImLegacySendAdapter.toClientMessageId("client-temp-1");
        assertEquals(a, b);
        assertEquals(a, ImIdRules.requireClientMessageId(a));
        assertNotEquals(a, ImLegacySendAdapter.toClientMessageId("client-temp-2"));
    }

    @Test
    void blankGeneratesUuid() {
        String id = ImLegacySendAdapter.toClientMessageId(null);
        assertEquals(id, ImIdRules.requireClientMessageId(id));
    }
}
