package com.shutu.im.web;

import com.shutu.im.application.ImConversationService;
import com.shutu.im.domain.ImActors;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import lombok.RequiredArgsConstructor;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.*;

import java.util.Map;

/**
 * /im/v1 会话 HTTP 入口。
 */
@RestController
@RequestMapping(ImIdRules.HTTP_NAMESPACE + "/conversations")
@RequiredArgsConstructor
public class ImConversationController {

    private final ImConversationService conversationService;

    @GetMapping
    public ImViews.CursorPage<ImViews.ConversationView> list(
            @RequestParam(required = false) String cursor,
            @RequestParam(required = false) Integer limit,
            @RequestParam(required = false) String filter) {
        return conversationService.list(ImActors.requireCurrent(), cursor, limit, filter);
    }

    @GetMapping("/{roomId}")
    public ImViews.ConversationView get(@PathVariable String roomId) {
        return conversationService.get(ImActors.requireCurrent(), roomId);
    }

    @PatchMapping("/{roomId}/preferences")
    public ImViews.ConversationView preferences(@PathVariable String roomId,
                                                @RequestBody ImRequests.UpdatePreferences body) {
        return conversationService.updatePreferences(ImActors.requireCurrent(), roomId, body);
    }

    @PostMapping("/{roomId}/clear")
    public ResponseEntity<Void> clear(@PathVariable String roomId,
                                      @RequestBody(required = false) Map<String, String> body) {
        String mutationId = body == null ? null : body.get("clientMutationId");
        conversationService.clearHistory(ImActors.requireCurrent(), roomId, mutationId);
        return ResponseEntity.noContent().build();
    }

    @PostMapping("/{roomId}/read")
    public ResponseEntity<Void> read(@PathVariable String roomId,
                                     @RequestBody ImRequests.ReportRead body) {
        String seq = body == null ? null : body.messageSeq();
        conversationService.reportRead(ImActors.requireCurrent(), roomId, seq);
        return ResponseEntity.noContent().build();
    }
}
