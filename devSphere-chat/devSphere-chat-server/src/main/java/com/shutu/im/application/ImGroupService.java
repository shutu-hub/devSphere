package com.shutu.im.application;

import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImIdGenerator;
import com.shutu.im.persistence.ImMessageTables;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImIdempotencyRules;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

import javax.sql.DataSource;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Statement;
import java.sql.Timestamp;
import java.time.Instant;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * 建群/资料/邀请：同事务写成员、系统消息与 ROOM/USER 事件。
 */
@Service
public class ImGroupService {

    private final DataSource dataSource;
    private final ImProtocolCodec codec;

    public ImGroupService(DataSource dataSource, ImProtocolCodec codec) {
        this.dataSource = dataSource;
        this.codec = codec;
    }

    @Transactional(rollbackFor = Exception.class)
    public Map<String, Object> createGroup(ImActor actor, ImRequests.CreateGroup req) {
        if (req == null || req.clientMutationId() == null || req.clientMutationId().isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "clientMutationId required");
        }
        if (req.name() == null || req.name().isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "name required");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req));
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                @SuppressWarnings("unchecked")
                Map<String, Object> mapped = codec.mapper().readValue(replay, Map.class);
                return mapped;
            }
            Timestamp now = Timestamp.from(Instant.now());
            long roomId;
            try (PreparedStatement ps = conn.prepareStatement(
                    "INSERT INTO dev_sphere_room(type, last_message_seq, last_event_seq, room_status, active_time) VALUES (1,0,0,'ACTIVE',?)",
                    Statement.RETURN_GENERATED_KEYS)) {
                ps.setTimestamp(1, now);
                ps.executeUpdate();
                roomId = generatedId(ps);
            }
            String avatar = req.avatar() == null || req.avatar().isBlank()
                    ? "https://api.dicebear.com/7.x/identicon/svg?seed=" + req.name()
                    : req.avatar();
            String name = req.name().length() > 16 ? req.name().substring(0, 16) : req.name();
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO dev_sphere_room_group(owner_id, room_id, name, avatar, group_status, profile_version)
                    VALUES (?,?,?,?, 'ACTIVE', 1)
                    """)) {
                ps.setLong(1, actor.userId());
                ps.setLong(2, roomId);
                ps.setString(3, name);
                ps.setString(4, avatar);
                try {
                    ps.executeUpdate();
                } catch (SQLException ex) {
                    try (PreparedStatement ps2 = conn.prepareStatement("""
                            INSERT INTO dev_sphere_room_group(owner_id, room_id, name, avatar)
                            VALUES (?,?,?,?)
                            """)) {
                        ps2.setLong(1, actor.userId());
                        ps2.setLong(2, roomId);
                        ps2.setString(3, name);
                        ps2.setString(4, avatar);
                        ps2.executeUpdate();
                    }
                }
            }
            List<Long> members = new ArrayList<>();
            members.add(actor.userId());
            if (req.memberUserIds() != null) {
                for (String id : req.memberUserIds()) {
                    long uid = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("memberUserId", id));
                    if (!members.contains(uid)) {
                        members.add(uid);
                    }
                }
            }
            for (Long uid : members) {
                insertMember(conn, uid, roomId);
            }
            long messageSeq = 1;
            long serverMsgId = ImIdGenerator.nextMessageId();
            String table = ImMessageTables.resolve(conn, roomId);
            String body = codec.toJson(Map.of("kind", "SYSTEM", "body", Map.of("text", actor.userIdString() + " created group")));
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO %s
                    (server_msg_id, room_seq, message_version, temp_id, room_id, from_uid, content, body_json,
                     search_text, status, type, create_time, update_time)
                    VALUES (?,?,1,?,?,?,?,?,?,0,1,?,?)
                    """.formatted(table))) {
                ps.setLong(1, serverMsgId);
                ps.setLong(2, messageSeq);
                ps.setString(3, ImIdRules.newClientMessageId());
                ps.setLong(4, roomId);
                ps.setLong(5, actor.userId());
                ps.setString(6, actor.userIdString() + " created group");
                ps.setString(7, body);
                ps.setString(8, "created group");
                ps.setTimestamp(9, now);
                ps.setTimestamp(10, now);
                ps.executeUpdate();
            }
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE dev_sphere_room SET last_message_seq=?, last_message_server_id=?,
                    last_msg_id=?, active_time=?, update_time=? WHERE id=?
                    """)) {
                ps.setLong(1, messageSeq);
                ps.setLong(2, serverMsgId);
                ps.setLong(3, serverMsgId);
                ps.setTimestamp(4, now);
                ps.setTimestamp(5, now);
                ps.setLong(6, roomId);
                ps.executeUpdate();
            }
            ImEventWriter.writeRoom(conn, codec, roomId, ImEventType.MESSAGE_CREATED,
                    Long.toString(serverMsgId), 1,
                    Map.of("messageId", Long.toString(serverMsgId), "messageSeq", "1", "kind", "SYSTEM"));
            ImEventWriter.writeRoom(conn, codec, roomId, ImEventType.MEMBERSHIP_CHANGED,
                    Long.toString(roomId), 1,
                    Map.of("action", "CREATE", "memberUserIds", members.stream().map(String::valueOf).toList()));
            for (Long uid : members) {
                ImEventWriter.writeUser(conn, codec, uid, ImEventType.CONVERSATION_UPDATED,
                        Long.toString(roomId), null,
                        Map.of("roomId", Long.toString(roomId), "action", "GROUP_CREATED"));
            }
            Map<String, Object> result = new LinkedHashMap<>();
            result.put("roomId", Long.toString(roomId));
            result.put("name", name);
            result.put("avatar", avatar);
            result.put("ownerUserId", actor.userIdString());
            result.put("memberUserIds", members.stream().map(String::valueOf).toList());
            saveCommand(conn, actor.userId(), req.clientMutationId(), "CREATE_GROUP", hash, codec.toJson(result));
            return result;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "create group failed: " + ex.getMessage());
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public Map<String, Object> updateProfile(ImActor actor, String roomIdStr, Map<String, Object> body) {
        long roomId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("roomId", roomIdStr));
        String mutationId = body == null ? null : String.valueOf(body.get("clientMutationId"));
        if (mutationId == null || mutationId.isBlank() || "null".equals(mutationId)) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "clientMutationId required");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            requireOwner(conn, roomId, actor.userId());
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(body));
            String replay = replayCommand(conn, actor.userId(), mutationId, hash);
            if (replay != null) {
                @SuppressWarnings("unchecked")
                Map<String, Object> mapped = codec.mapper().readValue(replay, Map.class);
                return mapped;
            }
            String name = body.get("name") == null ? null : String.valueOf(body.get("name"));
            String avatar = body.get("avatar") == null ? null : String.valueOf(body.get("avatar"));
            if (name != null && name.length() > 16) {
                name = name.substring(0, 16);
            }
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE dev_sphere_room_group
                    SET name=COALESCE(?, name), avatar=COALESCE(?, avatar),
                        profile_version=COALESCE(profile_version,1)+1,
                        update_time=CURRENT_TIMESTAMP(3)
                    WHERE room_id=?
                    """)) {
                ps.setString(1, name);
                ps.setString(2, avatar);
                ps.setLong(3, roomId);
                try {
                    ps.executeUpdate();
                } catch (SQLException ex) {
                    try (PreparedStatement ps2 = conn.prepareStatement("""
                            UPDATE dev_sphere_room_group SET name=COALESCE(?, name), avatar=COALESCE(?, avatar)
                            WHERE room_id=?
                            """)) {
                        ps2.setString(1, name);
                        ps2.setString(2, avatar);
                        ps2.setLong(3, roomId);
                        ps2.executeUpdate();
                    }
                }
            }
            ImEventWriter.writeRoom(conn, codec, roomId, ImEventType.GROUP_PROFILE_CHANGED,
                    roomIdStr, null, Map.of("roomId", roomIdStr, "name", name == null ? "" : name,
                            "avatar", avatar == null ? "" : avatar));
            Map<String, Object> result = Map.of("roomId", roomIdStr, "name", name == null ? "" : name,
                    "avatar", avatar == null ? "" : avatar);
            saveCommand(conn, actor.userId(), mutationId, "UPDATE_GROUP", hash, codec.toJson(result));
            return result;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "update group failed");
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public List<ImViews.MemberView> invite(ImActor actor, String roomIdStr, ImRequests.InviteMembers req) {
        if (req == null || req.clientMutationId() == null || req.clientMutationId().isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "clientMutationId required");
        }
        long roomId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("roomId", roomIdStr));
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireSendableRoom(conn, roomId, actor.userId());
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req));
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return listMembers(conn, roomId);
            }
            List<String> added = new ArrayList<>();
            if (req.memberUserIds() != null) {
                for (String id : req.memberUserIds()) {
                    long uid = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("memberUserId", id));
                    insertMember(conn, uid, roomId);
                    added.add(Long.toString(uid));
                    ImEventWriter.writeUser(conn, codec, uid, ImEventType.MEMBERSHIP_CHANGED,
                            roomIdStr, null, Map.of("roomId", roomIdStr, "action", "JOINED"));
                }
            }
            ImEventWriter.writeRoom(conn, codec, roomId, ImEventType.MEMBERSHIP_CHANGED,
                    roomIdStr, null, Map.of("action", "INVITE", "memberUserIds", added));
            saveCommand(conn, actor.userId(), req.clientMutationId(), "INVITE_MEMBERS", hash,
                    codec.toJson(Map.of("roomId", roomIdStr, "added", added)));
            return listMembers(conn, roomId);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "invite failed: " + ex.getMessage());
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

    private void requireOwner(Connection conn, long roomId, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT owner_id FROM dev_sphere_room_group WHERE room_id=? LIMIT 1")) {
            ps.setLong(1, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next() || rs.getLong(1) != userId) {
                    throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "owner required");
                }
            }
        }
    }

    private List<ImViews.MemberView> listMembers(Connection conn, long roomId) throws SQLException {
        List<ImViews.MemberView> out = new ArrayList<>();
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT user_id, COALESCE(membership_status,'ACTIVE'), COALESCE(joined_message_seq,0)
                FROM dev_sphere_user_room_relate WHERE room_id=?
                """)) {
            ps.setLong(1, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    long uid = rs.getLong(1);
                    String role = "MEMBER";
                    try (PreparedStatement ops = conn.prepareStatement(
                            "SELECT 1 FROM dev_sphere_room_group WHERE room_id=? AND owner_id=? LIMIT 1")) {
                        ops.setLong(1, roomId);
                        ops.setLong(2, uid);
                        try (ResultSet ors = ops.executeQuery()) {
                            if (ors.next()) {
                                role = "OWNER";
                            }
                        }
                    }
                    out.add(new ImViews.MemberView(
                            Long.toString(uid), role, rs.getString(2), Long.toString(rs.getLong(3))));
                }
            }
        }
        return out;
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
}
