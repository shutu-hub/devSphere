# Files 服务设计草案（Phase 1，新 Rust 服务 / 独立库 / 真实 MinIO）

日期：2026-12-16；分支：`refactor`；角色：Files owner（设计阶段）；状态：**Phase 1 设计草案；已纳入 lead 2026-12-16 裁决（§0.4/§9.1），供最终冻结；不是实现，不是验收证据**。

本文只回答 Files 的服务边界、数据模型候选、API/状态机/错误、上传下载与授权、引用/GC、部署与测试、查询/性能、安全验收与实现依赖；未修改任何业务代码、依赖、配置、迁移、compose、OpenSpec、tasks 或他人文件，也未运行构建、测试、迁移、容器或 EXPLAIN。所有性能数字、SQL 计划和阈值都要在后续实现与真实环境中采集，本文不声称任何测试或性能已通过。

关联输入：[执行计划](../../wechat-im-parity-plan.md)、[Phase 1 指令](../phase-1-directives.md)、[04 文件/媒体调研](../research/04-files-media.md)、[05 表情/收藏调研](../research/05-stickers-emoji.md)、[07 Schema/性能调研](../research/07-schema-perf.md)、[08 环境注记](../research/08-environment-notes.md)、[技术架构](../../technical_architecture.md)、[生产架构](../../production_architecture.md)、当前 `syncwave-rust` 平台/Identity/Collaboration/Realtime 实现。

**裁决状态（2026-12-16）：** lead 已裁决读授权（grant、不回调、TTL 暂冻结 30s）、引用登记（预生成 message_id + reserve + 最小专用 file-reference Outbox 事件 + 独立 Files stream/consumer）、消息内容类型与单文件契约、群解散释放/成员不释放/收藏保留、`favorite_version`、平台前置以及两张表/GC 方案；详见 §0.4。并行 [collaboration-design.md](collaboration-design.md) 的前冲突条款已在 §9.1 记录裁决结果，其他 owner 需按裁决同步其设计/实现。

---

## 0. 结论摘要

### 0.1 核心决策（含 lead 2026-12-16 裁决）

1. **真实独立 Files 服务成立。** 新 crate `syncwave-files`、独立数据库 `syncwave_files`、独立 runtime/migrator 角色、独立迁移（`0001_files_init.sql`），真实 MinIO 私有 bucket，文件元数据与对象字节全部由 Files 拥有。消息/资料中只保存 `file_id`，不复制文件名、大小、MIME、URL、宽高。Files 不拥有房间、成员、消息可见性、好友或表情收藏授权事实，不跨库读取/连接，不建 FK。
2. **最小模型为两张表：`files` + `file_references`。** `files` 管文件元数据/状态/对象派生；`file_references` 同时承载“预检预留”和“业务引用绑定”（用 `confirmed_at` 区分），以引用版本防止乱序/重放；没有上传会话表、缩略图表、GC 任务表、Inbox 表或墓碑表。状态为 `uploading → ready → deleting`，物理删除后行不存在（“已删”由行缺失表示）；删除宽限由时间戳 + 引用检查表达。
3. **上传采用服务端代理、单请求、流式、已知 Content-Length（M1）。** 客户端把原生字节流上传到 Files；Files 先写 MinIO `staging/{id}`，嗅探/解码/生成缩略图，再复制到 `original/{id}`，最后条件更新数据库为 `ready`。不做预签名直传、不做分片/断点续传、不做内容哈希去重。失败/取消由即时清理 + GC 兜底；上传本身不承诺跨重试幂等（每次重试得到新 file ID，未绑定文件按宽限回收）。lead 已接受此上传模型；具体字节/像素/帧上限和缩略图取舍仍为候选，待 lead 最终冻结。
4. **下载/预览由 Files 代理字节，授权由业务 owner 证明。读授权已裁决为 grant，不回调 Collaboration。** 对已绑定文件，Collaboration 按当前权限事实签发**短时 HMAC-SHA256 读凭证**（绑定 user/session/file/purpose/expiry；TTL 暂冻结 **30s**），Files 本地验证不回调 Collaboration；Files 同时对每个请求调用 Identity 验证访问令牌与会话，并校验 file 状态、user/session、文件 ID、凭证有效期和 purpose。**Files 不以 Snowflake ID 不可猜作为授权**，也不把 MinIO 对象地址、bucket、对象 key 或预签名 URL 返回给客户端。读凭证放请求头，不放 URL/query，不进日志。撤回/成员移除/解散/消息撤回/取消收藏后新 grant 立即拒绝；已签 grant 最多 30s；已开始字节流不可收回。
5. **发送前预留、提交后确认，避免“校验后被 GC 删除”的竞态。** Collaboration 在写消息/更新群头像/写收藏等**本地事务之外**调用 Files 内部预留 API；Files 校验文件状态、用途、所有权/受信任业务断言，并在 Files DB 内创建带版本的 `file_references` 预留行（确认前即保护对象）。Collaboration 事务提交后通过最小化 Outbox 事件确认绑定；撤回、换头像、删除收藏、解散群等通过对应事件释放引用。**事务内没有任何 Files/Identity/NATS/Redis/MinIO 调用。** lead 已裁决采用“预生成 message_id + reserve + 本地业务事务 + 专用 file-reference Outbox 事件”的方案。
6. **引用事件使用独立的 Files 引用事件流/durable consumer（Lead 已裁决）。** Outbox envelope `schema_version` 保持 **2**；新增 event_type 与 subject 映射；`aggregate_type` 允许新增 `user`（`sticker_favorite` 的 confirm/release 使用 `aggregate_type=user`、`aggregate_id=user_id`、`aggregate_version=favorite_version`），message/room scope/avatar 事件使用现有 message/room aggregate。**Router 不得订阅文件事件 stream**（现有 Realtime Router 过滤 `events.collaboration.>`；未知 event_type 会被当 Poison 写入 Realtime DLQ，见 `nats_p1_setup.rs:74-90`、`router.rs:81-109,402-409`）。**不采用** Files 消费 `message.created`/`message.updated` 解析正文；Files 不接收消息正文。详见 §4.4/§5.6。
7. **Files 不参与 `/sync` 的新游标/目录。** 文件元数据是按需读取的 Files API 结果，不写入消息、同步页或 Outbox 副本；文件的“不可用”是读取时状态，不是消息版本。lead 已裁决消息类型为 `text/plain`、`image`、`file`、`sticker`，每条文件类消息恰好一个 file ID（规范紧凑 JSON `{"file_id":"<id>"}`）；WS protocol **v3**；sync token **v3**（联系人/群）、收藏 **v4** 由 Collaboration/Realtime 负责；Files 只提供受控的元数据/字节接口。
8. **个人表情收藏归 Collaboration，Files 提供文件/引用/授权支持。** Collaboration 拥有收藏关系、保存资格、同步和删除；Files 以 `ref_type='sticker_favorite'` 保护对象生命周期，并验证 Collaboration 签发的读 grant。收藏使用同一 file ID，不复制字节/元数据；因此用户离开来源房间、群解散或删除好友后，只要收藏关系存在且仍被授权，收藏图片仍可跨端读取；取消收藏后新请求被拒。发送收藏表情时由 Collaboration 证明当前收藏资格并通过内部调用传 `use_basis`，Files 仅验证 Files 自有事实（状态、内容类型、用途、owner）。lead 已裁决使用 Collaboration DB sequence 的 `favorite_version`（单调；`removed_at` 保留版本）作为 `sticker_favorite` ref_version。
9. **群头像使用 Files 的 `purpose='room_avatar'`。** Collaboration 后续以独立变更增加 `rooms.avatar_file_id bigint NULL`（无 FK、无元数据、随 `profile_version` 晋级），Files 以 `ref_type='room_avatar'` 提供预留/确认/释放；读授权由 Collaboration 按房间可见性签发 grant（不回调）。lead 已裁决 room avatar 后续同房作用域/事件处理，G2 目前把群头像列为 Non-Goals，需先修订；Files 不提前伪造不可用的头像 API 或 URL。
10. **GC 采用保守失败语义。** 有预留/引用的文件永不被 GC；引用释放后经过宽限再删除；先对象后 DB 行，删除幂等重试；未确认预留在超过阈值后通过 Collaboration 内部核验接口对账再决定确认或释放（lead 已接受）；事件丢失只造成“保留过多/标记暂缺”，不会让被引用文件被提前删除，也不会让非授权用户获得读权限。对账/失败恢复设计见 §4.4/§6.3。lead 已接受最小两张表、reserve 保护 + 未确认对账与 GC 失败安全设计；不建 UploadSession、缩略图表、GC 任务表、Inbox 表、收藏表。
11. **部署资源名/端口是候选。** Files HTTP 建议默认 `127.0.0.1:17005`（当前 README 本地第二 Gateway 已使用宿主 17004，见 `syncwave-rust/README.md:175`）；MinIO loopback 端口建议 `19000`（API）/`19001`（console，仅本地）。资源名/端口/实例号候选待 lead 实查空闲后冻结，不改其它项目容器/卷/端口。Files 的运行不需要 Redis；server 不依赖 NATS，worker 才需要 NATS/S3。lead 已接受平台前置分工，见 §0.2。

### 0.2 Lead 已接受的前置（由 lead/platform/其他 owner 与 Files owner 分工在后续变更实现）

| 前置 | owner | 说明 |
| --- | --- | --- |
| ID 命名空间/实例 | lead/platform | `IdNamespace::Files = 4` 已在 `crates/platform/src/id.rs:104-114` 预留但尚未有 Service 使用；须确认实例号分配（同 namespace 内每进程唯一）。测试使用 `Test` namespace，不得复用 Identity/Collaboration 实例。 |
| `Service::Files` 平台支持 | platform | 当前 `Service` 枚举没有 Files、也没有 Files 默认端口/DB/迁移 URL（`crates/platform/src/config.rs:10-59`）。需增加 Files 变体、默认端口、`syncwave_files`/runtime/migrator 对应关系与迁移环境变量。 |
| 对象存储 readiness 检查 | platform/lead | 当前 `Dependencies` 只探 PG/Redis/NATS。Files 的 `/health/ready` 必须真实覆盖 MinIO（例如新增 required 的 object storage 探针）。具体 API 形式由 platform 冻结；不可让 Files 在 MinIO 不可用时报告 200 ready。 |
| Identity 内部 caller | Identity | Files 验证用户 token 需要调用 Identity `/internal/v1/auth/sessions/verify`；当前只允许 Collaboration/Realtime caller（`services/identity/src/http.rs:124-168,596-613`）。需新增 Files caller token，并只开放该接口。 |
| Collaboration 侧预检/授权/事件 | Collaboration | 发送路径预生成 message ID、Files reserve 客户端、读 grant 签发接口（**不回调**）、最小 file-reference Outbox 事件与 subject 映射、Outbox `aggregate_type` 增加 `user`（收藏）、`favorite_version`/`removed_at` 收藏模型、引用核验接口、消息内容类型扩展、撤回时保留旧 file ID 供释放、头像模型（后续）。详见 §4.9。 |
| NATS 流/consumer/ACL | platform/lead | **独立 Files 引用事件流**、Files 用户与 ACL、Files durable consumer、Files DLQ、setup 入口；**Realtime Router 不得订阅文件事件 stream**。见 §5.6。 |
| MinIO 基础设施/凭据 | platform/lead | 在 Syncwave 自己的 compose 项目新增 MinIO 服务、独立卷、仅 loopback 的端口、bucket/服务用户 provisioning；不改其它项目资源。见 §5.4。 |
| DB 初始化/角色 | platform/lead | 在现有 PG 项目实例新增 `syncwave_files` 库、runtime/migrator 角色/密码/授权、幂等 provisioning 脚本；不改既有 Identity/Collaboration 迁移（当前 version=2、FK=0）。见 §5.3。 |
| 依赖许可/版本 | lead | `aws-sdk-s3`/`aws-config`、图像解码/编码 crate 的版本固定、许可核对与编译体积评估尚未做，本文不新增依赖。 |
| 内容类型/协议版本 | lead + Collaboration/Realtime/Web | lead 已裁决：`text/plain、image、file、sticker`、文件类消息恰好一个 file ID、WS protocol v3、sync token v3/v4（由 Collaboration/Realtime 实现）；Files 不自行改协议、不加 `/sync` 页段。 |

### 0.3 本文明确不做/不声称

- 不实现上传会话/分片/断点续传/客户端直传/预签名 URL，不做内容去重、CDN、多地域、病毒扫描、转码、PDF/Office 预览、消息编辑、转发。
- 不新增 UI 框架/第二缓存、不修改 UI；Electron 字节加载的具体 IPC/protocol 方案由 Web/Electron owner 设计，Files 只冻结接口和安全约束。
- 不拥有房间/消息/收藏/身份事实，不写 Collaboration/Identity 库，不建跨库 FK/JOIN。
- 不把任何研究、候选 SQL、预计索引计划或上限值说成已验证结论；真实 EXPLAIN、P99、MinIO 字节一致性、故障/重启证据均需后续执行。

### 0.4 Lead 裁决记录（2026-12-16；优先级最高）

以下为 lead 对本 Files 草案及跨服务契约的正式裁决；与下文其他“候选/建议/待冻结”措辞不一致时，以本节为准。原冲突条款的裁决结果见 §9.1。

1. **读授权：** 采用短时 HMAC grant 方案，**不回调** Collaboration；Collaboration 签发绑定 user/session/file/purpose/expiry 的 grant；Files 本地验证并每请求经 Identity 验证访问会话；TTL 暂冻结 **30s**。撤回/成员移除/群解散/消息撤回/取消收藏后**新 grant 立即拒绝**；已签 grant 最多 30s；已开始字节流不可收回。Files 不提供任意文件读取或上传者永久豁免（未绑定文件仅 owner 可预览，绑定后按 grant）。
2. **引用登记：** 采用**预生成 message_id + 事务外 Files reserve + 本地业务事务 + 最小专用 file-reference Outbox 事件 + 独立 Files 引用 stream/consumer** 方案；**不采用** Files 消费 `message.created`/`message.updated` 解析正文。Outbox envelope `schema_version` 保持 **2**；新增 event_type 与 subject 映射；`aggregate_type` 允许新增 `user`（`sticker_favorite` 的 confirm/release 使用 `aggregate_type=user`、`aggregate_id=user_id`、`aggregate_version=favorite_version`）；message/room scope/avatar 事件用现有 message/room aggregate；**Router 不得订阅文件事件 stream**。reserve 的 actor/use_basis 来自受信 Collaboration 内部调用；Files 校验自身 file 事实，**不用 ref 表替代业务授权**。
3. **消息内容：** 接受 `text/plain`、`image`、`file`、`sticker`；**每条文件类消息恰好一个 file_id**，content 为规范紧凑 JSON `{"file_id":"<id>"}`；image/file 的 reserve 要求 actor=上传 owner；sticker 允许 owner 或当前 Collaboration 活跃收藏（由 Collaboration 验证后传 use_basis/断言）；Files reserve 内部仍可保留最多 N 的边界，但 M1 契约固定 1，不做多文件消息。WS protocol **v3**；sync token **v3**（联系人/群）、收藏 **v4** 由 Collaboration/Realtime 负责；Files 不加 `/sync` 页段。
4. **解散/成员/收藏：** 群解散释放该房间 message 文件引用（`scope_id=room_id`，批量，不逐消息枚举）；room avatar 后续同房作用域/事件处理；收藏引用保留；成员退出/移除/删除好友**不释放**引用，授权拒绝即时生效依赖 Collaboration 新 grant 判定。接受 `scope_id` 作为 Files 生命周期所需 denormalized 引用字段（记录为何不是元数据副本）。收藏关系归 Collaboration；使用 `favorite_version`（Collaboration DB sequence，单调；`removed_at` 保留版本）作为 `sticker_favorite` ref_version；收藏也用 reserve/confirm/release 事件。接受上传自己的图片成为表情（依赖 purpose/sticker/file owner 校验）与本地最近使用。
5. **平台前置：** 接受新增独立 Files 服务/库/角色、真实 MinIO、Files Service/健康检查 MinIO、`IdNamespace::Files`、Identity Files caller、独立 Files 引用 stream/consumer/DLQ、outbox 发布 ACL、MinIO provisioning；由 lead/platform/Identity 与 Files owner 分工在后续变更实现，清单保留在 §0.2/§4.9/§5。端口/资源名候选待 lead 实查空闲后冻结。上传继续服务端代理单请求流式、无预签名/分片/去重；元数据 P99 与字节传输分开验证。
6. **其他：** 接受 Files 最小两张表、reserve 保护 + 未确认对账、GC 失败安全设计；不建 UploadSession、缩略图表、GC 任务表、Inbox 表、收藏表。文件/图片/表情具体大小、像素/帧、缩略图取舍在草案中标候选待 lead 最终冻结。U10 相关授权从 callback 改为 grant。

---

## 1. 服务边界与所有权

### 1.1 事实归属

| 层 | 归属 | 说明 |
| --- | --- | --- |
| 文件记录（`files`） | **Files** | 文件 ID、上传者、用途、状态、展示名、服务端确认的内容类型、大小、图像宽高、缩略图存在标志、绑定标记、时间戳。 |
| 对象字节/派生对象 | **Files** | 原始字节与缩略图存 MinIO；bucket、对象 key 布局、对象删除/对账全部由 Files 内部管理；客户端永不知道 bucket/key/endpoint。 |
| 引用生命周期（`file_references`） | **Files** | 仅用于对象保留/GC 和释放定位；“某引用当前是否合法/可见”不以该表为准，由业务 owner 当前事实决定。 |
| 上传/下载授权事实 | **Collaboration/Identity** | 消息可见性、群成员/角色、撤回、解散、好友门禁、收藏关系、用户会话；Files 只验证它们签发的结果与自身事实。 |
| 消息/房间/收藏/关系数据 | **Collaboration** | 不复制文件元数据；消息内容只存 file ID 等必要业务引用；收藏关系归 Collaboration（lead 默认）。 |
| 用户身份、会话、公开资料 | **Identity** | Files 只保存 ID 值，不保存用户名/display name/头像资料。 |
| 实时/同步 | **Realtime/Collaboration** | Files 不提供 `/sync` 页段，不发消息实时事件，不做 per-device 投影。 |

### 1.2 交互方式与禁止项

- 跨服务只通过受控 HTTP 内部 API、Outbox 持久事件（Files 只消费专用 file-reference 事件流，见 §4.4）、版本化契约交互。**禁止跨库读写、跨库 JOIN、共享可写表/实体、在业务事务内调用其它服务**。
- Files **不**调用 Collaboration 为单次下载做授权（读路径用业务 owner 签发的短时 grant）；但 Files worker 可在 GC 对账、非请求路径上调用 Collaboration 的内部核验接口（§4.4）。该调用不改变“下载每次由业务 owner 事实授权”的所有权；它是离线补偿。
- Files **不**复用 ID namespace/instance。Files 实体 ID 使用 BIGINT Sonyflake；JSON/WS 以十进制字符串传递。文件引用关系是纯关系表，不新增无独立生命周期用途的 ID（其操作身份由 `(file_id, ref_type, ref_id)` + `ref_version` 表达），符合执行计划“纯关系表可使用规范化复合键”。
- 无 FK：包括 Files 表之间（`file_references.file_id → files.id` 也不建 FK）。完整性依赖 Files 本地事务、行锁、唯一主键、`CHECK`、服务层负向测试和孤儿检查；跨服务引用只存 ID，绝不建数据库约束。
- 现有占位 [services/files/README.md](../../../../syncwave-rust/services/files/README.md) 明确当前不是 Cargo 包、无库/表/API；根 workspace 也不包含 Files（`syncwave-rust/Cargo.toml:2`）。本文是新增该服务的 Phase 1 设计输入，不实施。

### 1.3 非目标（与执行计划一致）

语音/视频消息与通话、消息全文搜索、离线推送/Notifications、Social/RTC/支付/小程序、公开群/二维码/审批入群、消息编辑、回复/转发/@提及/群昵称、消息硬删除/仅我删除、生产部署/归档/提交推送。头像只做后续群头像 `room_avatar` 接入设计，不做用户头像；病毒扫描明确不做，但危险类型的 inline/自动打开仍被禁止（§7）。本轮不建立按用户配额/计费/审计平台。

---

## 2. 数据模型

### 2.1 总览

Files 数据库只有两张业务表：

1. `files`：一个上传请求/file ID 一行，最终只暴露 `ready` 的展示元数据；对象字节不入库。
2. `file_references`：`file_id` 与某个业务引用身份 `(ref_type, ref_id)` 的绑定/预留；`confirmed_at IS NULL` 表示“预留中，尚待业务提交确认”，有值表示“业务已确认绑定”。确认前也保护文件，防止预检后 GC。

不设 `upload_sessions`（M1 单请求单文件、无续传）、`file_thumbnails`（固定单一缩略图变体）、`file_gc_jobs`（状态+时间戳即可）、`file_inbox`（引用确认/释放按自然键+版本幂等，JetStream durable + DLQ 已提供持久性）、`file_reference_tombstones`（版本守卫 + 只从预留创建引用，释放后删除行）、`file_favorites`（收藏事实归 Collaboration）。这些替代方案及否决理由见 §2.5。

### 2.2 候选 DDL（只是草案，不是迁移；尚未冻结）

```sql
-- Candidate only. New independent database syncwave_files; no FKs.
CREATE TABLE files (
    id             bigint      PRIMARY KEY,
    owner_id       bigint      NOT NULL,           -- uploader user id; no FK
    purpose        text        NOT NULL,           -- message | sticker | room_avatar
    state          text        NOT NULL,           -- uploading | ready | deleting
    name           text        NOT NULL,           -- sanitized display filename; never used as storage key
    content_type   text,                            -- server-sniffed/validated; NULL allowed outside ready
    size           bigint      NOT NULL DEFAULT 0,
    width          integer,
    height         integer,
    has_thumbnail  boolean     NOT NULL DEFAULT false,
    bound_at       timestamptz,                     -- first confirmed business binding; owner preview policy
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT files_purpose_valid CHECK (purpose IN ('message', 'sticker', 'room_avatar')),
    CONSTRAINT files_state_valid CHECK (state IN ('uploading', 'ready', 'deleting')),
    CONSTRAINT files_owner_positive CHECK (owner_id > 0),
    CONSTRAINT files_name_len CHECK (char_length(name) BETWEEN 1 AND 200),
    CONSTRAINT files_content_type_len CHECK (
        content_type IS NULL OR char_length(content_type) BETWEEN 1 AND 100
    ),
    CONSTRAINT files_ready_has_type CHECK (state <> 'ready' OR content_type IS NOT NULL),
    CONSTRAINT files_size_nonnegative CHECK (size >= 0),
    CONSTRAINT files_ready_positive_size CHECK (state <> 'ready' OR size > 0),
    CONSTRAINT files_dimensions_pair CHECK ((width IS NULL) = (height IS NULL)),
    CONSTRAINT files_dimensions_positive CHECK (
        width IS NULL OR (width > 0 AND height > 0)
    ),
    CONSTRAINT files_ready_image_dims CHECK (
        state <> 'ready'
        OR content_type IS NULL
        OR content_type NOT IN ('image/png', 'image/jpeg', 'image/gif', 'image/webp')
        OR (width IS NOT NULL AND height IS NOT NULL)
    )
);

-- One index serving all state+age scans (GC of uploading/ready/deleting, reconciliation age if needed).
CREATE INDEX files_gc_idx ON files (state, updated_at, id);

CREATE TABLE file_references (
    file_id       bigint      NOT NULL,
    ref_type      text        NOT NULL,             -- message | room_avatar | sticker_favorite
    ref_id        bigint      NOT NULL,             -- message_id / room_id / user_id
    scope_id      bigint,                           -- room_id for message refs (release locator only)
    ref_version   bigint      NOT NULL,             -- business-owner monotonic version of this reference
    confirmed_at  timestamptz,                      -- NULL = reservation; non-NULL = business confirmed
    created_at    timestamptz NOT NULL DEFAULT now(), -- latest reservation attempt; reset on higher-version reserve
    PRIMARY KEY (file_id, ref_type, ref_id),
    CONSTRAINT file_references_type_valid CHECK (
        ref_type IN ('message', 'room_avatar', 'sticker_favorite')
    ),
    CONSTRAINT file_references_ids_positive CHECK (file_id > 0 AND ref_id > 0),
    CONSTRAINT file_references_scope_rule CHECK (
        (ref_type = 'message' AND scope_id IS NOT NULL AND scope_id > 0)
        OR (ref_type <> 'message' AND scope_id IS NULL)
    ),
    CONSTRAINT file_references_version_positive CHECK (ref_version > 0)
);

-- Scope release (room dissolve) only. Not an authorization index.
CREATE INDEX file_references_message_scope_idx
    ON file_references (scope_id, file_id)
    WHERE ref_type = 'message';

-- Reconciliation of reservations that never received a confirm.
CREATE INDEX file_references_reserved_idx
    ON file_references (created_at, file_id)
    WHERE confirmed_at IS NULL;
```

字段/状态说明：

