package com.shutu.im.desktop;

import com.shutu.commons.security.cache.TokenStoreCache;
import com.shutu.commons.security.user.UserDetail;
import com.shutu.commons.security.utils.TokenUtils;
import com.shutu.commons.tools.utils.JsonUtils;
import jakarta.servlet.FilterChain;
import jakarta.servlet.ServletException;
import jakarta.servlet.http.HttpServletRequest;
import jakarta.servlet.http.HttpServletResponse;
import lombok.RequiredArgsConstructor;
import org.springframework.core.Ordered;
import org.springframework.core.annotation.Order;
import org.springframework.http.MediaType;
import org.springframework.stereotype.Component;
import org.springframework.web.filter.OncePerRequestFilter;

import java.io.IOException;
import java.nio.charset.StandardCharsets;

/**
 * 在安全过滤器之前拒绝头像上传的匿名、过期和撤销会话，并返回桌面错误体。
 * 有效登录仍交给原有 Token 过滤器，不把该接口加入匿名白名单。
 */
@Component
@Order(Ordered.HIGHEST_PRECEDENCE)
@RequiredArgsConstructor
public class DesktopAvatarAuthFilter extends OncePerRequestFilter {

    private final TokenStoreCache tokenStoreCache;
    private final DesktopAccessClassifier classifier;

    @Override
    protected void doFilterInternal(HttpServletRequest request, HttpServletResponse response, FilterChain chain)
            throws ServletException, IOException {
        if (!isAvatarUpload(request)) {
            chain.doFilter(request, response);
            return;
        }
        String accessToken = TokenUtils.getAccessToken(request);
        if (accessToken == null || accessToken.isBlank()) {
            write(response, request, DesktopSessionException.auth("login required"));
            return;
        }
        UserDetail user = tokenStoreCache.getUser(accessToken);
        if (user == null || user.getId() == null) {
            write(response, request, classifier.classify(accessToken));
            return;
        }
        chain.doFilter(request, response);
    }

    static boolean isAvatarUpload(HttpServletRequest request) {
        if (request == null || !"POST".equalsIgnoreCase(request.getMethod())) {
            return false;
        }
        return endsWithAvatar(request.getRequestURI()) || endsWithAvatar(request.getServletPath());
    }

    private static boolean endsWithAvatar(String path) {
        return path != null && path.endsWith("/desktop/v1/me/avatar");
    }

    private static void write(HttpServletResponse response, HttpServletRequest request, DesktopSessionException ex)
            throws IOException {
        response.setStatus(DesktopHttpStatus.of(ex.getCode()).value());
        response.setCharacterEncoding(StandardCharsets.UTF_8.name());
        response.setContentType(MediaType.APPLICATION_JSON_VALUE);
        response.getWriter().write(JsonUtils.toJsonString(ex.toErrorBody(request.getHeader("X-Request-Id"))));
    }
}
