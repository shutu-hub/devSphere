# 同频会话置顶 UI Design Freeze

> 实现状态注记（2026-12-18）：本文是 `im-conversation-pin` 的历史设计冻结。其 `PUT /v1/rooms/{room_id}/pin` 已在 `openim-im-parity` 任务 7.4 删除；当前最终写入入口为 `PATCH /v1/conversations/{room_id}`（见 [会话契约](openim-conversations-contract.md)），Web API/Main 白名单已迁移，完整会话 UI 由任务 11.7 对账。以下冻结内容仅作历史设计与 UI 交互依据保留。

日期：2026-12-16；适用：`im-conversation-pin`；状态：**设计冻结**。依据：[会话置顶设计](../../openspec/changes/im-conversation-pin/design.md)、[规格](../../openspec/changes/im-conversation-pin/specs/conversation-pin/spec.md)、[会话状态调研](../refactor/wechat-im-parity/research/03-conversation-actions.md)、[Lead 裁决](../refactor/wechat-im-parity/phase-1-decisions.md)、[Chat Design Freeze](chat-ui-design-contract.md) 与 [Web 设计](../refactor/wechat-im-parity/design-drafts/web-design.md)。本文件只冻结会话置顶 UI；DND/通知/置顶消息等不属于本切片。

## 1. Surface 与交互

- 复用现有会话列表和会话行，不新增页面/窗口/导航项。会话行操作菜单（现有或既有 DropdownMenu 体系）增加“置顶”/“取消置顶”，仅对当前 active 房间显示；不可用/失败时给出真实原因。
- 置顶状态用文本/可访问名称与图标表达；禁止仅用颜色。会话行保留标题、摘要、时间、未读点和选中态；置顶不改变消息内容。
- 置顶会话在客户端完整房间目录上排在最前；同组保持既有 `(last_activity_at DESC, id DESC)`。没有完整目录时不假装全局已排序；同步/加载中保留真实状态与顺序，不删除未出现会话。
- “置顶”指会话置顶，不是消息置顶；不添加置顶消息/公告/通知/免打扰入口。无置顶数量上限 UI。

## 2. 数据与状态合同

- 使用 `PUT /v1/rooms/{room_id}/pin`（只允许 active 成员）；成功响应提供 `membership_epoch`、`pinned`、`preferences_version`。客户端在收到符合版本守卫的真实响应后可更新置顶/排序，随后仍以完整 `/v1/sync` 房间摘要收敛；旧同步摘要不得覆盖新版本。
- 置顶/取消是目标态请求，不做基于旧状态的乐观翻牌；操作中禁用同一房间的重复置顶动作，显示真实“正在更新…”；失败保留权威状态并显示错误/重试。网络未知结果不自动重发，刷新同步后以服务端为准。
- 合并守卫顺序：先按 `membership_epoch`/活动关系拒绝旧 epoch，再按 `preferences_version` 接受同 epoch 的新置顶；`acl_version` 不因置顶变化。重入/新 epoch 默认未置顶；旧 epoch 摘要不复活。
- 写操作不产生 WS 帧/Outbox/控制流；WS 仍 v2、sync/room token 仍 v3（pin 不升版本）。不改变消息、已读/未读、待发、连接和聊天滚动。
- 错误：权限/非成员/解散/404 显示真实状态；依赖不可用提供重试/刷新；不泄露内部英文/堆栈/token。重连后完整同步并再次按版本渲染。

## 3. Main、组件与无障碍

- Main 既有受控聊天路由白名单/参数校验增加 `PUT /v1/rooms/{room_id}/pin` 的路径和 `{pinned:boolean}` body；token 仍只在 Main；renderer 不接触 token/原始 IPC；不新增文件/网络/IPC 通道，不改 G2/Files 的 CSP。
- 沿用现有 Button/DropdownMenu 等 shadcn 官方源码与 Tailwind 语义 token；不引入第二 UI/状态/图标库，不自写基础控件或新动画。
- 菜单可键盘打开、方向键导航、Enter/Space 执行、Escape 关闭并归还焦点；置顶状态有可访问名称（“置顶会话/取消置顶”及当前状态）；操作目标约 44px，对比度 ≥4.5:1，支持 reduced-motion；失败/进行中使用 `role=alert`/`status` 文本，不只颜色。
- 窄屏 390px 单栏与桌面 960×640/1280×800/1440×900 均无横向溢出；操作不改变菜单/行的焦点稳定性，移除/重排时焦点不丢到 body。

## 4. 验收

- 真实打包 Electron（普通 ACL 临时路径、保持 sandbox）连接真实 Identity/Collaboration/Realtime/PG/Redis/NATS：真实账号置顶/取消、跨设备/重连、重入新 epoch 重置、退出/切换账号清理、非成员/失败、完整目录排序、旧摘要不覆盖新版本。
- 真实 API/DB 验证只更新 active membership 的偏好字段，no-op 不增版本；不产生消息/事件/Outbox/控制/WS 帧；所有相关运行时 SQL 有 EXPLAIN/真实 P99 证据（见 pin change）。
- 记录真实截图、键盘/焦点、对比度、390px/桌面检查；不得用 mock/浏览器 fixture 代替最终 Electron 证据。最终独立验收由未参与实现的新 Agent 签署；通过不自动授权提交/推送/归档/部署。