- `purpose` 是上传时声明的用途/限制类别：`message`（消息附件/图片；也可是收藏来源图片）、`sticker`（表情图片）、`room_avatar`（群头像）。是否允许“把消息图片收藏为表情”由 lead 冻结；表结构对两者都支持（§4.6）。
- `content_type` 只接受服务端嗅探/解码的结果，绝不写客户端 `Content-Type` 原值。`uploading`/`deleting` 阶段可为 NULL，`ready` 必须非 NULL。
- `name` 是净化后的展示名，限 200 字符，不能包含路径分隔符/控制字符/NUL；不参与对象 key、授权或唯一约束。
- `bound_at` 在第一次业务引用被确认时设置。**lead 2026-12-16 已裁决（§0.4）：** 未绑定（`bound_at IS NULL`）的文件允许上传者本人预览；一旦绑定，连上传者也需要 Collaboration 的 grant 才能读取（没有“上传者永久豁免”）；不保留“上传者永久可读”选项，`bound_at` 保留。
- `updated_at` 只在以下时点更新：上传完成、状态变化、某个引用被移除后该文件不再有任何引用时（重置宽限起点）。读取、预留、确认不更新时间。GC 通过它表达“删除宽限”，不使用最后访问时间（避免读放大和误删已引用文件）。
- 没有 `storage_key`：对象 key 由不可变 `id` + 固定变体派生（§2.7），客户端不能控制路径；bucket 由服务配置固定。若未来引入多存储后端/迁移需要存储位置，再追加字段并单独论证。
- 没有 `sha256`：不做去重；上传流需要完整性时由 S3 校验和/流式校验处理，不为存在性侧信道或引用计数引入共享对象。
- 没有宽高之外的 EXIF/帧数/动画时长列：这些只在服务端上传校验时使用，不用于业务展示；需要长期审计再论证新增。

### 2.3 状态、引用与事务不变量

**文件状态机：**

```text
uploading --finalize(validation+object ready)--> ready
uploading --失败/取消/超时清理或GC--> deleting
ready --GC（无引用 + updated_at 超过宽限）--> deleting
deleting --对象删除成功且数据库行删除--> (已删：行不存在)
```

- 不存在独立 `validating` 状态：接收、嗅探、图像解码、缩略图都发生在 `uploading` 内，期间不对外可读/可引用；增加一个不可观察的中间状态没有收益。
- 不存在独立 `deleted` 状态：Snowflake ID 不复用，对象删除成功后直接删除行；“已删”读取表现为 404。保留墓碑会长期占用元数据且没有当前审计/幂等需求（拒绝）。
- `file_references` 是引用状态机：文件可引用 = `files.state='ready'`；引用被预留 = 行存在且 `confirmed_at IS NULL`；引用已确认 = 行存在且 `confirmed_at IS NOT NULL`；引用已释放 = 行已删除。**授权不读这张表**（除 Files 对“上传者预览是否仍允许”使用 `files.bound_at`）。
- 对象删除顺序：先删除 MinIO 中的 `original`/`thumbnail`（以及上传阶段残留的 `staging`），全部成功后才删除 DB 行；MinIO 删除对不存在对象视为成功；任何对象删除失败都保持 `deleting` 并后续重试。**绝不先删 DB 行造成不可追踪孤儿对象**。
- 预留插入在业务事务之前；预留在没有确认前同样阻止 GC。确认只把已有预留行变为已确认（并设置 `files.bound_at`），**不从确认事件新建引用**；释放只能删除版本更新的引用。这样确认/释放事件即使乱序也不会把已释放引用重新建出来。
- 引用版本规则（由业务 owner 提供，Files 只比较）：
  - 同一引用身份 `(file_id, ref_type, ref_id)` 重新绑定必须给出**严格更大**的 `ref_version`；Files 以更高版本覆盖旧行并将 `confirmed_at` 置空、`created_at` 重置为当前时间（预留）。
  - 确认事件必须与当前行的 `ref_version` 相等才生效；低于/高于当前版本的确认忽略并记录异常（低于多是陈旧事件；高于意味着预留丢失/不一致，不应用）。
  - 释放事件带严格大于当前行的版本才删除；否则忽略并记录（陈旧/重复）。
  - 消息引用不会再绑定：`message_id` 唯一且消息不可编辑；版本用消息 version（创建 1、撤回 ≥2）。头像用房间 `profile_version`；收藏用 Collaboration 的 `favorite_version`（DB sequence，单调；`removed_at` 保留版本；lead 已裁决）。
- 锁顺序：同一事务涉及多个文件时**先按 file_id 升序锁 `files` 行，再读写 `file_references` 行**；任何路径不得反向。GC 对候选文件行 `FOR UPDATE SKIP LOCKED`，并在同一事务内重新检查引用；预留要锁同一 `files` 行。这样 GC 与预留/确认/释放不会出现“检查后插入引用但已被删”的竞态。
- 事务内绝不访问 MinIO/Identity/Collaboration/NATS/Redis；对象 I/O 在数据库事务提交之后或之前独立执行。

### 2.4 表/字段的 3 项目对照与替代方案否决

下列开源证据来自 [04 调研](../research/04-files-media.md)、[05 调研](../research/05-stickers-emoji.md)、[07 调研](../research/07-schema-perf.md) 所载本地只读代码（记录 commit），不是本次新增调研。项目提交：Mattermost `ce27e4da8945d784d206881b4c2b8a0807f8ec8b`、Rocket.Chat `ba1d9c409e0cdbcf538b7cc58ccf973ea3b0bbf9`、Zulip `03386f8f584a1008ac816459200108138d2b923c`、Synapse `6ac8a08d0d47d9a09cbcdbda2b1f9d78bf4b9619`（下载鉴权反例来自旧快照 `be65a8ec...`）、Stoat `a44d87cb1a37a8ddcda1469e4c5cd953fff9e566`、OpenIM `a101d85ec16cc21bec60005169725adc1ae5649a`、Tinode 扩展 `fd8801cdea3f2984008b0cdf38a253060515ce04`、Dendrite 扩展 `084181332b5c364e2442d3c98522ad8848bc4d36`。

| 表/字段 | 3 开源对照（代码定位） | 结论与替代否决 |
| --- | --- | --- |
| `files` 表（元数据与字节分离） | Mattermost `fileinfo`：`server/channels/db/migrations/postgres/000047_create_file_info.up.sql:1-33`、`server/public/model/file_info.go:58-85`；Zulip `Attachment`：`zerver/models/messages.py:715-825`；Stoat `File`/`FileHash`：`crates/core/database/src/models/files/model.rs:8-84`、`crates/core/database/src/models/file_hashes/model.rs:5-40`；Synapse `local_media_repository`：`synapse/storage/schema/main/full_schemas/72/full.sql.postgres:495-521` | **采用**独立 Files 表；拒绝把元数据复制进消息（Rocket.Chat `sendFileMessage.ts:59-68`、Stoat 消息内嵌完整 `File`），拒绝把字节放 DB（Mattermost minipreview 的 `bytea` 迁移列），拒绝 Files 内混入 `postid/channelid` 反指针（Mattermost `file_info.go:58-69` 的跨业务耦合）。 |
| `files.id` | Mattermost fileinfo id；Zulip `Attachment.path_id` 唯一标识；Synapse `media_id`；Stoat `File._id`；均稳定引用 | **采用** BIGINT Snowflake ID，展示/传输字符串。**拒绝**用内容哈希或可猜随机名当实体 ID/授权；**拒绝**UUID（项目基线）。 |
| `files.owner_id` | Mattermost `CreatorId`；Zulip `owner`；Stoat `uploader_id`；Synapse `user_id`；Rocket.Chat `userId`（`apps/meteor/server/meteor-methods/messages/sendFileMessage.ts` 等） | **采用**上传者 ID，无 FK，不存用户名/资料。**拒绝**每次从消息反查 sender（未绑定文件无 owner）；**拒绝**仅按不可猜 ID 授权。 |
| `files.purpose` | Stoat `used_for` 区分 Message/UserAvatar/ServerIcon/Emoji（`files/model.rs:61-84`）；Rocket.Chat 分 `Uploads`/`Avatars` store；Zulip 附件与头像分离（`zerver/lib/upload/__init__.py:422-508`）；Synapse 媒体/头像表 | **采用**小枚举用途 + 统一 Files。**拒绝**每种用途建一套表/存储（重复生命周期/权限）；**拒绝**不要 purpose（无法按用途限制字节/格式/所有权和选择存储/校验策略）。 |
| `files.state` | Tinode `fileuploads.status` + 先建档后完成（`server/db/postgres/adapter.go:571-584,3306-3346`）；Rocket.Chat 临时上传 `uploading/complete/expiresAt`（`apps/meteor/server/api/v1/rooms.ts:1427-1529`）；Synapse pending upload + 过期（`synapse/config/repository.py:127-149`）；Mattermost `DeleteAt` 软删（`server/public/api4/file.go:836-844`） | **采用** uploading/ready/deleting + 行删除。**拒绝**布尔软删除（无法表达对象清理重试/占用）；**拒绝**上传会话表（M1 单请求）；**拒绝**把 `validating`/`GC` 当独立业务状态。 |
| `files.name` | Mattermost `name`；Zulip `file_name`；Synapse `upload_name`；Stoat `filename` | **采用**净化后的展示名，不唯一、不参与 key。**拒绝**把客户端名当对象路径（OpenIM 要求 name 以 `userId/` 开头且读写按 name 解析，见 `internal/rpc/third/s3.go:163-186` 与 HTTP 路径风险）；**拒绝**在消息/日志中另存一份展示名。 |
| `files.content_type` | Mattermost `mimetype`；Zulip `content_type`；Stoat `content_type`；Synapse `media_type`；Rocket.Chat `type` | **采用**服务端字节嗅探/解码结果；客户端声明仅辅助展示，绝不作为响应 Content-Type。**拒绝**照搬客户端 MIME 当安全边界（Stoat/OpenIM 的客户端 MIME 路径风险见调研）；**拒绝**把对象 URL 当类型信息。 |
| `files.size` | Mattermost `size`；Zulip `size`；Stoat `size`；Synapse `media_length` | **采用**数据库记录真实字节数（上传流计数后写）。**拒绝**每次从 MinIO 读元数据/字节判断大小；**拒绝**只信 Content-Length（必须同时计数核验）。 |
| `files.width`、`height` | Zulip `ImageAttachment` 有宽高；Stoat metadata 有图像尺寸；Synapse 缩略图表存宽高（`local_media_repository_thumbnails`） | **采用**两列，仅对已验证栅格图片非 NULL。**拒绝**把完整图片元数据 JSON 存进 files（字段不可约束、易漂移）；**拒绝**为两个标量另建图像表；帧数/EXIF 不长期存储。 |
| `files.has_thumbnail` | Mattermost `haspreviewimage`/`thumbnailpath`；Zulip ImageAttachment 缩略图元数据；Synapse `local_media_repository_thumbnails`（`full.sql.postgres:507-514`） | **采用**一个布尔 + 固定派生变体。**拒绝**存缩略图路径（可由 ID 派生）；**拒绝**DB 存预览字节（Mattermost `minipreview bytea` 迁移列）；**拒绝**当前为单一固定尺寸另建变体表。 |
| `files.bound_at` | 权力策略对照（非字段照抄）：Mattermost 下载允许 creator 例外（`server/channels/api4/file.go:783-887`）；Zulip owner 永远可读；Rocket.Chat 下载按 room/JWT/成员（`apps/meteor/server/lib/media/file-upload/lib/FileUpload.ts:469-552`）、Stoat 下载只查 used/deleted（调研 04 反例） | **采用（lead 2026-12-16 已裁决）**：未绑定上传者仅可预览；绑定后须业务 grant，不保留上传者永久豁免。**替代否决**：允许上传者永久读（Mattermost/Zulip 式）会把撤回/移出后的文件对上传者继续可读，且不符合 Phase 1“业务 owner 证明”的要求；**替代**查释放墓碑（需要额外墓碑/存量）更重。 |
| `files.created_at`、`updated_at` | Mattermost CreateAt/UpdateAt/DeleteAt；Synapse created_ts/last_access_ts；Tinode created/updated；Zulip 归档/保留（`zerver/models/messages.py:129-164`） | **采用**数据库 `now()` 与服务端显式更新。**拒绝**客户端提供时间；**拒绝**把 `last_access_ts` 作为 GC 依据（Synapse 的保留模型会删除仍被引用但长期未访问文件，调研 04/05/07 明确不采用）；`updated_at` 仅用于删除宽限/状态。 |
| 不存 `storage_key` | Mattermost `path`；Zulip `path_id`；Synapse `media_id` 派生；Stoat 对象路径由 hash 生成 | **暂不存**：key 由 `id` 固定派生，bucket 由配置固定；**拒绝**客户端控制对象名（OpenIM 命名空间约束与 `AccessURL` 解析是反例）；**拒绝**把可变 URL 写到业务表/消息。若未来对象布局变更，需要新增受控字段/迁移并重新论证。 |
| 不存内容哈希/不做去重 | Stoat `FileHash` + `uploaded_at`/引用计数；OpenIM `HashAlreadyExistsError` 复用对象；Dendrite 按 hash 做媒体 ID（调研 04） | **拒绝**去重：哈希泄露/存在性侧通道、跨用户引用计数、删除时机、配额与加密复杂度；每次上传独立对象（与 Mattermost/Rocket.Chat/Zulip/Synapse 附件语义一致）。完整性用流式校验/S3 checksum，不落共享对象键。 |
| `file_references` 表 | Zulip `Attachment.messages` M2M；Tinode `filemsglinks(fileid,msgid,topic,userid)`（`server/db/postgres/adapter.go:571-584`）；Mattermost 单 `PostId`（`file_info_store.go:432-462`）；Stoat `used_for`；Rocket.Chat 消息复制 `files` 数组（拒绝） | **采用**独立多引用表（消息/头像/收藏共用生命周期）；**拒绝** `files` 内嵌单个 post/binding（无法同时支持消息+头像+收藏、多消息复用 sticker）；**拒绝**只有事件/消息内容不存引用（GC 无法可靠判断保护）；**拒绝**消息表复制元数据/URL。 |
| `file_references.file_id` | Tinode `filemsglinks.fileid`；Zulip M2M；Synapse 不建消息-媒体引用表（通过 URL 推导，弱一致性） | **采用**ID 值引用、无 FK（用户规则），由预留事务先校验 `files` 存在并锁行；**拒绝**数据库 FK/级联（执行计划硬约束）；**拒绝**反向在 Files 存消息表结构。 |
| `file_references.ref_type`、`ref_id` | Tinode `filemsglinks` 的消息/主题/用户三元组；Stoat `used_for.object_type/id`；Zulip 附件与消息 M2M；Mattermost `PostId`（单引用） | **采用**规范化 `(file_id, ref_type, ref_id)`，支持多业务 owner；**拒绝**为每种业务建独立反向列（跨服务列、稀疏、迁移耦合）；**拒绝**以文件 ID 反查 JSON 消息内容（跨库/无索引/撤回后内容消失）。 |
| `file_references.scope_id` | Mattermost `FileInfo.ChannelId`、Rocket.Chat `IUpload.rid`、Stoat `message_id/user_id/server_id` 均在其模型里存储父上下文（调研 04/05 已批评其用于权限/反规范化的副作用） | **仅作为释放定位器**：消息引用保存 `room_id`，用于房间解散时按范围释放，不参与任何授权，不用于查询消息。**替代否决**：解散时逐消息发释放事件（大房间写放大/事件负载/事务耗时）；Files 回调 Collaboration 列消息（反向耦合+大查询）；不释放（磁盘泄漏，不符合 Phase 1 任务要求）。**lead 2026-12-16 已裁决接受**：`scope_id` 是 Files 生命周期所需 denormalized 引用字段，**不是文件元数据副本**；群解散只释放 message refs（收藏 refs 保留），room avatar 后续同房作用域/事件处理。 |
| `file_references.ref_version` | OpenIM 每 owner 版本日志（`pkg/common/storage/database/mgo/version_log.go:20-40`）；Synapse 流序与 event_txn_id（`synapse/storage/databases/main/stream.py`、`delta/58/19txn_id.sql:36-58`）；Mattermost `(UpdateAt, Id)`/软删合并分页（`post_store.go:1573-1681`）；项目已有 `messages.version`/未来 `profile_version` | **采用**用于守卫确认/释放乱序与重复；**拒绝**依赖 Outbox 投递顺序（现有 Worker 按 `available_at,id` 领取且可被多/重 Worker 并发，不保证跨聚合顺序）；**拒绝**只靠时间戳/最后写入（不可判定旧事件）；**拒绝**释放墓碑（会无界增长且仍不能替代版本）。lead 已裁决收藏使用 Collaboration DB sequence 的 `favorite_version`（单调；`removed_at` 保留版本）。 |
| `file_references.confirmed_at` | Tinode 先 `FileStartUpload` 后 `FileFinishUpload`（`server/db/postgres/adapter.go:3306-3346`）；Rocket.Chat 临时上传到期 + 消息确认（`rooms.ts:1488-1529`、`temporaryUploadsCleanup.ts`）；Synapse pending upload 过期 | **采用**区分预留/确认。**拒绝**先信客户端/先当已绑定（业务事务可能回滚）；**拒绝**用租约到期直接删除预留（业务可能已提交但确认事件延迟，会提前放任 GC）；**拒绝**单独建 reservations 表（两表合并为一个状态；多一张表不增加可靠性）。 |
| `file_references.created_at` | Tinode `fileuploads.created_at`；Mattermost CreateAt；Zulip 上传/归档时间 | **采用**作为最近一次预留时间；重预留高版本时重置；对账以它判定“超期未确认”。**拒绝**用文件创建时间判断（对象可能长期未绑定后才预留）。 |
| `file_references` 复合主键、无自有 ID | Zulip M2M；Tinode `filemsglinks` 关联行；项目 `room_members` 复合主键先例；Stoat used_for 无独立 relation id | **采用**规范化复合主键；引用没有独立外部生命周期，不为其加 Snowflake ID。**拒绝**每行一个 ID（无用途、增加唯一性维护）；**拒绝**无主键（幂等/并发无底线）。 |
| 不建墓碑/软删引用行 | Mattermost `DeleteAt` 保留行；Zulip `ArchivedAttachment`；Stoat `deleted` 标记；Rocket.Chat `_hidden`/删除 | **拒绝**墓碑行：确认/释放事件中的引用身份由业务事务生成且版本单调，重绑定前旧行已删除，低版事件可安全忽略；保留墓碑需要额外清理与保留策略。**注意**：这依赖“引用只由预留创建 + 版本严格递增”，需在契约测试中验证。 |

### 2.5 被否决的其他模型（摘要）

| 方案 | 内容 | 否决理由 |
| --- | --- | --- |
| A | Files 只存文件，引用只由 Collaboration 持有，GC 时反查 Collaboration | 跨服务热路径回调；需要 Collaboration 建文件→消息反向索引；召回/头像/收藏清理耦合；违反 Files 拥有引用生命周期的边界。 |
| B | `files` 内嵌单一 `binding_type/binding_id` | 无法同时表达 message + room_avatar + sticker_favorite、同一 sticker 多条消息引用、头像替换过渡；后续必迁移。 |
| C | 用消息内容 JSON 反查引用/做 GIN | 跨库不可行；撤回清空内容；消息内容不存元数据；GIN 会为极其稀疏/错误的查询付出写放大。 |
| D | 每用途独立表和桶（emojis/avatars/attachments） | 重复生命周期/权限/清理；Zulip/Stoat 的经验是统一对象存储 + 元数据 owner；当前范围不需要多存储隔离。 |
| E | 保留 `file_uploads` 会话表以支持分片/预签名 | M1 单请求即可闭合；无 3 项目“预签名直传”证据（只有 OpenIM），分片证据够但引入额外会话/取消/完成状态。作为后续独立变更候选，不预先建表。 |
| F | Files 内建用户收藏表或“我的表情”列表 | lead 默认归 Collaboration；收藏授权/同步/列表属于业务事实；Files 只做引用生命周期和字节。若放 Files 会形成第二授权事实和同步端点。 |
| G | 用不可猜 ID/登录即可下载、或客户端直连 MinIO 预签名 | 明确拒绝（调研 04 §2.2）：Snowflake/对象 key 可预测，撤权/撤回/移除不可即时生效，bucket 暴露。 |
| H | 在 Files DB 存缩略图字节或对象全路径 | DB 膨胀/备份成本；key 可由 ID 派生，DB 只保留 `has_thumbnail`；对象元数据在 MinIO，内容类型不从 MinIO 响应回读。 |

### 2.6 MIME/格式/大小/图像限制（结构已裁决；具体数值与缩略图取舍为候选，待 lead 最终冻结）

所有限额由服务端强制，客户端声明/扩展名不被信任。字节上限同时校验 `Content-Length`（M1 必须提供，见 §3.3）与实际读取计数。

**lead 已裁决的结构：** 消息类型为 `text/plain`、`image`、`file`、`sticker`；文件类消息恰好一个 file ID；上传 `purpose` 仍为 `message`（供 image/file 消息）、`sticker`、`room_avatar`；`image/file` reserve 要 actor=上传 owner，`sticker` 允许 owner 或 Collaboration 验证的活跃收藏。下表字节/像素/帧数/缩略图值为候选，待 lead 最终冻结。

| purpose | 字节上限（建议） | 内容限制 | 图像处理 |
| --- | --- | --- | --- |
| `message`（附件/图片） | 25 MiB | 拒绝已知活动 Web 内容（SVG/HTML/XHTML/XML/JavaScript/CSS）；其他二进制/文档/压缩包可作为不透明附件，响应强制 `attachment`。若内容嗅探为位图则必须按图像规则完整解码验证。 | 仅 PNG/JPEG/GIF/WebP 内联/生成缩略图；超限或解码失败拒绝整个上传。 |
| `sticker`（个人表情图） | 5 MiB | 只允许安全位图 PNG/JPEG/GIF/WebP，完整解码验证；拒绝 SVG/HTML 与其他类型。 | 同上，生成缩略图。 |
| `room_avatar`（群头像） | 5 MiB | 只允许安全位图 PNG/JPEG/GIF/WebP；拒绝其他类型。 | 同上，生成缩略图。 |

通用图像解码上限（建议）：单边 ≤ 8192 px、总像素 ≤ 16,777,216（16 MP）；动画 GIF/WebP 帧数 ≤ 120；累计解码像素（帧数 × 每帧宽高）≤ 64 MP（防止 GIF/解压炸弹）；不放大；缩略图长边 ≤ 320 px、固定输出 PNG、剥除 EXIF/方向等元数据、使用解码后的像素重新编码；缩略图生成失败不阻止有效图片 `ready`，但 `has_thumbnail=false` 且记录指标（需 lead 确认；另一种是直接失败）。原始字节按要求保留（不重编码），因此原始图片可能保留 EXIF/GPS；如产品要求隐私剥离，需另冻结“表情/头像原图重编码”策略（Open 项）。

其他约定：空文件拒绝（`size>0`）；文件名为空时使用服务端默认 `file`；文件名最多 200 字符；JSON 请求体沿用 64 KiB 级上限（批量元数据最多 50 项），上传路由不能套用 64 KiB 默认 body 限制，而是用 purpose 字节上限流式计数；图像解码使用有界并发信号量，避免批量/并发解压炸弹耗尽 CPU/内存。

**活动内容处理结论：** 采用 Zulip 的“仅安全图片可 inline、其他强制 attachment”原则（调研 04 §8：`zerver/lib/mime_types.py:38-59`、`zerver/views/upload.py:293-377`），并配合 Rocket.Chat/Synapse 的 `nosniff`/CSP sandbox 响应头（`apps/meteor/server/lib/media/file-upload/lib/requests.ts:58`、`synapse/rest/media/download_resource.py:60-72`）。SVG/HTML 在本轮直接拒绝上传，不依赖“attachment 就安全”的假设。该拒绝范围较保守，已列入未决项供 lead 取舍；若允许普通附件中的 HTML/SVG，也必须只以 attachment + nosniff + CSP 返回且不允许 inline/自动打开。

### 2.7 对象布局、桶私有、ETag/一致性

- 桶：服务配置的单一私有 bucket（建议名 `syncwave-files`，测试用独立 `syncwave-files-test`），不启用 anonymous/public policy；Files 是唯一持有 MinIO 服务凭据的业务服务；客户端、Realtime、Collaboration 不持有 MinIO 凭据。
- 对象 key 全部由服务端生成，不含原始文件名/purpose 之外的用户输入：
  - 上传暂存：`staging/{file_id}`
  - 原始对象：`original/{file_id}`
  - 缩略图：`thumbnail/{file_id}`（v1 固定 `image/png`）
- 不向对象存储写客户端可控路径；不生成/返回预签名 URL；下载不 302 到 MinIO。对象层可设置 `Content-Type: application/octet-stream`、`Content-Disposition: attachment` 作为深度防御，但对外响应类型始终来自 Files DB，不读取对象头作为信任来源。
- 上传用 staging 先接收，验证后再 `CopyObject` 到 final；验证/取消失败不产生可见 `ready`。对象写入携带已知长度并启用校验和（SDK 能力以实现验证为准，不把 MinIO 返回 ETag 当内容授权）。桶上配置未完成 multipart 的清理策略（若实现出现 multipart；M1 要求 Content-Length 时应尽量单 PutObject）。
- Files 对外 ETag 由不可变文件 ID 派生强校验值（例如原始对象 `"f{id}"`、缩略图 `"f{id}-t1"`），与 MinIO 内部 ETag 解耦；不暴露 MinIO ETag。文件对象/字节一旦 ready 不再覆盖；元数据变更不影响字节。ETag 只用于条件请求/缓存重验证，不参与授权。
- MinIO 提供强一致读写语义是设计前提（真实 bucket 中 PUT 完成后 GET 可读）；staging→final 使用服务端 Copy；对象大小/存在性若与 DB 不一致，按内部不一致记录指标/告警，不用假数据补齐，不自动把 ready 文件标成已删（需人工/对账处理）。
- 对账只遍历本 bucket 的上述 prefix；未知对象不擅自删除（bucket 是 Files 专属，但运维脚本/其它前缀需先调查）。不对其它项目容器、卷、bucket 做任何操作。

