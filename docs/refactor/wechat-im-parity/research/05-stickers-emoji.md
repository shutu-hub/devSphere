# 表情、自定义表情、表情包、收藏与最近使用调研

日期：2026-12-16；范围：微信式基础 IM Phase 0；状态：**只读代码调研，不是最终设计或验收**。2026-12-16 补充固定 commit 的外部开源客户端/服务端代码调研（见第 6 节）；外部源码只拉到临时目录只读，未进入产品代码/依赖。

关联：[执行计划](../../wechat-im-parity-plan.md)、[调研目录说明](README.md)、[P1 消息契约](../../../../openspec/changes/p1-collaboration-message/design.md)、[P1 同步恢复设计](../../../../openspec/changes/p1-sync-recovery/design.md)。

## 0. 结论摘要与采用/拒绝

### 0.1 一句话结论

**建议把“最小可用微信式表情包”限定为：客户端内置 Unicode emoji 选择器 + 独立 sticker 消息（Files 文件为唯一图片存储，消息只引用 file_id）+ 每个用户的“我的表情/收藏”列表（服务端持久化、跨端使用；图片仍由 Files 负责存储、授权与保存）+ 设备本地“最近使用”列表；把“我的表情”当作一个隐式个人表情包，暂不做多 pack 目录、分享、导入/商店、付费或命名自定义 emoji 目录。**

依据与边界：

- 本地克隆：Mattermost/Rocket.Chat/Zulip/Stoat 4 个项目有真实的命名 custom emoji 目录实现，但都是**工作区/服务器/租户级**，不是微信式个人收藏；Mattermost/Rocket.Chat/Zulip 3 个项目有最近/常用表情；本地没有 sticker pack 或个人收藏实现。`element-synapse`（Element 的 Synapse 服务端分支，**不是 Element Web 客户端**）只有 `m.sticker` 事件和通用 account_data，没有 image pack 代码。
- **外部固定 commit 已补齐 sticker pack/favorites/recent 的直接代码证据**（详见第 6 节）：Element Web（无 image pack；sticker picker 是 `m.stickerpicker` 用户 widget iframe，发 `m.sticker` 事件）、Cinny（MSC2545 image packs 存 account data/room state；recent 仅 Unicode emoji，存 account data；无 sticker favorites）、Telegram Web（服务端 sticker sets、favorites、recent API + 本地缓存）、Signal Desktop（installed packs、Storage Service 同步收藏、本地 SQLite recent）、TDLib（官方 Telegram 客户端库，服务端 favorites/recent/installed sets + 本地 DB 缓存）。whatsmeow 的 app-state 键（favoriteSticker/removeRecentSticker）作为补充协议库证据。
- 微信式个人表情 = 用户可以**保存收到的图片并跨端使用**。外部实现都保存“用户级收藏/pack 列表”并引用媒体资产（Signal：`favorite_stickers` + Storage Service；Telegram/TDLib：服务端 faved/recent 列表；Cinny：account data 中的个人 pack），消息不复制图片元数据。Syncwave 沿用这一原则：消息只带 file_id，Files 负责文件，用户级关系负责收藏/pack。
- 当前 Syncwave 的 `messages` 已有 `content_type`/`content`，但客户端和发送 API 都硬编码 `text/plain`。现在“独立 sticker 消息类型”已有 5+ 外部代码实现可借鉴，建议采用独立 sticker 内容类型（或复用 Wave 3 信封并显式区分子类型），并同步修改 server/client 协议验证、待发记录与版本兼容策略；不要只改 HTTP 而让实时帧被客户端丢弃。

### 0.2 本次建议冻结的最小范围

| 层 | 最小能力 | 结论 |
| --- | --- | --- |
| 内置 emoji | 选择 Unicode emoji 插入文本输入；发送仍是 `text/plain`；客户端打包固定 emoji 数据 | **采用**；无服务端表/接口 |
| 独立 sticker 消息 | 用户选择/上传图片 → Files 存储与授权 → 消息使用独立 sticker 内容类型，content 只引用 `file_id`；渲染为表情而非普通文件卡片 | **采用**；Element Web/Cinny/Telegram Web/Signal Desktop/TDLib + 本地 Synapse 有等价“独立 sticker 语义”证据；复用 Files 与消息链路，不新增消息元数据列 |
| 我的表情/自建 | 用户自己上传并许可使用的 Files 图片，进入用户级“我的表情”列表；可添加/删除/从收到的消息保存 | **采用**；用户级列表的持久化优先由 Files 的 owner/引用模型承担（文件服务拥有文件元数据/对象引用）；若 Files 不承担，回落候选关系表（见 4.2/6.9） |
| 收藏（保存别人发的表情） | 把收到的 sticker 文件保存为当前用户可长期使用的收藏；不复制字节/元数据到 Collaboration | **采用（最小可用必需）**；服务端 per-user 关系，跨端可用；外部 Signal/Telegram/TDLib 直接证据见 6.4–6.6；须与 Files 保存授权和同步契约一起冻结 |
| 最近使用 | 客户端按账号保存最近使用的 sticker/emoji 列表，不同步 | **采用本地 UI 状态**（Signal 以本地 `lastUsed` 取最近 24 个作为直接参考）；不新增服务端表；参考值 24–27 |
| 命名自定义表情（`:name:`） | 服务端目录、唯一名字、权限、文件引用、消息内 shortcode、客户端目录同步 | **本轮拒绝**；证据充分但属于 Slack/团队服务器模式，且引入全局命名/权限/同步问题；保留为候选 |
| 命名 sticker pack / 共享 / 商店 / 付费 | 多 pack 名称、封面、排序、import/export、订阅、商店 | **不纳入最小范围**；外部 Telegram Web/Signal Desktop/Cinny/TDLib 已提供 pack 代码证据，但多 pack+共享会引入 pack 表/同步/权限面；“我的表情”单列表已可发送表情。若产品明确要多 pack，作为下一 slice 单独冻结（候选见 6.9） |
| 消息 reaction | 对消息加表情回应 | 不属于本调研；Syncwave 当前无 reaction 事实；Zulip reaction 代码只用于对照“稳定 ID 引用” |

### 0.3 证据门禁核对

| 机制 | 真实代码证据（本地 + 外部固定 commit） | 结论 |
| --- | --- | --- |
| Unicode 内置 emoji 选择/插入 | 本地 Mattermost、Rocket.Chat、Zulip（Stoat 部分） | 可冻结客户端方案 |
| 命名自定义表情：表/存储/权限/删除 | 本地 Mattermost、Rocket.Chat、Zulip、Stoat | 4；技术证据充分，按微信范围**不采用** |
| 独立图片 sticker 消息与媒体引用 | Element Web、Cinny、Telegram Web、Signal Desktop、TDLib + 本地 Synapse `m.sticker` | ≥3；**可冻结**独立 sticker 内容语义（仍需协议版本/兼容设计） |
| 命名 sticker pack / installed sets | Telegram Web、TDLib（服务端 sets）、Signal Desktop（本地+Storage Service+CDN）、Cinny（用户/房间 packs）；Element Web 仅委托外部 widget | 3 个外部代码库；证据已补齐，但**多 pack 不纳入最小范围** |
| 收藏任意图片/个人表情集合 | Signal Desktop（`favorite_stickers` + Storage Service）、Telegram Web（faved stickers API）、TDLib（favorite stickers API + 本地缓存）；Cinny 有个人 pack 但无逐贴纸收藏 | 3 代码库（Telegram Web/TDLib 同属 Telegram 生态 + Signal）；**可冻结收藏机制**。若要求 3 个彼此独立 IM 产品，还需补一个独立生态（Cinny 个人 pack 不能冒充 favorite） |
| 最近使用/常用 | 本地 Mattermost、Rocket.Chat、Zulip；外部 Element Web、Cinny（Unicode emoji account data）、Signal Desktop、Telegram Web、TDLib | ≥3；本方案只取**本地最近使用**，不新增服务端表 |
| 跨设备同步 pack/收藏 | Telegram Web/TDLib（服务端列表 + update）；Signal Desktop（Storage Service + sticker sync message）；Cinny（Matrix account data/room state）；WhatsApp whatsmeow（app-state 键，协议库补充） | ≥3 代码库；Syncwave 没有通用 storage-service/account-data，新增状态必须决定如何纳入现有 `/sync`（见 6.9/5.1） |
| 贴纸商店/付费/公开导入分享 | 外部 packs 可从服务端/CDN 安装，但未见开源商店/付费实现；Cinny 支持房间共享 pack | 证据不足且超出最小范围；**拒绝** |

> 检索说明：本地 `research/repos/` 已按关键词检索；外部源码按固定 commit 从 GitHub 拉到临时目录只读（Element Web、Cinny、Telegram Web、Signal Desktop、TDLib、whatsmeow）。Matrix 官方规格 v1.19 Image Packs 仅作参考线索；Element Web 当前 commit **没有** image pack 实现，只委托 `m.stickerpicker` widget。`element-synapse` 只是 Synapse 服务端分支。Signal Android、Telegram Desktop 未在本次固定 commit 复查。

## 1. 范围与验收问题

必须区分五件事，不能互相冒充：

1. **Unicode emoji**：Unicode 码点/序列，直接存在于文本消息中，通常由客户端插入、客户端或服务端渲染；不需要用户或房间资产表。
2. **自定义 emoji**：一个有名字、可被消息文本/消息操作引用的服务端图片资源（Mattermost/Rocket.Chat/Zulip/Stoat 的 custom emoji）。
3. **贴纸/表情包（sticker/pack）**：用户保存或订阅的图片集合，通常作为独立图片消息发送；pack 是分发/分组机制。本地四项目都没有 pack+个人收藏实现；外部 Element Web/Cinny/Telegram Web/Signal Desktop/TDLib 各有不同部分（见第 6 节）。
4. **收藏/最近使用**：个人使用偏好的有序列表；最近使用可由客户端本地保存或由消息/reaction 推导，收藏则需要“把别人的资产保存为自己的引用/副本”的语义。
5. **reaction**：对已有消息的表情回应，是独立实体；本调研只用 Zulip 的 reaction 说明“稳定 ID 引用”和删除策略，不把 reaction 纳入本轮。

本 brief 需要回答的问题：图片存在哪里、权限归谁、消息内容如何表示、pack/收藏/最近使用由谁负责、删除与引用如何收敛、是否需要新表/字段、与幂等/重试/离线/同步/撤回收敛的关系、安全与查询性能约束。

## 2. 代码证据表

### 2.0 本地仓库版本

| 项目 | 仓库 | HEAD | 日期 |
| --- | --- | --- | --- |
| Mattermost | https://github.com/mattermost/mattermost.git | `ce27e4da8945d784d206881b4c2b8a0807f8ec8b` | 2026-12-15 |
| Rocket.Chat | https://github.com/RocketChat/Rocket.Chat.git | `ba1d9c409e0cdbcf538b7cc58ccf973ea3b0bbf9` | 2026-12-15 |
| Zulip | https://github.com/zulip/zulip.git | `03386f8f584a1008ac816459200108138d2b923c` | 2026-12-10 |
| Stoat | https://github.com/stoatchat/stoatchat.git | `a44d87cb1a37a8ddcda1469e4c5cd953fff9e566` | 2026-12-14 |
| Element Synapse（服务端） | https://github.com/element-hq/synapse.git | `6ac8a08d0d47d9a09cbcdbda2b1f9d78bf4b9619` | 2026-12-15 |
| Synapse（旧克隆，辅助） | https://github.com/matrix-org/synapse.git | `be65a8ec0195955c15fdb179c9158b187638e39a` | 2023-12-13 |

### 2.1 内置 Unicode emoji

