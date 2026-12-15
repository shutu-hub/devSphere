package com.shutu.im.web;

import com.shutu.im.application.ImFavoriteService;
import com.shutu.im.application.ImForwardService;
import com.shutu.im.application.ImMessageDeletionService;
import com.shutu.im.application.ImReminderService;
import com.shutu.im.application.ImTranslationService;
import com.shutu.im.domain.ImActors;
import com.shutu.im.protocol.ImActionRequests;
import com.shutu.im.protocol.ImActionViews;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImViews;
import lombok.RequiredArgsConstructor;
import org.springframework.web.bind.annotation.DeleteMapping;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestBody;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RestController;

import java.util.Map;

/**
 * 消息操作 HTTP 入口：个人删除、批量删除、转发、翻译、收藏、提醒。
 * 仅做参数绑定与身份获取，全部业务在 application 层。
 */
@RestController
@RequestMapping(ImIdRules.HTTP_NAMESPACE)
@RequiredArgsConstructor
public class ImMessageActionController {

    private final ImMessageDeletionService deletionService;
    private final ImForwardService forwardService;
    private final ImFavoriteService favoriteService;
    private final ImTranslationService translationService;
    private final ImReminderService reminderService;

    // ---------------------------------------------------------------- 删除

    @DeleteMapping("/rooms/{roomId}/messages/{messageId}")
    public ImActionViews.DeleteResultView delete(@PathVariable String roomId,
                                                 @PathVariable String messageId) {
        return deletionService.delete(ImActors.requireCurrent(), roomId, messageId);
    }

    @PostMapping("/rooms/{roomId}/messages/batch-delete")
    public ImActionViews.BatchDeleteResultView batchDelete(@PathVariable String roomId,
                                                           @RequestBody ImActionRequests.BatchDelete body) {
        return deletionService.batchDelete(ImActors.requireCurrent(), roomId, body);
    }

    // ---------------------------------------------------------------- 转发

    @PostMapping("/rooms/{sourceRoomId}/messages/forward")
    public ImActionViews.ForwardResultView forward(@PathVariable String sourceRoomId,
                                                   @RequestBody ImActionRequests.ForwardMessages body) {
        return forwardService.forward(ImActors.requireCurrent(), sourceRoomId, body);
    }

    // ---------------------------------------------------------------- 翻译

    @PostMapping("/rooms/{roomId}/messages/{messageId}/translate")
    public ImActionViews.TranslationView translate(@PathVariable String roomId,
                                                   @PathVariable String messageId,
                                                   @RequestBody ImActionRequests.TranslateMessage body) {
        return translationService.translate(ImActors.requireCurrent(), roomId, messageId, body);
    }

    // ---------------------------------------------------------------- 收藏

    @PostMapping("/favorites")
    public ImActionViews.FavoriteView addFavorite(@RequestBody ImActionRequests.CreateFavorite body) {
        return favoriteService.add(ImActors.requireCurrent(), body);
    }

    @DeleteMapping("/favorites/{messageId}")
    public Map<String, Object> removeFavorite(@PathVariable String messageId) {
        return favoriteService.remove(ImActors.requireCurrent(), messageId);
    }

    @GetMapping("/favorites")
    public ImViews.CursorPage<ImActionViews.FavoriteView> listFavorites(
            @RequestParam(required = false) String cursor,
            @RequestParam(required = false) Integer limit) {
        return favoriteService.list(ImActors.requireCurrent(), cursor, limit);
    }

    // ---------------------------------------------------------------- 提醒

    @PostMapping("/reminders")
    public ImActionViews.ReminderView createReminder(@RequestBody ImActionRequests.CreateReminder body) {
        return reminderService.create(ImActors.requireCurrent(), body);
    }

    @DeleteMapping("/reminders/{reminderId}")
    public Map<String, Object> cancelReminder(@PathVariable String reminderId) {
        return reminderService.cancel(ImActors.requireCurrent(), reminderId);
    }

    @GetMapping("/reminders")
    public ImViews.CursorPage<ImActionViews.ReminderView> listReminders(
            @RequestParam(required = false) String status,
            @RequestParam(required = false) String cursor,
            @RequestParam(required = false) Integer limit) {
        return reminderService.list(ImActors.requireCurrent(), status, cursor, limit);
    }
}