---

## 3. API、状态机与错误

### 3.1 外部 API（用户访问；Bearer access token）

所有路由与错误格式沿用现有服务：Snowflake ID 十进制字符串；错误统一 `{"error":{"code","message","request_id"}}`（参考 `services/collaboration/src/error.rs:268-287`）。外部端点必须经 Identity `/internal/v1/auth/sessions/verify` 验证用户访问令牌，并校验会话当前有效；不得信任客户端传入的用户 ID/头。外部 JSON 请求/响应均不包含对象 key/bucket/endpoint/凭证。

| 方法与路径 | 认证/授权 | 请求 | 成功响应 | 说明 |
| --- | --- | --- | --- | --- |
| `POST /v1/files` | Identity access token；认证在读 body 前完成 | 头：`X-Syncwave-Purpose`（message、sticker 或 room_avatar）、`X-Syncwave-Filename`（percent-encoded UTF-8，可选）、`Content-Length`（必需）、`Authorization`；body = 原文件字节；忽略客户端 `Content-Type` | `201` + FileView JSON | 单请求、单文件、服务端代理流式上传；不提供上传 session/续传。 |
| `GET /v1/files/{file_id}` | Identity；未绑定文件的 owner 可直接读；已绑定 owner/非 owner 需有效读 grant | — | `200` + FileView JSON | 仅 `ready` 文件可见；不返回 owner/purpose/state/bound_at/存储信息。 |
| `POST /v1/files/metadata` | Identity；每项按 owner/grant 规则 | `{"items":[{"file_id":"...","grant":"..."?}]}`（≤50 项；owner 未绑定可省略 grant） | `200` + `{"files":[...]}` | 批量展示元数据，替代按消息逐条 N 次单查；只返回已授权且 ready 的项；缺失/无权项统一省略。 |
| `GET /v1/files/{file_id}/content` | Identity；owner 未绑定可无 grant，否则必须有效 grant（`X-Syncwave-File-Grant` 头） | 可带 `Range`、`If-None-Match`、`If-Range` | `200`/`206` 字节流；`304`（条件匹配） | 原始字节；不得重定向到对象存储；见 §3.4 响应头。 |
| `GET /v1/files/{file_id}/thumbnail` | 同 content | 可用 `If-None-Match` | `200` `image/png`；`304` | 仅 `has_thumbnail=true` 时存在；不支持 Range；同样的安全头。 |

`FileView`（只输出展示所需最小字段）：

```json
{
  "id": "650775154338570240",
  "name": "photo.png",
  "content_type": "image/png",
  "size": 123456,
  "width": 3200,
  "height": 1800,
  "has_thumbnail": true
}
```

说明：宽度/高度对非图片为 JSON `null`；不存在 `url`、`thumb_url`、`storage_key`、`owner_id`、`purpose` 字段；客户端不得从扩展名/客户端 MIME 推断可信类型，渲染以 `content_type` + Files 响应头为准。`POST /v1/files/metadata` 的 grant 放 JSON 是因为它是 JSON 元数据接口，不涉及文件字节；读 grant 仍不得在 URL/query 中传递。

### 3.2 内部 API（仅服务调用）

| 方法与路径 | 认证 | 请求 | 响应 | 调用方 |
| --- | --- | --- | --- | --- |
| `POST /internal/v1/files/references/reserve` | `Authorization: Bearer <Files 的 Collaboration 服务凭据>`（常量时间比较） | 见下方 JSON；每个 item 一个文件 | 200 成功；400/403/404/409/503 固定错误；失败不产生部分预留 | 仅 Collaboration（服务 token）；不接受用户 access token |

Reserve 请求（架构由 lead 2026-12-16 裁决；字段名/编码待实现冻结；语义必须保留）：

```json
{
  "ref_type": "message",
  "ref_id": "<预生成的 message_id>",
  "scope_id": "<room_id>",
  "ref_version": 1,
  "actor_user_id": "<发送者/收藏者 user_id>",
  "items": [
    {"file_id": "<file_id>", "use": "image", "use_basis": "owner"}
  ]
}
```

- `ref_type='message'`：`ref_id` 必须是 Collaboration 预生成的 message ID；`scope_id` 必须是该消息房间；`ref_version=1`；**M1 每条文件类消息恰好一个 item**（Files 内部边界可保留最多 N 以防滥用，但 Collaboration 契约与验证必须拒绝 !=1，不做多文件消息）。`use` ∈ `image|file|sticker`；`use_basis` 为 `owner` 或（仅 sticker）`favorite`。Files 校验：文件 `ready`；`image`/`file` 必须 actor 是上传 owner 且 `purpose='message'`；`sticker` 必须为安全位图且（`use_basis=owner` 时 actor 是 owner 且 `purpose='sticker'`，或 `use_basis=favorite` 由 Collaboration 已验证当前活跃收藏；Files 不自行查收藏事实）。
- `ref_type='room_avatar'`（后续接入）：`ref_id`=room_id，`ref_version`=本次房间 `profile_version`，`scope_id=NULL`，`use='room_avatar'`，`use_basis='owner'`。Files 校验 `purpose='room_avatar'`、安全位图、actor 即上传者；Collaboration 自己校验 actor 是群 owner/admin。
- `ref_type='sticker_favorite'`：`ref_id`=收藏者 user_id，`ref_version`=Collaboration 的 `favorite_version`（DB sequence，单调；`removed_at` 保留版本），`scope_id=NULL`，`use='favorite'`；`use_basis` 为 `owner`（Files 校验上传者）或 `source_visible`（Collaboration 已校验来源 sticker/保存资格）。Files 校验文件为安全位图。成功预留后由 confirm 事件（aggregate_type=user）确认；取消收藏时由 release 事件释放。
- Reserve 是**幂等**的：同一引用身份且同一 `ref_version` 重复调用成功返回（不重复创建/更新时间）；更高版本更新为该版本的新预留（`confirmed_at=NULL`，`created_at=now()`）；更低版本返回 409 `reference_version_conflict`；已删除/非 ready 文件 409/404；不可用用途返回 403。任何一项失败则整个请求原子失败，不留下部分预留。
- 预留不授予读权限，不修改文件内容；对已绑定文件再次 `reserve`（同一引用身份更高版本）用于收藏/头像重新绑定场景。
- Reserve 的 `actor_user_id`/`use_basis` 来自受信 Collaboration 内部调用；Reserve 不验证消息内容本身、房间权限或收藏可见性（由 Collaboration 的事实与调用方认证承担）；Files 只执行 Files 可以证明的规则，**不用 `file_references` 表替代业务授权**。该信任边界写入契约测试。

Files **不**暴露内部 confirm/release HTTP 接口；确认/释放走 Outbox 事件（§4.4）。Files worker 作为补偿对账调用 Collaboration 的内部核验 API（Collaboration 所有，见 §4.9）。

### 3.3 上传流程（服务端代理、单请求流式）

```text
client --Bearer--> Files POST /v1/files (raw bytes, Content-Length)
  Files: Identity sessions/verify (real service)
  Files: validate purpose/filename/length headers before reading body
  Files: short DB tx INSERT files(uploading) [Snowflake id]
  Files: stream request body -> MinIO staging/{id} (count bytes, checksum, limit)
  Files: sniff prefix; if image purpose or sniffed image -> bounded GET/decode,
         validate PNG/JPEG/GIF/WebP + pixel/frame limits; generate thumbnail PNG
         if validation fails -> error; immediate best-effort cleanup; GC fallback
  Files: CopyObject staging/{id} -> original/{id}; PutObject thumbnail/{id} (best effort)
  Files: short DB tx UPDATE files SET ready,... WHERE id=$1 AND state='uploading'
  Files: return 201 FileView (only after ready committed)
```

关键语义：

- **形态：** 原始 body（非 multipart）+ 请求头携带 purpose/文件名；需要 `Content-Length`。缺失返回 `411 length_required`（M1 决定，见 §9）；超过上限在读取前返回 `413`；读取中计数超过声明/上限立即中止并清理（不信任头）。不在内存中缓冲整个通用文件。
- **先建档再写对象：** 行先以 `uploading` 持久化，失败可定位/清理；任何 DB 连接在流式上传/解码/对象 I/O 期间都不应被占用（短事务）。行 ID 由 Files 的 Snowflake 生成器（Files namespace/instance）产生。
- **暂存/最终化：** staging 对象在验证完成前不可见；验证成功后服务端复制到 final。对象 key 只由 ID 派生。上传失败/取消时尽力删除 staging/未完成 final 对象并保留/标记行供 GC；**绝不留下 `ready` 行却没有可用对象，或把未验证对象对外可读**。
- **MIME/图像：** 嗅探在前缀阶段决定是否按位图处理；位图完整解码、宽高/帧数校验后再生成派生缩略图；不对 SVG/HTML 生成缩略图，直接拒绝。图片验证失败返回固定 4xx；不是 500，也不把原始错误写回客户端。
- **内容类型确定：** DB `content_type` 只在 finalize 时写入服务端类型；对无法识别/非位图的通用文件使用 `application/octet-stream` 或受控的识别结果（候选：不把不可信声明类型当响应类型）。
- **取消/失败：** 客户端断连/body 流错误 → 中止对象写入；行保持/转 `deleting`；GC 按上传宽限清理。服务进程崩溃同理。无法向已断开的客户端返回错误，日志/指标记录固定 code。
- **重试/幂等：** 上传**没有**跨请求幂等键；失败/响应丢失后重试会生成新 file ID，旧文件按未绑定宽限清理。发送消息的幂等由 Collaboration 的 `client_msg_id` 与该 file ID 决定；客户端不应拿“上传重试”当自动恢复。上传请求过程不自动重试（避免不可知字节重复）；不承诺断点续传。
- **磁盘/内存：** 通用文件流式透传；位图读取有字节上限；缩略图/解码在有界并发下运行；不把大文件读入内存。MinIO SDK 的网络调用有连接/操作超时；上传请求要求 Content-Length 以便单对象 Put，避免未知长度 multipart 的清理面。
- **After success：** 客户端得到 `file_id`；在业务引用提交前它是“未绑定”文件，只有 owner 可预览；超过未绑定宽限（建议 24h，可配置、需冻结）且无引用则 GC。预检/引用流程见 §4.2。

### 3.4 下载/预览流程

1. Files 校验 `Authorization`（Identity 当前会话）——撤销会话立即拒绝；然后解析 file ID（严格十进制 Snowflake）。
2. **授权判定：**
   - 若 `files.state='ready'`、`owner_id=当前 user_id` 且 `bound_at IS NULL`：允许 owner 未绑定预览。
   - 否则必须提供 `X-Syncwave-File-Grant` 头：按 §3.5 验证 Collaboration 签名、`iss/aud/v/exp`、`sub/sid/fid/purpose` 与当前 Identity 会话一致；再检查 Files 文件事实（存在、ready、`content_type` 与 `purpose` 的兼容规则）。**Files 不因 file_id 存在或可猜而放行。**
   - 任何不存在/未授权/已删/`deleting` 文件对业务 binding 读取统一返回 404 `file_not_found`，不在错误里暴露存在性。授权失败不触发 MinIO 读取。
3. 元数据（单查或批量）只走 DB；字节获取在通过授权后从 MinIO 流式读取，DB 连接在对象读取前释放。不把 MinIO 对象 key 记入响应。
4. 响应头（原始 bytes/缩略图）：
   - `Content-Type`：仅安全位图（image/png、image/jpeg、image/gif、image/webp）使用对应类型（且与 DB 一致）；其余一律 `application/octet-stream`；忽略客户端 `Accept`/声明。
   - `Content-Disposition`：安全位图用 `inline; filename*=UTF-8''...`（缩略图同样 inline），其他一律 `attachment; filename*=UTF-8''...` + ASCII fallback；净化文件名，不允许 CR/LF/路径。
   - `X-Content-Type-Options: nosniff`；`Content-Security-Policy: default-src 'none'; sandbox`；`Referrer-Policy: no-referrer`；`Cache-Control: private, no-store`（每次请求重新鉴权；不使用共享/浏览器缓存绕过撤销）。
   - `ETag`：Files 自有强校验（`"f{id}"` / `"f{id}-t1"`）；`Accept-Ranges: bytes`；`Content-Length`。不返回 MinIO ETag、bucket、object key、存储 URL。
   - 支持**单段** `Range`：`bytes=start-end`、`bytes=start-`、`bytes=-suffix`；206 + `Content-Range`；非法/多段/不可满足返回 416；`If-Range` 用 ETag。`If-None-Match` 命中返回 304（仍先完成授权）。`HEAD` 不是必需入口；元数据 GET 足够。
5. 流式中断/客户端取消/网络错误释放 MinIO 流；服务端不重试整个下载、不缓冲全对象；部署重启可关闭连接，客户端重新获取 grant/重试。已开始传输后的撤权无法追回已发送字节；新请求在已签 grant 的 30s 窗口内最多继续被旧 grant 放行（§3.5，lead 已冻结）。
6. 缩略图只对 `has_thumbnail=true` 的 ready 文件存在；永远是 Files 生成的重新编码 PNG，不代理原始图片。缩略图与原件一样需要授权，不提供匿名 URL。

### 3.5 读取授权：Collaboration 短时 HMAC grant + Files 内部验证（Lead 已裁决）

**签发方：** Collaboration（唯一持有房间/消息/好友/收藏权限事实的 owner）。**lead 2026-12-16 已裁决采用本方案：Files 本地验证、不回调 Collaboration**；该选择遵循 [技术架构](../../technical_architecture.md):97,165 “所属业务服务签发授权，Files 验证凭证，不回调业务服务”和 Phase 1 指令第 4 项。每请求仍由 Identity 验证访问会话。

**grant 形式（lead 已裁决机制；字段名/编码细节待实现冻结；TTL 暂冻结 30s）：**

- 传输：`X-Syncwave-File-Grant: v1.<base64url(payload)>.<base64url(HMAC-SHA256)>`；仅在请求头，绝不放 URL/query、不写日志。
- `payload` JSON（签名字节以原始 payload 部分为准，避免 JSON 规范化歧义）：
  ```json
  {
    "v": 1,
    "iss": "collaboration",
    "aud": "files",
    "sub": "<user_id>",
    "sid": "<session_id>",
    "fid": "<file_id>",
    "purpose": "message",
    "iat": 1790000000,
    "exp": 1790000030
  }
  ```
  `purpose` ∈ `message | room_avatar | sticker_favorite`，是**授权上下文/用途**（不是文件元数据副本），与文件行 `files.purpose`（message/sticker/room_avatar）不是同一个枚举；Files 同时校验 grant 与自身文件状态/类型。最终字段名/取值由 lead 实现冻结，但不得弱化 user/session/file/purpose/expiry 的绑定要求。可选 `jti` 随机值仅用于关联/审计，不作为一次性凭证状态（因为 Range/重试需要在有效期内多次使用）。`exp` 必须 ≤ 签发时 now+30s（lead 暂冻结 TTL=30s）；不允许续期，客户端过期后重新向 Collaboration 申请。`v` 与信封版本一起演进的规则待实现冻结。
- 密钥：独立 `SYNCWAVE_FILES_READ_GRANT_SECRET`（仅 Collaboration 与 Files 持有；不得复用 `SYNCWAVE_SYNC_TOKEN_SECRET` 或服务 token）。**lead 已裁决 HMAC-SHA256**，Files 使用常量时间比较；Ed25519 等非对称方案不采用。密钥轮换需要 `kid`/双密钥验证或一次性切换方案，首版先冻结为单密钥，轮换作为后续能力。
- **签发时机与范围：** Collaboration 外部端点（候选 `POST /v1/file-grants`，由 Collaboration 实现）接收认证用户和 `{items:[{file_id, context:{kind:"message", message_id}|{kind:"room_avatar", room_id}|{kind:"sticker_favorite"}}]}`（≤50 项）。Collaboration 对每项按**当前**事实校验：
  - message：消息存在、当前用户按成员/join_seq/成员 epoch/撤回/房间状态等现有规则可见，且消息内容确实引用该 file ID；
  - room_avatar：房间当前 `avatar_file_id == file_id`，用户可读取该房间资料且房间未解散；
  - sticker_favorite：当前用户对该 file ID 有活跃收藏关系（与来源消息/房间是否仍可见无关）；
  - 旧头像、被移除成员、撤回消息、解散群、取消收藏以及删除好友（按产品策略）等之后**新 grant 必须立即拒绝**；已签 grant 最多 30s；**不能以文件 ID 可猜或历史上传者为授权**。
  - 只有允许的项返回 grant；拒绝项统一省略/相同错误，避免枚举存在性；有 grant 时签名。接口所有事实查询在 Collaboration 本地完成。
- Files 验证：签名、版本、aud/iss、时限（`exp` 过期返回 `401 file_grant_expired`，有效签名但错误 user/file/session 或缺失 grant 返回统一的 `404 file_not_found`；Identity 会话无效返回 401）；当前 Identity 验证出的 user/session 必须等于 `sub/sid`；`purpose` 与 Files 自身事实一致（`message` 仅要求 ready，具体消息引用/可见性由签发方保证；`sticker_favorite` 要求安全位图；`room_avatar` 要求 `purpose='room_avatar'` 且安全位图）。Files 不查询 Collaboration、不读其 DB、不缓存授权。
- **撤销如何生效（lead 已冻结）：** 身份/会话撤销由 Identity 的当前校验即时拒绝；**消息撤回/成员移除/群解散/消息撤回/取消收藏后，Collaboration 的新 grant 立即拒绝**。已签发 grant 从签发起最多 30s 内仍可用于新请求；已经开始的字节流不可收回。Files 不做任何下载回调；若要求更短/即时撤权，必须重新裁决架构（不保留回调备用实现）。该边界写入验收：新 grant 立即拒绝、旧 grant 到期失效、已开始流不可收回分别验证。
- **不采用** Files 按文件 ID 自查 `file_references` 授权（引用表示生命周期，不代表当前可见性/成员状态），**不采用**不可猜 ID/永久 URL，**不采用**把 grant 放进 WS 消息载荷/同步页（需要时可另行设计，但不属于本 Files 设计）。
- 对于所有者本人（lead 已裁决）：已绑定文件也必须带 grant；未绑定者可凭 Identity 访问自己的上传作预览；**不保留上传者永久豁免**。`bound_at` 设置后即便 owner 也不能绕开 Collaboration 证明（消息里的自己的图片同样用 message grant）；不得把删除 `bound_at` 作为后续实现选项。Files 不提供任意文件读取接口或其他无授权路径。

### 3.6 错误、状态码与幂等

| 场景 | HTTP | code（候选） | 备注 |
| --- | --- | --- | --- |
| JSON 格式/参数/ID/字段非法 | 400 | `invalid_request` / `invalid_json` | 不返回内部细节 |
| 上传目的/文件名/类型头非法 | 400 | `invalid_request` / `invalid_filename` / `invalid_purpose` | body 未读/未写 ready |
| 缺少 Content-Length | 411 | `length_required` | M1 约束；见未决项 |
| 超过 purpose 上限 | 413 | `payload_too_large` | 头预检或流计数超限 |
| 活动内容/不支持的图像格式（sticker/avatar） | 415 | `unsupported_media_type` | SVG/HTML 等拒绝；不 inline |
| 图片损坏/解码失败/像素或帧数超限/空文件 | 400 | `image_invalid` / `image_limit_exceeded` / `file_empty` | 固定 code，不泄露解码器错误 |
| 用户 token 无效/过期/会话撤销 | 401 | `unauthorized` | Identity 故障用 503，不伪装 401 |
| grant 已过期（签名/绑定有效） | 401 | `file_grant_expired` | 客户端可重新签发；不暴露文件存在性以外的细节 |
| 文件不存在/未授权/已删/正在删除（内容/元数据） | 404 | `file_not_found` | 内容路径统一，防存在性枚举 |
| 内部 reserve 版本冲突/状态不允许 | 409 | `reference_version_conflict` / `reference_conflict` | 仅内部调用方可区分；失败无部分预留 |
| Identity/MinIO/依赖不可用 | 503 | `dependency_unavailable` | 不执行回退授权/不返回旧缓存；文本聊天不受影响 |
| 内部 DB/编码等错误 | 500 | `internal_error` | 只记录固定 code/关联 ID |
| 方法/路由不存在 | 404/405 | `not_found` / `method_not_allowed` | 与现有服务一致 |

- 所有错误响应沿用 `Syncwave` 统一错误格式；外部业务内容路径的拒绝统一 404，内部/上传命名空间对已认证调用者返回稳定 4xx/5xx。不要打印驱动错误、连接串、MinIO endpoint/凭据、Authorization/grant 值、对象 key。 
- 幂等/重试矩阵（需求语义）：内容/元数据 GET 安全可重试；Range 可重试（新 grant）；上传不幂等（重试新 ID）；reserve 幂等同 version；确认/释放事件按自然键+版本幂等；GC/对账可重试；自动重试不用于掩盖失败，生成对象不重复写入覆盖（已有 final 不接受第二次 finalize）。
- 不提供“用户删除文件”或“强制硬删已绑定文件”的 API；没有管理员删除接口；所有物理删除由 GC 在有宽限、无引用的条件下执行。

### 3.7 认证与调用方矩阵（必须可被真实测试验证）

| 调用方 | 目标 | 凭据 | 备注 |
| --- | --- | --- | --- |
| 客户端（经 Electron Main/桌面 HTTP 层） | Files `/v1/files*` | Identity access token（Bearer）+ 已绑定文件的读 grant 头 | 服务端对每个请求验证 Identity 当前会话；token 不进 renderer；grant 仅 Files 与 Collaboration 共享密钥。 |
| Collaboration | Files reserve | Files 颁给 Collaboration 的服务 token（至少 32 个非空可见 ASCII 字符，常量时间比较） | 不传用户 token；拒绝客户端 direct 调用 internal 路径。 |
| Files server | Identity sessions/verify | Identity 颁给 Files 的 caller token | Identity 必须新增 caller/allowlist；仅 sessions/verify 可调用（或其必要接口），最小权限。 |
| Files worker | Collaboration internal reference verify | Collaboration 颁给 Files worker 的 caller token | 仅 GC 对账使用；不用于下载授权。 |
| Files worker | MinIO | MinIO 服务用户凭据（仅本 bucket 必要权限） | 不使用 MinIO root；网络只经服务/worker。 |
| Files server/worker | Files DB | `syncwave_files_runtime` | 与 migrator 分离。 |
| Files migrator | Files DB | `syncwave_files_migrator` | 仅显式迁移入口使用。 |

补充：Files 不接收 Authorization 用户 access token 作为内部服务认证；所有内部端点只接受服务 token；所有 grant 必须有 `aud=files`，其他服务的 token（即使同密钥格式）不可用；服务 token 需要按照现有模式在配置加载时校验长度/字符/互斥，不打印。Authentication 失败不应触发 Files 读取 MinIO 或数据库业务表。

---

## 4. 与 Collaboration 的契约

### 4.1 事实边界总表

| 问题 | 所有者 | Files 的回答 | 不能做的事 |
| --- | --- | --- | --- |
| 用户能否看某消息/是否被撤回/是否在加入前/是否被移出/群是否解散 | Collaboration | 根据 Collaboration 签发的 grant 验证 file_id；不读消息/房间表 | 不能凭 `file_references` 证明可见性；不能凭 file_id 存在放行 |
| 用户能否读取群头像 | Collaboration | 验证 room_avatar grant + Files 自身状态/用途 | 不默认“头像公开”；不在 URL 暴露 |
| 用户能否使用收藏/是否仍是该用户表情 | Collaboration | 在发送预留时接受 Collaboration 的受信任 `use_basis=favorite` 断言；读取时只验 grant | 不维护第二份收藏事实；不凭 Files 的 favorite 引用授权 |
| 用户是否文件上传者 / 文件是否 ready / 格式与大小 | Files | 自身授予/校验 | 不能从客户端 header 推断；不能从公网 URL 推断 |
| 文件被哪些消息/头像/收藏使用 | Files（生命周期映射） | 从预留/事件维护 `file_references` | 不能把它当作当前可见性；房间/消息/收藏的权威仍是 Collaboration |
| 发送时 sender 对 file_id 的资格 | Collaboration（身份/消息/房间/收藏关系）+ Files（ready/用途/owner 事实） | 内部 reserve 校验 Files 事实并锁存预留；对 non-owner sticker/favorite 的资格接受已认证 Collaboration 断言 | 不信任客户端自报 owner；不在消息事务内做外部调用 |

### 4.2 发消息：预检预留 → 提交 → 确认（避免校验后被删）

**Lead 2026-12-16 已裁决采用此协议；Collaboration 必须按此顺序实现：**

