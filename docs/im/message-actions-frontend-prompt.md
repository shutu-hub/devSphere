# 聊天消息操作前端对接提示词

> 用途：把下面「提示词」整段交给前端代码助手（或人工开发），用于在 `dev-sphere-frontend-main` 中实现消息右键菜单 11 项操作。
> 后端已全部实现并通过测试，本文只描述**前端要做什么**与**如何对上后端**。

---

## 提示词

你是一名熟悉 Vue 3、Pinia、TypeScript、WebSocket 与即时通讯交互的前端工程师。
请在 `dev-sphere-im/dev-sphere-frontend-main` 仓库中，为聊天消息实现右键菜单与 11 项操作。

**本次只允许修改前端**。后端接口、数据库、契约文档均已完成，不得修改 `devSphere-chat`、`deploy`、`docs` 下的任何文件。

---

### 一、开始前必须完成的盘点

1. 阅读 `src/components/chat/ChatBox.vue`（消息列表渲染、图片预览、群通话邀请卡片）、`src/stores/chatStore.ts`（消息/会话状态与 `sendMessage`、`receiveMessage`、`ackMessage`）、`src/services/chatService.ts`、`src/services/WebSocketService.ts`。
2. 阅读 `src/services/callService.ts` —— 它是**独立 axios 实例**的范例（`/im/v1` 接口不套 `{code,msg,data}`，不能复用 `src/utils/request.ts`）。
3. 阅读 `src/components/chat/ChatList.vue` 的会话级右键菜单（第 64–98 行附近）与 `src/components/chat/ChatDetailModal.vue` 的搜索占位，保持交互风格一致。
4. 检查现有 `MessageContextMenu` 是否存在（**不存在，需从零新建**）；检查 `chatStore` 是否已有 `recall/delete/favorite/reminder/reply` action（**均无**）。
5. 确认 `MessageContentType` 已是 `TEXT=1 / IMAGE=3 / FILE=6 / GROUP_CALL_INVITE=7 / VOICE_CALL=8 / VIDEO_CALL=9`，若有旧代码仍用 `FILE=4`、`VIDEO_CALL=6`，一并修正。

---

### 二、后端已就绪的契约（照此对接，不要自行设计）

**通用**

- Base URL：`import.meta.env`/`config.API_ABSOLUTE_URL`（`/api`），经 Vite 代理到网关。
- 鉴权头：`Authorization` 与 `access_token`，值取 `useUserStore().token`。
- 响应体是**裸业务对象**；错误体是 `{ code, message, requestId, retryable }` + 对应 HTTP 状态。
- 所有 ID 都是**字符串**，不要转 `number`。
- 时间都是 ISO-8601 UTC 字符串，展示时本地化。

**接口表**

| 方法 | 路径 | 请求 | 响应 |
| --- | --- | --- | --- |
| DELETE | `/im/v1/rooms/{roomId}/messages/{messageId}` | — | `{ messageId, deleted: boolean }` |
| POST | `/im/v1/rooms/{roomId}/messages/batch-delete` | `{ messageIds: string[], clientMutationId? }` | `{ deleted[], missing[], denied[] }` |
| POST | `/im/v1/rooms/{sourceRoomId}/messages/forward` | `{ messageIds[], targetRoomIds[], note?, clientMutationId? }` | `{ results[{targetRoomId,messageIds[],error?}], skipped[{messageId,reason}] }` |
| POST | `/im/v1/rooms/{roomId}/messages/{messageId}/translate` | `{ targetLanguage, clientRequestId? }` | `{ messageId, targetLanguage, sourceLanguage, translatedText, provider, cached, messageVersion }` |
| POST | `/im/v1/favorites` | `{ roomId, messageId, clientMutationId? }` | `FavoriteView` |
| DELETE | `/im/v1/favorites/{messageId}` | — | `{ messageId, removed }` |
| GET | `/im/v1/favorites?cursor=&limit=` | — | `{ items[], nextCursor, hasMore, upperBound }` |
| POST | `/im/v1/reminders` | `{ roomId, messageId, remindAt, clientMutationId? }` | `ReminderView` |
| DELETE | `/im/v1/reminders/{reminderId}` | — | `{ reminderId, cancelled }` |
| GET | `/im/v1/reminders?status=&cursor=&limit=` | — | 同上分页 |
| POST | `/im/v1/rooms/{roomId}/messages/{messageId}/recall` | `{ clientMutationId? }` | `MessageView`（已撤回） |
| GET | `/im/v1/rooms/{roomId}/search?q=&cursor=` | — | `{ items[], nextCursor, hasMore }` |
| GET | `/im/v1/rooms/{roomId}/messages?cursor=&limit=` | — | 每条含 `replyToMessageId` 与 `replyPreview` |
| POST | `/im/v1/messages` | `{ roomId, clientMessageId, kind, body, replyToMessageId? }` | `MessageView` |

