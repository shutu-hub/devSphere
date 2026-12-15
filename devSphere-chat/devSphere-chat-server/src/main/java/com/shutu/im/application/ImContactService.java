package com.shutu.im.application;

import com.shutu.commons.tools.utils.Result;
import com.shutu.dto.SysUserDTO;
import com.shutu.feign.UserFeignClient;
import com.shutu.im.domain.ImActor;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImIdempotencyRules;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.beans.factory.annotation.Autowired;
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
import java.time.Instant;
import java.text.Collator;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * 联系人与好友申请：复用现有表，写 USER 事件进入可恢复链。
 */
@Service
public class ImContactService {

    private static final Logger log = LoggerFactory.getLogger(ImContactService.class);

    private final DataSource dataSource;
    private final ImProtocolCodec codec;
    private final UserFeignClient userFeignClient;

    /** 测试与无 Feign 环境使用：昵称/头像降级为 null，其余字段照常返回。 */
    public ImContactService(DataSource dataSource, ImProtocolCodec codec) {
        this(dataSource, codec, null);
    }

    @Autowired
    public ImContactService(DataSource dataSource, ImProtocolCodec codec,
                            @Autowired(required = false) UserFeignClient userFeignClient) {
        this.dataSource = dataSource;
        this.codec = codec;
        this.userFeignClient = userFeignClient;
    }

    /** 兼容旧调用：不按标签过滤。 */
    public List<ImViews.ContactView> listContacts(ImActor actor) {
        return listContacts(actor, null);
    }

