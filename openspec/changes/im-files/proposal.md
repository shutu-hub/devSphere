# Proposal

## Why

Syncwave 已有真实的身份认证、房间/成员/消息、Outbox/Realtime 与同步恢复链路，但 `services/files` 仍是边界占位：用户不能发送或接收真实的图片/文件/表情消息，也没有受控的文件上传/下载授权、引用生命周期、对象清理或群头像。按 [微信式基础 IM 执行计划](../../../docs/refactor/wechat-im-parity-plan.md)、[调研 04/05/07](../../../docs/refactor/wechat-im-parity/research/04-files-media.md)、[Lead 裁决](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md) 与 [Files 设计草案](../../../docs/refactor/wechat-im-parity/design-drafts/files-design.md)，本轮需要建立真实的 Files 新服务、真实 MinIO 与受控的文件读取授权，并让文件类消息和群头像真正进入现有聊天与群资料流程。

文件/图片/表情是用户点名的微信式基础 IM 核心能力，不能以假 URL、内存替身、mock 对象存储或“ID 不可猜即可下载”交付。本变更依赖先完成的 G2 联系人/群切片（房间/成员语义、sync token v3、`profile_version` 等）与会话置顶切片（迁移 `0005`），但不复制或重写 G2/置顶内容；G2 仍由原 change 实现，收藏关系、收藏 UI 与收藏同步 v4 由后续 `im-stickers` 变更交付。

## What Changes

- **Files 新服务与真实对象存储**：新增 `syncwave-files` crate（`files-server`、`files-worker`、`files-migrate`）、独立数据库 `syncwave_files`（迁移从 `0001` 起）、runtime/migrator 角色、私有 MinIO bucket 与真实对象布局；文件元数据、对象字节/缩略图、上传/下载代理、file grant 验证、`file_references` 预留/确认/释放/对账和 GC 均可真实运行。
- **平台/部署前置**：新增 `Service::Files`（本地 127.0.0.1:17005）、Files 数据库/角色 provisioning、真实 MinIO（本地 127.0.0.1:29000/29001，固定 `minio/minio:RELEASE.2025-07-23T15-54-02Z@sha256:d249d1fb6966de4d8ad26c04754b545205ff15a62e4fd19ebd0f26fa5baacbc0`，不使用其它项目的 19000/19001）、独立 Files 引用 NATS stream/consumer/DLQ 与 outbox 发布 ACL；Identity 增加 Files 内部 caller（仅会话验证）；Files 服务就绪必须真实探测 PostgreSQL 与 MinIO。
- **文件上传/读取与授权**：服务端代理的单请求流式上传（必需 `Content-Length`、无预签名直传/分片/内容去重）、服务端类型嗅探与安全位图解码、有界缩略图、私有对象存储；客户端经 Files 读取元数据/字节/缩略图。已绑定文件读取必须由 Collaboration 当前事实签发 30s TTL 的 HMAC file grant，Files 本地验证并每次经 Identity 验证用户会话，**不回调 Collaboration**；未绑定文件只允许上传 owner 预览，绑定后不保留上传者永久豁免。file grant 不进入 URL、消息或 renderer。
- **文件类消息与同步/实时契约**：`text/plain` 保持；新增 `image`/`file`/`sticker` 消息，**每条文件类消息恰好一个 file_id**，`content` 只能是规范紧凑 JSON `{"file_id":"<十进制雪花>"}`，不保存文件名/MIME/尺寸/URL/元数据。Collaboration 发送新键文件消息时预生成 message_id、事务外调用 Files reserve、本地事务复验并写消息与最小 `file.reference.confirmed` Outbox 事件（同事务）；撤回时释放 message 引用；群解散用该房间 scope 释放 message 与 room_avatar 引用；成员移除/好友删除不释放引用，授权拒绝由新 grant 判定。新增独立 Files 引用 events/stream/consumer/DLQ，Router 不订阅、不产生文件字节事件。
- **WS protocol v2→v3（BREAKING）**：启用新消息内容类型的同一发布窗口，所有 WS 帧升级为 version=3；Gateway 在升级前以 `Sec-WebSocket-Protocol: syncwave.ws.v3` 强制协商，缺失/错误返回 HTTP 400 `unsupported_protocol` 且不消费票据/不写租约；旧 v2 客户端被明确拒绝，不静默丢帧；Router/Gateway 同版本发布。sync token 仍为 G2 的 v3，本变更不新增 `/sync` 页段、不升 v4；既有 HTTP `/sync` 不新增版本 gate，旧 HTTP 客户端风险与同窗口升级要求如实记录。
- **群头像**：在 G2 `0004` 与 pin `0005` 之后追加 Collaboration 迁移 `0006_room_avatar.sql`（仅 `rooms.avatar_file_id bigint NULL`、无 FK/无元数据/无索引，direct 房间为空）；扩展群资料 PATCH 与 `profile_version` 守卫，owner/admin 只能绑定自己经 Files 上传的 `room_avatar` 安全位图；Files reserve/确认/释放、当前成员 room_avatar grant、替换/清空/解散释放；房间摘要/详情/`/sync` 只返回 file ID。Web/G2 UI 合同增补群头像显示、owner/admin 上传/替换/移除、失败与无权限状态（由 Web owner 后续实现，本变更完整定义）。
- **Web/Electron**：新增窄 `files` IPC 与 Main 文件运行时：renderer 不持 access/refresh token、file grant、对象 URL、bucket/key 或本机路径；Main 原生选择文件并代理上传，按每次操作向 Collaboration 取 grant、访问 Files、向 renderer 仅返回受控安全位图字节或执行保存；CSP 仅按审核增加受控图片源（如 `blob:`），不放开任意网络/URL。文件/图片/表情消息、自有图片上传为 sticker 并发送、下载/预览、群头像等 UI 状态全部真实；本变更不提供“我的表情”收藏页、收藏操作或最近使用 UI。
- **测试/性能/证据**：真实 PostgreSQL/MinIO/NATS/Identity/Collaboration/Realtime/Files 与真实打包 Electron（普通 ACL 临时路径、保持 sandbox）；覆盖字节流、权限/撤销、故障/重启、GC/对账、WS gate、群头像、跨服务流隔离与 SQL EXPLAIN/P99；元数据 JSON 性能与文件字节传输分开测量；不 mock、不伪造通过。

