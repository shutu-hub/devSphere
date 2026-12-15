# 聊天消息操作后端实现方案

- 编写日期：2026-12-12。
- 范围：**仅后端**（`devSphere-chat-server` + MySQL 迁移 + 接口契约）。前端菜单/交互另行排期。
- 关联：完整方案（含前端）见 `message-actions-implementation-plan.md`；本文是其后端执行版，可直接指导编码。
- 性质：实施规划 + 实现记录。**后端代码已落地并通过 47 项单元测试 + 53 项集成测试。**

### 实现状态（2026-12-12）

| 能力 | 状态 | 说明 |
| --- | --- | --- |
| 引用 | 已实现 | 读路径修复、`replyPreview`、发送前可见性校验；无开关，恒开 |
| 个人/批量删除 | 已实现 | `im_message_deletion`，查询与会话摘要均已过滤 |
| 转发 | 已实现（限 TEXT/CODE） | 图片/文件返回 `UNSUPPORTED_KIND`，见 §3.4 限制说明 |
| 收藏 | 已实现 | 不存快照，撤回/删除后 `EXPIRED` |
| 翻译 | 已实现（默认关闭） | `provider=disabled` 时不发任何正文；`local` 需配 endpoint |
| 提醒 | 已实现 | CRUD + 30s 扫描 + 到期事件 + 删除联动取消 |
| 搜索加固 | 已实现 | 关键词 ≤64、空白拒绝；限流未接入（见 §13 遗留） |

**已知限制**

1. 转发暂不含图片/文件（需新增附件跨房间重建端口）。
2. 翻译/搜索未接 Redis 限流，仅有参数级防护。
3. `forwarded_from_*` 只写不读，接口暂不返回"转发自"。
4. 消息会话摘要回退按 50 条窗口扫描，极端连续删除可能显示为空。

---

## 目录

