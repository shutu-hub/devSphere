# Design

> Lead 确认（2026-12-16）：本设计的迁移编号 0007、收藏数据/墓碑/Outbox user 聚合、POST/DELETE API 与来源规则、sync v4/WS 保持 v3、Files 侧缺口由本变更补齐、M1 无收藏上限/限流风险、UI 合同增补与前置门禁均已被 [Lead 裁决 §9](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md) 确认；当前状态：规划完成，尚未 Apply/实现，且前置 G2/pin/im-files 未完成。

> 状态：规划完成，尚未 Apply、实现或测试。本设计按 lead 2026-12-16 对 M1 表情范围、迁移编号、Files 职责与接口缺口的指示，以及 [Lead 第一阶段裁决](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md)、[im-files design](../im-files/design.md) 编写；设计中的具体错误码/状态码/接口字段为 Apply 前冻结草案，若与已冻结的 Files/G2/im-files 接口冲突，先修本 change 的设计与验收，不以实现迁就差异或削弱断言。前置 G2 → pin → `im-files` 未完成时，本变更保持 blocked。

## Context

本变更是微信式基础 IM 的**个人表情收藏波次**，位于 `im-files` 之后：`im-files` 已设计真实 Files 服务、`text/plain|image|file|sticker` 消息、file grant、`file_references` 与独立 Files 引用事件流，并将 `user_sticker_favorites`、收藏 API/UI、收藏发送资格扩展、收藏 verify 与 `/sync` v4 留给本变更。本变更只在既有服务与新 Files 合同上增加收藏事实和用户链路，不重做 P1 的消息/幂等/同步恢复，也不重做 G2 联系人/群、置顶或 `im-files`。

规划时点的当前事实（2026-12-16，需在 Apply 前重新核对）：

- Collaboration 迁移目录存在 `0001`、`0002`、`0003`、`0004`；`0005`（置顶）、`0006`（群头像）和 Files 新服务尚未在本工作树落地/验收。`/v1/sync` 代码已出现 v3 联系人/申请/黑名单页段，但这不等于 G2/pin/im-files 的门禁已通过。
- `syncwave-rust/services/files` 仍按占位边界处理；Files DB/对象存储/引用事件流、Files 服务与 grant 验证的真实运行证据属于 `im-files`，尚不能假设已存在。当前没有 `user_sticker_favorites`、收藏 API、收藏 grant context、收藏 verify、`sticker_favorites` 同步页段或收藏 UI。
- `im-files` 设计已冻结：Files `file_references` 支持 `ref_type='sticker_favorite'`（`ref_id=user_id`、`scope_id=NULL`、`ref_version=favorite_version`）；Files 读 grant 允许 `purpose='sticker_favorite'` 并要求安全位图；scope release 不删除收藏引用。但该设计同时明确：Files worker 的收藏 verify、Collaboration 的收藏 verify 分支、`aggregate_type='user'` 的 Outbox/事件消费、收藏用户链路不在 `im-files` 交付。
- 因此本变更有两个硬前置：**服务端前置**（G2、pin、`im-files` 的真实迁移/服务/流/ACL/UI 基础）和 **Files 侧接口缺口**（若 `im-files` 实际交付的 reserve/verify/事件消费/Outbox Worker 缺少本设计所需收藏行为，必须在本 change 的跨服务任务中补齐或记录 blocked，不能用 mock、跳过或假设接口已就绪）。

设计输入： [微信式基础 IM 执行计划](../../../docs/refactor/wechat-im-parity-plan.md)、[表情/自定义表情调研 05](../../../docs/refactor/wechat-im-parity/research/05-stickers-emoji.md)、[schema/性能调研 07](../../../docs/refactor/wechat-im-parity/research/07-schema-perf.md)、[Lead 裁决](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md)、[im-files design](../im-files/design.md)、[G2 design](../g2-contacts-groups/design.md)、[置顶 design](../im-conversation-pin/design.md)、[Web 设计草案](../../../docs/refactor/wechat-im-parity/design-drafts/web-design.md)、[Collaboration 设计草案](../../../docs/refactor/wechat-im-parity/design-drafts/collaboration-design.md) 与 [Files 设计草案](../../../docs/refactor/wechat-im-parity/design-drafts/files-design.md)。当前 `openspec/specs/` 没有已归档主规格；本变更不修改 G2、pin 或 `im-files` 的 artifacts。

## Goals / Non-Goals

**Goals**

1. 真实的个人表情收藏 M1：数据归 Collaboration（关系、资格、版本、墓碑、同步），文件字节/元数据/引用/读取授权验证归 Files；不复制文件元数据或字节。
2. 用户 Bearer 的添加/取消收藏 API，来源只允许当前可见 `sticker` 消息或本人上传的 `purpose=sticker` 安全位图；普通 `image` 消息不在 M1。集合权威读取只走 `/sync` v4。
3. 收藏添加/取消采用版本墓碑与 Files `sticker_favorite` reference 预留/确认/释放；版本严格单调，并发的 add/remove/re-add 不得覆盖更高版本；所有本地写事务无外部网络调用。
4. 从收藏发送 `sticker` 的资格从 `im-files` owner-only 扩为 owner 或当前活跃收藏；读 grant 增加 `sticker_favorite` context，只依据当前活跃收藏且与来源房间成员无关。
5. 前后端、Files、Electron Main 的真实生命周期：取消/离开/撤回/解散/GC/授权撤销/重加/跨设备同步均安全；不依赖假数据、第二列表缓存或 Files 引用表授权。
6. 真实 PostgreSQL/Redis/NATS/MinIO/Files/Identity/Collaboration/Realtime/Electron 验收，包含迁移、EXPLAIN/P99、故障/重启和独立验收；本变更的跨服务接口缺口显式落到任务与门禁。

**Non-Goals**

- 不做命名 custom emoji、`:shortcode` 语法、多 pack、共享 pack、导入/分享、商店/付费/订阅、iframe、外部 GIF 搜索、reaction、表情推荐、收藏数量配额或反滥用限流。
- 不把普通 `image` 消息纳入收藏，不支持从历史 `image`/`file`/`text/plain` 消息直接收藏；不把文件保存成第二个副本，不提供用户文件删除 API。
- 不做服务端“最近使用”、最近使用同步、收藏通知、收藏 WS 帧、第二 `/sync` 或独立 HTTP 列表、客户端新实体 store。
- 不新增消息内容类型/消息文件列；不修改 `im-files` 的消息/WS v3 协议；不改 G2/pin/im-files 的既有 change artifacts、历史迁移或已完成功能。
- 不新增 Files/Identity 服务、数据库、端口、NATS 资源；若 Files 现有模型/接口不足，另经 owner/lead 授权的跨服务任务处理，不在本变更伪造扩展。
- 不实现生产部署、签名发布、备份恢复演练、生产回滚、提交/推送/归档；不声称实现/测试/独立验收通过（本轮只有规划）。

