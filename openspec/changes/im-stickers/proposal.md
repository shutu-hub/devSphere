# Proposal

## Why

Syncwave 已有真实的认证、房间/成员/消息、Outbox/Realtime、同步恢复，并经 `im-files` 设计了真实 Files 服务、`image`/`file`/`sticker` 消息、短时读 grant 与文件引用生命周期；但**用户个人表情收藏**（“我的表情”）尚不存在：用户不能把收到的 sticker 或自己上传的图片保存为跨端可用的表情，不能从收藏/本地最近使用发送，也不能在离开来源房间后继续读取有效收藏。G2/置顶/`im-files` 的冻结设计已为收藏保留了表、sequence、同步 v4、Files `sticker_favorite` 引用/`use_basis`/verify 等接口位置，但用户链路和验收明确归本变更。

本轮按 [微信式基础 IM 执行计划](../../../docs/refactor/wechat-im-parity-plan.md)、[表情/自定义表情调研 05](../../../docs/refactor/wechat-im-parity/research/05-stickers-emoji.md)、[Lead 第一阶段裁决](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md) 与 [im-files design](../im-files/design.md) 交付**个人表情收藏 M1**：Unicode emoji（非命名 custom emoji）、图片 sticker 发送、服务端个人收藏、仅本地的最近使用、允许上传自己的图片成为表情。不得用假收藏、假列表、内存授权或“文件引用表即授权”代替真实 Files/PostgreSQL/Redis/NATS/Electron 链路。

## What Changes

- **Collaboration 收藏事实与迁移**：在 `im-files` 的 `0006_room_avatar.sql` 之后新增 `0007_sticker_favorites.sql`；创建 `user_sticker_favorites(user_id,file_id,favorite_version,saved_at,removed_at)`（复合主键、无独立行 ID、无 FK/UUID/触发器/文件元数据副本）、DB sequence `user_sticker_favorite_version_seq`、runtime/migrator 权限，并扩展 `outbox_events.aggregate_type` CHECK 允许 `user`（仅收藏 `file.reference.confirmed`/`released` 事件）。`removed_at` 为版本墓碑，本轮不自动清理；不修改前序迁移。
- **收藏 API**：新增 `POST /v1/stickers/favorites`（body 严格 `{file_id, source_message_id?}`；来源仅当前可见 `sticker` 消息或本人上传的 `purpose=sticker` 安全位图；`image` 普通消息不在 M1）与 `DELETE /v1/stickers/favorites/{file_id}`（204 幂等）。添加在事务外按新 `favorite_version` 调 Files reserve（`ref_type=sticker_favorite`、`ref_id=user_id`、`scope_id=NULL`、`ref_version=favorite_version`、`use=favorite`、`use_basis=owner|source_visible`），本地事务条件写入收藏并以同事务 Outbox 写 `file.reference.confirmed`；取消写版本墓碑与 `file.reference.released`。已活跃添加/已取消删除幂等，并发新旧版本不覆盖，冲突稳定 `409 sticker_favorite_version_conflict`；不新增 HTTP 收藏列表，不删除文件对象/原消息。
- **Files 跨服务收藏链路（依赖与缺口显式化）**：复用 `im-files` 的 Files 表/引用/stream/ACL 与 `sticker_favorite` 引用类型；本变更负责补齐/验证 Files reserve 的 `use_basis` 断言（收藏 `owner`/`source_visible`；发送 sticker 的 `favorite` vs `owner`）、Files verify/reconcile 对收藏预留守卫、Files 事件消费者对 `aggregate_type=user` 收藏确认/释放的处理、Files grant 对 `purpose=sticker_favorite` 的安全位图校验。若 `im-files` 冻结接口在交付时缺这些路径，必须在本 change 中列为明确跨 service 任务/阻塞，不能默默假设已存在或用假实现替代。
- **从收藏发送 sticker**：发送 `sticker` 消息的资格从 `im-files` 的 **owner-only** 扩展为 **owner 或当前活跃收藏**：事务外按当前活跃收藏选 `use_basis=favorite`（否则 `owner`）并 reserve，本地消息事务内再复验收藏仍活跃（取消后不写消息）。消息 `content_type`/`content`/幂等/撤回/序号/Outbox/WS v3 契约不变；消息仍只含 `file_id`。
- **读 grant 与生命周期**：`POST /v1/file-grants` 增加 `context.kind="sticker_favorite"`，只按当前活跃收藏签发（与来源房间成员无关），拒绝项省略；Files 只验证签名/会话/文件/用途/安全位图，不回调 Collaboration，grant 仍为 30s TTL。离开来源房间、撤回、群解散不删除有效收藏；取消后新请求立即拒绝，旧 grant 至多 30s；文件引用/对象/GC 由 Files 保护。
- **同步 v4**：共享 `/v1/sync`/room `after_change` token codec 从 **v3 升 v4**；新增加密页段 `sticker_favorites`（仅活跃行，items `{file_id, saved_at}`，完整枚举/keyset/`has_more`）；旧 v3 及更早 token 按 reset 规则处理；收藏变化仅通过 `/sync` 跨端收敛，**不新增收藏 HTTP 列表、第二同步或 WS 帧**；WebSocket 保持 `im-files` 的 v3。
- **Web/Electron UI**：输入区表情入口（内置 Unicode emoji 本地数据、我的表情、最近使用、添加表情）；“我的表情”只来自 v4 `/sync` 完整页段，支持添加/移除、从已收藏发送、从收到的 sticker 消息保存；自己上传图片经 Files `purpose=sticker` 后收藏（不自动发消息）；最近使用按账号 IndexedDB 本地保存、不同步、账号隔离；图像读取/预览经 Files grant + Main 受控通道，CSP 只使用 `im-files` 已批准的 `blob:` 图片预览。覆盖加载/空/错误/权限/文件不可用/离线上传失败，不显示假收藏或假数据。UI 合同增补由 Web owner 在实现前完成。
- **真实测试/性能/验收**：新增 [im-stickers 验收计划](../../../docs/engineering/im-stickers-acceptance-plan.md)；要求真实 PostgreSQL/Redis/NATS/MinIO/Identity/Collaboration/Realtime/Files/Electron，覆盖迁移/schema/无 FK/UUID/权限、并发 add/remove/re-add、sync v4、Files reserve/confirm/release/verify/GC、离开房间仍可读/取消后拒绝、自上传与收到 sticker、真实 EXPLAIN/P99 与故障/重启/独立验收。

