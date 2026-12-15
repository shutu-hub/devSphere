package com.shutu.im.application;

import com.shutu.im.protocol.ImCallSignal;
import com.shutu.im.protocol.ImCallSignalType;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.model.enums.ws.WSReqTypeEnum;
import com.shutu.model.vo.ws.request.WSBaseReq;
import com.shutu.model.vo.ws.response.WSBaseResp;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.data.redis.core.StringRedisTemplate;
import org.springframework.stereotype.Component;

import java.time.Duration;

/**
 * 旧 WS RTC_SIGNAL 信令入口：解析、限流、身份与成员校验、注入 callId、决定投递目标。
 * <p>
 * 本类不直接推送（避免与 WebSocketServiceImpl 形成循环依赖），由调用方根据返回的
 * {@link RouteResult} 执行 sendToUid。所有方法均为非阻塞的纯 CPU 计算，调用方必须仍放在
 * WS_EXECUTOR 上执行。
 */
@Component
public class ImCallSignalRouter {

    private static final Logger log = LoggerFactory.getLogger(ImCallSignalRouter.class);
    private static final ImProtocolCodec CODEC = new ImProtocolCodec();

    private static final int WINDOW_10S_LIMIT = 30;
    private static final int WINDOW_60S_LIMIT = 300;

    private final ImCallCommandService commandService;
    private final ImCallRuntimeRegistry registry;
    private final StringRedisTemplate redis;

    public ImCallSignalRouter(ImCallCommandService commandService,
                              ImCallRuntimeRegistry registry,
                              StringRedisTemplate redis) {
        this.commandService = commandService;
        this.registry = registry;
        this.redis = redis;
    }

    /**
     * @return 需要转发的目标与帧；返回 null 表示丢弃（无目标、被限流、校验失败或功能关闭时不转发）
     */
    public RouteResult route(long senderId, WSBaseReq request) {
        if (request == null) {
            return null;
        }
        Long target = request.getUserId();
        if (target == null || target <= 0 || target == senderId) {
            return null;
        }
        if (!commandService.enabled()) {
            // 功能关闭时保留原透传行为，便于回退
            return new RouteResult(target, rtcFrame(request.getData()), 0L);
        }
        if (ImCallSignal.rawSize(request.getData()) > ImCallSignal.MAX_PAYLOAD_BYTES) {
            log.warn("rtc signal too large sender={} target={} size={}",
                    senderId, target, ImCallSignal.rawSize(request.getData()));
            return null;
        }

        ImCallSignal signal;
        try {
            signal = ImCallSignal.parse(CODEC.mapper(), request.getData(), senderId);
        } catch (ImProtocolException ex) {
            log.warn("rtc signal rejected sender={} target={} code={} message={}",
                    senderId, target, ex.getCode(), ex.getMessage());
            return null;
        }

        if (rateLimited(senderId)) {
            log.warn("rtc signal rate limited sender={}", senderId);
            return null;
        }

        if (signal.type() == ImCallSignalType.CANDIDATE) {
            return routeCandidate(senderId, target, signal);
        }

        try {
            long callId = commandService.resolveForSignal(signal, target);
            registry.register(callId, commandService.participantsOf(callId));
            return new RouteResult(target, rtcFrame(signal.jsonWithCallId(callId)), callId);
        } catch (ImProtocolException ex) {
            log.info("rtc signal not forwarded sender={} target={} type={} code={} message={}",
                    senderId, target, signal.type(), ex.getCode(), ex.getMessage());
            return null;
        }
    }

    /**
     * 候选信令量最大：已知会话走内存快路径，未知会话直接透传（前端不依赖 callId）。
     */
    private RouteResult routeCandidate(long senderId, long target, ImCallSignal signal) {
        Long callId = signal.callId();
        if (callId != null && registry.known(callId) && !registry.isParticipant(callId, senderId)) {
            log.info("candidate from non-participant sender={} callId={}", senderId, callId);
            return null;
        }
        return new RouteResult(target, rtcFrame(signal.rawJson()), callId == null ? 0L : callId);
    }

    private boolean rateLimited(long userId) {
        if (redis == null) {
            return false;
        }
        try {
            long window10 = System.currentTimeMillis() / 10_000L;
            long window60 = System.currentTimeMillis() / 60_000L;
            String key10 = "im:call:rl:" + userId + ":10s:" + window10;
            String key60 = "im:call:rl:" + userId + ":60s:" + window60;
            Long c10 = redis.opsForValue().increment(key10);
            if (c10 != null && c10 == 1L) {
                redis.expire(key10, Duration.ofSeconds(15));
            }
            Long c60 = redis.opsForValue().increment(key60);
            if (c60 != null && c60 == 1L) {
                redis.expire(key60, Duration.ofSeconds(75));
            }
            return (c10 != null && c10 > WINDOW_10S_LIMIT) || (c60 != null && c60 > WINDOW_60S_LIMIT);
        } catch (Exception ex) {
            // Redis 故障时放行，避免通话完全不可用
            log.warn("rtc signal rate limit unavailable, fail-open userId={}", userId, ex);
            return false;
        }
    }

    private static WSBaseResp<String> rtcFrame(String data) {
        WSBaseResp<String> resp = new WSBaseResp<>();
        resp.setType(WSReqTypeEnum.RTC_SIGNAL.getType());
        resp.setData(data);
        return resp;
    }

    public record RouteResult(long targetUserId, WSBaseResp<String> frame, long callId) {
    }
}
