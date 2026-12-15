# 聊天消息操作能力实现方案

- 编写日期：2026-12-12。
- 适用范围：`devSphere-im` 聊天消息右键菜单 11 项能力（复制、放大阅读、翻译、搜一搜、转发、收藏、多选、提醒、引用、撤回、删除）。
- 本文性质：实施规划。文中"新增"均指尚未落地的改造，**不代表已实现**。
- 关联文档：`docs/im/call-backend-design.md`（通话域，已完成）、`docs/im/contracts/http-api.yaml`（接口契约来源）、`docs/im/message-context-menu-implementation-prompt.md`（早期需求提示，非实现证据）。

---

## 目录

1. [目标与适用范围](#1-目标与适用范围)
2. [现状基线](#2-现状基线)
3. [核心功能点与验收标准](#3-核心功能点与验收标准)
4. [技术架构与关键模块划分](#4-技术架构与关键模块划分)
5. [开发阶段与优先级排序](#5-开发阶段与优先级排序)
6. [各阶段交付物与时间节点](#6-各阶段交付物与时间节点)
7. [人员分工与职责](#7-人员分工与职责)
8. [潜在风险与应对措施](#8-潜在风险与应对措施)
9. [测试与上线流程](#9-测试与上线流程)
10. [后续迭代与维护安排](#10-后续迭代与维护安排)
11. [附录：配置项与开关清单](#11-附录配置项与开关清单)

---

## 1. 目标与适用范围

### 1.1 目标

把"消息右键菜单"从一个设计稿里的概念，变成**端到端可用、可灰度、可回滚**的产品能力：

1. 11 个菜单项每一项目前都能从界面点到、点下去有真实结果。
2. 所有涉及数据写入的操作（删除、收藏、提醒、转发、翻译缓存）都有鉴权、幂等与可见性校验。
3. 未实现的菜单项**不允许以假实现出现**（无 `alert`、无硬编码、无"看起来成功"）。
4. 分批灰度，任何一批出问题只需关开关，不回滚表结构。

### 1.2 适用范围

**包含**

- 前端：`dev-sphere-frontend-main` 的消息区右键菜单、批量选择态、引用条、收藏/提醒入口、翻译结果展示。
- 后端：`devSphere-chat-server` 的 `com.shutu.im` 层新增接口与数据表；`com.shutu.controller` 旧接口的兼容适配。
- 数据库：`deploy/sql/im/V011~V015` 增量迁移。
- 契约：`docs/im/contracts/http-api.yaml`、`ws-protocol.md`（新增事件）。

**不包含**

- 消息全文检索引擎（Elasticsearch/Meilisearch）引入——本期沿用 `LIKE` + 索引，预留升级路径。
- 端到端加密、消息内容审核、跨租户能力。
- 语音/视频通话相关改动（已完成，见 `call-backend-design.md`）。
- 移动端与 Web 端的差异化交互（本期以桌面 Electron 为准）。

### 1.3 交付判定

以"用户在桌面客户端右键任意消息，11 项都能得到符合预期的结果"为完成线；任何一项仅 UI 存在而调用链缺失，视为未完成，不得标记已交付。

---

## 2. 现状基线

改造前的事实（已静态核查）：

| 菜单项 | 后端 | 前端 | 基线结论 |
| --- | --- | --- | --- |
| 复制 | 读取链路完备，无需新增 | 无菜单、无剪贴板写入 | 未实现 |
| 放大阅读 | 无需新增 | 点图片可放大（`ImageViewer.vue`），无菜单项、无长文本全文视图 | 部分 |
| 翻译 | 无 Provider、无路由、无表 | 无 | 未实现 |
| 搜一搜 | 旧 `/chat/history/search` 与新 `GET /im/v1/rooms/{roomId}/search` 均已实现且带成员校验 | `searchHistory` 零调用；UI 为 `alert('即将上线')` | 部分 |
| 转发 | 无接口、无 `forwarded_from` 字段 | 无 | 未实现 |
| 收藏 | 无表、无接口 | 无 | 未实现 |
| 多选 | 无批量接口 | 无 | 未实现 |
| 提醒 | 无表、无接口、无调度 | 无 | 未实现 |
| 引用 | 能写入 `reply_msg_id`，查询路径丢弃该值；无"被引用消息可见"校验 | 无引用 UI、store 无状态 | 部分（有缺陷） |
| 撤回 | 完整（仅发送者、2 分钟窗口、事件 + outbox） | `recallMessage` 已定义但零调用 | 部分 |
| 删除 | 仅会话级清空/删会话；无单条删除 | 仅会话级 | 部分 |

**结论：0 项端到端可用，5 项部分实现，6 项未实现。** 前端消息区**根本没有右键菜单本体**，需从零建壳。

### 2.1 可直接复用的资产

| 资产 | 位置 | 复用方式 |
| --- | --- | --- |
| 消息写入闭环 | `ImMessageCommandService#send` | 转发直接复用，不新建发送通道 |
| 幂等键 | `clientMessageId` / `clientMutationId` | 所有写接口沿用 |
| 事件与推送 | `ImEventWriter` + `im_event` + `ImOutboxPublisher` | 收藏/提醒/删除的状态变更走同一套 |
| 游标分页 | `ImCursorCodec` + `ImViews.CursorPage` | 收藏列表、提醒列表 |
| 可见性校验 | `ImAccessPolicy#requireReadableRoom/requireSendableRoom` | 所有消息级接口入口 |
| 消息定位 | 分表规则 `room_id % 3` + archive | 抽成 `ImMessageLocator` 统一封装 |
| 错误映射 | `ImExceptionHandler` | 新增错误码补 409/404 分支 |

---

## 3. 核心功能点与验收标准

> 验收标准一律以"接口返回 + 数据库断言 + 越权用例"三项同时成立为准。

### 3.1 菜单壳与交互框架（前置项）

**功能点**

- 新增 `MessageContextMenu.vue`：按消息类型、发送者、时间窗、权限动态显示/禁用菜单项。
- 新增 `useMessageActions()`：统一动作分发，避免逻辑散落在 `ChatBox.vue`。
- 菜单项支持 `disabled + reason`（如非本人消息禁用"撤回"并提示"仅发送者可撤回"）。
- 键盘可达与 Esc 关闭。

**验收**

- 11 项在不同消息类型（文本/图片/文件/通话记录/系统消息）下显示规则符合下表。
- 无权限项为灰态而非隐藏（避免布局跳动），tooltip 说明原因。
- 菜单打开时点击外部/按 Esc 关闭，不触发消息跳转。

### 3.2 复制

**功能点**

- 文本：复制正文；代码：复制代码块内容；图片/文件：复制文件名或下载链接（按配置）。
- 使用 `navigator.clipboard.writeText`，失败降级为隐藏 textarea + `execCommand`。

**验收**

- 各类型消息复制内容正确；失败时有 toast 提示，不静默。
- 无后端改动。

### 3.3 放大阅读

**功能点**

- 图片：菜单项直接打开 `ImageViewer`（复用已有缩放/旋转）。
- 长文本：新增 `MessageTextDialog.vue`，全屏只读展示完整正文，支持 Esc 关闭与文本选择。

**验收**

- 图片菜单项与点击图片行为一致。
- 超过 500 字的文本消息菜单项可用；内容不被截断。

### 3.4 撤回

**功能点**

- 前端：菜单项 + 二次确认 + 调 `POST /im/v1/rooms/{roomId}/messages/{messageId}/recall`。
- 成功后将本地消息置为 `RECALLED`，展示"已撤回"占位。
- 后端：复用既有实现，**只补前端接入**；若旧接口 `/chat/message/recall` 仍在用，加弃用日志。

**验收**

- 本人 2 分钟内可撤回，超时返回 `MESSAGE_RECALL_EXPIRED`，前端提示剩余窗口已过。
- 非发送者调用返回拒绝，前端该项为灰态。
- 撤回后对端在 1 秒内收到 `MESSAGE_RECALLED` 并更新。
- 撤回后引用/收藏/转发视图显示"消息已撤回"，不展示正文。

### 3.5 搜一搜

**功能点**

- 前端：菜单项打开搜索面板，以当前消息为起点高亮上下文；关键词默认取选中文本或空。
- 调 `GET /im/v1/rooms/{roomId}/search?keyword=&cursor=&limit=`，结果可点击定位到消息并高亮。
- 补充：关键词长度 1~64、禁止空白、限流 20 次/分钟。

**验收**

- `ChatDetailModal` 的 `alert('查找功能即将上线')` 被真实搜索替换。
- 非成员搜索返回统一无权限语义；已撤回消息不出现在结果中。
- 结果游标可翻页直到 `hasMore=false`。
- 空关键词返回 `VALIDATION_FAILED` 而非全量返回。

### 3.6 引用

**功能点**

- 后端修读路径：`ImMessageQueryService` 的 SELECT 补 `reply_msg_id`，`toView` 返回真实 `replyToMessageId`。
- 发送时校验被引用消息：同 room、未被撤回、未超出个人可见边界、未删除。
- 返回 `replyPreview{messageId, fromUserId, kind, snippet}`，前端无需二次请求。
- 前端：选中消息后输入框上方显示引用条，可取消；发送后气泡内展示引用块，点击可定位原消息。

**验收**

- 历史消息引用关系可正确回显（当前恒为 `null` 的缺陷修复）。
- 引用跨房间 messageId 返回 `ROOM_ACCESS_DENIED`。
- 引用已撤回消息返回 `MESSAGE_NOT_FOUND`。
- 引用块在气泡内可折叠，点击跳转并高亮原消息。

### 3.7 个人删除

**功能点**

- 新增表 `im_message_deletion(user_id, message_id, room_id, deleted_at)`，主键 `(user_id, message_id)`。
- 接口 `DELETE /im/v1/rooms/{roomId}/messages/{messageId}`，语义为**仅当前用户不可见**，不物理删除、不影响他人。
- 查询链路统一过滤：`NOT EXISTS (SELECT 1 FROM im_message_deletion WHERE user_id=? AND message_id=?)`。
- 不改变 `room.last_message_seq` 与 `min_visible_seq`；未读数按删除后仍可见的消息计算。
- 可选：`POST /im/v1/messages/batch-delete` 支持一次最多 100 条（供多选使用）。

**验收**

- A 删除后 A 不可见，B 仍可见；`dev_sphere_message_0/1/2` 行数不变。
- 会话列表最后一条消息正确回退到上一条可见消息。
- 已删除消息的引用/收藏/转发返回 `MESSAGE_NOT_FOUND`。
- 重复删除幂等（第二次返回 204/200，不报错）。
- 删除 100 条上限校验生效。

### 3.8 多选

**功能点**

- 前端进入多选态：勾选、全选本屏、批量删除/批量转发/批量收藏、显示已选计数。
- 批量操作走批量接口，失败项单独回报，不做整批静默失败。

**验收**

- 多选态下列表滚动不丢失选中状态；Esc 退出并清空。
- 批量删除 50 条在 1 秒内返回，部分失败返回 `failures[]`。
- 多选与单条菜单互斥，不会同时出现。

### 3.9 转发

**功能点**

- 接口 `POST /im/v1/messages/forward`：`{ sourceRoomId, messageIds[], targetRoomIds[], note?, clientMutationId }`。
- 校验：源房间可读、每条源消息可见、目标房间可写；单次最多 20 条消息 × 10 个目标房间。
- 为每个目标房间复用 `ImMessageCommandService#send` 创建**新消息**；`clientMessageId` 由 `clientMutationId + targetRoomId + sourceMessageId` 派生，保证重试幂等。
- 新增列 `forwarded_from_message_id`、`forwarded_from_room_id`（V011），`body_json` 增 `forwardedFrom`。
- 图片/文件：重建目标房间的附件引用，禁止复用源房间签名 URL。
- 返回逐目标结果：成功 messageId 或失败原因。

**验收**

- 转发不产生源消息副本、目标消息 ID 为新 ID。
- 同一 `clientMutationId` 重试不产生重复消息。
- 非目标房间成员返回该目标失败原因，其余目标仍成功。
- 转发后的附件 URL 属于目标房间上下文，源房间 URL 直连 403。
- 事件与推送走 outbox，目标成员 1 秒内可见。

### 3.10 收藏

**功能点**

- 表 `im_message_favorite(id, user_id, room_id, message_id, created_at)`，唯一键 `(user_id, message_id)`。
- 接口：`POST /im/v1/favorites`、`DELETE /im/v1/favorites/{messageId}`、`GET /im/v1/favorites?cursor=&limit=`。
- **不保存正文快照**：列表查询时回源消息，已撤回/已删除的条目返回 `status=EXPIRED` 并展示占位。
- 收藏总数上限（默认 5000）与分页。

**验收**

- 重复收藏幂等，不产生第二行。
- 列表只返回本人收藏，跨用户查询返回 `AUTH_REQUIRED` 语义。
- 源消息撤回后列表显示"消息已撤回"，不泄露正文。
- 取消收藏幂等。
- 超过上限返回 `FAVORITE_LIMIT_EXCEEDED`。

### 3.11 翻译

**功能点**

- `TranslationProvider` SPI + 配置驱动（`provider=local|thirdparty|disabled`），密钥从既有安全配置读取。
- 接口 `POST /im/v1/messages/{messageId}/translate`：`{ targetLanguage, clientRequestId }`。
- 服务端重新读取消息并校验可见性；撤回/删除/过期消息拒绝翻译。
- 缓存表 `im_message_translation(message_id, target_language, provider, provider_version, content_hash, translated_text, created_at)`，唯一键含 `content_hash`，正文变化即失效。
- 错误码：`TRANSLATION_UNAVAILABLE`(503)、`TRANSLATION_RATE_LIMITED`(429)、`TRANSLATION_CONTENT_TOO_LONG`(400)、`TRANSLATION_DISABLED`(503)。
- 默认只允许私有化部署的 Provider；日志仅记录 requestId、provider、耗时、错误类别。

**验收**

- 同一消息同一语言二次请求命中缓存，不再调用外部。
- 消息被撤回后再翻译返回 `MESSAGE_NOT_FOUND`，且缓存项失效。
- Provider 超时不回退原文，返回 `TRANSLATION_UNAVAILABLE`。
- 超长文本（默认 > 5000 字符）返回明确错误。
- 关闭开关后前端菜单项为灰态并提示不可用。

### 3.12 提醒

**功能点**

- 表 `im_message_reminder(id, user_id, room_id, message_id, remind_at, status, created_at, fired_at)`，状态 `PENDING/FIRED/CANCELLED`。
- 接口：`POST /im/v1/reminders`、`DELETE /im/v1/reminders/{reminderId}`、`GET /im/v1/reminders`。
- 调度：`@Scheduled` 每 30 秒扫描 `PENDING AND remind_at <= NOW()`，条件更新抢占为 `FIRED`，写 `MESSAGE_REMINDER_DUE` 用户事件。
- 只允许当前用户对**自己可见**的消息设置提醒；同一消息同一时间点幂等。
- 默认提醒时间选项：1 小时后、3 小时后、明天 9 点、自定义。

**验收**

- 到点后用户收到通知（在线推送 / 离线补拉 `im_event`）。
- 重复提交相同时间点不产生第二条。
- 取消后到点不再触发。
- 消息在提醒前被删除/撤回，提醒自动转 `CANCELLED` 并不推送。

---

## 4. 技术架构与关键模块划分

### 4.1 分层

```mermaid
flowchart LR
    UI[Vue: MessageContextMenu / useMessageActions] --> API[axios: messageActionService]
    API --> C[Controller: ImMessageActionController]
    API --> C2[Controller: ImFavoriteController / ImReminderController]
    API --> C3[Controller: ImTranslationController]
    C --> S1[ImMessageCommandService 复用]
    C --> S2[ImMessageQueryService 读取]
    C --> DEL[ImMessageDeletionService]
    C2 --> FAV[ImFavoriteService]
    C2 --> REM[ImReminderService + 调度]
    C3 --> TR[ImTranslationService + Provider SPI]
    DEL --> LOC[ImMessageLocator 分表定位]
    FAV --> LOC
    REM --> LOC
    S1 --> MSG[(dev_sphere_message_0..2)]
    DEL --> T1[(im_message_deletion)]
    FAV --> T2[(im_message_favorite)]
    REM --> T3[(im_message_reminder)]
    TR --> T4[(im_message_translation)]
    S2 --> EV[ImEventWriter / outbox]
```

### 4.2 新增模块（后端）

| 模块 | 职责 | 依赖 |
| --- | --- | --- |
| `ImMessageLocator` | 统一按 `room_id % 3` 定位热表、必要时回查 archive；返回消息行或 null | 分表配置 |
| `ImMessageVisibilityPolicy` | 单一入口判定"当前用户是否可见该消息"：撤回、个人删除、`min_visible_seq`、成员状态 | `ImAccessPolicy` |
| `ImMessageDeletionService` | 个人删除、批量删除、幂等、会话摘要重算 | Locator + Policy |
| `ImFavoriteCommandService` / `ImFavoriteQueryService` | 收藏增删与列表（回源校验、EXPIRED 标记） | Locator + Policy + 游标 |
| `ImForwardService` | 转发编排：源校验 → 目标校验 → 逐目标复用 send → 结果聚合 | `ImMessageCommandService` |
| `ImTranslationService` + `TranslationProvider` | SPI、缓存、限流、错误映射 | 配置 + 缓存表 |
| `ImReminderService` + `ImReminderTask` | 提醒 CRUD、到期扫描、事件发布 | 调度 + `ImEventWriter` |
| `ImMessageActionController` | 删除/批量/转发/翻译路由 | 上述服务 |

### 4.3 新增模块（前端）

| 模块 | 职责 |
| --- | --- |
| `components/chat/MessageContextMenu.vue` | 菜单渲染、禁用态与原因、键盘可达 |
| `composables/useMessageActions.ts` | 动作分发、二次确认、权限判定、错误 toast |
| `components/chat/MessageTextDialog.vue` | 长文本放大阅读 |
| `components/chat/QuoteBar.vue` / `QuoteBlock.vue` | 引用输入条与气泡内引用块 |
| `components/chat/MessageSelectionToolbar.vue` | 多选态工具栏 |
| `views/FavoritesView.vue` / `components/chat/ReminderPicker.vue` | 收藏列表、提醒选择 |
| `services/messageActionService.ts` | 独立 axios 实例（同 `callService.ts` 模式，不复用旧 `request` 拦截器） |
| `stores/messageActionStore.ts` | 选中态、引用态、批量结果、翻译缓存（内存） |

### 4.4 数据模型（V011~V015）

| 版本 | 内容 |
| --- | --- |
| V011 | `dev_sphere_message_*` 加 `forwarded_from_message_id`、`forwarded_from_room_id` + 索引 |
| V012 | `im_message_deletion`（主键 `(user_id, message_id)`，索引 `(room_id, user_id)`） |
| V013 | `im_message_favorite`（唯一键 `(user_id, message_id)`，索引 `(user_id, created_at)`） |
| V014 | `im_message_translation`（唯一键 `(message_id, target_language, provider, content_hash)`） |
| V015 | `im_message_reminder`（索引 `(status, remind_at)`、`(user_id, status)`） |

所有新表不进入 ShardingSphere 分片规则，由 `ds0.*` 兜底为单表；迁移脚本沿用现有"前置/停写/回退/观察"注释头。

### 4.5 接口契约新增（摘要）

| 方法 | 路径 | 用途 |
| --- | --- | --- |
| DELETE | `/im/v1/rooms/{roomId}/messages/{messageId}` | 个人删除 |
| POST | `/im/v1/messages/batch-delete` | 批量删除 |
| POST | `/im/v1/messages/forward` | 转发 |
| POST | `/im/v1/messages/{messageId}/translate` | 翻译 |
| GET/POST | `/im/v1/favorites` | 收藏列表 / 收藏 |
| DELETE | `/im/v1/favorites/{messageId}` | 取消收藏 |
| GET/POST | `/im/v1/reminders` | 提醒列表 / 创建 |
| DELETE | `/im/v1/reminders/{reminderId}` | 取消提醒 |

消息读取接口增补 `replyPreview` 与 `forwardedFrom` 字段。

### 4.6 设计约束

- 所有写操作从认证上下文取 `userId`，不接受客户端传入。
- 所有消息级操作先过 `ImMessageVisibilityPolicy`，再执行。
- 幂等：单条操作用唯一键，批量用 `clientMutationId` 派生稳定 `clientMessageId`。
- 事件在事务提交后由 outbox 发布，不在业务事务内推送。
- 新接口响应为裸业务对象（与 `/im/v1` 现状一致），前端用独立 axios 实例。
- 每项能力有独立开关，默认关闭，灰度时逐项打开。

---

## 5. 开发阶段与优先级排序

排序原则：**先建壳、再做"后端已就绪"的接入、然后补数据模型、最后做从 0 到 1 的重能力。**

| 阶段 | 内容 | 优先级理由 |
| --- | --- | --- |
| **P0**（W1–W2） | 菜单壳 + 复制 + 放大阅读 + 撤回 + 搜一搜 | 后端基本就绪，投入产出比最高；先让菜单"有东西" |
| **P1**（W3–W4） | 引用（修缺陷）+ 个人删除 + 多选 + 批量删除 | 消息操作内核，被后续收藏/转发复用 |
| **P2**（W5–W6） | 转发 + 收藏 | 跨会话能力，依赖 P1 的可见性策略 |
| **P3**（W7–W8） | 翻译 + 提醒 | 依赖外部 Provider / 定时调度，独立性强 |
| **P4**（W9） | 全量回归、灰度放量、文档归档 | — |

**依赖关系**

```
菜单壳 ─┬─ 复制 / 放大阅读
        ├─ 撤回
        ├─ 搜一搜
        └─ 引用 ──┬─ 个人删除 ── 多选 ── 批量删除
                  └─ 可见性策略 ── 收藏 ── 转发
翻译（独立）
提醒（独立，依赖通知事件）
```

---

## 6. 各阶段交付物与时间节点

> 时间以"2 后端 + 2 前端 + 1 测试"并行投入估算；单人串行约 3.5 倍时长，见 §6.2。

### 6.1 团队排期

| 周 | 阶段 | 交付物 | 完成标志 |
| --- | --- | --- | --- |
| W1 | P0-a | `MessageContextMenu.vue`、`useMessageActions`、复制/放大阅读 | 11 项菜单可见且灰态规则正确；复制与放大可用 |
| W2 | P0-b | 撤回接入、搜索面板替换 `alert`、`search` 限流 | 撤回端到端；搜索可翻页定位 |
| W3 | P1-a | 引用读路径修复、`ImMessageVisibilityPolicy`、引用 UI | 引用历史可回显；越权引用被拒 |
| W4 | P1-b | V012 + 删除接口、多选工具栏、批量删除 | 个人删除端到端；批量 50 条可用 |
| W5 | P2-a | V011 + 转发服务与接口、目标结果聚合 | 转发幂等、附件上下文正确 |
| W6 | P2-b | V013 + 收藏接口、收藏页 | 收藏/取消/列表/EXPIRED 全通 |
| W7 | P3-a | V014 + Provider SPI + 翻译接口 + 缓存 | 缓存命中、超时错误映射正确 |
| W8 | P3-b | V015 + 提醒接口 + 调度任务 + 提醒 UI | 到点通知、取消、失效联动 |
| W9 | P4 | 回归报告、灰度记录、契约与文档归档 | 11 项验收清单全绿 |

### 6.2 单人串行参考

| 阶段 | 人日 | 累计 |
| --- | --- | --- |
| P0 | 6 | 6 |
| P1 | 10 | 16 |
| P2 | 11 | 27 |
| P3 | 13 | 40 |
| P4 | 4 | 44 |

即约 9 周（含联调与修复），可按周粒度在项目管理工具中排期。

### 6.3 里程碑评审点

| 节点 | 评审内容 | 通过条件 |
| --- | --- | --- |
| M1（W2 末） | P0 演示 | 菜单壳 + 4 项动作可演示，无假实现 |
| M2（W4 末） | 消息操作内核 | 删除/引用/多选的权限用例全绿 |
| M3（W6 末） | 跨会话能力 | 转发/收藏的幂等与附件用例全绿 |
| M4（W8 末） | 增值能力 | 翻译降级路径、提醒时区用例全绿 |
| M5（W9 末） | 上线评审 | 灰度记录 + 回滚演练完成 |

---

## 7. 人员分工与职责

### 7.1 角色定义

| 角色 | 编制 | 核心职责 | 投入 |
| --- | --- | --- | --- |
| 技术负责人 | 1（兼） | 方案评审、契约把关、跨端决策、上线审批 | 20% |
| 后端 A | 1 | 删除/转发/可见性策略/分表定位；V011/V012 | 100% |
| 后端 B | 1 | 收藏/翻译/提醒/调度；V013–V015 | 100% |
| 前端 A | 1 | 菜单壳/复制/放大/撤回/搜索/多选交互 | 100% |
| 前端 B | 1 | 引用 UI/转发弹窗/收藏页/翻译展示/提醒选择 | 100% |
| 测试 | 1 | 用例设计、权限矩阵、回归、灰度验证 | 100%（W1 起 50%） |
| 运维/DBA | 1（兼） | 迁移执行、索引评审、监控看板 | 10% |

### 7.2 职责边界

- **契约先行**：任何接口先改 `http-api.yaml` 并经技术负责人确认，再写代码。
- **前后端解耦**：前端基于契约 mock 开发，后端联调前必须提供可跑的本地接口。
- **数据表变更**：由后端 A 统一提交迁移评审，DBA 复核索引与执行计划。
- **测试准入**：每个接口合入前必须有对应 IT 用例；无测试的接口不予合入。
- **开关管理**：新增开关由技术负责人登记在附录 §11，默认关闭。

### 7.3 单人/小团队映射

若只有 1–2 人，按此合并：

1. 前后端顺序推进：P0 前端 → P1 后端 → P1 前端 → P2 → P3（避免同时在两端半成品）。
2. 测试用例与开发同步写（测试即验收脚本），不单设测试岗。
3. 每个阶段结束做一次自查，对照 §3 验收清单逐条勾。

---

## 8. 潜在风险与应对措施

| # | 风险 | 影响 | 应对 |
| --- | --- | --- | --- |
| R1 | 消息分表（3 热表 + archive）导致收藏/提醒/删除查错表 | 数据不一致、查不到 | 统一走 `ImMessageLocator`；先用 `room_id % 3` 定位，miss 再查 archive；禁止业务代码直接拼表名 |
| R2 | 个人删除与未读/会话摘要的交互复杂 | 未读数错误、会话最后一条空白 | 明确"删除不影响 seq"；会话摘要查询时按可见性回退；补专项 IT |
| R3 | 撤回/删除后引用、收藏、转发出现悬空引用 | 展示异常或信息泄露 | 统一 `ImMessageVisibilityPolicy`；悬空项返回 `EXPIRED/已撤回` 占位，不返回正文 |
| R4 | 转发复用源签名 URL 造成越权访问 | 安全漏洞 | 附件一律重建目标房间引用；源 URL 直接访问必须 403；补越权用例 |
| R5 | 翻译把私聊内容发往第三方 | 合规风险 | 默认 `provider=disabled`；仅允许私有部署；日志脱敏；开关 + 审计记录 |
| R6 | 提醒调度多节点重复触发 | 重复通知 | 条件更新抢占（`WHERE status='PENDING'`）+ 唯一键；单节点测试与双节点演练 |
| R7 | 搜索 `LIKE` 性能随数据增长恶化 | 查询变慢 | 本期限制关键词长度与页大小 + `search_text` 索引；预留 ngram/ES 升级位 |
| R8 | 前端菜单无实体，交互规范缺失 | 返工 | W1 先出交互规范（显示矩阵、灰态规则、快捷键），评审后再写组件 |
| R9 | 批量操作部分失败语义不清 | 用户困惑 | 接口返回 `successes[]/failures[]`；前端逐项提示，不做整体回滚 |
| R10 | 迁移脚本在多环境不一致 | 上线失败 | 迁移纳入 CI 演练（Testcontainers 跑 V011–V015）；上线前 dry-run |
| R11 | 能力开关过多导致组合态未覆盖 | 线上怪异行为 | 开关正交设计；灰度矩阵覆盖"单开/全开/全关"三态 |
| R12 | 公告式"假实现"混入 | 验收失真 | 代码评审明确禁止 `alert/TODO/console.log` 作为动作实现；CI 加扫描规则 |

---

## 9. 测试与上线流程

### 9.1 测试分层

| 层级 | 范围 | 工具 | 门禁 |
| --- | --- | --- | --- |
| 单元测试 | 可见性策略、幂等键派生、翻译缓存键、提醒状态机 | JUnit 5 | 新增类行覆盖 ≥ 70% |
| 集成测试 | 删除/收藏/转发/提醒端到端（真实 MySQL） | Testcontainers（沿用 `ImCallServiceIT` 模式） | 每个接口至少 1 条 happy path + 1 条越权 |
| 契约测试 | `http-api.yaml` 与实际响应字段一致 | 手工校验脚本 / YAML 解析 | 字段缺一即失败 |
| 前端组件测试 | 菜单显示矩阵、多选态、引用条 | Vitest（如未引入则先手工清单） | 11 项显示规则全覆盖 |
| E2E | 双客户端右键盘完整流程 | Playwright + 双账号 | P0/P1/P2 各一轮 |
| 回归 | 既有聊天、通话、接待功能 | 既有 IT 全量 | 不得有新增失败 |

### 9.2 权限矩阵（必测）

| 场景 | 期望 |
| --- | --- |
| 非成员读/删/收藏/转发某消息 | 统一无权限语义，不泄露存在性 |
| 非发送者撤回 | 拒绝 |
| 撤回超时 | `MESSAGE_RECALL_EXPIRED` |
| 个人删除后跨端 | 仅删除者不可见 |
| 转发到无权限房间 | 该目标失败，其余成功 |
| 翻译已撤回消息 | `MESSAGE_NOT_FOUND` |
| 提醒已删除消息 | 自动 `CANCELLED` |

### 9.3 上线流程

1. **迁移**：V011–V015 按序执行，全部为新增表/新增列，无停写要求；先在预发 dry-run。
2. **部署**：后端先上（所有开关 `false`），前端后上（菜单按开关灰态）。
3. **灰度**（按能力，每批观察 24 小时）：
   - 批次 1：复制 + 放大阅读（纯前端，风险最低）
   - 批次 2：撤回 + 搜一搜
   - 批次 3：引用 + 个人删除 + 多选
   - 批次 4：转发 + 收藏
   - 批次 5：翻译 + 提醒
4. **观测指标**：接口 P99、错误码分布、`im_event` PENDING 堆积、`im_message_deletion/favorite/reminder` 写入量、前端动作失败率。
5. **回滚**：只关对应开关；数据表保留（新表无外键依赖，不影响旧链路）；已产生的删除/收藏/提醒记录保留不清理。

### 9.4 上线准入清单

- [ ] 11 项验收清单逐条勾选
- [ ] 权限矩阵用例全绿
- [ ] 契约 YAML 可解析且字段一致
- [ ] 迁移在预发执行成功
- [ ] 开关登记完整、默认关闭
- [ ] 监控看板与告警阈值就位
- [ ] 回滚演练完成（关开关后功能灰态、无 500）
- [ ] 文档更新：`http-api.yaml`、`ws-protocol.md`、前端对接文档

---

## 10. 后续迭代与维护安排

### 10.1 上线后 30 天

| 事项 | 频率 | 负责 |
| --- | --- | --- |
| 错误码 Top 5 复盘 | 每周 | 后端 |
| 菜单项点击→成功转化率 | 每周 | 前端 |
| 数据膨胀检查（收藏/提醒表） | 每两周 | DBA |
| 用户反馈收集（灰态原因是否合理） | 持续 | 产品/前端 |

### 10.2 迭代方向（V2）

| 方向 | 说明 |
| --- | --- |
| 搜索能力 | `LIKE` → ngram 索引或独立检索引擎，支持高亮与相关度排序 |
| 批量操作异步化 | 大批量删除/转发改为任务队列 + 进度查询 |
| 收藏增强 | 标签、分组、全文检索、导出 |
| 翻译增强 | 会话级自动翻译开关、术语表、多 Provider 路由与降级链 |
| 提醒增强 | 时区/勿扰时段、重复提醒、日历集成 |
| 转发增强 | 合并转发的"聊天记录卡片"形态 |
| 审计 | 统一消息操作审计表（谁在何时删除/收藏/转发），满足合规 |

### 10.3 维护约定

- 新增菜单项必须同时更新：显示矩阵、契约、权限矩阵、验收清单、开关登记。
- 数据表只增不删；下线能力先关开关，观察 30 天后评估归档。
- 已删除/已收藏记录不随消息物理清理而级联删除，避免历史回溯断档。
- 每季度复查一次索引命中率与慢查询日志。

---

## 11. 附录：配置项与开关清单

| 配置 | 默认 | 说明 |
| --- | --- | --- |
| `im.message.action.copy.enabled` | `true` | 复制（纯前端能力，保留开关便于统一灰态） |
| `im.message.action.zoom.enabled` | `true` | 放大阅读 |
| `im.message.action.recall.enabled` | `true` | 撤回 |
| `im.message.action.search.enabled` | `true` | 搜一搜 |
| `im.message.action.quote.enabled` | `false` | 引用 |
| `im.message.action.delete.enabled` | `false` | 个人删除 |
| `im.message.action.forward.enabled` | `false` | 转发 |
| `im.message.action.favorite.enabled` | `false` | 收藏 |
| `im.message.action.translate.enabled` | `false` | 翻译 |
| `im.message.action.reminder.enabled` | `false` | 提醒 |
| `im.message.delete.batch-max` | `100` | 批量删除上限 |
| `im.message.forward.max-messages` | `20` | 单次转发消息数 |
| `im.message.forward.max-targets` | `10` | 单次转发目标房间数 |
| `im.message.favorite.max-per-user` | `5000` | 收藏总数上限 |
| `im.message.search.keyword-max` | `64` | 关键词长度上限 |
| `im.message.search.rate-per-minute` | `20` | 搜索限流 |
| `im.message.translate.provider` | `disabled` | `disabled/local/thirdparty` |
| `im.message.translate.max-chars` | `5000` | 单条翻译长度上限 |
| `im.message.translate.cache-days` | `30` | 翻译缓存保留 |
| `im.message.reminder.scan-ms` | `30000` | 提醒扫描周期 |
| `im.message.reminder.max-per-user` | `200` | 每用户待触发提醒上限 |

---

## 附：与早期提示文档的差异说明

`docs/im/message-context-menu-implementation-prompt.md` 描述的 10 项后端能力中，翻译、转发、收藏、提醒、单条删除在当前代码中**完全不存在**；复制与放大阅读被判定为"无需新增后端"。本方案以代码实际状态为准重新排期，不沿用该文档的完成度假设。