## Decisions

### D1. 所有权、服务边界与调用方向

| owner | 本变更拥有 | 明确不拥有 |
| --- | --- | --- |
| Collaboration | `user_sticker_favorites`、版本 sequence/墓碑、收藏资格与当前活跃事实、添加/取消 API、来源消息可见性校验、消息发送 owner/favorite 资格扩展、`/v1/file-grants` 的 `sticker_favorite` context、`/sync` v4 收藏页段、内部收藏 verify 分支、收藏 Outbox 事件与相应测试 | 文件字节/元数据/缩略图/对象 key/URL；Files 的引用生命周期；Files 授权验证；房间/消息所有权之外的 pack 或白名单 |
| Files | `files`/`file_references`、上传 `purpose=sticker`、安全位图/大小校验、grant 验证、`sticker_favorite` 引用/版本守卫、事件消费、Files worker 对未确认预约的对账、GC/对象回收 | 收藏关系/列表/资格、`favorite_version` 分配、来源消息可见性；不读 Collaboration DB，不在每次读取回调 Collaboration；不把引用表当授权事实 |
| Identity | 既有 access/session 认证、Files caller 的会话验证 | 收藏事实、收藏列表、公开用户目录/表情目录；不新增与收藏相关的公开 API |
| Realtime | `/v1/sync` 的 opaque token/BFF 透传与 2MiB 限制、既有 WS v3 | 收藏业务规则、收藏 WS 帧、Files 引用事件消费、业务库/SQL |
| Web/Electron | composer 表情入口、Unicode 本地数据、最近使用本地 IndexedDB、我的表情 UI、Main/Preload 的受控文件/授权通道、v4 validator/Query 合并 | 授权/资格判断、文件元数据真源、第二份收藏列表缓存、任意本地路径/URL/headers |
| platform/lead | 迁移/服务/配置/密钥/流/ACL/数据库的资源与顺序协调、前置门禁、跨 owner 变更批准 | 业务逻辑；不因测试方便添加假服务/内存替身 |

- 收藏是**每用户私有事实**；无群共享、管理员视图、公开 pack 或第二服务读取。HTTP/WS 入口复用同一业务函数；每个业务事务只在本地 PostgreSQL 内运行，**事务内不调用 Files、Identity、Realtime 或 NATS**。Files reserve 在本地事务外进行；确认/释放经本地 Outbox + 独立 Files event stream 异步消费。
- `file_references` 的 `sticker_favorite` 行只是 Files 保护对象生命周期的引用，不授予读取或发送权限；资格/当前事实只由 Collaboration 判定。Files 新请求读 grant 由 Collaboration 按当前活跃收藏签发；Files 本地验证签名/会话/文件事实，不回调 Collaboration。
- 添加/取消收藏不写 `messages`、`room_events`、`user_control_events` 或 `user_sync_counters`；不产生通知/WS 帧。只有 `file_reference` Outbox 事件写 `outbox_events`，其 `aggregate_type='user'` 只用于收藏引用事件。
- 共享文件所有权：本 change 的 Collaboration/Files/Realtime/Web 源码由各 owner 实现；`Cargo.toml`、`deploy/**`、服务配置、NATS setup/ACL、UI 设计合同由 platform/lead 或 owner 按既有边界修改。**本轮不修改任何业务源码；后续 Apply 前的 Files 跨服务任务必须在任务归属和验收中明确。**

### D2. 迁移 `0007_sticker_favorites.sql` 与数据模型

**位置与顺序**：`syncwave-rust/services/collaboration/migrations/0007_sticker_favorites.sql`，在 G2 `0003`/`0004`、pin `0005`、`im-files` `0006_room_avatar.sql` 之后执行；不得编辑 `0001`–`0006`。先确认数据库 migration 版本和前置真实证据，再执行；前置缺失时 Apply/验收保持 blocked，不跳过、不复制前序功能。

冻结 DDL：

```sql
-- 0007_sticker_favorites.sql
CREATE SEQUENCE user_sticker_favorite_version_seq AS bigint;

CREATE TABLE user_sticker_favorites (
    user_id bigint NOT NULL,
    file_id bigint NOT NULL,
    favorite_version bigint NOT NULL,
    saved_at timestamptz NOT NULL DEFAULT now(),
    removed_at timestamptz,
    PRIMARY KEY (user_id, file_id),
    CONSTRAINT user_sticker_favorites_version_positive CHECK (favorite_version > 0),
    CONSTRAINT user_sticker_favorites_removed_shape
        CHECK (removed_at IS NULL OR removed_at >= saved_at)
);

ALTER TABLE outbox_events DROP CONSTRAINT outbox_aggregate_type;
ALTER TABLE outbox_events
    ADD CONSTRAINT outbox_aggregate_type
        CHECK (aggregate_type IN ('room', 'message', 'user')),
    ADD CONSTRAINT outbox_user_aggregate_file_events
        CHECK (
            aggregate_type <> 'user'
            OR event_type IN ('file.reference.confirmed', 'file.reference.released')
        );

GRANT SELECT, INSERT, UPDATE, DELETE
    ON user_sticker_favorites
    TO syncwave_collaboration_runtime;
GRANT USAGE, SELECT ON SEQUENCE user_sticker_favorite_version_seq
    TO syncwave_collaboration_runtime;
```

- **复合自然键，无行 ID**：收藏关系没有独立于 `(user_id,file_id)` 的生命周期，不能成为外部引用；不新增雪花/随机 ID。`file_id` 是 Files 的 BIGINT 雪花 ID（JSON 中十进制字符串）；`user_id` 是既有 Identity 用户 ID。两者无 FK（既有 `im-no-foreign-keys` 基线），无 UUID、触发器；不创建文件元数据副本列。
- **`favorite_version` 的唯一来源**：`user_sticker_favorite_version_seq` 的 `nextval`，在本地事务**外**为新操作取版本；PostgreSQL 序列不随事务回滚，允许空号，但已取版本严格递增。序列只提供版本，不是实体 ID。新增时先拿该版本调用 Files reserve（外部），随后在本地事务用 `incoming_version > stored_version` 条件写入；删除/重加同理。不能以时间戳、`saved_at` 或雪花时间序冒充严格版本。
- **墓碑与再收藏**：取消不物理删除行，设置 `removed_at=now()` 与更高 `favorite_version`；核心键/版本/时间保留。再收藏为同一 `(user_id,file_id)` 的条件 UPDATE：清除 `removed_at`、更新 `favorite_version` 和 `saved_at`。本轮不自动清理墓碑；清理窗口/任务必须先有独立设计（否则旧请求/旧事件可能复活状态）。`removed_at` 不进入 `/sync` 活跃集合；`favorite_version` 不进入 HTTP API/同步响应。
- **读取与索引**：收藏点查/条件写入走 PK；活跃同步页按 `(user_id, file_id)` keyset 并过滤 `removed_at IS NULL`，初始 DDL 不额外建反向索引或物化索引（与已冻结的 Files 生命周期分工一致）。代表性墓碑/JOIN 规模下的 EXPLAIN/P99 是验收项；若数据证明不满足预算，必须在 Apply 前更新本设计并新增独立迁移（不得在已有迁移中补索引或放宽门槛）。
- **运行时/迁移角色**：`syncwave_collaboration_migrator` 显式创建/迁移；`syncwave_collaboration_runtime` 只对表做 DML，对 sequence 有 `USAGE, SELECT`，不能 DDL。测试覆盖空库 fresh（0001→0007）、既有 P1/G2/pin/im-files 数据升级（0006→0007）、重复 migrator 幂等、约束负向（非正版本、`removed_at < saved_at`）、FK/UUID 计数为 0、角色权限负向；迁移前数据行、消息/已读、其他表不被修改。
- **Outbox CHECK**：allowed aggregate 由 `room/message` 扩为 `room/message/user`；第二条 CHECK 使 `user` 只能承载 `file.reference.confirmed`/`file.reference.released`（仅收藏 File 引用事件）。若后续需要其它 user 聚合事件，必须另立迁移并更新设计，不在本变更放宽。Migration 必须能加载既有 Outbox 数据（没有 user 行的真实数据）；`DROP CONSTRAINT outbox_aggregate_type` 使用确切既有名称，缺失/不同 schema 直接失败，不用 `IF EXISTS` 掩盖漂移。

