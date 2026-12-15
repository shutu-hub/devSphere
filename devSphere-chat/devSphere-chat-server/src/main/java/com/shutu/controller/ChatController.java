package com.shutu.controller;

import com.baomidou.mybatisplus.extension.plugins.pagination.Page;
import com.shutu.commons.security.user.SecurityUser;
import com.shutu.commons.tools.utils.Result;
import com.shutu.commons.tools.validator.ValidatorUtils;
import com.shutu.commons.tools.validator.group.DefaultGroup;
import com.shutu.model.dto.chat.CursorPage;
import com.shutu.model.dto.chat.GroupCreateRequestDTO;
import com.shutu.model.dto.chat.MessageQueryRequest;
import com.shutu.model.dto.chat.SearchRequestDTO;
import com.shutu.model.vo.friend.AddFriendVo;
import com.shutu.model.vo.friend.FriendContentVo;
import com.shutu.model.vo.room.RoomVo;
import com.shutu.model.vo.ws.response.ChatMessageResp;
import com.shutu.service.MessageService;
import com.shutu.service.RoomService;
import io.swagger.v3.oas.annotations.Operation;
import org.springframework.web.bind.annotation.RequestBody;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.web.bind.annotation.*;
import java.util.List;

/**
 * 聊天控制器
 */
@RestController
@RequestMapping("/chat")
@Slf4j
@RequiredArgsConstructor
public class ChatController {

    private final RoomService roomService;
    private final MessageService messageService;

    /**
     * 分页获取用户房间会话列表
     * 
     * @param roomQueryRequest
     * @return
     */
    @PostMapping("/list/page/vo")
    public Result<Page<RoomVo>> listRoomVoByPage(@RequestBody com.shutu.model.dto.chat.RoomQueryRequest roomQueryRequest) {
        Page<RoomVo> roomVoPage = roomService.listRoomVoByPage(roomQueryRequest);
        return new Result<Page<RoomVo>>().ok(roomVoPage);
    }

    /**
     * 获取用户房间消息列表 (游标查询)
     * 
     * @param messageQueryRequest
     * @return
     */
    @PostMapping("/message/page/vo")
    public Result<CursorPage<ChatMessageResp>> listMessageVoByPage(
            @RequestBody MessageQueryRequest messageQueryRequest) {
        CursorPage<ChatMessageResp> cursorPage = messageService.listMessageVoByPage(messageQueryRequest);
        return new Result<CursorPage<ChatMessageResp>>().ok(cursorPage);
    }

    /**
     * 获取好友列表
     * 
     * @return
     */
    @PostMapping("/friend/list/vo")
    public Result<List<FriendContentVo>> listFriendContentVo() {
        List<FriendContentVo> list = roomService.listFriendContentVo();
        return new Result<List<FriendContentVo>>().ok(list);
    }

    /**
     * 创建群聊接口
     * 
     * @param dto 包含群名和好友ID列表
     * @return
     */
    @PostMapping("/group/create")
    @Operation(summary = "创建群聊")
    public Result<RoomVo> createGroup(@RequestBody GroupCreateRequestDTO dto) throws Exception {
        // 校验数据
        ValidatorUtils.validateEntity(dto, DefaultGroup.class);

        // 调用服务层创建群聊
        RoomVo newRoom = roomService.createGroup(dto);
        return new Result<RoomVo>().ok(newRoom);
    }

    /**
     * 搜索可添加的好友(按用户名)或群聊(按ID)
     * 
     * @param searchRequestDTO
     * @return
     */
    @PostMapping("/search/addable")
    public Result<AddFriendVo> searchForAdd(@RequestBody SearchRequestDTO searchRequestDTO) {
        AddFriendVo addFriendVo = roomService.searchForAdd(searchRequestDTO.getQuery());
        return new Result<AddFriendVo>().ok(addFriendVo);
    }

    /**
     * 删除会话 (删除记录)
     */
    @DeleteMapping("/conversation")
    @Operation(summary = "删除会话")
    public Result<Void> deleteConversation(@RequestParam Long roomId) {
        Long loginUserId = SecurityUser.getUserId();
        roomService.deleteSession(roomId, loginUserId);
        return new Result<Void>().ok();
    }

    /**
     * 获取单个房间详情
     * 
     * @param roomId
     * @return
     */
    @GetMapping("/room/detail")
    @Operation(summary = "获取会话详情")
    public Result<RoomVo> getRoomDetail(@RequestParam Long roomId) {
        Long loginUserId = SecurityUser.getUserId();
        RoomVo roomVo = roomService.getRoomDetail(roomId, loginUserId);
        return new Result<RoomVo>().ok(roomVo);
    }

    /**
     * 清空聊天记录
     */
    @PostMapping("/history/clear")
    public Result<Void> clearHistory(@RequestParam Long roomId) {
        roomService.clearHistory(roomId, SecurityUser.getUserId());
        return new Result<Void>().ok();
    }

    /**
     * 搜索聊天记录
     */
    @GetMapping("/history/search")
    public Result<List<ChatMessageResp>> searchHistory(@RequestParam Long roomId, @RequestParam String keyword) {
        List<ChatMessageResp> list = messageService.searchHistory(roomId, keyword);
        return new Result<List<ChatMessageResp>>().ok(list);
    }

    /**
     * 撤回消息。
     *
     * @deprecated 由 {@code POST /im/v1/rooms/{roomId}/messages/{messageId}/recall} 取代：
     * 新接口要求提供 roomId，可同时校验房间成员与消息归属。
     * 本接口仅保留兼容，按 messageId 定位后仍可尝试撤回，建议客户端尽快迁移。
     */
    @Deprecated
    @PostMapping("/message/recall")
    public Result<Void> recallMessage(@RequestParam Long messageId) {
        log.warn("deprecated recall endpoint used, messageId={}", messageId);
        messageService.recallMessage(messageId);
        return new Result<Void>().ok();
    }

    /**
     * 隐藏会话
     */
    @PutMapping("/hide")
    @Operation(summary = "隐藏会话")
    public Result<Void> hideConversation(@RequestParam Long roomId) {
        Long loginUserId = SecurityUser.getUserId();
        roomService.hideSession(roomId, loginUserId);
        return new Result<Void>().ok();
    }
}
