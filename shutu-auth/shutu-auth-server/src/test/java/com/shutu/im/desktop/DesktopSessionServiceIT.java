package com.shutu.im.desktop;

import com.shutu.commons.security.cache.TokenStoreCache;
import com.shutu.commons.tools.redis.RedisUtils;
import com.shutu.dao.SysUserDao;
import com.shutu.model.dto.DesktopSessionDTO;
import com.shutu.model.entity.SysUserEntity;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.springframework.jdbc.datasource.DriverManagerDataSource;
import org.springframework.security.crypto.bcrypt.BCryptPasswordEncoder;
import org.springframework.security.crypto.password.PasswordEncoder;
import org.testcontainers.containers.MySQLContainer;
import org.testcontainers.junit.jupiter.Container;
import org.testcontainers.junit.jupiter.Testcontainers;

import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.Statement;
import java.util.List;
import java.util.Properties;

import static org.junit.jupiter.api.Assertions.*;
import static org.mockito.ArgumentMatchers.*;
import static org.mockito.Mockito.*;

/**
 * 桌面会话：同设备唯一活跃、多设备隔离撤销、refreshAttemptId 短窗口回放。
 */
@Testcontainers(disabledWithoutDocker = true)
class DesktopSessionServiceIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("auth_desktop")
            .withUsername("im")
            .withPassword("im-test-pass");

    private DesktopSessionService service;
    private TokenStoreCache tokenStoreCache;
    private PasswordEncoder passwordEncoder;
    private SysUserEntity user;

    @BeforeEach
    void setUp() throws Exception {
        assertTrue(MYSQL.isRunning());
        Properties props = new Properties();
        props.setProperty("user", MYSQL.getUsername());
        props.setProperty("password", MYSQL.getPassword());
        props.setProperty("useSSL", "false");
        props.setProperty("allowPublicKeyRetrieval", "true");
        try (Connection conn = DriverManager.getConnection(MYSQL.getJdbcUrl(), props);
             Statement st = conn.createStatement()) {
            st.execute("DROP TABLE IF EXISTS im_desktop_session");
        }

        passwordEncoder = new BCryptPasswordEncoder();
        user = new SysUserEntity();
        user.setId(1001L);
        user.setUsername("alice");
        user.setPassword(passwordEncoder.encode("secret"));
        user.setStatus(1);

        SysUserDao sysUserDao = mock(SysUserDao.class);
        when(sysUserDao.getByUsername("alice")).thenReturn(user);
        when(sysUserDao.selectById(1001L)).thenReturn(user);

        tokenStoreCache = mock(TokenStoreCache.class);
        RedisUtils redisUtils = mock(RedisUtils.class);

        DriverManagerDataSource ds = new DriverManagerDataSource();
        ds.setUrl(MYSQL.getJdbcUrl());
        ds.setUsername(MYSQL.getUsername());
        ds.setPassword(MYSQL.getPassword());
        ds.setDriverClassName("com.mysql.cj.jdbc.Driver");

        service = new DesktopSessionService(ds, sysUserDao, passwordEncoder, tokenStoreCache, redisUtils);
    }

    @Test
    void loginRefreshReplayAndRevokeIsolation() {
        DesktopSessionDTO.LoginRequest loginA = new DesktopSessionDTO.LoginRequest();
        loginA.setUsername("alice");
        loginA.setPassword("secret");
        loginA.setDeviceId("device-a");
        loginA.setDeviceName("Laptop A");
        DesktopSessionDTO.TokenPairView pairA = service.login(loginA);
        assertNotNull(pairA.getSessionId());
        assertNotNull(pairA.getAccessToken());
        assertEquals(64, DesktopSessionService.sha256(pairA.getAccessToken()).length());
        verify(tokenStoreCache).saveUser(eq(pairA.getAccessToken()), any(), eq(DesktopSessionService.ACCESS_TTL_SECONDS));

        DesktopSessionDTO.LoginRequest loginB = new DesktopSessionDTO.LoginRequest();
        loginB.setUsername("alice");
        loginB.setPassword("secret");
        loginB.setDeviceId("device-b");
        loginB.setDeviceName("Laptop B");
        DesktopSessionDTO.TokenPairView pairB = service.login(loginB);
        assertNotEquals(pairA.getSessionId(), pairB.getSessionId());

        List<DesktopSessionDTO.SessionView> sessions = service.listSessions(1001L, pairA.getAccessToken());
        assertEquals(2, sessions.size());
        assertTrue(sessions.stream().anyMatch(DesktopSessionDTO.SessionView::isCurrent));

        // 同设备再登录：旧会话撤销，新会话生效
        DesktopSessionDTO.TokenPairView pairA2 = service.login(loginA);
        assertNotEquals(pairA.getSessionId(), pairA2.getSessionId());
        DesktopSessionException revoked = assertThrows(DesktopSessionException.class, () -> {
            DesktopSessionDTO.RefreshRequest bad = new DesktopSessionDTO.RefreshRequest();
            bad.setRefreshToken(pairA.getRefreshToken());
            bad.setDeviceId("device-a");
            service.refresh(bad);
        });
        assertEquals("SESSION_REVOKED", revoked.getCode());

        // refreshAttemptId 回放
        DesktopSessionDTO.RefreshRequest refresh = new DesktopSessionDTO.RefreshRequest();
        refresh.setRefreshToken(pairB.getRefreshToken());
        refresh.setDeviceId("device-b");
        refresh.setRefreshAttemptId("attempt-1");
        DesktopSessionDTO.TokenPairView refreshed = service.refresh(refresh);
        DesktopSessionDTO.TokenPairView replay = service.refresh(refresh);
        assertEquals(refreshed.getAccessToken(), replay.getAccessToken());
        assertEquals(refreshed.getRefreshToken(), replay.getRefreshToken());

        // 撤销 B 不影响 A2
        service.revoke(1001L, pairB.getSessionId());
        DesktopSessionDTO.RefreshRequest refreshA2 = new DesktopSessionDTO.RefreshRequest();
        refreshA2.setRefreshToken(pairA2.getRefreshToken());
        refreshA2.setDeviceId("device-a");
        DesktopSessionDTO.TokenPairView stillOk = service.refresh(refreshA2);
        assertNotNull(stillOk.getAccessToken());

        service.logoutByAccessToken(1001L, stillOk.getAccessToken());
        verify(tokenStoreCache).deleteUser(stillOk.getAccessToken());
        List<DesktopSessionDTO.SessionView> afterLogout = service.listSessions(1001L, stillOk.getAccessToken());
        assertTrue(afterLogout.stream().noneMatch(s -> s.getSessionId().equals(pairA2.getSessionId())));
    }
}
