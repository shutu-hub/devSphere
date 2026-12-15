package com.shutu.im.desktop;

import com.shutu.commons.security.user.SecurityUser;
import com.shutu.commons.security.utils.TokenUtils;
import com.shutu.model.dto.DesktopSessionDTO;
import io.swagger.v3.oas.annotations.Operation;
import io.swagger.v3.oas.annotations.tags.Tag;
import jakarta.servlet.http.HttpServletRequest;
import lombok.RequiredArgsConstructor;
import org.springframework.http.HttpStatus;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestBody;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RestController;

import java.util.List;

@RestController
@RequiredArgsConstructor
@Tag(name = "auth-desktop")
@RequestMapping("/auth/desktop/v1/sessions")
public class DesktopSessionController {

    private final DesktopSessionService desktopSessionService;

    @PostMapping("/login")
    @Operation(summary = "桌面登录签发会话")
    public DesktopSessionDTO.TokenPairView login(@RequestBody DesktopSessionDTO.LoginRequest req) {
        return desktopSessionService.login(req);
    }

    @PostMapping("/refresh")
    @Operation(summary = "刷新轮换（短窗口幂等回放）")
    public DesktopSessionDTO.TokenPairView refresh(@RequestBody DesktopSessionDTO.RefreshRequest req) {
        return desktopSessionService.refresh(req);
    }

    @PostMapping("/logout")
    @Operation(summary = "退出当前会话")
    public ResponseEntity<Void> logout(HttpServletRequest request) {
        Long userId = SecurityUser.getUserId();
        String accessToken = TokenUtils.getAccessToken(request);
        desktopSessionService.logoutByAccessToken(userId, accessToken);
        return ResponseEntity.status(HttpStatus.NO_CONTENT).build();
    }

    @GetMapping
    @Operation(summary = "设备列表")
    public List<DesktopSessionDTO.SessionView> list(HttpServletRequest request) {
        Long userId = SecurityUser.getUserId();
        String accessToken = TokenUtils.getAccessToken(request);
        return desktopSessionService.listSessions(userId, accessToken);
    }

    @PostMapping("/{sessionId}/revoke")
    @Operation(summary = "按设备撤销")
    public ResponseEntity<Void> revoke(@PathVariable String sessionId) {
        Long userId = SecurityUser.getUserId();
        desktopSessionService.revoke(userId, sessionId);
        return ResponseEntity.status(HttpStatus.NO_CONTENT).build();
    }
}