```text
1. 客户端先上传 Files -> file_id (ready, unbound)
2. 客户端发消息（HTTP/WS 均落到 Collaboration 同一 send_message）
3. Collaboration 做事务外只读预检（幂等既有键、内容/类型/大小等；失败直接返回）
4. Collaboration 为本次**新消息**预生成 message_id（Snowflake）并选定 room_id；
5. Collaboration 调用 Files POST /internal/v1/files/references/reserve
   {ref_type:"message", ref_id:message_id, scope_id:room_id, ref_version:1,
    actor_user_id:sender, items:[{file_id, use, use_basis}]}
   - Files 校验文件并创建/更新 file_references 预留行（confirmed_at NULL）
   - 失败（403/404/409/503）：发送失败，不写消息/事件
6. Collaboration 本地事务（无任何网络调用）：
   - 锁房间、复核幂等键/权限/禁言；
   - 若已有同键消息：同指纹返回原 ACK；异指纹 409（刚才的预留无确认，后面对账释放）；
   - 校验 content JSON 只含允许的 file ID（无任何文件元数据）；
   - 写 messages/room_events/outbox（现有 message.created）并在**同一事务**
     写一条最小 file.reference 确认 Outbox 事件（ref_type/ref_id/scope_id/
     ref_version=1/file_ids；envelope schema_version=2；aggregate_type=message、
     aggregate_id=message_id、aggregate_version=1）；
   - 提交后才返回 persisted ACK
7. Outbox Worker 把该确认事件发布到 Files 引用事件流（新；见 §4.4）
8. Files 事件消费者把预留行 confirmed_at=now()、files.bound_at=now()；幂等
9. 接收者/历史读取消息（只有 file_id）-> 向 Collaboration 申请读 grant ->
   向 Files 读取元数据/缩略图/字节（每次 Files 请求验证 Identity 并验 grant）
```

关键约束/竞态：

- **消息 ID 必须在调用 Files 前生成。** 否则预留给不出“预留对应哪个业务引用”的不可变身份，确认时缺乏映射（只能用临时 token + 额外映射表，更重）。这要求 Collaboration 修改现发送路径：当前 `send_message` 在锁房间后才 `generator.next()`（`services/collaboration/src/service.rs:1249-1369`，ID 在 `:1295`）；新流程需先预检/预生成，再锁房间复核。预生成但未使用的 ID 直接作废，不影响唯一性；同 `client_msg_id` 重试先查既有消息，命中则不再调用 Files。
- **预留即保护。** 只要预留在，GC 不会删文件，即使确认尚未到；确认延迟不会导致“消息已提交但文件被清”。若业务事务回滚/预检后失败，预留未被确认，后续由 Files 对账（§4.4）释放；失败路径不会静默丢对象。
- **确认只更新已存在的预留**（不创建引用）。如果确认到达时预留已被释放（例如异常/陈旧），Files 记录失败指标/日志，不重建；这保持“引用只能由预留建立”的简单不变量。若确认时文件已被删，说明预留保护失效（异常），Files 不能伪造字节，需要人工/对账处理，属于必须报警的故障。
- **同键重试：** Collaboration 必须按现有幂等语义先返回原 ACK（相同 `client_msg_id` + 相同指纹）；重试/并发请求若在发现既有消息前已经预生成了新 message_id 并调用过 Files，那个未确认预留会被对账清理。`messages.request_hash` 仍只覆盖 `content_type + content`，Files 元数据变化（文件名等）不影响重试身份；任何客户端都不能通过重试把原消息改成另一个 file ID（会因异指纹 409）。
- **事务内没有 Files/Identity 调用**；reserve 在步骤 5，确认事件与业务写入同事务；Files 的确认消费异步，但给文件加了保护，所以异步期间持久化/可读性成立（读取由 Collaboration grant + Files 当前已 ready 文件支持；`bound_at` 只影响上传者预览策略，不影响接收者读取）。
- **消息内容与单文件契约（lead 已裁决）：** `content_type` 为 `text/plain|image|file|sticker`；文件类消息 content 只能是规范紧凑 JSON `{"file_id":"<id>"}`，**恰好一个 file ID**，不含任何文件元数据；请求指纹仍覆盖 `content_type + content`。M1 不做多文件消息；Files reserve 内部可保留最多 N 的防滥用边界，但 Collaboration 验证必须固定为 1。`image`/`file` reserve 需 actor=上传 owner 且文件 `purpose='message'`；`sticker` 允许上传 owner（`purpose='sticker'`）或 Collaboration 验证后的活跃收藏（`use_basis=favorite`）；具体规则见 §3.2/§4.8。
- **授权事实：** reserve 的 actor/use_basis 来自受信 Collaboration 内部调用；Files 校验自身文件事实（ready/purpose/owner/内容类型），**不用 `file_references` 表替代业务授权**。确认只更新已存在的预留并设置 `bound_at`，不创建引用；版本守卫见 §4.4。
- 文件类型消息的预检失败（Files 503/4xx）→ 不写消息；文本消息路径完全不受影响。消息提交后 Files 持续不可用只会导致读取/元数据失败（UI 显示真实不可用），不改变消息事实/room_seq。
- 文件“不可用”不写回消息/同步版本；没有消息编辑/删除来回收 file ID。

### 4.3 读取授权与 grant 签发接口

- **lead 已裁决采用 grant（不回调）**；Collaboration 必须提供外部读凭证签发入口（路径命名由 lead 冻结，候选 `POST /v1/file-grants`），其认证沿用现有 Identity access token 校验；**权限检查使用当前数据库事实**，不读 Files DB，不把权限判断委托给 Files。不得再设计/实现 Files 下载回调 `POST /internal/v1/files/authorize`；U10 相关授权从 callback 改为 grant。
- 请求/响应的最小语义：
  ```json
  // request
  {"items":[
    {"file_id":"<id>","context":{"kind":"message","message_id":"<id>"}},
    {"file_id":"<id>","context":{"kind":"room_avatar","room_id":"<id>"}},
    {"file_id":"<id>","context":{"kind":"sticker_favorite"}}
  ]}
  // response (only permitted items)
  {"grants":[{"file_id":"<id>","grant":"v1...","expires_at":"..."}]}
  ```
  - 最多 50 项；每项独立按业务权限判定。拒绝项不返回 grant（客户端显示不可用）；不泄露“存在但无权”。grant 必须绑定 user/session/file/purpose/expiry；`expiry` 最长 30s（lead 暂冻结 TTL）。
  - 对 message 的校验必须包含现有全部可见性规则（当前 active 成员、`room_seq > join_seq`、成员 epoch/撤回/群状态、好友门禁若有等），不能只看“现在是成员”；对被移除后重入的历史地板、撤回、解散必须拒绝。对于 favorite，只依据收藏关系的当前有效性（与来源房间成员无关），因此离开房间/解散仍可读。
  - 签发方需要验证 `file_id` 确实属于该上下文（消息 content 包含该 ID、房间当前 avatar_file_id 等于该 ID、收藏关系存在）。不能仅凭客户端给出的 context。 
  - 撤回/成员移除/群解散/消息撤回/取消收藏后，Collaboration 对**新 grant** 立即拒绝；已签发 grant 最多 30s；已开始字节流不可收回。Files 只验证 grant 签名/绑定/过期与自身文件状态，不在读路径回调 Collaboration，也不缓存授权。
- `sticker_favorite` 的保存（收藏）资格由 Collaboration 在写收藏关系时校验（§4.6）；发送时再由 Collaboration 校验活跃收藏后通过 Files reserve 的 `use_basis=favorite` 断言。 
- Files 不提供公开的“按 file_id 列消息/列收藏”接口；不提供用户文件列表接口（文件列表/收藏列表归 Collaboration）。
- **旧客户端/协议（lead 已裁决）：** 消息类型为 `text/plain|image|file|sticker` 且文件类消息恰好一个 file ID；WS protocol v3；sync token v3（联系人/群）、v4（收藏）由 Collaboration/Realtime 实现；Files API 本身版本化（路径 `/v1`）且**不加 `/sync` 页段**。读 grant 头对客户端是新增；Renderer 不拿 token，由 Main 代理。

### 4.4 引用变更事件、Files 消费者与失败恢复

**事件来源：** Collaboration 的 `outbox_events` 在业务事务内写入，现有 Outbox Worker 发布到 JetStream。新增最小化 Files 引用事件（不复用/不把整条消息内容发给 Files）：

| 事件类型（候选名） | 触发 | envelope aggregate（lead 已裁决） | data 最小字段 | 说明 |
| --- | --- | --- | --- | --- |
| `file.reference.confirmed` | 消息/群头像/收藏的绑定事务提交 | message：`aggregate_type=message, aggregate_id=message_id, aggregate_version=1`；avatar：`aggregate_type=room, aggregate_id=room_id, aggregate_version=profile_version`；favorite：`aggregate_type=user, aggregate_id=user_id, aggregate_version=favorite_version` | `ref_type`, `ref_id`, `scope_id?`, `ref_version`, `file_ids[]` | 只确认已有预留，不创建引用；file_ids 用于定位行；`ref_version` 与对应 aggregate_version 的业务版本一致。 |
| `file.reference.released` | 消息撤回、头像替换、收藏取消 | message：`aggregate_type=message, aggregate_id=message_id, aggregate_version=新 message.version`；avatar：`aggregate_type=room, aggregate_id=room_id, aggregate_version=新 profile_version`；favorite：`aggregate_type=user, aggregate_id=user_id, aggregate_version=favorite_version`（removed 版本） | `ref_type`, `ref_id`, `ref_version`, `file_ids[]`（释放版本 > 当前绑定版本） | 撤回时 Collaboration 必须在清空消息 content 的同一事务里从旧 content 捕获 file_ids 写入事件；头像替换释放旧 file；收藏删除释放该 user/file。 |
| `file.scope.released` | 群解散（消息范围） | `aggregate_type=room, aggregate_id=room_id`，`aggregate_version` 为 Collaboration 的房间版本（Files 不依赖此值做授权） | `scope_type:"message"`, `scope_id`（room_id） | 删除该房间所有 message refs；不含收藏 refs；room avatar 后续同房作用域/事件处理，不逐成员/消息枚举。 |

- **Lead 已裁决 envelope 契约：** 使用现有 Outbox envelope（`event_id/event_type/schema_version/aggregate_id/aggregate_version/occurred_at/trace_id/data`），**`schema_version` 保持 2**，不提升版本；只新增 event_type 与 subject 映射。现有 Outbox Worker 只映射四个 event_type（`services/collaboration/src/outbox.rs:201-213,374-383`），新增映射属于 Collaboration 变更；`outbox_events.aggregate_type` 的现有 CHECK 只允许 `room/message`，需由 Collaboration 新迁移允许 `user`（`sticker_favorite` confirm/release），其余 message/room scope/avatar 沿用现有 aggregate。事件 payload 绝不包含消息正文/文件元数据/对象 key。消息/群头像/收藏的业务数据仍在 Collaboration 的消息/房间/收藏事实中；Files 不复制。 
- **Lead 已裁决 stream 方案（不再作为候选）：**
  - 现状约束：`SYNCWAVE_COLLABORATION_EVENTS` 捕获 `events.collaboration.>`；`realtime-router` durable consumer filter 也是 `events.collaboration.>`（`nats_p1_setup.rs:42-46,74-90`）。Router 的 `parse_envelope` 对未知 event_type 返回 Poison，随后写 `events.realtime.dlq` 并 ACK（`router.rs:81-109,402-409`）。**若把 Files 引用事件发布到现有 collaboration 事件流，Router 会把它们当毒消息消费并写入错误 DLQ。**
  - **采用：** 为 Files 引用事件建立**独立 stream**（候选 `SYNCWAVE_FILES_REF_EVENTS`，subject `events.files.file_reference.>`，或等价命名），由 Collaboration Outbox Worker 发布；**Realtime Router 不得订阅该 stream**。Files 设置自己的 durable pull consumer（候选 `files-reference-reconciler`，filter 该前缀，`DeliverPolicy::All`，显式 ACK，`ack_wait` 30s，`max_deliver` 10）与 Files DLQ（候选 `events.files.dlq`）。平台需在 setup/provisioning 中创建 stream/consumer/DLQ，而不是由业务服务隐式创建；Files 服务不创建 stream。 
  - **不采用：** Files 消费既有 `message.created`/`message.updated` 解析正文；把 Files 引用事件放进 collaboration stream 后再收窄 Router filter 或依赖 Router 忽略未知类型。这两条作为已否决备选，不得在实现中保留第二套。 
  - NATS ACL：现有 `outbox` 用户只允许 publish `events.collaboration.>`（`deploy/compose/nats.conf:13`）；独立 stream 需要给 outbox 增加目标 subject 发布权和 stream info 权限；Files 用户需要自己的 consumer/ACK API 权限、订阅/发布 DLQ 权限与 `_INBOX.>`；setup 用户创建资源。具体 ACL 由 platform 冻结并做真实权限负向测试。 
- **Files 消费者处理：**
  - 拉取事件 → 校验 envelope 字段/版本/event_type/长度；未知版本/格式/事件类型属于 poison：先把原始事件发布到 Files DLQ（持久发布确认成功）再 ACK；DLQ 发布失败则 NAK，不丢。 
  - `confirmed`：一个短 Files DB 事务：按 file_id 升序锁 `files`；对每个引用行执行 `UPDATE ... SET confirmed_at=now() WHERE 主键匹配 AND ref_version=$event_version AND confirmed_at IS NULL`；若更新成功，`UPDATE files SET bound_at=COALESCE(bound_at,now()) WHERE id=$file AND bound_at IS NULL`。若行不存在/版本不匹配/文件不在 ready，不改数据，记录 fixed-code 指标/日志（这是异常，不伪造）。commit 后才 ACK。 
  - `released`：短事务锁 file 行（排序）；`DELETE FROM file_references WHERE 主键=$1 AND ref_version < $event_version`；若删除了行且该 file 已无引用、且没有更晚版本，则 `UPDATE files SET updated_at=now() WHERE id=$1` 以启动宽限。版本不匹配就不删（陈旧事件）；commit 后 ACK。 
  - `scope.released`：只删除 `ref_type='message' AND scope_id=$room` 的引用。大房间按 `(scope_id,file_id)` 索引分批（每批有限 file 数量；按 file_id 排序加锁），每批提交后继续，使用 JetStream progress ACK（或保证在 ack_wait 内完成批次重投），全部完成才 ACK。失败可重试，重复事件/重投安全。**不删除 `sticker_favorite` 引用**；room avatar 后续同房作用域/事件处理（不逐成员/消息枚举）。 
  - 空页/重复/乱序/重放：自然键 + 版本规则保证幂等；确认不创建、释放删除不存在即成功。**不建 Inbox 表**：入站效果全部是幂等且带版本的自然键操作；JetStream durable 提供持久消费位置，DLQ 提供持久失败记录；若未来出现非幂等副作用再按规则建 Inbox。需要把“重复/乱序/非法版本/缺失预留”的负向测试写入验收。 
  - JetStream stream 用 Limits 保留（需冻结 retention 与容量）；**若 Files consumer 停机超过保留期或事件发布丢**，丢失确认只让预留一直保护（安全），丢失释放只会造成容量泄漏（不影响授权），见 §6.3 的对账。架构不允许把多消费者业务流配成 WorkQueue，所以不以此规避保留期；对账是安全网。
- **对账/补偿（lead 已接受未确认预留对账；最低可靠方案）：**
  - Collaboration 暴露仅 Files worker 可调的内部核验接口（候选 `POST /internal/v1/file-references/verify`，具体形状/调用方 token 由 Collaboration 设计冻结）：输入最多 50 条 `{file_id, ref_type, ref_id, scope_id?, ref_version}`，按当前业务事实返回每个引用是否仍活跃（消息存在且未撤回且 content 仍引用该 file；房间当前头像匹配；收藏关系活跃）。此接口不返回正文/展示元数据，仅布尔/当前版本；Collaboration 必须用自己的 DB/当前规则计算。 
  - Files worker 定期（可配置、建议先 1h 量级）选出 `confirmed_at IS NULL AND created_at < now()-reconcile_horizon` 的预留（按 reserved 部分索引，LIMIT 批量）；**先网络调用核验，后开短事务** apply：
    - 活跃但预留未确认 → 设为 confirmed（这修复确认事件丢失；`bound_at` 同步设置）；
    - 不活跃且行仍为同版本预留 → 删除（释放失败发送的预留），若文件因此无引用则更新 `updated_at`；
    - 期间版本变化/已确认 → 不覆盖，留在下一轮；
    - 核验失败（Collaboration 不可用/超时）→ 释放必须 fail-safe 不删，等待下一轮；不因一次故障清文件。 
  - `reconcile_horizon` 必须大于“预留到业务提交”的最大时延（建议 ≥1h，冻结）；否则可能在业务事务仍将提交时收到“尚不存在”的错误核验并释放。正常情况下成功预留很快被确认；失败发送的预留最迟在 horizon 后被清理。 
  - **边界声明：** 该对账只解决未确认预留；已确认引用的释放事件丢失造成的是存储保留（不造成越权/不影响读取授权），Phase 1 可依赖持久 Outbox/durable consumer + DLQ 与监控；若要求释放也最终对账，需在冻结前扩展为周期扫所有 refs（需要 Collaboration 提供范围枚举/核验，成本更高）。不得把这一缺口说成已解决（列入未决项）。
- **事件发布端要求（lead 已裁决）：** outbox 事件与业务写入同事务；`schema_version` 保持 2；Outbox Worker 增加 event_type/subject 映射；`outbox_events.aggregate_type` 新迁移允许 `user`（收藏）；NATS ACL 允许 outbox 发布新 stream subject；**Realtime Router 不订阅文件 stream**，不得因新增事件误判。事件 payload 极简（仅 ID/版本/类型），不要带 `content` 或 `filename`。 
- **失败恢复总结：** Files/Collab 任一方崩溃，预留仍保护文件；未确认预留由核验/清理兜底；确认/释放重放幂等；对象删除失败重试；GC 不跨越网络调用；任何外部调用失败都不放开授权。

### 4.5 撤回、成员移除、群解散、删除好友、收藏删除

> Lead 2026-12-16 已裁决以下生命周期与授权语义；新 grant 的拒绝由 Collaboration 按当前事实判定，旧 grant 最多 30s，Files 不回调授权。

| 事件 | 授权事实（Collaboration） | Files 生命周期动作 | 说明 |
| --- | --- | --- | --- |
| **消息撤回** | 撤回后消息不再对任何人可读（保留行/版本/room_seq）；原消息内容清空、版本递增（现有 S5 语义；见 `service.rs:1614-1620`）；**新 message grant 立即拒绝** | 在同一 Collaboration 事务内从撤回前 content 捕获 file_ids，写 `released` 事件（version=新 message.version）释放该 message 的 refs；被其他消息/收藏引用的文件继续保留（收藏 ref 不释放）；宽限后无引用才删除 | 发送时若文件只有该消息一个引用，撤回后释放；不删消息/文件行；不改变 room_seq/room_events/Outbox 现有语义（另加 file-ref Outbox 行属于新切片设计）。事件/文件不可用不写回消息版本。新 grant 拒绝；旧 grant 最多 30s；已开始流不可收回。 |
| **成员被移除/退出** | 该成员之后不能读该房间历史/新消息；当前成员仍可读（受 join_seq/epoch 约束）；**新 grant 立即拒绝** | **不释放引用**（消息、文件、其他成员仍需要）；不删其收藏；不需要 Files 事件 | “移出后立即拒绝”由 Collaboration 不签发新 grant 实现；旧 grant ≤30s；Files 不凭引用表授权。重入时旧列表/旧 grant 不能越过新权限；当前房间头像等由当前关系签发。 |
| **群解散** | 房间进入终结状态；所有成员不再可读消息/资料；新 grant 立即拒绝；收藏独立 | Files 收到 `scope.released` 释放该房间 message refs（按批）；room_avatar refs 后续同房作用域/事件处理；**收藏 refs 保留**。GC 宽限后清理无其他引用的文件 | lead 已裁决：解散事务**不逐消息枚举/写事件**；`scope_id` 定位；Files 清理异步，授权即时性不依赖 Files 清理速度。 |
| **删除好友** | 按产品好友门禁拒绝新消息/新 grant；旧单聊历史是否可读由 Collaboration 规则决定；收藏独立 | **不释放 Files 引用**；文件生命周期跟随消息/收藏是否仍存在 | 删除好友不是删除消息；授权拒绝即时依赖 Collaboration 新 grant 判定；Files 不复制好友事实。 |
| **取消收藏** | 收藏关系删除（Collaboration，`removed_at` 保留版本）；不再签发 favorite grant | 释放 `sticker_favorite` ref（ref_id=user_id，ref_version=favorite_version）及对应事件；若该文件仍被消息/其他收藏引用则保留；无引用后宽限清理 | “删除一个收藏条目”与“删除文件”严格分离；历史消息仍可引用同一文件；新 grant 立即拒绝，旧 grant ≤30s。 |
| **群头像替换** | rooms 当前 avatar_file_id 更新；旧头像不再有读 grant；新 grant 立即拒绝旧头像 | 确认新 `room_avatar` ref（预留后）；释放旧 file 的 `room_avatar` ref（用新 profile_version 作为释放版本）；旧文件宽限清理 | 后续接入；新头像预留由 Collaboration 在事务外调用 Files；旧/新文件都不复制元数据；头像换回旧文件属于重新预留（更高版本）。 |
| **群头像读取** | 当前成员可见；被移除/解散/旧头像拒绝；非成员不因“只是头像”放行 | 只验证 room_avatar grant + 自身状态 | 不提供公开头像 URL。 |
| **收藏/头像发送** | 收藏发送资格由 Collaboration 当前收藏关系判定；发送消息仍需消息权限 | reserve 校验文件状态/用途（actor/use_basis 来自受信内部调用）；确认/释放同上 | 收藏发送不复制文件/不创建新对象；Files 不用 ref 表替代业务授权。 |

### 4.6 个人表情收藏（“我的表情”）

- **归属与版本（lead 已裁决）：** 收藏关系（user_id + file_id、saved_at、排序/上限、跨端同步、`favorite_version`、`removed_at`）由 **Collaboration** 拥有；`favorite_version` 为 Collaboration DB sequence，单调，`removed_at` 保留版本。Files 只提供安全图片存储、`sticker_favorite` 引用生命周期、读 grant 校验；不建收藏表/收藏列表。Collaboration 当前收藏表草案需按裁决补版本/保留字段与 reserve/confirm/release 对接（见 §4.9/§9.1）。
- **保存收到的 sticker/图片：**
  1. 客户端带来源上下文（如 `source_message_id` + `file_id`）向 Collaboration 发起收藏。
  2. Collaboration 校验来源消息当前对用户可见（成员/join_seq/撤回/群状态等）及来源为 sticker 或允许保存的安全图片（来源规则由 Collaboration 拥有；不复制文件元数据）；由 Collaboration **事务外**调用 Files reserve（`ref_type=sticker_favorite`, `ref_id=user_id`, `ref_version=favorite_version`, `use='favorite'`, `use_basis='source_visible'`），成功后本地写收藏关系；事务提交后写 confirm 事件（`aggregate_type=user, aggregate_id=user_id, aggregate_version=favorite_version`）到 Outbox。取消收藏写 release 事件（`removed_at` 保留版本）。 
  3. 来源消息撤回/群解散/用户被移出，不删除已有效收藏（lead：收藏引用保留，成员/解散不释放收藏）；Files 的 favorite ref 保护对象。读授权仍只由 Collaboration favorite grant 签发（不回调）。
- **发送收藏的表情：** 用户选择“我的表情”中的 file_id 发送 `sticker` 消息；Collaboration 校验该用户有**当前活跃收藏**（或本人上传），然后 Files reserve（`ref_type=message`, `use=sticker`, `use_basis=favorite` 收藏路径，或 `owner` 本人上传路径）；消息 content 只含一个 file_id；接收者读取由 message grant 授权。收藏者离开原房间后仍可发送/使用其收藏（前提是新目标房间的发送权限），读取由 favorite grant 授权；取消收藏后发送资格也立即失效（由 Collaboration 验证，不依赖 Files 旧 ref）。
- **上传自己的表情图片（lead 接受）：** 客户端 `POST /v1/files`，`purpose=sticker`，Files 完整解码验证并返回 file_id，owner 未绑定时可预览。随后 Collaboration 调 Files reserve（`ref_type=sticker_favorite`, `ref_id=user_id`, `ref_version=favorite_version`, `use='favorite'`, `use_basis='owner'`；Files 校验 actor=owner 且 `purpose='sticker'`）并写收藏关系/confirm 事件；之后“我的表情”跨端可见。普通 `purpose='message'` 的上传是否可转收藏，由 Collaboration 的来源规则决定，Files 只校验安全位图与 owner；如 lead 要限制，需在 Collaboration 收藏规则中明确。上传后从未发送/收藏的文件按未绑定宽限 GC。
- **读取授权与离开房间：** Favorite grant 只依据 Collaboration 活跃收藏关系；Files 不查 message/room。取消收藏后新 grant 立即拒绝；旧 grant 最多 30s；无其他引用的文件经宽限 GC。 
- **跨端：** 收藏关系由 Collaboration 服务端持久化并进入其 v4 同步页段（不是 Files 的 `/sync` 页段；Files 不做 per-device 收藏状态/最近使用表）；Files 的元数据/对象是共享服务端事实；任意设备只要会话有效即可从 Collaboration 取 grant、从 Files 取字节。**最近使用**仍是客户端本地状态，不同步（lead 已接受；按 Phase 1 研究结论）。 
- **Files 引用类型（lead 已裁决）：** `sticker_favorite`、`ref_id=user_id`、`ref_version=favorite_version`；同一文件被多个用户收藏 → 多行引用；每个用户独立释放。确认/释放事件使用 `aggregate_type=user, aggregate_id=user_id, aggregate_version=favorite_version`，走 reserve → confirm → release，不使用 callback。删除一个收藏不删除文件对象，除非无任何其他引用后 GC。 
- **不复制、不越权：** 不在 Collaboration 收藏表存文件大小/MIME/URL；不把源消息文件内容写入收藏行；Files 不决定收藏资格/当前收藏事实；Failures：来源校验超时/失败不创建收藏；Files reserve 失败不写收藏（或写失败不留半状态）；事件丢失由预留保护 + 未确认对账兜底。