| 项目（commit） | 路径:行号 | 观察 |
| --- | --- | --- |
| Mattermost `ce27e4da` | `server/public/model/emoji.go:40-48`、`server/channels/app/emoji.go:310-327` | 系统 emoji 是代码内的映射；自定义 emoji 才走数据库/API。系统 emoji URL 指向静态 `/static/emoji`，不需要用户上传记录 |
| Mattermost `ce27e4da` | `webapp/channels/src/utils/emoji.ts:16-44` | 内置 emoji 别名、分类、肤色变体全部打包在客户端 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/client/lib/emoji/helpers.ts:48-96`、`apps/meteor/client/providers/EmojiPickerProvider/EmojiPickerProvider.tsx:17-35` | 选择器从 `emoji.packages`（native 包 + custom 包）生成；自定义同名可覆盖 native 展示 |
| Zulip `03386f8f` | `zerver/lib/emoji.py:20-34`、`web/src/emoji_picker.ts:308-321` | Unicode 数据来自生成的 `emoji_codes.json`；picker 分类基于内置 codepoints |
| Stoat `a44d87cb` | `crates/core/database/src/models/emojis/model.rs:12-17,102-112` | 服务端对 Unicode emoji 用打包的 `unicode_emoji.txt` 白名单校验（用于 reaction）；客户端选择器代码不在本仓库 |

结论：内置 emoji 是客户端资源/协议文本，不需要数据库表、上传权限或对象存储；这与当前 Syncwave 的 `text/plain` 文本消息完全兼容。

### 2.2 命名自定义表情：数据模型、存储、权限与生命周期

| 项目（commit） | 路径:行号 | 观察 |
| --- | --- | --- |
| Mattermost `ce27e4da` | `server/channels/db/migrations/postgres/000006_create_emojis.up.sql:1-13` | `emoji` 表：`id` 主键、`name`、`creatorid`、`createat/updateat/deleteat`；`UNIQUE(name, deleteat)`；索引在 ID/时间列 |
| Mattermost `ce27e4da` | `server/public/model/emoji.go:18-27,72-101` | 名称 ≤64，白名单字符，不得与系统 emoji 同名；ID 进入图片 URL |
| Mattermost `ce27e4da` | `server/channels/app/emoji.go:42-98` | 创建：配置开关、文件存储驱动、名字预检、检查上传者为操作者；先写文件再写库；发布 WebSocket `emoji_added` |
| Mattermost `ce27e4da` | `server/channels/app/emoji.go:33-40,109-193` | 限制：512 KiB、原图 ≤1028×1028、输出 ≤128×128、GIF ≤70 帧；解码/缩放后写入 `emoji/<id>/image` |
| Mattermost `ce27e4da` | `server/channels/api4/emoji.go:22-32,65-85,139-205,284-306` | API：创建/删除受 `create_emojis`/`delete_emojis`/`delete_others_emojis` 权限控制（角色/团队级均可）；图片端点 `APISessionRequiredTrustRequester`，`Cache-Control: max-age=..., private` |
| Mattermost `ce27e4da` | `server/channels/app/emoji.go:195-206,400-410` | 删除：库记录软删除（带时间）+ 将文件移动到 `image_deleted` + 删除引用该 emoji 名称的所有 reaction |
| Mattermost `ce27e4da` | `server/channels/db/migrations/postgres/000016_create_reactions.up.sql:1-6,24-28` | reaction 以 `(postid, userid, emojiname)` 为主键；引用名字而非 emoji ID；重命名/删除会与历史 reaction 耦合 |
| Rocket.Chat `ba1d9c40` | `packages/models/src/models/EmojiCustom.ts:7-14,17-45,102-112`、`packages/core-typings/src/IEmojiCustom.ts:3-7` | MongoDB 集合 `custom_emoji`；字段 `name/aliases/extension/etag`；索引 `name`、`aliases`、`extension`；按名称/别名查询 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/lib/media/emoji-custom/lib/insertOrUpdateEmoji.ts:21-82,90-141` | 写前检查 `manage-emoji` 权限、名字规范化/校验、重名或别名冲突；更新/删除旧文件；广播更新 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/lib/media/emoji-custom/lib/uploadEmojiCustom.ts:31-81` | 权限 `manage-emoji`；SVG 用 sharp 转 PNG；非 gif/x-icon/bmp/webm 用 sharp 缩到 512×512；随后写文件、更新 etag、广播 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/api/v1/emoji-custom.ts:89-135,136-177,179-231,301-320` | 列表 API 支持 `updatedSince` 增量（含回收站删除项）；创建先做 `Media.isImage`；删除走 `deleteEmojiCustom` |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/api/v1/emoji-custom.ts:199-231`、`apps/meteor/server/lib/media/emoji-custom/lib/uploadEmojiCustom.ts:37-41` | 使用全局 `FileUpload_MaxFileSize`，没有 emoji 专属大小限制；源码注释承认“技术上可以上传视频作为 emoji” |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/lib/media/emoji-custom/startup/emoji-custom.ts:47-75,77-131` | 自定义 emoji 字节存独立 GridFS `custom_emoji` 或 FileSystem；`/emoji-custom` 静态路由公开服务，按扩展名设置 Content-Type，`Cache-Control: public, max-age=31536000` |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/meteor-methods/media/deleteEmojiCustom.ts:8-24` | 删除权限 `manage-emoji`；先删文件再删 Mongo 记录，广播删除事件；**历史消息中的 `:name:` 将失去解析** |
| Rocket.Chat `ba1d9c40` | `apps/meteor/client/views/root/hooks/loggedIn/useCustomEmoji.ts:8-55`、`client/providers/EmojiPickerProvider/useUpdateCustomEmoji.ts:6-22` | 客户端登录后拉取 `/v1/emoji-custom.list` 全部，放入内存 registry；通过 `updateEmojiCustom`/`deleteEmojiCustom` 事件热更新 |
| Zulip `03386f8f` | `zerver/models/realm_emoji.py:27-67,70-95,98-120` | `RealmEmoji`：realm、author、name、`file_name`、`is_animated`、`deactivated`；图片路径为 `{realm_id}/emoji/images/{file_name}`；有 still PNG；partial unique `(realm, name) WHERE deactivated=false`；列表缓存 7 天 |
| Zulip `03386f8f` | `zerver/views/realm_emoji.py:17-23,25-57,60-69` | 列表对该 realm 公开；上传要求 human non-guest、`can_add_custom_emoji()`、恰好一个文件、≤`MAX_EMOJI_FILE_SIZE_MIB`(5 MiB)、重名拒绝；仅管理员能覆盖内置名；删除走 `check_remove_custom_emoji` |
| Zulip `03386f8f` | `zerver/actions/realm_emoji.py:25-71,74-101` | 上传在事务中先建 `RealmEmoji` 记录，校验内容类型，写图片，保存 `file_name/is_animated`，写审计日志，发送 realm 事件；删除为 `deactivated=True`，不删库/不删字节，发送停用事件 |
| Zulip `03386f8f` | `zerver/lib/upload/__init__.py:591-634`、`zerver/lib/mime_types.py:38-54`、`zerver/lib/thumbnail.py:34-38,117-127,245-301` | 只允许同时属于 `THUMBNAIL_ACCEPT_IMAGE_TYPES` 与 `INLINE_MIME_TYPES` 的类型；**明确禁止 SVG/HTML/XML**；输出 64×64（静态裁剪/动画补方帧），GIF 还生成 still 图，输出有 128 KiB 上限，解码像素总量有上限 |
| Zulip `03386f8f` | `zerver/lib/upload/local.py:228-250`、`zerver/lib/upload/s3.py:466-490`、`zerver/lib/emoji.py:147-163` | 图片 URL 走公开 `/user_avatars/...` 或 S3 公开路径；文件名用 `AVATAR_SALT + emoji_id` 的截断哈希，避免可枚举；S3 缓存一年 immutable |
| Zulip `03386f8f` | `zerver/lib/emoji.py:70-87,90-117,120-130,133-144`、`zerver/models/messages.py:350-403` | reaction 的 `reaction_type` 区分 `unicode_emoji/realm_emoji/zulip_extra_emoji`；自定义 emoji 用 `emoji_code = realm_emoji.id`，重命名不影响稳定引用；停用后拒绝新 reaction；删除权限为管理员或作者；reaction 唯一键包含 `emoji_code` |
| Zulip `03386f8f` | `zerver/lib/markdown/__init__.py:1257-1263,1310-1336,2694-2697` | 服务端渲染 `:name:` 时在当前 realm 的 active emoji 中查名字，输出 `<img src=...>`；这不是客户端解析；停用/删除后旧消息的 `:name:` 会回退为原文/无法再解析，说明“可变名字引用”与历史的关系 |
| Zulip `03386f8f` | `zerver/tests/test_realm_emoji.py:258-303,305-340,353-402,404-414` | 测试覆盖权限分组、删除只标记 deactivated、管理员/作者删除、上传类型/大小/重名、失败上传清理等；与 Mattermost/Rocket.Chat 一起说明“上传/删除”是最多边界测试聚集点 |
| Stoat `a44d87cb` | `crates/core/database/src/models/emojis/model.rs:19-48,60-99,102-112` | `emojis` 模型：`_id`、`parent`（Server{id}/Detached）、`creator_id`、`name`、`animated`、`nsfw`；发创建/更新/删除事件；`can_use` 接受已存在 emoji 或 Unicode 白名单 |
| Stoat `a44d87cb` | `crates/core/models/src/v0/emojis.rs:7-10,45-74` | 名称正则 `^[a-z0-9_]+$`、1–32 字符；父节点必须 server；`Detached` 不允许创建 |
| Stoat `a44d87cb` | `crates/delta/src/routes/customisation/emoji_create.rs:12-78` | 通过 Autumn upload id 创建 emoji；需要 `ManageCustomisation` 权限；检查 server emoji 上限；`File::use_emoji` 绑定文件；emoji 的 `id` 就是上传文件 id；animated 由 `image/gif` 判断 |
| Stoat `a44d87cb` | `crates/core/database/src/models/files/model.rs:6-84,225-242`、`crates/core/database/src/models/files/ops/mongodb.rs:83-121` | 全局 files 记录含 `uploader_id`、`used_for {object_type,id}`；emoji 使用同一个 files 记录（`FileUsedForType::Emoji`）；`find_and_use_attachment` 只查找 tag 且未被使用的文件，**未校验请求者就是上传者**——不能照搬这个授权漏洞 |
| Stoat `a44d87cb` | `crates/delta/src/routes/servers/emoji_list.rs:10-31`、`crates/delta/src/routes/customisation/emoji_delete.rs:24-54` | 服务器 emoji 列表仅 server 成员可读；删除要求上传者本人或 `ManageCustomisation`；删除为将 parent 置 `Detached`（文件与旧引用仍在） |
| Stoat `a44d87cb` | `crates/core/permissions/src/models/channel.rs:32-35` | `ManageCustomisation`（含 emoji）与 `UseExternalEmojis` 是显式权限位；跨服务器 emoji 使用受权限控制 |
| Stoat `a44d87cb` | `crates/core/database/src/models/emojis/ops/mongodb.rs:9,38-47`、`crates/core/database/src/models/admin_migrations/ops/mongodb/scripts.rs:717-736` | 集合名 `emojis`；按 `parent.id` 查；有 `parent.id` 索引；没有 recent/favorite 表 |

### 2.3 消息中的图片表情表示与渲染

| 项目（commit） | 路径:行号 | 观察 |
| --- | --- | --- |
| Mattermost `ce27e4da` | `server/channels/db/migrations/postgres/000020_create_posts.up.sql:1-18`、`webapp/channels/src/packages/mattermost-redux/src/actions/emojis.ts:75-146` | 消息正文是 `posts.message` 文本；文件 ID 走独立 `fileids` 列；自定义 emoji 通过正文 `:name:` 表达；客户端从文本解析名字，批量（≤200）拉取缺失自定义 emoji；帖子文本与文件元数据分开 |
| Mattermost `ce27e4da` | `webapp/channels/src/packages/mattermost-redux/src/utils/emoji_utils.ts:30`、`webapp/channels/src/components/emoji_picker/utils/index.ts:114-161` | `parseEmojiNamesFromText` 解析正文 shortcode；选择器把自定义 emoji 并入 `custom` 分类，最近分类只展示已发现的 emoji |
| Rocket.Chat `ba1d9c40` | `apps/meteor/client/lib/customEmoji.ts:96-142` | 消息里的 `:name:` 由客户端 `customRender` 替换为带背景图的 `<span>`；URL 来自名称+扩展名+etag；删除/改名更新内存 registry 并清理最近列表 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/client/lib/emoji/helpers.ts:48-96` | 选择器 categories 由自定义包/native 包组合；名称与 tone 规则在客户端处理；自定义 emoji 数量通过 load-more 限制 |
| Zulip `03386f8f` | `zerver/lib/markdown/__init__.py:1257-1263,1310-1336,2694-2697` | 服务端在消息渲染时按 realm active emoji 名字生成 `<img>`（安全/渲染集中在服务端）；消息原始内容与渲染结果由各自流程保存/返回 |
| Stoat `a44d87cb` | `crates/core/parser/src/lib.rs:21-22,85-110`、`crates/core/database/src/models/messages/model.rs:908-957`、`crates/core/database/src/models/messages/model.rs:551-568` | 自定义 emoji 在正文中写作 `:<26 位 ULID>:`；消息解析收集 emoji ID；发送前校验自定义 emoji 可解析，跨服务器 emoji 需要 `UseExternalEmojis` 权限；不存在“按名称解析”的歧义 |
| Matrix/Synapse `element-synapse` `6ac8a08d` | `synapse/api/constants.py:180-181`、`synapse/types/handlers/__init__.py:26-36`、`tests/rest/client/test_rooms.py:5049-5057` | Synapse 认识 `m.sticker` 事件类型；`m.sticker` 与 `m.room.message`/加密消息一起影响 sliding sync 的 bump；测试用包含 `body/info/url` 的 `m.sticker` 事件，且**不计入房间参与度**（与 `m.room.message` 不同） |
| Matrix/Synapse `element-synapse` `6ac8a08d` | `synapse/events/validator.py:201-205` | Synapse 的事件内容校验只对 `m.room.message` 强制 `body`/`msgtype` 字符串；`m.sticker` 没有专属字段校验（只有通用事件限制）。**说明不能把“有事件类型常量”当成安全校验；Syncwave 必须严格验证 sticker/文件内容** |
| Matrix/Synapse 规格 | 公开检索结果提到 Matrix v1.19 新增 image packs（自定义 emoticon/sticker 集合）；MSC2545 提案列出客户端实现线索（见下方链接） | **仅规格/文档线索，本地 Synapse 无 pack 实现**；规格本身不构成代码证据；pack 的直接代码证据由第 6 节外部客户端提供 |

