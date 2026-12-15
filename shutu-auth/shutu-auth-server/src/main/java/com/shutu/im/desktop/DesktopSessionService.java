package com.shutu.im.desktop;

import com.baomidou.mybatisplus.core.toolkit.IdWorker;
import com.shutu.commons.security.cache.TokenStoreCache;
import com.shutu.commons.security.user.UserDetail;
import com.shutu.commons.tools.redis.RedisUtils;
import com.shutu.commons.tools.utils.JsonUtils;
import com.shutu.dao.SysUserDao;
import com.shutu.model.dto.DesktopSessionDTO;
import com.shutu.model.entity.SysUserEntity;
import lombok.RequiredArgsConstructor;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.security.crypto.password.PasswordEncoder;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import org.springframework.transaction.support.TransactionSynchronization;
import org.springframework.transaction.support.TransactionSynchronizationManager;

import javax.sql.DataSource;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Timestamp;
import java.time.Instant;
import java.time.temporal.ChronoUnit;
import java.util.ArrayList;
import java.util.HexFormat;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

/**
 * 桌面多设备会话：令牌只存哈希；同用户同设备最多一个活跃会话；撤销不影响其他设备。
 */
@Service
@RequiredArgsConstructor
public class DesktopSessionService implements DesktopAccessClassifier {

    public static final long ACCESS_TTL_SECONDS = 2 * 60 * 60L;
    public static final long REFRESH_TTL_SECONDS = 30 * 24 * 60 * 60L;
    private static final long REFRESH_ATTEMPT_TTL_MS = 60_000L;
    private static final String SESSION_ACCESS_KEY = "sys:desktop:session:access:";

    private final DataSource dataSource;
    private final SysUserDao sysUserDao;
    private final PasswordEncoder passwordEncoder;
    private final TokenStoreCache tokenStoreCache;
    private final RedisUtils redisUtils;

    /** refreshAttemptId -> 短窗口回放（绑定原 refresh+device） */
    private final ConcurrentHashMap<String, AttemptReplay> refreshAttempts = new ConcurrentHashMap<>();

