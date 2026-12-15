package com.shutu.im.web;

import com.shutu.im.application.ImCallCommandService;
import com.shutu.im.application.ImCallIceService;
import com.shutu.im.application.ImCallQueryService;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImActors;
import com.shutu.im.protocol.ImCallRequests;
import com.shutu.im.protocol.ImCallViews;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImViews;
import lombok.RequiredArgsConstructor;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestBody;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RestController;

/**
 * 通话 HTTP 契约层：只做参数绑定与身份获取，业务全部下沉到 application 层。
 */
@RestController
@RequestMapping(ImIdRules.HTTP_NAMESPACE + "/calls")
@RequiredArgsConstructor
public class ImCallController {

    private final ImCallCommandService commandService;
    private final ImCallQueryService queryService;
    private final ImCallIceService iceService;

    @GetMapping("/ice-servers")
    public ImCallViews.IceServerConfig iceServers() {
        ImActor actor = ImActors.requireCurrent();
        return iceService.iceServers(actor.userId());
    }

    @PostMapping
    public ImCallViews.CallView create(@RequestBody ImCallRequests.CreateCall body) {
        return commandService.create(ImActors.requireCurrent(), body);
    }

    @GetMapping("/history")
    public ImViews.CursorPage<ImCallViews.CallView> history(@RequestParam(required = false) String cursor,
                                                            @RequestParam(required = false) Integer limit) {
        return queryService.history(ImActors.requireCurrent(), cursor, limit);
    }

    @GetMapping("/{callId}")
    public ImCallViews.CallView get(@PathVariable String callId) {
        return queryService.get(ImActors.requireCurrent(), callId);
    }

    @PostMapping("/{callId}/accept")
    public ImCallViews.CallView accept(@PathVariable String callId,
                                       @RequestBody(required = false) ImCallRequests.CallAction body) {
        return commandService.accept(ImActors.requireCurrent(), callId);
    }

    @PostMapping("/{callId}/reject")
    public ImCallViews.CallView reject(@PathVariable String callId,
                                       @RequestBody(required = false) ImCallRequests.CallAction body) {
        String reason = body == null ? null : body.reason();
        return commandService.reject(ImActors.requireCurrent(), callId, reason);
    }

    @PostMapping("/{callId}/hangup")
    public ImCallViews.CallView hangup(@PathVariable String callId,
                                       @RequestBody(required = false) ImCallRequests.CallAction body) {
        return commandService.hangup(ImActors.requireCurrent(), callId);
    }
}