### 4.7 群头像（`purpose=room_avatar`，后续接入）

- **lead 已裁决：** 群头像继续后置；后续以独立变更加入，`room avatar` 引用由同房作用域/事件处理（不逐成员/消息枚举），读授权使用 Collaboration grant（**不回调**）。本 Files 草案提供 purpose/ref 类型与接入设计，不提前实现不可用 API。
- **Collaboration 侧（后续独立变更）：** 采用 02 调研建议，`rooms` 仅追加 `avatar_file_id bigint NULL`（无 FK、无元数据、无 URL），与 `profile_version` 一起更新；`profile_version+1`；不改变 `acl_version/last_seq/last_change_seq/last_activity_at` 的现有语义；该字段需更新 G2 Non-Goals/独立 OpenSpec（`openspec/changes/g2-contacts-groups/design.md` 当前不做群头像）。 
- **上传：** 客户端经 Files 上传 `purpose=room_avatar`（位图，≤5MiB 候选）；Files 返回 file_id，owner 未绑定预览。**上传不做群管理员授权**；把“上传能力”和“绑定权限”分开，绑定在 Collaboration 校验（无群权限的人上传的文件只能作为自己的未绑定文件，无人可读/绑定，宽限清理）。这避免上传时额外跨服务调用；若 lead 要求上传前限制，可加 upload grant（未选）。 
- **设置/替换：** 群 owner/admin 的 PATCH（或专门头像请求）在 Collaboration 本地事务外：先校验角色/版本（预期 profile_version 等）→ Files reserve（`ref_type=room_avatar`, ref_id=room_id, ref_version=新 profile_version, actor=操作者, use_basis=owner；Files 要求 actor 是文件 owner）；然后本地事务更新 `avatar_file_id`/`profile_version`，同事务写入 confirm(new) + release(old) 两条 Files 引用事件（旧文件 ID 已知）；提交后 Outbox。Files 失败/不可用则 PATCH 失败，不写房间；旧头像保持。若 Files 在事务后短暂不可用，Outbox 重试/预留保护，不影响已提交资料。 
- **读取：** 房间资料/目录只返回 `avatar_file_id`；客户端向 Collaboration 申请 room_avatar grant（当前成员 + 房间未解散 + 当前 avatar_file_id 匹配）→ Files 取元数据/缩略图/字节。非成员、被移除者、解散群、旧头像的新 grant 立即拒绝；files 不回调 Collaboration；默认头像由客户端本地确定图形，不保存/伪造为 Files 对象。 
- **释放/解散：** 替换时释放旧文件引用（宽限后 GC）；解散时释放 `room_avatar` 引用，走同房作用域/事件处理（后续接入）；被移除成员不需要 Files 事件（新 grant 拒绝由 Collaboration 负责）。 
- **无文件元数据副本：** Rooms/Outbox/Sync 只传播 file ID 与 profile_version；不嵌入 Files JSON/JSONB、不存宽高/MIME/URL。新头像 file ID 进入资料同步（由 Collaboration 设计其版本/游标），Files 不发起新的同步机制。 
- **可用性：** 如果 Collaboration 已写头像 file ID 但 Files 没有该文件（异常/GC 误删），读取方统一显示默认占位/不可用；由对账/告警处理，不回滚/伪造 URL。

### 4.8 消息内容类型、文件个数与协议边界（Lead 已裁决）

- **消息契约（lead 2026-12-16 已冻结）：** `content_type` 为 `text/plain`、`image`、`file`、`sticker`。文件类消息（`image`/`file`/`sticker`）的 content 只能是规范紧凑 JSON `{"file_id":"<十进制雪花 ID>"}`，**每条文件类消息恰好一个 file_id**；禁止未知字段、多文件数组、空白/多余字符、URL/base64，以及 `name/size/mime/width/height/url/thumb/path` 等文件元数据。M1 不做多文件消息。`messages.content` ≤8192 字节的 CHECK 不变；请求指纹仍覆盖 `content_type + 0x00 + content`。当前 Collaboration 仅接受 `text/plain`（`services/collaboration/src/service.rs:1259-1261`），新增类型与加密 schema 校验必须由 Collaboration 实现。
- **使用资格：** `image`/`file` 消息的 reserve 要求 actor=上传 owner 且文件 `purpose='message'`；`sticker` 消息的 reserve 允许 actor=上传 owner（文件 `purpose='sticker'`）或当前 Collaboration 活跃收藏（`use_basis=favorite`）；Files 只校验自身可证明的文件事实（ready/purpose/owner/安全位图）。Files reserve 内部仍可保留最多 N 的边界以防滥用，但 Collaboration 契约必须固定为 1。 
- **元数据不复制、不内联：** 文件名、MIME、大小、宽高、缩略图、对象 URL 全部由 Files 拥有；客户端从 Messages 的 file_id 按需获取 Files 元数据/字节；Messages/Outbox/`/sync`/WS 不内联文件元数据或对象 URL。文件不可用不改变消息版本/room_seq，客户端显示真实不可用占位。 
- **协议版本（lead 已裁决）：** WS protocol **v3**；sync token **v3**（联系人/群）、**v4**（收藏）由 Collaboration/Realtime 实现；Files **不新增 `/sync` 页段/游标**，不改变现有消息实体字段。当前客户端实时解析只接受 `text/plain`（`syncwave-web/src/shared/realtime/protocol.ts:148`，待发固定），旧客户端遇未知类型会丢帧；必须由 Collaboration/Realtime/Web 在同一窗口升级，不能只改 HTTP。
- **撤回复用：** 消息撤回清空 content 后，Files 的引用事件按 §4.5 处理；文件消息不可编辑；消息编辑不在本轮，若未来启用，必须定义文件引用的新增/释放协议与版本（另立设计），否则 Files 生命周期会漂移。

### 4.9 其他 owner 必须完成的改动清单（输入给 lead）

**Collaboration（lead 已裁决；须同步修订其设计/实现）：**
1. 发送路径：快速原键预查；为新消息预生成 message_id；事务外调用 Files reserve（image/file 需 owner、sticker owner/favorite、M1 每条文件类消息一个 item）；本地事务复核幂等/权限；同事务写现有 message 事件 + 最小 file-reference 确认事件；提交后返回 ACK。事务内不调用 Files；不在预生成 message_id 前调用 Files；同键重试先返回原 ACK 且不调用 Files。 
2. 消息内容类型与校验：接受 `text/plain|image|file|sticker`；文件类 content 仅规范紧凑 JSON `{"file_id":"<id>"}` 且恰好一个 file ID；撤回时在清空 content 前捕获 file_ids；禁止元数据/URL/多文件；保留 `client_msg_id`/`request_hash` 语义；文件消息不可编辑；消息 history/sync 只返回 content。
3. 读 grant 接口：按当前事实签发 HMAC-SHA256 grant（绑定 user/session/file/purpose/expiry，TTL≤30s；purpose=message|room_avatar|sticker_favorite）；消息撤回/成员移除/群解散/消息撤回/取消收藏后**新 grant 立即拒绝**；不得设计/实现 Files 授权回调，U10 从 callback 改为 grant；Files 不回调。
4. 引用事件与 stream：新增 file-reference confirm/release/scope-release event_type 与 subject 映射；Outbox envelope `schema_version=2` 保持；Outbox Worker 增加映射；`outbox_events.aggregate_type` 通过新迁移允许 `user`（`sticker_favorite` 用 `aggregate_type=user, aggregate_id=user_id, aggregate_version=favorite_version`）；message/room 沿用现有 aggregate；发布到**独立 Files 引用 stream**；**Realtime Router 不订阅该 stream**；更新 outbox/NATS 发布 ACL；payload 只带 ID/版本/类型，不带消息正文/文件元数据。
5. 收藏模型：增加 `favorite_version`（DB sequence，单调）与 `removed_at` 保留版本；收藏保存/取消走 Files reserve/confirm/release（不再仅靠同步 save/recycle），保存先验来源，保留用户所有权/当前收藏判定；取消收藏后新 grant 立即拒绝（不能依赖 Files 回收速度）；收藏关系归 Collaboration，Files 不保存第二份收藏事实。
6. 群头像后续独立变更：`rooms.avatar_file_id` + profile_version，reserve/confirm/release + 同房作用域/事件，读 grant（不回调）；本轮后置。 
7. Files 引用核验内部接口（供 Files worker 对未确认预留对账）；接口形状/最小返回/调用方 token 由 Collaboration 设计冻结；lead 已接受未确认对账方向。Files 内部 reserve 客户端 URL + 服务 token，失败不写业务，成功但业务回滚由预留保护 + 对账清理。 
8. 消息/房间/收藏等既有查询与索引受影响清单、EXPLAIN/P99 由 Collaboration owner 在其设计/验收中复验；不在 Files DB 建查询索引。
9. 新同步/协议版本：按 lead 裁决实现 WS protocol v3、sync token v3（联系人/群）、v4（收藏）；Files 不加 `/sync` 页段、不处理消息帧解析；联调编排入 Wave。

**Identity：**
1. 新增 Files caller 服务 token 与枚举/校验（lead 已接受）；只允许 Files 调 `sessions/verify`（及必要接口）；不得开放其它内部能力。 
2. 不新增用户资料表；Files 不拉取/复制用户资料；必要测试验证 Identity 故障时 Files 返回 503 而不是授权放行。

**Platform/部署：**
1. 扩 `Service::Files`、端口、DB/角色/迁移 URL、健康检查（object_storage）与 workspace 成员；`IdNamespace::Files` 已预留在平台代码中、需确认实例分配；需要 Files 专属配置加载（S3/grant secret/Identity 客户端等）。以上 lead 已接受。
2. DB 初始化/角色 provisioning、MinIO compose/卷/端口/服务账号/bucket 初始化、**独立 Files 引用事件流**/consumer/ACL/DLQ/setup，并确保 Realtime Router 不订阅文件 stream。
3. 若新增依赖/镜像 digest/环境变量，按项目规范登记和校验。
4. 确保不触碰其它项目容器/卷/端口；使用本项目网络和独立卷；不运行 `down -v` 清数据。

**Web/Electron：**
1. `image`/`file`/`sticker` 消息（WS protocol v3；每条一个 file_id）的发送/渲染/待发记录/protocol 解析；不把文件元数据抄进消息；读 grant 由 Main 获取。 
2. 读 grant 获取、Main 代持 token、受控 Files 请求（不把 token/grant/对象 URL 给 renderer；不新增任意 URL IPC）。 
3. CSP 调整只能通过受控方案（Main IPC 返回受控显示数据或经审核的自定义 scheme）实现；不把 `connect-src`/`img-src` 放开到任意 http/localhost；不自动打开/执行不可信文件；附件保存需用户确认。 
4. 下载/预览元数据缺失/已删除/无权限/取消/失败的明确 UI 状态；收藏/群头像 UI 在对应 Wave 增补，不伪造头像/文件卡片。 
5. Electron/Node 真实边界测试与真实打包路径运行（[环境注记](../research/08-environment-notes.md)）。

---

## 5. 运行、部署与测试

### 5.1 Crate、进程、模块

候选目录（实现阶段，本次不创建）：

```text
syncwave-rust/services/files/
  Cargo.toml                      # package syncwave-files; bins files-server/files-worker/files-migrate
  migrations/0001_files_init.sql  # no FK; grants to syncwave_files_runtime
  src/lib.rs                      # serve/migrate/build_router...
  src/config.rs                   # FilesConfig/WorkerConfig + validation
  src/error.rs                    # fixed codes / response mapping
  src/auth.rs                     # Identity sessions verify for external requests
  src/grants.rs                   # Collaboration read grant verify
  src/http.rs                     # external routes + internal reserve
  src/store.rs                    # SQL only (short transactions)
  src/objects.rs                  # MinIO adapter (no presign paths exposed)
  src/image.rs                    # sniff/decode/limits/thumbnail
  src/service.rs                  # upload/finalize/reference/GC domain operations
  src/events.rs                   # Files ref events consumer / DLQ
  src/bin/server.rs               # files-server
  src/bin/worker.rs               # files-worker: events + GC + reconcile
  src/bin/migrate.rs              # files-migrate (explicit migrator)
  tests/...                       # feature integration: schema/migration/upload/reference/gc/faults
```

- workspace 根添加 `services/files`；根 `Cargo.toml` 当前只含 platform/identity/collaboration/realtime（`syncwave-rust/Cargo.toml:2`）。依赖不新增到本次设计；实现时由 lead 固定精确版本与依赖树审查。 
- `files-server`：PG runtime + Identity + MinIO；无需 Redis/NATS/缓存；单进程可多实例（`SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 唯一）；进程内不保留权威状态。
- `files-worker`：PG runtime + MinIO + NATS（Files 引用 consumer/DLQ）+ Collaboration 内部核验接口；执行引用确认/释放、GC、预留对账、对象对账；不暴露用户 HTTP；同服务可多实例（consumer 共享 durable；GC 用 DB 行锁/幂等，单 worker 为优先配置）。 
- `files-migrate`：仅显式迁移；服务启动不自动迁移（沿用现有 Identity/Collaboration 入口模式）。 
- 业务层/适配层：HTTP/Identity/client/S3 在适配层；领域规则（状态、预留、引用版本、GC）在 service，不依赖 Axum 类型；不建通用执行引擎/重试框架。

### 5.2 环境变量（候选命名；具体值由 lead 冻结）

平台/现有服务通用（按项目既有校验规则）：

| 变量 | 进程 | 说明 |
| --- | --- | --- |
| `SYNCWAVE_BIND` | files-server | 默认 `127.0.0.1:17005` 候选；禁止任意端口/环境覆盖安全边界。 |
| `SYNCWAVE_SNOWFLAKE_INSTANCE_ID` | files-server | Files namespace 实例号；须由 lead/platform 分配；缺失/越界启动失败。 |
| `SYNCWAVE_POSTGRES_URL` | server/worker | 必须指向 `syncwave_files` 且用户 `syncwave_files_runtime`；平台校验禁止 query。 |
| `SYNCWAVE_FILES_MIGRATE_POSTGRES_URL` | files-migrate | 仅 migrator 角色，显式迁移使用；service 启动不需要。 |
| `SYNCWAVE_IDENTITY_INTERNAL_URL` | server | 真实 Identity 根 URL，校验无 userinfo/query/fragment。 |
| `SYNCWAVE_IDENTITY_SERVICE_TOKEN` | server | Files caller 的 Identity 服务 token（与 Identity `SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN` 同值）；≥32 可见字符；不打印。 |
| `SYNCWAVE_FILES_READ_GRANT_SECRET` | server | 与 Collaboration 共享的读 grant HMAC 密钥；独立、≥32 字节高熵、不与会话/同步 token 复用；不打印。 |
| `SYNCWAVE_FILES_S3_ENDPOINT` | server/worker | MinIO endpoint（http/https，无 userinfo/query）；本地 loopback 或受控网络，生产 TLS 不在本轮。 |
| `SYNCWAVE_FILES_S3_REGION` | server/worker | MinIO/S3 region（候选 `us-east-1` 或部署值；由 lead 固定）。 |
| `SYNCWAVE_FILES_S3_BUCKET` | server/worker | 服务用 bucket 名（必须匹配部署；不来自客户端；校验字符集/长度）。 |
| `SYNCWAVE_FILES_S3_ACCESS_KEY` / `..._SECRET_KEY` | server/worker | 仅 dedicated Files MinIO 用户凭据；不是 root；禁止写入日志/证据。 |
| `SYNCWAVE_FILES_S3_FORCE_PATH_STYLE` | server/worker | MinIO 需要 path-style；启动校验固定值/受控配置。 |
| `SYNCWAVE_FILES_SERVICE_COLLABORATION_TOKEN` | server | Collaboration 调 Files reserve 的服务 token；≥32 字符；仅 Collaboration caller 可调 internal。 |
| `SYNCWAVE_NATS_URL` | worker | 与现有部署同一 NATS。 |
| `SYNCWAVE_FILES_NATS_USER` / `SYNCWAVE_FILES_NATS_PASSWORD` | worker | Files 专用 NATS 用户；不能复用 health/outbox/realtime/setup；仅所需 subject/consumer API。 |
| `SYNCWAVE_COLLABORATION_INTERNAL_URL` | worker | 仅引用核验/对账使用。 |
| `SYNCWAVE_COLLABORATION_SERVICE_TOKEN` | worker | Files caller 的 Collaboration 内部服务 token（仅核验接口）；不用于用户读授权。 |
| `SYNCWAVE_FILES_EVENT_STREAM` / `..._CONSUMER` / `..._DLQ_SUBJECT` | worker | 平台 provision 的 stream/durable consumer/DLQ；与 setup 一致；启动校验。 |
| `SYNCWAVE_FILES_UPLOAD_GRACE_MS` / `..._UNBOUND_GRACE_MS` / `..._RELEASED_GRACE_MS` | worker | 候选默认 24h / 24h / 7d（待冻结）；测试可在受控范围覆盖；范围校验。 |
| `SYNCWAVE_FILES_GC_INTERVAL_MS` / `..._GC_BATCH` / `..._RECONCILE_AFTER_MS` / `..._RECONCILE_BATCH` | worker | 批/间隔/对账阈值；有上下界，生产默认需与验收冻结。 |
| `SYNCWAVE_FILES_MAX_*`（若需可配置） | server | 字节/像素/帧上限建议先作代码常量；若做 env，必须范围校验、不可由租户请求覆盖。 |

- 新增 env 的精确名称/数量需在配置实现前冻结；不允许隐式 `.env` 加载、secret 默认值、或把服务 token/DB/ MinIO 密码写进示例默认值。配置加载失败必须安全非零退出并只输出固定 code。 
- 现有 Identity 侧需新增 `SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN`；Collaboration 侧需新增调用 Files 的 URL/token、读 grant 密钥、Files caller token 等。NATS ACL 用户与密码由 compose `.env` 管理；不打印。 
- 客户端/Main 不拿到这些服务 token；Files 的 `/v1` 只接收用户 access token/grant。

### 5.3 数据库、迁移与角色

- 数据库：`syncwave_files`（独立业务库，可放在现有项目 PostgreSQL 集群，但必须独立 database/role/migration，不允许跨库权限）。runtime `syncwave_files_runtime`，migrator `syncwave_files_migrator`；均 `NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION`（沿用现有风格）；PUBLIC 不能连接；public schema 不允许 PUBLIC CREATE；runtime 仅对 Files 表 DML，不能 DDL/TEMP/跨库；migrator 仅有 Files DB schema CREATE/迁移权限；大对象/事务内不持 DB 连接。 
- 初始化：新卷由项目 PG 的 init/roles SQL 创建 DB/角色/密码（环境变量 `FILES_DB_PASSWORD`、`FILES_MIGRATOR_PASSWORD` 候选名）；已有开发卷通过幂等脚本补齐角色/授权（不改已有 Identity/Collaboration 数据/卷；不输出密码）。这些共享脚本由 lead/platform 修改，Files owner 只给设计要求。 
- 迁移：`services/files/migrations/0001_files_init.sql`，forward-only，不编辑已发布文件；包含表/CHECK/索引/`GRANT SELECT, INSERT, UPDATE, DELETE ON files, file_references TO syncwave_files_runtime`；不建 FK。Files 是全新库，不需要也不得混入、重复执行 Identity/Collaboration 的 no-FK 基线迁移；按 lead 2026-12-16 进度，`im-no-foreign-keys` 已实现并自测（Identity/Collaboration migration version=2、两库 FK=0；证据 `docs/engineering/evidence/wechat-im-parity/no-foreign-keys/20261216-apply/REPORT.md`，独立最终复核待统一进行）。Files 迁移从 `0001` 独立编号、从其出生起即无 FK，不能在 Files 中重建/引用旧 P1 FK（[07 调研 §4](../research/07-schema-perf.md)）。
- 迁移入口：`files-migrate` 校验 migrator URL/角色/数据库；运行时启动不迁移。迁移测试需覆盖 fresh DB 和已有 DB 重复执行/无副作用/`_sqlx_migrations` 期望；schema_contract 断言 FK 数 0、PK/UNIQUE/CHECK/索引、runtime 权限与越库拒绝。后续若按 Wave 增加 `purpose/ref_type` 值，使用新的 Files 迁移追加（不改 0001）；是否一开始就包含全部 enumeration 由 lead 按“无行为不预建”原则决定（见 §8/§9）。 
- 数据所有权的 DB 边界：Files 与 Identity/Collaboration 虽可同集群，但无跨库连接/扩展/查询；Files runtime 无其它库 CONNECT；Connections 角色 metadata 启动校验（沿用平台）；无 FK；孤儿检查：`file_references` 中不存在 `files` 行、`files` 已 ready 但对象缺失等由测试/对账发现，不建触发器/伪 FK。 

### 5.4 MinIO、bucket、本地 compose 与测试存储

- 当前项目 `deploy/compose` 没有 MinIO；为 Wave 3 必须新增真实 MinIO（Phase 0 环境注记/04 调研已指出缺口）。该文件是共享配置，由 lead/platform 修改；Files owner 只给以下要求。 
- 建议在现有 Syncwave 项目 compose 中新增**本项目自己的** `minio` 服务、新的 named volume（如 `minio_data`）与 loopback 端口（候选 API `19000`、console `19001`；必须核对占用；不能碰其它项目容器/卷/端口）。固定官方镜像 digest（lead 按现有流程核对版本/许可）；不把 console 暴露给 renderer/公网，本地仅 loopback。 
- 对象存储初始化必须显式、可重复、可审计：使用 MinIO admin/root（仅在 provisioning/受控环境，不放 Files 运行时 env）创建私有 bucket `syncwave-files`（测试用独立 bucket）和 dedicated Files 服务用户；其策略仅允许本 bucket 的对象 Get/Put/Delete/List/Head、必要的 multipart abort 等，**不授予** bucket 创建/删除/全账户管理；runtime/worker 都只用服务用户（若未来拆 server/worker 权限，再单独设计）。现有 `deploy/compose` 的默认 `NATS/REDIS/PG` 用户模式保持不变；新增 env 不给默认密码、不写进代码/证据。 
- bucket 私有（无匿名 read/policy），不启用 CDN；对象 I/O 只由 Files server/worker 执行；不向客户端提供 MinIO endpoint/console/凭据。桶上如使用 multipart，需配置未完成上传的清理策略；M1 用 Content-Length 尽量单 PutObject + staging，仍需处理 SDK 实际行为。 
- 测试使用真实 MinIO：独立测试 bucket 或隔离的测试键（由 fixture 创建/清理，**只删测试创建的 key**，不清开发数据/其它 bucket）；测试服务指向真实 endpoint/凭据；MinIO 版本/配置/硬件/网络写进证据。禁止 mock S3/假成功；依赖不可用测试应真实失败并留证。 
- 不修改其它项目的 compose/卷/端口；不运行全局 `down -v`；清理只针对本项目专属测试资源。 

### 5.5 端口、网络、健康、生命周期

- Files HTTP 候选默认 `127.0.0.1:17005`；Docker 内绑定受控网络 `0.0.0.0:17005`（沿用现有服务模式）；不覆盖 17001–17004 的既有服务/第二 Gateway 约定。MinIO 端口候选见 §5.4；实现前检查。 
- 网络：客户端→Files（Bearer/grant）；Files→Identity（内部）；Collaboration→Files internal reserve；Files worker→Collaboration internal verify；Files→MinIO（服务内部网络）；Files worker→NATS。客户端/Realtime/Identity 不直连 MinIO；Files 不需要 Redis。 
- `GET /health/live` 200 无依赖探测；`GET /health/ready` 必须覆盖至少 postgres（required）与 object storage（required）的当前真实探测。按现有服务习惯，Files ready 只验证本进程必需存储（PostgreSQL + 必需 MinIO），不跨服务探 Identity/Collaboration；业务请求时依赖失败返回 503，不用 ready 代表跨服务可达。MinIO 是核心 required 依赖，必须探（HeadBucket；worker 启动时另验证 List 权限）。POST/READ 业务依赖失败返回 503 且不伪造 ready。 
- 启动：验证配置（URL/token/secret/bucket 名/范围/端口）；PG 连接与 runtime 角色 metadata（平台）；MinIO bucket 存在且可访问；缺 bucket/错凭据/缺配置非零安全退出，只输出固定 code。worker 还验证 NATS stream/consumer/DLQ 可访问（若平台 provision 未完成则安全失败，不在运行中隐式创建）。 
- 关闭：沿用 5s 优雅关闭预算（`syncwave-rust/README.md:52`）；上传/下载长连接可被中断，上传行留 uploading、下载客户端可重试（重新 grant）；不承诺无损长传输/断点续传；worker 仅在完成当前 DB 事务后退出，对象删除失败保持 deleting。 
- 日志/指标：见 §5.7。 
- 平台健康 JSON 目前冻结了 identity/collaboration/realtime 各自依赖检查/required 语义；新增 Files 的 `object_storage` 类型需要 lead/platform 更新共享 health 兼容契约与桌面解析，不得只在 Files 自报假状态。 

### 5.6 NATS 与 Files 引用事件 provisioning（Lead 已裁决）

- **采用独立 Files 引用事件流**（见 §4.4）：事项包括 stream 名称/subjects/保留、Files durable consumer、Files DLQ stream/subject、`files` 用户 ACL、`outbox`/setup 用户权限、NATS setup example（现有 `nats_p1_setup.rs` 的扩容）与部署说明。**Realtime Router 不得订阅文件事件 stream**，setup/ACL/回归测试必须证明；**不采用** Files 消费 `message.created`/`message.updated` 解析正文或“共享 collaboration stream + 收窄 Router filter”的替代路线。Files 服务不隐式创建 stream/consumer；初始化失败按 503/启动失败处理并给出固定 code。 
- **Outbox envelope 契约（lead 已裁决）：** `schema_version` 保持 2；新增 event_type 与 subject 映射；`outbox_events.aggregate_type` 由 Collaboration 新迁移允许 `user`（贴纸收藏：`aggregate_type=user, aggregate_id=user_id, aggregate_version=favorite_version`），message/room scope/avatar 沿用现有 message/room aggregate；事件 payload 只含必要 ID/版本/类型，不含消息正文/文件元数据。 
- Files consumer 配置候选：显式 ACK、durable、filter 仅 Files 引用 subject、`DeliverPolicy::All`（避免部署前已产生的确认/释放丢失；如用 `New` 需证明 consumer 在任何事件发布前已创建）、`ack_wait` 30s、`max_deliver` 10、持久邮箱/`_INBOX.>`；毒事件 DLQ 发布成功后再 ACK。 
- 现有 `outbox` ACL 只发布 `events.collaboration.>`；新 subject/stream 必须更新发布权限与 stream info 权限，并做真实负向测试（outbox 不能发布未授权 subject，Files 不能发布业务事件/读其它 stream）；setup/outbox/Files 权限最小化。 
- stream 保留/丢弃策略：按现有 Limits 模式（7 天、容量上限）作为起点，lead 冻结容量/保留；不得把文件字节/完整消息放事件。事件丢失容错与对账见 §4.4；不能把“事件丢失只导致泄漏”说成完全收敛，除非完成额外对账设计。 
- Files consumer 只接受已冻结的 event_type/schema_version；未知一律 DLQ，不静默忽略；consumer 必须覆盖部署顺序（先建 consumer/`DeliverPolicy::All`，或先建 consumer 后启用发布，由 lead 实查默认）。 
- 文件引用事件不在 Core NATS 瞬时投递；不需要 Realtime Router 处理；不进入客户端 WS/`/sync`。

### 5.7 日志、指标、告警

- 沿用平台 `tracing` 结构化日志与 request_id 关联（现有 `random_correlation_id` 非实体 ID）；只记录固定 code、内部 file_id/ref 类型/长度等最小信息；**禁止**记录 Authorization、grant 原值、S3 凭据/endpoint 账号密码、数据库 URL、文件名/原始字节；不要打印驱动错误原文。日志不得被日志级别误开为含 pem/DSN。 
- 指标（低基数、若平台指标接口不支持则由 platform/ Files 明确扩展）：上传/下载请求数与结果、按 purpose/状态错误分类、字节传输量/时长（不按用户/文件打标签）、Identity/MinIO 依赖错误、预留/确认/释放/对账事件结果、stale 未确认预留数/年龄、`files` 各状态数量、GC 批次数/对象删除失败、存储对账差异（对象缺失/孤儿）、消费者 lag/DLQ 数、ready 状态。指标无 token/文件名/用户标签。 
- 告警/运维入口（至少设计）：ready 失败（PG/MinIO）、对象缺失的 ready 文件、DLQ 增长、未确认预留超阈值/对账持续失败、GC backlog、文件引用确认的缺失/版本异常。Files worker 可输出这些日志/指标；是否做独立告警在后续运维范围，不在本轮生产部署。 
- 运行时间/资源：上传/解码/缩略图有界并发；内存不随文件大小线性增长（通用文件流式）；DB 连接不跨对象 I/O；GC 批大小可配置、速率可限；不使用 Redis 缓存/租约。 

### 5.8 真实测试与证据计划

**环境/入口（待实现后执行；本文不运行）：** 与现有项目一致，Rust 工具链/固定镜像在 WSL Ubuntu-22.04 执行；`cargo test --workspace --locked` 与显式 integration feature；PG runtime/migrator 真实连接；MinIO 真实 endpoint/凭据/bucket；真实 Identity 服务；Wave 3 端到端需真实 Collaboration/NATS/合并栈。缺任何依赖必须显式非零失败，不 skip、不 mock。新增测试命令/README/证据由实现阶段 owner 固化；不修改本轮受保护文件。 

候选测试入口（名称可最终冻结）：
- `cargo test -p syncwave-files --features integration --test schema_contract --locked`：Files 表/列/CHECK/PK/索引、无 FK、runtime/migrator 权限与越库拒绝；`_sqlx_migrations` 计数。
- `cargo test -p syncwave-files --features integration --test migration_contract --locked`：fresh DB/重复迁移，0 FK，角色 metadata。
- `... --test upload_download_integration --locked`：真实 HTTP（Files Router 或真实二进制）+ 真实 MinIO + 真实 PG/Identity；1KiB/1MiB/10MiB 及图像/边界；SHA-256 回读一致；Range/ETag/304/响应头；缩略图尺寸/格式；取消/失败/重启；无对象 key/URL 泄漏。 
- `... --test reference_lifecycle_integration --locked`：真实 Files DB + 真实事件（真实 NATS 或经真实 Collaboration Outbox；不接受固定成功替身）：预留/确认/释放/版本乱序/重复/权限负向；资源清理；与真实 Collaboration 的契约联调在 Wave 3 栈测试中重复。 
- `... --test storage_failure_integration --locked`：真实停止/阻断本项目 MinIO 或错凭据（受控故障注入），上传/下载 503、行不 ready、重启/重试恢复、GC 与对账；不使用 mock S3。 
- `... --test gc_integration --locked`：未绑定/引用释放/上传中断/删除重试/对象缺失/GC 与预留并发/多 worker/真实时间配置；只操作测试 bucket/测试库。 
- **Node/HTTP 预算/安全夹具**（候选 `syncwave-rust/tests/fixture/files_*.mjs`）：真实 Files HTTP + 真实 Identity/Collaboration（读 grant 必须由真实 Collaboration 签发，不用测试侧伪造 grant 作为验收证据）；1/5/10 并发档、每接口每档 ≥1000 有效样本；字节传输单独采样（1KiB/1MiB/10MiB，首字节/吞吐/取消/重连/失败）；安全矩阵（越权/过期/伪造 grant/会话撤销/响应头/取消）真实失败分母；原始 JSONL 与计算脚本保存。 
- **Electron 端到端（Web/Electron owner 实现后）**：真实打包 Electron 在普通 ACL 临时路径运行（保持 sandbox，不能 `--no-sandbox`）；真实聊天页显示真实 Files 图片/文件，使用真实身份/房间/消息；验证 renderer 不持 token/grant、无任意 renderer URL、下载保存需用户交互、无自动打开、CSP 未降级；真实文件取消/失败/重连/账号切换；MIME/恶意类型负向。 
- 真实证据目录沿用计划：`docs/engineering/evidence/wechat-im-parity/<wave>/<attempt>/`（实现阶段创建）；含 revision、环境（PG/MinIO/镜像 digest/配置/硬件）、迁移/schema/角色快照、seed hash/规模、query manifest、每 query 原始 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`、bytes/perf raw JSONL、失败注入日志、MinIO 对象清单示例、清理记录与 `REPORT.md`。旧证据在实现/环境变化后失效。 