### D3. 收藏 HTTP API、来源资格与并发

**端点（用户 Bearer，除认证外不接受服务凭据/伪造 user 头）：**

| 方法/路径 | 语义 | 成功 |
| --- | --- | --- |
| `POST /v1/stickers/favorites` | 添加当前用户收藏；body 严格为 `{"file_id":"<十进制雪花>","source_message_id":"<十进制雪花>"}` 或省略 `source_message_id` 的 `{"file_id":"..."}`；未知字段/数字 ID/非法 JSON 400 `invalid_request` | 目标已活跃：200 `{"file_id":"...","saved_at":"<UTC RFC3339>"}`；新激活/重加：200 同形；不返回文件元数据/URL/key/版本 |
| `DELETE /v1/stickers/favorites/{file_id}` | 取消当前用户收藏；不调用 Files HTTP 删除，不影响文件对象/消息 | 204（活跃→取消或已取消/不存在均幂等）；并发更高活跃版本冲突 409 `sticker_favorite_version_conflict` |

- **无 GET 列表**：收藏集合只从 `/v1/sync` v4 的 `sticker_favorites` 完整页段读取；写接口的 `{file_id,saved_at}` 只用于即时反馈，不作为无版本列表的权威全集。客户端写成功后必须触发并等待一次完整 sync 轮次，在收藏页段 `has_more=false` 后替换集合；失败保留旧集合/进度。不存在第二同步入口。
- **添加/取消是目标态幂等操作**：先读现行 `(user_id,file_id)`。添加时若已活跃，直接返回现有 `{file_id,saved_at}`（不重新验证来源、不分配新版本、不调用 Files，也不因来源日后撤回/离群而授权新资格）；取消时若已无活跃行，直接 204（不分配版本、不写事件）。只有从非活跃→活跃或活跃→非活跃才进行版本流程。并发下的目标态已达到可返回对应成功；只有现行为更高版本且目标态**未达到**时返回 409，客户端必须以 `/sync` 重读，不自动重放旧请求。
- **来源（仅添加的非活跃→活跃路径）**：
  - 带 `source_message_id`：消息必须存在且属于请求者当前可见的房间范围——房间 active、请求者为 active 成员、`message.room_seq > membership.join_seq`、消息未撤回、`content_type='sticker'`、规范 content 中的 `file_id` 与请求一致；不要求好友门禁（当前消息可见即可，既有 direct 历史成员仍可见）；不存在/非成员/不可见/已撤回/非 `sticker`/内容不匹配统一返回 403 `sticker_favorite_source_not_visible`，不区分消息是否存在或泄露其它房间。
  - 不带 `source_message_id`：按本人上传路径处理，不读取任意消息；Collaboration 不能证明文件所有权，必须在 Files reserve 以 `use='favorite'`、`use_basis='owner'` 让 Files 校验 owner、`purpose='sticker'`、ready 与安全位图。普通 `image` 消息不能作为来源；`purpose='message'` 的文件也不能通过该路径收藏。Files 拒绝时按既有 Files reserve 映射返回稳定的 403/404/409/503（如 `file_unavailable`/`dependency_unavailable`），不泄露其它用户文件存在性，不插入收藏。
  - 来源校验在本地事务外按当前已提交事实进行；一旦非活跃→活跃写入提交，来源消息之后撤回、离群、退群或群解散都不删除该收藏。未提交/冲突的旧请求不能复活墓碑。
- **添加流程（非活跃时）**：
  1. 校验 body/ID、来源（若有）；已活跃走幂等短路。
  2. `nextval('user_sticker_favorite_version_seq')` 取新版本（在 Files 事务/本地事务之外）。
  3. 调 Files 内部 reserve（服务 token，事务外）：`ref_type='sticker_favorite'`、`ref_id=user_id`、`scope_id=NULL`、`ref_version=该版本`、`actor_user_id=user_id`、`items=[{file_id,use='favorite',use_basis='source_visible'|'owner'}]`。Files 校验 ready、安全位图、owner/purpose（owner 路径）或受信来源断言（source_visible），并保存未确认预留；Files 不可用/4xx/5xx 返回稳定映射，零本地收藏行/Outbox，不自动重试。
  4. 本地 PostgreSQL 事务：按 `(user_id,file_id)` 以 `favorite_version < incoming` 条件 INSERT/UPDATE，写入 `saved_at=now()`、`removed_at=NULL`；若更新成功，同事务写 `file.reference.confirmed` Outbox（见 D4）；提交后才返回 200。事务内无任何网络调用。
  5. 若条件写入不生效（并发），读当前行：活跃则目标已达成，返回当前 200，不写确认事件；非活跃且版本更高则 409 `sticker_favorite_version_conflict`，不写事件。旧版本未确认 Files 预留由 Files worker 对账/版本规则处理，不能被当作授权。
- **取消流程**：
  1. body 仅有路径 file_id；先读行；已非活跃/不存在返回 204。
  2. 活跃时 `nextval` 取更高版本；本地事务条件更新 `removed_at` 与 `favorite_version`（`removed_at IS NULL AND favorite_version < incoming`），同事务写 `file.reference.released` Outbox（`aggregate_type='user'`，版本为新版本），提交后 204。事务内无 Files 调用；Files 对象/原消息/其它用户收藏不删除。
  3. 条件更新不生效时读当前行：非活跃（并发已取消）返回 204，不重复写 release；仍活跃且版本更高（并发重新收藏）返回 409 `sticker_favorite_version_conflict`；旧版本迟到的释放不能删除更高版本引用（由 Files release 版本规则保证）。