明确不做：`user_sticker_favorites`、收藏 API/“我的表情”页/保存收到的表情/收藏同步 v4/最近使用（属 `im-stickers`；Files 仅先支持所需引用类型与接口）；命名 custom emoji、sticker pack/商店；DND/Notifications/搜索/语音视频/RTC/Social/公开群/二维码/审批入群；联系人、群管理、置顶（属 G2/pin）；消息编辑、转发、@提及；生产部署、签名发布、提交/推送/归档。Files 的 `sticker_favorite` 引用类型、reserve 的 favorite 断言、grant purpose 与事件消费协议为 `im-stickers` 预留就绪，但本变更不交付收藏关系或用户可见收藏链路。

## Capabilities

### New Capabilities

- `files`: 真实 Files 服务的上传/下载/元数据、安全图像与限额、Identity/file grant 验证、内部引用预留、引用事件消费、GC/对账、健康与平台/NATS/MinIO 接入契约。
- `file-messages`: `image`/`file`/`sticker` 消息内容契约、发送前 Files 预留/本地事务/确认事件、撤回与引用生命周期、file grant 签发、WS protocol v3 协商与 Realtime/Router/同步边界。
- `room-avatar`: 群头像字段与迁移、群资料 PATCH/版本守卫、Files `room_avatar` 预留与替换/清空/解散释放、当前成员读授权与 `/sync`/摘要传播。
- `files-ui`: Electron Main/Preload 文件 IPC 与安全边界、文件/图片/表情消息的上传/呈现/预览/下载、自有图片作为 sticker 发送、群头像 UI，以及 WS v3 客户端/协议不兼容状态。

### Modified Capabilities

无。当前 `openspec/specs/` 没有已归档主规格；G2 联系人/群与 pin 是仍在进行的独立变更，本变更不修改它们的 artifacts。本变更的新能力定义在依赖 G2/pin 已交付后生效的增量行为。

## Impact

- **新增服务**：`syncwave-rust/services/files`（server/worker/migrate）、`syncwave_files` 数据库及 `syncwave_files_runtime`/`syncwave_files_migrator` 角色、Files MinIO bucket、Files 引用 NATS stream/consumer/DLQ；不触碰其它项目的容器/卷/端口。
- **平台**：`syncwave-rust/Cargo.toml`、`crates/platform`（`Service::Files`、Files 配置/迁移/健康探针与共享依赖）、`deploy/compose`（MinIO 服务/卷/端口/DB 初始化/角色 provisioning）、`deploy/config` 环境示例、NATS setup/ACL。共享文件由 platform/lead 修改，Files owner 只新增自身 crate。
- **Identity**：新增 Files 内部 caller token 与 allowlist（仅会话验证）；不新增用户资料表/公开批量资料接口。
- **Collaboration**：文件消息校验/发送/撤回/引用事件与 Outbox 映射、file grant 签发、Files reserve 客户端、Files worker 核验内部接口、迁移 `0006_room_avatar.sql` 与群头像 API/profile 版本/同步字段/读授权；不改 `0001`–`0005`、不新增 message 文件列/表/收藏表/FK。
- **Realtime**：WS protocol v3 子协议 gate/帧版本、Gateway/Router 版本常量与混合版本 fail-closed；不消费 Files 引用事件、不解析文件内容、不新增业务表/迁移/SQL/WS 帧类型；`/v1/sync` BFF 保持透传（v3）。
- **Web/Electron**：Main/Preload 新 `files` 命名空间、Main 路由白名单/授权调用、选文件/上传/预览/保存、CSP 受控图片源、WS v3 子协议；文件/图片/表情 UI 与群头像 UI、G2 UI 设计合同增补；shadcn/Tailwind/TanStack Query/Zustand 不替换。
- **依赖/数据**：Files 预计新增对象存储/图像处理依赖（实现前由 lead 固定版本与许可）；Migration 顺序为 G2 `0003`/`0004` → pin `0005` → 本变更 `0006_room_avatar`；Files 独立迁移从 `0001`；`im-no-foreign-keys` 已实现（两库 FK=0），所有新增表/字段继续无 FK、BIGINT 雪花 ID、最小字段与复用优先。`im-stickers` 的收藏迁移预计顺延为 `0007`，需与协同设计对齐；本变更不实现收藏表/UI/sync v4。
- **验收**：新增 [im-files 验收计划](../../../docs/engineering/im-files-acceptance-plan.md)；必须真实 PostgreSQL/MinIO/NATS/Identity/Collaboration/Realtime/Electron，真实字节与故障/重启/权限/撤销/GC/WS gate/性能证据，独立 Agent 验收。当前只有设计，不声称实现或测试通过。
