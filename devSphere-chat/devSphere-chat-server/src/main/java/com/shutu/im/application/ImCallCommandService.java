package com.shutu.im.application;

import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImCallEndReason;
import com.shutu.im.domain.ImCallParticipantState;
import com.shutu.im.domain.ImCallRole;
import com.shutu.im.domain.ImCallScope;
import com.shutu.im.domain.ImCallStatus;
import com.shutu.im.domain.ImIdGenerator;
import com.shutu.im.protocol.ImCallRequests;
import com.shutu.im.protocol.ImCallSignal;
import com.shutu.im.protocol.ImCallSignalType;
import com.shutu.im.protocol.ImCallViews;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImMessageKind;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImViews;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.context.ApplicationEventPublisher;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

import javax.sql.DataSource;
import java.nio.charset.StandardCharsets;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Timestamp;
import java.sql.Types;
import java.time.Instant;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;

/**
 * 音视频通话会话状态机唯一写入口。
 * <p>
 * 约束：
 * <ul>
 *   <li>HTTP 与旧 WS 信令都必须委托到本服务，禁止 Controller/Router 直接写表。</li>
 *   <li>状态迁移以条件更新为准（WHERE status IN (...)），受影响行数为 0 视为幂等重放。</li>
 *   <li>一人一通由 {@code im_call_active} 主键保证；录音卡片与会话结束同事务，失败只记告警不阻断收尾。</li>
 * </ul>
 */
@Service
public class ImCallCommandService {

    private static final Logger log = LoggerFactory.getLogger(ImCallCommandService.class);

    public static final int DEFAULT_RINGING_TIMEOUT_SECONDS = 45;
    public static final int DEFAULT_ACTIVE_SILENCE_SECONDS = 120;

    private final DataSource dataSource;
    private final ImLegacySendAdapter sendAdapter;
    private final ApplicationEventPublisher events;
    private final ImProtocolCodec codec = new ImProtocolCodec();
    private final boolean enabled;
    private final int maxGroupParticipants;

    public ImCallCommandService(DataSource dataSource,
                                ImLegacySendAdapter sendAdapter,
                                ApplicationEventPublisher events,
                                @Value("${im.call.enabled:true}") boolean enabled,
                                @Value("${im.call.max-group-participants:4}") int maxGroupParticipants) {
        this.dataSource = dataSource;
        this.sendAdapter = sendAdapter;
        this.events = events;
        this.enabled = enabled;
        this.maxGroupParticipants = maxGroupParticipants > 0 ? maxGroupParticipants : 4;
    }

    public boolean enabled() {
        return enabled;
    }

    public int maxGroupParticipants() {
        return maxGroupParticipants;
    }

    // ------------------------------------------------------------------ HTTP 入口