**订阅结构**

```ts
interface ReplyPreview {
  messageId: string
  fromUserId?: string | null
  kind?: string | null
  snippet: string        // 已撤回/已删除时为空串
  recalled: boolean
  deleted: boolean
}

interface FavoriteView {
  messageId: string
  roomId: string
  createdAt?: string
  status: 'OK' | 'EXPIRED'
  message?: { kind?: string; fromUserId?: string; snippet: string; createdAt?: string }
}

interface ReminderView {
  reminderId: string
  roomId: string
  messageId: string
  remindAt?: string
  status: 'PENDING' | 'FIRED' | 'CANCELLED'
  createdAt?: string
  firedAt?: string
}
```

**开关（后端配置，前端据此灰态）**

| 能力 | 默认 | 前端处理 |
| --- | --- | --- |
| 复制 / 放大阅读 | 恒开 | 始终可用 |
| 撤回 / 搜一搜 / 引用 | 恒开 | 始终可用 |
| 个人删除 / 转发 / 收藏 / 翻译 / 提醒 | **默认关闭** | 接口返回 `SERVICE_UNAVAILABLE`/`TRANSLATION_DISABLED` 时菜单项灰态并提示「暂未开放」 |

> 不要在前端硬编码开关真值。首次调用失败即缓存该能力不可用，后续灰态。

**错误码处理**

| code | HTTP | 前端行为 |
| --- | --- | --- |
| `MESSAGE_NOT_FOUND` | 404 | 提示「消息已失效」并从列表移除（或标记已删除） |
| `ROOM_ACCESS_DENIED` | 403 | 提示无权限，退出多选/关闭菜单 |
| `VALIDATION_FAILED` | 400 | 提示具体原因（如「最多选择 100 条」） |
| `FAVORITE_LIMIT_EXCEEDED` | 400 | 提示「收藏已达上限」 |
| `TRANSLATION_DISABLED` / `TRANSLATION_UNAVAILABLE` | 503 | 灰态翻译项 + 「翻译暂不可用」 |
| `TRANSLATION_RATE_LIMITED` | 429 | 提示稍后重试 |
| `TRANSLATION_CONTENT_TOO_LONG` | 400 | 提示「内容过长」 |
| `REMINDER_TIME_INVALID` | 400 | 提示「提醒时间无效」 |
| `REMINDER_NOT_FOUND` | 404 | 从列表移除该提醒 |
| `REMINDER_LIMIT_EXCEEDED` | 400 | 提示「提醒数量已达上限」 |
| `SERVICE_UNAVAILABLE` | 503 | 提示「服务暂不可用，请稍后重试」 |

---

### 三、必须新建/修改的文件

**新建**

```
src/components/chat/MessageContextMenu.vue      # 菜单本体（定位、键盘、灰态）
src/components/chat/MessageTextDialog.vue       # 长文本放大阅读
src/components/chat/QuoteBar.vue                # 输入框上方引用条
src/components/chat/QuoteBlock.vue              # 气泡内引用块（点击定位原消息）
src/components/chat/MessageSelectionToolbar.vue # 多选工具栏
src/components/chat/ReminderPicker.vue          # 提醒时间选择
src/components/chat/ForwardDialog.vue           # 转发目标会话选择
src/composables/useMessageActions.ts            # 动作分发、二次确认、错误 toast、能力可用性缓存
src/services/messageActionService.ts            # 独立 axios 实例 + 上表接口封装
src/stores/messageActionStore.ts                # 选中态、引用态、翻译结果缓存、收藏/提醒列表
src/views/FavoritesView.vue                     # 收藏列表页（可选，若放入侧栏面板则改为组件）
```

**修改**

```
src/components/chat/ChatBox.vue          # 右键事件、菜单挂载、引用条、引用块渲染、多选态渲染
src/stores/chatStore.ts                 # 新增 recallMessage / deleteLocalMessage / setReplyTo / applyRecall 等 action
src/services/chatService.ts             # 复用或移除未接入的 recallMessage，避免双份实现
src/components/chat/ChatDetailModal.vue # 用真实搜索替换 alert('查找功能即将上线')
src/components/chat/ChatList.vue        # 会话最后一条消息若为空/已删除时的空态文案
```

---

### 四、菜单显示矩阵（必须逐格实现）

`✓` 可用　`—` 不显示　`◎` 灰态（有原因 tooltip）