    /**
     * 好友列表：补齐昵称/头像（auth 服务）、标签与"特别关心"标记，按备注名或昵称排序。
     *
     * @param tagIdStr 非空时只返回打了该标签的好友
     */
    public List<ImViews.ContactView> listContacts(ImActor actor, String tagIdStr) {
        Long filterTagId = tagIdStr == null || tagIdStr.isBlank()
                ? null
                : ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("tagId", tagIdStr));
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            List<FriendRow> rows = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT relate_id, remark, COALESCE(relationship_status,'ACTIVE') relationship_status
                    FROM dev_sphere_user_friend_relate
                    WHERE user_id=? AND COALESCE(relate_type,2)=2
                      AND COALESCE(relationship_status,'ACTIVE')='ACTIVE'
                    """)) {
                ps.setLong(1, actor.userId());
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        rows.add(new FriendRow(rs.getLong("relate_id"), rs.getString("remark"),
                                rs.getString("relationship_status")));
                    }
                }
            }

            ImContactTagService.ensureSystemTag(conn, actor.userId());
            long specialCareTagId = ImContactTagService.specialCareTagId(conn, actor.userId());
            Map<Long, List<Long>> tagsByContact = ImContactTagService.tagIdsByContact(conn, actor.userId());

            if (filterTagId != null) {
                rows.removeIf(r -> !tagsByContact.getOrDefault(r.peerUserId(), List.of()).contains(filterTagId));
            }
            Map<Long, SysUserDTO> profiles = loadProfiles(
                    rows.stream().map(FriendRow::peerUserId).toList());

            List<ImViews.ContactView> out = new ArrayList<>();
            for (FriendRow row : rows) {
                SysUserDTO profile = profiles.get(row.peerUserId());
                List<Long> tagIds = tagsByContact.getOrDefault(row.peerUserId(), List.of());
                boolean specialCare = specialCareTagId > 0 && tagIds.contains(specialCareTagId);
                out.add(new ImViews.ContactView(
                        Long.toString(row.peerUserId()),
                        displayNameOf(profile),
                        profile == null ? null : profile.getHeadUrl(),
                        row.remark(),
                        row.relationshipStatus(),
                        tagIds.stream().map(String::valueOf).toList(),
                        specialCare));
            }
            out.sort(contactComparator());
            return out;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "list contacts failed");
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    /**
     * 按备注名优先、其次昵称排序；中文用 Collator 近似拼音序，避免引入拼音依赖。
     */
    private static Comparator<ImViews.ContactView> contactComparator() {
        Collator collator = Collator.getInstance(Locale.CHINA);
        return (a, b) -> {
            String left = pickSortName(a);
            String right = pickSortName(b);
            int cmp = collator.compare(left, right);
            return cmp != 0 ? cmp : a.userId().compareTo(b.userId());
        };
    }

    private static String pickSortName(ImViews.ContactView view) {
        if (view.remark() != null && !view.remark().isBlank()) {
            return view.remark();
        }
        return view.displayName() == null ? "" : view.displayName();
    }

    private Map<Long, SysUserDTO> loadProfiles(List<Long> userIds) {
        if (userFeignClient == null || userIds.isEmpty()) {
            return Map.of();
        }
        try {
            Result<List<SysUserDTO>> result = userFeignClient.listByIds(userIds);
            List<SysUserDTO> data = result == null ? null : result.getData();
            if (data == null || data.isEmpty()) {
                return Map.of();
            }
            Map<Long, SysUserDTO> out = new HashMap<>();
            for (SysUserDTO user : data) {
                if (user != null && user.getId() != null) {
                    out.put(user.getId(), user);
                }
            }
            return out;
        } catch (Exception ex) {
            log.warn("user profile lookup failed, degrade to null display fields", ex);
            return Map.of();
        }
    }

    private static String displayNameOf(SysUserDTO user) {
        if (user == null) {
            return null;
        }
        if (user.getRealName() != null && !user.getRealName().isBlank()) {
            return user.getRealName();
        }
        return user.getUsername();
    }

    private record FriendRow(long peerUserId, String remark, String relationshipStatus) {
    }

    public List<ImViews.ContactView> searchUsers(ImActor actor, String q) {
        if (q == null || q.isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "q required");
        }
        // 聊天库无用户主表：返回可解析的数字 ID 命中（桌面联调最小实现）
        List<ImViews.ContactView> out = new ArrayList<>();
        try {
            long id = Long.parseLong(q.trim());
            if (id > 0 && id != actor.userId()) {
                SysUserDTO profile = loadProfiles(List.of(id)).get(id);
                out.add(new ImViews.ContactView(Long.toString(id), displayNameOf(profile),
                        profile == null ? null : profile.getHeadUrl(), null, "NONE"));
            }
        } catch (NumberFormatException ignored) {
            // 非数字关键字：无跨服务用户搜索时返回空列表，不伪造数据
        }
        return out;
    }

    public ImViews.ContactView card(ImActor actor, String userIdStr) {
        long userId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("userId", userIdStr));
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String status = "NONE";
            String remark = null;
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT remark, COALESCE(relationship_status,'ACTIVE')
                    FROM dev_sphere_user_friend_relate
                    WHERE user_id=? AND relate_id=? AND COALESCE(relate_type,2)=2 LIMIT 1
                    """)) {
                ps.setLong(1, actor.userId());
                ps.setLong(2, userId);
                try (ResultSet rs = ps.executeQuery()) {
                    if (rs.next()) {
                        remark = rs.getString(1);
                        status = rs.getString(2);
                    }
                }
            }
            SysUserDTO profile = loadProfiles(List.of(userId)).get(userId);
            List<Long> tagIds = ImContactTagService.tagIdsByContact(conn, actor.userId())
                    .getOrDefault(userId, List.of());
            return new ImViews.ContactView(
                    Long.toString(userId),
                    displayNameOf(profile),
                    profile == null ? null : profile.getHeadUrl(),
                    remark,
                    status,
                    tagIds.stream().map(String::valueOf).toList(),
                    false);
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "card failed");
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.NoticeView createRequest(ImActor actor, ImRequests.ContactRequest req) {
        if (req == null || req.clientMutationId() == null || req.clientMutationId().isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "clientMutationId required");
        }
        long target = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("targetUserId", req.targetUserId()));
        if (target == actor.userId()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "cannot add self");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req));
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.NoticeView.class);
            }
            if (isFriend(conn, actor.userId(), target)) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "already friends");
            }
            long pending = countPending(conn, actor.userId(), target);
            if (pending > 0) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "request already pending");
            }
            Timestamp now = Timestamp.from(Instant.now());
            long noticeId;
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO dev_sphere_notice_message
                    (user_id, to_user_id, notice_type, notice_content, read_target, process_result, process_status,
                     biz_idempotency_key, create_time, update_time)
                    VALUES (?,?,3,?,0,'0','PENDING',?,?,?)
                    """, Statement.RETURN_GENERATED_KEYS)) {
                ps.setLong(1, actor.userId());
                ps.setLong(2, target);
                ps.setString(3, req.message());
                ps.setString(4, "contact:" + actor.userId() + ":" + target + ":" + req.clientMutationId());
                ps.setTimestamp(5, now);
                ps.setTimestamp(6, now);
                try {
                    ps.executeUpdate();
                } catch (SQLException ex) {
                    // process_status / biz 列可能缺失
                    try (PreparedStatement ps2 = conn.prepareStatement("""
                            INSERT INTO dev_sphere_notice_message
                            (user_id, to_user_id, notice_type, notice_content, read_target, process_result,
                             create_time, update_time)
                            VALUES (?,?,3,?,0,'0',?,?)
                            """, Statement.RETURN_GENERATED_KEYS)) {
                        ps2.setLong(1, actor.userId());
                        ps2.setLong(2, target);
                        ps2.setString(3, req.message());
                        ps2.setTimestamp(4, now);
                        ps2.setTimestamp(5, now);
                        ps2.executeUpdate();
                        noticeId = generatedId(ps2);
                        return finishRequest(conn, actor, target, noticeId, req, hash, now);
                    }
                }
                noticeId = generatedId(ps);
            }
            return finishRequest(conn, actor, target, noticeId, req, hash, now);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "contact request failed: " + ex.getMessage());
        }
    }

    private ImViews.NoticeView finishRequest(Connection conn, ImActor actor, long target, long noticeId,
                                             ImRequests.ContactRequest req, String hash, Timestamp now)
            throws Exception {
        ImViews.NoticeView view = new ImViews.NoticeView(
                Long.toString(noticeId), "CONTACT_REQUEST", actor.userIdString(), Long.toString(target),
                "PENDING", false, codec.formatInstant(now.toInstant())
        );
        saveCommand(conn, actor.userId(), req.clientMutationId(), "CONTACT_REQUEST", hash, codec.toJson(view));
        ImEventWriter.writeUser(conn, codec, target, ImEventType.CONTACT_REQUEST_CREATED,
                Long.toString(noticeId), null,
                Map.of("noticeId", Long.toString(noticeId), "fromUserId", actor.userIdString()));
        ImEventWriter.writeUser(conn, codec, actor.userId(), ImEventType.CONTACT_REQUEST_CREATED,
                Long.toString(noticeId), null,
                Map.of("noticeId", Long.toString(noticeId), "toUserId", Long.toString(target)));
        return view;
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.NoticeView resolve(ImActor actor, String noticeIdStr, ImRequests.ResolveContactRequest req) {
        if (req == null || req.clientMutationId() == null || req.clientMutationId().isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "clientMutationId required");
        }
        String decision = req.decision() == null ? "" : req.decision().trim().toUpperCase();
        if (!"ACCEPT".equals(decision) && !"REJECT".equals(decision)) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "decision must be ACCEPT or REJECT");
        }
        long noticeId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("noticeId", noticeIdStr));
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req));
            String replay = replayCommand(conn, actor.userId(), req.clientMutationId(), hash);
            if (replay != null) {
                return codec.mapper().readValue(replay, ImViews.NoticeView.class);
            }
            long fromUser;
            String status;
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT user_id, COALESCE(process_status, process_result) FROM dev_sphere_notice_message
                    WHERE id=? AND to_user_id=? FOR UPDATE
                    """)) {
                ps.setLong(1, noticeId);
                ps.setLong(2, actor.userId());
                try (ResultSet rs = ps.executeQuery()) {
                    if (!rs.next()) {
                        throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "notice not found");
                    }
                    fromUser = rs.getLong(1);
                    status = rs.getString(2);
                }
            }
            if (status != null && !"PENDING".equalsIgnoreCase(status) && !"0".equals(status)) {
                // 已处理：幂等回放当前状态
                ImViews.NoticeView existing = new ImViews.NoticeView(
                        noticeIdStr, "CONTACT_REQUEST", Long.toString(fromUser), actor.userIdString(),
                        status, true, null);
                saveCommand(conn, actor.userId(), req.clientMutationId(), "CONTACT_RESOLVE", hash, codec.toJson(existing));
                return existing;
            }
            String processStatus = "ACCEPT".equals(decision) ? "ACCEPTED" : "REJECTED";
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE dev_sphere_notice_message
                    SET process_status=?, process_result=?, read_target=1, update_time=CURRENT_TIMESTAMP(3)
                    WHERE id=? AND to_user_id=?
                    """)) {
                ps.setString(1, processStatus);
                ps.setString(2, processStatus);
                ps.setLong(3, noticeId);
                ps.setLong(4, actor.userId());
                try {
                    ps.executeUpdate();
                } catch (SQLException ex) {
                    try (PreparedStatement ps2 = conn.prepareStatement("""
                            UPDATE dev_sphere_notice_message
                            SET process_result=?, read_target=1, update_time=CURRENT_TIMESTAMP(3)
                            WHERE id=? AND to_user_id=?
                            """)) {
                        ps2.setString(1, processStatus);
                        ps2.setLong(2, noticeId);
                        ps2.setLong(3, actor.userId());
                        ps2.executeUpdate();
                    }
                }
            }
            if ("ACCEPT".equals(decision)) {
                ensureFriendship(conn, fromUser, actor.userId());
            }
            ImViews.NoticeView view = new ImViews.NoticeView(
                    noticeIdStr, "CONTACT_REQUEST", Long.toString(fromUser), actor.userIdString(),
                    processStatus, true, null);
            saveCommand(conn, actor.userId(), req.clientMutationId(), "CONTACT_RESOLVE", hash, codec.toJson(view));
            ImEventWriter.writeUser(conn, codec, fromUser, ImEventType.CONTACT_REQUEST_RESOLVED,
                    noticeIdStr, null, Map.of("noticeId", noticeIdStr, "decision", decision));
            ImEventWriter.writeUser(conn, codec, actor.userId(), ImEventType.CONTACT_REQUEST_RESOLVED,
                    noticeIdStr, null, Map.of("noticeId", noticeIdStr, "decision", decision));
            if ("ACCEPT".equals(decision)) {
                ImEventWriter.writeUser(conn, codec, fromUser, ImEventType.RELATIONSHIP_CHANGED,
                        Long.toString(actor.userId()), null,
                        Map.of("peerUserId", actor.userIdString(), "status", "ACTIVE"));
                ImEventWriter.writeUser(conn, codec, actor.userId(), ImEventType.RELATIONSHIP_CHANGED,
                        Long.toString(fromUser), null,
                        Map.of("peerUserId", Long.toString(fromUser), "status", "ACTIVE"));
            }
            return view;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "resolve failed: " + ex.getMessage());
        }
    }

    private void ensureFriendship(Connection conn, long a, long b) throws SQLException {
        insertFriend(conn, a, b);
        insertFriend(conn, b, a);
        long u1 = Math.min(a, b);
        long u2 = Math.max(a, b);
        String roomKey = u1 + "_" + u2;
        Long roomId = findPrivateRoom(conn, roomKey);
        if (roomId == null) {
            try (PreparedStatement ps = conn.prepareStatement(
                    "INSERT INTO dev_sphere_room(type, last_message_seq, last_event_seq, room_status) VALUES (2,0,0,'ACTIVE')",
                    Statement.RETURN_GENERATED_KEYS)) {
                ps.executeUpdate();
                roomId = generatedId(ps);
            }
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO dev_sphere_room_friend(room_id, uid1, uid2, room_key, status, relationship_status)
                    VALUES (?,?,?,?,0,'ACTIVE')
                    """)) {
                ps.setLong(1, roomId);
                ps.setLong(2, u1);
                ps.setLong(3, u2);
                ps.setString(4, roomKey);
                try {
                    ps.executeUpdate();
                } catch (SQLIntegrityConstraintViolationException dup) {
                    roomId = findPrivateRoom(conn, roomKey);
                }
            }
        }
        ensureMember(conn, a, roomId);
        ensureMember(conn, b, roomId);
    }

    private void insertFriend(Connection conn, long userId, long peer) throws SQLException {
        if (isFriend(conn, userId, peer)) {
            return;
        }
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO dev_sphere_user_friend_relate(user_id, relate_id, relate_type, relationship_status)
                VALUES (?,?,2,'ACTIVE')
                """)) {
            ps.setLong(1, userId);
            ps.setLong(2, peer);
            ps.executeUpdate();
        }
    }

    private void ensureMember(Connection conn, long userId, long roomId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT 1 FROM dev_sphere_user_room_relate WHERE user_id=? AND room_id=? LIMIT 1")) {
            ps.setLong(1, userId);
            ps.setLong(2, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                if (rs.next()) {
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

    private Long findPrivateRoom(Connection conn, String roomKey) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT room_id FROM dev_sphere_room_friend WHERE room_key=? LIMIT 1")) {
            ps.setString(1, roomKey);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next() ? rs.getLong(1) : null;
            }
        }
    }

    private boolean isFriend(Connection conn, long a, long b) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT 1 FROM dev_sphere_user_friend_relate
                WHERE user_id=? AND relate_id=? AND COALESCE(relate_type,2)=2
                  AND COALESCE(relationship_status,'ACTIVE')='ACTIVE' LIMIT 1
                """)) {
            ps.setLong(1, a);
            ps.setLong(2, b);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next();
            }
        }
    }

    private long countPending(Connection conn, long from, long to) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT COUNT(*) FROM dev_sphere_notice_message
                WHERE user_id=? AND to_user_id=? AND notice_type=3
                  AND (COALESCE(process_status, process_result) IN ('PENDING','0'))
                """)) {
            ps.setLong(1, from);
            ps.setLong(2, to);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1);
            }
        } catch (SQLException ex) {
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT COUNT(*) FROM dev_sphere_notice_message
                    WHERE user_id=? AND to_user_id=? AND notice_type=3 AND process_result='0'
                    """)) {
                ps.setLong(1, from);
                ps.setLong(2, to);
                try (ResultSet rs = ps.executeQuery()) {
                    rs.next();
                    return rs.getLong(1);
                }
            }
        }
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