外部规格线索（未在本地代码中验证）：[Matrix Client-Server API](https://spec.matrix.org/latest/client-server-api/)、[MSC2545: Image Packs (Emoticons & Stickers)](https://github.com/matrix-org/matrix-spec-proposals/pull/2545)。

### 2.4 最近使用与收藏

| 项目（commit） | 路径:行号 | 观察 |
| --- | --- | --- |
| Mattermost `ce27e4da` | `server/channels/db/migrations/postgres/000026_create_preferences.up.sql:1-10` | `preferences` 主键 `(userid, category, name)`，`value varchar(2000)`；这就是其“最近使用”的服务端持久化载体 |
| Mattermost `ce27e4da` | `webapp/channels/src/actions/emoji_actions.ts:24-36,58-108,226-243` | 最近 emoji 存用户偏好 JSON `{name, usageCount}[]`，上限 `MAXIMUM_RECENT_EMOJI=27`，按使用次数排序；缺失的自定义 emoji 按名字批量加载；旧数据从 localStorage 迁移到偏好 |
| Mattermost `ce27e4da` | `webapp/channels/src/selectors/emojis.ts:30-49,83-89,100-115` | 从偏好读取最近列表、去重/合并计数，取最后 3 个做快捷 reaction；**跨设备可同步，但为最后写入覆盖 JSON 值** |
| Rocket.Chat `ba1d9c40` | `apps/meteor/client/providers/EmojiPickerProvider/EmojiPickerProvider.tsx:10-21,41-79` | recent 存 localStorage `emoji.recent`，fast/quick reaction 存 `emoji.frequent`；recent 去重插到最前，上限 27；frequent 用计数器增减；都不跨设备 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/client/lib/emoji/helpers.ts:48-96,119-136` | 选择器按 category 显示；自定义 emoji 被删除后从 recent 移除；改名时替换 recent 中的旧名 |
| Zulip `03386f8f` | `web/src/emoji_frequency_data.ts:7-26,76-159`、`web/src/emoji_frequency.ts:35-39,120-129` | `Frequently used` 不是持久化列表：从当前已加载消息的 reaction 计算分数（自己 reaction 权重 1，他人最多 1/5，热门 bonus 2.4，他人总分 cap 40，最多 30 个，按行阈值过滤）；每次数据变化重算，重载后重新由消息推导 |
| Zulip `03386f8f` | `web/src/emoji_picker.ts:300-341` | `Custom` 与 `Frequently used` 两个分类由内存 catalog 构造；`Custom` 来自 `realm_emojis` 列表；Frequently used 通过 emoji_code/emoji_type 反查 |
| 全部本地克隆 | 检索 `favorite/favourite` + emoji 未检出个人表情收藏实现 | **本地没有直接 favorites 代码证据**；外部固定 commit 的收藏实现（Signal/Telegram/TDLib）见 6.4–6.6，不能把本地 recent 说成 favorites |
| 全部本地克隆 | 检索 `sticker`/`imagepack`/`stickerpack` | **本地没有 sticker pack/商店实现**；只有 Matrix `m.sticker` 事件类型与 Rocket.Chat 注释；外部 pack 实现见第 6 节 |

补充：Rocket.Chat 的“贴纸感”只来自对自定义 emoji 图片的 512×512 缩放（`uploadEmojiCustom.ts:59-61`），不是独立 sticker 功能；Mattermost 的 emoji picker 也没有 pack 概念。

### 2.5 当前 Syncwave 基线（只读）

| 位置 | 观察 |
| --- | --- |
| `syncwave-rust/services/collaboration/migrations/0001_collaboration_init.sql:62-91` | `messages` 已有 `content_type text`、`content text`、`version`、撤回字段；约束 `content_type` 1–64 字符、`content` ≤8192 字节；没有消息附件列/表 |
| `syncwave-rust/services/collaboration/src/service.rs:368-374,1249-1262` | 发送校验先检查 client_msg_id 与内容长度，随后**硬编码只接受 `text/plain`**；请求指纹覆盖 `content_type + 0x00 + content` |
| `syncwave-rust/services/collaboration/src/service.rs:1267-1361` | 同键重试按 request_hash 返回原 ACK；新消息在房间锁事务内写 message/room_event/outbox，outbox payload 已带 `content_type`、`content`；未携带任何文件元数据 |
| `syncwave-rust/services/realtime/src/protocol.rs:20-31,68-93` | 客户端发送帧已经解析为通用 `content_type: String`，Gateway 只是转给 Collaboration，内容类型最终由 Collaboration 决定 |
| `syncwave-web/src/shared/realtime/protocol.ts:9-21,139-170` | **客户端**把 `message.created` 的 `content_type` 硬编码为 `'text/plain'`；其他值会让整帧解析返回 null，实时帧被丢掉。新增任何内容类型都必须同步修改该验证与协议兼容策略 |
| `syncwave-web/src/shared/api/chat-validation.ts:38-48` | `MessageView` 校验只要求 `content_type` 是字符串；HTTP/同步历史能显示非文本类型，但当前 UI 当纯文本渲染 |
| `syncwave-web/src/features/chat/model/pending.ts:9-20,47-66`、`pending-store.ts:1-71` | 本地待发记录把 `contentType` 类型固定为 `'text/plain'`；待发存在 IndexedDB。新增内容类型必须让待发持久化记录携带真实 content_type，重试才能保持同一请求指纹 |
| `syncwave-web/src/shared/api/chat.ts:139-146`、`chat-panel.tsx:63-84,120-141` | 客户端发送 API 硬编码 `content_type: 'text/plain'`；输入框只允许文本，校验 8192 字节；尚无表情/文件选择 UI |
| `syncwave-web/src/features/chat/message-list.tsx:85-107`、`model/messages.ts:104-110` | 消息气泡只渲染 `message.content`；撤回时用“消息已撤回”覆盖，`updatedMessage` 清空 content；消息实体本身在撤回后保留 content_type |
| `dev-sphere-frontend-main/src/components/chat/ChatBox.vue:296-329,483-490` | 旧 Vue 基线有静态 emoji 数组和 `api.dicebear.com` 外链 SVG “sticker”数组，发送时把 `<img>` HTML 插入 contenteditable；这是无效资产/外链依赖/HTML 注入面，**不得迁移到新 renderer** |

当前阶段没有 Files 服务、image/file 消息类型、自定义 emoji 表/字段；没有可复用的 emoji 数据或收藏表。Files 的设计由 Phase 0 的 Files 调研 brief 冻结；本 brief 只约束表情/文件引用的归属和安全边界。

## 3. 三/四项目对照

### 3.1 表结构、键和索引

| 维度 | Mattermost | Rocket.Chat | Zulip | Stoat |
| --- | --- | --- | --- | --- |
| 存储 | PostgreSQL `emoji` | MongoDB `custom_emoji` | PostgreSQL `zerver_realmemoji` | MongoDB `emojis` |
| 稳定 ID | 26 字符 ID | Mongo `_id` | 自增 ID（reaction `emoji_code` 使用字符串 ID） | 26 位 ULID；**等于上传文件 ID** |
| 名称/别名 | 唯一名字，规则白名单 | 名字 + aliases；写前冲突检查 | realm 内名字唯一（partial unique，仅 active） | 仅 name，2 个正则限制；无别名 |
| 作用域 | 实例级（权限可在 team/系统级授予） | 服务器级 | realm 级 | server 级 |
| 文件字节 | 独立文件存储 `emoji/<id>/image`，不建 file_info | 独立 GridFS/FileSystem bucket/目录 `custom_emoji` | 上传后端下的 `{realm}/emoji/images`，与普通上传共用后端但用 realm emoji 表 | 全局 files 记录（与附件共用集合，`used_for` 指向 emoji） |
| 外键 | 无（快路径查名字/ID） | 无（Mongo） | 有 Django FK（本调研不复制） | 无（Mongo） |
| 数量上限 | 无硬上限；每页列表 | 无硬上限（load more 客户端限流） | 依赖权限与存储；测试无数量上限 | 全局配置 `server_emoji` 上限 |
| 最近/收藏 | 用户偏好中的最近列表（recent） | 客户端 localStorage recent/frequent | 客户端 reaction 推导 frequently used | 无 |
| Pack | 无 | 无 | 无 | 无 |

结论：四项目都把“命名自定义表情元数据”与图片字节分开存储；其中只有 Stoat 把表情与通用文件记录关联，最接近 Syncwave 的 Files 服务边界。Mattermost/Rocket.Chat/Zulip 的文件字节/元数据分散在各自的 emoji 专用目录或路径中，**不应照搬为 Syncwave 的平行图片存储**。

### 3.2 上传、授权与平台差异

| 项目 | 上传权限 | 大小/格式安全 | 读取授权 | 删除 |
| --- | --- | --- | --- | --- |
| Mattermost | 配置开关 + 角色权限 `create_emojis`；管理员/团队权限可分开 | 512 KiB；图片解码；原图 1028；输出 128；GIF 70 帧 | 需要登录 session；图片响应 `Cache-Control: private` | 软删记录；文件移到 deleted；删除相同名字的 reactions |
| Rocket.Chat | `manage-emoji`（管理权限） | 全局文件上限；`Media.isImage`；SVG 转 PNG；512×512；gif/webm 等不缩放；无专属大小上限；注释承认可上传视频 | `/emoji-custom` 路由公开可读；按扩展名给出 Content-Type；公开一年缓存 | 硬删文件和记录；历史消息引用失效 |
| Zulip | 非 guest 且属于 `can_add_custom_emoji_group`；覆盖内置名仅管理员 | 5 MiB 输入；仅 raster 图片并在 inline 白名单内；禁 SVG/HTML；解码像素上限；输出 64×64 + still；输出 128 KiB 上限 | 列表对该 realm 公开；文件 URL 为该 realm 公开路径；文件名有 salt 哈希不可枚举；S3 一年 immutable | `deactivated=True` 软停用；不删文件；审计字段；旧消息/旧 reaction 的策略明确（新 reaction 拒绝） |
| Stoat | 服务器 `ManageCustomisation`；server emoji 配置上限 | 创建路由靠 upload id；未在 emoji 层校验 MIME/尺寸（由 Autumn 上传层承担，具体需查其上传服务） | 服务器成员可读列表；跨服务器使用需 `UseExternalEmojis` 权限 | 将 parent 置 `Detached`；文件保留；上传者或管理员可删 |
| Matrix/Synapse | 无服务器自定义表情目录实现（`m.sticker` 只是事件） | 无 sticker 专属内容校验（只验证 m.room.message）；媒体安全在媒体仓库 | 房间事件 + mxc 媒体；媒体访问由媒体仓库规则决定 | 房间事件 redaction；无 pack 责任 |

平台差异要点：

- Mattermost 的“服务器级数据 + 团队级权限”说明权限与作用域可以分离，但 **Syncwave 当前没有全局管理员/功能权限系统**，只有房间角色；照搬 custom emoji 需要新增权限域或引入治理，超出本轮。
- Rocket.Chat/Zulip 的匿名或公开图片 URL 与其“服务器/租户内可见”的假设绑定；Syncwave 是私聊/群聊，应使用 Files 的鉴权访问，不应照搬公开 URL。
- Stoat 把文件记录作为公共资产抽象，但 `find_and_use_attachment` **未验证上传者**，这在多人/猜 ID 攻击下危险；Syncwave 的 Files/消息绑定必须验证操作者权限。
- Matrix 的 `m.sticker` 不进入 Synapse 的专用目录；这支持“贴纸消息是普通房间事件的媒体引用”，而不是需要服务端 pack 目录。

### 3.3 消息内容与客户端渲染

| 项目 | 消息中的表示 | 渲染方 | 改名/删除影响 | 客户端缓存/同步 |
| --- | --- | --- | --- | --- |
| Mattermost | 文本内的 `:name:` | 客户端 + 按名字拉取 emoji map | 改名/删除会让历史文本解析不到图片；reaction 被删；客户端有不存在名单 | 登录/启动分批拉取；WebSocket `emoji_added` 等热更新 |
| Rocket.Chat | 文本内的 `:name:` | 客户端 `customRender` | 改名更新 registry/最近；硬删后历史短码失效 | 登录拉全量 + `emoji.updateCustom/deleteCustom` 流事件 |
| Zulip | 正文文本由服务端 markdown 渲染为 `<img>`；reaction 以 `emoji_code=ID` 稳定引用 | 服务端渲染 + 客户端显示 | 名称解析依赖 active emoji；reaction 用 ID 可抵抗改名；删除后新 reaction 拒绝 | 客户端保留 realm emoji 列表 + 事件 |
| Stoat | 正文 `:<emoji_id>:`；消息保存 ID | 客户端解析 ID | 删除置 Detached，历史消息仍可持有 ID；可用性/权限由消息校验时检查 | 服务器按 parent 列 emoji；无客户端目录同步细节在本仓库 |
| Matrix/Synapse | `m.sticker` 事件，content 中 `body/url/info` 引用 mxc 媒体 | 客户端 | 事件 redaction/媒体仓库策略；无名字注册 | 随房间事件同步，无 pack 目录 |

### 3.4 最近使用/收藏

| 项目 | 最近使用 | 收藏 | 跨设备 | 计数/顺序 |
| --- | --- | --- | --- | --- |
| Mattermost | 用户偏好 JSON | 无 | 是（服务端偏好） | usageCount，最多 27，按使用次数排序；旧本地数据迁移 |
| Rocket.Chat | localStorage | 无 | 否 | recent 队列 27；frequent 计数（+5/-1，封顶 100） |
| Zulip | 由已加载消息 reaction 实时推导 | 无 | 否（每次加载重建） | 加权分数、最多 30、按行阈值 |
| Stoat | 无（本地仓库未检出） | 无 | — | — |

结论：**最近使用**在本地 3 个项目都有直接行为，但只有 Mattermost 服务端持久化；**收藏**在本地没有实现。外部固定 commit 中 Signal Desktop、Telegram Web、TDLib 有直接收藏实现，Signal/Telegram/Cinny 有 pack 实现（详见第 6 节）；外部调研后“收藏”可冻结，但要注意 Telegram Web 与 TDLib 同属一个生态，若要求 3 个彼此独立的 IM 产品还需补证。

### 3.5 删除与引用策略对照

- **Mattermost**：先软删记录（`deleteat`），文件移走、reaction 清理，历史消息文本保留。风险是历史消息中的 `:name:` 与 reaction 寿命绑定；同步端需处理“删后不存在”。
- **Rocket.Chat**：硬删文件和记录，客户端从 registry/最近移除；最省空间但历史引用立即断裂，且没有 tombstones/墓碑状态。本调研不建议照搬。
- **Zulip**：只标记停用，保留文件/审计；reaction 用稳定 ID，停用后拒绝新增；消息渲染是服务端行为，旧 `<img>` 与停用事实的关系由渲染时解析决定。它展示了“稳定 ID + 软停用 + 审计”的方向，但不满足 Syncwave“文件归 Files 服务”的边界。
- **Stoat**：删除只是 Detached，文件保留；适合“消息历史仍可保留引用”的语义，但没有处理文件最终清理。
- **Files + Syncwave 消息的建议**：消息只保存 `file_id`，不保存文件名称、尺寸、字节或外部 URL；文件名/改名的失效面消失。Files 需要定义“文件仍被哪些业务对象引用、何时可清理、撤回是否释放引用”的 lifecycle。删除一个**个人表情集合条目**与删除**文件**必须是两件事：前者不让历史消息消失，后者不能让历史消息引用悬挂；具体由 Files 契约冻结，Collaboration 不做硬删除级联。

## 4. 适配方案

### 4.1 复用现有事实

- 复用 `messages.content_type/content` 承载表情/图片消息：不新增 `messages` 列，不建 `message_files` 冗余表（消息中的文件引用若只有一个 ID，放在 content 足够；Files 负责文件事实）。`messages` 的 `content_type` 约束是 1–64 字符，无迁移；应用层白名单需要从 `text/plain` 扩展为 Wave 3/4 冻结的内容类型集合。
- 复用 Files：图片字节、MIME、尺寸、所有者、访问授权、引用/清理、缩略图/转码都在 Files owner；Collaboration 只验证并保存 `file_id`。禁止在 Collaboration 数据库复制 `width/height/mime/size/url`，禁止另建 emoji 图片 bucket。
- 复用现有消息链路：`client_msg_id` 幂等、`request_hash`、`room_seq`、room lock、`room_events`、`outbox_events`、`/sync` 的 `MessageView` 已包含 `content_type/content`。只要文件引用在 content 中，发送、历史、after_change、撤回、重连无需新的同步维度。
- 复用现有 UI 缓存：消息仍是 TanStack Query 实体；Files 文件信息由 Files API/TanStack Query 查询；最近使用是本地交互状态（Zustand/IndexedDB），不造第二正式实体 store。

### 4.2 需要的新表/字段候选（若有）

#### 推荐路径：**不复制文件元数据；文件/用户文件引用优先归 Files；收藏归属见 6.9**

| 候选 | 结论 | 理由 |
| --- | --- | --- |
| `messages` 新列 `file_id` | 拒绝 | 只有图片/表情/文件消息需要，会扩散到所有消息类型；用 `content` 引用文件 ID 即可；现有 `content` 已存 8192 字节内结构化内容 |
| `custom_emojis` 表 | 本轮拒绝 | 证据充分但为工作区级命名目录；需要全局名字唯一、上传/删除权限、目录同步、改名/删除对历史文本的影响；不是微信式个人表情的最小要求 |
| `user_sticker_favorites` 表 | 条件性推荐候选 | 外部 Signal/Telegram/TDLib 有直接 per-user 收藏实现（见 6.4–6.6）；若 Files 不能承担用户收藏/保存语义，这是最小关系。只存 user_id+file_id+时间，不复制文件元数据；必须接入现有 `/sync` 并冻结删除传播/游标，不能用一个孤立表冒充跨端收藏 |
| 文件元数据副本（`file_url/width/height`） | 拒绝 | 违反“Files 拥有文件元数据/不复制”的硬约束，且会与授权/删除状态不一致 |
| 命名 `sticker_packs` / `pack_items` / 商店 | 条件性候选（不纳入最小） | 外部 Telegram/Signal/Cinny/TDLib 有 pack 证据；但多 pack/共享会引入 pack 表、权限与同步。最小“我的表情”单列表不需要；若产品要命名多 pack，按 6.9 单独冻结，不做商店 |

若 Lead 决定采用下列扩展/回退方案（**均须在 Files 契约与相应门禁满足后再开工**），候选如下：

```sql
-- 候选 A：仅当采用 Slack 式“服务端命名自定义表情”时；无外键，雪花主键
CREATE TABLE custom_emojis (
    id bigint PRIMARY KEY,
    name text NOT NULL,
    file_id bigint NOT NULL,
    created_by bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    deactivated_at timestamptz,
    CONSTRAINT custom_emojis_name_shape CHECK (name ~ '^[a-z0-9_+-]{1,64}$')
);
CREATE UNIQUE INDEX custom_emojis_active_name_key
    ON custom_emojis (name) WHERE deactivated_at IS NULL;
CREATE INDEX custom_emojis_file_idx ON custom_emojis (file_id);
```

- `name` 规范化小写；`(name) WHERE active` 唯一性用 partial unique，比 Mattermost 的 `UNIQUE(name, deleteat)` 更直接（Zulip 0372 是可比证据）。
- `id` 需雪花，因为图片 URL/权限/潜在事件需要独立引用；`file_id`/`created_by` 无 FK，跨 Files/Identity 由服务校验和补偿；删除是软停用，文件名/图片仍在 Files，保留审计与历史渲染；是否随名字改名更新历史消息必须单独冻结（Zulip 用名称文本、Stoat 用稳定 ID、Mattermost 用文本 shortcode，三者行为不同）。
- 新表需要同步/目录事件，这会扩大 `/sync` 的范围；在未有稳定目录版本策略前不应先行建表。图片仍由 Files 存储，不复制元数据。

```sql
-- 候选 B（条件性）：Files 不能承担“用户表情收藏/保存”时；无外键、无文件元数据副本
CREATE TABLE user_sticker_favorites (
    user_id bigint NOT NULL,
    file_id bigint NOT NULL,
    favorited_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz,
    PRIMARY KEY (user_id, file_id)
);
CREATE INDEX user_sticker_favorites_list_idx
    ON user_sticker_favorites (user_id, favorited_at DESC, file_id DESC)
    WHERE deleted_at IS NULL;
```

- 无独立生命周期且不被其他实体引用，复合主键即可，不需要每行雪花 ID；`user_id`/`file_id` 都无 FK，由 Files 所有权/Authorization 与用户存在性检查；保存别人发给我的表情时需要 Files 的“复制/引用/授权”语义（或客户端下载再上传），否则会产生越权引用；历史消息删除不级联。
- 外部直接证据：Signal Desktop `favorite_stickers`（用 `packId+stickerId`、favorited/deleted 时间与 Storage Service 同步字段）和 Telegram Web/TDLib 的 server faved stickers；它们表明“收藏是用户级关系，不是文件元数据”。但 Syncwave 没有 Signal Storage Service/Telegram server 那种现成 user-state 通道；若 **收藏跨设备**，必须把该表的变化/删除纳入现有 `/sync`（新增用户状态 section、单调版本/游标与 WS 事件），并把 token/协议版本与 reset 契约一起冻结。`deleted_at` 仅用于跨端删除墓碑；纯本地收藏不能因此获得“服务端收藏”的说法。
- 该候选已有外部直接证据，但若评审要求 3 个彼此独立的 IM 产品实现，Telegram Web/TDLib 同属 Telegram 生态仍需补一个独立生态；且 `/sync` 扩展未设计，不能仅凭该表冻结实现。

#### 文件消息内容候选（不新增表）

如果 Wave 3 的图片/文件消息信封尚未表达“作为表情发送”，推荐的最小结构是 **只引用 Files 中的文件**：

- `content_type`：与 Wave 3 文件消息统一；若需要区分，候选值为 `sticker`（或文件消息信封中的 `sticker` 子类型）。这是用户可见语义扩展，需同步修改：
  - `collaboration::service::send_message` 白名单与校验；
  - 客户端 `shared/realtime/protocol.ts` 的 `content_type` 校验（目前硬编码 `text/plain`）；
  - `shared/api/chat.ts` 的发送 API 和 `model/pending.ts` 的待发；
  - 客户端对服务端帧的解析 `shared/realtime/protocol.ts`（会丢弃未知 content_type 的帧）；
  - 旧客户端的协议版本/重置策略。
- `content`：严格、固定、最小的引用，例如 `{"file_id":"<十进制雪花 ID>"}`；禁止携带 `url/mime/size/width/height/name` 等 Files 元数据，禁止客户端提交可执行 HTML。若 Wave 3 文件消息已经定义相同 JSON 信封，复用同一 shape，不要造两套。消息保存的 byte 长度仍受 8192 字节约束。
- 服务端必须验证：内容类型在允许集合、JSON 精确 schema（拒绝未知字段）、file_id 格式合法、发送者有权把该文件用于消息（由 Files 内部授权验证，详见下）；失败返回稳定 4xx，不写消息/事件/outbox。请求指纹继续覆盖 `content_type + 0x00 + content`，因此 sticker 重试必须发送完全相同的 `content_type` 与 content 字节。
- “独立 sticker 内容类型”现在有 Element Web（`m.sticker` + `MStickerBody`）、Cinny（`MessageEvent.Sticker`）、Telegram Web（sticker document）、Signal Desktop（sticker attachment）、TDLib 与 Synapse 的代码证据，满足 3 项目门禁。建议明确冻结 `content_type` 值（如 `sticker`）或向 Wave 3 文件消息信封加入可区分的 sticker 子类型；仍需按 4.3/6.9 处理协议版本、待发记录和旧客户端兼容。

### 4.3 发送、幂等、重试、离线、同步与撤回

**发送与文件绑定流程（需与 Files 契约一起冻结）**：

1. 客户端把图片上传到 Files（谁上传谁拥有；Files 负责尺寸/MIME/安全校验、owner 授权和对象存储）；返回 `file_id` 和授权状态。
2. 客户端发送消息，content 只带 `file_id`；房间锁/幂等/room_seq/outbox 全走现有 Collaboration 事务。
3. Collaboration 在事务内不得调用 Files/Identity 等外部服务。因此“发送者是否有权使用该文件”的校验必须作为事务前的受控授权/预留步骤，或在 Files 侧以可验证的授权票据/绑定完成；消息提交后 Files 才能绑定“file_id ↔ 消息”的引用。具体预授权/失败补偿契约由 Files 调研与 lead 冻结（**未决问题**）。
4. 收到消息的客户端经 Files 的鉴权下载/缩略图接口获取字节；消息正文不包含可公开访问的 URL。若文件被删除/无权限，消息仍保留但显示“无法显示表情/文件已不可用”，不得因此让历史消息消失或回滚 room_seq。

**与幂等/重试**：`message_hash` 已包含 content_type/content；同 client_msg_id 同 content 重试返回原 ACK，不同 content/file_id 返回 409。客户端本地 pending 目前把 contentType 固定为 `text/plain`（`pending.ts:14,60`）且发送 API 硬编码（`chat.ts:144`）；实施时必须把 `content_type` 持久化到待发记录，重试原样发送。不要在上传失败/内容未知时自动重发消息；文件上传与消息发送是两步，各自有明确结果。

**离线渲染**：历史/同步中的消息只带 file_id；离线时没有文件字节就无法显示贴纸图片，UI 应显示占位/缓存（客户端可缓存已下载文件字节，但不要把字节写进消息或同步内容）。预览不得依赖外部 URL；旧 Vue 的 DiceBear 外链就是反面例子。

**同步/撤回**：
- 发送、历史、`after_change`、`message.updated` 和 `last_message` 已经带/可带 `content_type/content`，无需新增同步表或 per-file 同步游标；文件不可用是独立于消息版本的外部状态，不要用 `/sync` 伪造文件版本。
- 撤回走现有路径：`content=''`、version+1、保留 `content_type`、`recalled_at/by`；渲染先判断撤回，再解析内容。文件引用是否释放由 Files lifecycle 决定，不在消息撤回事务中跨服务删除。
- 若出现独立 sticker 内容类型，当前客户端对未知帧的拒绝会造成实时消息丢失；必须更新 parser 并处理协议版本/重置，不能依赖事后校准掩盖丢弃。

### 4.4 安全建议

- 仅接受安全图片格式（PNG/JPEG/GIF/WebP；可选动画 WebP），由 Files 解码验证真实类型，不信任客户端 MIME/扩展名；**拒绝 SVG、HTML、XML、脚本型内容**（Zulip `mime_types.py:51-54` 明确禁止 SVG/HTML；Rocket.Chat 虽会把 SVG 转 PNG，但存在解析面，最小方案直接拒绝更简单）。尺寸/像素/帧数/时长限制至少取 Mattermost/Zulip 的保守值：建议 ≤512 KiB 输入、解码像素与动画帧有上限（参考 Mattermost 70 帧、Zulip 90M 像素）、输出 ≤512×512（emoji 128×128 可作内置表情风格），由 Files 统一执行并在错误信息返回稳定 code。
- 不在消息中接受任何可执行 HTML 或外链；新 renderer 用图片组件按 file_id 请求 Files，禁止 `dangerouslySetInnerHTML`/旧式 `insertHtmlAtCursor`。对文件名/附件名做展示转义。
- 访问控制：图片不得直接公开 bucket/CDN；使用 Files 的鉴权或短期签名；`Cache-Control` 以授权撤销为先，避免像 Rocket.Chat/Zulip 那样公开一年缓存，除非明确产品风险。响应加 `X-Content-Type-Options: nosniff`，`Content-Disposition: inline` 仅用于安全图片；缩略图/转码输出重新编码。
- 权限：文件所有者/房间访问由 Files 与 Collaboration 的授权契约保证；不得直接信任客户端给的 file_id 或 URL；Stoat 未校验上传者的问题不能复制。发送者只能绑定自己有权使用的文件，房间成员仅能读取其可见消息引用（同 join_seq/成员撤销语义），被移除成员不能通过旧消息继续下载文件；具体由 Files 权限与消息访问校验共同覆盖。
- 防止资源滥用：对上传做认证、基本配额/大小/像素限制；不在本轮建内容审核/病毒扫描平台，但安全拒绝和限额是必需的。

### 4.5 查询、索引与 EXPLAIN 关注点

若 Files 承担收藏，Collaboration 侧 **不产生新的运行时 SQL/索引**；若收藏落到候选 B，则会产生下列新查询，必须补查询清单与真实 EXPLAIN：

- `messages` 的读写路径不变；`content_type` 没有查询过滤，新增 content JSON 只影响 `content` 大小，继续由 `(room_id, room_seq)` 索引服务历史和同步；已有限制 8192 字节，file_id JSON 很小，不改变扫描计划。
- 新增/受影响的运行时查询主要是 Files 的文件元数据/授权查询（由 Files brief 的查询清单负责，代表性数据 10 万文件；本 brief 不设计和冻结其表）。消息渲染不得为每条消息发一次 Files 请求（禁止 N+1）；应采用批量 file_id 查询/客户端缓存（Mattermost 按文本名批量 200 的方式可作为异步批量参考），并在真实数据下测端到端延迟。
- 当前消息的发送/历史/同步/撤回 SQL 在被本 Wave 改动后必须重新保留查询清单与 EXPLAIN 证据；不要因“没改表”跳过受影响的整条链路测试。
- 若未来采用候选 A `custom_emojis`：点查 `WHERE name = $1 AND deactivated_at IS NULL` 用 partial unique 索引；列表用 `WHERE deactivated_at IS NULL AND id > $cursor ORDER BY id LIMIT n` 或按 name 的 keyset；前缀搜索若做，需要明确的 `text_pattern_ops`/范围条件，不能对 1 万+ emoji 表做无界全表扫描/排序。预期 `Index Scan`，点查 P99 ≤5ms、列表 ≤10ms；必须补实际 EXPLAIN；不要为每个消息内 shortcode 在循环中查库。
- 若采用候选 B `user_sticker_favorites`：列表查询 `WHERE user_id = $1 AND deleted_at IS NULL ORDER BY favorited_at DESC, file_id DESC LIMIT n` 使用部分索引 `(user_id, favorited_at DESC, file_id DESC)` 并做 keyset；写入以 `(user_id,file_id)` 幂等；墓碑清理按保留窗口批量、有界；无 FK 时靠 Files/清理任务维护孤儿检查。若跨端同步需要读取 change set，必须有单调版本/游标并建对应索引，不能以 OFFSET 或全表 `updated_at` 扫描替代；该同步索引与 token 版本一起冻结前不能声称收藏可跨端。

### 4.6 API/事件/UI 草案（UI 细节交由 UI 调研）

- API：主路径不新增 Collaboration 表情接口；沿用图片/文件消息发送接口和 Files 上传/读取接口。若要冻结文件消息信封，在服务端拒绝不合法 content 并映射稳定错误码（现有 `invalid_content_type` 可复用；新增内容校验错误需稳定 code）。若回落到候选 B，则需增加最小 favorites 读取/添加/删除接口，并与 `/sync` 的同一用户状态契约一起冻结，不能只加一个无同步/无删除传播的 HTTP 端点。
- 事件：沿用 `message.created`/`message.updated`；不新增 emoji catalog 事件。Files 文件失效/删除不应作为消息内容版本修改，除非产品明确要“消息内文件失效提示”。
- UI（只给约束）：输入端 emoji 按钮与选择器、最近列表；图片表情选择经 Files 上传后发送；渲染使用图片组件；离线/失败/无权限/已撤回状态有明确占位；键盘/焦点/44px/屏幕阅读器由 UI 调研冻结。沿用既有 shadcn/Tailwind/TanStack Query/Zustand，不引入表情专用 UI/缓存框架。

### 4.7 替代方案比较

| 方案 | 内容 | 新增表/字段 | 证据 | 成本/风险 | 结论 |
| --- | --- | --- | --- | --- | --- |
| **A 推荐（最小可用）**：内置 emoji + 独立 sticker 消息 + Files 图片 + 服务端个人收藏（Files 或候选关系表）+ 本地最近 | 单列表“我的表情”；无命名字典/多 pack；消息只引用 file_id | 优先无新增 Collaboration 表；若 Files 不承担收藏则 `user_sticker_favorites`；复用消息类型（新增 sticker 内容类型/值） | 内置 3+；最近 3+，外部 Signal/Telegram/Cinny/TDLib；独立 sticker 消息 5+；收藏 Signal/Telegram/TDLib | 需 Files 保存/引用授权；收藏跨端须接 `/sync`；协议兼容 | **采用（待 Files/sync 契约冻结）** |
| B Slack 式自定义 emoji 目录 | 全局/服务器命名图片 emoji，文本 `:name:` | 新 `custom_emojis` 表 + partial unique + 同步/权限 | 4 本地项目（Mattermost/Rocket.Chat/Zulip/Stoat） | 全局命名与权限缺失、历史消息/改名/删除、目录同步、SVG/安全 | **本轮拒绝**；如用户确认要团队自定义 emoji，再做独立 change |
| C 服务端个人收藏表 | 每用户 file_id 列表，跨端 | `user_sticker_favorites`（file_id 引用，无文件元数据） | 外部 Signal Desktop、Telegram Web、TDLib（3 代码库，2 个生态） | 需 Files 保存/引用授权；跨端同步/删除/配额/越权；`/sync` 扩展 | **最小可用需要收藏；实现上优先 Files 列表，否则采用该候选并把同步契约一起冻结** |
| D 命名多 pack / 共享 / 商店 | pack 名称/封面/排序、导入分享、商店 | `sticker_packs`/`pack_items` 等 | 外部 Telegram Web/TDLib、Signal Desktop、Cinny（3 代码库）+ Element Web 只委托 widget | 扩大同步/权限/表数量；非最小可用；商店/付费无证据 | **不纳入最小**；若产品明确要多 pack，单独 slice 冻结；商店/付费拒绝 |

### 4.8 测试建议（供后续验收计划）

- **纯函数/规则**：内容类型白名单；sticker content 精确 schema、拒绝未知字段/文件元数据/外链；file_id 格式；内容大小边界；最近列表去重/上限（27）/账号隔离/删除或不可用文件的清理；未知 content_type 的渲染回退；撤回优先于内容解析。
- **真实 PG/消息链**：同 client_msg_id + 同 content_type/content 重试只产生一条消息并回转原 ACK；同 key 不同 file_id/content_type 返回 409；非成员/被禁言不能新发；发送后历史/`after_change`/`/sync`/`last_message`/Outbox payload 携带相同 content_type/content；撤回清空 content、保留 content_type、version+1；并发发送不重号；离线重连后补齐；待发 IndexedDB 重试保持 content_type/content 一致（比对 request_hash）。
- **Files 集成（真实 MinIO）**：上传/读取/缩略图鉴权；发送者无权引用他人文件被拒绝；房间成员可读、非成员/被移除/重入 join_seq 规则正确；文件删除/撤回后的历史占位；跨服务失败/超时/补偿不产生悬挂消息引用；无平行存储/无元数据副本的 schema 检查。
- **安全**：SVG/HTML/伪装 MIME、超大文件/像素炸弹、GIF 帧数/时长、重复/压缩炸弹、非法文件名、外链 URL、协议帧未知字段、跨用户 ID 引用；确保旧客户端协议兼容行为经显式测试（不能被静默丢帧掩盖）。
- **同步/协议**：若新增 content_type，更新 `shared/realtime/protocol.ts` 的硬编码校验并测试旧客户端/新服务端的兼容策略与 `reset_required` 流程；不做只更新 HTTP 不更新实时解析的半套实现。
- **UI/E2E**：插入/发送/接收/离线加载/撤回/失败重试/文件不可用/键盘与读屏；真实 Electron 与 CSP 下 Files 图片加载（由 UI/Electron 验收承担）。
- **性能**：推荐路径不增 SQL，但需对受影响的发送/历史/同步消息链路复测既有 EXPLAIN/P99；文件相关接口按 Files 的 10 万文件、1/5/10 并发验收；如新增候选 A/B 表，再按 4.5 做真实 EXPLAIN 与 5ms/10ms 目标。

## 5. 未决问题、风险与不建议照搬

### 5.1 未决问题

1. **Files 契约**：Files 是否支持按 owner/用途列出用户表情文件、是否支持把收到的表情保存为自己的文件/引用、如何把文件与消息引用绑定并定义删除/清理/撤回生命周期、消息发送前如何在“不在事务内调用外部服务”的约束下验证发送者文件权限、接收者如何授权读取。此问题不解决，不能冻结“收藏/自建表情”的端到端方案。
2. **独立 sticker 内容类型与协议兼容**：外部至少 5 个代码库有独立 sticker 语义，三项目证据缺口已补齐；但若 Wave 3 文件消息信封已能表达表情，也可复用其信封并加可区分子类型。必须冻结 `content_type` 值、客户端实时 parser、待发 IndexedDB 记录和旧客户端版本/reset 策略；不要同时维护两套文件消息格式。
3. **产品语义确认**：“自定义表情”在 Syncwave 是用户个人图片表情，还是团队可命名 `:name:` 目录？本 brief 按微信式个人图片表情推荐；若用户要后者，需单独 change（权限/治理/目录同步/删除策略）。
4. **收藏/我的表情的归属与跨端**：外部实现（Signal 的本地表+Storage Service、Telegram/TDLib 的服务端列表、Cinny 的 account data）都证明收藏应是用户级持久状态。Syncwave 首选由 Files 拥有用户表情文件/引用列表（不新增 Collaboration 表，收藏跨端通过 Files 数据）；若 Files 不承担，则须新增候选 B 表并把收藏变化纳入现有 `/sync`（包括删除墓碑、游标、token 版本/重置、WS 失效/更新事件）。仅本地收藏只能作为明确降级，不能声称跨端；相关证据与布局见 6.9。
5. **协议兼容与 reset**：新增内容类型会让当前客户端实时 parser 拒绝整帧；采用何种协议版本策略/旧客户端重置策略需 lead 与 Realtime/Web owner 一起冻结。
6. **文件不可用/删除的 UI 与消息语义**：是否显示“文件已不可用”、是否允许重新上传、撤回是否触发文件引用释放、是否保留墓碑；需与 Files、撤回调研协同。
7. **图片处理边界**：是否允许动画 WebP/GIF、EXIF 清除、重新编码、尺寸/字节/帧数上限、谁执行（Files 服务）；本 brief 仅给保守参考值，不能由客户端自行验证后信任。
8. **命名自定义 emoji（若后续做）**：目录事件是进入 `/sync` 还是单独快照+事件、名字删除/改名后历史消息如何渲染、消息内名称解析的去重与权限、全局管理员缺失如何解决。
9. **命名多 pack（若后续做）**：是否需要多个自定义起名的 pack、封面/排序/共享、导入/导出与房间级权限；外部 Telegram/Signal/Cinny 有实现，需另立变更，不与“我的表情”单列表混为一谈。

### 5.2 风险与不建议照搬

- **不要照搬 Mattermost/Rocket.Chat/Zulip 的图片存储位置**：它们把 emoji 字节放在各自文件存储/专用目录；Syncwave 必须由 Files 负责字节/元数据/授权，Collaboration 只存 file_id。
- **不要照搬 Rocket.Chat 的公开静态 emoji URL 和宽松类型校验**：其源码没有 emoji 专属大小上限，注释承认可上传视频；`/emoji-custom` 公开缓存一年。Syncwave 应鉴权、限制大小/格式并结合 Files 的安全处理。
- **不要照搬 Stoat 的 `find_and_use_attachment` 授权逻辑**：它仅按 id/tag 取未使用文件并绑定，未验证上传者是调用者；会允许猜 ID 的越权引用。
- **不要照搬 Mattermost 的“名称文本 shortcode + 删除 reaction”**：Syncwave 最小方案用稳定 file_id 引用，避免名字/改名/删除导致历史消息语义漂移；如未来做 `:name:` 目录必须显式冻结这些策略。
- **不要照搬 Zulip 的公开图片 URL/依赖可枚举性防护**：Syncwave 私聊/群聊应优先访问控制；文件 URL 不可被当作公开资源。
- **不要照搬 Zulip/Mattermost 的“全部 emoji 预取/渲染时名称解析”复杂度**：如果没有命名目录，这些都不需要；如果未来有，需批量化并测同步/缓存性能。
- **不要把“最近使用”包装成“收藏”**：本地只有最近/常用证据，收藏在本地无实现、在外部 Signal/Telegram/TDLib 有实现；文档与验收不能把 recent 当 favorites，也不能把 `/emoji-custom` 公开图片当文件授权。
- **不要照搬 Signal/Telegram 的 packKey/加密 pack/CDN 模型**：Signal 的 packId+packKey 下载解密和 Telegram 的服务端 sticker set 是它们媒体分发/加密架构的一部分；Syncwave 已有 Files/MinIO 作为唯一文件源，应统一用 `file_id` 引用并由 Files 管理授权/生命周期，不在消息中存 packKey、加密路径或外部 URL。
- **不要让收藏/最近使用成为新的客户端本地事实源或第二套同步**：收藏若跨端必须归入 Files 或纳入现有 `/sync`；最近使用是本地交互状态，不进入消息/同步/官方缓存；服务端不得再按设备维护“最近使用”投影。
- **不要照搬 Signal 的每消息复制贴纸字节**：Signal 在消息附件中持有 sticker 数据以支持离线/引用；Syncwave 应让 Files 以唯一文件记录/对象引用计数保证消息可用，避免重复图片存储与元数据不一致。
- **不要依赖外部图片 URL**（旧 Vue 的 DiceBear SVG 数组）：CSP、离线、隐私、资源失效与注入风险都不满足；新 renderer 必须使用 Files。
- **不要过度设计**：不建表情商店、付费、pack 目录、pack 导入/分享、公开表情互联网、通用偏好服务；没有证据和真实需求的表/字段不加。

### 5.3 主要风险

- 若 Files 授权/文件生命周期设计过晚，Wave 3 的图片/文件消息与 Wave 4 的表情包会返工；建议 Wave 3 冻结文件消息封套时同时确认“消息引用文件、发送前/后授权、删除/撤回/清理、无权/离线显示”的最小语义。
- “表情包”和“自定义表情”在用户语言中含义可能不同；若产品实际需求是命名自定义 emoji 目录或多 pack/共享/跨端最近使用，本 brief 的建议范围需由 lead 复核，并通过补充调研/OpenSpec 变更，而不是在实现中临时扩张；本次外部调研已补齐 pack/收藏/recent 的直接代码证据，但服务器侧的设计仍是我们要自己冻结的部分。
- 当前客户端协议解析对 `content_type` 的硬编码是新内容类型的主要兼容风险；半套更新会造成实时丢帧但同步历史可见的不一致状态。

## 6. 外部开源客户端/服务端固定 commit 补充调研（2026-12-16）

### 6.0 取证方式与版本

外部代码以固定 commit 从 GitHub 拉取到临时目录只读审查（Element Web、Cinny、Telegram Web、Signal Desktop、whatsmeow 为浅克隆；TDLib 按固定 commit 取相关文件），**未写入产品代码、未添加依赖、未提交**。下表行号均对应所列 commit。TDLib 是 Telegram 官方客户端库（非独立 UI 客户端），whatsmeow 是 WhatsApp 协议库（非 UI 客户端）；Signal Android、Telegram Desktop 未在本次复查。`element-synapse` 是 Synapse 服务端分支；Element Web 当前 commit 没有 image pack 实现，pack UI 委托给 `m.stickerpicker` widget。

| 项目 | 仓库 | HEAD | 取证日期 |
| --- | --- | --- | --- |
| Element Web | https://github.com/element-hq/element-web.git | `c54240c40b00f614408cab6c748c66c43f9cb39b` | 2026-12-16 |
| Cinny | https://github.com/cinnyapp/cinny.git | `f26b6dd7d25cea7c04ccb77537e095a3304b32df` | 2026-12-16 |
| Telegram Web（tweb） | https://github.com/morethanwords/tweb.git | `e37907d1a27e39f07743571e68fbf13aa803f7c7` | 2026-12-15（仓内 HEAD 日期 2026-12-14） |
| Signal Desktop | https://github.com/signalapp/Signal-Desktop.git | `9ba3cfacff19d30252eb1e6006315ab8040180f2` | 2026-12-10 |
| TDLib | https://github.com/tdlib/td.git | `ba53e6aefe05047ca11c476bfad519c5d580e7d5` | 2026-12-16 |
| whatsmeow（补充协议库） | https://github.com/tulir/whatsmeow.git | `64f1e9c15737f51202c4150196eeb804e9ec410c` | 2026-12-16 |

### 6.1 Element Web：`m.sticker` 消息 + 外部 stickerpicker widget

| 路径:行号 | 观察 |
| --- | --- |
| `apps/web/src/widgets/WidgetType.ts:12` | 定义 `m.stickerpicker` widget 类型 |
| `apps/web/src/utils/WidgetUtils.ts:383-420` | stickerpicker 是**用户 widget**；从 `m.widgets` account data 读取/删除，服务端只存通用 account data |
| `apps/web/src/components/views/rooms/Stickerpicker.tsx:161-183,235-307` | 选择器本体只是把 widget URL 放进 iframe（`AppTile`）并传递给外部 widget；没有本地 pack/收藏/最近列表 |
| `apps/web/src/stores/widgets/WidgetMessaging.ts:399-414` | 仅当 widget 有 `StickerSending` capability 时接受 `action: send sticker` 并 dispatch `m.sticker` |
| `apps/web/src/components/views/elements/AppTile.tsx:567-585` | 校验 widgetId/capability 后 dispatch `post_sticker_message`；失败只记录警告 |
| `apps/web/src/ContentMessages.ts:402-415` | 通过 Matrix SDK `sendStickerMessage` 发送 room 事件，内容为 sticker URL/info/text |
| `apps/web/src/components/views/messages/MessageEvent.tsx:80,220-234,288-294` | `m.sticker` 映射到 `MStickerBody`；只校验 mimetype 是 image，校验失败回退为 file body |
| `apps/web/src/components/views/messages/MStickerBody.tsx:19-45,66-80` | 渲染贴纸为无下载栏/无 banner 的图片，tooltip 用 `body` |
| `apps/web/src/stores/message-preview/previews/StickerEventPreview.ts:16-25` | 消息列表预览读取 `m.sticker` 的 `content.body` |
| `apps/web/src/emojipicker/recent.ts:16-30,63-89`、`apps/web/src/emojipicker/EmojiPickerWithRecents.tsx:13-38` | **Unicode emoji** 最近使用经 SettingsStore 账户级设置（Matrix account data 类型）持久化；保存 100 条、按 usageCount 排序、显示最多 24 条；没有 sticker recent |

结论：Element Web 只负责发送/接收 `m.sticker` 与嵌入外部 stickerpicker；**没有 ImagePack 数据模型、没有 sticker 的 pack/favorites/recent 存储**（全仓检索 `m.image_pack`/`im.ponies.*` 无实现）；Unicode emoji 的 recent 另有账户数据实现（100 条存储/24 条显示）。pack 的账号/内容/收藏由外部 widget（不在本仓库）负责；服务端只持久化 `m.widgets` account data、房间 `m.sticker` 事件和媒体。它证明“sticker 是独立房间消息语义、pack UI 可外置”，不提供 Syncwave 可直接复用的 pack 服务端实现。

### 6.2 Cinny：Matrix MSC2545 Image Packs

| 路径:行号 | 观察 |
| --- | --- |
| `src/app/plugins/custom-emoji/types.ts:12-50` | 定义 `ImageUsage`（emoticon/sticker）、`PackImage`（`url/body/usage/info`）、`PackMeta`（display_name/avatar_url/attribution/usage）、`PackContent`；顶部注明参考 MSC2545 |
| `src/app/plugins/custom-emoji/ImagePack.ts:17-86` | pack 包装类；支持从 account data 和 room state event 构造；按 usage 过滤图片；pack meta 含封面/名称；无独立 pack 表 |
| `src/app/hooks/useImagePacks.ts:23-82,171-196` | 用户个人 pack 读 `AccountDataType.PoniesUserEmotes`；全局启用 pack 由 `PoniesEmoteRooms` 映射到 room state；相关 packs 合并 user/global/room |
| `src/types/matrix/accountData.ts:19-20,38-39`、`src/types/matrix/room.ts:52,76,83` | 事件名：`im.ponies.user_emotes`、`im.ponies.emote_rooms`、房间 state `im.ponies.room_emotes`、消息事件 `m.sticker` |
| `src/app/components/image-pack-view/UserImagePack.tsx:26-40` | 用户修改个人 pack 通过 PUT account data `im.ponies.user_emotes`；服务端只校验通用 account data |
| `src/app/components/image-pack-view/RoomImagePack.tsx:28-75` | 房间 pack 通过 PUT room state event；需通过房间 state-event 权限（power levels）校验后才能编辑 |
| `src/app/features/room/hooks/useSendMessage.ts:203-237` | 发 sticker：从 mxc 下载图片/取 info，构造 `StickerContent {body,url,info}`，用 `MessageEvent.Sticker` 发送；消息里存的是媒体 URL 与 info，不是独立 file_id |
| `src/app/plugins/recent-emoji.ts:19-74` | 仅 **Unicode emoji** recent：account data `io.element.recent_emoji`，`[unicode, count][]`，按次数排序，写入前 `slice(0,100)`；服务端通过 `/sync` 同步账户数据 |
| `src/app/hooks/useRecentEmoji.ts:21-37`、`src/app/components/emoji-board/EmojiBoard.tsx:81-147,453` | recent 只用于 Emoji tab；Sticker tab 只按 image pack 的 `usage=sticker` 分组；无 sticker favorites/recent |
| `element-synapse/synapse/storage/schema/main/delta/27/account_data.sql:35-51` | Matrix 服务端只有通用 `account_data`/`room_account_data`（type + JSON），没有 pack/收藏专用校验或表；pack 语义是客户端约定 |

结论：Cinny 提供“用户个人 pack + 房间共享 pack + 跨端 account data/state 同步”的直接代码证据；图片 URL/info 直接写入 pack 内容（Syncwave 应改成只存 `file_id`，不复制 width/height/mime 等信息）。它没有个人收藏（逐贴纸 favorite）和最近 sticker，只把 recent 用于 Unicode emoji。

### 6.3 Telegram Web：服务端 sticker sets、favorites、recent

| 路径:行号 | 观察 |
| --- | --- |
| `src/layer.d.ts:5805-5846` | `StickerSet`：id、access_hash、title、short_name、thumbs、count、hash、installed flags；`messages.stickerSet` 含 set/packs/documents；sticker 是 Telegram document，不是通用文件引用 |
| `src/layer.d.ts:7295-7307,9055-9065` | `messages.recentStickers` 与 `messages.favedStickers` 都含 hash、packs、stickers（recent 还有 dates） |
| `src/layer.d.ts:3268-3269,3352-3353,26217,26234,26283-26284,26340-26341` | 协议方法/更新：`messages.getAllStickers`、`installStickerSet`/`uninstallStickerSet`、`getRecentStickers`/`saveRecentSticker`/`clearRecentStickers`、`getFavedStickers`/`faveSticker`；`updateRecentStickers`/`updateFavedStickers` 通知跨设备变化 |
| `src/lib/appManagers/appStickersManager.ts:42-46,87,111-135` | 本地缓存 key、`stickerSets` 本地 store、更新事件监听（NewStickerSet/RecentStickers/FavedStickers） |
| `src/lib/appManagers/appStickersManager.ts:213-259` | `getStickerSet` 先从账户本地 cache 读，未命中调 `messages.getStickerSet`，带回源数据保存 |
| `src/lib/appManagers/appStickersManager.ts:318-380` | recent：`messages.getRecentStickers` 拿服务端列表并保存文档；发送后本地 unshift 并调 `messages.saveRecentSticker`；失败/撤销时恢复；`unsave` 可删除 |
| `src/lib/appManagers/appStickersManager.ts:656-727` | favorites：`messages.getFavedStickers`；`getFavedStickersStickers` 缓存；`faveSticker` 用 OptimisticListChanges 先改 UI、再调 `messages.faveSticker`，失败回滚；读取服务端 faved limit |
| `src/lib/appManagers/appStickersManager.ts:767-812,881-886,1068-1077` | `installStickerSet`/`uninstallStickerSet`、`getAllStickers`、`clearRecentStickers` 都是服务端调用 |
| `src/lib/appManagers/appStoragesManager.ts:70-90` | 本地 `stickerSets` IndexedDB store；文档数据由文档管理器缓存 |
| `src/components/emoticonsDropdown/tabs/stickers.ts:328-369,470` | 选择器建立 `faved` 与 `recent` 本地分类；faved 由 `getFavedStickersStickers` + 服务端 limit，recent 由 `getRecentStickersStickers`；installed sets 由 `getAllStickers` |
| `src/components/emoticonsDropdown/tabs/stickers.ts:341,534-540`、`src/components/chat/input.ts:6256-6260` | recent UI 上限 20；发送 sticker 后调用 `saveRecentSticker`；recent/fav 可清空/移除 |
| `src/components/chat/contextMenu.ts:2463-2471`、`src/components/chat/input.ts:6190` | 消息上下文菜单收藏/取消收藏 sticker；发送 sticker 受 `send_stickers` 权限限制，按 `document.type === 'sticker'` 区分 |

结论：Telegram Web 是**服务端 pack、收藏、最近**的直接实现：用户收藏和最近使用都是服务端列表，客户端只做本地缓存和乐观更新，更新事件跨设备同步；pack/sticker 内容由 Telegram 服务端和文档缓存管理。Telegram 服务端源码非开源，这里能证明的是客户端调用的服务端 API 与语义，不包含服务端实现代码。Telegram Web 没有“商店/付费”在本段代码中的实现。

### 6.4 Signal Desktop：本地 SQLite + Storage Service 同步

| 路径:行号 | 观察 |
| --- | --- |
| `ts/sql/migrations/index.node.ts:489-536` | 本地 SQLite：`sticker_packs`、`stickers`（含 `lastUsed` 及 `stickers_recents` 部分索引）、`sticker_references(messageId, packId)`；这是本地库，不是同步服务端表 |
| `ts/sql/migrations/1860-favorite-stickers.std.ts:6-24` | `favorite_stickers(packId, stickerId, packKey, favoritedAtTimestampMs, deletedAtTimestampMs, status, storageID, storageVersion, storageUnknownFields, storageNeedsSync)`；主键 `(packId, stickerId)`，索引 `favoritedAtTimestampMs` |
| `protos/SignalStorage.proto:350-396,54-59,73-86` | `InstalledStickerPackRecord`、`FavoriteStickerRecord`（packId/packKey/stickerId/favoritedAt/deletedAt）；Storage Service item types `STICKER_PACK=6`、`FAVORITE_STICKER_PACK=11`；说明 favorites 是加密 Storage Service 记录的一部分 |
| `ts/types/Stickers.preload.ts:86-104,137-148`、`ts/util/Stickers.std.ts:6-7` | 收藏状态 known/installed/error/deleted；packId 16 bytes、packKey 32 bytes；上限 `MAX_FAVORITE_STICKERS=500`、`MAX_STICKERS_PER_PACK=1024` |
| `ts/textsecure/WebAPI.preload.ts:4195-4231`、`ts/types/Stickers.preload.ts:563-602` | sticker 和 manifest 从 Signal CDN 按 packId 拉取，pack 内容加密，客户端用 packKey 派生密钥解密；不是服务端数据库 API |
| `ts/state/ducks/stickers.preload.ts:323-363,365-425`、`ts/shims/textsecure.preload.ts:11-39` | 安装/卸载 pack 写本地状态并发送 sticker-pack sync message；也触发 `runStorageServiceUploadJob` 做 Storage Service 同步 |
| `ts/state/ducks/stickers.preload.ts:454-475` | 使用 sticker 时 `updateStickerLastUsed` 更新本地 `lastUsed`（recent 是本地数据源） |
| `ts/sql/Server.node.ts:7986-8005` | `getRecentStickers` 查询 `lastUsed > 0 AND pack.status='installed'`，按 lastUsed 降序，默认 limit 24；recent 未从服务端同步 |
| `ts/state/ducks/stickers.preload.ts:509-565,585-592` | 收藏/取消收藏：上限检查、写 favorite_stickers、必要时立即下载收藏所需 sticker、`storageNeedsSync` 时 `runStorageServiceUploadJob`；失败/移除有回滚/重载 |
| `ts/sql/server/stickers.std.ts:138-217,291-378,421-467` | 读取/连接 favorites 与 stickers；`addFavoriteStickerFromStickerRef` 保存 packKey 与 `status`；取消收藏写 `deletedAtTimestampMs`（墓碑）并设 `storageNeedsSync` |
| `ts/services/storage.preload.ts:143-159,766-824`、`ts/services/storageRecordOps.preload.ts:861-894,2811-2946` | 把 favorites/packs 写入 Storage Service；合并远端 FavoriteStickerRecord 时处理远端删除墓碑、隐藏/卸载、过期清理、安装收藏 |
| `ts/types/Stickers.preload.ts:1350-1404,1406-1451` | 消息发送前把 sticker 内容复制为 attachment（可复用已有 hash）；pack 引用/收藏存在时，卸载最后引用不会删除 pack 文件 |
| `ts/components/fun/panels/FunPanelStickers.dom.tsx:131-150,211-338`、`ts/components/conversation/TimelineMessage.dom.tsx:254-260,368-373` | UI 分区为先 Favorites、再 Recents、再 installed packs；消息菜单可 favorite/unfavorite sticker |

结论：Signal Desktop 的核心模型是：**pack 由本地 SQLite 保存，pack 清单/媒体从 CDN 按 packId+key 加密下载；installed/uninstalled/favorites 通过 SyncMessage 与加密 Storage Service 跨端同步；recent 纯本地 `lastUsed`（limit 24）；消息持有 pack/sticker 引用并复制 attachment，收藏可来自尚未安装的 pack**。这验证了“收藏是用户级关系、最近可本地、收藏需处理墓碑与跨端合并”。它比 Syncwave 需要的复杂（packKey、CDN、加密 Storage Service、本地复制字节），不应照搬这些基础设施，但语义可借鉴。

### 6.5 TDLib：Telegram 官方客户端库的服务端收藏/最近

| 路径:行号 | 观察 |
| --- | --- |
| `td/generate/scheme/td_api.tl:16747-16791,16801-16830` | API：`getInstalledStickerSets`/`changeStickerSet`；`getRecentStickers`/`addRecentSticker`/`removeRecentSticker`/`clearRecentStickers`；`getFavoriteStickers`/`addFavoriteSticker`/`removeFavoriteSticker`；规则：收藏/最近只接受属于 sticker set 的贴纸或 WEBP/WEBM，emoji sticker 不可加入 favorite |
| `td/telegram/StickersManager.cpp:469-598` | recent 的 MTProto 查询/保存/清空（`messages.getRecentStickers`/`saveRecentSticker`/`clearRecentStickers`）及失败重载 |
| `td/telegram/StickersManager.cpp:600-686` | favorite 的 MTProto 查询/收藏/取消（`messages.getFavedStickers`/`faveSticker`）及 file reference 失败修复 |
| `td/telegram/StickersManager.cpp:9299-9347` | recent/favorite 列表保存到本地 SQLite（`ssr0/ssr1`、`ssfav`）；recent 默认 limit 200、favorite 默认 limit 5，从服务器 option 更新并裁剪；用户可手动收藏 |
| `td/telegram/StickersManager.cpp:9349-9494` | favorite 加载：先读本地 DB `ssfav`，空则拉服务端；按 limit 裁剪；服务端 hash/unchanged 协议；收藏列表在服务端是权威并可增量刷新 |
| `td/telegram/StickersManager.cpp:9510-9604,9659-9680` | 添加 favorite 时校验 sticker 类型/来源、不能是 custom emoji、不能是 web sticker；插到最多 limit 的顶部并写本地 DB，再调服务端 `faveSticker`；移除同理 |

结论：TDLib 独立验证了 Telegram 服务端 favorites/recent/installed sets 语义，并展示本地 SQLite 缓存（离线可用）+ 服务端 hash/更新同步。它是官方客户端库而非 UI 客户端，不能提供 UI/商店证据；但作为第三个代码库，支持“收藏是服务端用户级列表、允许跨端并维护 limit”。

### 6.6 WhatsApp whatsmeow（补充协议库）与本地实现边界

| 路径:行号 | 观察 |
| --- | --- |
| `appstate/keys.go:39-52` | WhatsApp app-state 索引 `favoriteSticker`、`removeRecentSticker`，说明收藏与最近 sticker 是跨设备 app state patch 的一部分 |
| `proto/waSyncAction/WAWebProtobufSyncAction.pb.go:7558-7705` | `StickerAction` 带 `IsFavorite`、file hash、media key、mimetype、dimensions 等字段，通过 sync action 在设备间传播 |
| `proto/waHistorySync/WAWebProtobufsHistorySync.pb.go:648,659` | history sync 包含 `recentStickers`、`favoriteStickers` 字段 |

这是协议层证据，不是 UI 客户端实现，不用于替代 3 个客户端代码库计数；它说明“收藏/最近跨端”在 WhatsApp 也走同步 action，而不是文件服务元数据修改。

### 6.7 外部项目对照：pack、收藏、最近、同步与服务端责任

| 项目 | pack 存储/归属 | 个人收藏 | 最近使用 | 跨端同步 | 消息内容 | 服务端责任/用户上传 |
| --- | --- | --- | --- | --- | --- | --- |
| Element Web | 无本地 image pack；stickerpicker user widget（`m.widgets` account data） | 无 | 无 sticker recent；Unicode emoji recent 存账户级设置/account data（存 100、显示 24） | widget 配置/recent 走 account data/Matrix sync | `m.sticker` 房间事件，媒体 URL/info | 仅通用 account data、房间事件和媒体；pack 由外部 widget 管 |
| Cinny | User pack 存 account data `im.ponies.user_emotes`；房间 pack 存 room state `im.ponies.room_emotes`；启用列表存 `im.ponies.emote_rooms` | 无逐贴纸 favorite；个人 pack 可视为自建集合 | 无 sticker recent；仅 Unicode emoji recent 存 account data `io.element.recent_emoji` | Matrix account data/room state 同步 | `m.sticker` 事件，content 带 mxc URL/body/info | 仅通用 account data/state 与媒体；无 pack 校验；用户可自建/上传 pack |
| Telegram Web | 服务端 sticker sets（documents/metadata） | 服务端 faved stickers API + 本地缓存 + 乐观更新 | 服务端 recent stickers API（限 20 UI 显示）+ 本地缓存 | 服务端列表 + update 事件 | Telegram sticker document，独立消息类型 | 服务端（Telegram 闭源）负责 pack/收藏/最近；客户端只能安装/搜索/使用 |
| Signal Desktop | 本地 SQLite + 加密 pack 内容按 packId/key 从 CDN 下载；安装状态经 sync message + Storage Service | 本地 `favorite_stickers` + 加密 Storage Service 记录；可收藏未安装 pack 的贴纸 | 本地 `stickers.lastUsed`（limit 24） | 收藏/pack 经 Storage Service/同步消息；recent 本地 | 消息引用 packId/stickerId 并复制 sticker attachment 数据 | CDN 存加密 pack/manifest；Storage Service 存加密用户记录；无明文收藏查询 API |
| TDLib | 服务端 installed sticker sets + 本地 DB cache | 服务端 favorite stickers + 本地 DB cache | 服务端 recent stickers（默认 200）+ 本地 DB cache | 服务端 + 本地同步/刷新 | sticker file 作为消息附件（库层） | 服务端负责列表；本地缓存；库不提供 UI/store |
| **Syncwave 目标** | **Files 存文件（owner/purpose）**；最小方案不做多 pack/共享/store；如要“我的表情”列表，优先 Files 用户引用，回落小表 | **需要**：每用户可保存收到的 sticker 并在跨端使用 | **本地**：lastUsed/LRU，按账号存 | 收藏若为服务端状态必须进入现有 `/sync` 或由 Files 自有 API 负责；recent 不同步 | **独立 sticker 消息**，content 只引用 `file_id`；不存 packId/key/metadata | Files 统一存/授权；Collaboration 存消息/必要时收藏关系；Identity 只提供用户 |

### 6.8 是否有服务端 pack/收藏

- **Telegram**：有服务端 API；`messages.getAllStickers`、`installStickerSet`、`getFavedStickers`、`faveSticker`、`getRecentStickers`/`saveRecentSticker` 及对应 update 更新；收藏/最近/pack 是用户级服务端列表。服务端实现不在本次开源代码中。
- **Signal Desktop**：没有面向 sticker 的明文服务器列表 API；安装 pack 通过 sync message，收藏通过加密 Storage Service record（`FavoriteStickerRecord`）与 pack 内容 CDN 下载（packId+key）实现跨端；最近在本地，不同步。
- **Cinny / Element Web**：Matrix 服务端只有通用 account data/room state/media；pack/收藏语义在客户端；Element Web 还把 pack UI 委托给外部 widget。服务端没有 pack/favorite 专用 API。
- **WhatsApp/whatsmeow**：协议层用 app state/history sync 传播 favorite/recent sticker，服务端实现非本仓库。
- **本地开源服务端**（Synapse）：只有通用账户数据/房间状态存储；没有 pack/favorite 专用 schema 或验证。这给 Syncwave 留出了自设计空间，也意味着不能从某个开源服务端直接照搬 sticker pack/收藏表。

### 6.9 若要微信式表情包“可用”：最小范围、数据模型与落地建议（更新）

**最小可用定义（建议 M1，不改现有 Files/消息主链路）**：

1. **内置 Unicode emoji**：客户端静态数据，插入 `text/plain`；不做服务端目录。
2. **独立 sticker 消息**：冻结 `content_type`（建议 `sticker`，或 Wave 3 文件消息信封内的 sticker 子类型）与 content `{"file_id":"<十进制雪花 ID>"}`；服务端只验 schema/file 授权，Files 负责真实内容/尺寸/格式；消息历史、同步、撤回、幂等、待发和旧客户端协议一并处理。消息不存 packId、packKey、URL、宽高或 mime；这不影响发送/接收/撤回。
3. **“我的表情/收藏”**：用户级、服务端持久化、跨端使用。**首选 Files 拥有“用户表情文件/引用”**：Files 能列出当前用户可用的 sticker（owner 或 per-user reference），能保存收到的 sticker（复制/引用/授权），能保证离开房间后收藏仍可读；消息只引用 file_id，Collaboration 无需新表或新元数据列。**若 Files 契约不承担该职责**，才增加 Collaboration 候选表 `user_sticker_favorites`（见 4.2 候选 B，PK(user_id,file_id)，file_id 无 FK，favorited_at/deleted_at 用于跨端删除墓碑）；此时必须把收藏/删除的变化接入现有 `/sync`（新增 user-state 区段/游标、token 版本或 reset 语义、WS 更新事件），不得另建同步端点或 per-device 投影。
4. **最近使用**：本地每账号保存最近使用 sticker file_id/Unicode emoji 与时间，LRU/计数上限参考 24–27（Signal recent 24；Mattermost/Rocket.Chat 27），不服务端同步；文件已不可用/无权限则本地清理；不进入消息、/sync、服务端表。
5. **单列表即“我的表情包”**：最小 UI 只提供“表情（内置）/我的表情（收藏）/最近”三个来源；不新建 pack 表、不共享、不导入/store/付费。用户发送的 sticker 是文件引用消息；接收方可在消息菜单“添加到我的表情”（相当于 Signal/TDLib favorite 语义）。

**明确不纳入 M1**：
- 命名自定义 emoji（`:name:`）和目录/管理员权限；它属于 Slack/团队服务器模式，已有 4 个本地项目证据，但不符合微信式个人收藏，且需要同步/权限/改名删除策略。
- 多 pack（命名多个表情包）、pack 分享/导入导出、商店、付费、公开目录。外部 Telegram Web/TDLib、Signal Desktop、Cinny 证明 pack 模型可做，但引入 `sticker_packs`/`sticker_pack_items`、权限、同步和配额；可在下一 slice 再做；即便如此也不做商店/付费。
- 消息 reaction（独立功能，另行调研）。

**用户上传边界**：允许已登录用户经由 Files 上传自己的 sticker 图片并进入“我的表情”；不做管理员/全局命名 custom emoji，也不做共享 pack 目录/商店。Telegram 的 pack 由服务端管理、Cinny 的 pack 由客户端 account data/room state 管理、Signal 用 packId+packKey 和 CDN 分发；这些形态只说明“自建/安装/同步”可做，Syncwave 的最小自建=用户拥有的 Files 图片及其用户级列表。

**Files 需要提供的最小能力（M1 的边界，若 Files 不提供则收藏只能降级为本地）**：

- 用户上传 sticker 图片按 Files 统一存储、解码/格式/尺寸/动画安全检查、缩略图；不建独立图片库；
- 提供用户级 sticker 列表（我的表情）以及“保存收到的 sticker”能力（复制或 reference/grant）；保存后不依赖原消息/房间成员身份即可读取（需保留授权语义，不能公开 bucket）；
- 对消息引用/收藏引用进行引用计数或生命周期管理；删除/撤回/成员离开不级联删除仍被消息或收藏引用的文件；引用全无时按 Files 清理策略回收对象；
- 保持“发送前验证发送者有权使用 file_id、事务内不调用外部服务”：验证可在事务前由 Files 完成/预留；消息提交后做引用绑定/补偿。此契约未冻结前，M1 的端到端收藏/发送不能视为完成；
- 若“我的表情”与消息共享文件记录，则不需要 `user_sticker_favorites`；否则才用该表并把同步纳入 `/sync`。

**可选 M2（不纳入最小；如产品要求）**：

- 命名个人 pack：

```sql
-- 仅 M2 + 无文件元数据副本；无外键
CREATE TABLE sticker_packs (
    id bigint PRIMARY KEY,
    owner_id bigint NOT NULL,
    title text NOT NULL,
    cover_file_id bigint,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz,
    CONSTRAINT sticker_packs_title_len CHECK (char_length(title) BETWEEN 1 AND 80)
);
CREATE TABLE sticker_pack_items (
    pack_id bigint NOT NULL,
    file_id bigint NOT NULL,
    sort_order integer NOT NULL DEFAULT 0,
    added_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (pack_id, file_id)
);
CREATE INDEX sticker_packs_owner_idx
    ON sticker_packs (owner_id, updated_at DESC, id)
    WHERE deleted_at IS NULL;
CREATE INDEX sticker_pack_items_order_idx
    ON sticker_pack_items (pack_id, sort_order, file_id);
```

- item 无独立 ID/生命周期，所以 `(pack_id,file_id)` 复合主键；`owner_id`/`file_id` 无 FK；pack id 雪花（被外部引用）；不做商店/共享/导入；如要做房间共享 pack，需额外证明房间 state/权限与现有聊天模型的复用，不能直接放全局表。此候选依据 Telegram installed sets、Signal packs、Cinny user/room packs 的形态，但仍须 OpenSpec 冻结；收藏/最近不依赖 pack 表，避免过度设计。

**跨设备同步结论**：
- 收藏/“我的表情”若要跨端：Signal 用 Storage Service（加密 record + 墓碑）、Telegram 用服务端 faved 列表、Cinny 用 Matrix account data；Syncwave 没有通用 storage service/account data 层。最省架构是让 Files 拥有用户引用列表（Files 自身权威、可版本化）；若放 Collaboration 表，必须扩展现有 `/sync`（token 版本、游标/墓碑、WS 更新），不得只加一个孤立 HTTP 接口作为第二同步。
- 最近使用不同步：Signal 的最近贴纸是本地 SQLite `lastUsed`（limit 24），Syncwave 用 IndexedDB/本地 store 即可；如产品以后要跨端最近，再把它作为用户状态纳入同一 `/sync` 方案，不能悄悄让各设备各自维护正式服务端实体。

**证据缺口 / 仍需补证**：

- “收藏”直接实现为 Telegram Web、Signal Desktop、TDLib 三个代码库；其中两库同属 Telegram 生态。若“3 个开源项目”必须指 3 个**彼此独立 IM 产品**，收藏还缺一个独立产品实现：Cinny 只有个人 pack（非逐贴纸 favorite），Element Web 没有；WhatsApp 目前只有协议库 whatsmeow 的 app-state 键，不是 UI 客户端。需要在冻结收藏行为/同步前补一个独立客户端产品（如验证完整 WhatsApp 客户端/Telegram Desktop/Signal Android 之一），或由 lead 明确接受当前覆盖。
- pack 有 Telegram Web、Signal Desktop、Cinny（+TDLib）实现；但“多 pack 共享/导入/商店/付费”未找到完整服务端/客户端实现证据，不在 M1。
- Telegram 服务端 pack/收藏实现闭源；Signal CDN/Storage Service 的服务器实现未在本次源码审查中核对；我们只验证了开源客户端对服务端的行为协议与本地数据模型。Syncwave 自有的服务端表/API/权限/清理策略必须自行设计并测真实 PostgreSQL/MinIO，不能以“外部有实现”替代设计冻结。
- Files 服务尚未存在；用户级 sticker 保存/引用/授权/清理语义必须先由 Files 调研冻结。若 Files 不提供用户引用列表，则需要新增 Collaboration 表并把 `/sync` 扩展纳入同一变更；这两条都不是当前 P0 可以直接假设的现状。
- 本次未复查 Signal Android、Telegram Desktop、Element X、完整 WhatsApp 客户端；若要求这些平台的互操作语义，需要另取固定 commit 补证。

**建议的验收/测试增补（结合外部模型）**：

- 收藏同步语义：同一用户多设备添加/删除/重装后列表收敛；删除墓碑在保留窗口后清理；上限/配额与失败回滚（等价 Signal/TDLib 边界）；不产生孤儿 file_id。跨设备消息路径必须覆盖 `reset_required`/token 版本升级。
- 文件引用语义：发送 sticker 后撤销成员/离开房间，该用户之前收藏的 sticker 是否仍可读（产品必须明确）；非成员不能通过旧消息/file_id 读文件；文件被引用时删除被拒绝/软标记；消息撤回不删除收藏引用的文件（若产品要求）。
- 不复制元数据/存储：schema/代码审查确认消息只保存 file_id，不保存 width/height/mime/url/name；不新增第二个图片对象存储；消息/收藏引用与 Files 的跨服务契约用真实 MinIO + 负向测试验证。
- 现有协议硬编码：`content_type` 新值必须端到端测试实时帧、history、after_change、sync、pending retry、旧客户端/reset，不接受“HTTP 能收但实时丢帧”。
- 安全/格式：沿用 4.4/4.8 的 SVG/HTML/像素炸弹/GIF/动画/EXIF/尺寸限制；收藏保存不绕过 Files 类型/权限校验。