**明确不做**：命名 custom emoji/`:shortcode`、sticker pack/多 pack/共享/导入分享/商店/付费/iframe/GIF 搜索/reaction；普通 `image` 消息保存为表情；服务端“最近使用”表或 per-device 投影；收藏通知/WS 帧；新消息类型（`text/plain|image|file|sticker` 已由 `im-files` 冻结，本变更不改）；新增 Files/Identity 服务或数据库；修改 G2/pin/`im-files` 既有 change artifacts；把 Files 引用表当成授权事实。生产部署、提交/推送/归档不在本轮授权内。

## Capabilities

### New Capabilities

- `sticker-favorites`: 个人表情收藏数据/迁移/版本/墓碑、添加/取消 API、来源资格、Files 跨服务 reserve/confirm/release/verify/读授权生命周期、收藏启动的 sticker 发送资格与 `/sync` v4 完整枚举。
- `stickers-ui`: Electron/React 输入区表情入口、内置 Unicode emoji 与本地最近使用、v4 “我的表情”展示/添加/移除/保存/发送、Files 上传与受控预览、真实状态/错误/权限/账号隔离与 UI 合同增补。

### Modified Capabilities

无主规格修改（`openspec/specs/` 当前没有已归档主规格）；对 `im-files` 已规划的 Files/file-messages/files-ui 行为的增量以本 change 的新能力和跨服务任务定义，不改 `im-files` artifact。

## Impact

- **Collaboration**：`0007_sticker_favorites.sql`、收藏 repository/API、`POST /v1/sync` v4 页段与 token codec、`POST /v1/file-grants` 新 context、内部 verify 的收藏分支、消息发送 owner/favorite 扩展、Outbox `aggregate_type=user` 事件；不新增消息列/表、不修改 G2/pin/消息/联系人语义。
- **Files**：`file_references` 的 `sticker_favorite` 路径、reserve `use_basis` 校验、verify/worker 对账、Files 引用事件消费与 grant 验证；不新增 Files 库表/迁移（复用 `im-files` 冻结模型）；若实际交付缺口，按本 change 跨服务任务报告并阻塞。
- **Identity**：不新增公开 API/表；复用 `im-files` 的 session verify 与 caller 契约；若 Files worker→Collaboration verify caller 尚未交付，需作为依赖阻塞记录，不伪造。
- **Realtime**：仅透传 `/v1/sync` v4 token/响应；不新增业务表/SQL/WS 帧，WS 保持 v3；不消费 Files 引用事件；需验证 2MiB cap 与 reset。
- **Web/Electron**：`features/stickers` UI、Main/Preload Files 通道的 sticker_favorite context、v4 validator/Query 状态、本地 IndexedDB 最近使用、UI 合同增补；CSP 只沿用 `im-files` 已批 `blob:`；不引入新 UI/缓存/网络框架。
- **平台**：无新服务/端口/容器/数据库；复用现有 Files stream/consumer/DLQ、Outbox Worker 和 MinIO bucket；迁移/服务/Web 同窗口升级，sync v4 旧 token reset。
- **依赖/顺序**：`bigint-snowflake-ids`、`im-no-foreign-keys` 已完成基线 → G2（0003/0004、sync v3）→ pin（0005）→ `im-files`（0006、Files 服务/引用/WS v3）→ 本变更（收藏 0007、sync v4）。前置未完成时 Apply/验收为 blocked；当前只有规划，不声称实现、测试或独立验收通过。