    @Transactional(rollbackFor = Exception.class)
    public DesktopSessionDTO.TokenPairView login(DesktopSessionDTO.LoginRequest req) {
        if (req == null || isBlank(req.getUsername()) || isBlank(req.getPassword()) || isBlank(req.getDeviceId())) {
            throw DesktopSessionException.validation("username, password, deviceId required");
        }
        SysUserEntity user = resolveUser(req.getUsername());
        if (user == null || !passwordEncoder.matches(req.getPassword(), user.getPassword())) {
            throw DesktopSessionException.auth("invalid credentials");
        }
        if (user.getStatus() != null && user.getStatus() == 0) {
            throw DesktopSessionException.auth("account disabled");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureTable(conn);
            revokeActiveDevice(conn, user.getId(), req.getDeviceId().trim());
            return issueSession(conn, user, req.getDeviceId().trim(), req.getDeviceName());
        } catch (SQLException e) {
            throw DesktopSessionException.unavailable("login failed: " + e.getMessage());
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public DesktopSessionDTO.TokenPairView refresh(DesktopSessionDTO.RefreshRequest req) {
        if (req == null || isBlank(req.getRefreshToken()) || isBlank(req.getDeviceId())) {
            throw DesktopSessionException.validation("refreshToken and deviceId required");
        }
        String deviceId = req.getDeviceId().trim();
        String refreshHash = sha256(req.getRefreshToken());
        if (!isBlank(req.getRefreshAttemptId())) {
            AttemptReplay replay = refreshAttempts.get(req.getRefreshAttemptId());
            if (replay != null && replay.expiresAtMillis > System.currentTimeMillis()) {
                if (!Objects.equals(replay.refreshTokenHash, refreshHash)
                        || !Objects.equals(replay.deviceId, deviceId)) {
                    throw DesktopSessionException.auth("refreshAttemptId credential mismatch");
                }
                return replay.pair;
            }
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureTable(conn);
            SessionRow row = findByRefreshHash(conn, refreshHash);
            if (row == null) {
                throw DesktopSessionException.auth("refresh token invalid");
            }
            if (row.revokedAt != null) {
                throw DesktopSessionException.revoked("session revoked");
            }
            if (row.refreshExpiresAt.before(Timestamp.from(Instant.now()))) {
                throw DesktopSessionException.expired("refresh token expired");
            }
            if (!row.deviceId.equals(deviceId)) {
                throw DesktopSessionException.auth("deviceId mismatch");
            }
            Instant now = Instant.now();
            String access = newToken();
            String refresh = newToken();
            Timestamp accessExp = Timestamp.from(now.plus(ACCESS_TTL_SECONDS, ChronoUnit.SECONDS));
            Timestamp refreshExp = Timestamp.from(now.plus(REFRESH_TTL_SECONDS, ChronoUnit.SECONDS));
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE im_desktop_session
                    SET access_token_hash=?, refresh_token_hash=?, access_expires_at=?, refresh_expires_at=?,
                        version=version+1, last_seen_at=?
                    WHERE session_id=? AND version=? AND revoked_at IS NULL
                    """)) {
                ps.setString(1, sha256(access));
                ps.setString(2, sha256(refresh));
                ps.setTimestamp(3, accessExp);
                ps.setTimestamp(4, refreshExp);
                ps.setTimestamp(5, Timestamp.from(now));
                ps.setString(6, row.sessionId);
                ps.setLong(7, row.version);
                int updated = ps.executeUpdate();
                if (updated == 0) {
                    throw DesktopSessionException.conflict("refresh version conflict, retry");
                }
            }
            expireCachedAccess(row.sessionId);
            SysUserEntity user = sysUserDao.selectById(row.userId);
            if (user == null) {
                throw DesktopSessionException.auth("user not found");
            }
            cacheAccess(row.sessionId, access, user, ACCESS_TTL_SECONDS);
            DesktopSessionDTO.TokenPairView pair = pairView(row.sessionId, row.userId, row.deviceId,
                    access, refresh, accessExp, refreshExp);
            if (!isBlank(req.getRefreshAttemptId())) {
                refreshAttempts.put(req.getRefreshAttemptId(),
                        new AttemptReplay(System.currentTimeMillis() + REFRESH_ATTEMPT_TTL_MS,
                                refreshHash, deviceId, pair));
            }
            return pair;
        } catch (SQLException e) {
            throw DesktopSessionException.unavailable("refresh failed: " + e.getMessage());
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public void logoutByAccessToken(Long userId, String accessToken) {
        if (userId == null) {
            throw DesktopSessionException.auth("login required");
        }
        if (isBlank(accessToken)) {
            throw DesktopSessionException.validation("access token required");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureTable(conn);
            String sessionId = findSessionIdByAccessHash(conn, userId, sha256(accessToken));
            if (sessionId == null) {
                throw DesktopSessionException.notFound("session not found");
            }
            String deviceId = lookupDeviceId(conn, userId, sessionId);
            revokeSession(conn, userId, sessionId);
            tokenStoreCache.deleteUser(accessToken);
            redisUtils.delete(SESSION_ACCESS_KEY + sessionId);
            // 与主动 revoke 一致：提交后再广播，踢掉各节点 WS
            publishRevokedAfterCommit(userId, sessionId, deviceId);
        } catch (SQLException e) {
            throw DesktopSessionException.unavailable("logout failed");
        }
    }

    @Transactional(readOnly = true)
    public List<DesktopSessionDTO.SessionView> listSessions(Long userId, String accessToken) {
        if (userId == null) {
            throw DesktopSessionException.auth("login required");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureTable(conn);
            String currentSessionId = isBlank(accessToken)
                    ? null
                    : findSessionIdByAccessHash(conn, userId, sha256(accessToken));
            List<DesktopSessionDTO.SessionView> list = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT session_id, user_id, device_id, device_name, created_at, last_seen_at, revoked_at
                    FROM im_desktop_session WHERE user_id=? ORDER BY created_at DESC
                    """)) {
                ps.setLong(1, userId);
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        if (rs.getTimestamp("revoked_at") != null) {
                            continue;
                        }
                        DesktopSessionDTO.SessionView v = new DesktopSessionDTO.SessionView();
                        v.setSessionId(rs.getString("session_id"));
                        v.setUserId(Long.toString(rs.getLong("user_id")));
                        v.setDeviceId(rs.getString("device_id"));
                        v.setDeviceName(rs.getString("device_name"));
                        Timestamp created = rs.getTimestamp("created_at");
                        Timestamp seen = rs.getTimestamp("last_seen_at");
                        v.setCreatedAt(created == null ? null : created.toInstant().toString());
                        v.setLastSeenAt(seen == null ? null : seen.toInstant().toString());
                        v.setCurrent(currentSessionId != null && currentSessionId.equals(v.getSessionId()));
                        list.add(v);
                    }
                }
            }
            return list;
        } catch (SQLException e) {
            throw DesktopSessionException.unavailable("list sessions failed");
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public void revoke(Long userId, String sessionId) {
        if (userId == null) {
            throw DesktopSessionException.auth("login required");
        }
        if (isBlank(sessionId)) {
            throw DesktopSessionException.validation("sessionId required");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureTable(conn);
            String deviceId = lookupDeviceId(conn, userId, sessionId);
            revokeSession(conn, userId, sessionId);
            publishRevokedAfterCommit(userId, sessionId, deviceId);
        } catch (SQLException e) {
            throw DesktopSessionException.unavailable("revoke failed");
        }
    }

    private String lookupDeviceId(Connection conn, long userId, String sessionId) {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT device_id FROM im_desktop_session WHERE user_id=? AND session_id=? LIMIT 1")) {
            ps.setLong(1, userId);
            ps.setString(2, sessionId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next() ? rs.getString(1) : null;
            }
        } catch (SQLException e) {
            return null;
        }
    }

    /** 仅在事务提交成功后广播，避免回滚后仍踢线。 */
    private void publishRevokedAfterCommit(long userId, String sessionId, String deviceId) {
        Runnable publish = () -> publishRevoked(userId, sessionId, deviceId);
        if (TransactionSynchronizationManager.isSynchronizationActive()) {
            TransactionSynchronizationManager.registerSynchronization(new TransactionSynchronization() {
                @Override
                public void afterCommit() {
                    publish.run();
                }
            });
        } else {
            publish.run();
        }
    }

    private void publishRevoked(long userId, String sessionId, String deviceId) {
        try {
            Map<String, Object> body = new LinkedHashMap<>();
            body.put("userId", userId);
            body.put("sessionId", sessionId);
            body.put("deviceId", deviceId == null ? "" : deviceId);
            redisUtils.convertAndSend("im:session:revoked", JsonUtils.toJsonString(body));
        } catch (Exception ignored) {
            // 通知丢失时由 Token 缓存失效和发送前校验补偿
        }
    }

    private SysUserEntity resolveUser(String usernameOrPhone) {
        SysUserEntity user = sysUserDao.getByUsername(usernameOrPhone);
        if (user == null) {
            user = sysUserDao.findByUsername(usernameOrPhone);
        }
        if (user == null) {
            user = sysUserDao.getUserDetailByPhone(usernameOrPhone);
        }
        return user;
    }

    private DesktopSessionDTO.TokenPairView issueSession(Connection conn, SysUserEntity user,
                                                         String deviceId, String deviceName) throws SQLException {
        Instant now = Instant.now();
        String sessionId = "ds_" + IdWorker.getIdStr();
        String access = newToken();
        String refresh = newToken();
        Timestamp accessExp = Timestamp.from(now.plus(ACCESS_TTL_SECONDS, ChronoUnit.SECONDS));
        Timestamp refreshExp = Timestamp.from(now.plus(REFRESH_TTL_SECONDS, ChronoUnit.SECONDS));
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_desktop_session(
                  session_id, user_id, device_id, device_name, access_token_hash, refresh_token_hash,
                  access_expires_at, refresh_expires_at, version, created_at, last_seen_at)
                VALUES (?,?,?,?,?,?,?,?,1,?,?)
                """)) {
            ps.setString(1, sessionId);
            ps.setLong(2, user.getId());
            ps.setString(3, deviceId);
            ps.setString(4, deviceName);
            ps.setString(5, sha256(access));
            ps.setString(6, sha256(refresh));
            ps.setTimestamp(7, accessExp);
            ps.setTimestamp(8, refreshExp);
            ps.setTimestamp(9, Timestamp.from(now));
            ps.setTimestamp(10, Timestamp.from(now));
            ps.executeUpdate();
        }
        cacheAccess(sessionId, access, user, ACCESS_TTL_SECONDS);
        return pairView(sessionId, user.getId(), deviceId, access, refresh, accessExp, refreshExp);
    }

    private void revokeActiveDevice(Connection conn, long userId, String deviceId) throws SQLException {
        List<String> sessionIds = new ArrayList<>();
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT session_id FROM im_desktop_session
                WHERE user_id=? AND device_id=? AND revoked_at IS NULL
                """)) {
            ps.setLong(1, userId);
            ps.setString(2, deviceId);
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    sessionIds.add(rs.getString(1));
                }
            }
        }
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_desktop_session SET revoked_at=?
                WHERE user_id=? AND device_id=? AND revoked_at IS NULL
                """)) {
            ps.setTimestamp(1, Timestamp.from(Instant.now()));
            ps.setLong(2, userId);
            ps.setString(3, deviceId);
            ps.executeUpdate();
        }
        for (String sid : sessionIds) {
            expireCachedAccess(sid);
        }
    }

    private void revokeSession(Connection conn, long userId, String sessionId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_desktop_session SET revoked_at=?
                WHERE user_id=? AND session_id=? AND revoked_at IS NULL
                """)) {
            ps.setTimestamp(1, Timestamp.from(Instant.now()));
            ps.setLong(2, userId);
            ps.setString(3, sessionId);
            int n = ps.executeUpdate();
            if (n == 0) {
                throw DesktopSessionException.notFound("session not found or already revoked");
            }
        }
        expireCachedAccess(sessionId);
    }

    private void expireCachedAccess(String sessionId) {
        Object raw = redisUtils.get(SESSION_ACCESS_KEY + sessionId);
        if (raw instanceof String access && !access.isBlank()) {
            tokenStoreCache.deleteUser(access);
        }
        redisUtils.delete(SESSION_ACCESS_KEY + sessionId);
    }

    private SessionRow findByRefreshHash(Connection conn, String refreshHash) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT session_id, user_id, device_id, version, refresh_expires_at, revoked_at
                FROM im_desktop_session WHERE refresh_token_hash=? LIMIT 1
                """)) {
            ps.setString(1, refreshHash);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                return new SessionRow(
                        rs.getString("session_id"),
                        rs.getLong("user_id"),
                        rs.getString("device_id"),
                        rs.getLong("version"),
                        rs.getTimestamp("refresh_expires_at"),
                        rs.getTimestamp("revoked_at")
                );
            }
        }
    }

    private String findSessionIdByAccessHash(Connection conn, long userId, String accessHash) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT session_id FROM im_desktop_session
                WHERE user_id=? AND access_token_hash=? AND revoked_at IS NULL LIMIT 1
                """)) {
            ps.setLong(1, userId);
            ps.setString(2, accessHash);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next() ? rs.getString("session_id") : null;
            }
        }
    }

    private void cacheAccess(String sessionId, String accessToken, SysUserEntity user, long ttlSeconds) {
        UserDetail detail = toUserDetail(user);
        tokenStoreCache.saveUser(accessToken, detail, ttlSeconds);
        redisUtils.set(SESSION_ACCESS_KEY + sessionId, accessToken, ttlSeconds);
    }

    static UserDetail toUserDetail(SysUserEntity user) {
        UserDetail detail = new UserDetail();
        detail.setId(user.getId());
        detail.setUsername(user.getUsername());
        detail.setRealName(user.getRealName());
        detail.setHeadUrl(user.getHeadUrl());
        detail.setGender(user.getGender());
        detail.setEmail(user.getEmail());
        detail.setMobile(user.getMobile());
        detail.setDeptId(user.getDeptId());
        detail.setStatus(user.getStatus());
        detail.setSuperAdmin(user.getSuperAdmin());
        detail.setEnabled(user.getStatus() == null || user.getStatus() != 0);
        detail.setAuthoritySet(Set.of());
        return detail;
    }

    private static DesktopSessionDTO.TokenPairView pairView(String sessionId, long userId, String deviceId,
                                                            String access, String refresh,
                                                            Timestamp accessExp, Timestamp refreshExp) {
        DesktopSessionDTO.TokenPairView v = new DesktopSessionDTO.TokenPairView();
        v.setSessionId(sessionId);
        v.setUserId(Long.toString(userId));
        v.setDeviceId(deviceId);
        v.setAccessToken(access);
        v.setRefreshToken(refresh);
        v.setAccessExpiresAt(accessExp.toInstant().toString());
        v.setRefreshExpiresAt(refreshExp.toInstant().toString());
        return v;
    }

    private void ensureTable(Connection conn) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT 1 FROM information_schema.tables WHERE table_schema=DATABASE() AND table_name='im_desktop_session'")) {
            try (ResultSet rs = ps.executeQuery()) {
                if (rs.next()) {
                    return;
                }
            }
        }
        try (var st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_desktop_session (
                      session_id VARCHAR(64) NOT NULL,
                      user_id BIGINT NOT NULL,
                      device_id VARCHAR(128) NOT NULL,
                      device_name VARCHAR(128) NULL,
                      access_token_hash CHAR(64) NOT NULL,
                      refresh_token_hash CHAR(64) NOT NULL,
                      access_expires_at DATETIME(3) NOT NULL,
                      refresh_expires_at DATETIME(3) NOT NULL,
                      revoked_at DATETIME(3) NULL,
                      active_flag CHAR(1) GENERATED ALWAYS AS (CASE WHEN revoked_at IS NULL THEN 'Y' ELSE NULL END) STORED,
                      version BIGINT NOT NULL DEFAULT 1,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      last_seen_at DATETIME(3) NULL,
                      PRIMARY KEY (session_id),
                      UNIQUE KEY uk_user_device_active (user_id, device_id, active_flag),
                      KEY idx_refresh_hash (refresh_token_hash),
                      KEY idx_user (user_id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4
                    """);
        }
    }

    static String sha256(String raw) {
        try {
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            return HexFormat.of().formatHex(md.digest(raw.getBytes(StandardCharsets.UTF_8)));
        } catch (Exception e) {
            throw new IllegalStateException(e);
        }
    }

    private static String newToken() {
        byte[] buf = new byte[32];
        new SecureRandom().nextBytes(buf);
        return HexFormat.of().formatHex(buf);
    }

    private static boolean isBlank(String s) {
        return s == null || s.isBlank();
    }

    @Override
    public DesktopSessionException classify(String accessToken) {
        if (accessToken == null || accessToken.isBlank()) {
            return DesktopSessionException.auth("login required");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureTable(conn);
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT revoked_at, access_expires_at
                    FROM im_desktop_session
                    WHERE access_token_hash=?
                    LIMIT 1
                    """)) {
                ps.setString(1, sha256(accessToken));
                try (ResultSet rs = ps.executeQuery()) {
                    if (!rs.next()) {
                        return DesktopAccessDecisions.decide(false, false, null, Instant.now());
                    }
                    Timestamp revoked = rs.getTimestamp("revoked_at");
                    Timestamp expires = rs.getTimestamp("access_expires_at");
                    return DesktopAccessDecisions.decide(
                            true,
                            revoked != null,
                            expires == null ? null : expires.toInstant(),
                            Instant.now());
                }
            }
        } catch (SQLException e) {
            return DesktopSessionException.unavailable("session lookup failed");
        }
    }

    /**
     * 刷新仍存在的桌面 access token 缓存中的头像。缺少、过期或已删除的缓存不会被重建，TTL 使用剩余秒数。
     */
    public void refreshCachedHeadUrl(long userId, String headUrl) {
        if (headUrl == null || headUrl.isBlank()) {
            return;
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureTable(conn);
            List<String> sessionIds = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT session_id FROM im_desktop_session
                    WHERE user_id=? AND revoked_at IS NULL AND access_expires_at > ?
                    """)) {
                ps.setLong(1, userId);
                ps.setTimestamp(2, Timestamp.from(Instant.now()));
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        sessionIds.add(rs.getString(1));
                    }
                }
            }
            List<String> tokens = DesktopHeadUrlCache.accessTokens(sessionIds,
                    sessionId -> redisUtils.get(SESSION_ACCESS_KEY + sessionId));
            DesktopHeadUrlCache.refresh(tokens, userId, headUrl, new DesktopHeadUrlCache.TokenCache() {
                @Override
                public UserDetail getUser(String accessToken) {
                    return tokenStoreCache.getUser(accessToken);
                }

                @Override
                public Long getExpire(String accessToken) {
                    return tokenStoreCache.getExpire(accessToken);
                }

                @Override
                public void saveUser(String accessToken, UserDetail user, long expireSeconds) {
                    tokenStoreCache.saveUser(accessToken, user, expireSeconds);
                }
            });
        } catch (SQLException e) {
            throw new IllegalStateException("avatar cache refresh failed");
        }
    }

    private record SessionRow(String sessionId, long userId, String deviceId, long version,
                              Timestamp refreshExpiresAt, Timestamp revokedAt) {
    }

    private record AttemptReplay(long expiresAtMillis, String refreshTokenHash, String deviceId,
                                 DesktopSessionDTO.TokenPairView pair) {
    }
}
