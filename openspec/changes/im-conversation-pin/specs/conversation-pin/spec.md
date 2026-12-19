# Spec Delta

## Purpose

为每个当前 active 成员提供持久、跨设备一致、按版本可合并的会话置顶设置，并在不改变消息/已读/权限事实的前提下让客户端正确排序和展示。

## ADDED Requirements

### Requirement: active 成员可以置顶或取消置顶自己的会话
系统 SHALL 只允许当前 active 成员设置自己对 active direct/group 房间的置顶目标值；目标值 SHALL 以服务端持久化记录为准，并在成功响应和后续 `/v1/sync` 房间摘要 membership 中返回 `pinned` 与 `preferences_version`。非成员、已离开、已被移除、不存在的房间或已解散房间 SHALL 被拒绝且不修改任何偏好；重复设置同一目标值 SHALL 幂等返回当前状态且不递增版本。设置置顶 SHALL NOT 修改消息 `room_seq`、`last_change_seq`、`last_activity_at`、已读/未读、成员/角色、禁言、群资料、消息/事件/Outbox/控制流或产生 WebSocket 帧。

#### Scenario: 置顶并跨设备同步
- **WHEN** 当前 active 成员 A 将自己的 direct/group 会话置顶成功，另一设备随后执行完整同步
- **THEN** 两台设备都从服务端得到同一 `pinned=true` 与单调递增的 `preferences_version`，不依赖客户端本地猜测或新 WS 帧

#### Scenario: 取消置顶与幂等
- **WHEN** A 对已置顶的会话取消置顶，或重复提交同一 `pinned` 目标值
- **THEN** 取消后真实状态为 `pinned=false` 且版本仅在值变化时递增；重复请求不产生额外版本、事件或消息副作用

#### Scenario: 非 active 成员或无权限
- **WHEN** 已离开、被移除、已解散房间的旧成员或非成员调用置顶，或房间不存在
- **THEN** 系统返回真实权限/未找到错误，数据库偏好、房间与消息均不变化

#### Scenario: 重入与新 epoch 重置
- **WHEN** 用户离开后重新加入同一群并取得新的 `membership_epoch`
- **THEN** 新 epoch 的默认偏好为 `pinned=false/preferences_version=1`，旧 epoch 的置顶摘要不得在新 epoch 复活或覆盖

### Requirement: 置顶状态按版本合并并保持排序一致
客户端 SHALL 只在完整房间目录上按 `pinned DESC, last_activity_at DESC, id DESC` 排序置顶会话；服务端 `GET /v1/rooms` 的既有活动排序游标和 `/v1/sync` 目录键集行为 SHALL NOT 改变。客户端 SHALL 按 `membership_epoch`、`acl_version` 与 `preferences_version` 守卫合并房间摘要/置顶响应，拒绝迟到旧值；写入成功后可立即使用符合版本守卫的真实响应更新，或在后续完整同步后替换，不得让旧同步摘要覆盖新置顶。`preferences_version` SHALL 只随该成员的真实置顶目标值变化递增。

#### Scenario: 迟到摘要不覆盖新置顶
- **WHEN** 置顶请求成功并返回新版本后，旧房间同步摘要较晚到达且版本更旧
- **THEN** 客户端保留新置顶，不把界面翻回旧状态；同版本/新版本响应按真实值更新

#### Scenario: 重连/完整同步后排序
- **WHEN** 客户端重连并完成房间目录同步，目录同时包含置顶和未置顶会话
- **THEN** 置顶会话排在未置顶会话之前，同组按既有活动时间/ID 规则排序，且不丢失未读/草稿/待发状态

### Requirement: 置顶操作具有真实的客户端反馈与无障碍状态
Electron 会话行 SHALL 提供可键盘触发的“置顶/取消置顶”真实操作与失败重试/刷新路径；操作中显示待确认状态，服务端权限/版本/网络失败不伪造成功。置顶/未置顶状态 SHALL 通过可访问名称/文本表达，不能仅靠颜色或图标；不新增 DND/通知入口。该操作 SHALL 不影响既有聊天、已读、重连、账号切换与 pending 行为。

#### Scenario: 置顶失败
- **WHEN** 客户端置顶请求因权限、409 或依赖不可用失败
- **THEN** 界面显示真实错误并保留权威旧状态，允许重试/刷新，不把会话本地固定到顶部

#### Scenario: 键盘和辅助技术
- **WHEN** 用户只用键盘打开会话操作菜单、置顶/取消置顶并用屏幕阅读器查看状态
- **THEN** 菜单与操作可访问、焦点可归还、名称表达当前置顶状态，操作后不丢失焦点位置
