package com.shutu.im.application;

import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImIdGenerator;
import com.shutu.im.domain.ReceptionAgentRole;
import com.shutu.im.domain.ReceptionAgentStatus;
import com.shutu.im.domain.ReceptionSessionStatus;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImIdempotencyRules;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

import javax.sql.DataSource;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.SQLIntegrityConstraintViolationException;
import java.sql.Timestamp;
import java.sql.Types;
import java.time.Instant;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.stream.Collectors;

/**
 * 公开接待写路径：同事务写状态、room 成员、审计与 im_event。
 */
@Service
public class ImReceptionCommandService {

    public static final int ROOM_TYPE_RECEPTION = 3;

    private final DataSource dataSource;
    private final ImProtocolCodec codec;
    private final Set<Long> bootstrapAdminUserIds;

    @Autowired
    public ImReceptionCommandService(DataSource dataSource, ImProtocolCodec codec,
                                     @Value("${im.reception.admin-user-ids:}") String adminUserIds) {
        this.dataSource = dataSource;
        this.codec = codec;
        this.bootstrapAdminUserIds = parseAdminUserIds(adminUserIds);
    }

    /** 测试构造：未配置 bootstrap 名单时允许冷启动首个接待点。 */
    public ImReceptionCommandService(DataSource dataSource, ImProtocolCodec codec) {
        this(dataSource, codec, "");
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionPointView createPoint(ImActor actor, ImRequests.CreateReceptionPoint req) {
        requireMutation(req == null ? null : req.clientMutationId());
        if (req.name() == null || req.name().isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "name required");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req));
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.ReceptionPointView.class);
            }
            requireCanCreatePoint(conn, actor.userId());
            long pointId = ImIdGenerator.nextEventId();
            String status = req.status() == null || req.status().isBlank() ? "OPEN" : req.status().toUpperCase();
            if (!List.of("OPEN", "CLOSED", "PAUSED").contains(status)) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "invalid point status");
            }
            int queueLimit = req.queueLimit() == null ? 100 : Math.max(1, req.queueLimit());
            int concurrency = req.agentConcurrencyLimit() == null ? 5 : Math.max(1, req.agentConcurrencyLimit());
            boolean allowAttachments = req.allowAttachments() == null || req.allowAttachments();
            String kinds = blankTo(req.allowedMessageKinds(), "TEXT,IMAGE,FILE,CODE");
            String tz = blankTo(req.timezone(), "UTC");
            String avatar = blankTo(req.avatar(),
                    "https://api.dicebear.com/7.x/identicon/svg?seed=" + pointId);
            Timestamp now = Timestamp.from(Instant.now());
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO im_reception_point
                    (id, name, avatar, description, status, timezone, queue_limit, agent_concurrency_limit,
                     welcome_message, allowed_message_kinds, allow_attachments, config_version, created_by,
                     created_at, updated_at)
                    VALUES (?,?,?,?,?,?,?,?,?,?,?,1,?,?,?)
                    """)) {
                ps.setLong(1, pointId);
                ps.setString(2, trim(req.name(), 64));
                ps.setString(3, avatar);
                ps.setString(4, trimNullable(req.description(), 512));
                ps.setString(5, status);
                ps.setString(6, tz);
                ps.setInt(7, queueLimit);
                ps.setInt(8, concurrency);
                ps.setString(9, trimNullable(req.welcomeMessage(), 1024));
                ps.setString(10, kinds);
                ps.setBoolean(11, allowAttachments);
                ps.setLong(12, actor.userId());
                ps.setTimestamp(13, now);
                ps.setTimestamp(14, now);
                ps.executeUpdate();
            }
            insertAgent(conn, pointId, actor.userId(), ReceptionAgentRole.ADMIN, concurrency);
            writeAudit(conn, null, pointId, actor.userId(), "POINT_CREATED", null, status,
                    null, null, req.clientMutationId());
            ImEventWriter.writeUser(conn, codec, actor.userId(), ImEventType.RECEPTION_POINT_UPDATED,
                    Long.toString(pointId), 1,
                    Map.of("receptionPointId", Long.toString(pointId), "status", status,
                            "configVersion", "1", "occurredAt", Instant.now().toString()));
            ImViews.ReceptionPointView view = loadPointView(conn, pointId, true);
            saveCommand(conn, actor.userId(), req.clientMutationId(), "CREATE_RECEPTION_POINT", hash,
                    codec.toJson(view));
            return view;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    "create reception point failed: " + ex.getMessage());
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionPointView updatePoint(ImActor actor, String pointIdStr,
                                                  ImRequests.UpdateReceptionPoint req) {
        requireMutation(req == null ? null : req.clientMutationId());
        long pointId = parseId("receptionPointId", pointIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            AgentRow admin = requireAgent(conn, pointId, actor.userId());
            if (!admin.role.canConfigurePoint()) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "ADMIN required");
            }
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req));
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.ReceptionPointView.class);
            }
            PointRow point = lockPoint(conn, pointId);
            if (req.expectedConfigVersion() != null
                    && req.expectedConfigVersion() != point.configVersion) {
                throw new ImProtocolException(ImErrorCode.SESSION_VERSION_CONFLICT, "config version conflict");
            }
            String status = req.status() == null ? point.status : req.status().toUpperCase();
            if (!List.of("OPEN", "CLOSED", "PAUSED").contains(status)) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "invalid point status");
            }
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE im_reception_point
                    SET name=COALESCE(?, name), avatar=COALESCE(?, avatar), description=COALESCE(?, description),
                        status=?, timezone=COALESCE(?, timezone),
                        queue_limit=COALESCE(?, queue_limit),
                        agent_concurrency_limit=COALESCE(?, agent_concurrency_limit),
                        welcome_message=COALESCE(?, welcome_message),
                        allowed_message_kinds=COALESCE(?, allowed_message_kinds),
                        allow_attachments=COALESCE(?, allow_attachments),
                        config_version=config_version+1,
                        updated_at=CURRENT_TIMESTAMP(3)
                    WHERE id=?
                    """)) {
                ps.setString(1, req.name() == null ? null : trim(req.name(), 64));
                ps.setString(2, req.avatar());
                ps.setString(3, trimNullable(req.description(), 512));
                ps.setString(4, status);
                ps.setString(5, req.timezone());
                if (req.queueLimit() == null) {
                    ps.setNull(6, Types.INTEGER);
                } else {
                    ps.setInt(6, Math.max(1, req.queueLimit()));
                }
                if (req.agentConcurrencyLimit() == null) {
                    ps.setNull(7, Types.INTEGER);
                } else {
                    ps.setInt(7, Math.max(1, req.agentConcurrencyLimit()));
                }
                ps.setString(8, trimNullable(req.welcomeMessage(), 1024));
                ps.setString(9, req.allowedMessageKinds());
                if (req.allowAttachments() == null) {
                    ps.setNull(10, Types.BOOLEAN);
                } else {
                    ps.setBoolean(10, req.allowAttachments());
                }
                ps.setLong(11, pointId);
                ps.executeUpdate();
            }
            writeAudit(conn, null, pointId, actor.userId(), "POINT_UPDATED", point.status, status,
                    null, null, req.clientMutationId());
            notifyAgents(conn, pointId, ImEventType.RECEPTION_POINT_UPDATED,
                    Map.of("receptionPointId", Long.toString(pointId), "status", status,
                            "occurredAt", Instant.now().toString()));
            ImViews.ReceptionPointView view = loadPointView(conn, pointId, true);
            saveCommand(conn, actor.userId(), req.clientMutationId(), "UPDATE_RECEPTION_POINT", hash,
                    codec.toJson(view));
            return view;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "update point failed");
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionAgentView upsertAgent(ImActor actor, String pointIdStr,
                                                  ImRequests.UpsertReceptionAgent req) {
        requireMutation(req == null ? null : req.clientMutationId());
        long pointId = parseId("receptionPointId", pointIdStr);
        long agentUserId = parseId("agentUserId", req.agentUserId());
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            AgentRow manager = requireAgent(conn, pointId, actor.userId());
            if (!manager.role.canManageAgents()) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "SUPERVISOR/ADMIN required");
            }
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req));
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.ReceptionAgentView.class);
            }
            ReceptionAgentRole role = ReceptionAgentRole.require(req.role());
            int capacity = req.capacity() == null ? 5 : Math.max(1, req.capacity());
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO im_reception_agent
                    (reception_point_id, user_id, role, status, capacity, active_assignments,
                     authorization_status, state_version)
                    VALUES (?,?,?,?,?,0,'ACTIVE',1)
                    ON DUPLICATE KEY UPDATE
                      role=VALUES(role), capacity=VALUES(capacity),
                      authorization_status='ACTIVE', state_version=state_version+1,
                      updated_at=CURRENT_TIMESTAMP(3)
                    """)) {
                ps.setLong(1, pointId);
                ps.setLong(2, agentUserId);
                ps.setString(3, role.name());
                ps.setString(4, ReceptionAgentStatus.OFFLINE.name());
                ps.setInt(5, capacity);
                ps.executeUpdate();
            }
            writeAudit(conn, null, pointId, actor.userId(), "AGENT_AUTHORIZED", null, null,
                    "role=" + role.name(), null, req.clientMutationId());
            ImEventWriter.writeUser(conn, codec, agentUserId, ImEventType.RECEPTION_AGENT_STATUS_CHANGED,
                    Long.toString(pointId), null,
                    Map.of("receptionPointId", Long.toString(pointId),
                            "agentUserId", Long.toString(agentUserId),
                            "authorizationStatus", "ACTIVE",
                            "occurredAt", Instant.now().toString()));
            ImViews.ReceptionAgentView view = loadAgentView(conn, pointId, agentUserId);
            saveCommand(conn, actor.userId(), req.clientMutationId(), "UPSERT_RECEPTION_AGENT", hash,
                    codec.toJson(view));
            return view;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "upsert agent failed");
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public Map<String, Object> revokeAgent(ImActor actor, String pointIdStr, String agentUserIdStr,
                                           String clientMutationId) {
        requireMutation(clientMutationId);
        long pointId = parseId("receptionPointId", pointIdStr);
        long agentUserId = parseId("agentUserId", agentUserIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            AgentRow manager = requireAgent(conn, pointId, actor.userId());
            if (!manager.role.canManageAgents()) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "SUPERVISOR/ADMIN required");
            }
            String hash = ImIdempotencyRules.payloadHash(pointId + ":" + agentUserId + ":REVOKE");
            String replay = replayCommand(conn, actor.userId(), clientMutationId, hash);
            if (replay != null) {
                @SuppressWarnings("unchecked")
                Map<String, Object> mapped = codec.mapper().readValue(replay, Map.class);
                return mapped;
            }
            AgentRow target = findAgent(conn, pointId, agentUserId);
            if (target == null) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "agent not found");
            }
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE im_reception_agent
                    SET authorization_status='REVOKED', status='OFFLINE', state_version=state_version+1,
                        updated_at=CURRENT_TIMESTAMP(3)
                    WHERE reception_point_id=? AND user_id=?
                    """)) {
                ps.setLong(1, pointId);
                ps.setLong(2, agentUserId);
                ps.executeUpdate();
            }
            // 先收集再释放，避免在未关闭的 ResultSet 上嵌套写操作
            List<PendingRelease> toRelease = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT session_id, state_version, room_id, status, visitor_user_id FROM im_reception_session
                    WHERE reception_point_id=? AND assigned_agent_id=? AND status IN ('ASSIGNED','ACTIVE','PAUSED')
                    FOR UPDATE
                    """)) {
                ps.setLong(1, pointId);
                ps.setLong(2, agentUserId);
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        toRelease.add(new PendingRelease(
                                rs.getLong(1), rs.getLong(2), rs.getLong(3),
                                ReceptionSessionStatus.require(rs.getString(4)), rs.getLong(5)));
                    }
                }
            }
            for (PendingRelease row : toRelease) {
                releaseToWaiting(conn, row.sessionId(), row.roomId(), pointId, agentUserId, row.version(),
                        row.fromStatus(), actor.userId(), row.visitorUserId(),
                        "agent revoked", clientMutationId, true);
            }
            writeAudit(conn, null, pointId, actor.userId(), "AGENT_REVOKED", null, null,
                    null, null, clientMutationId);
            ImEventWriter.writeUser(conn, codec, agentUserId, ImEventType.RECEPTION_AGENT_STATUS_CHANGED,
                    Long.toString(pointId), null,
                    Map.of("receptionPointId", Long.toString(pointId),
                            "agentUserId", Long.toString(agentUserId),
                            "authorizationStatus", "REVOKED",
                            "occurredAt", Instant.now().toString()));
            Map<String, Object> result = Map.of(
                    "receptionPointId", Long.toString(pointId),
                    "agentUserId", Long.toString(agentUserId),
                    "authorizationStatus", "REVOKED");
            saveCommand(conn, actor.userId(), clientMutationId, "REVOKE_RECEPTION_AGENT", hash,
                    codec.toJson(result));
            return result;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    "revoke agent failed: " + ex.getMessage());
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionSessionView createSession(ImActor actor, ImRequests.CreateReceptionSession req) {
        requireMutation(req == null ? null : req.clientMutationId());
        long pointId = parseId("receptionPointId", req.receptionPointId());
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req));
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.ReceptionSessionView.class);
            }
            PointRow point = lockPoint(conn, pointId);
            if (!"OPEN".equals(point.status)) {
                throw new ImProtocolException(ImErrorCode.RECEPTION_CLOSED, "reception point not open");
            }
            int waiting = countByStatus(conn, pointId, "WAITING") + countByStatus(conn, pointId, "NEW");
            if (waiting >= point.queueLimit) {
                throw new ImProtocolException(ImErrorCode.QUEUE_FULL, "queue full");
            }
            Timestamp now = Timestamp.from(Instant.now());
            long roomId;
            try (PreparedStatement ps = conn.prepareStatement(
                    "INSERT INTO dev_sphere_room(type, last_message_seq, last_event_seq, room_status, active_time) "
                            + "VALUES (?,?,0,'ACTIVE',?)",
                    PreparedStatement.RETURN_GENERATED_KEYS)) {
                ps.setInt(1, ROOM_TYPE_RECEPTION);
                ps.setLong(2, 0);
                ps.setTimestamp(3, now);
                ps.executeUpdate();
                roomId = generatedId(ps);
            }
            insertMember(conn, actor.userId(), roomId);
            long sessionId = ImIdGenerator.nextEventId();
            int priority = req.priority() == null ? 0 : req.priority();
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO im_reception_session
                    (session_id, reception_point_id, visitor_user_id, room_id, status, priority,
                     state_version, subject, metadata_json, queue_entered_at, last_activity_at, created_at, updated_at)
                    VALUES (?,?,?,?,?,?,1,?,?,?,?,?,?)
                    """)) {
                ps.setLong(1, sessionId);
                ps.setLong(2, pointId);
                ps.setLong(3, actor.userId());
                ps.setLong(4, roomId);
                ps.setString(5, ReceptionSessionStatus.WAITING.name());
                ps.setInt(6, priority);
                ps.setString(7, trimNullable(req.subject(), 256));
                ps.setString(8, req.metadata());
                ps.setTimestamp(9, now);
                ps.setTimestamp(10, now);
                ps.setTimestamp(11, now);
                ps.setTimestamp(12, now);
                ps.executeUpdate();
            }
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO im_reception_session_active(reception_point_id, visitor_user_id, session_id)
                    VALUES (?,?,?)
                    """)) {
                ps.setLong(1, pointId);
                ps.setLong(2, actor.userId());
                ps.setLong(3, sessionId);
                try {
                    ps.executeUpdate();
                } catch (SQLIntegrityConstraintViolationException dup) {
                    throw new ImProtocolException(ImErrorCode.SESSION_STATE_CONFLICT,
                            "visitor already has an active reception session");
                }
            }
            writeAudit(conn, sessionId, pointId, actor.userId(), "SESSION_CREATED", null,
                    ReceptionSessionStatus.WAITING.name(), null, null, req.clientMutationId());
            Map<String, Object> body = sessionEventBody(sessionId, roomId, pointId, actor.userId(),
                    ReceptionSessionStatus.WAITING.name(), 1, actor.userId());
            ImEventWriter.writeRoom(conn, codec, roomId, ImEventType.RECEPTION_SESSION_CREATED,
                    Long.toString(sessionId), 1, body);
            ImEventWriter.writeRoom(conn, codec, roomId, ImEventType.RECEPTION_SESSION_QUEUED,
                    Long.toString(sessionId), 1, body);
            ImEventWriter.writeUser(conn, codec, actor.userId(), ImEventType.RECEPTION_SESSION_QUEUED,
                    Long.toString(sessionId), 1, body);
            ImEventWriter.writeRoom(conn, codec, roomId, ImEventType.MEMBERSHIP_CHANGED,
                    Long.toString(roomId), 1,
                    Map.of("action", "CREATE", "roomType", "RECEPTION",
                            "memberUserIds", List.of(actor.userIdString())));
            ImEventWriter.writeUser(conn, codec, actor.userId(), ImEventType.CONVERSATION_UPDATED,
                    Long.toString(roomId), null,
                    Map.of("roomId", Long.toString(roomId), "action", "RECEPTION_CREATED"));
            notifyAgents(conn, pointId, ImEventType.RECEPTION_QUEUE_UPDATED,
                    Map.of("receptionPointId", Long.toString(pointId),
                            "sessionId", Long.toString(sessionId),
                            "status", ReceptionSessionStatus.WAITING.name(),
                            "occurredAt", Instant.now().toString()));
            ImViews.ReceptionSessionView view = loadSessionView(conn, sessionId, true);
            saveCommand(conn, actor.userId(), req.clientMutationId(), "CREATE_RECEPTION_SESSION", hash,
                    codec.toJson(view));
            return view;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    "create session failed: " + ex.getMessage());
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionSessionView claim(ImActor actor, String sessionIdStr,
                                              ImRequests.ReceptionSessionAction req) {
        requireMutation(req == null ? null : req.clientMutationId());
        long sessionId = parseId("sessionId", sessionIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req) + ":CLAIM:" + sessionId);
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.ReceptionSessionView.class);
            }
            SessionRow session = lockSession(conn, sessionId);
            AgentRow agent = requireAgent(conn, session.pointId, actor.userId());
            if (!agent.status.canClaim()) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "agent cannot claim in status "
                        + agent.status);
            }
            if (!session.status.isAssignable()) {
                throw new ImProtocolException(ImErrorCode.SESSION_STATE_CONFLICT,
                        "session not claimable: " + session.status);
            }
            assertExpectedVersion(req.expectedVersion(), session.stateVersion);
            session.status.requireTransition(ReceptionSessionStatus.ASSIGNED);
            PointRow point = lockPoint(conn, session.pointId);
            Timestamp now = Timestamp.from(Instant.now());
            int updated = updateSessionStatus(conn, sessionId, session.stateVersion,
                    ReceptionSessionStatus.ASSIGNED.name(), actor.userId(), now, now, null);
            if (updated != 1) {
                throw new ImProtocolException(ImErrorCode.SESSION_VERSION_CONFLICT, "claim lost race");
            }
            claimAgentSlot(conn, session.pointId, actor.userId(), point.agentConcurrencyLimit);
            insertMember(conn, actor.userId(), session.roomId);
            writeAudit(conn, sessionId, session.pointId, actor.userId(), "SESSION_CLAIMED",
                    session.status.name(), ReceptionSessionStatus.ASSIGNED.name(),
                    req.reason(), null, req.clientMutationId());
            Map<String, Object> body = sessionEventBody(sessionId, session.roomId, session.pointId,
                    session.visitorUserId, ReceptionSessionStatus.ASSIGNED.name(),
                    session.stateVersion + 1, actor.userId());
            ImEventWriter.writeRoom(conn, codec, session.roomId, ImEventType.RECEPTION_SESSION_ASSIGNED,
                    Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            ImEventWriter.writeUser(conn, codec, session.visitorUserId, ImEventType.RECEPTION_SESSION_ASSIGNED,
                    Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            ImEventWriter.writeUser(conn, codec, actor.userId(), ImEventType.RECEPTION_SESSION_ASSIGNED,
                    Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            ImEventWriter.writeRoom(conn, codec, session.roomId, ImEventType.MEMBERSHIP_CHANGED,
                    Long.toString(session.roomId), null,
                    Map.of("action", "JOINED", "memberUserIds", List.of(actor.userIdString())));
            notifyAgents(conn, session.pointId, ImEventType.RECEPTION_QUEUE_UPDATED,
                    Map.of("receptionPointId", Long.toString(session.pointId),
                            "sessionId", Long.toString(sessionId),
                            "status", ReceptionSessionStatus.ASSIGNED.name(),
                            "occurredAt", Instant.now().toString()));
            ImViews.ReceptionSessionView view = loadSessionView(conn, sessionId, false);
            saveCommand(conn, actor.userId(), req.clientMutationId(), "CLAIM_RECEPTION_SESSION", hash,
                    codec.toJson(view));
            return view;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    "claim failed: " + ex.getMessage());
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionSessionView release(ImActor actor, String sessionIdStr,
                                                ImRequests.ReceptionSessionAction req) {
        return transitionOwnedOrForced(actor, sessionIdStr, req, "RELEASE",
                ReceptionSessionStatus.WAITING, ImEventType.RECEPTION_SESSION_RELEASED, true);
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionSessionView pause(ImActor actor, String sessionIdStr,
                                              ImRequests.ReceptionSessionAction req) {
        return transitionOwnedOrForced(actor, sessionIdStr, req, "PAUSE",
                ReceptionSessionStatus.PAUSED, ImEventType.RECEPTION_SESSION_PAUSED, false);
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionSessionView resume(ImActor actor, String sessionIdStr,
                                               ImRequests.ReceptionSessionAction req) {
        return transitionOwnedOrForced(actor, sessionIdStr, req, "RESUME",
                ReceptionSessionStatus.ACTIVE, ImEventType.RECEPTION_SESSION_RESUMED, false);
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionSessionView close(ImActor actor, String sessionIdStr,
                                              ImRequests.ReceptionSessionAction req) {
        requireMutation(req == null ? null : req.clientMutationId());
        long sessionId = parseId("sessionId", sessionIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req) + ":CLOSE:" + sessionId);
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.ReceptionSessionView.class);
            }
            SessionRow session = lockSession(conn, sessionId);
            boolean visitor = session.visitorUserId == actor.userId();
            AgentRow agent = findAgent(conn, session.pointId, actor.userId());
            boolean assigned = session.assignedAgentId != null && session.assignedAgentId == actor.userId();
            boolean supervisor = agent != null
                    && "ACTIVE".equals(agent.authorizationStatus)
                    && agent.role.canForceAssign();
            if (!visitor && !assigned && !supervisor) {
                throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "not allowed to close");
            }
            if (session.status == ReceptionSessionStatus.CLOSED) {
                throw new ImProtocolException(ImErrorCode.SESSION_STATE_CONFLICT, "already closed");
            }
            assertExpectedVersion(req.expectedVersion(), session.stateVersion);
            session.status.requireTransition(ReceptionSessionStatus.CLOSED);
            Timestamp now = Timestamp.from(Instant.now());
            Long previousAgent = session.assignedAgentId;
            int updated = updateSessionClosed(conn, sessionId, session.stateVersion, now);
            if (updated != 1) {
                throw new ImProtocolException(ImErrorCode.SESSION_VERSION_CONFLICT, "close lost race");
            }
            if (previousAgent != null && session.status.countsTowardAgentLoad()) {
                bumpAgentLoad(conn, session.pointId, previousAgent, -1);
            }
            clearActive(conn, session.pointId, session.visitorUserId);
            writeAudit(conn, sessionId, session.pointId, actor.userId(), "SESSION_CLOSED",
                    session.status.name(), ReceptionSessionStatus.CLOSED.name(),
                    req.reason(), null, req.clientMutationId());
            Map<String, Object> body = sessionEventBody(sessionId, session.roomId, session.pointId,
                    session.visitorUserId, ReceptionSessionStatus.CLOSED.name(),
                    session.stateVersion + 1, actor.userId());
            ImEventWriter.writeRoom(conn, codec, session.roomId, ImEventType.RECEPTION_SESSION_CLOSED,
                    Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            ImEventWriter.writeUser(conn, codec, session.visitorUserId, ImEventType.RECEPTION_SESSION_CLOSED,
                    Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            if (previousAgent != null) {
                ImEventWriter.writeUser(conn, codec, previousAgent, ImEventType.RECEPTION_SESSION_CLOSED,
                        Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            }
            ImViews.ReceptionSessionView view = loadSessionView(conn, sessionId, false);
            saveCommand(conn, actor.userId(), req.clientMutationId(), "CLOSE_RECEPTION_SESSION", hash,
                    codec.toJson(view));
            return view;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    "close failed: " + ex.getMessage());
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionSessionView reopen(ImActor actor, String sessionIdStr,
                                               ImRequests.ReceptionSessionAction req) {
        requireMutation(req == null ? null : req.clientMutationId());
        long sessionId = parseId("sessionId", sessionIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req) + ":REOPEN:" + sessionId);
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.ReceptionSessionView.class);
            }
            SessionRow session = lockSession(conn, sessionId);
            if (session.visitorUserId != actor.userId()) {
                AgentRow agent = requireAgent(conn, session.pointId, actor.userId());
                if (!agent.role.canForceAssign()) {
                    throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "reopen not allowed");
                }
            }
            if (session.status != ReceptionSessionStatus.CLOSED) {
                throw new ImProtocolException(ImErrorCode.SESSION_STATE_CONFLICT, "only CLOSED can reopen");
            }
            assertExpectedVersion(req.expectedVersion(), session.stateVersion);
            PointRow point = lockPoint(conn, session.pointId);
            if (!"OPEN".equals(point.status)) {
                throw new ImProtocolException(ImErrorCode.RECEPTION_CLOSED, "reception point not open");
            }
            int waiting = countByStatus(conn, session.pointId, "WAITING")
                    + countByStatus(conn, session.pointId, "NEW");
            if (waiting >= point.queueLimit) {
                throw new ImProtocolException(ImErrorCode.QUEUE_FULL, "queue full");
            }
            session.status.requireTransition(ReceptionSessionStatus.WAITING);
            Timestamp now = Timestamp.from(Instant.now());
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE im_reception_session
                    SET status='WAITING', assigned_agent_id=NULL, state_version=state_version+1,
                        queue_entered_at=?, assigned_at=NULL, closed_at=NULL, last_activity_at=?,
                        updated_at=?
                    WHERE session_id=? AND state_version=?
                    """)) {
                ps.setTimestamp(1, now);
                ps.setTimestamp(2, now);
                ps.setTimestamp(3, now);
                ps.setLong(4, sessionId);
                ps.setLong(5, session.stateVersion);
                if (ps.executeUpdate() != 1) {
                    throw new ImProtocolException(ImErrorCode.SESSION_VERSION_CONFLICT, "reopen lost race");
                }
            }
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO im_reception_session_active(reception_point_id, visitor_user_id, session_id)
                    VALUES (?,?,?)
                    """)) {
                ps.setLong(1, session.pointId);
                ps.setLong(2, session.visitorUserId);
                ps.setLong(3, sessionId);
                try {
                    ps.executeUpdate();
                } catch (SQLIntegrityConstraintViolationException dup) {
                    throw new ImProtocolException(ImErrorCode.SESSION_STATE_CONFLICT,
                            "visitor already has an active reception session");
                }
            }
            writeAudit(conn, sessionId, session.pointId, actor.userId(), "SESSION_REOPENED",
                    ReceptionSessionStatus.CLOSED.name(), ReceptionSessionStatus.WAITING.name(),
                    req.reason(), null, req.clientMutationId());
            Map<String, Object> body = sessionEventBody(sessionId, session.roomId, session.pointId,
                    session.visitorUserId, ReceptionSessionStatus.WAITING.name(),
                    session.stateVersion + 1, actor.userId());
            ImEventWriter.writeRoom(conn, codec, session.roomId, ImEventType.RECEPTION_SESSION_REOPENED,
                    Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            ImEventWriter.writeUser(conn, codec, session.visitorUserId, ImEventType.RECEPTION_SESSION_REOPENED,
                    Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            notifyAgents(conn, session.pointId, ImEventType.RECEPTION_QUEUE_UPDATED, body);
            ImViews.ReceptionSessionView view = loadSessionView(conn, sessionId, true);
            saveCommand(conn, actor.userId(), req.clientMutationId(), "REOPEN_RECEPTION_SESSION", hash,
                    codec.toJson(view));
            return view;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    "reopen failed: " + ex.getMessage());
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionSessionView assign(ImActor actor, String sessionIdStr,
                                               ImRequests.ReceptionSessionAction req) {
        requireMutation(req == null ? null : req.clientMutationId());
        if (req.targetAgentUserId() == null || req.targetAgentUserId().isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "targetAgentUserId required");
        }
        long sessionId = parseId("sessionId", sessionIdStr);
        long targetAgentId = parseId("targetAgentUserId", req.targetAgentUserId());
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req) + ":ASSIGN:" + sessionId);
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.ReceptionSessionView.class);
            }
            SessionRow session = lockSession(conn, sessionId);
            AgentRow supervisor = requireAgent(conn, session.pointId, actor.userId());
            if (!supervisor.role.canForceAssign()) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "SUPERVISOR/ADMIN required");
            }
            AgentRow target = requireAgent(conn, session.pointId, targetAgentId);
            if (!target.status.canClaim()) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "target agent unavailable");
            }
            assertExpectedVersion(req.expectedVersion(), session.stateVersion);
            ReceptionSessionStatus from = session.status;
            if (from == ReceptionSessionStatus.CLOSED || from == ReceptionSessionStatus.EXPIRED) {
                throw new ImProtocolException(ImErrorCode.SESSION_STATE_CONFLICT, "cannot assign closed session");
            }
            from.requireTransition(ReceptionSessionStatus.ASSIGNED);
            PointRow point = lockPoint(conn, session.pointId);
            Long previous = session.assignedAgentId;
            if (previous != null && previous != targetAgentId && from.countsTowardAgentLoad()) {
                bumpAgentLoad(conn, session.pointId, previous, -1);
                removeMember(conn, previous, session.roomId);
            }
            Timestamp now = Timestamp.from(Instant.now());
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE im_reception_session
                    SET status='ASSIGNED', assigned_agent_id=?, state_version=state_version+1,
                        assigned_at=?, last_activity_at=?, updated_at=?
                    WHERE session_id=? AND state_version=?
                    """)) {
                ps.setLong(1, targetAgentId);
                ps.setTimestamp(2, now);
                ps.setTimestamp(3, now);
                ps.setTimestamp(4, now);
                ps.setLong(5, sessionId);
                ps.setLong(6, session.stateVersion);
                if (ps.executeUpdate() != 1) {
                    throw new ImProtocolException(ImErrorCode.SESSION_VERSION_CONFLICT, "assign lost race");
                }
            }
            if (previous == null || previous != targetAgentId) {
                claimAgentSlot(conn, session.pointId, targetAgentId, point.agentConcurrencyLimit);
            }
            insertMember(conn, targetAgentId, session.roomId);
            writeAudit(conn, sessionId, session.pointId, actor.userId(), "SESSION_ASSIGNED",
                    from.name(), ReceptionSessionStatus.ASSIGNED.name(),
                    req.reason(), null, req.clientMutationId());
            Map<String, Object> body = sessionEventBody(sessionId, session.roomId, session.pointId,
                    session.visitorUserId, ReceptionSessionStatus.ASSIGNED.name(),
                    session.stateVersion + 1, actor.userId());
            body.put("assignedAgentUserId", Long.toString(targetAgentId));
            ImEventType type = previous == null ? ImEventType.RECEPTION_SESSION_ASSIGNED
                    : ImEventType.RECEPTION_SESSION_TRANSFERRED;
            ImEventWriter.writeRoom(conn, codec, session.roomId, type,
                    Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            ImEventWriter.writeUser(conn, codec, session.visitorUserId, type,
                    Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            ImEventWriter.writeUser(conn, codec, targetAgentId, type,
                    Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            ImViews.ReceptionSessionView view = loadSessionView(conn, sessionId, false);
            saveCommand(conn, actor.userId(), req.clientMutationId(), "ASSIGN_RECEPTION_SESSION", hash,
                    codec.toJson(view));
            return view;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    "assign failed: " + ex.getMessage());
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ReceptionAgentView updateMyStatus(ImActor actor, ImRequests.UpdateReceptionAgentStatus req,
                                                     Long receptionPointId) {
        requireMutation(req == null ? null : req.clientMutationId());
        ReceptionAgentStatus status = ReceptionAgentStatus.require(req.status());
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req) + ":" + receptionPointId);
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.ReceptionAgentView.class);
            }
            List<AgentRow> agents = listActiveAgentsForUser(conn, actor.userId(), receptionPointId);
            if (agents.isEmpty()) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "not an authorized agent");
            }
            ImViews.ReceptionAgentView last = null;
            for (AgentRow agent : agents) {
                try (PreparedStatement ps = conn.prepareStatement("""
                        UPDATE im_reception_agent
                        SET status=?, state_version=state_version+1, updated_at=CURRENT_TIMESTAMP(3)
                        WHERE reception_point_id=? AND user_id=? AND authorization_status='ACTIVE'
                        """)) {
                    ps.setString(1, status.name());
                    ps.setLong(2, agent.pointId);
                    ps.setLong(3, actor.userId());
                    ps.executeUpdate();
                }
                writeAudit(conn, null, agent.pointId, actor.userId(), "AGENT_STATUS_CHANGED",
                        agent.status.name(), status.name(), null, null, req.clientMutationId());
                ImEventWriter.writeUser(conn, codec, actor.userId(), ImEventType.RECEPTION_AGENT_STATUS_CHANGED,
                        Long.toString(agent.pointId), null,
                        Map.of("receptionPointId", Long.toString(agent.pointId),
                                "agentUserId", actor.userIdString(),
                                "status", status.name(),
                                "occurredAt", Instant.now().toString()));
                last = loadAgentView(conn, agent.pointId, actor.userId());
            }
            saveCommand(conn, actor.userId(), req.clientMutationId(), "UPDATE_AGENT_STATUS", hash,
                    codec.toJson(last));
            return last;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "update agent status failed");
        }
    }

    private ImViews.ReceptionSessionView transitionOwnedOrForced(
            ImActor actor, String sessionIdStr, ImRequests.ReceptionSessionAction req,
            String action, ReceptionSessionStatus to, ImEventType eventType, boolean releaseLoad) {
        requireMutation(req == null ? null : req.clientMutationId());
        long sessionId = parseId("sessionId", sessionIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req) + ":" + action + ":" + sessionId);
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.ReceptionSessionView.class);
            }
            SessionRow session = lockSession(conn, sessionId);
            AgentRow agent = requireAgent(conn, session.pointId, actor.userId());
            boolean owner = session.assignedAgentId != null && session.assignedAgentId == actor.userId();
            if (!owner && !agent.role.canForceAssign()) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "not session owner");
            }
            assertExpectedVersion(req.expectedVersion(), session.stateVersion);
            session.status.requireTransition(to);
            if (to == ReceptionSessionStatus.WAITING) {
                releaseToWaiting(conn, sessionId, session.roomId, session.pointId,
                        session.assignedAgentId, session.stateVersion, session.status,
                        actor.userId(), session.visitorUserId, req.reason(), req.clientMutationId(),
                        releaseLoad);
            } else {
                Timestamp now = Timestamp.from(Instant.now());
                try (PreparedStatement ps = conn.prepareStatement("""
                        UPDATE im_reception_session
                        SET status=?, state_version=state_version+1, last_activity_at=?, updated_at=?
                        WHERE session_id=? AND state_version=?
                        """)) {
                    ps.setString(1, to.name());
                    ps.setTimestamp(2, now);
                    ps.setTimestamp(3, now);
                    ps.setLong(4, sessionId);
                    ps.setLong(5, session.stateVersion);
                    if (ps.executeUpdate() != 1) {
                        throw new ImProtocolException(ImErrorCode.SESSION_VERSION_CONFLICT,
                                action + " lost race");
                    }
                }
                writeAudit(conn, sessionId, session.pointId, actor.userId(), "SESSION_" + action,
                        session.status.name(), to.name(), req.reason(), null, req.clientMutationId());
                Map<String, Object> body = sessionEventBody(sessionId, session.roomId, session.pointId,
                        session.visitorUserId, to.name(), session.stateVersion + 1, actor.userId());
                ImEventWriter.writeRoom(conn, codec, session.roomId, eventType,
                        Long.toString(sessionId), (int) (session.stateVersion + 1), body);
                ImEventWriter.writeUser(conn, codec, session.visitorUserId, eventType,
                        Long.toString(sessionId), (int) (session.stateVersion + 1), body);
            }
            ImViews.ReceptionSessionView view = loadSessionView(conn, sessionId, to == ReceptionSessionStatus.WAITING);
            saveCommand(conn, actor.userId(), req.clientMutationId(), action + "_RECEPTION_SESSION", hash,
                    codec.toJson(view));
            return view;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    action.toLowerCase() + " failed: " + ex.getMessage());
        }
    }

    private void releaseToWaiting(Connection conn, long sessionId, long roomId, long pointId,
                                  Long agentUserId, long version, ReceptionSessionStatus from,
                                  long actorUserId, long visitorUserId, String reason, String mutationId,
                                  boolean releaseLoad) throws SQLException {
        from.requireTransition(ReceptionSessionStatus.WAITING);
        Timestamp now = Timestamp.from(Instant.now());
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_reception_session
                SET status='WAITING', assigned_agent_id=NULL, state_version=state_version+1,
                    queue_entered_at=?, assigned_at=NULL, last_activity_at=?, updated_at=?
                WHERE session_id=? AND state_version=?
                """)) {
            ps.setTimestamp(1, now);
            ps.setTimestamp(2, now);
            ps.setTimestamp(3, now);
            ps.setLong(4, sessionId);
            ps.setLong(5, version);
            if (ps.executeUpdate() != 1) {
                throw new ImProtocolException(ImErrorCode.SESSION_VERSION_CONFLICT, "release lost race");
            }
        }
        if (releaseLoad && agentUserId != null && from.countsTowardAgentLoad()) {
            bumpAgentLoad(conn, pointId, agentUserId, -1);
            removeMember(conn, agentUserId, roomId);
        }
        writeAudit(conn, sessionId, pointId, actorUserId, "SESSION_RELEASED",
                from.name(), ReceptionSessionStatus.WAITING.name(), reason, null, mutationId);
        Map<String, Object> body = sessionEventBody(sessionId, roomId, pointId, visitorUserId,
                ReceptionSessionStatus.WAITING.name(), version + 1, actorUserId);
        ImEventWriter.writeRoom(conn, codec, roomId, ImEventType.RECEPTION_SESSION_RELEASED,
                Long.toString(sessionId), (int) (version + 1), body);
        if (visitorUserId > 0) {
            ImEventWriter.writeUser(conn, codec, visitorUserId, ImEventType.RECEPTION_SESSION_RELEASED,
                    Long.toString(sessionId), (int) (version + 1), body);
        }
        notifyAgents(conn, pointId, ImEventType.RECEPTION_QUEUE_UPDATED, body);
    }

    // ---- helpers ----

    private static void requireMutation(String mutationId) {
        if (mutationId == null || mutationId.isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "clientMutationId required");
        }
    }

    private static long parseId(String name, String value) {
        return ImIdRules.toLongOrNull(ImIdRules.requireDecimalId(name, value));
    }

    private static void assertExpectedVersion(String expected, long actual) {
        if (expected == null || expected.isBlank()) {
            return;
        }
        long exp = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("expectedVersion", expected));
        if (exp != actual) {
            throw new ImProtocolException(ImErrorCode.SESSION_VERSION_CONFLICT,
                    "expectedVersion mismatch");
        }
    }

    private void insertAgent(Connection conn, long pointId, long userId, ReceptionAgentRole role, int capacity)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_reception_agent
                (reception_point_id, user_id, role, status, capacity, active_assignments,
                 authorization_status, state_version)
                VALUES (?,?,?,?,?,0,'ACTIVE',1)
                """)) {
            ps.setLong(1, pointId);
            ps.setLong(2, userId);
            ps.setString(3, role.name());
            ps.setString(4, ReceptionAgentStatus.AVAILABLE.name());
            ps.setInt(5, capacity);
            ps.executeUpdate();
        }
    }

    private void insertMember(Connection conn, long userId, long roomId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT membership_status FROM dev_sphere_user_room_relate WHERE user_id=? AND room_id=? LIMIT 1")) {
            ps.setLong(1, userId);
            ps.setLong(2, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                if (rs.next()) {
                    try (PreparedStatement up = conn.prepareStatement("""
                            UPDATE dev_sphere_user_room_relate
                            SET membership_status='ACTIVE', membership_version=COALESCE(membership_version,1)+1
                            WHERE user_id=? AND room_id=?
                            """)) {
                        up.setLong(1, userId);
                        up.setLong(2, roomId);
                        up.executeUpdate();
                    }
                    return;
                }
            }
        }
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO dev_sphere_user_room_relate(user_id, room_id, membership_status)
                VALUES (?,?,'ACTIVE')
                """)) {
            ps.setLong(1, userId);
            ps.setLong(2, roomId);
            ps.executeUpdate();
        }
    }

    private void removeMember(Connection conn, long userId, long roomId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE dev_sphere_user_room_relate
                SET membership_status='REMOVED', membership_version=COALESCE(membership_version,1)+1
                WHERE user_id=? AND room_id=?
                """)) {
            ps.setLong(1, userId);
            ps.setLong(2, roomId);
            ps.executeUpdate();
        }
        ImEventWriter.writeUser(conn, codec, userId, ImEventType.MEMBERSHIP_CHANGED,
                Long.toString(roomId), null,
                Map.of("roomId", Long.toString(roomId), "action", "REMOVED"));
        ImEventWriter.writeRoom(conn, codec, roomId, ImEventType.MEMBERSHIP_CHANGED,
                Long.toString(roomId), null,
                Map.of("action", "REMOVED", "memberUserIds", List.of(Long.toString(userId))));
    }

    private void bumpAgentLoad(Connection conn, long pointId, long userId, int delta) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_reception_agent
                SET active_assignments=GREATEST(0, active_assignments + ?),
                    state_version=state_version+1, updated_at=CURRENT_TIMESTAMP(3)
                WHERE reception_point_id=? AND user_id=?
                """)) {
            ps.setInt(1, delta);
            ps.setLong(2, pointId);
            ps.setLong(3, userId);
            ps.executeUpdate();
        }
    }

    /** 条件占用坐席容量，防止并发突破 capacity / 接待点并发上限。 */
    private void claimAgentSlot(Connection conn, long pointId, long userId, int pointConcurrencyLimit)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_reception_agent
                SET active_assignments=active_assignments+1,
                    state_version=state_version+1, updated_at=CURRENT_TIMESTAMP(3)
                WHERE reception_point_id=? AND user_id=? AND authorization_status='ACTIVE'
                  AND active_assignments < capacity
                  AND active_assignments < ?
                """)) {
            ps.setLong(1, pointId);
            ps.setLong(2, userId);
            ps.setInt(3, Math.max(1, pointConcurrencyLimit));
            if (ps.executeUpdate() != 1) {
                throw new ImProtocolException(ImErrorCode.AGENT_CAPACITY_EXCEEDED, "agent capacity exceeded");
            }
        }
    }

    private void requireCanCreatePoint(Connection conn, long userId) throws SQLException {
        if (bootstrapAdminUserIds.contains(userId) || isExistingAdmin(conn, userId)) {
            return;
        }
        // 未配置 bootstrap 名单时，仅允许冷启动创建第一个接待点
        if (bootstrapAdminUserIds.isEmpty() && countPoints(conn) == 0) {
            return;
        }
        throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED,
                "ADMIN required to create reception point");
    }

    private boolean isExistingAdmin(Connection conn, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT 1 FROM im_reception_agent
                WHERE user_id=? AND role='ADMIN' AND authorization_status='ACTIVE' LIMIT 1
                """)) {
            ps.setLong(1, userId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next();
            }
        }
    }

    private int countPoints(Connection conn) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("SELECT COUNT(*) FROM im_reception_point");
             ResultSet rs = ps.executeQuery()) {
            rs.next();
            return rs.getInt(1);
        }
    }

    private static Set<Long> parseAdminUserIds(String raw) {
        if (raw == null || raw.isBlank()) {
            return Set.of();
        }
        return Arrays.stream(raw.split(","))
                .map(String::trim)
                .filter(s -> !s.isEmpty())
                .map(Long::valueOf)
                .collect(Collectors.toCollection(LinkedHashSet::new));
    }

    private int updateSessionStatus(Connection conn, long sessionId, long version, String status,
                                    long agentId, Timestamp assignedAt, Timestamp activityAt,
                                    Timestamp closedAt) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_reception_session
                SET status=?, assigned_agent_id=?, state_version=state_version+1,
                    assigned_at=?, last_activity_at=?, closed_at=?, updated_at=?
                WHERE session_id=? AND state_version=?
                """)) {
            ps.setString(1, status);
            ps.setLong(2, agentId);
            ps.setTimestamp(3, assignedAt);
            ps.setTimestamp(4, activityAt);
            if (closedAt == null) {
                ps.setNull(5, Types.TIMESTAMP);
            } else {
                ps.setTimestamp(5, closedAt);
            }
            ps.setTimestamp(6, activityAt);
            ps.setLong(7, sessionId);
            ps.setLong(8, version);
            return ps.executeUpdate();
        }
    }

    private int updateSessionClosed(Connection conn, long sessionId, long version, Timestamp now)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_reception_session
                SET status='CLOSED', state_version=state_version+1, closed_at=?, last_activity_at=?, updated_at=?
                WHERE session_id=? AND state_version=?
                """)) {
            ps.setTimestamp(1, now);
            ps.setTimestamp(2, now);
            ps.setTimestamp(3, now);
            ps.setLong(4, sessionId);
            ps.setLong(5, version);
            return ps.executeUpdate();
        }
    }

    private void clearActive(Connection conn, long pointId, long visitorId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                DELETE FROM im_reception_session_active
                WHERE reception_point_id=? AND visitor_user_id=?
                """)) {
            ps.setLong(1, pointId);
            ps.setLong(2, visitorId);
            ps.executeUpdate();
        }
    }

    private void writeAudit(Connection conn, Long sessionId, long pointId, long actorUserId, String action,
                            String from, String to, String reason, String requestId, String mutationId)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_reception_audit
                (session_id, reception_point_id, actor_user_id, action, from_status, to_status,
                 reason, request_id, client_mutation_id, created_at)
                VALUES (?,?,?,?,?,?,?,?,?,?)
                """)) {
            if (sessionId == null) {
                ps.setNull(1, Types.BIGINT);
            } else {
                ps.setLong(1, sessionId);
            }
            ps.setLong(2, pointId);
            ps.setLong(3, actorUserId);
            ps.setString(4, action);
            ps.setString(5, from);
            ps.setString(6, to);
            ps.setString(7, reason);
            ps.setString(8, requestId);
            ps.setString(9, mutationId);
            ps.setTimestamp(10, Timestamp.from(Instant.now()));
            ps.executeUpdate();
        }
    }

    private void notifyAgents(Connection conn, long pointId, ImEventType type, Map<String, Object> body)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT user_id FROM im_reception_agent
                WHERE reception_point_id=? AND authorization_status='ACTIVE'
                """)) {
            ps.setLong(1, pointId);
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    ImEventWriter.writeUser(conn, codec, rs.getLong(1), type,
                            Long.toString(pointId), null, body);
                }
            }
        }
    }

    private Map<String, Object> sessionEventBody(long sessionId, long roomId, long pointId, long visitorId,
                                                 String status, long stateVersion, long actorUserId) {
        Map<String, Object> body = new LinkedHashMap<>();
        body.put("sessionId", Long.toString(sessionId));
        body.put("roomId", Long.toString(roomId));
        body.put("receptionPointId", Long.toString(pointId));
        if (visitorId > 0) {
            body.put("visitorUserId", Long.toString(visitorId));
        }
        body.put("status", status);
        body.put("stateVersion", Long.toString(stateVersion));
        body.put("actorUserId", Long.toString(actorUserId));
        body.put("occurredAt", Instant.now().toString());
        return body;
    }

    private PointRow lockPoint(Connection conn, long pointId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT id, status, queue_limit, agent_concurrency_limit, config_version
                FROM im_reception_point WHERE id=? FOR UPDATE
                """)) {
            ps.setLong(1, pointId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    throw new ImProtocolException(ImErrorCode.RECEPTION_POINT_NOT_FOUND, "point not found");
                }
                return new PointRow(rs.getLong(1), rs.getString(2), rs.getInt(3), rs.getInt(4), rs.getLong(5));
            }
        }
    }

    private SessionRow lockSession(Connection conn, long sessionId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT session_id, reception_point_id, visitor_user_id, room_id, status, priority,
                       assigned_agent_id, state_version
                FROM im_reception_session WHERE session_id=? FOR UPDATE
                """)) {
            ps.setLong(1, sessionId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "session not found");
                }
                Long agent = rs.getObject(7) == null ? null : rs.getLong(7);
                return new SessionRow(rs.getLong(1), rs.getLong(2), rs.getLong(3), rs.getLong(4),
                        ReceptionSessionStatus.require(rs.getString(5)), rs.getInt(6), agent, rs.getLong(8));
            }
        }
    }

    private AgentRow requireAgent(Connection conn, long pointId, long userId) throws SQLException {
        AgentRow row = findAgent(conn, pointId, userId);
        if (row == null || !"ACTIVE".equals(row.authorizationStatus)) {
            throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "not an authorized agent");
        }
        return row;
    }

    private AgentRow findAgent(Connection conn, long pointId, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT reception_point_id, user_id, role, status, capacity, active_assignments,
                       authorization_status, state_version
                FROM im_reception_agent WHERE reception_point_id=? AND user_id=? LIMIT 1
                """)) {
            ps.setLong(1, pointId);
            ps.setLong(2, userId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                return new AgentRow(rs.getLong(1), rs.getLong(2), ReceptionAgentRole.require(rs.getString(3)),
                        ReceptionAgentStatus.require(rs.getString(4)), rs.getInt(5), rs.getInt(6),
                        rs.getString(7), rs.getLong(8));
            }
        }
    }

    private List<AgentRow> listActiveAgentsForUser(Connection conn, long userId, Long pointId)
            throws SQLException {
        String sql = pointId == null
                ? """
                SELECT reception_point_id, user_id, role, status, capacity, active_assignments,
                       authorization_status, state_version
                FROM im_reception_agent WHERE user_id=? AND authorization_status='ACTIVE'
                """
                : """
                SELECT reception_point_id, user_id, role, status, capacity, active_assignments,
                       authorization_status, state_version
                FROM im_reception_agent
                WHERE user_id=? AND authorization_status='ACTIVE' AND reception_point_id=?
                """;
        List<AgentRow> out = new ArrayList<>();
        try (PreparedStatement ps = conn.prepareStatement(sql)) {
            ps.setLong(1, userId);
            if (pointId != null) {
                ps.setLong(2, pointId);
            }
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    out.add(new AgentRow(rs.getLong(1), rs.getLong(2), ReceptionAgentRole.require(rs.getString(3)),
                            ReceptionAgentStatus.require(rs.getString(4)), rs.getInt(5), rs.getInt(6),
                            rs.getString(7), rs.getLong(8)));
                }
            }
        }
        return out;
    }

    private int countByStatus(Connection conn, long pointId, String status) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM im_reception_session WHERE reception_point_id=? AND status=?")) {
            ps.setLong(1, pointId);
            ps.setString(2, status);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getInt(1);
            }
        }
    }

    ImViews.ReceptionPointView loadPointView(Connection conn, long pointId, boolean withQueue)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT id, name, avatar, description, status, timezone, queue_limit, agent_concurrency_limit,
                       welcome_message, allowed_message_kinds, allow_attachments, config_version, updated_at
                FROM im_reception_point WHERE id=?
                """)) {
            ps.setLong(1, pointId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    throw new ImProtocolException(ImErrorCode.RECEPTION_POINT_NOT_FOUND, "point not found");
                }
                Integer queueLen = null;
                if (withQueue) {
                    queueLen = countByStatus(conn, pointId, "WAITING");
                }
                boolean accepting = "OPEN".equals(rs.getString("status"))
                        && (queueLen == null || queueLen < rs.getInt("queue_limit"));
                return new ImViews.ReceptionPointView(
                        Long.toString(rs.getLong("id")),
                        rs.getString("name"),
                        rs.getString("avatar"),
                        rs.getString("description"),
                        rs.getString("status"),
                        rs.getString("timezone"),
                        rs.getInt("queue_limit"),
                        rs.getInt("agent_concurrency_limit"),
                        rs.getString("welcome_message"),
                        rs.getString("allowed_message_kinds"),
                        rs.getBoolean("allow_attachments"),
                        rs.getLong("config_version"),
                        accepting,
                        queueLen,
                        rs.getTimestamp("updated_at").toInstant().toString());
            }
        }
    }

    ImViews.ReceptionSessionView loadSessionView(Connection conn, long sessionId, boolean withPosition)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT session_id, reception_point_id, visitor_user_id, room_id, status, priority,
                       assigned_agent_id, state_version, subject, queue_entered_at, assigned_at,
                       last_activity_at, closed_at, created_at
                FROM im_reception_session WHERE session_id=?
                """)) {
            ps.setLong(1, sessionId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "session not found");
                }
                Integer pos = null;
                if (withPosition && "WAITING".equals(rs.getString("status"))) {
                    pos = queuePosition(conn, rs.getLong("reception_point_id"), rs.getInt("priority"),
                            rs.getTimestamp("created_at").toInstant(), rs.getLong("session_id"));
                }
                Long agent = rs.getObject("assigned_agent_id") == null ? null : rs.getLong("assigned_agent_id");
                return new ImViews.ReceptionSessionView(
                        Long.toString(rs.getLong("session_id")),
                        Long.toString(rs.getLong("reception_point_id")),
                        Long.toString(rs.getLong("visitor_user_id")),
                        Long.toString(rs.getLong("room_id")),
                        rs.getString("status"),
                        rs.getInt("priority"),
                        agent == null ? null : Long.toString(agent),
                        Long.toString(rs.getLong("state_version")),
                        rs.getString("subject"),
                        pos,
                        ts(rs.getTimestamp("queue_entered_at")),
                        ts(rs.getTimestamp("assigned_at")),
                        ts(rs.getTimestamp("last_activity_at")),
                        ts(rs.getTimestamp("closed_at")),
                        ts(rs.getTimestamp("created_at")));
            }
        }
    }

    private int queuePosition(Connection conn, long pointId, int priority, Instant createdAt, long sessionId)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT COUNT(*) FROM im_reception_session
                WHERE reception_point_id=? AND status='WAITING'
                  AND (priority > ? OR (priority = ? AND created_at < ?)
                    OR (priority = ? AND created_at = ? AND session_id < ?))
                """)) {
            Timestamp created = Timestamp.from(createdAt);
            ps.setLong(1, pointId);
            ps.setInt(2, priority);
            ps.setInt(3, priority);
            ps.setTimestamp(4, created);
            ps.setInt(5, priority);
            ps.setTimestamp(6, created);
            ps.setLong(7, sessionId);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getInt(1) + 1;
            }
        }
    }

    ImViews.ReceptionAgentView loadAgentView(Connection conn, long pointId, long userId) throws SQLException {
        AgentRow row = findAgent(conn, pointId, userId);
        if (row == null) {
            throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "agent not found");
        }
        return new ImViews.ReceptionAgentView(
                Long.toString(pointId),
                Long.toString(userId),
                row.role.name(),
                row.status.name(),
                row.capacity,
                row.activeAssignments,
                row.authorizationStatus,
                Long.toString(row.stateVersion),
                Instant.now().toString());
    }

    private String replayCommand(Connection conn, long actorUserId, String mutationId, String hash)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT payload_hash, result_json FROM im_command
                WHERE actor_user_id=? AND client_mutation_id=? LIMIT 1
                """)) {
            ps.setLong(1, actorUserId);
            ps.setString(2, mutationId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                ImIdempotencyRules.assertSamePayloadOrConflict(rs.getString("payload_hash"), hash);
                return rs.getString("result_json");
            }
        }
    }

    private void saveCommand(Connection conn, long actorUserId, String mutationId, String action,
                             String hash, String resultJson) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_command(actor_user_id, client_mutation_id, action, payload_hash, result_json)
                VALUES (?,?,?,?,?)
                """)) {
            ps.setLong(1, actorUserId);
            ps.setString(2, mutationId);
            ps.setString(3, action);
            ps.setString(4, hash);
            ps.setString(5, resultJson);
            ps.executeUpdate();
        }
    }

    private static long generatedId(PreparedStatement ps) throws SQLException {
        try (ResultSet keys = ps.getGeneratedKeys()) {
            if (keys.next()) {
                return keys.getLong(1);
            }
        }
        throw new SQLException("no generated key");
    }

    private static String blankTo(String value, String fallback) {
        return value == null || value.isBlank() ? fallback : value;
    }

    private static String trim(String value, int max) {
        String v = value.trim();
        return v.length() > max ? v.substring(0, max) : v;
    }

    private static String trimNullable(String value, int max) {
        if (value == null) {
            return null;
        }
        return trim(value, max);
    }

    private static String ts(Timestamp t) {
        return t == null ? null : t.toInstant().toString();
    }

    private record PointRow(long id, String status, int queueLimit, int agentConcurrencyLimit, long configVersion) {
    }

    private record SessionRow(long sessionId, long pointId, long visitorUserId, long roomId,
                              ReceptionSessionStatus status, int priority, Long assignedAgentId, long stateVersion) {
    }

    private record AgentRow(long pointId, long userId, ReceptionAgentRole role, ReceptionAgentStatus status,
                            int capacity, int activeAssignments, String authorizationStatus, long stateVersion) {
    }

    private record PendingRelease(long sessionId, long version, long roomId,
                                  ReceptionSessionStatus fromStatus, long visitorUserId) {
    }
}