### 5.9 依赖、许可、工具

- 候选对象存储库：`aws-sdk-s3` + `aws-config`（Stoat 本地真实生产代码证据；自定义 endpoint/`force_path_style` 支持 MinIO；研究 04 §9.5）为首选；`object_store` 为备选（本地无生产使用证据，需先做真实 MinIO 验证）。两者都会改变 workspace 依赖树/编译体积，须 lead 核对版本固定、许可、构建时间。禁止自研 S3 签名/HTTP 客户端。 
- 候选图像库：Rust 纯解码/编码库（如 `image` crate 的受限 features）实现 PNG/JPEG/GIF/WebP 解码、尺寸/帧数限制、PNG 缩略图重编码；实现前验证其对动画帧、内存限制、EXIF 剥离/重编码的实际能力与许可；不引入原生大型图像服务/tusd/ffmpeg。 
- 无新运行时依赖：Files 不需要 Redis；不新增消息中间件；Worker 用现有 NATS JetStream；MinIO 是计划内基础设施。依赖只在实际实现需要时引入；版本以 lead 固定的 `Cargo.toml`/`Cargo.lock` 为准，不沿用旧 UUID/S1 证据。 
- 固定镜像/环境：MinIO 镜像 digest/版本、NATS stream setup、PG 版本、Rust 镜像按现有 README/证据流程；新增许可证/版本记录未完成。 

---

## 6. 查询与性能

> 以下 SQL 是候选/预期形状，**尚未执行**；任何 EXPLAIN 数字、P99 或吞吐都不在本文中冒充结果。实现阶段须按 [执行计划](../../wechat-im-parity-plan.md) 第 6 节与 [07 调研 §5](../research/07-schema-perf.md) 在代表性数据上采集原始证据。本文的 query_id 需在实现时转成正式查询清单。

### 6.1 运行时 SQL 清单（Files 服务/DML；测试/迁移分开）

参数边界：批次 ≤ 可配置上限；批量元数据 ≤50；预留 items ≤8；所有 ID 均为 BIGINT/十进制字符串参数化，禁止动态拼接标识符；无跨库 SQL；无 `OFFSET`、无无界 `IN`、无消息内容反查。

| query_id（候选） | 入口 | SQL 摘要 | 访问路径/索引（预期） | 备注 |
| --- | --- | --- | --- | --- |
| `F-01-insert-uploading` | server 上传 | `INSERT INTO files (id, owner_id, purpose, state, name) VALUES (...) RETURNING created_at, updated_at` | 无查询索引（写 PK） | 短事务；不在写对象期间持有连接 |
| `F-02-finalize` | server finalize | `UPDATE files SET state='ready', content_type=$2, size=$3, width=$4, height=$5, has_thumbnail=$6, updated_at=now() WHERE id=$1 AND state='uploading' RETURNING ...` | `files_pkey` | 0 行表示并发/异常，不重试覆盖 |
| `F-03-get` | metadata/content/auth | `SELECT id, owner_id, purpose, state, name, content_type, size, width, height, has_thumbnail, bound_at FROM files WHERE id=$1` | `files_pkey` | 授权后再取 MinIO；单点查询 |
| `F-04-batch-get` | batch metadata | `SELECT ... FROM files WHERE id = ANY($1)` | `files_pkey` | 参数 ≤50；一次查询，无 N+1 |
| `F-05-lock-files` | reserve/confirm/release/GC | `SELECT ... FROM files WHERE id = ANY($1) ORDER BY id FOR UPDATE` | `files_pkey` | 固定锁序；事务内无网络 |
| `F-06-mark-deleting` | worker GC | `UPDATE files SET state='deleting', updated_at=now() WHERE id = $1 AND state='ready'`（候选在锁行后使用） | `files_pkey` | 配合 F-09 候选查询与校验 |
| `F-07-finalize-delete-row` | worker | `DELETE FROM files WHERE id=$1 AND state='deleting'` | `files_pkey` | 仅对象删除成功后 |
| `F-08-touch-unreferenced` | worker 释放/GC | `UPDATE files SET updated_at=now() WHERE id=$1 AND NOT EXISTS (SELECT 1 FROM file_references r WHERE r.file_id=$1)` | `files_pkey` + `file_references_pkey` | 只在引用移除后调用；重置宽限 |
| `F-08b-set-bound` | worker confirm | `UPDATE files SET bound_at=COALESCE(bound_at, now()) WHERE id=$1 AND bound_at IS NULL` | `files_pkey` | 首次确认时设置 |
| `F-09-gc-ready-candidates` | worker GC | `SELECT f.id FROM files f WHERE f.state='ready' AND f.updated_at < $cutoff AND NOT EXISTS (SELECT 1 FROM file_references r WHERE r.file_id=f.id) ORDER BY f.updated_at, f.id LIMIT $batch FOR UPDATE OF f SKIP LOCKED` | `files_gc_idx` (state, updated_at, id) + `file_references_pkey` 反连接 | 需真实 EXPLAIN；若计划不佳改查询/批处理，不加无证据字段 |
| `F-10-gc-uploading-candidates` | worker GC | `SELECT id FROM files WHERE state='uploading' AND updated_at < $cutoff ORDER BY updated_at, id LIMIT $batch FOR UPDATE SKIP LOCKED` | `files_gc_idx` | 超过上传宽限的失败/中断上传；标记 deleting |
| `F-11-gc-deleting-candidates` | worker GC | `SELECT id FROM files WHERE state='deleting' ORDER BY updated_at, id LIMIT $batch` | `files_gc_idx` | 重试对象/行删除；幂等 |
| `F-12-mark-uploading-abandoned` | worker GC | `UPDATE files SET state='deleting', updated_at=now() WHERE id=$1 AND state='uploading'` | `files_pkey` | 与 finalize 通过行锁互斥 |
| `F-13-object-reconcile-lookup` | worker reconcile | `SELECT id, state FROM files WHERE id = ANY($1)` | `files_pkey` | 对象 key 解析出的 ID 批量查询，bounded |
| `R-01-reserve-upsert` | reserve | `INSERT INTO file_references (...) VALUES (...) ON CONFLICT (file_id, ref_type, ref_id) DO UPDATE SET scope_id=..., ref_version=EXCLUDED.ref_version, confirmed_at=NULL, created_at=now() WHERE EXCLUDED.ref_version > file_references.ref_version RETURNING ...` | `file_references_pkey` | 同版本幂等由 R-02 处理；高版本重置预留 |
| `R-02-get-ref` | reserve idempotency | `SELECT ref_version, confirmed_at, scope_id FROM file_references WHERE file_id=$1 AND ref_type=$2 AND ref_id=$3` | `file_references_pkey` | 同 version 重复返回成功；低 version 409 |
| `R-03-confirm` | worker events | `UPDATE file_references SET confirmed_at=COALESCE(confirmed_at,now()) WHERE file_id=$1 AND ref_type=$2 AND ref_id=$3 AND ref_version=$4 RETURNING file_id` | `file_references_pkey` | 不插入；不匹配记录异常 |
| `R-04-release` | worker events | `DELETE FROM file_references WHERE file_id=$1 AND ref_type=$2 AND ref_id=$3 AND ref_version < $4 RETURNING file_id` | `file_references_pkey` | 版本守卫；无行=幂等/陈旧 |
| `R-05-ref-exists-for-file` | GC/校验 | `SELECT 1 FROM file_references WHERE file_id=$1 LIMIT 1`（可由 F-09/F-08 的 EXISTS 等价表达） | `file_references_pkey` | 不让 GC 误删；注意列表查询索引 |
| `R-06-scope-file-batch` | worker scope release | `SELECT DISTINCT file_id FROM file_references WHERE ref_type='message' AND scope_id=$1 ORDER BY file_id LIMIT $batch` | `file_references_message_scope_idx` (partial) | 大房间按批；不在单事务删全部 |
| `R-07-release-scope-batch` | worker scope release | `DELETE FROM file_references WHERE ref_type='message' AND scope_id=$1 AND file_id = ANY($batch)`；逐 file 更新宽限 | `file_references_message_scope_idx` + PK | 仅 message refs，不删 favorite |
| `R-08-stale-reserved` | worker reconcile | `SELECT file_id, ref_type, ref_id, scope_id, ref_version, created_at FROM file_references WHERE confirmed_at IS NULL AND created_at < $cutoff ORDER BY created_at, file_id LIMIT $batch` | `file_references_reserved_idx` (partial) | 网络核验在 DB 事务外；应用结果短事务 |
| `R-09-apply-reconcile-confirm` | worker reconcile | `UPDATE ... SET confirmed_at=now() WHERE 主键... AND ref_version=$v AND confirmed_at IS NULL` | `file_references_pkey` | 同 R-03；对账版本一致才确认 |
| `R-10-apply-reconcile-release` | worker reconcile | `DELETE FROM file_references WHERE 主键... AND ref_version=$v AND confirmed_at IS NULL RETURNING file_id` | `file_references_pkey` | 只删除同版本未确认；删除后按需 F-08 |
| `H-01-health` | server/worker | `SELECT 1`（platform） | 无业务表 | 真实 PG 探针；startup 角色 metadata 由平台负责 |
| `M-01-migrate` | files-migrate | SQLx migrator（DDL） | — | DDL 不做 EXPLAIN；做 schema/角色/索引审查 |

另外 SQL 类型但不在服务查询内的：测试 fixture 的插入/清理 SQL（单独清单），迁移 DDL；不在运行时清单。不存在的查询（有意不建）：`files` 按 owner/purpose/name 的列表/搜索、消息内容 GIN/JSON 查询、跨服务用户资料 JOIN、按 file 反查消息的列（消息反查由 Collaboration/ grant 签发完成；Files 不存此索引）、文件收藏列表查询（归 Collaboration）、按设备状态查询。 

**关键 SQL 草案（仅形状，未执行）：** 上面表格已列出。下面再写一个 GC 标记事务形状，供实现/评审对齐：

```sql
-- Worker tx (candidate): select+lock, then mark; no object I/O inside.
BEGIN;
SELECT f.id
FROM files f
WHERE f.state = 'ready'
  AND f.updated_at < $1
  AND NOT EXISTS (SELECT 1 FROM file_references r WHERE r.file_id = f.id)
ORDER BY f.updated_at, f.id
LIMIT $2
FOR UPDATE OF f SKIP LOCKED;

UPDATE files
SET state = 'deleting', updated_at = now()
WHERE id = ANY($3)
  AND state = 'ready';
COMMIT;
-- Then, outside the transaction: minio delete original/thumbnail; on success
-- DELETE FROM files WHERE id=$id AND state='deleting' (idempotent retry on failure).
```

并发正确性说明：`FOR UPDATE` 锁住文件行；预留/确认/释放路径也先锁同一文件行。GC 选出并锁定的文件行若被并发 reserve 等待，reserve 在 GC 提交后看到 `deleting` 而拒绝；若 reserve 先拿到锁，GC 的 `FOR UPDATE SKIP LOCKED` 跳过或重查时看到引用，不会删除。占用时间只在 DB 事务/对象 I/O 分离。 

### 6.2 索引与查询对应

| 索引 | 服务于 query_id | 说明/证据 |
| --- | --- | --- |
| `files_pkey(id)` | F-01..F-08, F-12..F-13 | 点查/锁/引用存在性检查；每张表必须有 PK。 |
| `files_gc_idx(state, updated_at, id)` | F-09/F-10/F-11 | 用于三种状态的按年龄 LIMIT 扫描；避免三个相似部分索引；查询计划需真实 EXPLAIN 证明 selected index；若 GC 常扫部分状态，可再评估部分索引（需证据与 lead 批准）。 |
| `file_references_pkey(file_id, ref_type, ref_id)` | R-01..R-05, F-09/F-08 | 复合自然键；主键前导 `file_id` 支持 GC 对每文件引用检查；不另建 `file_id` 单列索引。 |
| `file_references_message_scope_idx(scope_id, file_id) WHERE ref_type='message'` | R-06/R-07 | 仅解散按范围释放的定位；不作为授权依据；缩小索引。 |
| `file_references_reserved_idx(created_at, file_id) WHERE confirmed_at IS NULL` | R-08 | 对账未确认预留；未确认通常极小，部分索引更小。 |
| （不建）owner/purpose/name/content_type 索引 | — | 没有运行时按这些字段查询/列表；不预建“将来可能有”的索引（07 调研原则）。 |
| （不建）`file_references(ref_type,ref_id)` 单列/组合索引 | — | 确认/释放事件携带 file_id，按 PK 点操作；若最终 event 契约不带 file_id，必须补索引并重新 EXPLAIN，否则不接受。 |

每个新索引须在实现阶段关联具体 query_id、真实 EXPLAIN 与 P99 证据；不接受“列表会用到”之类无查询依据的索引。无 GIN、无全文、无 JSONB 列。 

### 6.3 GC、清理与对账计划/锁

**清理候选/步骤：**

1. **上传宽限：** worker 扫 `uploading` 且 `updated_at < now()-upload_grace`（默认建议 24h）：逐批锁定行、置 `deleting`；后续对象删除流程处理 staging（及误留 final/thumbnail）。正在 read 的上传不可能超过超时；最终一致性依赖上传 body 读取超时/取消。
2. **未绑定/无引用 ready：** worker 扫 ready 且 `updated_at < now()-unbound/released_grace` 且无任何引用（F-09）；锁定行、置 `deleting`；对象删除成功后删行。`updated_at` 在 ready 时设置；引用释放后 F-08 重置。未绑定与已释放是否同一个宽限由配置/lead 冻结（建议不同，见 §9）；若只一个值也可通过同一 `updated_at` 表达。 
3. **deleting 重试：** worker 取 `deleting` 批次；对每个 file 删除 thumbnail/original（及 staging 如果存在）；无论对象是否存在，删除幂等；全部完成后删除 DB 行；任何失败保持 deleting，下一次轮询重试；记录失败 code/指标。 
4. **对象对账：** worker 按 continuation token 分页列 `staging/`、`original/`、`thumbnail/` 前缀（只本 bucket、有限 page size），解析 key 得到 file_id；批量查 Files DB（F-13）；对象无 DB 行且 LastModified 超过宽限 → 删除；DB `ready` 但对象缺失 → **不伪造存在、不自动删 DB 元数据**，记录告警/对账报告；DB 状态 `deleting` → 交由删除流程；`uploading` 且对象老 → 交由上传 GC；未知前缀不动。对账不读消息/无关服务。 
5. **预留对账：** worker 取 stale reserved（R-08，超过 `reconcile_horizon`）→ 批量调 Collaboration verify（网络、DB 事务外）→ 对结果用短事务应用（确认或释放，版本守卫）；Collaboration 故障/超时 → 不释放，下一轮重试。 
6. **不清理：** 有引用（无论 confirmed 或 reserved）的文件永不因时间删除；`sticker_favorite` 引用不因房间解散释放；`ready` 文件不因长期未访问删除（不存 last_access）；不删不属于 Files bucket 的对象。

**GC/清理查询计划与锁要求：**

- 所有候选查询必须 keyset/按索引顺序 + LIMIT，禁止 OFFSET；`FOR UPDATE SKIP LOCKED` 只锁有限行；一批提交后再下一批；无对象调用在事务内。 
- `F-09` 在 10 万 files + 大量 refs 下要避免无界全表扫描/大排序；需要 EXPLAIN 检查 `files_gc_idx` 使用、反连接方式、shared buffers、temp sort；若 `NOT EXISTS` 被计划成对大 `file_references` 的哈希反连接，评估改写为两段（先按 `files_gc_idx` keyset 取候选，再对每行索引探查存在性，批内有限）或其它不改语义的查询；不得通过加“unreferenced 标志/计数”等无证据字段掩盖（如确需，独立设计/迁移/事务不变量/对账，先证收益）。 
- GC/清理的并发与对象/DB 顺序见 §2.3；GC 与 reserve 的竞态测试必须包含（G-01..）。 
- 大房间 `scope.released` 批处理：单条事件可能触发很多引用删除；必须按 R-06/R-07 有界批量、每批短事务、可重入；不把大批 SQL 放在单次 DB 事务/长锁；ACK 策略（progress/NAK）需真实测试；若大房间耗时超过 JetStream 窗口，需引入 Files 自己的进度/任务状态（当前未建表，作为已知风险/未决）。 
- 对象对账可能全量列举 bucket（10 万对象）；必须分页、限速，保留对账进度/上次完成时间指标；测试真实对象缺失/多余/无 DB 行的处理。 
- 锁顺序/等待：GC 只锁文件行；预留锁多文件按 id 排序；scope 批量按 file_id 排序；禁止跨服务网络在事务内；死锁/长事务需在代表性并发下观察 `pg_locks`/锁等待。 

### 6.4 代表性种子、EXPLAIN 与接口 P99 方案

