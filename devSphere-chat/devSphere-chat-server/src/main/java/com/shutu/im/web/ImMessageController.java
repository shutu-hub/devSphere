package com.shutu.im.web;

import com.shutu.im.application.ImAttachmentContentService;
import com.shutu.im.application.ImMessageCommandService;
import com.shutu.im.application.ImMessageQueryService;
import com.shutu.im.application.ImRealtimePushService;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImActors;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import lombok.RequiredArgsConstructor;
import org.springframework.core.io.Resource;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.*;

import java.util.Map;

/**
 * /im/v1 消息 HTTP 入口。仅认证上下文、参数校验与应用服务调用。
 */
@RestController
@RequestMapping(ImIdRules.HTTP_NAMESPACE)
@RequiredArgsConstructor
public class ImMessageController {

    private final ImMessageCommandService commandService;
    private final ImMessageQueryService queryService;
    private final ImAttachmentContentService attachmentContentService;
    private final ImRealtimePushService realtimePushService;

    @PostMapping("/messages")
    public ImViews.MessageView send(@RequestBody ImRequests.SendMessage body) {
        ImActor actor = ImActors.requireCurrent();
        ImViews.MessageView view = commandService.send(actor, body);
        realtimePushService.notifyMessageCreated(view, actor.userId());
        return view;
    }

    @GetMapping("/rooms/{roomId}/messages")
    public ImViews.CursorPage<ImViews.MessageView> history(
            @PathVariable String roomId,
            @RequestParam(required = false) String cursor,
            @RequestParam(required = false) Integer limit) {
        return queryService.history(ImActors.requireCurrent(), roomId, cursor, limit);
    }

    @GetMapping("/rooms/{roomId}/messages/{messageId}")
    public ImViews.MessageView getOne(@PathVariable String roomId, @PathVariable String messageId) {
        return queryService.getMessage(ImActors.requireCurrent(), roomId, messageId);
    }

    @PostMapping("/rooms/{roomId}/messages/{messageId}/recall")
    public ImViews.MessageView recall(@PathVariable String roomId,
                                      @PathVariable String messageId,
                                      @RequestBody Map<String, String> body) {
        String mutationId = body == null ? null : body.get("clientMutationId");
        return commandService.recall(ImActors.requireCurrent(), roomId, messageId, mutationId);
    }

    @GetMapping("/rooms/{roomId}/search")
    public ImViews.CursorPage<ImViews.MessageView> search(
            @PathVariable String roomId,
            @RequestParam("q") String q,
            @RequestParam(required = false) String cursor) {
        return queryService.search(ImActors.requireCurrent(), roomId, q, cursor);
    }

    @GetMapping("/rooms/{roomId}/files")
    public ImViews.CursorPage<ImViews.AttachmentView> files(@PathVariable String roomId) {
        return queryService.listFiles(ImActors.requireCurrent(), roomId);
    }

    @GetMapping("/rooms/{roomId}/attachments/{attachmentId}/content")
    public ResponseEntity<Resource> attachmentContent(@PathVariable String roomId,
                                                      @PathVariable String attachmentId) {
        return attachmentContentService.download(ImActors.requireCurrent(), roomId, attachmentId);
    }
}
