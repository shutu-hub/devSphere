package com.shutu.im.web;

import com.shutu.im.application.ImContactService;
import com.shutu.im.application.ImContactTagService;
import com.shutu.im.domain.ImActors;
import com.shutu.im.protocol.ImContactRequests;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import lombok.RequiredArgsConstructor;
import org.springframework.web.bind.annotation.DeleteMapping;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PatchMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.PutMapping;
import org.springframework.web.bind.annotation.RequestBody;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RestController;

import java.util.List;
import java.util.Map;

@RestController
@RequestMapping(ImIdRules.HTTP_NAMESPACE)
@RequiredArgsConstructor
public class ImContactController {

    private final ImContactService contactService;
    private final ImContactTagService contactTagService;

    @GetMapping("/contacts")
    public List<ImViews.ContactView> contacts(@RequestParam(required = false) String tagId) {
        return contactService.listContacts(ImActors.requireCurrent(), tagId);
    }

    @GetMapping("/users/search")
    public List<ImViews.ContactView> search(@RequestParam("q") String q) {
        return contactService.searchUsers(ImActors.requireCurrent(), q);
    }

    @GetMapping("/users/{userId}/card")
    public ImViews.ContactView card(@PathVariable String userId) {
        return contactService.card(ImActors.requireCurrent(), userId);
    }

    @PostMapping("/contact-requests")
    public ImViews.NoticeView request(@RequestBody ImRequests.ContactRequest body) {
        return contactService.createRequest(ImActors.requireCurrent(), body);
    }

    @PostMapping("/contact-requests/{noticeId}/resolve")
    public ImViews.NoticeView resolve(@PathVariable String noticeId,
                                      @RequestBody ImRequests.ResolveContactRequest body) {
        return contactService.resolve(ImActors.requireCurrent(), noticeId, body);
    }

    // ------------------------------------------------------------ 联系人标签

    @GetMapping("/contact-tags")
    public List<ImViews.ContactTagView> tags() {
        return contactTagService.list(ImActors.requireCurrent());
    }

    @PostMapping("/contact-tags")
    public ImViews.ContactTagView createTag(@RequestBody ImContactRequests.CreateContactTag body) {
        return contactTagService.create(ImActors.requireCurrent(), body);
    }

    @PatchMapping("/contact-tags/{tagId}")
    public ImViews.ContactTagView updateTag(@PathVariable String tagId,
                                            @RequestBody ImContactRequests.UpdateContactTag body) {
        return contactTagService.update(ImActors.requireCurrent(), tagId, body);
    }

    @DeleteMapping("/contact-tags/{tagId}")
    public Map<String, Object> deleteTag(@PathVariable String tagId) {
        contactTagService.delete(ImActors.requireCurrent(), tagId);
        return Map.of("tagId", tagId, "deleted", true);
    }

    /** 全量替换某位好友的标签集合。 */
    @PutMapping("/contacts/{userId}/tags")
    public Map<String, Object> setContactTags(@PathVariable String userId,
                                              @RequestBody ImContactRequests.SetContactTags body) {
        List<String> tagIds = contactTagService.setTags(ImActors.requireCurrent(), userId, body);
        return Map.of("userId", userId, "tagIds", tagIds);
    }
}
