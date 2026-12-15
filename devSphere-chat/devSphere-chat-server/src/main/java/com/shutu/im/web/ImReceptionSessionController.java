package com.shutu.im.web;

import com.shutu.im.application.ImReceptionCommandService;
import com.shutu.im.application.ImReceptionQueryService;
import com.shutu.im.domain.ImActors;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import lombok.RequiredArgsConstructor;
import org.springframework.web.bind.annotation.*;

@RestController
@RequestMapping(ImIdRules.HTTP_NAMESPACE + "/reception-sessions")
@RequiredArgsConstructor
public class ImReceptionSessionController {

    private final ImReceptionCommandService commandService;
    private final ImReceptionQueryService queryService;

    @PostMapping
    public ImViews.ReceptionSessionView create(@RequestBody ImRequests.CreateReceptionSession body) {
        return commandService.createSession(ImActors.requireCurrent(), body);
    }

    @GetMapping
    public ImViews.CursorPage<ImViews.ReceptionSessionView> list(
            @RequestParam(required = false) String receptionPointId,
            @RequestParam(required = false) String status,
            @RequestParam(required = false) String cursor,
            @RequestParam(required = false) Integer limit) {
        return queryService.listSessions(ImActors.requireCurrent(), receptionPointId, status, cursor, limit);
    }

    @GetMapping("/{sessionId}")
    public ImViews.ReceptionSessionView get(@PathVariable String sessionId) {
        return queryService.getSession(ImActors.requireCurrent(), sessionId);
    }

    @PostMapping("/{sessionId}/claim")
    public ImViews.ReceptionSessionView claim(@PathVariable String sessionId,
                                              @RequestBody ImRequests.ReceptionSessionAction body) {
        return commandService.claim(ImActors.requireCurrent(), sessionId, body);
    }

    @PostMapping("/{sessionId}/release")
    public ImViews.ReceptionSessionView release(@PathVariable String sessionId,
                                                @RequestBody ImRequests.ReceptionSessionAction body) {
        return commandService.release(ImActors.requireCurrent(), sessionId, body);
    }

    @PostMapping("/{sessionId}/assign")
    public ImViews.ReceptionSessionView assign(@PathVariable String sessionId,
                                               @RequestBody ImRequests.ReceptionSessionAction body) {
        return commandService.assign(ImActors.requireCurrent(), sessionId, body);
    }

    @PostMapping("/{sessionId}/pause")
    public ImViews.ReceptionSessionView pause(@PathVariable String sessionId,
                                              @RequestBody ImRequests.ReceptionSessionAction body) {
        return commandService.pause(ImActors.requireCurrent(), sessionId, body);
    }

    @PostMapping("/{sessionId}/resume")
    public ImViews.ReceptionSessionView resume(@PathVariable String sessionId,
                                               @RequestBody ImRequests.ReceptionSessionAction body) {
        return commandService.resume(ImActors.requireCurrent(), sessionId, body);
    }

    @PostMapping("/{sessionId}/close")
    public ImViews.ReceptionSessionView close(@PathVariable String sessionId,
                                              @RequestBody ImRequests.ReceptionSessionAction body) {
        return commandService.close(ImActors.requireCurrent(), sessionId, body);
    }

    @PostMapping("/{sessionId}/reopen")
    public ImViews.ReceptionSessionView reopen(@PathVariable String sessionId,
                                               @RequestBody ImRequests.ReceptionSessionAction body) {
        return commandService.reopen(ImActors.requireCurrent(), sessionId, body);
    }

    @GetMapping("/{sessionId}/audit")
    public ImViews.CursorPage<ImViews.ReceptionAuditView> audit(
            @PathVariable String sessionId,
            @RequestParam(required = false) String cursor,
            @RequestParam(required = false) Integer limit) {
        return queryService.listAudit(ImActors.requireCurrent(), sessionId, cursor, limit);
    }
}
