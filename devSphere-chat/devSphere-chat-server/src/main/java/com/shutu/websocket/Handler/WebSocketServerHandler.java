package com.shutu.websocket.Handler;

import cn.hutool.extra.spring.SpringUtil;
import cn.hutool.json.JSONObject;
import cn.hutool.json.JSONUtil;
import com.shutu.im.ws.ImWsV2Service;
import com.shutu.model.enums.ws.WSReqTypeEnum;
import com.shutu.model.vo.ws.request.WSBaseReq;
import com.shutu.websocket.service.WebSocketService;
import io.netty.channel.Channel;
import io.netty.channel.ChannelHandlerContext;
import io.netty.channel.SimpleChannelInboundHandler;
import io.netty.handler.codec.http.websocketx.TextWebSocketFrame;
import io.netty.handler.codec.http.websocketx.WebSocketServerProtocolHandler;
import io.netty.handler.timeout.IdleState;
import io.netty.handler.timeout.IdleStateEvent;
import lombok.extern.slf4j.Slf4j;

/**
 * 兼容旧帧与 v2 帧。v2（version=2）投递业务池，不在 event loop 上做 DB/远程调用。
 */
@Slf4j
public class WebSocketServerHandler extends SimpleChannelInboundHandler<TextWebSocketFrame> {

    @Override
    public void handlerAdded(ChannelHandlerContext ctx) {
    }

    @Override
    public void exceptionCaught(ChannelHandlerContext ctx, Throwable cause) {
        log.error("Netty 发生异常，连接即将关闭: {}", ctx.channel().id(), cause);
        ctx.close();
    }

    @Override
    public void userEventTriggered(ChannelHandlerContext ctx, Object evt) throws Exception {
        if (evt instanceof WebSocketServerProtocolHandler.HandshakeComplete) {
            getService().connect(ctx.channel());
            getV2().register(ctx.channel());
        }
        if (evt instanceof IdleStateEvent event) {
            if (event.state() == IdleState.READER_IDLE) {
                log.info("连接读空闲超时，关闭连接: {}", ctx.channel().id());
                ctx.close();
            }
        } else if (!(evt instanceof WebSocketServerProtocolHandler.HandshakeComplete)) {
            super.userEventTriggered(ctx, evt);
        }
    }

    @Override
    public void handlerRemoved(ChannelHandlerContext ctx) {
        Channel channel = ctx.channel();
        getV2().unregister(channel);
        getService().removed(channel);
    }

    @Override
    protected void channelRead0(ChannelHandlerContext ctx, TextWebSocketFrame frame) {
        String text = frame.text();
        if (isV2Frame(text)) {
            // 仅投递，解析/落库在业务线程池
            getV2().handleTextAsync(ctx.channel(), text);
            return;
        }
        WSBaseReq wsBaseRequest = JSONUtil.toBean(text, WSBaseReq.class);
        WSReqTypeEnum wsReqTypeEnum = WSReqTypeEnum.of(wsBaseRequest.getType());
        switch (wsReqTypeEnum) {
            case CHAT -> getService().sendMessage(ctx.channel(), wsBaseRequest);
            case RTC_SIGNAL -> getService().handleRtcSignal(ctx.channel(), wsBaseRequest);
            case HEARTBEAT -> getService().heartbeat(ctx.channel());
            default -> {
            }
        }
    }

    private static boolean isV2Frame(String text) {
        try {
            JSONObject obj = JSONUtil.parseObj(text);
            return obj.getInt("version", -1) == 2;
        } catch (Exception e) {
            return false;
        }
    }

    private WebSocketService getService() {
        return SpringUtil.getBean(WebSocketService.class);
    }

    private ImWsV2Service getV2() {
        return SpringUtil.getBean(ImWsV2Service.class);
    }
}