| 菜单项 | 文本 | 代码 | 图片 | 文件 | 通话记录(8/9) | 系统消息 | 群邀请(7) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 复制 | ✓ | ✓ | ✓(文件名) | ✓(文件名) | ✓(文案) | ✓ | ✓ |
| 放大阅读 | ✓(长文本) | ✓(长文本) | ✓ | — | — | — | — |
| 翻译 | ✓ | ✓ | — | — | — | — | — |
| 搜一搜 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| 转发 | ✓ | ✓ | ◎(本期不支持) | ◎(本期不支持) | — | — | — |
| 收藏 | ✓ | ✓ | ✓ | ✓ | ✓ | — | ✓ |
| 多选 | ✓ | ✓ | ✓ | ✓ | ✓ | — | ✓ |
| 提醒 | ✓ | ✓ | ✓ | ✓ | ✓ | — | ✓ |
| 引用 | ✓ | ✓ | ✓ | ✓ | ✓ | — | ✓ |
| 撤回 | 仅自己且 ≤2 分钟 | 同左 | 同左 | 同左 | 同左 | — | 同左 |
| 删除 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |

**禁用原因文案**

- 撤回：`仅可撤回自己 2 分钟内的消息`
- 转发：`图片与文件转发暂未开放`
- 翻译：`翻译暂不可用`（开关关闭）／`仅支持文本与代码`
- 系统消息：相关项直接不显示
- 能力未开放：`该功能暂未开放`

---

### 五、各功能的实现要求

**1. 复制**

按类型取内容：文本取 `body.text`，代码取 `body.code`，图片/文件取文件名（`body.attachments[0].name`）或 `content`，通话记录取渲染后的文案。
优先 `navigator.clipboard.writeText`，失败降级到隐藏 `textarea` + `execCommand('copy')`，两者都失败必须 toast，禁止静默。

**2. 放大阅读**

图片：调用已有 `previewChatImage(url)`（复用 `ImageViewer`）。
长文本/代码：打开 `MessageTextDialog`，展示完整正文，Esc 关闭，可选中复制。
不要把长文本塞进现有气泡做 `overflow: auto` 伪放大。

**3. 翻译**

`useMessageActions.translate(msg)` → 调接口 → 结果写 `messageActionStore.translations[messageId]`（key 含 `targetLanguage`）。
气泡内切换「原文 / 译文」，显示 `provider` 与缓存标记。失败不改动原文，不要用原文冒充译文。
目标语言默认取浏览器语言，可选 `zh-CN` / `en` / `ja`。

**4. 搜一搜**

菜单项以当前消息为锚点打开搜索面板，关键词预填**当前消息选中文本**（`window.getSelection()`）或为空。
调 `GET /rooms/{roomId}/search`，结果点击后滚动定位并高亮 2 秒。
替换 `ChatDetailModal.handleSearchHistory` 的 `alert` 占位，不要保留两套实现。

**5. 转发**

打开 `ForwardDialog` 选择目标会话（可多选，最多 10 个）。
提交后按 `results[]` 逐目标提示；`skipped[]` 汇总提示「N 条消息未转发」并列出原因（`MESSAGE_NOT_FOUND`→已失效，`UNSUPPORTED_KIND`→类型不支持）。
图片/文件在菜单层面就灰态，不要提交后再由后端拒绝。

**6. 收藏**

单条：`POST /favorites`，成功后菜单项文案变「取消收藏」（按 `messageActionStore.favoriteIds` 判定）。
取消：`DELETE /favorites/{messageId}`，幂等。
列表：`GET /favorites` 游标分页；`status=EXPIRED` 渲染「消息已撤回/已删除」占位，**不得展示正文**。
收藏页需要空态、加载态、下拉加载更多。

**7. 多选**

进入方式：菜单项「多选」或长按（桌面用 `Shift + 点击`）。
进入后：消息左侧出现复选框，顶部出现 `MessageSelectionToolbar`（已选 N 条 / 全选本屏 / 删除 / 转发 / 收藏 / 退出）。
批量删除调 `batch-delete`（上限 100，前端也要限制），返回的 `missing[]` 提示「N 条已失效」。
多选态下右键菜单不弹出，Esc 退出并清空。

**8. 提醒**

`ReminderPicker` 提供：1 小时后 / 3 小时后 / 明天 9 点 / 自定义（`datetime-local` → 转 ISO UTC）。
提交 `POST /reminders`，成功后 toast「已设置提醒」并可在消息上显示小铃铛。
已设置的消息再次打开选择器时展示「取消提醒」。
提醒列表页按 `status` 分组，`PENDING` 可取消。

**9. 引用**