- **失败/冲突语义**：`sticker_favorite_version_conflict` 必须使客户端以 `/sync` 重读权威集合，不自动重试旧动作。Files reserve 已在外部成功后本地事务失败/冲突，Files 未确认预留按 D4 对账/释放；序列空号允许。任何失败不能留下半行收藏/无确认 Outbox、不能生成消息/已读/控制事件。添加/取消均不写消息内容、消息版本或文件元数据。
- **上限/限流**：M1 不设收藏数量上限、不增加限流/配额服务器/计数表；这是已知滥用风险（见 Risks/Open Questions），不得在实现时偷偷增设业务上限/假成功。

### D4. Files 侧引用、事件、verify 与生命周期

**预留与版本**：

- 收藏新增的 Files ref：`ref_type='sticker_favorite'`、`ref_id=user_id`、`scope_id=NULL`、`ref_version=favorite_version`、`actor_user_id=user_id`、`items=[{file_id,use='favorite',use_basis='owner'|'source_visible'}]`。`use_basis=owner` 由 Files 校验该用户为上传 owner、`purpose='sticker'`、ready、安全位图；`source_visible` 由 Collaboration 验证当前可见 sticker 消息后断言，Files 只校验自身文件事实（ready/安全位图）并信任受信服务断言，不能回查 Collaboration DB/HTTP。`favorite_version` 是 Files `ref_version`，不是 MSG/房间版本。
- 发送 sticker 的 message ref（见 D5）：`ref_type='message'`、`ref_id=message_id`、`scope_id=room_id`、`ref_version=1`、`items=[{file_id,use='sticker',use_basis='favorite'|'owner'}]`。Files 必须接受受信 Collaboration 的 `use_basis='favorite'`（`use='sticker'`）断言；`favorite` 不对应文件 owner，只表示当前收藏满足发送资格；Files 校验 ready/安全位图/自身用途并按版本/幂等规则持久化，**不要求 owner，也不把 Files 引用当作当前收藏证明**。`owner` 路径保持 im-files 的 owner 断言。
- **跨服务缺口**：`im-files` 冻结设计已预留 `sticker_favorite` 类型与 grant purpose，但其发送/预留实现按既有限定只对文件消息用 owner；且其 Files worker verify 明确只支持 message/room_avatar。本变更必须把以下缺口作为明确任务和门禁（不得假设已存在）：① Files reserve 接受/验证上述 `use_basis` 组合并保持 owner/purpose/安全位图规则；② Files worker 对 `sticker_favorite` 未确认预留的 verify/对账；③ Files 事件消费和 Outbox Worker 对 `aggregate_type='user'`/收藏事件的接受；④ Files 读 grant 对 `purpose='sticker_favorite'` 的验证（若 im-files 实现未落地，则补实现/验证，不改已有规范）。若 `im-files` 模型/迁移本身缺 `sticker_favorite`，需 Files owner/lead 另立 Files 迁移授权，不能用本 change 的 Collaboration 迁移替代。
- 预留是幂等的版本保护，不授予读取资格；同版本重复幂等、更高版本覆盖为新预留、较低版本冲突，Files 失败不产生部分预留。收藏/消息的引用由 Files 保护，因此 Files reserve 成功但本地事务失败的未确认引用会在对账前阻止 GC，之后按 verify 结果确认/释放。

**Outbox 与事件**：

- 添加成功同一本地事务写 `file.reference.confirmed`；取消同一事务写 `file.reference.released`。两条事件均 `schema_version=2`，`aggregate_type='user'`，`aggregate_id=user_id`，`aggregate_version=favorite_version`；payload 按 `im-files` 冻结的 File reference event 最小字段：`confirmed` 使用 `ref_type/ref_id/scope_id?/ref_version/file_ids`，`released` 使用 `ref_type/ref_id/ref_version/file_ids`；收藏的 `ref_type='sticker_favorite'`、`ref_id=<user_id>`、`ref_version=<favorite_version>`、`file_ids=[<file_id>]`，`scope_id` 为空并按冻结 schema 省略（不得复制消息正文/文件名/MIME/宽高/对象 key/URL/字节）。带来源消息收藏的收藏引用不绑定来源 message ref；来源消息文件另有自己的 message 引用。
- Outbox Worker 必须将这两类事件发布到既有独立 Files 引用 stream/subject（与 `im-files` 的 `file.reference.confirmed`/`released` 映射复用），绝不能发布到 `events.collaboration.>`；Router 不订阅、不解析、不产生 WS 帧。Outbox Worker 当前不得把收藏事件当未知事件丢弃/当其它流事件降级；Files stream/ACL 未 provisioning 时可见失败。Worker 必须接受 `aggregate_type='user'` 并保留 schema 2；本变更不新增 Files stream/DLQ 或 NATS 资源（若 im-files 未交付现有流的 provisioning，本变更为 blocked）。
- Files 事件消费：确认只更新已存在且版本匹配的预留，不创建引用；释放只删除引用版本严格更新的行；重复/乱序/迟到安全。`file.scope.released` 只按 scope 清理 message/room_avatar，**不得删除 sticker_favorite**；取消收藏的 release 只作用于 `ref_type=sticker_favorite` 且当前文件/用户/ref_version 匹配。事件在 Files 本地 DB 提交后才 ACK；未知/畸形先持久发布 DLQ 再 ACK，DLQ 失败不 ACK。Files 不因收藏事件解析消息正文。

**取消收藏后的撤销与对象**：

- 取消后 Collaboration 新签发/发送/verify 都以活跃行为准，立即拒绝收藏 context；Files 不回调 Collaboration，旧 grant 最多 30s 失效，已开始字节流不中断。旧版本 confirm/release 不得复活/删除新版本；重加取得更高版本，Files 需要新的 reserve/confirm。取消不删原消息/文件/其他用户收藏；仍被 message ref（如发送过 sticker）引用的文件不会被 GC；没有任何引用且超过宽限的可回收文件由 Files 按既有 GC 规则处理。

**Files 读 grant**：

- `POST /v1/file-grants`（Collaboration，用户 access token）的 item 是 `{file_id, context:{kind:"sticker_favorite"}}`；最多 50 项，请求/响应形状、字段（`grants`、`file_id`、`grant`、`expires_at`）和签名/TTL 沿用 `im-files`。Collaboration 只需查当前用户的活跃 `user_sticker_favorites` 行；**不检查来源房间成员/消息/好友**；允许项签发 claim 含 `purpose='sticker_favorite'`，拒绝项省略，不调用 Files、不返回文件 metadata/存在性。
- Files 验证 grant 的格式/HMAC/issuer/audience/user/session/file/purpose/expiry 和当前 Identity 会话，检查文件 ready/未删除且为安全位图；`sticker_favorite` 的读不要求 purpose 为 message/purpose 字段一致以外的 Files 业务资格，不查询收藏关系。取消后再取的 grant 会被 Collaboration 拒绝；已签发旧 grant 至多 30s。**文件不存在/已删/无权统一不可用，过期单文件 grant 语义按 im-files；grant 不入 URL/消息/WS/renderer/日志。**

