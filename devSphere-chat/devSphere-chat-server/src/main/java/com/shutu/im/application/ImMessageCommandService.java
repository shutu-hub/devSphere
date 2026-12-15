package com.shutu.im.application;

import com.fasterxml.jackson.databind.ObjectMapper;
import com.fasterxml.jackson.databind.node.ObjectNode;
import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImIdGenerator;
import com.shutu.im.domain.ImMessageLocator;
import com.shutu.im.domain.ImMessageVisibilityPolicy;
import com.shutu.im.persistence.ImMessageTables;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImIdempotencyRules;
import com.shutu.im.protocol.ImMessageKind;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import com.shutu.model.enums.chat.MessageStatusEnum;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

import javax.sql.DataSource;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.SQLIntegrityConstraintViolationException;
import java.sql.Statement;
import java.sql.Timestamp;
import java.sql.Types;
import java.time.Instant;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * 统一消息写入闭环。HTTP / WS / 旧入口必须委托到本服务，禁止 Controller/Handler 直接写 Mapper。
 * ACK 仅在事务提交成功后返回，stage=PERSISTED。
 */
@Service
public class ImMessageCommandService {

    private final DataSource dataSource;
    private final ImProtocolCodec codec;
    private final ImAttachmentPort attachmentPort;

    public ImMessageCommandService(DataSource dataSource, ImAttachmentPort attachmentPort) {
        this.dataSource = dataSource;
        this.attachmentPort = attachmentPort;
        this.codec = new ImProtocolCodec();
    }

    /**
     * Spring 事务入口：提交成功后才返回（等价 ACK PERSISTED）。
     * 集成测试无 Spring 时请用 {@link #sendInConnection}.
     */
    @Transactional(rollbackFor = Exception.class)
    public ImViews.MessageView send(ImActor actor, ImRequests.SendMessage request) {
        return send(actor, request, false);
    }

    /**
     * 服务端组装入口（通话记录卡片）。仅允许受信任的应用服务调用，不对外暴露。
     */
    @Transactional(rollbackFor = Exception.class)
    public ImViews.MessageView sendServerMessage(ImActor actor, ImRequests.SendMessage request) {
        return send(actor, request, true);
    }

