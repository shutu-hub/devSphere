package com.shutu.im.domain;

import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.*;

class ReceptionSessionStatusTest {

    @Test
    void allowsClaimAndClosePaths() {
        ReceptionSessionStatus.WAITING.requireTransition(ReceptionSessionStatus.ASSIGNED);
        ReceptionSessionStatus.ASSIGNED.requireTransition(ReceptionSessionStatus.ACTIVE);
        ReceptionSessionStatus.ACTIVE.requireTransition(ReceptionSessionStatus.PAUSED);
        ReceptionSessionStatus.PAUSED.requireTransition(ReceptionSessionStatus.ACTIVE);
        ReceptionSessionStatus.ACTIVE.requireTransition(ReceptionSessionStatus.CLOSED);
        ReceptionSessionStatus.CLOSED.requireTransition(ReceptionSessionStatus.WAITING);
        ReceptionSessionStatus.ACTIVE.requireTransition(ReceptionSessionStatus.ASSIGNED);
        ReceptionSessionStatus.PAUSED.requireTransition(ReceptionSessionStatus.ASSIGNED);
    }

    @Test
    void rejectsIllegalTransition() {
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> ReceptionSessionStatus.CLOSED.requireTransition(ReceptionSessionStatus.ACTIVE));
        assertEquals(ImErrorCode.SESSION_STATE_CONFLICT, ex.getCode());
    }

    @Test
    void agentClaimRules() {
        assertTrue(ReceptionAgentStatus.AVAILABLE.canClaim());
        assertTrue(ReceptionAgentStatus.BUSY.canClaim());
        assertFalse(ReceptionAgentStatus.OFFLINE.canClaim());
        assertFalse(ReceptionAgentStatus.PAUSED.canClaim());
    }

    @Test
    void roleMatrix() {
        assertTrue(ReceptionAgentRole.ADMIN.canConfigurePoint());
        assertTrue(ReceptionAgentRole.SUPERVISOR.canForceAssign());
        assertFalse(ReceptionAgentRole.AGENT.canViewAudit());
        assertTrue(ReceptionAgentRole.SUPERVISOR.canViewAudit());
    }
}