**verify/对账**：

- Collaboration `POST /internal/v1/file-references/verify` 在 `im-files` 的 message/room_avatar 基础上支持 `ref_type='sticker_favorite'`：只接受 Files worker 的受信 caller token；每批最多 50；输入最小引用身份/版本（`user_id`、`file_id`、`favorite_version`），输出最小 `active`/当前版本布尔/版本信息（不返回收藏列表或文件元数据）。active 仅当行存在、`removed_at IS NULL` 且当前 `favorite_version=ref_version`；版本不匹配为 inactive。
- Files worker 对超 horizon 的未确认收藏预留使用该 verify：active 则确认；明确 inactive 且未被更高版本取代则释放该版本；verify 失败/超时/不可用绝不释放或伪造确认；Files version 守卫防止旧版本操作新状态。该扩展是 `im-files` 明示留给本变更的接口缺口，必须出现在任务并由真实 Files/PG/NATS 测试覆盖；无该实现时未确认收藏预留不能正确对账，Apply/验收 blocked，不以手工清表/假确认替代。
- verify 只用于 Files 对账，不作为读授权/发送资格；发送和读的资格始终由当前 Collaboration 收藏事实决定。

### D5. 从收藏发送 sticker 的资格扩展

- 归 `im-files` 的文件消息发送主流程（内容校验/同键快速幂等预查/预生成 message_id/事务外 Files reserve/本地事务/Outbox/ACK）不变，只扩展 `content_type='sticker'` 的资格来源。`image`/`file` 仍只允许上传 owner。
- 新键 `sticker` 发送：
  1. 事务外快速预查同键；命中时完全跳过 Files 并返回原 ACK，不受后续取消收藏影响。
  2. 未命中时查当前 sender/file 的活跃收藏：存在则 `use_basis='favorite'`，否则 `use_basis='owner'`；预生成 message_id 并调用 Files reserve（外部），使用 D4 的 `message` ref 字段。Files 拒绝/不可用则不写消息、不分配序号/Outbox，不自动重试。
  3. 本地事务锁房间、复验同键/房间 active/成员/禁言/好友门禁等既有规则；若使用 `favorite` basis，必须在同一事务复验 `(sender,file_id)` 当前活跃收藏仍存在，再写消息/序号/`message.created` + message 的 `file.reference.confirmed` Outbox；整个事务无外部调用。若收藏已取消，本次发送失败（即使同一用户可能也是文件 owner，不在事务内回退调用 Files；用户可重新发起请求，届时按当前事实重选 basis）。
  4. 提交后按既有 ACK/WS/同步流程；不改变消息 content_type/content、请求指纹、幂等、撤回、历史/同步/WS v3 格式，不新增元数据/字段。
- 发送成功后文件至少被 message ref 保护；取消收藏不影响已发送消息，撤回消息释放 message ref 但收藏 ref 仍可保留文件。已收藏但在最近使用/旧缓存中的 file_id 若当前既非 owner 又无活跃收藏，服务端按 Files reserve/当前事实拒绝；客户端不得转成 image/file 或伪造成功。
- `im-files` 的 Collaboration 发送路径目前只生成 owner basis；本变更必须修改该路径并按 D4 明确 Files reserve `favorite` 支持。相关真实测试同时包含 owner 路径回归、favorite 路径、取消与发送并发、同键重试。

### D6. 读 grant 与主题来源无关的读取

- `POST /v1/file-grants` 的 Authorization 仍为用户 access token；内容/缩略图请求仍用 Files 的 grant 头，渲染器不直接调用。收藏 context 只含 `{"kind":"sticker_favorite"}`；文件元数据/缩略图/原图按 `im-files` 的受控通道获取，不在收藏 API/同步中复制。
- 签发的唯一依据是当前用户 `user_sticker_favorites` 活跃行；**不查询/不要求来源房间成员资格、消息可见性或好友关系**。因此用户离开来源房间、来源消息被撤回、群解散后，已活跃收藏仍可签发新 grant 并读取（直到文件本身不可用/被 Files GC 等真实事实）。取消后新 grant 请求省略该 item；旧 grant 最多 30s 有效，已开始字节流不追回。这个行为是收藏 M1 的产品要求，不是绕过消息权限：其它消息上下文仍按各自房间/消息规则拒绝。
- Files 侧对 `purpose=sticker_favorite` 只做文件安全位图/ready/未删除、签名和 Identity 会话验证；不把 `file_references` 行当收藏许可，不回调 Collaboration，不因 grant 签名有效而跳过当前会话验证。延迟/不可用错误不返回元数据或对象位置；错误层次沿用 `im-files`。

### D7. `/sync` v4、完整枚举与 WS 边界

- **共享 codec v3→v4**：`/v1/sync` 与房间 `after_change` 的 `SyncTokenCodec` 版本/前缀从 v3 升到 v4；`SyncTokenData` 增加 `sticker_favorites_after: Option<SnowflakeId>` 与 `sticker_favorites_done: bool`；同步 token 和 room token 均因共享 codec 变为 v4。旧 v3/更早 token 一律 `reset_required`，不能当空/最新或仅丢收藏页段；客户端收到 reset 后重建完整同步轮次，旧集合保留至对应新轮次完整（Web 设计边界）。这是 lead 已接受的共享 codec reset 语义。
- **`sticker_favorites` 页段**：同步响应新增强制字段 `sticker_favorites: {items:[{file_id,saved_at}], has_more}`，仅返回 `removed_at IS NULL` 的活跃收藏；`file_id` 为十进制雪花字符串，`saved_at` 为 UTC RFC3339；按 `file_id ASC` keyset、`limit+1` 取页，页大小沿用现有 `/v1/sync` limit 及其上限，不新增独立 query/分页/同步入口。不返回 `favorite_version`/`removed_at`/文件名/MIME/URL/bytes。与 control/rooms/contacts/friend_requests/blocks 在同一只读快照轮次枚举；响应形状和各段完整性校验，不存在的字段/空页不被旧客户端当作空成功。
- 客户端把该页段作为收藏集合唯一权威来源：完整轮次 `has_more=false` 后原子替换，失败/取消/非法页保留旧集合和进度；收藏变化通过完整枚举缺失消失，不另建 tombstone/changelog 或第二列表同步。v4 reset 后必须从新轮次重新开始；旧集合只能作为待替换显示，授权/发送仍以服务端当前事实为准。
- **WS 不升级、不新增帧**：WebSocket protocol 保持 `im-files` 的 v3 握手与帧；收藏新增/取消不产生 WS 帧，不消费 Files 引用事件，不通知客户端收藏变更。多端最终通过下一完整 `/sync` 轮次收敛；写成功后客户端主动驱动一次新同步轮次并等待完整收藏页段，不依赖写响应补丁 Query 全集；不自动重试未知写结果。
- Realtime BFF 继续透传 opaque token/响应，不实现收藏规则；需验证 v4 token reset、`sticker_favorites` 页段在最坏数据下不超过既有 2MiB 响应限制（超限按既有显式失败/不截断/不推进游标规则，不能截断集合冒充完整）、WS 仍 v3。`/v1/sync` 不新增版本 query/header gate（沿用 im-files 旧 HTTP 客户端残余风险的记录），发布窗口同窗口升级客户端/服务端。