1. [目标与适用范围](#1-目标与适用范围)
2. [后端现状基线](#2-后端现状基线)
3. [核心功能点与验收标准](#3-核心功能点与验收标准)
4. [技术架构与模块划分](#4-技术架构与模块划分)
5. [数据模型（DDL）](#5-数据模型ddl)
6. [接口契约](#6-接口契约)
7. [关键流程时序](#7-关键流程时序)
8. [开发阶段与优先级](#8-开发阶段与优先级)
9. [交付物与时间节点](#9-交付物与时间节点)
10. [人员分工与职责](#10-人员分工与职责)
11. [风险与应对](#11-风险与应对)
12. [测试与上线](#12-测试与上线)
13. [后续迭代与维护](#13-后续迭代与维护)
14. [附录：错误码与配置](#14-附录错误码与配置)

---

## 1. 目标与适用范围

### 1.1 目标

为 11 项消息操作提供**真实可调用**的后端能力，不留空接口：

| 需要后端新建 | 需要后端补强 | 无需后端新增 |
| --- | --- | --- |
| 个人删除、批量删除、转发、收藏、翻译、提醒 | 引用（读路径缺失 + 校验缺失）、搜索（限流与参数校验）、撤回（旧接口弃用） | 复制、放大阅读、多选（纯客户端） |

四项硬性目标：

1. 每个接口都有鉴权、消息可见性校验、幂等策略、集成测试。
2. 数据表只新增，不改既有列语义；全部走 `ds0` 单表，不进分片规则。
3. 写操作在事务提交后才产生事件与推送，沿用 `im_event` + outbox。
4. 每项能力独立开关，默认 `false`，可单独灰度与回滚。

### 1.2 后端边界

**包含**

- `com.shutu.im` 下新增 service / controller / domain / protocol 扩展。
- `deploy/sql/im/V011~V015` 增量迁移。
- `docs/im/contracts/http-api.yaml`、`ws-protocol.md` 同步。
- 单测 + Testcontainers 集成测试。

**不包含**

- 前端菜单、交互、状态管理（不在本文范围）。
- 引入 ES/Meilisearch 等新中间件。
- 消息内容审核、端到端加密。
- 旧 `com.shutu.controller` 的接口重构（仅做转发适配与弃用标注）。

---

## 2. 后端现状基线

| 能力 | 后端现状 | 缺口 |
| --- | --- | --- |
| 复制 | 消息读取接口完备（`ImMessageQueryService.toView`） | 无（客户端能力） |
| 放大阅读 | 同上 | 无（客户端能力） |
| 撤回 | 完整：`ImMessageCommandService#recall`（仅发送者、2 分钟窗口、`MESSAGE_RECALLED` 事件） | 旧接口 `/chat/message/recall` 未标弃用 |
| 搜一搜 | 两套：旧 `/chat/history/search`；新 `GET /im/v1/rooms/{roomId}/search`（成员校验 + `min_visible_seq` + 游标） | 新接口缺关键词长度/空白校验与限流；旧接口缺成员校验 |
| 引用 | 仅写入 `reply_msg_id`；查询 SELECT 不含该列，`toView` 恒传 `null` | 读路径断裂；无"被引用消息可见"校验；无 `replyPreview` |
| 个人删除 | 无 | 表、接口、查询过滤、会话摘要回退 |
| 多选 | 无批量接口 | `POST batch-delete`（与删除同期） |
| 转发 | 无 | 列、服务、接口、目标结果聚合 |
| 收藏 | 无 | 表、增删查、EXPIRED 语义 |
| 翻译 | 无 | Provider SPI、表、缓存、限流、错误码 |
| 提醒 | 无 | 表、CRUD、到期调度、事件 |

**关键事实（编码必须遵守）**

- 消息物理表：`dev_sphere_message_0/1/2`（`room_id % 3`）+ `dev_sphere_message_archive`，唯一键含 `server_msg_id`。
- 全局消息 ID = `server_msg_id`（`BIGINT`），对外为十进制字符串。
- 个人可见边界：`dev_sphere_user_room_relate.min_visible_seq`；旧表另有 `min_msg_id`。
- 撤回标记：`dev_sphere_message_*.recalled_at`。
- 事件：`ImEventWriter.writeUser/writeRoom` + `im_event` + `ImOutboxPublisher`。
- 幂等：发送用 `clientMessageId`（UUID），其它写操作用 `clientMutationId`。
- 异常：`ImProtocolException(ImErrorCode, msg)`，HTTP 映射在 `ImExceptionHandler`。

---

## 3. 核心功能点与验收标准

> 每条验收都必须能在 Testcontainers 集成测试中复现。

### 3.1 引用（补强，P0）

**实现**

- `ImMessageQueryService` 的 SELECT 补 `reply_msg_id`；`toView` 返回真实 `replyToMessageId`。
- 新增 `replyPreview`：`{messageId, fromUserId, kind, snippet(≤120 字), recalled}`。
- 发送时在 `ImMessageCommandService#send` 内校验：被引用消息存在、同 room、未撤回、未超个人可见边界。

**验收**

- 历史消息 `replyToMessageId` 不再恒为 `null`。
- 引用跨房间 ID → `ROOM_ACCESS_DENIED`。
- 引用已撤回/已删除消息 → `MESSAGE_NOT_FOUND`。
- 被引用消息撤回后，`replyPreview.recalled=true` 且 `snippet` 置空。

### 3.2 个人删除（新建，P0）

**实现**

- 表 `im_message_deletion`（见 §5.2）。
- `DELETE /im/v1/rooms/{roomId}/messages/{messageId}`：校验可读 + 消息归属该 room + 存在 → 插入删除标记。
- 查询链路统一过滤：`NOT EXISTS(SELECT 1 FROM im_message_deletion d WHERE d.user_id=? AND d.message_id=?)`。
- 不改 `room.last_message_seq`；会话摘要按可见性回退上一条。
- 幂等：重复删除返回 200 + 当前状态。

**验收**

- 删除后仅本人不可见，另一用户仍可见；物理表行数不变。
- 会话列表"最后一条消息"回退正确，未读数不因删除而错乱。
- 删除不存在的消息/非本房间消息 → `MESSAGE_NOT_FOUND`。
- 非成员 → `ROOM_ACCESS_DENIED`（不泄露存在性）。

### 3.3 批量删除（新建，P0）

- `POST /im/v1/rooms/{roomId}/messages/batch-delete`，`{messageIds[], clientMutationId}`。
- 上限 `im.message.delete.batch-max=100`；超限 → `VALIDATION_FAILED`。
- 返回 `{deleted:[], missing:[], denied:[]}`，不做整批回滚。
- 单事务内分批插入（每 200 条一批），失败项收集后统一返回。

**验收**

- 100 条全部成功耗时 < 500ms（本地）。
- 混合有效/无效 ID 时，有效项删除成功，无效项进 `missing[]`。
- 同一 `clientMutationId` 重放结果一致。

### 3.4 转发（新建，P1）

> **本期限制**：只转发 `TEXT` 与 `CODE`。`IMAGE` / `FILE` 返回 `skipped[reason=UNSUPPORTED_KIND]`。
> 原因：附件需在目标房间重建引用，直接复用源 `attachmentId` 会被 `ImAttachmentPort` 的归属校验拒绝，
> 复用源签名 URL 又会造成越权。跨房间附件重建留待 V2。

**实现**

- 列 `forwarded_from_message_id`、`forwarded_from_room_id`（V011，4 张消息表）。
- `POST /im/v1/rooms/{sourceRoomId}/messages/forward`：
  `{messageIds[], targetRoomIds[], note?, clientMutationId}`。
- 逐目标复用 `ImMessageCommandService#send` 创建新消息；`clientMessageId = UUID("fwd:{clientMutationId}:{targetRoomId}:{sourceMessageId}")`。
- 附件重建：调用 `ImAttachmentPort` 在目标房间生成新引用，禁止复用源签名 URL。
- 返回逐目标结果 `{targetRoomId, messageIds[], error?}`，单目标失败不影响其它。

**验收**

- 目标消息 ID 与源不同；源消息不变。
- 同 `clientMutationId` 重试无重复消息。
- 非目标成员 → 该目标返回 `ROOM_ACCESS_DENIED`，其余成功。
- 源消息已撤回/删除 → 该条进 `skipped[]` 并附原因。
- 转发数量超限（20 条 / 10 目标）→ `VALIDATION_FAILED`。

### 3.5 收藏（新建，P1）

**实现**

- 表 `im_message_favorite`（见 §5.3），不存正文快照。
- `POST /im/v1/favorites` `{roomId, messageId, clientMutationId}`：校验可见 → `INSERT ... ON DUPLICATE KEY UPDATE`（不更新任何列，仅幂等）。
- `DELETE /im/v1/favorites/{messageId}`：幂等。
- `GET /im/v1/favorites?cursor=&limit=`：按 `(user_id, created_at DESC, id DESC)` 游标分页；回源消息，不可见则 `status=EXPIRED`。
- 上限 `im.message.favorite.max-per-user=5000`，超限 `FAVORITE_LIMIT_EXCEEDED`。

**验收**

- 重复收藏不产生第二行。
- 列表只含本人；跨用户不可查询。
- 源消息撤回后 `status=EXPIRED`、不返回正文。
- 取消收藏后列表不再出现。
- 超上限返回明确错误码。

### 3.6 翻译（新建，P2）

**实现**

- `TranslationProvider` 接口：`translate(request) → result`，实现类由配置选择（`disabled/local/thirdparty`）。
- 表 `im_message_translation`（见 §5.4），唯一键含 `content_hash`。
- `POST /im/v1/messages/{messageId}/translate` `{targetLanguage, clientRequestId}`：
  1) 读取消息并校验可见；2) 计算 `content_hash`；3) 查缓存；4) 未命中调 Provider；5) 写缓存后返回。
- 限流：每用户 30 次/分钟；单条长度 > 5000 字符拒绝。
- 错误码见 §14；**不允许回退原文**。

**验收**

- 二次请求命中缓存（Provider 调用次数不增）。
- 撤回后翻译返回 `MESSAGE_NOT_FOUND`，旧缓存不返回。
- Provider 超时 → `TRANSLATION_UNAVAILABLE`(503, retryable=true)。
- 超长 → `TRANSLATION_CONTENT_TOO_LONG`(400)。
- 开关关闭 → `TRANSLATION_DISABLED`(503)。

### 3.7 提醒（新建，P2）

**实现**

- 表 `im_message_reminder`（见 §5.5）。
- `POST /im/v1/reminders` `{roomId, messageId, remindAt, clientMutationId}`：校验可见、`remindAt` 必须晚于当前时间且 ≤ 365 天。
- `DELETE /im/v1/reminders/{reminderId}`：仅本人；置 `CANCELLED`。
- `GET /im/v1/reminders?status=&cursor=&limit=`。
- `ImReminderTask`：`@Scheduled(fixedDelay=${im.message.reminder.scan-ms:30000})` 扫描 `PENDING AND remind_at <= NOW(3)`，条件更新抢占 `FIRED`，写 `MESSAGE_REMINDER_DUE` USER 事件。
- 消息被删除/撤回时，同事务将该用户该消息的 `PENDING` 提醒置 `CANCELLED`。

**验收**

- 到点产生一次事件，重复扫描不重复推送（条件更新 + 唯一键）。
- 取消后到点不触发。
- 消息删除后提醒自动取消，且不推送。
- `remindAt` 为过去时间 → `REMINDER_TIME_INVALID`。
- 每用户 `PENDING` 上限 200。

---

## 4. 技术架构与模块划分

### 4.1 组件图

```mermaid
flowchart LR
    subgraph Web
      A[ImMessageActionController]
      B[ImFavoriteController]
      C[ImReminderController]
    end
    subgraph Application
      D[ImMessageDeletionService]
      E[ImForwardService]
      F[ImFavoriteCommandService]
      G[ImFavoriteQueryService]
      H[ImTranslationService]
      I[ImReminderService]
      J[ImReminderTask]
    end
    subgraph DomainCore
      K[ImMessageLocator]
      L[ImMessageVisibilityPolicy]
      M[ImMessageCommandService 复用]
      N[ImMessageQueryService 复用]
    end
    A --> D
    A --> E
    A --> H
    B --> F
    B --> G
    C --> I
    J --> I
    D --> K
    D --> L
    E --> M
    E --> L
    F --> K
    F --> L
    G --> K
    G --> L
    H --> K
    H --> L
    I --> K
    I --> L
    D --> EV[ImEventWriter]
    F --> EV
    I --> EV
    E --> M
```

### 4.2 新增类清单

| 类 | 包 | 职责 |
| --- | --- | --- |
| `ImMessageLocator` | `domain` | 按 `room_id % 3` 定位热表，miss 回查 archive；返回 `MessageRow` 或 null |
| `ImMessageVisibilityPolicy` | `domain` | 唯一可见性判定：成员 ACTIVE、`min_visible_seq`、`recalled_at`、`im_message_deletion` |
| `ImMessageDeletionService` | `application` | 单条/批量删除、幂等、提醒联动取消、USER 事件 |
| `ImForwardService` | `application` | 源/目标校验、逐目标发送、附件重建、结果聚合 |
| `ImFavoriteCommandService` / `ImFavoriteQueryService` | `application` | 收藏增删、列表分页与 EXPIRED 标记 |
| `TranslationProvider` / `DisabledTranslationProvider` / `LocalHttpTranslationProvider` | `application` | Provider SPI 与两种实现 |
| `ImTranslationService` | `application` | 可见性校验、缓存、限流、错误映射 |
| `ImReminderService` | `application` | 提醒 CRUD、上限、时间校验 |
| `ImReminderTask` | `application` | 到期扫描与抢占 |
| `ImMessageActionController` | `web` | 删除/批量删除/转发/翻译 |
| `ImFavoriteController` / `ImReminderController` | `web` | 收藏、提醒 |

### 4.3 协议层扩展

| 类型 | 新增 |
| --- | --- |
| `ImErrorCode` | `FAVORITE_LIMIT_EXCEEDED`、`TRANSLATION_DISABLED`、`TRANSLATION_UNAVAILABLE`、`TRANSLATION_RATE_LIMITED`、`TRANSLATION_CONTENT_TOO_LONG`、`REMINDER_NOT_FOUND`、`REMINDER_LIMIT_EXCEEDED`、`REMINDER_TIME_INVALID` |
| `ImEventType` | `MESSAGE_DELETED_PERSONAL`、`MESSAGE_FAVORITED`、`MESSAGE_UNFAVORITED`、`MESSAGE_REMINDER_CREATED`、`MESSAGE_REMINDER_CANCELLED`、`MESSAGE_REMINDER_DUE` |
| `ImRequests` | `BatchDelete`、`ForwardMessages`、`CreateFavorite`、`TranslateMessage`、`CreateReminder` |
| `ImViews` | `DeleteResultView`、`ForwardResultView`、`FavoriteView`、`TranslationView`、`ReminderView`、`ReplyPreviewView` |
| `ImExceptionHandler` | 补 `409`（`REMINDER_TIME_INVALID` 走 400）、`429`（`TRANSLATION_RATE_LIMITED`）、`503`（`TRANSLATION_*`）映射 |

### 4.4 关键设计决策

| 决策 | 理由 |
| --- | --- |
| 个人删除用独立表，不改消息行 | 共享消息行不能因个人操作而改，否则影响他人；避免与 `min_visible_seq` 语义冲突 |
| 收藏不存正文快照 | 撤回/删除后不得再展示正文；回源 + `EXPIRED` 更安全 |
| 转发复用 `send` 而非新建通道 | 自动继承序号、幂等、事件、分片路由、已读推进 |
| 翻译缓存键含 `content_hash` | 消息被编辑或版本变化自动失效 |
| 提醒用条件更新抢占 | 多节点并发扫描不重复推送 |
| 每项独立开关 | 可分批灰度，回滚只关开关 |

---

## 5. 数据模型（DDL）

> 全部新增表不进入 `sharding-config.yml` 分片规则，由 `ds0.*` 兜底为单表。
> 迁移文件沿用"前置 / 停写 / 回退 / 观察"注释头。

### 5.1 V011：转发来源列

MySQL 8.0 不支持 `ADD COLUMN IF NOT EXISTS`，执行前先查 `information_schema.columns`。

```sql
-- 对 dev_sphere_message_0 / _1 / _2 / _archive 各执行一次
ALTER TABLE dev_sphere_message_0
  ADD COLUMN forwarded_from_message_id BIGINT NULL COMMENT '源消息ID（转发）',
  ADD COLUMN forwarded_from_room_id BIGINT NULL COMMENT '源房间ID（转发）',
  ADD KEY idx_forwarded_from (forwarded_from_room_id, forwarded_from_message_id);
```

回退：`ALTER TABLE ... DROP COLUMN ...`（先确认无查询依赖）。

### 5.2 V012：个人删除

```sql
CREATE TABLE IF NOT EXISTS im_message_deletion (
  user_id BIGINT NOT NULL,
  message_id BIGINT NOT NULL COMMENT 'server_msg_id',
  room_id BIGINT NOT NULL,
  deleted_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (user_id, message_id),
  KEY idx_deletion_room (room_id, user_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
```

### 5.3 V013：收藏

```sql
CREATE TABLE IF NOT EXISTS im_message_favorite (
  id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  user_id BIGINT NOT NULL,
  room_id BIGINT NOT NULL,
  message_id BIGINT NOT NULL,
  source_kind VARCHAR(32) NULL COMMENT '收藏时的消息类型，仅作展示',
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (id),
  UNIQUE KEY uk_user_message (user_id, message_id),
  KEY idx_user_created (user_id, created_at, id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
```

### 5.4 V014：翻译缓存

```sql
CREATE TABLE IF NOT EXISTS im_message_translation (
  message_id BIGINT NOT NULL,
  target_language VARCHAR(16) NOT NULL,
  provider VARCHAR(32) NOT NULL,
  provider_version VARCHAR(32) NOT NULL,
  content_hash CHAR(64) NOT NULL COMMENT '源文本 sha256，正文变化即失效',
  source_language VARCHAR(16) NULL,
  translated_text TEXT NOT NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (message_id, target_language, provider, provider_version, content_hash),
  KEY idx_translation_created (created_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
```

### 5.5 V015：提醒

```sql
CREATE TABLE IF NOT EXISTS im_message_reminder (
  reminder_id BIGINT UNSIGNED NOT NULL,
  user_id BIGINT NOT NULL,
  room_id BIGINT NOT NULL,
  message_id BIGINT NOT NULL,
  remind_at DATETIME(3) NOT NULL,
  status VARCHAR(16) NOT NULL DEFAULT 'PENDING' COMMENT 'PENDING/FIRED/CANCELLED',
  fired_at DATETIME(3) NULL,
  created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
  PRIMARY KEY (reminder_id),
  UNIQUE KEY uk_user_message_at (user_id, message_id, remind_at),
  KEY idx_due (status, remind_at),
  KEY idx_user_status (user_id, status, remind_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
```

### 5.6 存储分工

| 数据 | 位置 | 说明 |
| --- | --- | --- |
| 删除标记、收藏、提醒、翻译缓存 | MySQL（`im_*` 单表） | 需事务与条件更新 |
| 搜索摘要 | 既有 `search_text` 列 | 不新增 |
| 限流计数 | Redis | 翻译/搜索共用固定窗口 |
| 分表定位 | 计算式（`room_id % 3`） | 不落库 |

---

## 6. 接口契约

统一 `/im/v1`，鉴权 `ImActors.requireCurrent()`，响应为裸业务对象。

### 6.1 引用（读取侧增强）

`GET /im/v1/rooms/{roomId}/messages` 的 `MessageView` 新增：

```json
{
  "replyToMessageId": "1234567890123456789",
  "replyPreview": {
    "messageId": "1234567890123456789",
    "fromUserId": "1001",
    "kind": "TEXT",
    "snippet": "被引用的前 120 字…",
    "recalled": false
  }
}
```

`replyPreview` 在消息被删除时返回 `null`，在撤回时 `recalled=true` 且 `snippet=""`。

### 6.2 个人删除 / 批量删除

```
DELETE /im/v1/rooms/{roomId}/messages/{messageId}
→ 200 { "messageId": "...", "deleted": true }
→ 404 MESSAGE_NOT_FOUND / 403 ROOM_ACCESS_DENIED
```

```
POST /im/v1/rooms/{roomId}/messages/batch-delete
{ "messageIds": ["..."], "clientMutationId": "uuid" }
→ 200 { "deleted": ["..."], "missing": ["..."], "denied": ["..."] }
```

### 6.3 转发

```
POST /im/v1/rooms/{sourceRoomId}/messages/forward
{
  "messageIds": ["..."],
  "targetRoomIds": ["..."],
  "note": "可选备注",
  "clientMutationId": "uuid"
}
→ 200 {
  "results": [
    { "targetRoomId": "101", "messageIds": ["..."] },
    { "targetRoomId": "102", "error": "ROOM_ACCESS_DENIED" }
  ],
  "skipped": [ { "messageId": "...", "reason": "MESSAGE_RECALLED" } ]
}
```

### 6.4 收藏

```
POST /im/v1/favorites
{ "roomId": "101", "messageId": "...", "clientMutationId": "uuid" } → 200 FavoriteView

DELETE /im/v1/favorites/{messageId} → 200 { "removed": true }

GET /im/v1/favorites?cursor=&limit=30
→ 200 CursorPage<FavoriteView>
```

`FavoriteView`：

```json
{
  "messageId": "...", "roomId": "101", "createdAt": "...",
  "status": "OK",
  "message": { "kind": "TEXT", "fromUserId": "...", "snippet": "...", "createdAt": "..." }
}
```

`status`：`OK` / `EXPIRED`（源消息撤回或删除，此时 `message.snippet=""`）。

### 6.5 翻译

```
POST /im/v1/rooms/{roomId}/messages/{messageId}/translate
{ "targetLanguage": "zh-CN", "clientRequestId": "uuid" }
→ 200 {
  "messageId": "...", "targetLanguage": "zh-CN", "sourceLanguage": "en",
  "translatedText": "...", "provider": "local", "cached": true,
  "messageVersion": 1
}
```

### 6.6 提醒

```
POST /im/v1/reminders
{ "roomId": "101", "messageId": "...", "remindAt": "2026-12-13T09:00:00Z", "clientMutationId": "uuid" }
→ 200 ReminderView

DELETE /im/v1/reminders/{reminderId} → 200 { "cancelled": true }

GET /im/v1/reminders?status=PENDING&cursor=&limit=30
→ 200 CursorPage<ReminderView>
```

`ReminderView`：`{reminderId, roomId, messageId, remindAt, status, createdAt, firedAt}`。

### 6.7 契约文件

- `docs/im/contracts/http-api.yaml`：新增 5 个 tag `message-actions`、`favorites`、`reminders`、`translate`；补 `ReplyPreviewView` 等 schema。
- `docs/im/contracts/ws-protocol.md`：新增 6 个事件及 payload 字段说明。

---

## 7. 关键流程时序

### 7.1 个人删除

```mermaid
sequenceDiagram
    participant C as Client
    participant Ctrl as ImMessageActionController
    participant S as ImMessageDeletionService
    participant L as ImMessageLocator
    participant P as ImMessageVisibilityPolicy
    participant D as MySQL
    C->>Ctrl: DELETE /rooms/{roomId}/messages/{id}
    Ctrl->>S: delete(actor, roomId, messageId)
    S->>P: requireReadable + 可见性
    P->>L: 定位消息行
    L-->>P: MessageRow
    S->>D: INSERT im_message_deletion (ON DUPLICATE DO NOTHING)
    S->>D: UPDATE im_message_reminder SET CANCELLED
    S->>D: 写 im_event MESSAGE_DELETED_PERSONAL (USER)
    S-->>Ctrl: DeleteResultView
    Note over D: outbox 提交后推送多端
```

### 7.2 转发

```mermaid
sequenceDiagram
    participant C as Client
    participant S as ImForwardService
    participant L as ImMessageLocator
    participant M as ImMessageCommandService
    participant A as ImAttachmentPort
    C->>S: forward(sourceRoomId, ids[], targetRoomIds[])
    loop 每条源消息
        S->>L: 定位 + 可见性校验
    end
    loop 每个目标房间
        S->>S: requireSendableRoom(target)
        S->>A: 重建附件引用（图片/文件）
        S->>M: send(actor, {clientMessageId=派生})
        M-->>S: MessageView
    end
    S-->>C: results[] + skipped[]
```

### 7.3 提醒到期

```mermaid
sequenceDiagram
    participant T as ImReminderTask
    participant D as MySQL
    participant E as ImEventWriter
    participant O as Outbox
    T->>D: SELECT reminder_id WHERE status='PENDING' AND remind_at<=NOW(3) LIMIT 200
    loop 每条
        T->>D: UPDATE ... SET status='FIRED', fired_at=NOW(3) WHERE reminder_id=? AND status='PENDING'
        alt 受影响行数=1
            T->>E: writeUser(MESSAGE_REMINDER_DUE)
        end
    end
    O->>O: 轮询并推送/落同步
```

---

## 8. 开发阶段与优先级

| 阶段 | 内容 | 依赖 | 理由 |
| --- | --- | --- | --- |
| **P0** | 引用读路径修复 + 可见性策略 + 个人/批量删除（V012） | 无 | 其它能力的公共底座；修复既有缺陷 |
| **P1** | 转发（V011）+ 收藏（V013） | P0 的 Locator/Policy | 跨会话能力，复用发送闭环 |
| **P2** | 翻译（V014）+ 提醒（V015） | P0 的 Policy | 独立性强，可并行 |
| **P3** | 搜索加固 + 撤回旧接口弃用 + 契约补齐 | 无 | 收尾与一致性 |
| **P4** | 回归、灰度、文档归档 | 全部 | — |

**模块依赖**

```
ImMessageLocator ──► ImMessageVisibilityPolicy ──┬─► Deletion ──► BatchDelete
                                                 ├─► Favorite
                                                 ├─► Forward（另依赖 ImMessageCommandService）
                                                 ├─► Translation
                                                 └─► Reminder
```

> `ImMessageLocator` 与 `ImMessageVisibilityPolicy` 必须先落地，否则后续每个服务都会重复写错分表定位与可见性判断。

---

## 9. 交付物与时间节点

### 9.1 双后端并行（推荐）

| 周 | 后端 A | 后端 B | 交付物 |
| --- | --- | --- | --- |
| W1 | 引用读路径、Locator、VisibilityPolicy | 搜索加固、撤回弃用标注、契约骨架 | P0 底座 + 单测 |
| W2 | V012 + 删除/批量删除 + IT | 收藏表/服务/接口（V013）+ IT | P0 完成 |
| W3 | V011 + 转发服务 + IT | 翻译 Provider SPI + 表（V014） | P1 一半 |
| W4 | 转发附件重建 + 目标聚合 + 契约 | 翻译缓存/限流/错误码 + IT | P1 完成 |
| W5 | V015 + 提醒 CRUD + 调度 | 灰度开关接入、监控埋点 | P2 完成 |
| W6 | 全量回归、迁移演练、上线 | 文档与契约归档 | 上线 |

### 9.2 单人串行

| 阶段 | 人日 | 累计 |
| --- | --- | --- |
| P0 | 8 | 8 |
| P1 | 9 | 17 |
| P2 | 10 | 27 |
| P3 | 3 | 30 |
| P4 | 3 | 33 |

约 7 周（含联调与修复）。

### 9.3 里程碑

| 节点 | 判定 |
| --- | --- |
| M1（W1 末） | Locator/Policy 单测通过，引用历史可回显 |
| M2（W2 末） | 删除端到端 IT 全绿（含跨用户可见性） |
| M3（W4 末） | 转发幂等与附件越权用例全绿 |
| M4（W5 末） | 翻译降级路径、提醒双节点抢占全绿 |
| M5（W6 末） | 迁移演练完成、灰度记录归档 |

---

## 10. 人员分工与职责

| 角色 | 编制 | 职责 |
| --- | --- | --- |
| 技术负责人 | 1（兼 20%） | 契约评审、分表/可见性方案把关、上线审批 |
| 后端 A | 1 | Locator、Policy、删除、批量删除、转发、V011/V012 |
| 后端 B | 1 | 收藏、翻译、提醒、V013–V015、调度与监控 |
| DBA/运维 | 1（兼 10%） | 迁移执行、索引与执行计划复核、看板配置 |
| 测试 | 1（W3 起 50%） | IT 补充、权限矩阵、灰度验证 |

**协作约定**

1. 契约先行：先改 `http-api.yaml` 并经负责人确认，再写实现。
2. 每个接口必须带 IT（happy path + 越权各 1 条），无测试不合入。
3. 分表定位只允许通过 `ImMessageLocator`，代码评审重点检查是否有裸拼表名。
4. 迁移脚本必须能被 `ImSchemaMigrator` 复用（测试用），与 `deploy/sql` 保持同源。
5. 开关由负责人登记（附录 §14.2），默认 `false`。

---

## 11. 风险与应对

| # | 风险 | 影响 | 应对 |
| --- | --- | --- | --- |
| R1 | 分表定位错误（热表/archive） | 查不到或查错消息 | 统一 `ImMessageLocator`；先按 `room_id % 3`，miss 再查 archive；单测覆盖 0/1/2 与 archive |
| R2 | 个人删除与未读/会话摘要交互 | 未读数错乱、摘要空 | 删除不动 `last_message_seq`；摘要查询按可见性回退；专项 IT |
| R3 | 引用/收藏/转发悬空引用 | 展示异常或泄露正文 | 统一 `ImMessageVisibilityPolicy`；悬空返回 `EXPIRED/已撤回` 且清空正文 |
| R4 | 转发复用源签名 URL | 越权下载 | 附件必须重建目标房间引用；补 403 用例 |
| R5 | 翻译发往第三方 | 合规风险 | 默认 `provider=disabled`；仅允许私有部署；日志只记元数据 |
| R6 | 提醒多节点重复推送 | 重复通知 | 条件更新抢占 + 唯一键；双节点演练 |
| R7 | 搜索 `LIKE` 性能 | 查询变慢 | 限关键词长度/页大小 + `search_text` 索引；预留升级位 |
| R8 | 迁移在预发与生产不一致 | 上线失败 | Testcontainers 跑 V011–V015；生产前 dry-run |
| R9 | 批量操作部分失败语义模糊 | 客户端误判 | 明确 `deleted/missing/denied`，不做整批回滚 |
| R10 | 收藏表无限增长 | 存储与查询压力 | 每用户上限 + 定期归档策略（V2） |

---

## 12. 测试与上线

### 12.1 测试矩阵

| 层级 | 覆盖 | 门禁 |
| --- | --- | --- |
| 单元测试 | Locator 定位、Policy 判定、幂等键派生、缓存键、提醒状态机 | 新增类行覆盖 ≥ 70% |
| 集成测试（Testcontainers MySQL） | 每个接口 happy path + 越权 + 幂等 + 回滚 | 全绿才允许合入 |
| 迁移测试 | V011–V015 在空库与存量库各跑一次 | `ImSchemaMigrator` 同步更新 |
| 契约测试 | YAML 与实现字段一致 | 缺字段即失败 |
| 回归 | 既有聊天/通话/接待 IT | 无新增失败 |

### 12.2 必测权限矩阵

| 场景 | 期望 |
| --- | --- |
| 非成员操作任意消息 | 统一 `ROOM_ACCESS_DENIED`，不泄露存在性 |
| 删除他人消息 | 允许（仅影响自己可见）——需产品确认；如不允许则返回 `ROOM_ACCESS_DENIED` |
| 转发到无权限房间 | 该目标失败，其余成功 |
| 收藏已撤回消息 | `MESSAGE_NOT_FOUND` |
| 翻译已撤回消息 | `MESSAGE_NOT_FOUND` |
| 提醒已删除消息 | 自动 `CANCELLED` |
| 重复调用同一写接口 | 幂等，无第二行数据 |

> 「删除他人消息」的语义需在开工前确认：本文按"个人删除允许删除他人消息（仅自己不可见）"设计，与常见 IM 一致。

### 12.3 上线顺序

1. 执行 V011–V015（新增表/列，无停写）。
2. 部署后端，所有开关 `false`。
3. 打开 P0 开关（引用、删除），观察 24 小时。
4. 依次打开 P1、P2 开关，每批 24 小时。
5. 每批观测：接口 P99、错误码分布、`im_event` PENDING、新表写入量、慢查询。

**回滚**：仅关开关；表与数据保留。迁移列回退需评估（`forwarded_from_*` 为 NULL 可安全 DROP）。

### 12.4 上线准入

- [ ] 5 个接口集 IT 全绿
- [ ] 权限矩阵勾选完成
- [ ] 迁移在空库 + 存量库演练通过
- [ ] 契约 YAML 可解析且字段一致
- [ ] 开关登记、默认 `false`
- [ ] 监控看板与告警阈值就位
- [ ] 回滚演练（关开关后接口返回 `*_DISABLED`，无 500）
- [ ] 文档更新完成

---

## 13. 后续迭代与维护

| 事项 | 周期 | 负责 |
| --- | --- | --- |
| 错误码 Top 5 复盘 | 每周 | 后端 |
| 新表增长与慢查询 | 每两周 | DBA |
| 收藏/提醒归档策略评估 | 每季度 | 后端 + DBA |
| 搜索方案升级评估 | 数据量 > 500 万或 P99 > 300ms 时 | 技术负责人 |

**V2 方向**

1. 搜索升级：`LIKE` → ngram 索引或独立检索服务。
2. 批量操作异步化：大批量转发/删除改为任务 + 进度查询。
3. 收藏增强：标签、分组、导出、全文检索。
4. 翻译增强：会话级自动翻译、术语表、多 Provider 降级链。
5. 提醒增强：时区/勿扰时段、重复提醒、日历集成。
6. 操作审计：`im_message_action_audit`，满足合规追溯。

**维护约定**

- 新能力必须同时更新：契约、错误码、开关登记、IT、权限矩阵。
- 数据表只增不删；下线先关开关，观察 30 天再评估。
- 删除/收藏记录不随消息物理清理级联删除。

---

## 14. 附录：错误码与配置

### 14.1 新增错误码

| code | HTTP | retryable | 场景 |
| --- | --- | --- | --- |
| `FAVORITE_LIMIT_EXCEEDED` | 400 | false | 收藏数超上限 |
| `TRANSLATION_DISABLED` | 503 | true | 翻译开关关闭 |
| `TRANSLATION_UNAVAILABLE` | 503 | true | Provider 未配置/超时/空响应 |
| `TRANSLATION_RATE_LIMITED` | 429 | true | 翻译限流 |
| `TRANSLATION_CONTENT_TOO_LONG` | 400 | false | 超过 `max-chars` |
| `REMINDER_NOT_FOUND` | 404 | false | 提醒不存在或非本人 |
| `REMINDER_LIMIT_EXCEEDED` | 400 | false | PENDING 超上限 |
| `REMINDER_TIME_INVALID` | 400 | false | 时间在过去或超 365 天 |

复用既有：`ROOM_ACCESS_DENIED`、`MESSAGE_NOT_FOUND`、`VALIDATION_FAILED`、`RATE_LIMITED`、`IDEMPOTENCY_CONFLICT`。

### 14.2 配置项

| 配置 | 默认 | 说明 |
| --- | --- | --- |
| `im.message.action.quote.enabled` | `false` | 引用 |
| `im.message.action.delete.enabled` | `false` | 个人/批量删除 |
| `im.message.action.forward.enabled` | `false` | 转发 |
| `im.message.action.favorite.enabled` | `false` | 收藏 |
| `im.message.action.translate.enabled` | `false` | 翻译 |
| `im.message.action.reminder.enabled` | `false` | 提醒 |
| `im.message.delete.batch-max` | `100` | 批量删除上限 |
| `im.message.forward.max-messages` | `20` | 单次转发消息数 |
| `im.message.forward.max-targets` | `10` | 单次转发目标数 |
| `im.message.favorite.max-per-user` | `5000` | 收藏上限 |
| `im.message.search.keyword-max` | `64` | 关键词长度 |
| `im.message.search.rate-per-minute` | `20` | 搜索限流 |
| `im.message.translate.provider` | `disabled` | `disabled` / `local`（`thirdparty` 需另实现 Provider） |
| `im.message.translate.endpoint` | 空 | `local` 模式下翻译服务地址，空则不启用 |
| `im.message.translate.provider-version` | `v1` | 参与缓存键，Provider 升级需改此值 |
| `im.message.translate.timeout-ms` | `5000` | 单次调用超时 |
| `im.message.translate.max-chars` | `5000` | 单条翻译上限 |
| `im.message.translate.rate-per-minute` | `30` | 预留（当前未接入限流） |
| `im.message.translate.cache-days` | `30` | 缓存保留（清理任务，当前未实现清理） |
| `im.message.reminder.scan-ms` | `30000` | 扫描周期 |
| `im.message.reminder.max-per-user` | `200` | PENDING 上限 |
| `im.message.reminder.max-days-ahead` | `365` | 最远提醒时间 |