    @Transactional(rollbackFor = Exception.class)
    public ImCallViews.CallView create(ImActor actor, ImCallRequests.CreateCall request) {
        requireEnabled();
        if (request == null) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "request required");
        }
        ImCallScope scope = requireScope(request.scope());
        String callType = normalizeCallType(request.callType());
        long callId = deriveCreateCallId(actor.userId(), request.clientMutationId());
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            CallSessionRow existing = loadSessionOrNull(conn, callId);
            if (existing != null) {
                return loadView(conn, callId, actor.userId());
            }
            Long calleeUserId = null;
            long roomId;
            if (scope.isGroup()) {
                roomId = requireRoomId(request.groupId(), "groupId");
                ImAccessPolicy.requireSendableRoom(conn, roomId, actor.userId());
            } else {
                calleeUserId = requireUserId(request.calleeUserId(), "calleeUserId");
                if (calleeUserId == actor.userId()) {
                    throw new ImProtocolException(ImErrorCode.CALL_SELF_INVITE, "cannot call yourself");
                }
                roomId = resolveP2PRoom(conn, actor.userId(), calleeUserId);
                ImAccessPolicy.requireSendableRoom(conn, roomId, actor.userId());
            }
            CallSessionRow created = createSession(conn, callId, scope, roomId, calleeUserId, actor.userId(), callType);
            writeEvents(conn, created, ImEventType.CALL_INVITED, participantIds(conn, callId));
            return loadView(conn, callId, actor.userId());
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw serviceUnavailable("create call failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImCallViews.CallView accept(ImActor actor, String callIdStr) {
        requireEnabled();
        long callId = requireCallId(callIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            CallSessionRow row = requireSession(conn, callId);
            requireParticipant(conn, callId, actor.userId());
            if (row.status() == ImCallStatus.ENDED) {
                return loadView(conn, callId, actor.userId());
            }
            if (row.status() == ImCallStatus.RINGING) {
                row = activate(conn, row, actor.userId());
                writeEvents(conn, row, ImEventType.CALL_ACCEPTED, participantIds(conn, callId));
            } else {
                joinParticipant(conn, row, actor.userId(), "device");
            }
            return loadView(conn, callId, actor.userId());
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw serviceUnavailable("accept call failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImCallViews.CallView reject(ImActor actor, String callIdStr, String reason) {
        requireEnabled();
        long callId = requireCallId(callIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            requireParticipant(conn, callId, actor.userId());
            CallSessionRow row = requireSession(conn, callId);
            ImCallEndReason endReason = ImCallEndReason.ofNullable(reason);
            return endSession(conn, row, actor.userId(), endReason == null ? ImCallEndReason.REJECTED : endReason);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw serviceUnavailable("reject call failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImCallViews.CallView hangup(ImActor actor, String callIdStr) {
        requireEnabled();
        long callId = requireCallId(callIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            requireParticipant(conn, callId, actor.userId());
            CallSessionRow row = requireSession(conn, callId);
            return endSession(conn, row, actor.userId(), null);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw serviceUnavailable("hangup call failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    // ------------------------------------------------------------------ WS 信令入口

    /**
     * 旧 WS RTC_SIGNAL 的状态写入入口。返回解析出的 callId，供 Router 注入转发报文。
     * 候选信令不进入本方法（由 Router 内存快路径处理）。
     */
    @Transactional(rollbackFor = Exception.class)
    public long resolveForSignal(ImCallSignal signal, long targetUserId) {
        requireEnabled();
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            return resolveForSignal(conn, signal, targetUserId);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw serviceUnavailable("call signal failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    long resolveForSignal(Connection conn, ImCallSignal signal, long targetUserId) throws SQLException {
        CallSessionRow row = signal.callId() == null
                ? findLiveSessionForSignal(conn, signal, targetUserId)
                : loadSessionOrNull(conn, signal.callId());

        if (row == null) {
            row = createFromSignal(conn, signal, targetUserId);
            writeEvents(conn, row, ImEventType.CALL_INVITED, participantIds(conn, row.callId()));
            return row.callId();
        }

        ImCallSignalType type = signal.type();
        if (row.status() == ImCallStatus.ENDED) {
            return row.callId();
        }

        boolean participant = isParticipant(conn, row.callId(), signal.senderId());
        // 群聊新成员通过 offer / new_member 加入，其余信令必须是既有参与者
        if (!participant && type != ImCallSignalType.OFFER && type != ImCallSignalType.NEW_MEMBER) {
            throw new ImProtocolException(ImErrorCode.CALL_ACCESS_DENIED, "not a call participant");
        }

        switch (type) {
            case OFFER -> {
                if (!participant) {
                    joinParticipant(conn, row, signal.senderId(), "signal");
                    writeEvents(conn, row, ImEventType.CALL_PARTICIPANT_JOINED,
                            participantIds(conn, row.callId()));
                } else if (row.status() == ImCallStatus.ACTIVE) {
                    touchSession(conn, row.callId());
                }
            }
            case ANSWER -> {
                if (row.status() == ImCallStatus.RINGING) {
                    CallSessionRow active = activate(conn, row, signal.senderId());
                    writeEvents(conn, active, ImEventType.CALL_ACCEPTED, participantIds(conn, row.callId()));
                } else {
                    joinParticipant(conn, row, signal.senderId(), "signal");
                }
            }
            case REJECT -> endSession(conn, row, signal.senderId(), ImCallEndReason.REJECTED);
            case BUSY -> endSession(conn, row, signal.senderId(), ImCallEndReason.BUSY);
            case HANGUP -> {
                // 1v1 任一方挂断即结束；群聊仅在无人留下时结束
                if (row.scope() == ImCallScope.P2P || allRemoteGone(conn, row.callId(), signal.senderId())) {
                    endSession(conn, row, signal.senderId(), null);
                } else {
                    leaveParticipant(conn, row, signal.senderId());
                    writeEvents(conn, row, ImEventType.CALL_PARTICIPANT_LEFT,
                            participantIds(conn, row.callId()));
                }
            }
            case NEW_MEMBER -> {
                if (!participant) {
                    joinParticipant(conn, row, signal.senderId(), "signal");
                    writeEvents(conn, row, ImEventType.CALL_PARTICIPANT_JOINED,
                            participantIds(conn, row.callId()));
                }
            }
            case CANDIDATE -> touchSession(conn, row.callId());
        }
        return row.callId();
    }

    // ------------------------------------------------------------------ 断线与超时收尾

    @Transactional(rollbackFor = Exception.class)
    public int onConnectionClosed(long userId) {
        if (!enabled) {
            return 0;
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            List<Long> callIds = liveCallIdsOfUser(conn, userId);
            int ended = 0;
            for (Long callId : callIds) {
                CallSessionRow row = loadSessionOrNull(conn, callId);
                if (row == null || row.status() == ImCallStatus.ENDED) {
                    continue;
                }
                leaveParticipant(conn, row, userId);
                writeEvents(conn, row, ImEventType.CALL_PARTICIPANT_LEFT, participantIds(conn, callId));
                if (row.scope() == ImCallScope.P2P || allRemoteGone(conn, callId, userId)) {
                    endSession(conn, row, userId, ImCallEndReason.LOST);
                    ended++;
                }
            }
            return ended;
        } catch (SQLException ex) {
            log.warn("call cleanup on disconnect failed userId={}", userId, ex);
            return 0;
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    /**
     * 定时收尾：RINGING 超时记 MISSED，ACTIVE 静默记 LOST。多节点用条件更新抢占，重复执行安全。
     */
    @Transactional(rollbackFor = Exception.class)
    public int reapTimeouts(int ringingTimeoutSec, int activeSilenceSec) {
        if (!enabled) {
            return 0;
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            int count = 0;
            List<Long> ringing = staleCallIds(conn, ImCallStatus.RINGING, ringingTimeoutSec);
            for (Long callId : ringing) {
                CallSessionRow row = loadSessionOrNull(conn, callId);
                if (row != null && row.status() == ImCallStatus.RINGING) {
                    endSession(conn, row, 0L, ImCallEndReason.MISSED);
                    count++;
                }
            }
            List<Long> active = staleCallIds(conn, ImCallStatus.ACTIVE, activeSilenceSec);
            for (Long callId : active) {
                CallSessionRow row = loadSessionOrNull(conn, callId);
                if (row != null && row.status() == ImCallStatus.ACTIVE) {
                    endSession(conn, row, 0L, ImCallEndReason.LOST);
                    count++;
                }
            }
            return count;
        } catch (SQLException ex) {
            log.warn("call reaper failed", ex);
            return 0;
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    // ------------------------------------------------------------------ 查询

    public ImCallViews.CallView get(ImActor actor, String callIdStr) {
        long callId = requireCallId(callIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            return loadView(conn, callId, actor.userId());
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw serviceUnavailable("get call failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    /** 供信令路由维护节点内参与者快照。 */
    public Set<Long> participantsOf(long callId) {
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            return participantIds(conn, callId);
        } catch (SQLException ex) {
            throw serviceUnavailable("load call participants failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    ImCallViews.CallView loadView(Connection conn, long callId, long viewerUserId) throws SQLException {
        CallSessionRow row = requireSession(conn, callId);
        if (viewerUserId > 0 && !isParticipant(conn, callId, viewerUserId)) {
            throw new ImProtocolException(ImErrorCode.CALL_ACCESS_DENIED, "call access denied");
        }
        return toView(conn, row);
    }

    ImCallViews.CallView toView(Connection conn, CallSessionRow row) throws SQLException {
        List<ImCallViews.CallParticipantView> participants = new ArrayList<>();
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT user_id, role, state, joined_at, left_at
                FROM im_call_participant WHERE call_id=? ORDER BY created_at ASC, user_id ASC
                """)) {
            ps.setLong(1, row.callId());
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    Timestamp joined = rs.getTimestamp("joined_at");
                    Timestamp left = rs.getTimestamp("left_at");
                    participants.add(new ImCallViews.CallParticipantView(
                            Long.toString(rs.getLong("user_id")),
                            rs.getString("role"),
                            rs.getString("state"),
                            joined == null ? null : joined.toInstant().toString(),
                            left == null ? null : left.toInstant().toString()));
                }
            }
        }
        return new ImCallViews.CallView(
                Long.toString(row.callId()),
                row.scope().name(),
                Long.toString(row.roomId()),
                row.groupId() == null ? null : Long.toString(row.groupId()),
                row.callType(),
                row.status().name(),
                row.endReason() == null ? null : row.endReason().name(),
                Long.toString(row.initiatorUserId()),
                row.calleeUserId() == null ? null : Long.toString(row.calleeUserId()),
                row.durationSeconds(),
                format(row.startedAt()),
                format(row.answeredAt()),
                format(row.endedAt()),
                participants);
    }

    static String format(Instant instant) {
        return instant == null ? null : instant.toString();
    }

    // ------------------------------------------------------------------ 创建

    private CallSessionRow createFromSignal(Connection conn, ImCallSignal signal, long targetUserId)
            throws SQLException {
        boolean group = signal.groupId() != null || "group".equalsIgnoreCase(signal.callMode());
        ImCallScope scope = group ? ImCallScope.GROUP : ImCallScope.P2P;
        String callType = normalizeCallType(signal.callType());
        long callId = ImIdGenerator.nextCallId();
        if (group) {
            long roomId = requireRoomId(signal.groupId(), "groupId");
            ImAccessPolicy.requireSendableRoom(conn, roomId, signal.senderId());
            return createSession(conn, callId, scope, roomId, null, signal.senderId(), callType);
        }
        if (targetUserId <= 0) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "call target required");
        }
        if (targetUserId == signal.senderId()) {
            throw new ImProtocolException(ImErrorCode.CALL_SELF_INVITE, "cannot call yourself");
        }
        long roomId = resolveP2PRoom(conn, signal.senderId(), targetUserId);
        ImAccessPolicy.requireSendableRoom(conn, roomId, signal.senderId());
        return createSession(conn, callId, scope, roomId, targetUserId, signal.senderId(), callType);
    }

    private CallSessionRow createSession(Connection conn, long callId, ImCallScope scope, long roomId,
                                         Long calleeUserId, long initiatorUserId, String callType)
            throws SQLException {
        acquireActiveLock(conn, initiatorUserId, callId);
        if (scope == ImCallScope.P2P && calleeUserId != null) {
            acquireActiveLock(conn, calleeUserId, callId);
        }
        Timestamp now = Timestamp.from(Instant.now());
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_call_session
                (call_id, scope_type, room_id, group_id, initiator_user_id, callee_user_id, call_type,
                 status, started_at, last_signal_at, participant_count, state_version, created_at, updated_at)
                VALUES (?,?,?,?,?,?,?,?,?,?,?,1,?,?)
                """)) {
            ps.setLong(1, callId);
            ps.setString(2, scope.name());
            ps.setLong(3, roomId);
            if (scope.isGroup()) {
                ps.setLong(4, roomId);
            } else {
                ps.setNull(4, Types.BIGINT);
            }
            ps.setLong(5, initiatorUserId);
            if (calleeUserId == null) {
                ps.setNull(6, Types.BIGINT);
            } else {
                ps.setLong(6, calleeUserId);
            }
            ps.setString(7, callType);
            ps.setString(8, ImCallStatus.RINGING.name());
            ps.setTimestamp(9, now);
            ps.setTimestamp(10, now);
            ps.setInt(11, 1);
            ps.setTimestamp(12, now);
            ps.setTimestamp(13, now);
            ps.executeUpdate();
        }
        insertParticipant(conn, callId, initiatorUserId, ImCallRole.CALLER, ImCallParticipantState.JOINED, now);
        if (scope == ImCallScope.P2P && calleeUserId != null) {
            updateParticipantCount(conn, callId, 2);
            insertParticipant(conn, callId, calleeUserId, ImCallRole.CALLEE, ImCallParticipantState.INVITED, null);
        }
        return requireSession(conn, callId);
    }

    // ------------------------------------------------------------------ 状态迁移

    private CallSessionRow activate(Connection conn, CallSessionRow row, long actorUserId) throws SQLException {
        if (row.status() == ImCallStatus.ACTIVE) {
            joinParticipant(conn, row, actorUserId, "device");
            return requireSession(conn, row.callId());
        }
        if (row.status() != ImCallStatus.RINGING) {
            throw new ImProtocolException(ImErrorCode.CALL_STATE_CONFLICT,
                    "call already " + row.status().name().toLowerCase());
        }
        acquireActiveLock(conn, actorUserId, row.callId());
        Timestamp now = Timestamp.from(Instant.now());
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_call_session
                SET status='ACTIVE', answered_at=COALESCE(answered_at, ?), last_signal_at=?,
                    state_version=state_version+1, updated_at=?
                WHERE call_id=? AND status='RINGING'
                """)) {
            ps.setTimestamp(1, now);
            ps.setTimestamp(2, now);
            ps.setTimestamp(3, now);
            ps.setLong(4, row.callId());
            if (ps.executeUpdate() == 0) {
                // 并发下已被他人接听或已结束：返回当前状态，不重复写事件
                return requireSession(conn, row.callId());
            }
        }
        joinParticipant(conn, requireSession(conn, row.callId()), actorUserId, "device");
        return requireSession(conn, row.callId());
    }

    private ImCallViews.CallView endSession(Connection conn, CallSessionRow row, long actorUserId,
                                            ImCallEndReason requested) throws SQLException {
        if (row.status() == ImCallStatus.ENDED) {
            return toView(conn, row);
        }
        ImCallEndReason reason = requested != null ? requested : defaultEndReason(row, actorUserId);
        Timestamp now = Timestamp.from(Instant.now());
        Integer duration = reason.isAnswered() && row.answeredAt() != null
                ? (int) Math.max(0, now.toInstant().getEpochSecond() - row.answeredAt().getEpochSecond())
                : null;
        int affected;
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_call_session
                SET status='ENDED', end_reason=?, ended_by_user_id=?, ended_at=?, duration_seconds=?,
                    last_signal_at=?, state_version=state_version+1, updated_at=?
                WHERE call_id=? AND status IN ('RINGING','ACTIVE')
                """)) {
            ps.setString(1, reason.name());
            if (actorUserId > 0) {
                ps.setLong(2, actorUserId);
            } else {
                ps.setNull(2, Types.BIGINT);
            }
            ps.setTimestamp(3, now);
            if (duration == null) {
                ps.setNull(4, Types.INTEGER);
            } else {
                ps.setInt(4, duration);
            }
            ps.setTimestamp(5, now);
            ps.setTimestamp(6, now);
            ps.setLong(7, row.callId());
            affected = ps.executeUpdate();
        }
        if (affected == 0) {
            return toView(conn, requireSession(conn, row.callId()));
        }

        releaseActiveLock(conn, row.callId());
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_call_participant
                SET state = CASE WHEN state='INVITED' AND ?='MISSED' THEN 'MISSED'
                                 WHEN state='INVITED' AND ?='BUSY' THEN 'MISSED'
                                 WHEN state='INVITED' THEN 'REJECTED'
                                 ELSE 'LEFT' END,
                    left_at=COALESCE(left_at, ?)
                WHERE call_id=? AND state IN ('INVITED','JOINED')
                """)) {
            ps.setString(1, reason.name());
            ps.setString(2, reason.name());
            ps.setTimestamp(3, now);
            ps.setLong(4, row.callId());
            ps.executeUpdate();
        }

        CallSessionRow ended = requireSession(conn, row.callId());
        writeEvents(conn, ended, ImEventType.CALL_ENDED, participantIds(conn, row.callId()));
        writeCallRecord(conn, ended, reason);
        return toView(conn, ended);
    }

    private ImCallEndReason defaultEndReason(CallSessionRow row, long actorUserId) {
        if (row.status() == ImCallStatus.ACTIVE) {
            return ImCallEndReason.COMPLETED;
        }
        if (actorUserId > 0 && actorUserId == row.initiatorUserId()) {
            return ImCallEndReason.CANCELLED;
        }
        return ImCallEndReason.REJECTED;
    }

    private void writeCallRecord(Connection conn, CallSessionRow row, ImCallEndReason reason) {
        ImMessageKind kind = "VIDEO".equals(row.callType()) ? ImMessageKind.CALL_VIDEO : ImMessageKind.CALL_AUDIO;
        String token = reason.messageToken(row.durationSeconds());
        try {
            ImViews.MessageView view = sendAdapter.sendCallRecord(row.initiatorUserId(), row.roomId(), kind,
                    token, Long.toString(row.callId()));
            events.publishEvent(new CallRecordCreatedEvent(row.roomId(), row.initiatorUserId(),
                    view.messageId(), view.clientMessageId(), token, kind.toLegacyTypeOrNull(), view.createdAt()));
        } catch (Exception ex) {
            // 记录卡片失败不阻断会话收尾；卡片可由客户端按 callId 重放补齐
            log.warn("call record card write failed callId={} roomId={} reason={}",
                    row.callId(), row.roomId(), reason.name(), ex);
        }
    }

    // ------------------------------------------------------------------ 参与者

    private void insertParticipant(Connection conn, long callId, long userId, ImCallRole role,
                                   ImCallParticipantState state, Timestamp joinedAt) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_call_participant(call_id, user_id, role, state, joined_at, created_at, updated_at)
                VALUES (?,?,?,?,?,CURRENT_TIMESTAMP(3),CURRENT_TIMESTAMP(3))
                ON DUPLICATE KEY UPDATE role=VALUES(role)
                """)) {
            ps.setLong(1, callId);
            ps.setLong(2, userId);
            ps.setString(3, role.name());
            ps.setString(4, state.name());
            if (joinedAt == null) {
                ps.setNull(5, Types.TIMESTAMP);
            } else {
                ps.setTimestamp(5, joinedAt);
            }
            ps.executeUpdate();
        }
    }

    private void joinParticipant(Connection conn, CallSessionRow row, long userId, String deviceId)
            throws SQLException {
        CallParticipantRow existing = loadParticipant(conn, row.callId(), userId);
        if (existing != null && existing.state().isPresent()) {
            return;
        }
        if (row.scope().isGroup() && participantIds(conn, row.callId()).size() >= maxGroupParticipants
                && (existing == null || !existing.state().isPresent())) {
            throw new ImProtocolException(ImErrorCode.CALL_PARTICIPANT_LIMIT,
                    "group call is full (" + maxGroupParticipants + ")");
        }
        acquireActiveLock(conn, userId, row.callId());
        ImCallRole role = userId == row.initiatorUserId() ? ImCallRole.CALLER : ImCallRole.MEMBER;
        insertParticipant(conn, row.callId(), userId, role, ImCallParticipantState.JOINED,
                Timestamp.from(Instant.now()));
        touchSession(conn, row.callId());
        updateParticipantCount(conn, row.callId(), countJoined(conn, row.callId()));
    }

    private void leaveParticipant(Connection conn, CallSessionRow row, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_call_participant SET state='LEFT', left_at=CURRENT_TIMESTAMP(3)
                WHERE call_id=? AND user_id=? AND state IN ('INVITED','JOINED')
                """)) {
            ps.setLong(1, row.callId());
            ps.setLong(2, userId);
            ps.executeUpdate();
        }
        try (PreparedStatement ps = conn.prepareStatement(
                "DELETE FROM im_call_active WHERE user_id=? AND call_id=?")) {
            ps.setLong(1, userId);
            ps.setLong(2, row.callId());
            ps.executeUpdate();
        }
    }

    private boolean allRemoteGone(Connection conn, long callId, long exceptUserId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT COUNT(*) FROM im_call_participant
                WHERE call_id=? AND user_id<>? AND state='JOINED'
                """)) {
            ps.setLong(1, callId);
            ps.setLong(2, exceptUserId);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1) == 0;
            }
        }
    }

    private long countJoined(Connection conn, long callId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM im_call_participant WHERE call_id=? AND state='JOINED'")) {
            ps.setLong(1, callId);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1);
            }
        }
    }

    private void updateParticipantCount(Connection conn, long callId, long count) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "UPDATE im_call_session SET participant_count=? WHERE call_id=?")) {
            ps.setInt(1, (int) Math.max(count, 0));
            ps.setLong(2, callId);
            ps.executeUpdate();
        }
    }

    private void touchSession(Connection conn, long callId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "UPDATE im_call_session SET last_signal_at=CURRENT_TIMESTAMP(3) WHERE call_id=?")) {
            ps.setLong(1, callId);
            ps.executeUpdate();
        }
    }

    private CallParticipantRow loadParticipant(Connection conn, long callId, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT role, state FROM im_call_participant WHERE call_id=? AND user_id=?")) {
            ps.setLong(1, callId);
            ps.setLong(2, userId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                return new CallParticipantRow(ImCallRole.require(rs.getString(1)),
                        ImCallParticipantState.require(rs.getString(2)));
            }
        }
    }

    boolean isParticipant(Connection conn, long callId, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT 1 FROM im_call_participant WHERE call_id=? AND user_id=? LIMIT 1")) {
            ps.setLong(1, callId);
            ps.setLong(2, userId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next();
            }
        }
    }

    void requireParticipant(Connection conn, long callId, long userId) throws SQLException {
        if (userId <= 0) {
            throw new ImProtocolException(ImErrorCode.AUTH_REQUIRED, "actor required");
        }
        if (!isParticipant(conn, callId, userId)) {
            throw new ImProtocolException(ImErrorCode.CALL_ACCESS_DENIED, "not a call participant");
        }
    }

    Set<Long> participantIds(Connection conn, long callId) throws SQLException {
        Set<Long> ids = new LinkedHashSet<>();
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT user_id FROM im_call_participant WHERE call_id=?")) {
            ps.setLong(1, callId);
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    ids.add(rs.getLong(1));
                }
            }
        }
        return ids;
    }

    // ------------------------------------------------------------------ 活跃锁

    private void acquireActiveLock(Connection conn, long userId, long callId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT call_id FROM im_call_active WHERE user_id=?")) {
            ps.setLong(1, userId);
            try (ResultSet rs = ps.executeQuery()) {
                if (rs.next()) {
                    long existing = rs.getLong(1);
                    if (existing != callId) {
                        throw new ImProtocolException(ImErrorCode.CALL_BUSY, "user is in another call");
                    }
                    return;
                }
            }
        }
        try (PreparedStatement ps = conn.prepareStatement(
                "INSERT INTO im_call_active(user_id, call_id) VALUES (?,?)")) {
            ps.setLong(1, userId);
            ps.setLong(2, callId);
            try {
                ps.executeUpdate();
            } catch (SQLException dup) {
                throw new ImProtocolException(ImErrorCode.CALL_BUSY, "user is in another call");
            }
        } catch (ImProtocolException ex) {
            throw ex;
        }
    }

    private void releaseActiveLock(Connection conn, long callId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("DELETE FROM im_call_active WHERE call_id=?")) {
            ps.setLong(1, callId);
            ps.executeUpdate();
        }
    }

    // ------------------------------------------------------------------ 事件

    private void writeEvents(Connection conn, CallSessionRow row, ImEventType type, Set<Long> userIds) {
        Map<String, Object> payload = new LinkedHashMap<>();
        payload.put("callId", Long.toString(row.callId()));
        payload.put("scope", row.scope().name());
        payload.put("roomId", Long.toString(row.roomId()));
        if (row.groupId() != null) {
            payload.put("groupId", Long.toString(row.groupId()));
        }
        payload.put("callType", row.callType());
        payload.put("status", row.status().name());
        payload.put("initiatorUserId", Long.toString(row.initiatorUserId()));
        if (row.calleeUserId() != null) {
            payload.put("calleeUserId", Long.toString(row.calleeUserId()));
        }
        if (row.endReason() != null) {
            payload.put("endReason", row.endReason().name());
        }
        if (row.durationSeconds() != null) {
            payload.put("durationSeconds", row.durationSeconds());
        }
        for (Long userId : userIds) {
            try {
                ImEventWriter.writeUser(conn, codec, userId, type, Long.toString(row.callId()),
                        (int) row.stateVersion(), payload);
            } catch (SQLException ex) {
                // 单个用户事件失败不影响整体状态迁移，由 outbox/重试兜底
                log.warn("call event write failed callId={} userId={} type={}",
                        row.callId(), userId, type.name(), ex);
            }
        }
    }

    // ------------------------------------------------------------------ 会话读取

    CallSessionRow requireSession(Connection conn, long callId) throws SQLException {
        CallSessionRow row = loadSessionOrNull(conn, callId);
        if (row == null) {
            throw new ImProtocolException(ImErrorCode.CALL_NOT_FOUND, "call not found");
        }
        return row;
    }

    CallSessionRow loadSessionOrNull(Connection conn, long callId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT call_id, scope_type, room_id, group_id, initiator_user_id, callee_user_id,
                       call_type, status, end_reason, ended_by_user_id, started_at, answered_at, ended_at,
                       duration_seconds, participant_count, last_signal_at, state_version
                FROM im_call_session WHERE call_id=?
                """)) {
            ps.setLong(1, callId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next() ? mapSession(rs) : null;
            }
        }
    }

    private CallSessionRow findLiveSessionForSignal(Connection conn, ImCallSignal signal, long targetUserId)
            throws SQLException {
        boolean group = signal.groupId() != null || "group".equalsIgnoreCase(signal.callMode());
        if (group) {
            long roomId = requireRoomId(signal.groupId(), "groupId");
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT call_id FROM im_call_session
                    WHERE scope_type='GROUP' AND room_id=? AND status IN ('RINGING','ACTIVE')
                    ORDER BY started_at DESC LIMIT 1
                    """)) {
                ps.setLong(1, roomId);
                try (ResultSet rs = ps.executeQuery()) {
                    return rs.next() ? loadSessionOrNull(conn, rs.getLong(1)) : null;
                }
            }
        }
        if (targetUserId <= 0) {
            return null;
        }
        long a = Math.min(signal.senderId(), targetUserId);
        long b = Math.max(signal.senderId(), targetUserId);
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT call_id FROM im_call_session
                WHERE scope_type='P2P' AND status IN ('RINGING','ACTIVE')
                  AND ((initiator_user_id=? AND callee_user_id=?) OR (initiator_user_id=? AND callee_user_id=?))
                ORDER BY started_at DESC LIMIT 1
                """)) {
            ps.setLong(1, a);
            ps.setLong(2, b);
            ps.setLong(3, b);
            ps.setLong(4, a);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next() ? loadSessionOrNull(conn, rs.getLong(1)) : null;
            }
        }
    }

    private List<Long> liveCallIdsOfUser(Connection conn, long userId) throws SQLException {
        List<Long> ids = new ArrayList<>();
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT s.call_id FROM im_call_session s
                JOIN im_call_participant p ON p.call_id=s.call_id
                WHERE p.user_id=? AND s.status IN ('RINGING','ACTIVE')
                """)) {
            ps.setLong(1, userId);
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    ids.add(rs.getLong(1));
                }
            }
        }
        return ids;
    }

    private List<Long> staleCallIds(Connection conn, ImCallStatus status, int silentSeconds) throws SQLException {
        List<Long> ids = new ArrayList<>();
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT call_id FROM im_call_session
                WHERE status=? AND last_signal_at < DATE_SUB(NOW(3), INTERVAL ? SECOND)
                ORDER BY last_signal_at ASC LIMIT 200
                """)) {
            ps.setString(1, status.name());
            ps.setInt(2, Math.max(silentSeconds, 1));
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    ids.add(rs.getLong(1));
                }
            }
        }
        return ids;
    }

    private CallSessionRow mapSession(ResultSet rs) throws SQLException {
        int duration = rs.getInt("duration_seconds");
        Integer durationOrNull = rs.wasNull() ? null : duration;
        Timestamp started = rs.getTimestamp("started_at");
        Timestamp answered = rs.getTimestamp("answered_at");
        Timestamp ended = rs.getTimestamp("ended_at");
        Timestamp lastSignal = rs.getTimestamp("last_signal_at");
        long groupIdRaw = rs.getLong("group_id");
        Long groupId = rs.wasNull() ? null : groupIdRaw;
        long calleeRaw = rs.getLong("callee_user_id");
        Long callee = rs.wasNull() ? null : calleeRaw;
        long endedByRaw = rs.getLong("ended_by_user_id");
        Long endedBy = rs.wasNull() ? null : endedByRaw;
        return new CallSessionRow(
                rs.getLong("call_id"),
                ImCallScope.require(rs.getString("scope_type")),
                rs.getLong("room_id"),
                groupId,
                rs.getLong("initiator_user_id"),
                callee,
                rs.getString("call_type"),
                ImCallStatus.require(rs.getString("status")),
                ImCallEndReason.ofNullable(rs.getString("end_reason")),
                endedBy,
                started == null ? null : started.toInstant(),
                answered == null ? null : answered.toInstant(),
                ended == null ? null : ended.toInstant(),
                durationOrNull,
                rs.getInt("participant_count"),
                lastSignal == null ? null : lastSignal.toInstant(),
                rs.getLong("state_version"));
    }

    // ------------------------------------------------------------------ 房间与参数

    private long resolveP2PRoom(Connection conn, long uid1, long uid2) throws SQLException {
        long a = Math.min(uid1, uid2);
        long b = Math.max(uid1, uid2);
        String roomKey = a + "_" + b;
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT room_id FROM dev_sphere_room_friend
                WHERE room_key=? AND status=0 AND COALESCE(relationship_status,'ACTIVE')='ACTIVE'
                LIMIT 1
                """)) {
            ps.setString(1, roomKey);
            try (ResultSet rs = ps.executeQuery()) {
                if (rs.next()) {
                    return rs.getLong(1);
                }
            }
        } catch (SQLException ex) {
            if (ex.getMessage() == null || !ex.getMessage().toLowerCase().contains("unknown column")) {
                throw ex;
            }
            try (PreparedStatement ps = conn.prepareStatement(
                    "SELECT room_id FROM dev_sphere_room_friend WHERE room_key=? AND status=0 LIMIT 1")) {
                ps.setString(1, roomKey);
                try (ResultSet rs = ps.executeQuery()) {
                    if (rs.next()) {
                        return rs.getLong(1);
                    }
                }
            }
        }
        throw new ImProtocolException(ImErrorCode.FRIENDSHIP_REQUIRED, "friendship required for call");
    }

    private void requireEnabled() {
        if (!enabled) {
            throw new ImProtocolException(ImErrorCode.CALL_DISABLED, "call feature disabled");
        }
    }

    private static ImCallScope requireScope(String value) {
        try {
            return ImCallScope.require(value);
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, ex.getMessage());
        }
    }

    static String normalizeCallType(String value) {
        if (value == null || value.isBlank()) {
            return "AUDIO";
        }
        String normalized = value.trim().toUpperCase();
        if (!"AUDIO".equals(normalized) && !"VIDEO".equals(normalized)) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "callType must be AUDIO or VIDEO");
        }
        return normalized;
    }

    private static long requireCallId(String value) {
        try {
            return ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("callId", value));
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, ex.getMessage());
        }
    }

    private static long requireRoomId(String value, String field) {
        try {
            return ImIdRules.toLongOrNull(ImIdRules.requireDecimalId(field, value));
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, ex.getMessage());
        }
    }

    private static long requireUserId(String value, String field) {
        long id = requireRoomId(value, field);
        if (id <= 0) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, field + " must be positive");
        }
        return id;
    }

    /**
     * 创建幂等：clientMutationId 存在时派生确定性 callId，重放命中已有会话直接返回。
     */
    private static long deriveCreateCallId(long actorUserId, String clientMutationId) {
        if (clientMutationId == null || clientMutationId.isBlank()) {
            return ImIdGenerator.nextCallId();
        }
        UUID uuid = UUID.nameUUIDFromBytes(
                ("call-create:" + actorUserId + ":" + clientMutationId.trim()).getBytes(StandardCharsets.UTF_8));
        long id = (uuid.getMostSignificantBits() ^ uuid.getLeastSignificantBits()) & Long.MAX_VALUE;
        return id == 0 ? ImIdGenerator.nextCallId() : id;
    }

    private static ImProtocolException serviceUnavailable(String message, SQLException ex) {
        return new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, message + ": " + ex.getMessage());
    }

    record CallSessionRow(
            long callId,
            ImCallScope scope,
            long roomId,
            Long groupId,
            long initiatorUserId,
            Long calleeUserId,
            String callType,
            ImCallStatus status,
            ImCallEndReason endReason,
            Long endedByUserId,
            Instant startedAt,
            Instant answeredAt,
            Instant endedAt,
            Integer durationSeconds,
            int participantCount,
            Instant lastSignalAt,
            long stateVersion
    ) {
    }

    private record CallParticipantRow(ImCallRole role, ImCallParticipantState state) {
        boolean present() {
            return state.isPresent();
        }
    }
}