菜单项「引用」→ `chatStore.setReplyTo(msg)` → 输入框上方显示 `QuoteBar`（发送者 + 摘要 + 关闭按钮）。
发送时把 `replyToMessageId` 放进 `POST /im/v1/messages` 的请求体。
气泡渲染 `replyPreview`：`recalled=true` 显示「原消息已撤回」，`deleted=true` 显示「原消息已删除」，**都不要渲染 snippet**。
点击引用块 → 定位原消息并高亮；原消息不在当前页时先加载更多再定位，仍找不到则 toast。

**10. 撤回**

仅自己 + 2 分钟内可用（用 `msg.createdAt` 与本地时间比较，注意时钟漂移留 5 秒余量）。
二次确认 → 调 `POST /rooms/{roomId}/messages/{messageId}/recall` → 成功后用返回的 `MessageView` 替换本地消息（`status=RECALLED`）。
收到 `MESSAGE_RECALLED` 事件（WS）时同样替换，且清理该消息的引用块与翻译缓存。
撤回后禁止复制、翻译、引用、转发该消息。

**11. 删除**

二次确认（文案：`删除后仅自己不可见，对方仍可查看`）→ `DELETE /rooms/{roomId}/messages/{messageId}` → 从 `messageMap[roomId]` 移除。
若删除的是会话最后一条，触发会话摘要刷新（重新拉会话列表或本地回退到上一条可见消息）。
收到自己多端的删除同步（后续事件）时同样移除。

---

### 六、技术约束

1. **独立 axios 实例**：`messageActionService.ts` 参照 `callService.ts` 建实例，**不要复用** `src/utils/request.ts`（它要求 `{code:200,data}`）。
2. **ID 一律字符串**：请求路径拼接与比较都用 `String(id)`，禁止 `parseInt`。
3. **时间**：后端返回 ISO UTC；输入用 `datetime-local` 时转 `new Date(v).toISOString()`。
4. **幂等键**：写操作用 `crypto.randomUUID()`（降级实现同 `callService.newClientMutationId`），同一操作重试复用同一个值。
5. **禁止假实现**：不得用 `alert()`、`console.log()`、`// TODO`、`setTimeout` 模拟成功；必须真实调用接口。
6. **错误可见**：所有失败都要有 toast 或行内提示，禁止静默 catch。
7. **不破坏既有**：`sendMessage`、`receiveMessage`、`ackMessage`、会话列表、未读数、通话相关逻辑保持行为不变。
8. **性能**：消息列表 500 条以上时，右键菜单用事件委托而非每行绑定；翻译结果与收藏状态用 `Map` 缓存，避免重复请求。
9. **可访问性**：菜单支持 `Esc` 关闭、`↑/↓` 切换、`Enter` 确认；焦点回到触发元素。

---

### 七、分阶段交付

| 阶段 | 内容 | 完成标志 |
| --- | --- | --- |
| P0 | 菜单壳 + 复制 + 放大阅读 + 撤回 + 搜一搜 | 5 项可真实执行，灰态规则正确 |
| P1 | 引用 + 删除 + 多选 | 引用可回显与定位；删除后列表与摘要正确；批量删除可用 |
| P2 | 转发 + 收藏 | 转发结果逐目标提示；收藏页含 EXPIRED 占位 |
| P3 | 翻译 + 提醒 | 译文可切换；提醒可创建/取消/到点通知 |

每阶段结束自查，再进入下一阶段。

---

### 八、验收清单

- [ ] 11 项在不同消息类型下的显示/灰态与矩阵完全一致
- [ ] 复制在四类消息上内容正确，失败有提示
- [ ] 图片放大复用 `ImageViewer`；长文本弹窗可选中复制
- [ ] 撤回仅自己 2 分钟内可用，撤回后引用块降级为「原消息已撤回」
- [ ] 搜索替换掉 `alert` 占位，结果可定位高亮
- [ ] 引用发送后历史记录可正确回显 `replyPreview`
- [ ] 删除后仅自己不可见，刷新页面仍不可见，会话摘要已回退
- [ ] 多选批量删除 100 条上限生效，部分失败有提示
- [ ] 转发图片/文件为灰态；文本转发后目标会话出现新消息
- [ ] 收藏重复点击幂等；撤回后收藏项显示 EXPIRED 且无正文
- [ ] 翻译默认灰态；开关打开后可切换原文/译文
- [ ] 提醒可创建、取消；到点在通知区可见
- [ ] 所有失败都有可见反馈，无 `alert`/`TODO`/假成功
- [ ] `npm run build`（vue-tsc）无类型错误

---

### 九、自检命令

```bash
cd dev-sphere-frontend-main
npm install
npm run build          # 含 vue-tsc 类型检查
npm run dev            # 手动验证交互
```

后端本地联调前置：执行 `deploy/sql/im/V011~V015`，并在后端配置中打开对应 `im.message.action.*` 开关，否则菜单项会持续灰态（这是预期行为，不是 bug）。