### D8. Web/Electron UI 与安全边界

- **入口与展示**：composer 增加表情入口（“表情”；不新增另一套导航/窗口）。选择器包含：内置 Unicode emoji（构建期静态数据、可分类/中文搜索，**不运行时拉取 CDN/远端资源**）、“我的表情”（仅 v4 sync 完整页段后作为真实收藏集合；服务器权威）、“最近使用”（本地）与“添加表情”（本地图片上传到收藏）。不显示不存在的 pack/商店/命名目录/shortcode/iframe/GIF 搜索/reaction 入口。
- **我的表情**：集合来自 `/sync` v4 `sticker_favorites`；缩略图/元数据按所需项从 Files 经 Main 读取（读 grant context `sticker_favorite`），不把元数据复制进收藏/消息/同步。支持添加（来源 sticker 消息菜单或本地上传自己的图片）、移除（需确认 Dialog）、从收藏发送 sticker；显示项只以完整权威集合为“已收藏/可发送”依据。移除成功后等待下一完整 sync 轮次确认；失败保留旧集合并显示真实错误，409 触发 sync 重读，不自动重试旧动作。
- **来源消息操作**：仅已确认、未撤回的 `sticker` 消息提供“添加到我的表情”（普通 `image` 消息不提供）；携带当前消息 `file_id` + `source_message_id` 调收藏 API；请求中/待同步时显示进行中，不能假报“已收藏”；成功后等待 v4 页段确认并在“我的表情”出现前不显示假收藏。消息撤回/离群/退群/群解散不删除已完成收藏；收藏页读取不依赖原房间，但原消息自身读取仍按房间/消息规则。已收藏判断只来自完整收藏集合；集合未加载/陈旧时显示加载/刷新/未知，不伪造状态。
- **上传自己的图片**：Main 原生选择单文件 → Files 上传（`purpose=sticker`；沿用 im-files 的 5 MiB/安全位图/缩略图等校验）→ 返回真实 ready `FileView` → 调用收藏 API（不带 source_message_id，owner 路径）→ 等待 v4 确认。该路径**不创建/发送消息**；上传成功但收藏 API 或 sync 失败分别显示真实状态，保留的临时 file_id 不自动发送/不假收藏，不自动重试；重试按用户明确操作经 Main 重新上传（新 file_id，沿用 Files 不续传规则）。不从普通 image 消息文件直接收藏。
- **发送**：从收藏或本地最近使用选择图片表情，使用现有消息发送路径发 `content_type='sticker'`、规范 `{"file_id":"..."}`；客户端只按服务端当前返回成功/失败展示，不从最近/缓存偷偷改为 `image`/`file` 或伪造成功。取消收藏后的旧最近项若服务端拒绝，显示真实错误，可由用户移除失效最近项；不保留假缩略图。
- **本地最近使用**：按账号隔离的 IndexedDB 本地数据；Unicode 记录选中/插入值，图片表情记录 `file_id`；去重、最新在前、约 27 条上限；不写服务端、不同步、无第二列表服务、不保存文件元数据/字节/路径。退出/切换账号清内存/取消未完成任务并只显示该账号的记录，不跨账号泄漏；建议保留各账号本地历史但只按当前账号键读取，UI 需显式验证（是否清除某账号本地历史不属于本轮服务端契约）。不自动把最近使用升级为“我的表情”。
- **读取/预览与 CSP**：图像读取/预览走 `im-files` 的 Main/Preload `window.syncwave.files` 受控通道；本变更扩展 `sticker_favorite` FileContext 与收藏相关调用，renderer 仍不接触 access/refresh token、file grant、Files endpoint、bucket/key/对象 URL/本机路径；File grant 只由 Main 每次具体操作向 `/v1/file-grants` 请求，不加入 renderer 可调用 HTTP 白名单，不缓存在 renderer。CSP 只使用 `im-files` 已批准的 `blob:` 图片预览；不新增外部源/任意 URL/导航/权限或放宽 `connect-src`/脚本策略。文件不可用/权限撤销/取消收藏后旧图显示受控占位/真实错误，不无限重试；sticker 消息默认不提供普通文件的保存流程（保存语义若未来改变须另立设计）。
- **UI 合同增补**：Web owner 必须在实现前增补 `docs/engineering/desktop-ui-design-contract.md` 及聊天/表情相关 UI 合同：composer 表情入口、我的表情/添加/移除 Dialog、来源消息菜单、最近使用/账号隔离、上传/收藏/同步三阶段错误、Files Main context/IPC、CSP 边界、无障碍/响应式与测试；可沿用 im-files 已登记 shadcn 组件，新增组件须按官方 registry/合同登记，不引入新 UI/缓存/网络框架。不得把本 change 的草案当作 UI 合同已增补。
- **状态覆盖**：加载（权威集合未完整）/空（真实无收藏）/错误/权限拒绝/409 冲突/离线上传失败/文件不可用均需可访问文本或名称、重试/刷新路径与真实保留策略；不预填假收藏、假缩略图、假“已收藏”或阶段说明堆叠。键盘可达、焦点可见/归还、IME 组合、reduced-motion、约 44px 目标、对比度 ≥4.5:1、390px 与桌面窗口不横向溢出；验收覆盖真实打包 Electron（普通 ACL 临时路径、保持 sandbox，禁用 `--no-sandbox`）。
- **Main JSON 路由边界**：桌面端添加/取消收藏仍经既有 Main 持有的用户会话调用 Collaboration（renderer 不持 Bearer token）；Main 的 renderer JSON 路径白名单只新增固定 `POST /v1/stickers/favorites` 与 `DELETE /v1/stickers/favorites/{file_id}`，严格校验方法/路径/query/body/长度并返回稳定错误；不新增 GET 收藏列表，不把 `/v1/file-grants`、`/v1/files*`、`/internal/*`、MinIO 或任意 URL 加入白名单。该路由只转发用户动作，不替代服务端来源/资格/版本校验。
- **账号生命周期**：token refresh 不取消同账号正在进行的收藏/文件操作；logout/切换账号/关闭窗口取消任务、清理内存文件视图/blob URL，不把旧账号最近/我的表情/临时 file_id 给新账号；失败不伪造成功。

