package com.shutu.gateway.filter;

import org.springframework.cloud.gateway.filter.GatewayFilterChain;
import org.springframework.cloud.gateway.filter.GlobalFilter;
import org.springframework.core.Ordered;
import org.springframework.core.io.buffer.DataBuffer;
import org.springframework.http.HttpHeaders;
import org.springframework.http.HttpStatus;
import org.springframework.http.MediaType;
import org.springframework.stereotype.Component;
import org.springframework.web.server.ServerWebExchange;
import reactor.core.publisher.Mono;

import java.nio.charset.StandardCharsets;

@Component
public class GatewayImRouteGuardFilter implements GlobalFilter, Ordered {

    @Override
    public Mono<Void> filter(ServerWebExchange exchange, GatewayFilterChain chain) {
        String path = exchange.getRequest().getURI().getPath();
        if (GatewayImRouteGuard.internalPath(path)) {
            exchange.getResponse().setStatusCode(HttpStatus.NOT_FOUND);
            return exchange.getResponse().setComplete();
        }
        var httpMethod = exchange.getRequest().getMethod();
        if (GatewayImRouteGuard.avatarUpload(httpMethod == null ? "" : httpMethod.name(), path)
                && GatewayImRouteGuard.contentLengthExceeds(
                exchange.getRequest().getHeaders().getFirst(HttpHeaders.CONTENT_LENGTH),
                GatewayImRouteGuard.AVATAR_MAX_CONTENT_LENGTH)) {
            return fileTooLarge(exchange);
        }
        return chain.filter(exchange);
    }

    @Override
    public int getOrder() {
        return Ordered.HIGHEST_PRECEDENCE;
    }

    private static Mono<Void> fileTooLarge(ServerWebExchange exchange) {
        String requestId = exchange.getRequest().getHeaders().getFirst("X-Request-Id");
        String json = "{\"code\":\"FILE_TOO_LARGE\",\"message\":\"file exceeds max size\",\"requestId\":"
                + (requestId == null ? "null" : "\"" + requestId.replace("\"", "") + "\"")
                + ",\"retryable\":false}";
        byte[] bytes = json.getBytes(StandardCharsets.UTF_8);
        exchange.getResponse().setStatusCode(HttpStatus.PAYLOAD_TOO_LARGE);
        exchange.getResponse().getHeaders().setContentType(MediaType.APPLICATION_JSON);
        DataBuffer buffer = exchange.getResponse().bufferFactory().wrap(bytes);
        return exchange.getResponse().writeWith(Mono.just(buffer));
    }
}
