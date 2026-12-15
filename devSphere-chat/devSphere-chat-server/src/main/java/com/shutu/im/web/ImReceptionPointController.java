package com.shutu.im.web;

import com.shutu.im.application.ImReceptionCommandService;
import com.shutu.im.application.ImReceptionQueryService;
import com.shutu.im.domain.ImActors;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import lombok.RequiredArgsConstructor;
import org.springframework.web.bind.annotation.*;

import java.util.Map;

@RestController
@RequestMapping(ImIdRules.HTTP_NAMESPACE + "/reception-points")
@RequiredArgsConstructor
public class ImReceptionPointController {

    private final ImReceptionCommandService commandService;
    private final ImReceptionQueryService queryService;

    @GetMapping
    public ImViews.CursorPage<ImViews.ReceptionPointView> list(
            @RequestParam(required = false) String status,
            @RequestParam(required = false) String cursor,
            @RequestParam(required = false) Integer limit) {
        return queryService.listPoints(ImActors.requireCurrent(), status, cursor, limit);
    }

    @GetMapping("/{receptionPointId}")
    public ImViews.ReceptionPointView get(@PathVariable String receptionPointId) {
        return queryService.getPoint(ImActors.requireCurrent(), receptionPointId);
    }

    @PostMapping
    public ImViews.ReceptionPointView create(@RequestBody ImRequests.CreateReceptionPoint body) {
        return commandService.createPoint(ImActors.requireCurrent(), body);
    }

    @PatchMapping("/{receptionPointId}")
    public ImViews.ReceptionPointView update(@PathVariable String receptionPointId,
                                             @RequestBody ImRequests.UpdateReceptionPoint body) {
        return commandService.updatePoint(ImActors.requireCurrent(), receptionPointId, body);
    }

    @PostMapping("/{receptionPointId}/agents")
    public ImViews.ReceptionAgentView upsertAgent(@PathVariable String receptionPointId,
                                                  @RequestBody ImRequests.UpsertReceptionAgent body) {
        return commandService.upsertAgent(ImActors.requireCurrent(), receptionPointId, body);
    }

    @DeleteMapping("/{receptionPointId}/agents/{agentUserId}")
    public Map<String, Object> revokeAgent(@PathVariable String receptionPointId,
                                           @PathVariable String agentUserId,
                                           @RequestParam String clientMutationId) {
        return commandService.revokeAgent(ImActors.requireCurrent(), receptionPointId, agentUserId,
                clientMutationId);
    }

    @GetMapping("/{receptionPointId}/metrics")
    public ImViews.ReceptionMetricsView metrics(@PathVariable String receptionPointId,
                                                @RequestParam String from,
                                                @RequestParam String to) {
        return queryService.metrics(ImActors.requireCurrent(), receptionPointId, from, to);
    }
}