### D9. 查询、索引、性能与观测输入

- **受影响运行时 SQL（验收必须覆盖）**：
  - Collaboration：添加预读/幂等判断、sequence `nextval`（评估并发/锁等待）、条件 upsert/更新、取消条件更新、`/sync` 收藏页 keyset（含活跃过滤和真实墓碑分布）、来源消息可见性（消息/房间/成员相关既有查询 + 新入口组合）、`/v1/file-grants` 收藏点查、内部 verify 批量收藏查询、收藏 context 的 Outbox 插入与失败路径、无第二列表/查询。点查/PK/唯一键/索引范围目标 P99 ≤5ms，多表/同步页目标 ≤10ms；无未批准大表 Seq Scan/无界排序/OFFSET。
  - Files：`sticker_favorite` reserve（INSERT/较高版本 UPDATE/较低版本冲突）、confirm/release 的匹配更新/版本条件删除、未确认预约对账选择、worker verify 结果处理、GC 与 favorite/message ref 竞争、对象读取授权路径；沿用 `im-files` Files 查询/锁/连接预算和 EXPLAIN 证据要求，新增/改变的查询需单独补充。Files 元数据/授权 JSON P99 与**文件字节传输**分开测量，不能用传输总耗时冒充 JSON P99。
  - 确认不会因收藏新增 SQL 改变消息发送的既有事务/幂等/序号/已读、G2/pin/im-files 查询计划或路由；发送 sticker 的新收藏复验必须在现有事务内测量锁等待/连接。
- **索引论证**：初始 0007 只有 `(user_id,file_id)` PK 与 sequence，不建 file 反向索引；同步查询按 `user_id + file_id` 顺序过滤 `removed_at IS NULL`。代表性种子必须包含大量历史墓碑与热/冷用户分布，EXPLAIN 必须证明活跃页查询在实际参数下满足预算；若证明不足，必须先有设计更新和独立迁移再加索引，不能通过放宽门槛/调小种子通过。`/sync` 响应上限 2MiB 的最坏收藏/联系人组合需真实测量；超限不能截断或把部分页当完整。
- **种子/预算基线**：真实 PostgreSQL 种子至少覆盖 5 万用户、2 万房间、100 万消息、30 万成员关系、10 万 Files、至少 5 万收藏行及大量墓碑/热用户/冷用户、500 成员群；保留已有 P1/G2/pin/im-files 种子与失败分母。普通公开接口至少 20 次真实调用；核心接口 1/5/10 并发档各 ≥100 次正式调用；核心 JSON 性能 1/5/10 档各 ≥1000 有效样本并报告 P50/P95/P99、吞吐、错误/超时、CPU/内存、SQL/锁/连接/回落；数字门槛沿用项目/G2/im-files 验收计划和本 change 验收计划。故障/重启至少两轮真实 Files/MinIO/PG/NATS/Collaboration/Realtime/Electron 观察窗口。
- **观测/日志**：复用现有指标/日志结构，增加低基数收藏 add/remove 结果、版本冲突、Files reserve/verify/consumer 失败/DLQ、sync 页大小/耗时等可观测信号（不擅自规定新监控平台）；不记录 token、grant、Authorization、SQL 参数中的敏感值、文件内容、文件名/MIME、URL/对象 key、用户本地路径或堆栈；错误对外只给稳定码/请求 ID；不高的 user/file ID 不作无界指标标签。

### D10. 实现顺序、发布与回退边界

1. **前置门禁**：G2 `0003`/`0004`、sync v3 与 UI、pin `0005`、im-files `0006_room_avatar`、Files DB/服务/MinIO/stream/ACL/WS v3 与 `im-files` 验收全部按 lead 要求完成并留证；`im-no-foreign-keys` FK=0 基线保持。记录最终 revision/迁移版本/环境/权限/种子。前置未满足时 Apply/验收 `blocked`，不得复制 G2/pin/im-files 功能或用本变更实现补齐前置。
2. **Files 接口缺口核对**：在实现前核对 D4 四个缺口（reserve use_basis、verify/worker、事件消费/aggregate_user、grant purpose）是否已在 im-files 交付；未交付的在本 change 任务中补齐并取得 owner 协调；若模型缺失需 Files 迁移，则记录 blocked 并请 lead 决定，不在本迁移里改 Files 表。
3. **迁移**：先 Files/Collaboration 前置数据库与角色；显式运行 Collaboration `0007`（不随服务启动自动迁移）；验证 fresh/升级/重复/约束/权限/无 FK UUID。P1/G2/pin/im-files 数据不删除/重建。
4. **服务/事件/同步**：实现 Collaboration 收藏 API/版本/Outbox/grant/verify/sync v4 与 Files 缺口扩展、Outbox Worker 映射；同窗口升级 Realtime BFF 客户端合约（WS 保持 v3）和 Web/Main；旧 v3 sync/room token 客户端 reset 重建。不得仅部署服务端而保留不兼容 v3 客户端/不匹配的 WS。
5. **回退**：本变更只追加；迁移/墓碑/Outbox 事件不向后删除，不物理删除用户收藏/文件对象，不把过期集合当空成功。回退若必须停用收藏功能，受控停写并保留数据，按 lead 授权处理；生产回退不在本轮。Files 对象/引用保留由 Files/平台流程处理；没有用户/管理员删除收藏数据或文件的旁路。

### D11. 跨变更依赖与接口缺口（明确任务/blocked）

