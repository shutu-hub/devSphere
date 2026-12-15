package com.shutu.im.web;

import com.shutu.im.application.ImReceptionCommandService;
import com.shutu.im.application.ImReceptionQueryService;
import com.shutu.im.domain.ImActors;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import lombok.RequiredArgsConstructor;
import org.springframework.web.bind.annotation.*;

import java.util.List;

@RestController
@RequestMapping(ImIdRules.HTTP_NAMESPACE + "/reception-agents")
@RequiredArgsConstructor
public class ImReceptionAgentController {

    private final ImReceptionCommandService commandService;
    private final ImReceptionQueryService queryService;

    @PatchMapping("/me/status")
    public ImViews.ReceptionAgentView updateMyStatus(
            @RequestBody ImRequests.UpdateReceptionAgentStatus body,
            @RequestParam(required = false) String receptionPointId) {
        Long pointId = receptionPointId == null || receptionPointId.isBlank()
                ? null
                : ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("receptionPointId", receptionPointId));
        return commandService.updateMyStatus(ImActors.requireCurrent(), body, pointId);
    }

    @GetMapping
    public List<ImViews.ReceptionAgentView> list(@RequestParam String receptionPointId) {
        return queryService.listAgents(ImActors.requireCurrent(), receptionPointId);
    }
}