**种子：** [执行计划 §6.1](../../wechat-im-parity-plan.md) 与 [07 调研 §5.1](../research/07-schema-perf.md) 的最低规模：5 万用户、2 万房间、100 万消息、30 万成员关系、25 万好友关系、**10 万文件**。Files 在独立 `syncwave_files` 库/独立 perf bucket 建立，至少：
- 10 万 `files`：`ready` 为主，含 `uploading`/`deleting`；不同 owner/purpose/大小/内容类型；有/无缩略图；有/无引用；`bound_at` 空/非空；边界尺寸/图片元数据；对象真实存在（至少测试/性能文件），状态与 bucket 一致；ready 文件里含对象缺失的负向样本（单独桶/前缀或标记）；
- `file_references`：活跃 message/room_avatar/sticker_favorite，混合 confirmed/预留、旧 created_at、高版本重绑定、大房间单一 scope、高引用数文件（热门 sticker）、无引用文件；与消息/成员/收藏数据联动的场景由团队 seed 脚本生成，但 Files 不跨库 JOIN；数量至少覆盖实际查询分布。100 万消息/30 万成员等由总 seed 提供，不在 Files 库复制消息内容。 
- 生成方式遵守 07 §5：专用 perf 环境、从迁移重建、脚本/commit/hash 记录、真实 Snowflake 布局（预留 Test/perf namespace/instance，避免与在线写冲突，不使用 1..N 小整数）、VACUUM/ANALYZE 记录、清理/重建与复验；不向 dev/生产数据灌入。对象创建必须真实经 MinIO/S3，或经由真实服务上传生成（测试文件可用小对象；byte 性能用 1KiB/1MiB/10MiB 单独档）。 
- 100k 文件是性能门槛最低值，不是最终容量承诺；种子/查询/环境/revision 证据写入证据目录。

**EXPLAIN：** 对清单每条 SQL 使用真实参数在代表性数据执行 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；读查询只读，写查询只在隔离 perf 库事务中并回滚或真实执行；保存原始 JSON，记录 top-level Planning/Execution、节点类型/索引/loops/buffers/sort。大表 >1 万行不得有无审批的全表扫描/无界排序/大 OFFSET；新增索引必须有 query 关联与证据。GC 写路径的并发锁等待由真实并发 API/worker 测试和 `pg_stat_activity`/`pg_locks` 观察。当前无任何 Files EXPLAIN 结果。 

**JSON 接口 P99：** 目标沿用计划：所有新增 JSON HTTP/内部接口 P99 <100ms，热点（若 lead 将 Files 元数据/预留归为热点）≤50ms；1/5/10 并发档、每档每接口≥1000 有效样本、预热、真实依赖（Identity 真实 sessions verify；reserve 真实 service token/DB/MinIO 不涉及；读 grant 通过真实 Collaboration 签发）。从请求发出到完整响应结束计时（包含序列化、Identity 调用），原始样本 JSONL；失败分母完整；不自动重试掩盖失败。SQL P99 另按 query_id 采集，目标点查/索引 ≤5ms、复杂列表/同步页 ≤10ms。Files 读取路径的 grant 验证是本地纯计算，Identity 调用是主要跨服务成本；需要单独测量 metadata/content headers（不含字节）与完整字节流的区别。 

**字节传输：** 上传/下载不套 JSON 门槛；按 1KiB/1MiB/10MiB 有效样本测量首字节（下载 TTFB、上传首响应/完成时间）、总耗时/有效吞吐、取消/重连/失败率、大小边界/上限拒绝、并发 1/5/10（若适用），记录 MinIO/网络/硬件/缓存状态与内存峰值。禁止把字节传输时间混进“文件元数据 P99”作为通过/不通过依据；也不以“文件大”为 JSON 不达标借口。字节测试必须校验内容一致（SHA-256/字节比较）和 Range 正确性；不能只测成功响应。 
- Files worker/GC 性能：GC 批处理吞吐/延迟、锁等待、对象删除失败率、对账吞吐；不是 JSON P99，单独报告；若大房间 release/AI 批处理超过预算，先优化批处理/索引而不是降低安全断言。 

### 6.5 需要复验/风险

- 热点：对热门 sticker（同一 file_id 多消息/收藏）并发引用确认/释放、发布事件与 GC 的争用；文件行锁/`file_references` 插入/删除的锁等待；`bound_at` 首次设置只一次写。 
- GC 反连接计划、`files_gc_idx` 选择性（大表上传/未绑定比例）、`file_references` 热点行删除、scope 大批量删除。 
- `file_references_reserved_idx` 对账查询在大量预留时；`created_at` 重置/版本覆盖后索引更新。 
- Files 元数据接口与 Identity 内部调用在同一主机 1/5/10 并发下的延迟；数据库连接池 max 5（平台现有常量）是否成为瓶颈；如测量不达标，先优化查询/事务/连接配置方案（平台参数变更需验收与 lead 决策），不能靠缓存替身/自动重试掩盖。 
- 对象存储故障/网络延迟下的健康检查与 503 快速失败；大文件上传时 5s 退出超时对在途请求的影响；重启后 GC/恢复是否清干净。 
- 所有旧性能证据（S2–S5 的 20 样本等）不能作为 Files Wave 3/4 的门槛证据；需要新 harness。 

---

## 7. 安全与验收

### 7.1 控制矩阵（设计控制，不是已通过）

| 风险/要求 | 设计控制 | 验证方式（真实） |
| --- | --- | --- |
| 伪造用户身份/伪造 owner/headers | 所有外部请求先由真实 Identity sessions/verify；不接收客户端 user ID/owner；内部 reserve 只认服务 token；Files 自身不按 header 授权 | Identity 故障/非法 token/伪造 `X-User-Id`/`X-Syncwave-Service` 头/跨 caller token 负向测试 |
| 越权读取（知道 file_id） | 已绑定文件须有效 Collaboration 签发的 grant，且 `sub/sid/fid/purpose` 与 Identity 会话一致；Files 不按 file_id 可猜性授权；未绑定 owner 预览需 `bound_at IS NULL` + owner；**无上传者永久豁免** | 跨账号、伪造/过期/错 user/file/purpose 的 grant、无 grant 的 owner-bound 文件、被移除成员、撤回、解散、旧头像、收藏取消后的新请求；新 grant 拒绝/旧 grant≤30s；404 统一 |
| 撤权/可见性语义（join_seq/epoch/好友门禁） | 授权只由 Collaboration 按当前事实签发；Files 不缓存/不查旧消息；**TTL 暂冻结 30s**；撤回/移除/解散/消息撤回/取消收藏后**新 grant 立即拒绝**；已开始字节流不可收回；Files 不回调 | 发送后撤回、成员移除/重入（旧历史）、群解散、删除好友产品规则、收藏保留/取消、会话撤销；分别验证“新 grant 立即拒绝 / 旧 grant 最多 30s / 已开始流不可收回”；记录 TTL 证据 |
| 读 grant 泄漏/重放 | grant 仅头传，不放 URL/日志；绑定 user/session/file/purpose/expiry；**TTL 暂冻结 30s**；Files 同时验证 Identity，会话撤销即时生效；不缓存 grant | 日志/响应/错误不含 grant/token；跨 user/file/session/purpose 重放；过期拒绝；旧 grant 在 30s 内窗口与过期后的行为 |
| 对象存储暴露/直链 | 私有 bucket；客户端永不知道 bucket/key/endpoint；无 presigned/302；Files 代理字节；MinIO 凭据仅 Files 服务/worker 使用；服务账号最小权限 | 真实 MinIO 越权无凭据/错误凭据访问请求；响应头/URL 无 key；跨项目资源不触碰；密钥不进日志/证据 |
| 路径遍历/文件名字符 | 对象 key 由 server 生成；文件名净化/限制，不参与 key/URL 路径；Content-Disposition RFC 编码 | 文件名 `../../`、绝对路径、NUL、CRLF、超长 Unicode、引号；上传/下载/存储核对 |
| MIME/内容嗅探/主动内容 | 不信任客户端 Content-Type/扩展名；字节嗅探 + 完整图像解码；拒绝 SVG/HTML/XHTML/XML/JS/CSS；仅安全位图 inline；安全响应头 nosniff/CSP；危险文件 attachment | HTML/SVG 伪装 png、扩展名/类型混淆、截断图片、非图片 sticker/avatar、多段/畸形范围；响应对照 |
| 图片/解压炸弹与资源滥用 | 单边/总像素/帧数/累计像素上限；有界解码并发；流式通用文件；上传计数与 Content-Length 双重检查；强制认证；不自动打开 | 16MP/8192 边界与超限、GIF 帧数/累计像素、声明长度与实际不符、超大/零字节、并发上传/解码；失败分母与资源记录 |
| 上传部分写入/取消/崩溃 | staging→validate→copy→DB ready；失败/取消清理；上传行 TTL GC；finalize 条件更新；无 ready 但无对象 | 客户端中途取消、断网、服务重启、MinIO 故障、DB 更新失败；GC 后无 ready/孤儿；真实 MinIO 验证对象一致性 |
| 引用竞态/越权发送 | reserve 事务外、锁文件行、校验 owner/用途/已认证业务断言、版本；确认/释放版本守卫；GC 不删预留/引用 | 并发 reserve/GC、重复/乱序/旧版本事件、缺失预留、同键消息重试、伪造 reserve 请求、非 owner attachment、收藏资格负向；带真实 PG 事务 |
| GC 误删/对象/DB 不一致 | 有引用/预留不删；宽限；先对象后 DB；删除幂等；缺失对象告警不伪造；对账限定 prefix；不因 last_access 删除 | 未绑定/释放/上传超时、GC 与预留并发、两个 worker、对象删除失败/重启、DB 行 ready 对象缺失、多出对象、权限低 |
| SQL/数据库边界 | 无跨库；runtime 只 Files DML；参数化；无 FK；PK/CHECK；事务短；无网络事务 | schema_contract 角色/无 FK/PK/CHECK；越库连接拒绝；SQL 注入/非法 ID/未知参数；查询锁/孤儿检查 |
| 凭据泄漏 | 错误/日志固定 code；不打印 token/secret/DSN/MinIO 凭据/grant；配置校验；最小环境分配 | 真实日志/错误抓取检查敏感值不出现；配置缺失/非法/重复/越权启动失败；秘密文件不提交 |
| 浏览器/Electron 渲染与下载 | 字节不经 JSON；只有安全位图可 inline；其他 attachment/nosniff/CSP；Main 持 token/grant，renderer 不持；不提供任意 URL IPC；不自动打开不可信文件；下载保存需用户交互 | 真实 Electron 打包应用（普通 ACL 临时路径，保持 sandbox）：token 不可读、无任意 URL、CSP 未降级、文件预览/下载/取消/账号切换/撤销后的页面行为；Node HTTP 边界；恶意类型不渲染 |
| 服务可用性与失败语义 | Files 故障只影响文件；文本聊天继续；授权/读失败 fail-closed；无自动回退授权；重试边界明确 | 真实停止 Identity/MinIO/PG/NATS/worker 及重启；真实 503/恢复；客户端重试语义；不得用 mock/静默成功 |

### 7.2 必须覆盖的真实测试矩阵（验收计划输入；尚未执行）

1. **迁移/schema/角色：** fresh DB 迁移、重复迁移；FK 数为 0；PK/CHECK/索引；Files runtime 不能 DDL/TEMP/跨库；migrator 权限最小；数据库 URL/角色 metadata 错误安全失败；`_sqlx_migrations` 计数；无修改历史 0001。
2. **真实 MinIO + HTTP 字节流：** 1KiB/1MiB/10MiB 与 0/上限/上限+1；真实上传→下载 SHA-256 一致；Range/ETag/If-None-Match/If-Range 的 200/206/304/416；缩略图存在/尺寸/格式/安全头；真实取消、慢客户端、连接断开；MinIO 故障/错误凭据/网络阻断与恢复；重启后对象/DB 一致性；上传响应丢失后重试产生新 ID 的清理。
3. **授权负向：** 无 token/伪造 token/会话撤销；owner 未绑定预览 vs 绑定后无 grant（含 owner 无永久豁免）；跨账号 file_id；伪造/过期/错误 user/file/session/aud 的 grant；等待/超过 30s 的旧 grant；新 grant 在消息撤回/成员移除/群解散/消息撤回/收藏取消后立即拒绝；伪造 purpose 的 grant；被移除、重入 join_seq、撤回、解散、删除好友、头像替换、收藏取消；向 Files 直传伪造 context/grant 在 JSON 中的绕过；所有拒绝不读 MinIO。
4. **发送/引用契约（与真实 Collaboration/NATS/Outbox）：** 文件消息发送前 reserve 成功/失败/超时；image/file 仅 owner、sticker owner/当前收藏；每条文件类消息恰好一个 file_id；预留后 GC 不删；同 client_msg_id 重试返回原 ACK 不新建；同键不同 file_id 409；确认事件/撤回释放/版本乱序/重复/投递延迟；Outbox `schema_version=2`、新 event_type/subject、`aggregate_type=user` 收藏事件；Router 不消费文件 stream；消息撤回后新 grant 拒绝、对象按引用/收藏留存；收藏保存/取消/跨端 grant；房间头像后续同房作用域/事件；大房间 scope release 批处理；事件丢失/重启/对账接口恢复；绝不把完整消息内容发布给 Files。 
5. **GC/对账/故障：** 未绑定超时、释放后的宽限、上传中断、finalize 中断、删除中断/重启、对象缺失/多余、两个 worker/锁竞争、与 reserve 并发、预留未确认超过阈值后核验失败不误删、核验接口不可用/超时；真实 PG 行锁/可见证据；不删收藏引用/不因解散删收藏。
6. **字节/元数据性能：** 1/5/10 并发档，每档每接口 ≥1000 有效样本；JSON P99、SQL P99、EXPLAIN 原始证据、字节传输首字节/吞吐/取消/失败；在 seed 重建后复验；不把单次/小数据/缓存命中当门槛。环境、硬件、版本、seed hash、原始 JSONL 保存。 
7. **Node/HTTP/Electron 边界：** Node 真实 Files HTTP 预算/取消/重试/错误；Electron 真实打包应用加载真实 Files 图片/文件，Main/Preload token 边界、CSP/sandbox/contextIsolation、无任意 URL IPC、下载保存确认、账号切换清理、文件不可用状态、恶意类型不自动打开；真实后端全链路（Identity/Collaboration/NATS/MinIO/Files）。
8. **无 mock 声明：** 上述测试依赖真实 PG/MinIO/Identity/Collaboration/NATS/Electron；仅在受控测试边界做进程停止/错误配置/时间参数等故障注入，不用内存替身/固定成功/伪造 grant 作为验收证据；lazy mock 只允许纯函数分支（如 grant 解析单元测试），不能替代集成证据。缺依赖时失败并记录 blocked。

### 7.3 浏览器预览、CSP 与附件策略

- Files 的策略是“安全位图可 inline、其他一律 attachment + nosniff + CSP + no-store”。**客户端不得展示任何来自不可信 URL/HTML 的内容**；renderer 不把文件名/注释/文件内容当 HTML 注入（无 `dangerouslySetInnerHTML`、旧 Vue 的 contenteditable 插入/外链 DiceBear 等不得迁移）。 
- Renderer 当前 CSP `img-src 'self' data:`（`syncwave-web/electron/main.ts:534`）不允许直接加载 Files HTTP 图片；**不能**为图省事把 CSP 放宽到任意 localhost/Internet。必须由 Web/Electron owner 设计一条受控通道：
  - 选项 A：Main 用受控 IPC 获取（由 Main 调 Collaboration 取 grant、Files 取字节），向 renderer 提供有限显示数据（如可控 blob/受控数据）；CSP 仅按审核结果调整；
  - 选项 B：Main 注册受控自定义 protocol/scheme，仅按 file_id/允许列表映射，Main 完成鉴权并流式返回；CSP 仅允许该 scheme；
  - 两者都必须拒绝任意 URL/路径/方法，token/grant 不进 renderer，禁止把文件字节塞进消息/WS/普通业务 JSON。
- 下载/打开：Main 使用系统保存/打开对话框并需用户确认；`Content-Disposition: attachment` + 不自动打开不可信类型；不在 renderer 导航到文件 URL；不把 `file://` 或任意外部 URL 交给 shell.openExternal。是否允许打开取决于产品/安全策略，本轮不做病毒扫描，需明确提示用户；渲染层不得自行推断“安全”。 
- 请求校验：Main IPC 仅接受窄参数（file_id、上下文、用户手势/选择器结果），对 renderer 输入做 schema/长度/ID 校验；不提供任意 URL fetch 代理；跨账号切换清除授权状态/临时对象；Preload 暴露最小 API；`contextIsolation`、`sandbox`、`nodeIntegration:false`、`webSecurity`、navigation/app window/permission 设置不可降级（现有 S1 安全基线）。 
- 字节不通过 JSON：除 metadata（无字节）接口外，文件/缩略图字节仅走 `content`/`thumbnail` 的二进制流；不提供 base64/JSON 包装下载；不把对象存储 URL 放进消息/WS。 

### 7.4 证据与不可声称项

- 证据目录沿用计划 `docs/engineering/evidence/wechat-im-parity/<wave>/<attempt>/`；实现阶段必须绑定最终 revision/工作树指纹/依赖版本/环境/seed hash/命令退出码/原始数据。未执行的项目写 `blocked`/未验证，不能以本设计、构建成功或 mock 代替。最终独立验收由未参与实现的新 Agent 按验收标准执行；`passed` 不自动授权提交/推送/归档/生产部署。 
- 当前**没有** Files 实现、真实 MinIO 链路、SQL EXPLAIN、P99、字节吞吐、Electron 文件测试或独立验收；本文不声称任何测试通过。旧 Identity/Collaboration/Realtime 证据不覆盖 Files。

---

## 8. 迁移、实现顺序与依赖

1. **Lead 已裁决（2026-12-16）**：读授权 grant/不回调/TTL 30s；引用登记（预生成 message_id + reserve + 专用 file-reference Outbox 事件 + 独立 stream/consumer；`schema_version=2`；`aggregate_type` 加 `user`）；消息类型/单文件契约/协议版本（WS v3、sync v3/v4）；群解散 scope 释放、成员移除不释放、收藏保留；`favorite_version`/`removed_at`；owner 无永久豁免；平台前置、两张表与 GC 方案。把这些写进 OpenSpec proposal/design/spec/tasks 与验收计划后冻结。**仍待 lead 最终冻结/实查**：具体字节/像素/帧/缩略图数值与取舍、端口/资源名/实例号、依赖/许可批准、发布默认值与 §9 中未决项；实现前不得自行决定这些项。
2. **平台/基础设施前置**（先于 Files 代码运行与验收）：workspace 添加 crate；`Service::Files`/端口/config/migrate URL/健康探针；DB `syncwave_files` + runtime/migrator + provisioning；MinIO compose/卷/端口/服务用户/bucket；NATS Files 引用 stream/consumer/DLQ/ACL/setup；新环境变量/示例（不写秘密）；保留既有服务/联合测试回归。
3. **Identity 前置**：Files caller token/allowlist（仅 sessions verify）；配置/权限负向测试；不新增用户资料表。
4. **Collaboration 前置（按 Wave/切片）**：发送路径预生成 message ID + Files reserve 调用 + 本地事务最小文件确认事件（`schema_version=2`、message aggregate）；消息 content_type/JSON（`text/plain|image|file|sticker`、单 file_id）+ 撤回捕获 file IDs + 幂等重试不调用 Files；读 grant 签发接口与 HMAC 密钥（不回调；TTL≤30s；message/收藏/头像 purpose）；独立 Files 引用事件发布（新增 event_type/subject、aggregate_type 加 `user`）与 Files 内部核验接口；收藏 `favorite_version`/`removed_at` 与 reserve/confirm/release、同步 v4；群头像 `avatar_file_id`/profile_version 后续接入；全部查询/索引/EXPLAIN、WS v3/sync v3 由 Collaboration/Realtime/Web 规划；**不得实现 Files 消费消息事件/授权回调**。
5. **Files Wave 3 实现建议顺序**：(a) `0001_files_init.sql` + 角色/迁移/schema 测试；(b) config/健康/MinIO adapter + 上传承载/失败清理；(c) metadata/content/thumbnail + Range/ETag/安全头 + 认证/grant；(d) reserve + 引用存储 + 事件消费者 + 版本/幂等/对账；(e) GC/对象对账；(f) 真实测试/seed/EXPLAIN/P99/字节测量；每个切片都要有真实依赖验证，不以占位接口/假数据推进。
6. **依赖的切片**：Files 服务自身可先以 message purpose + 消息引用交付图像/文件消息与发送前预留；`room_avatar` 必须等 G2/独立群头像 OpenSpec 增加字段与权限（不得提前存不可用 URL/字段）；`sticker_favorite`/收藏流程进入 Wave 4 的表情包切片，但 schema/代码是否预置 ref_type 枚举由 lead 按“无行为不预建”决定（若分阶段启用，增加 Files 新迁移修改 CHECK 并重新验证，不改 0001）。 
7. **客户端联调**：新 content_type 的 HTTP/WS protocol v3/同步 v3/待发/渲染解析一起改；Electron Main 受控上传/下载/grant 获取；CSP 安全方案先设计/审核。HTTP 能发送但实时丢帧、或能预览但无法撤权、或新 grant 未在撤权后立即拒绝均不算完成；实际文件可用性/授权负向与普通消息回归一起验收。
8. **无 FK/现有引擎依赖**：Files 库从出生无 FK；项目无外键基线（`im-no-foreign-keys`，Identity/Collaboration 的 `0002_remove_foreign_keys.sql` 已实现并自测，独立复核待最终统一进行）已完成至 FK=0；Files 不依赖该改动，也不得重新引入任何 FK、跨库查询或共享表。Outbox/Inbox/DLQ/durable consumer 在 Files 上有真实职责的实现并测试（引用事件消费者），不建空框架。 
9. **兼容/回滚**：Files 为新服务；消息新 content_type/协议版本需协作式滚动（旧客户端/服务如何 reset/拒绝由 lead 冻结）；不能只回滚 Files 二进制或只改 HTTP 而让 WS/sync 继续丢新类型。Files 数据无破坏性 downgrade；若回滚到无 Files 的服务版本，文件消息不可用/应被门禁阻止而不是静默降级为假数据。生产部署/备份/恢复/多实例/版本升级不在本轮；未来若做用户/账户硬删除，Files 需新的引用清理契约（当前无级联，不能依赖 FK）。 
10. **验收与证据**：实现后每个 Wave 按计划做真实 PostgreSQL/Redis/NATS/MinIO/Electron 测试、权限/故障/重启/GC/性能与独立验收；不接受用本设计或候选值代替证据。

---

## 9. 未决问题、已裁决项与备选方案（截至 2026-12-16 lead 裁决后）

> 本表已按 lead 2026-12-16 裁决更新：标记“已裁决/已接受”的项按 §0.4/§9.1 执行；仍标记“待冻结/待批准/待实查”的项在实现前需 lead 最终决定。被否决的备选不再作为实现路线。