| 依赖/接口 | 现有冻结输入（本轮规划时） | 本变更必须完成/核对 |
| --- | --- | --- |
| G2 `g2-contacts-groups` / sync v3 | G2 设计/计划；当前工作树有 0003/0004 与 v3 sync 代码，但未按本波次门禁完成/验收 | 本变更在其与 pin/im-files 完成后 Apply；不修改 G2 既有 artifact；sync v4 取代 v3 token |
| pin `0005` | 待实现；迁移顺序 0005 在 0006 前 | 真实应用并记录；本变更 `0007` 必须在其后 |
| `im-files` `0006_room_avatar`、Files 服务、引用事件流/ACL、WS v3 | 设计已规划；工作树 Files 仍占位，未真实实现；`im-files` 明确不交付收藏链路 | Files DB/服务/MinIO/stream/ACL/Identity caller/WS v3 必须先真实就绪；不复制/修改 im-files artifacts；所有收藏真实 E2E 依赖它 |
| Files reserve `use_basis` | 模型/接口预留 `sticker_favorite`；发送 sticker 的 owner-only；收藏 `owner`/`source_visible` 路径需要扩展验证 | Files 任务：接受 `use='sticker',use_basis='favorite'` 与 `sticker_favorite` 的 owner/source_visible，校验安全位图/版本；真实测试。缺口未补齐则 blocked，不用假断言绕过 |
| Files worker/verify `sticker_favorite` | im-files 明示 verify/worker 仅 message/room_avatar，收藏 verify 留给本变更 | Collaboration 内部 verify 添加收藏分支；Files worker 对收藏未确认预约为真实 verify/对账；真实 PG/NATS/Files 测试；缺口未补齐则 blocked |
| Files 事件消费 / Outbox user aggregate | im-files 允许 `file_references` 有 sticker_favorite，但明确不扩展 `aggregate_type='user'`/不产生收藏事件 | `0007` CHECK + Outbox Worker 发布+Files consumer 确认/释放（含重复/乱序/范围释放保留收藏）；真实 stream/API 测试 |
| Files 读 grant purpose `sticker_favorite` | im-files grant 验证已允许该 purpose（未来预留） | Collaboration 新增 context 与真实签名；Files 验证本地会话/安全位图/文件/过期；不得回调；真实撤销/旧 grant 30s 测试 |
| Web/Main/UI | im-files 已定 `window.syncwave.files`、CSP blob、Files 组件；Web 设计待增补收藏 Surface | 扩展 `FileContext` 为 sticker_favorite、表情入口、上传/收藏/同步/最近、UI 合同增补与真实 Electron；不改 im-files artifacts |
| Realtime | sync v3/WS v3；无收藏业务 | v4 sync token/响应 BFF 透传；WS 保持 v3、无新帧；2MiB/回归 |

- **不得**在本变更修改 `g2-contacts-groups`、`im-conversation-pin`、`im-files` 的 proposal/design/specs/tasks/验收计划或既有迁移；接口缺口在本 change 的设计/任务/验收中明确说明，必要时请求 lead 变更授权。前序未完成时最终报告必须写 `blocked` 并指明具体缺口，不得以本变更实现假替身抵消。

### D12. 风险、权衡与未决项

- **无收藏上限/限流**：M1 不设产品数量上限，不建计数/反滥用机制；大收藏或滥用可能影响同步/存储，需后续容量/限流设计（若 lead 要求上限，需先冻结数值、错误码与事务计数）。本轮保留为明确风险，不用伪上限/静默截断。
- **墓碑长期保留**：不自动清理是版本安全/并发正确的必要条件；墓碑增长和同步扫描性能由 EXPLAIN/真实种子验收，未来清理需与 Files 引用对账一起冻结。
- **Files 缺口**：verify/worker、use_basis、user aggregate、grant 实现可能尚未在 im-files 中落地；若未完成或接口命名不同，实现前冻结并对齐，不修改已冻结 im-files 以迁就差异；缺口导致 `blocked` 而非降级。
- **同步收敛延迟**：WS 保持 v3、无收藏帧/通知；其它设备在下一完整 `/sync` 轮次才看到收藏变化，写成功后客户端需主动驱动完整轮次；大集合/2MiB 下确认延迟由真实测量和 UI 待确认状态体现，不能用无版本列表/WS 新帧补救。
- **共享 codec reset 成本**：v4 使所有旧 sync/room token reset（包括房间 after_change）；这是 lead 已接受的不兼容变更，发布窗口/客户端重建必须有证据，旧 v3 token 不能继续用于读集合。
- **研究证据限制**：外部“服务端个人收藏”先例以 Telegram Web/TDLib/Signal 为主，严格独立 IM 产品覆盖仍有研究限制；本设计遵循 lead 已裁决的 M1 方向，不把外部先例数量当作实现/验收通过证明。
- **UI 合同与组件**：Web 必须在实现前增补 UI 合同/CSP/IPC 边界；若 im-files 的 files UI/合同未完成或未批准 `blob:`，本变更 UI Apply 便 blocked。是否新增 shadcn 组件由 Web owner 按 registry 登记，不引入新 UI 框架。
- **Files 错误/旧 HTTP 客户端**：沿用 im-files 的错误分层和旧 HTTP 客户端残余风险；本变更以真实 403/404/409/503 与重试/刷新路径验证，不把未知 Files 错误当成功，不新增未批准的 HTTP 版本 gate。

## Dependencies, Owner Split and Shared-File Ownership

- **直接前置**：`bigint-snowflake-ids`、`im-no-foreign-keys`（已完成基线）；G2、pin、im-files 的真实迁移与服务/流/ACL/UI/验收（未完成则 blocked）。本变更不把 roadmap/任务勾选当成前置证明。
- **下游**：无本变更的下游强制服务；后续如果有群/通知等扩展，不得复用收藏表作为通用偏好/文件表。
- **owner 分工**：Collaboration 负责 0007、API、sync v4、grant、verify、Outbox、发送资格扩展与测试；Files 负责 D4 的缺口扩展与真实 Files 行为；Realtime 负责 v4 BFF 透传与 WS v3 回归（不改业务规则/WS 帧）；Identity 只需既有会话验证/caller；Web/Electron 负责 D8；platform/lead 负责前置资源/迁移/ACL/密钥/环境/验收编排与共享文件协调。本变更的 Files owner 任务只有在 im-files 交付后可执行，缺失时明确阻塞。
- **共享文件**：后续实现可能改动 `syncwave-web` 的 Main/Preload、`syncwave-rust/services/files`、`syncwave-rust/services/collaboration`、Outbox Worker、Realtime BFF、配置/迁移；按现有 owner 边界协调，不能并发覆盖其它变更的进行中工作。当前规划阶段**不修改任何这些文件/配置/依赖/服务**，只新增本 change 与验收计划。

## Open Questions

以下问题不改变本 M1 范围，但需在实现前/后续设计中显式处理；不阻塞本轮规划：

1. 墓碑保留多久、何时清理、与 Files 引用 release 对账的批量/保留窗口（本轮明确不自动清理）。
2. 是否需要收藏数量上限、限流/滥用控制、存储/同步容量预算；若需要，另立设计并冻结错误码/计数。
3. `use_basis` 的最终枚举/字段拼写、Files verify 请求/响应字段和 Files worker 的对账接口，以 `im-files` 实际交付和 Files owner 冻结接口为准；本设计使用 `owner`、`source_visible`、`favorite`（与设计草案一致），实现前必须与真实接口对齐。
4. 收藏 UI 的组件/文案细节、Web UI 合同增补和账号最近使用数据的清理策略（本设计冻结本地隔离/不同步/约 27 条；清除具体时机由 UI 合同明确，不删除服务端收藏）。UI 合同未增补前不得进入 Apply。

## Verification Inputs

- 逐项实现/测试/验收要求见本 change 的 [specs](specs/) 与 [tasks](tasks.md)；最终验收标准、真实依赖矩阵、种子/预算/证据格式见 [im-stickers 验收计划](../../../docs/engineering/im-stickers-acceptance-plan.md)。
- 本文件与 tasks 中的前置/缺口未完成时，结论只能是 `blocked`；当前没有实现、测试或验收通过结论。
