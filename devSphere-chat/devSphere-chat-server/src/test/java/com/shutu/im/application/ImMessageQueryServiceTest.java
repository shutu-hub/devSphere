package com.shutu.im.application;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;

class ImMessageQueryServiceTest {

    @Test
    void clampLimitEnforcedByServer() {
        assertEquals(20, ImMessageQueryService.clampLimit(null));
        assertEquals(1, ImMessageQueryService.clampLimit(0));
        assertEquals(1, ImMessageQueryService.clampLimit(-5));
        assertEquals(100, ImMessageQueryService.clampLimit(1000));
        assertEquals(50, ImMessageQueryService.clampLimit(50));
    }
}
