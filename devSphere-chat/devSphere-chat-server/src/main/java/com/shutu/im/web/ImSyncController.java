package com.shutu.im.web;

import com.shutu.im.application.ImSyncService;
import com.shutu.im.domain.ImActors;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImViews;
import lombok.RequiredArgsConstructor;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RestController;

/**
 * Bootstrap 与事件增量同步入口。
 */
@RestController
@RequestMapping(ImIdRules.HTTP_NAMESPACE)
@RequiredArgsConstructor
public class ImSyncController {

    private final ImSyncService syncService;

    @GetMapping("/sync/bootstrap")
    public ImViews.BootstrapView bootstrap() {
        return syncService.bootstrap(ImActors.requireCurrent());
    }

    @GetMapping("/sync/user-events")
    public ImViews.CursorPage<ImViews.SyncEventView> userEvents(
            @RequestParam(required = false) String cursor,
            @RequestParam(required = false) Integer limit) {
        return syncService.userEvents(ImActors.requireCurrent(), cursor, limit);
    }

    @GetMapping("/rooms/{roomId}/events")
    public ImViews.CursorPage<ImViews.SyncEventView> roomEvents(
            @PathVariable String roomId,
            @RequestParam(required = false) String cursor,
            @RequestParam(required = false) Integer limit) {
        return syncService.roomEvents(ImActors.requireCurrent(), roomId, cursor, limit);
    }
}
