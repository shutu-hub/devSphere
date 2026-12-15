package com.shutu.im.application;

import com.shutu.im.domain.ImCallEndReason;
import com.shutu.im.domain.ImCallParticipantState;
import com.shutu.im.domain.ImCallScope;
import com.shutu.im.domain.ImCallStatus;
import com.shutu.im.protocol.ImCallSignalType;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.*;

/**
 * 状态机与枚举契约：非法迁移必须在写库前被拒绝。
 */
class ImCallStateMachineTest {

    @Test
    void ringingCanActivateOrEnd() {
        assertTrue(ImCallStatus.RINGING.canTransitionTo(ImCallStatus.ACTIVE));
        assertTrue(ImCallStatus.RINGING.canTransitionTo(ImCallStatus.ENDED));
        assertFalse(ImCallStatus.RINGING.canTransitionTo(ImCallStatus.RINGING));
    }

    @Test
    void activeCanOnlyEnd() {
        assertTrue(ImCallStatus.ACTIVE.canTransitionTo(ImCallStatus.ENDED));
        assertFalse(ImCallStatus.ACTIVE.canTransitionTo(ImCallStatus.RINGING));
        assertFalse(ImCallStatus.ACTIVE.canTransitionTo(ImCallStatus.ACTIVE));
    }

    @Test
    void endedIsTerminal() {
        assertFalse(ImCallStatus.ENDED.canTransitionTo(ImCallStatus.RINGING));
        assertFalse(ImCallStatus.ENDED.canTransitionTo(ImCallStatus.ACTIVE));
        assertFalse(ImCallStatus.ENDED.canTransitionTo(ImCallStatus.ENDED));
        assertFalse(ImCallStatus.ENDED.isLive());
    }

    @Test
    void endReasonTokenMatchesFrontendParser() {
        assertEquals("DURATION:00:07", ImCallEndReason.COMPLETED.messageToken(7));
        assertEquals("DURATION:02:13", ImCallEndReason.COMPLETED.messageToken(133));
        assertEquals("CANCELLED", ImCallEndReason.CANCELLED.messageToken(0));
        assertEquals("REJECTED", ImCallEndReason.REJECTED.messageToken(0));
        assertEquals("MISSED", ImCallEndReason.MISSED.messageToken(null));
        assertEquals("BUSY", ImCallEndReason.BUSY.messageToken(null));
    }

    @Test
    void durationFormattingIsStable() {
        assertEquals("00:00", ImCallEndReason.formatDuration(-5));
        assertEquals("01:00", ImCallEndReason.formatDuration(60));
        assertEquals("01:01", ImCallEndReason.formatDuration(61));
    }

    @Test
    void scopeAndStatesParseStrictly() {
        assertEquals(ImCallScope.GROUP, ImCallScope.require("group"));
        assertThrows(IllegalArgumentException.class, () -> ImCallScope.require("TEAM"));

        assertTrue(ImCallParticipantState.JOINED.isPresent());
        assertTrue(ImCallParticipantState.LEFT.isFinal());
        assertFalse(ImCallParticipantState.INVITED.isFinal());
    }

    @Test
    void onlyPersistentSignalsHitDatabase() {
        assertTrue(ImCallSignalType.OFFER.isPersistent());
        assertTrue(ImCallSignalType.HANGUP.isPersistent());
        assertFalse(ImCallSignalType.CANDIDATE.isPersistent());
        assertFalse(ImCallSignalType.NEW_MEMBER.isPersistent());
    }

    @Test
    void callTypeNormalization() {
        assertEquals("AUDIO", ImCallCommandService.normalizeCallType(null));
        assertEquals("VIDEO", ImCallCommandService.normalizeCallType("video"));
        assertThrows(Exception.class, () -> ImCallCommandService.normalizeCallType("screen"));
    }
}