    private ImViews.MessageView send(ImActor actor, ImRequests.SendMessage request, boolean serverSide) {
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            return sendInConnection(conn, actor, request, serverSide);
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "send failed: " + ex.getMessage());
        }
    }

    /**
     * 在调用方已有连接/事务中发送。用于 Testcontainers 与同库多写场景。
     */
    public ImViews.MessageView sendInConnection(Connection conn, ImActor actor, ImRequests.SendMessage raw)
            throws SQLException {
        return sendInConnection(conn, actor, raw, false);
    }

    public ImViews.MessageView sendInConnection(Connection conn, ImActor actor, ImRequests.SendMessage raw,
                                                boolean serverSide) throws SQLException {
        if (actor == null) {
            throw new ImProtocolException(ImErrorCode.AUTH_REQUIRED, "actor required");
        }
        ImRequests.SendMessage request = serverSide
                ? codec.parseServerSendMessage(toMap(raw))
                : codec.parseSendMessage(toMap(raw));
        long roomId = ImIdRules.toLongOrNull(request.roomId());
        ImMessageKind kind = ImMessageKind.valueOf(request.kind());
        String payloadHash = ImIdempotencyRules.payloadHash(canonicalPayload(request));

        // 幂等预查（事务内再确认）
        ExistingMessage existing = findByIdempotency(conn, roomId, actor.userId(), request.clientMessageId());
        if (existing != null) {
            ImIdempotencyRules.assertSamePayloadOrConflict(existing.payloadHash, payloadHash);
            return toView(existing);
        }

        if (kind == ImMessageKind.IMAGE || kind == ImMessageKind.FILE) {
            var attachments = request.body() == null ? null : request.body().attachments();
            if (attachments != null && !attachments.isEmpty()) {
                attachmentPort.assertReadyOwnedAttachments(conn, actor.userId(), attachments);
            }
        }

        ImAccessPolicy.requireSendableRoom(conn, roomId, actor.userId());

        // 引用校验：被引用消息必须同房间、未撤回、在个人可见边界内、未被个人删除
        if (request.replyToMessageId() != null && !request.replyToMessageId().isBlank()) {
            long replyId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId(
                    "replyToMessageId", request.replyToMessageId()));
            ImMessageLocator.MessageRow target = ImMessageLocator.find(conn, roomId, replyId);
            ImMessageVisibilityPolicy.requireVisible(conn, roomId, actor.userId(), target);
        }

        LockedRoom room = lockRoom(conn, roomId);
        // 锁后再查一次幂等，避免并发双插
        existing = findByIdempotency(conn, roomId, actor.userId(), request.clientMessageId());
        if (existing != null) {
            ImIdempotencyRules.assertSamePayloadOrConflict(existing.payloadHash, payloadHash);
            return toView(existing);
        }

        long messageSeq = room.lastMessageSeq + 1;
        long serverMsgId = ImIdGenerator.nextMessageId();
        long eventId = ImIdGenerator.nextEventId();
        long eventSeq = room.lastEventSeq + 1;
        Instant now = Instant.now();
        Timestamp ts = Timestamp.from(now);
        String bodyJson = codec.toJson(request.body());
        String searchText = searchTextOf(kind, request.body());
        String content = legacyContentOf(kind, request.body());
        Integer legacyType = kind.toLegacyTypeOrNull();
        if (legacyType == null) {
            legacyType = 1; // CODE/SYSTEM 占位；真实 kind 写入 body_json.kind
        }
        Long replyPk = null;
        if (request.replyToMessageId() != null) {
            replyPk = ImIdRules.toLongOrNull(request.replyToMessageId());
        }

        long physicalId;
        try {
            physicalId = insertMessage(conn, serverMsgId, messageSeq, request.clientMessageId(), roomId,
                    actor.userId(), content, bodyJson, searchText, replyPk, legacyType, kind, payloadHash, ts);
        } catch (SQLIntegrityConstraintViolationException dup) {
            ExistingMessage raced = findByIdempotency(conn, roomId, actor.userId(), request.clientMessageId());
            if (raced == null) {
                throw new ImProtocolException(ImErrorCode.IDEMPOTENCY_CONFLICT, "unique conflict without replay row");
            }
            ImIdempotencyRules.assertSamePayloadOrConflict(raced.payloadHash, payloadHash);
            return toView(raced);
        }

        if (kind == ImMessageKind.IMAGE || kind == ImMessageKind.FILE) {
            insertAttachmentRefs(conn, roomId, serverMsgId, actor.userId(), request.body(), ts);
        }

        updateRoomState(conn, roomId, physicalId, messageSeq, serverMsgId, eventSeq, ts);
        advanceSenderRead(conn, roomId, actor.userId(), messageSeq, physicalId);
        insertEvent(conn, eventId, roomId, eventSeq, serverMsgId, messageSeq, request, actor, ts);

        return new ImViews.MessageView(
                Long.toString(roomId),
                Long.toString(serverMsgId),
                Long.toString(messageSeq),
                1,
                request.clientMessageId(),
                actor.userIdString(),
                kind.name(),
                "NORMAL",
                request.body(),
                request.replyToMessageId(),
                codec.formatInstant(now),
                null,
                Long.toString(eventId),
                Long.toString(eventSeq)
        );
    }

    public ImViews.AckPersisted toAck(ImViews.MessageView view) {
        return ImViews.AckPersisted.of(
                view.roomId(), view.clientMessageId(), view.messageId(), view.messageSeq(), view.createdAt());
    }

    /**
     * 撤回：仅发送者；2 分钟窗口；同事务写 recalled_at、清空正文、插 MESSAGE_RECALLED 事件。
     */
    @Transactional(rollbackFor = Exception.class)
    public ImViews.MessageView recall(ImActor actor, String roomIdStr, String messageIdStr, String clientMutationId) {
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            return recallInConnection(conn, actor, roomIdStr, messageIdStr, clientMutationId);
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "recall failed: " + ex.getMessage());
        }
    }

    public ImViews.MessageView recallInConnection(Connection conn, ImActor actor, String roomIdStr,
                                                  String messageIdStr, String clientMutationId) throws SQLException {
        if (actor == null) {
            throw new ImProtocolException(ImErrorCode.AUTH_REQUIRED, "actor required");
        }
        if (clientMutationId == null || clientMutationId.isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "clientMutationId required");
        }
        long roomId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("roomId", roomIdStr));
        long messageId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("messageId", messageIdStr));
        ImAccessPolicy.requireSendableRoom(conn, roomId, actor.userId());

        ExistingMessage existing = findByServerMsgId(conn, roomId, messageId);
        if (existing == null) {
            throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "message not found");
        }
        if (existing.fromUid != actor.userId()) {
            throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "only sender can recall");
        }
        if (existing.recalledAt != null) {
            return toView(existing);
        }
        long ageMs = System.currentTimeMillis() - (existing.createTime == null
                ? 0L : existing.createTime.getTime());
        if (ageMs > 2 * 60 * 1000L) {
            throw new ImProtocolException(ImErrorCode.MESSAGE_RECALL_EXPIRED, "recall window exceeded");
        }

        LockedRoom room = lockRoom(conn, roomId);
        Timestamp now = Timestamp.from(Instant.now());
        String table = ImMessageTables.resolve(conn, roomId);
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE %s SET recalled_at=?, content=?, body_json=?, type=?,
                       message_version=COALESCE(message_version,1)+1, update_time=?
                WHERE room_id=? AND server_msg_id=?
                """.formatted(table))) {
            ps.setTimestamp(1, now);
            ps.setString(2, "");
            ps.setString(3, "{\"recalled\":true,\"kind\":\"RECALL_LEGACY\"}");
            ps.setInt(4, ImMessageKind.RECALL_LEGACY.toLegacyTypeOrNull());
            ps.setTimestamp(5, now);
            ps.setLong(6, roomId);
            ps.setLong(7, messageId);
            ps.executeUpdate();
        }
        long eventId = ImIdGenerator.nextEventId();
        long eventSeq = room.lastEventSeq + 1;
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE dev_sphere_room SET last_event_seq=?, update_time=? WHERE id=?
                """)) {
            ps.setLong(1, eventSeq);
            ps.setTimestamp(2, now);
            ps.setLong(3, roomId);
            ps.executeUpdate();
        }
        String payload = codec.toJson(Map.of(
                "messageId", Long.toString(messageId),
                "messageSeq", Long.toString(existing.roomSeq),
                "clientMutationId", clientMutationId
        ));
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_event
                (event_id, scope_type, scope_id, event_seq, event_type, reference_id, reference_version,
                 payload_json, publish_status, created_at)
                VALUES (?,?,?,?,?,?,?,?,?,?)
                """)) {
            ps.setLong(1, eventId);
            ps.setString(2, "ROOM");
            ps.setLong(3, roomId);
            ps.setLong(4, eventSeq);
            ps.setString(5, ImEventType.MESSAGE_RECALLED.name());
            ps.setString(6, Long.toString(messageId));
            ps.setInt(7, existing.messageVersion + 1);
            ps.setString(8, payload);
            ps.setString(9, "PENDING");
            ps.setTimestamp(10, now);
            ps.executeUpdate();
        }
        ExistingMessage after = findByServerMsgId(conn, roomId, messageId);
        return toView(after);
    }

    private ExistingMessage findByServerMsgId(Connection conn, long roomId, long serverMsgId) throws SQLException {
        String table = ImMessageTables.resolve(conn, roomId);
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT id, server_msg_id, room_seq, temp_id, from_uid, room_id, body_json, content,
                       type, status, create_time, recalled_at, message_version
                FROM %s WHERE room_id=? AND server_msg_id=? LIMIT 1
                """.formatted(table))) {
            ps.setLong(1, roomId);
            ps.setLong(2, serverMsgId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                String bodyJson = rs.getString("body_json");
                return new ExistingMessage(
                        rs.getLong("id"),
                        rs.getLong("server_msg_id"),
                        rs.getLong("room_seq"),
                        rs.getLong("room_id"),
                        rs.getLong("from_uid"),
                        rs.getString("temp_id"),
                        bodyJson,
                        rs.getString("content"),
                        rs.getInt("type"),
                        rs.getInt("status"),
                        rs.getTimestamp("create_time"),
                        rs.getTimestamp("recalled_at"),
                        rs.getObject("message_version") == null ? 1 : rs.getInt("message_version"),
                        extractPayloadHash(bodyJson)
                );
            }
        }
    }

    private Map<String, Object> toMap(ImRequests.SendMessage req) {
        Map<String, Object> map = new LinkedHashMap<>();
        map.put("roomId", req.roomId());
        map.put("clientMessageId", req.clientMessageId());
        map.put("kind", req.kind());
        map.put("body", req.body());
        if (req.replyToMessageId() != null) {
            map.put("replyToMessageId", req.replyToMessageId());
        }
        return map;
    }

    private String canonicalPayload(ImRequests.SendMessage request) {
        ObjectMapper mapper = codec.mapper();
        ObjectNode node = mapper.createObjectNode();
        node.put("kind", request.kind());
        node.set("body", mapper.valueToTree(request.body()));
        if (request.replyToMessageId() != null) {
            node.put("replyToMessageId", request.replyToMessageId());
        }
        return codec.toJson(node);
    }

    private ExistingMessage findByIdempotency(Connection conn, long roomId, long fromUid, String clientMessageId)
            throws SQLException {
        // 逻辑表经 ShardingSphere 时按 room_id 路由；裸 JDBC IT 需落到物理表
        String table = ImMessageTables.resolve(conn, roomId);
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT id, server_msg_id, room_seq, temp_id, from_uid, room_id, body_json, content,
                       type, status, create_time, recalled_at, message_version
                FROM %s WHERE room_id=? AND from_uid=? AND temp_id=? LIMIT 1
                """.formatted(table))) {
            ps.setLong(1, roomId);
            ps.setLong(2, fromUid);
            ps.setString(3, clientMessageId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                String bodyJson = rs.getString("body_json");
                String hash = extractPayloadHash(bodyJson);
                return new ExistingMessage(
                        rs.getLong("id"),
                        rs.getLong("server_msg_id"),
                        rs.getLong("room_seq"),
                        rs.getLong("room_id"),
                        rs.getLong("from_uid"),
                        rs.getString("temp_id"),
                        bodyJson,
                        rs.getString("content"),
                        rs.getInt("type"),
                        rs.getInt("status"),
                        rs.getTimestamp("create_time"),
                        rs.getTimestamp("recalled_at"),
                        rs.getObject("message_version") == null ? 1 : rs.getInt("message_version"),
                        hash
                );
            }
        }
    }

    private String extractPayloadHash(String bodyJson) {
        if (bodyJson == null || bodyJson.isBlank()) {
            return "";
        }
        try {
            var node = codec.mapper().readTree(bodyJson);
            if (node.hasNonNull("_payloadHash")) {
                return node.get("_payloadHash").asText();
            }
            // 旧行无 hash：用整段 body 作为比较基准
            return ImIdempotencyRules.payloadHash(bodyJson);
        } catch (Exception e) {
            return ImIdempotencyRules.payloadHash(bodyJson);
        }
    }

    private long insertMessage(Connection conn, long serverMsgId, long roomSeq, String tempId, long roomId,
                               long fromUid, String content, String bodyJson, String searchText, Long replyMsgId,
                               int type, ImMessageKind kind, String payloadHash, Timestamp ts) throws SQLException {
        String table = ImMessageTables.resolve(conn, roomId);
        ObjectNode envelope = codec.mapper().createObjectNode();
        try {
            if (bodyJson != null) {
                envelope.set("body", codec.mapper().readTree(bodyJson));
            }
        } catch (Exception e) {
            envelope.put("bodyRaw", bodyJson);
        }
        envelope.put("kind", kind.name());
        envelope.put("_payloadHash", payloadHash);
        String storedBody = codec.toJson(envelope);
        String storedContent = content == null ? null
                : content.substring(0, Math.min(content.length(), 1024));
        // search_text 列 VARCHAR(1024)：截断后写入，避免长 CODE 插入失败
        String storedSearch = searchText == null ? null
                : searchText.substring(0, Math.min(searchText.length(), 1024));

        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO %s
                (server_msg_id, room_seq, message_version, temp_id, room_id, from_uid, content, body_json,
                 search_text, reply_msg_id, status, type, create_time, update_time)
                VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)
                """.formatted(table), Statement.RETURN_GENERATED_KEYS)) {
            ps.setLong(1, serverMsgId);
            ps.setLong(2, roomSeq);
            ps.setInt(3, 1);
            ps.setString(4, tempId);
            ps.setLong(5, roomId);
            ps.setLong(6, fromUid);
            ps.setString(7, storedContent);
            ps.setString(8, storedBody);
            ps.setString(9, storedSearch);
            if (replyMsgId == null) {
                ps.setNull(10, Types.BIGINT);
            } else {
                ps.setLong(10, replyMsgId);
            }
            ps.setInt(11, MessageStatusEnum.NORMAL.getStatus());
            ps.setInt(12, type);
            ps.setTimestamp(13, ts);
            ps.setTimestamp(14, ts);
            ps.executeUpdate();
            try (ResultSet keys = ps.getGeneratedKeys()) {
                if (keys.next()) {
                    return keys.getLong(1);
                }
            }
        }
        // 无自增回填时用 server_msg_id 占位（对外仍用 server_msg_id）
        return serverMsgId;
    }

    private void insertAttachmentRefs(Connection conn, long roomId, long messageId, long ownerUserId,
                                      ImRequests.MessageBody body, Timestamp ts) throws SQLException {
        if (body.attachments() == null) {
            return;
        }
        for (ImRequests.AttachmentRef ref : body.attachments()) {
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO im_message_attachment
                    (room_id, message_id, attachment_id, owner_user_id, name, mime_type, size_bytes, sha256, created_at)
                    VALUES (?,?,?,?,?,?,?,?,?)
                    """)) {
                ps.setLong(1, roomId);
                ps.setLong(2, messageId);
                ps.setString(3, ref.attachmentId());
                ps.setLong(4, ownerUserId);
                ps.setString(5, ref.name() == null ? "" : ref.name());
                ps.setString(6, ref.mimeType());
                ps.setLong(7, ref.sizeBytes() == null ? 0L : ref.sizeBytes());
                ps.setString(8, ref.sha256());
                ps.setTimestamp(9, ts);
                ps.executeUpdate();
            }
        }
    }

    private void updateRoomState(Connection conn, long roomId, long physicalId, long messageSeq,
                                 long serverMsgId, long eventSeq, Timestamp ts) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE dev_sphere_room
                SET last_msg_id=?, last_message_seq=?, last_message_server_id=?, last_event_seq=?,
                    active_time=?, update_time=?
                WHERE id=?
                """)) {
            ps.setLong(1, physicalId);
            ps.setLong(2, messageSeq);
            ps.setLong(3, serverMsgId);
            ps.setLong(4, eventSeq);
            ps.setTimestamp(5, ts);
            ps.setTimestamp(6, ts);
            ps.setLong(7, roomId);
            ps.executeUpdate();
        }
    }

    private void advanceSenderRead(Connection conn, long roomId, long userId, long messageSeq, long physicalId)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE dev_sphere_user_room_relate
                SET latest_read_msg_id=?, read_seq=?, update_time=CURRENT_TIMESTAMP(3)
                WHERE room_id=? AND user_id=?
                """)) {
            ps.setLong(1, physicalId);
            ps.setLong(2, messageSeq);
            ps.setLong(3, roomId);
            ps.setLong(4, userId);
            ps.executeUpdate();
        } catch (SQLException ex) {
            if (ex.getMessage() != null && ex.getMessage().toLowerCase().contains("unknown column")) {
                try (PreparedStatement ps = conn.prepareStatement("""
                        UPDATE dev_sphere_user_room_relate
                        SET latest_read_msg_id=?
                        WHERE room_id=? AND user_id=?
                        """)) {
                    ps.setLong(1, physicalId);
                    ps.setLong(2, roomId);
                    ps.setLong(3, userId);
                    ps.executeUpdate();
                }
            } else {
                throw ex;
            }
        }
    }

    private void insertEvent(Connection conn, long eventId, long roomId, long eventSeq, long serverMsgId,
                             long messageSeq, ImRequests.SendMessage request, ImActor actor, Timestamp ts)
            throws SQLException {
        String payload = codec.toJson(Map.of(
                "messageId", Long.toString(serverMsgId),
                "messageSeq", Long.toString(messageSeq),
                "clientMessageId", request.clientMessageId(),
                "fromUserId", actor.userIdString(),
                "kind", request.kind()
        ));
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_event
                (event_id, scope_type, scope_id, event_seq, event_type, reference_id, reference_version,
                 payload_json, publish_status, created_at)
                VALUES (?,?,?,?,?,?,?,?,?,?)
                """)) {
            ps.setLong(1, eventId);
            ps.setString(2, "ROOM");
            ps.setLong(3, roomId);
            ps.setLong(4, eventSeq);
            ps.setString(5, ImEventType.MESSAGE_CREATED.name());
            ps.setString(6, Long.toString(serverMsgId));
            ps.setInt(7, 1);
            ps.setString(8, payload);
            ps.setString(9, "PENDING");
            ps.setTimestamp(10, ts);
            ps.executeUpdate();
        }
    }

    private LockedRoom lockRoom(Connection conn, long roomId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT id, COALESCE(last_message_seq,0), COALESCE(last_event_seq,0)
                FROM dev_sphere_room WHERE id=? FOR UPDATE
                """)) {
            ps.setLong(1, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "room not found");
                }
                return new LockedRoom(rs.getLong(1), rs.getLong(2), rs.getLong(3));
            }
        } catch (SQLException ex) {
            if (ex.getMessage() != null && ex.getMessage().toLowerCase().contains("unknown column")) {
                try (PreparedStatement ps = conn.prepareStatement(
                        "SELECT id FROM dev_sphere_room WHERE id=? FOR UPDATE")) {
                    ps.setLong(1, roomId);
                    try (ResultSet rs = ps.executeQuery()) {
                        if (!rs.next()) {
                            throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "room not found");
                        }
                        return new LockedRoom(rs.getLong(1), 0L, 0L);
                    }
                }
            }
            throw ex;
        }
    }

    private static String searchTextOf(ImMessageKind kind, ImRequests.MessageBody body) {
        return switch (kind) {
            case TEXT -> body.text();
            case CODE -> body.code();
            case IMAGE, FILE -> body.attachments() == null ? null
                    : body.attachments().stream()
                    .map(a -> a.name() == null ? a.attachmentId() : a.name())
                    .reduce((a, b) -> a + " " + b).orElse(null);
            default -> null;
        };
    }

    private static String legacyContentOf(ImMessageKind kind, ImRequests.MessageBody body) {
        return switch (kind) {
            case TEXT -> body.text();
            case CODE -> body.code();
            case IMAGE -> body.text() != null && !body.text().isBlank() ? body.text() : "[image]";
            case FILE -> body.text() != null && !body.text().isBlank() ? body.text() : "[file]";
            case SYSTEM -> "[system]";
            case CALL_AUDIO, CALL_VIDEO -> body.text() == null ? "" : body.text();
            default -> "";
        };
    }

    private ImViews.MessageView toView(ExistingMessage m) {
        ImRequests.MessageBody body = null;
        ImMessageKind kindFromJson = null;
        try {
            if (m.bodyJson != null) {
                var node = codec.mapper().readTree(m.bodyJson);
                if (node.hasNonNull("kind")) {
                    try {
                        kindFromJson = ImMessageKind.valueOf(node.get("kind").asText());
                    } catch (Exception ignored) {
                        // fall through
                    }
                }
                if (node.has("body")) {
                    body = codec.mapper().treeToValue(node.get("body"), ImRequests.MessageBody.class);
                } else {
                    body = codec.mapper().treeToValue(node, ImRequests.MessageBody.class);
                }
            }
        } catch (Exception ignored) {
            body = new ImRequests.MessageBody(m.content, null, null, null);
        }
        if (body == null) {
            body = new ImRequests.MessageBody(m.content, null, null, null);
        }
        ImMessageKind kind;
        if (kindFromJson != null) {
            kind = kindFromJson;
        } else {
            try {
                kind = ImMessageKind.fromLegacyType(m.type);
            } catch (Exception e) {
                kind = ImMessageKind.TEXT;
            }
        }
        boolean recalled = m.recalledAt != null || m.status == 1 || kind == ImMessageKind.RECALL_LEGACY;
        return new ImViews.MessageView(
                Long.toString(m.roomId),
                Long.toString(m.serverMsgId),
                Long.toString(m.roomSeq),
                m.messageVersion,
                m.tempId,
                Long.toString(m.fromUid),
                recalled ? ImMessageKind.RECALL_LEGACY.name() : kind.name(),
                recalled ? "RECALLED" : "NORMAL",
                recalled ? new ImRequests.MessageBody(null, null, null, null) : body,
                null,
                m.createTime == null ? null : codec.formatInstant(m.createTime.toInstant()),
                m.recalledAt == null ? null : codec.formatInstant(m.recalledAt.toInstant())
        );
    }

    private record LockedRoom(long id, long lastMessageSeq, long lastEventSeq) {
    }

    private record ExistingMessage(
            long id,
            long serverMsgId,
            long roomSeq,
            long roomId,
            long fromUid,
            String tempId,
            String bodyJson,
            String content,
            int type,
            int status,
            Timestamp createTime,
            Timestamp recalledAt,
            int messageVersion,
            String payloadHash
    ) {
    }
}
