package com.shutu.im.messaging;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.*;

class ImConnectionLeaseTest {

    @Test
    void oldDisconnectDoesNotRemoveNewLease() {
        ImConnectionLease store = new ImConnectionLease();
        ImConnectionLease.Lease first = store.register(1L, "c1", "d1", "s1", "n1", 60_000);
        ImConnectionLease.Lease second = store.register(1L, "c1", "d1", "s1", "n1", 60_000);
        assertTrue(second.version() > first.version());
        assertFalse(store.removeIfVersion(1L, "c1", first.version()));
        assertEquals(1, store.list(1L).size());
        assertTrue(store.removeIfVersion(1L, "c1", second.version()));
        assertTrue(store.list(1L).isEmpty());
    }

    @Test
    void revokeOneDeviceKeepsOther() {
        ImConnectionLease store = new ImConnectionLease();
        store.register(9L, "c-a", "device-a", "sa", "n1", 60_000);
        store.register(9L, "c-b", "device-b", "sb", "n1", 60_000);
        assertEquals(2, store.list(9L).size());
        store.removeIfVersion(9L, "c-a", 1L);
        assertEquals(1, store.list(9L).size());
        assertEquals("device-b", store.list(9L).get(0).deviceId());
    }
}