| # | 状态/问题 | 本文建议或裁决 | 备选/影响 |
| --- | --- | --- | --- |
| 1 | 已裁决：读授权机制/TTL/密钥形态 | **Lead：短时 HMAC grant（Collaboration 签发，绑定 user/session/file/purpose/expiry；Files 本地验证，不回调）+ Identity 每请求验证；TTL 暂冻结 30s；Ed25519/回调不采用**。 | 撤回/移除/解散/消息撤回/取消收藏后新 grant 立即拒绝；旧 grant≤30s；已开始流不可收回。编码/密钥轮换细节由实现冻结。 |
| 2 | 已裁决：发送路径预生成 message ID | **Lead 已采用**：reserve 使用真实 message_id 作为 `ref_id`/版本 1；同键重试先查既有消息，命中不调用 Files。 | 备选（临时 reservation token/额外映射）不采用。 |
| 3 | 已裁决：`ref_version` 来源/语义 | 消息引用创建 1、撤回用 message.version；头像用 profile_version；收藏用 Collaboration DB sequence 的 `favorite_version`（单调；`removed_at` 保留版本）。 | 收藏需按裁决实现版本/保留字段（§4.6/§9.1）；消息/头像沿用版本。 |
| 4 | 已裁决：`scope_id=room_id` 存入 Files 消息引用 | **Lead 接受**：仅用于群解散按范围释放（批量、不逐消息枚举）；不参与授权；不是文件元数据副本。 | 群解散释放 message refs、收藏引用保留；room avatar 后续同房作用域/事件；成员移除/删除好友不释放。 |
| 5 | 已裁决：上传者绑定后的读取权限 | **Lead：不保留上传者永久豁免；未绑定文件仅 owner 可预览，绑定后按 grant；保留 `files.bound_at`**。 | 上传者永久可读被否决。 |
| 6 | 裁决框架：收藏范围/撤回与收藏关系 | 收藏归 Collaboration；lead 已裁决收藏引用不因成员移除/群解散释放，收藏保存/取消走 reserve/confirm/release + `favorite_version`；Files 只校验安全位图与 owner/断言。 | 可保存来源（sticker 消息/普通图片等）的精确规则仍由 Collaboration 拥有并在其设计中冻结；消息撤回只释放 message refs，不删收藏（按当前收藏关系授权）。 |
| 7 | 待冻结：活动内容/SVG/HTML 策略与限额数值 | 候选：M1 拒绝 SVG/HTML/XHTML/XML/JS/CSS；通用附件 25MiB；表情/头像 5MiB；图像单边 8192/16MP/120 帧/累计 64MP；缩略图 320px PNG；空文件拒绝。 | **具体数值、缩略图取舍与是否允许某些附件仍需 lead 最终冻结**；这些不是已测量的生产值。 |
| 8 | 已裁决：消息 content_type、文件个数、元数据 inline | **Lead：`text/plain、image、file、sticker`；文件类消息恰好一个 file_id，规范紧凑 JSON；不 inline 文件元数据；元数据由客户端按需从 Files 取**。 | Files reserve 内部可保留 N 防滥用，但 M1 契约固定 1；多文件/元数据内联不采用。 |
| 9 | 已裁决：Files 引用事件流方案 | **Lead：预生成 message_id + reserve + 小专用 file-reference Outbox 事件 + 独立 Files stream/consumer/DLQ；schema_version=2；新增 event_type/subject；aggregate_type 加 `user`；Router 不订阅；不采用 Files 消费消息事件**。 | 单 collaboration stream/收窄 Router filter 备选不采用；需 platform/Collaboration 实现事件与 ACL。 |
| 10 | 已接受/残余：Event 丢失/对账深度 | Lead 接受“reserve 保护 + 未确认预留核验对账”；已确认引用的释放事件丢失仅造成容量保留（不造成越权/不影响读取）；协作方核验接口形状待 Collaboration 设计冻结。 | 全量、范围对账（生命周期完全最终收敛）不在已冻结范围；如要求需新增设计/迁移，不能假定已解决。 |
| 11 | 待 lead 实查冻结：服务/DB/MinIO/NATS 具体资源名、端口、实例号、环境变量 | lead 已接受平台前置与独立 Files stream 等分工；候选：`syncwave_files`、`syncwave_files_runtime`、`syncwave_files_migrator`、HTTP 17005、MinIO 19000/19001、bucket `syncwave-files`、stream/consumer/DLQ 名称见 §5；实例号由 lead 分配。 | 名称/端口需 lead 实查后冻结；共享 compose/init/ACL 文件和平台代码由 lead/platform 拥有；不得由 Files owner 擅改或占用其它项目端口/卷。 |
| 12 | 待 lead 批准：对象存储/图像依赖选型 | `aws-sdk-s3`/`aws-config` + 受限图像库为首选（有本地生产证据/安全可控）；不做原生库/CDN。 | `object_store` 更轻但需真实 MinIO 试验和本地证据；依赖体积/编译时间/许可需 lead 批准；若无法稳定生成缩略图格式则需改固定格式/库，属于契约变更。 |
| 13 | 部分已裁决/待冻结：缓存与撤权窗口 | lead 已冻结 **grant TTL=30s**，新 grant 在撤权事件后立即拒绝；已签 grant 最多 30s；已开始流不可收回。建议所有文件响应 `Cache-Control: private, no-store`、不共享缓存。 | 客户端缓存策略仍待冻结；不能以浏览器普通缓存绕过撤权；客户端缓存不得成为授权依据。 |
| 14 | 已定范围：配额/限流/病毒扫描/保留策略 | 本轮不做每用户配额、限流平台、病毒扫描、法律保留；lead 已裁决群解散释放 message refs、成员移除/删除好友不释放、收藏引用保留、room avatar 后续同房作用域/事件。 | 账号硬删除/法律保留等未来另立契约；无配额仍有容量滥用风险；大小/像素/帧/并发上限属于已要求的保护。 |
| 15 | 已接受/待 platform 实现：平台 readiness/健康契约与 Health JSON | lead 接受 Files Service/健康检查 MinIO；需要 required 的 object storage 检查（如 `object_storage`），共享 health 契约/桌面解析/测试由 platform 实现；Files 不伪造 ready。 | 具体平台 health API/共享契约修改仍待 platform；若改为 Files 自管健康需单独设计，不能静默假 ready。 |
| 16 | 已裁决方向/待后续变更：群头像归属/范围与迁移时点 | lead：群头像后置；后续独立变更加入 `rooms.avatar_file_id`/`profile_version`，同房作用域/事件处理、读 grant（不回调）；本设计给出 purpose/ref 接入设计；本轮不实现不可用字段/API。 | G2 Non-Goals 当前不含群头像；需修订 G2 或新 change；用户头像另案。 |
| 17 | 已接受/名称待冻结：Files 专用 token/Identity caller/数据库角色/服务调用边界 | lead 接受独立服务/库/角色、Identity Files caller、service token；Files 只可调 sessions/verify 及必要接口，不得复用其它 caller token/开放其它内部接口。 | 具体名称/实现由后续变更冻结；Files 不访问其它 DB；不得放开 Files 读其它 Identity 内部接口。 |
| 18 | Electron 字节通道/CSP 具体方案 | 由 Web/Electron owner 设计；Files 只要求 header grant、不暴露对象 URL、不把 token/grant 给 renderer、不通过 JSON 传字节、不能任意 URL IPC。 | 方案 A（Main IPC 提供受控显示数据）或 B（受控自定义 scheme）；CSP 不得放宽到任意 loopback/Internet；需真实打包 Electron 测试与 lead/安全审核。 |
| 19 | 已裁决：客户端 `/sync`/协议版本、旧客户端处理、消息内容类型 | lead：WS protocol v3、sync token v3（联系人/群）、v4（收藏）；旧客户端处理由 Collaboration/Realtime/Web 实现；Files 不加 `/sync` 页段、不内联元数据；消息类型/单文件见 row 8。 | 当前 Web parser 只认 text/plain（`protocol.ts:148`），必须同步升级；旧 v2 客户端不得静默丢帧；Files 不自行解析/升级消息帧。 |
| 20 | 待冻结（上传模型已接受）：无 Content-Length chunked / multipart | lead 接受服务端代理单请求流式、无预签名/分片/去重；M1 仍建议要求 Content-Length，缺 411；单文件 raw body。 | 若 Electron/客户端只能 chunked，需要重新设计并测试 SDK 流式/清理；目前未冻结。 |

### 9.1 Lead 裁决后的跨服务对齐（与并行 Collaboration 草案）

lead 2026-12-16 已就原跨服务冲突逐项裁决（总记录 §0.4）。**§9.1.1 为当前有效结论；§9.1.2 原冲突对照仅保留追溯，不再表示未决分歧。** 本文未修改 [collaboration-design.md](collaboration-design.md)；其 owner 需按裁决同步该文件与实现。

#### 9.1.1 Lead 裁决结果（2026-12-16；已采纳）

| # | 主题 | 并行草案原选择 | **Lead 裁决（采用）** | 需其他 owner 落实 |
| --- | --- | --- | --- | --- |
| 1 | 下载/预览授权 | §7.3：Files 每次回调 Collaboration `POST /internal/v1/files/authorize` | **采用 grant**：Collaboration 签发 HMAC-SHA256 grant（绑定 user/session/file/purpose/expiry），Files 本地验证并每请求经 Identity 验会话；**不回调**；TTL 暂冻结 30s；新 grant 在撤回/移除/解散/消息撤回/取消收藏后立即拒绝；旧 grant≤30s；已开始流不可收回。 | Collaboration 设计需删除/废弃回调授权（含 U10），实现 grant 签发接口与密钥；Files 不实现 `/internal/v1/files/authorize`。Collaboration 暂时不可用时已签 grant 最多 30s 内仍可读（安全窗口，lead 已接受）；新 grant 无法签发。 |
| 2 | 发送前保护与引用登记 | §7.2/§7.4：Files 验证+租约，Files 消费既有 `message.created`/`message.updated` 解析正文；不预生成 message ID、不新增事件 | **采用预生成 message_id + 事务外 reserve + 本地业务事务 + 最小专用 file-reference Outbox 事件 + 独立 Files stream/consumer**；不采用 Files 消费消息事件/解析正文；`schema_version` 保持 2；新增 event_type/subject 映射；`aggregate_type` 新增 `user`（收藏）；message/room scope/avatar 用现有 message/room aggregate；**Router 不订阅文件 stream**。 | Collaboration 需改发送路径、Outbox 类型映射/发布 ACL、`outbox_events.aggregate_type` 迁移；platform 建独立 stream/consumer/DLQ 并确认 Router 不订阅；Files 不接触消息正文。 |
| 3 | 成员离开/群解散引用释放 | §7.2.6：成员/解散保留消息引用，未来另定清理；授权即时拒绝 | **群解散释放该房间 message refs（`scope_id=room_id`，批量、不逐消息枚举）；room avatar 后续同房作用域/事件；收藏 refs 保留；成员退出/移除/删除好友不释放引用；授权拒绝由新 grant 即时判定**。接受 `scope_id` 作为生命周期 denormalized 定位字段（非元数据副本）。 | Collaboration 需在解散流程生成 scope release 事件并保留收藏/其他引用；不逐消息枚举；其设计需撤回旧的“解散保留引用”默认。 |
| 4 | 收藏版本与写入 | §3.4/§7.4：favorites 表无版本/墓碑；Files 同步保存/回收；Files 保存引用 | **采用 `favorite_version`（Collaboration DB sequence，单调；`removed_at` 保留版本）作为 Files `sticker_favorite` ref_version；收藏也用 reserve/confirm/release 事件**；事件 `aggregate_type=user, aggregate_id=user_id, aggregate_version=favorite_version`；取消不依赖 Files 回收才拒新 grant。 | Collaboration 需增 `favorite_version`/`removed_at` 字段与迁移、改为 reserve/confirm/release 流程；其当前无版本/同步保存草案必须修订；Files 不建收藏表。 |
| 5 | 收藏发送/读资格 | §7.4：发送/下载由 Files 回查当前收藏或使用文件保存引用 | **采用 grant/预检归属**：Collaboration 在发送 reserve 时验证当前活跃收藏并传 use_basis，在签发读 grant 时验证当前收藏；Files 只验证自身 file 事实/签名，不用 ref 表替代业务授权；取消收藏后新 grant 立即拒绝。 | Collaboration 需在发送预检与 grant 签发处实现当前收藏校验；Files 不实现收藏回调；双方不能出现“发送看 Files 旧引用、读取看 Collaboration”的不对称。 |
| 6 | 消息内容类型/协议 | §4.5：`text/plain/image/file/sticker`，恰一个 file_id 规范 JSON；WS v3、sync v3/v4 | **lead 采纳同一契约**：文件类消息恰好一个 file_id；image/file reserve 需 owner；sticker reserve 允许 owner 或当前活跃收藏；WS protocol v3；sync token v3（联系人/群）、v4（收藏）；Files 不加 `/sync`。 | 双方均需按 v3/v4 实现；Files reserve 内部可保留 N 防滥用但 M1 契约固定 1；Web parser/待发同步升级，旧 v2 明确 reset。 |
| 7 | 群头像 | §3.2/§4.3：后置，不预留字段，后续走 Files 授权回调 | **后置；后续独立变更，room avatar refs 同房作用域/事件，读 grant（不回调）**；Files 提供 purpose/ref 设计，不提前实现。 | Collaboration 群头像变更需按裁决实现 grant 与同房作用域释放；不得使用回调；本轮不实现。 |
| 8 | 读授权依赖/可用性 | §7.3/§7.5：Files 每次读依赖 Collaboration 回调，回调失败 fail-closed | **Files 不回调**；已签 grant 30s 内可读（安全窗口），过期或撤权后新 grant 拒绝；Identity 会话每请求校验；Collaboration 故障不影响已签 grant 的读路径，但新 grant 无法签发。 | Collaboration 设计需更新 §7.3/§7.5 与 U10；验收需分别覆盖新 grant 拒绝、旧 grant 30s 窗口、流已开始不可收回、Identity 故障 503。 |

**裁决后必须同步的事项：**

- **Collaboration owner**：修订其并行草案——删除 Files 读回调/保存引用授权路径（§7.3/§7.4、U10 改 grant）；改为预生成 message ID + reserve + 本地事务 + 确认/释放事件；favorites 表加 `favorite_version`/`removed_at` 并改 reserve/confirm/release；Outbox 事件类型/subject 映射、`aggregate_type` CHECK 加 `user`、schema_version 保持 2；解散 scope release；消息类型/单文件/WS v3/sync v3、v4；room avatar 后置按同房作用域/事件；不得再规划 Files 消费 `message.created`/`message.updated` 或授权回调。 
- **platform/lead/Identity**：按 §0.2 清单实现独立 Files 服务/库/角色、Service/Files 健康检查（MinIO）、Identity Files caller、独立 Files 引用 stream/consumer/DLQ、outbox 发布 ACL、MinIO provisioning；端口/资源名由 lead 实查后冻结；Realtime Router 不订阅文件 stream。 
- **lead**：最终冻结具体大小/像素/帧/缩略图数值、依赖选型与许可、资源名/端口/实例号和 §9 其他待冻结项；本 Files 草案不代替 OpenSpec/验收计划。 
- **Files owner**：按 §0.4 与 §9.1.1 更新设计（本节即记录）；不实现代码/配置/OpenSpec，不修改 collaboration-design.md。 

#### 9.1.2 历史冲突对照（原文，已被 9.1.1 取代）

**历史记录（裁决前原文，已由 §9.1.1 取代）：** 本文写作时工作区已有并行的 [collaboration-design.md](collaboration-design.md)（不是本 Files owner 的文件，本文未修改它）。两份草案在所有权上对齐：集合/收藏关系归 Collaboration、文件/对象/引用归 Files、不复制文件元数据、消息只存 file_id、群头像后置。当时下列跨服务契约是**不同选择**；它们不能各按各的施工；该冲突已由 lead 于 2026-12-16 按 §9.1.1 裁决，下列仅作追溯：

| # | 主题 | 并行 Collaboration 草案（定位） | 本文 Files 草案 | 裁决所需/影响 |
| --- | --- | --- | --- | --- |
| 1 | **下载/预览授权** | §7.3：Files 每次返回元数据/字节/缩略图前，**实时回调** Collaboration 内部 `POST /internal/v1/files/authorize`（候选），按 message/favorite/room_avatar 上下文判定；fail-closed；不缓存。 | §3.5：**Collaboration 签发短时 grant，Files 本地验证，不回调**（按技术架构 97,165）；Identity 仍逐请求验证。 | **最大安全/架构分歧。** 回调方案撤销即时、授权逻辑集中在 Collaboration，但每次下载/预览增加跨服务依赖/RTT 且违背技术架构“不回调业务服务”；grant 方案符合技术架构、Files 读路径解耦、支持收藏/消息统一，但存在 grant TTL 内的撤权窗口（需冻结 TTL 并接受）。若选回调，需新增 Collaboration 内部接口、Files 的 Collaboration 客户端/token/超时 fail-closed/可用性测试；若选 grant，需新增签发接口与密钥。不能混用两种授权而不说明。 |
| 2 | **发送前保护与引用登记** | §7.2.2/7.2.4：事务外 Files 验证 + “刷新一个验证租约或等价保护”；Files 作为持久消费者读取既有 `message.created`/`message.updated`（现有 stream，不新增事件类型、不预生成 message ID），解析冻结 content 的 file_id 后插入引用；如需显式 file_ids 由 lead 决定。 | §4.2/4.4：发送前预生成 message_id 并调用 Files reserve 创建**持久预留引用**（版本 1），提交后专用最小 `file.reference.confirmed` 事件确认；撤回用专用 `released` 事件。 | 若选 Collaboration 方案：Files 需要读取/解析所有 message 事件内容（**包含文本消息正文**）才能找到文件引用，且确认/撤回在乱序事件下需额外版本/重放处理；引用从 message.created 创建（非预留实体），需要按 `(ref_type,ref_id)` 索引；Router 不会被新事件影响但 Files 数据最小化削弱。若选 Files 方案：Collaboration 要改发送顺序（预生成 ID/外部调用）、新增 Outbox 事件类型/发布配置；同时因 Router 过滤 `events.collaboration.>`，新事件需独立 stream/收窄 Router filter（§4.4）。**lead 必须选一条并让另一 owner 改设计，不得“Files 预留 + 只消费 message.created”半套。** |
| 3 | **成员离开/群解散的引用释放** | §7.2.6：成员退出/移除/群解散**不删除消息历史**，Files 保留消息引用（可保留）；是否未来释放/保留期由 Files/lead 另定；授权 fail-closed 即时拒绝。 | §4.5/§6.3：成员移除/删除好友不释放引用（授权拒绝），但**群解散**由 Collaboration 发 `scope.released` 释放该房间消息引用并回收房间头像，收藏引用保留；否则大量无用文件永不回收。 | 需 lead 冻结产品/保留策略：若解散房间历史保留/审计，可保留引用但必须定义保留期与清理；若按 Phase 1 任务要求清理，则 Collaboration 需要解散事件或 Files reserve/scope 定位（本文的 `scope_id`），且解散时不逐消息枚举。两种语义不能同时默认为“已清理”。 |
| 4 | **收藏引用的版本与写入协议** | §3.4/§7.4：`user_sticker_favorites(user_id,file_id,saved_at)`（复合 PK、无版本/无墓碑）；收藏保存先验证来源，再**同步调用 Files 保存/授权引用**，本地事务插收藏；删除本地后尽力调 Files 回收；Files 保存引用只做保护/定位。 | §2.2/§4.6：`sticker_favorite` ref 需要**单调 `ref_version`** 才能安全处理确认/释放乱序；收藏流程走“验证资格 → Files reserve → 本地收藏事务 + 确认/释放”的事件模型（或统一为同步 API 但保留版本）。 | `user_sticker_favorites` 没有版本列时，Files 无法防止“旧取消/释放晚到删掉重新收藏的新引用”。可选解法：以 `saved_at` 的单调值（微秒/由 Collaboration 保证递增）作为 Files `ref_version`，或由 Collaboration 加收藏操作版本/序列（迁移）；同时必须统一“同步保存 API”还是“预留+事件”的写入协议，否则 Files 的 GC 保护/资料同步会出现时序缺口。另：收藏取消后发送/下载的资格必须以**当前 Collaboration 收藏行**为准，Files 保存引用本身不能变成永久授权。 |
| 5 | **收藏发送/读的资格由谁验证** | §7.4：基于收藏的 sticker 发送前验证必须确认 Collaboration 当前收藏行（不能只看 Files 保存引用）；下载同理受 §7.3 回调。 | §3.2/§3.5：文件上传/使用/读取的**收藏资格由 Collaboration 验证并签发**；Files 仅接受受认证内部调用里的 `use_basis=favorite` 断言，或验证读 grant；Files 的生命周期引用不参与授权。 | 两者目标一致（不能凭 Files 过期保存引用放行），但实现路径不同：本文把“资格判定”归 Collaboration 后由 Files 验证结果；并行草案让 Files 在发送/读取时回查 Collaboration。若选 grant 方案，Collaboration 的发送预检/读 grant 签发承担该职责；若选回调，Files 需对收藏发送和读取都回查并 fail-closed。不能出现“发送看 Files 保存引用、读取看 Collaboration”的不对称。 |
| 6 | **消息内容类型/协议** | §4.5：冻结 `text/plain/image/file/sticker` 四种；image/file/sticker content 只能是恰含 `file_id` 的规范 JSON，一条消息一个文件；WebSocket v3、sync token v3/v4。 | §4.8：Files 不定义 content_type，支持 message 引用 1..N（建议 ≤8）与上述单文件形状兼容；不新增 `/sync` 页段；元数据不进消息。 | 基本兼容：若 lead 采用并行草案的单文件规则，Files reserve 的 message items 限制为 1（但 API 保留边界即可）；两者都必须由 Collaboration/Realtime/Web 统一完成协议 v3 与旧客户端处理；Files 不自行升级/解析消息帧。 |
| 7 | **群头像** | §3.2/§4.3：群头像继续后置，不预留 `avatar_file_id`；Files 可用后独立迁移，**走 Files 授权回调**。 | §4.7：同样后置；给出 `purpose=room_avatar`/`room_avatar` ref 的接入设计；读授权用 Collaboration 签发 grant（或按裁决 1 的回调）。 | 时点一致；实现时必须与裁决 1 的授权机制一致，不能头像用回调/消息用 grant 而没有统一风险说明。 |
| 8 | **Files 的读授权依赖/可用性** | §7.3/§7.5：Files 授权回调失败/超时 → fail-closed；Files 成为每次元数据/字节读取的 Collaboration 依赖。 | §3.5/§0.1：读路径用短时 grant，Collaboration 暂不可用时已有 grant 在 TTL 内仍可读（安全窗口），Files 不每次回调；授权/签发端没有缓存的长期授权。 | 这是可用性与撤权窗口的直接取舍；需写入验收与用户可感知行为。lead 应同时冻结 TTL/缓存/重试/失效语义。 |

**历史记录（原裁决建议，已由 lead 裁决，不再适用）：** 若 lead 接受技术架构“业务 owner 签发、Files 验证、不回调”的既定原则，采用本文 §3.5 的短时 grant（并冻结 TTL/即时撤权窗口）；若更看重逐请求即时撤权，则采用并行草案的每次回调并在技术架构中修订该条，同时移除 Files grant 机制（不保留两套）。引用生命周期必须与发送/收藏流程成对选择：推荐本文的“预生成 message_id + reserve 预留 + 最小专用事件/独立 stream”，因为它不把全部消息正文交给 Files、且避免确认/释放乱序；若采用并行草案“Files 消费既有 message 事件”，则须接受 Files 能看到消息正文、补充 `(ref_type,ref_id)` 索引与乱序/召回释放规则，并放弃本文的独立 stream/Router 论证（该论证只适用于新增事件）。收藏必须明确版本/写入协议与“当前资格”来源；解散清理需冻结保留策略。**在 lead 裁决前，跨服务实现应保持在设计阶段，不能同时按两套契约落代码。**

---

## 10. 证据索引与已读基线

### 10.1 研究/现有代码证据（只读引用，不是本轮新证据）

- 服务边界与当前占位：[services/files/README.md](../../../../syncwave-rust/services/files/README.md), [syncwave-rust/Cargo.toml](../../../../syncwave-rust/Cargo.toml), [platform id.rs:103-114](../../../../syncwave-rust/crates/platform/src/id.rs), [platform config.rs:10-59](../../../../syncwave-rust/crates/platform/src/config.rs), [platform health.rs:243-269](../../../../syncwave-rust/crates/platform/src/health.rs).
- 既有认证/服务模式：[Identity http.rs:72-168,596-613](../../../../syncwave-rust/services/identity/src/http.rs)、[Identity config tokens](../../../../syncwave-rust/services/identity/src/config.rs)、[Collaboration http.rs:80-181](../../../../syncwave-rust/services/collaboration/src/http.rs)、[Collaboration service.rs:1249-1369](../../../../syncwave-rust/services/collaboration/src/service.rs)、[Collaboration outbox.rs:201-213,374-383](../../../../syncwave-rust/services/collaboration/src/outbox.rs)、[Collaboration recall update](../../../../syncwave-rust/services/collaboration/src/service.rs).
- 同步/实时约束：`events.collaboration.>` Router filter 与 poison 行为见 [nats_p1_setup.rs:42-90](../../../../syncwave-rust/crates/platform/examples/nats_p1_setup.rs)、[realtime router.rs:81-109,382-409](../../../../syncwave-rust/services/realtime/src/router.rs)、[nats.conf:5-18](../../../../syncwave-rust/deploy/compose/nats.conf)；Web 仅接受 `text/plain` 的解析见 [protocol.ts](../../../../syncwave-web/src/shared/realtime/protocol.ts)；P1 sync/WS 版本/旧证据见 README。
- 现有 compose/PG 角色配置：[docker-compose.dev.yml](../../../../syncwave-rust/deploy/compose/docker-compose.dev.yml)、[postgres-init.sql](../../../../syncwave-rust/deploy/compose/postgres-init.sql)、[provision-p1-roles.sql](../../../../syncwave-rust/deploy/compose/provision-p1-roles.sql)、[development.env.example](../../../../syncwave-rust/deploy/config/development.env.example)。当前没有 MinIO compose；这一点已由研究 04/08 指出。
- 调研 briefs：[04-files-media.md](../research/04-files-media.md)（§2.1/2.2 采用拒绝、§3 表证据、§4 上传模式、§5 下载授权、§6 清理、§7 缩略图/头像、§8 内容安全、§9 最小方案、§11 未决问题）；[05-stickers-emoji.md](../research/05-stickers-emoji.md)（§0.2 最小范围、§4.2/6.9 收藏/文件引用、§5 未决）；[07-schema-perf.md](../research/07-schema-perf.md)（§3 schema/FK/查询审计、§4 无 FK 迁移、§5 种子/EXPLAIN/P99/门禁、§6 风险）；[08-environment-notes.md](../research/08-environment-notes.md)（Electron 真实运行方式）。 
- 使用的代码 commit 与路径见 §2.4 首段及研究 brief；引用行号对应 research 记录的固定 commit，不把文档/README 当实现证据。

### 10.2 本文明确未产生的证据

- 无 Files 包/迁移/二进制/接口/表/依赖/Compose/MinIO 配置；无任何运行日志、HTTP 样本、EXPLAIN JSON、P99、字节吞吐、故障注入、Electron 截图或独立验收。
- 未启动/停止/修改任何容器、卷、数据库、NATS、Redis 或 MinIO；未提交/推送/归档；未修改 OpenSpec/tasks/AGENTS/README/他人文件。
- 所有“候选/建议/预期”在 lead 冻结并进入实现、真实测试与独立验收前均不构成完成或通过声明。
