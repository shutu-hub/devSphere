package com.shutu.im.web;

import com.shutu.im.application.ImGroupService;
import com.shutu.im.domain.ImActors;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import lombok.RequiredArgsConstructor;
import org.springframework.web.bind.annotation.*;

import java.util.List;
import java.util.Map;

@RestController
@RequestMapping(ImIdRules.HTTP_NAMESPACE + "/groups")
@RequiredArgsConstructor
public class ImGroupController {

    private final ImGroupService groupService;

    @PostMapping
    public Map<String, Object> create(@RequestBody ImRequests.CreateGroup body) {
        return groupService.createGroup(ImActors.requireCurrent(), body);
    }

    @PatchMapping("/{roomId}")
    public Map<String, Object> update(@PathVariable String roomId, @RequestBody Map<String, Object> body) {
        return groupService.updateProfile(ImActors.requireCurrent(), roomId, body);
    }

    @PostMapping("/{roomId}/members")
    public List<ImViews.MemberView> invite(@PathVariable String roomId,
                                           @RequestBody ImRequests.InviteMembers body) {
        return groupService.invite(ImActors.requireCurrent(), roomId, body);
    }
}
