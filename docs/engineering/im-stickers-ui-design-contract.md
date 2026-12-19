# 同频 im-stickers Web/Electron UI Design Freeze

日期：2026-12-17；适用：`im-stickers` tasks group 5 与 `stickers-ui` 规格；状态：**设计冻结，Apply 实现中**。依据：[im-stickers design](../../openspec/changes/im-stickers/design.md)、[stickers-ui spec](../../openspec/changes/im-stickers/specs/stickers-ui/spec.md)、[sticker-favorites spec](../../openspec/changes/im-stickers/specs/sticker-favorites/spec.md)、[im-stickers 验收计划](im-stickers-acceptance-plan.md)、[im-files UI 合同](im-files-ui-design-contract.md)、[桌面 UI 合同](desktop-ui-design-contract.md) 与 [Chat 合同](chat-ui-design-contract.md)。

本文件冻结 im-stickers 的 Web/Electron 界面、Main/Preload 合同和验证边界；不修改 im-files 既有合同。WS 保持 im-files 的 protocol v3，不新增收藏 WS 帧；`/sync` 与房间 `after_change` 共享 codec 升到 v4。

## 1. Surface

| 代号 | Surface | 内容 |
|---|---|---|
| S-Input | composer 表情入口 | 在同一可访问面板中提供“我的表情”“最近使用”、内置 Unicode emoji（分类/中文搜索）与“添加表情”；不自动发送；无 pack/商店/shortcode/iframe/GIF 搜索/reaction |
| S-Mine | 我的表情 | 只读 `/sync` v4 `sticker_favorites` 完整页段；真实缩略图/加载/空/错误/不可用；从收藏发送；移除经确认 Dialog；不显示版本/墓碑/文件名/MIME/URL |
| S-Source | sticker 消息操作 | 仅已确认、未撤回 `sticker` 消息提供“添加到我的表情”；携带 `source_message_id` + `file_id`；普通 image/file/text 不提供 |
| S-Add | 添加自己的表情 | Main 原生选择单文件 → Files `purpose='sticker'` 上传 → ready → 收藏 API（不带 source）；不自动发消息；上传/收藏/同步三阶段分离 |
| S-Recent | 最近使用 | 按账号 IndexedDB 本地数据，不同步；约 27 条去重、最新在前；只存 Unicode 插入值或图片 `file_id`，不存文件元数据/字节/路径；可显式移除失效项 |
| S-Main | Main/Preload | 扩展 `window.syncwave.files` 的 `FileContext` 支持 `{kind:'sticker_favorite'}`；renderer JSON 白名单只新增固定 `POST /v1/stickers/favorites` 与 `DELETE /v1/stickers/favorites/{file_id}`；不新增 GET 收藏列表 |

## 2. 权威集合与写确认

- 收藏集合只来自 `/sync` v4 必填页段 `sticker_favorites`（items `{file_id,saved_at}`，`has_more`），写入现有 `['chat']` 权威 Query 体系；不新建第二同步/轮询、第二实体 store、收藏 HTTP 列表或 WS 逻辑。
- 仅当完整轮次的该页段 `has_more=false` 后原子替换集合；页面加载中、错误、取消、非法页或 reset 未完成时保留旧完整集合并显示真实状态，不能把局部页当空。
- 写成功响应只作即时反馈；添加/移除后主动驱动并等待新的完整收藏页段。API 成功但同步未确认时显示“待同步确认”，不把写响应直接拼成集合；409 `sticker_favorite_version_conflict` 触发完整同步重读，不自动重试旧动作。
- 加载、空、错误、权限、文件不可用、409、离线上传失败分别显示稳定文本/可访问名称与重试/刷新路径；错误用 `role=alert`，进行中/待同步用 `role=status`。

## 3. 交互

- 表情入口为独立 `type="button"`，可键盘打开；首次打开不插入或发送任何内容。Unicode 数据为构建期静态模块，分类与中文关键词搜索无需网络；选择只按既有文本输入语义插入 composer（不新增消息类型/后端请求）。记录最近使用在选中时发生。
- Unicode 数据来源/许可：`src/features/stickers/emoji-data.ts` 是仓库内人工维护的 Unicode 常用码点子集，中文名称/分类/搜索关键词由本仓库编写；不打包第三方 emoji 数据集/字体/图片包，不运行时请求 CDN 或远端服务，不需要额外数据许可文件（Unicode 码点本身不受第三方数据文件许可约束）。
- 面板内“我的表情”和“最近使用”项：图片项点击发送 `sticker`（规范 `{"file_id":"..."}`，沿用 pending/ACK/失败语义），有可见“移除”操作；我的表情移除必须经官方 Dialog 确认，进行中/失败/待同步不假删除。空/加载/错误/不可用状态不显示假图或假收藏。
- 来源 sticker 消息操作按钮只在已确认且未撤回的消息上出现；点击后显示进行中，完整收藏页确认前不显示“已收藏”。集合未加载/错误时按钮仍可提交真实请求，但不显示已收藏；失败显示真实错误，409 触发同步刷新，不自动重试旧动作。
- 添加自己的表情：按钮调用 Main 原生选择 target `sticker`；上传 `Progress`、取消、失败重试沿用 im-files；ready 后调用收藏 API，不自动发送消息。上传失败/取消不显示已收藏；收藏 API 成功但同步失败分别显示待确认/失败；显式重试重新通过 Main 上传并得到新 file_id，不复用旧上传。
- 最近使用只在当前账号键下加载/写入；退出/切换账号清空内存状态和未完成任务，不跨账号显示。Unicode 最近项记录插入值；图片最近项只记录 `file_id`，缩略图经 Main `sticker_favorite` 读取；不可用项显示受控占位并可显式移除，发送时只用既有 sticker 路径，不转 image/file。
- 不显示 pack/多 pack/商店/命名 custom emoji/shortcode/iframe/外部 GIF 搜索/reaction/收藏通知/服务端最近入口；不显示技术阶段说明或假数据。

## 4. Main/Preload 与安全

- 复用 `window.syncwave.files` 窄桥：`FileContext` 增加 `{ kind: 'sticker_favorite' }`（无额外字段）；`readImage`/`readMetadata` 每次操作按当前账号向 `/v1/file-grants` 取 `purpose='sticker_favorite'` grant，grant 只进 Main 请求头/体，不进 URL/renderer/日志；`owned_upload`/`upload` 规则沿用 im-files。
- Main 用户会话 JSON 路由新增且仅新增 `POST /v1/stickers/favorites`、`DELETE /v1/stickers/favorites/{file_id}`；POST body 严格 `{file_id, source_message_id?}`（雪花字符串，未知字段拒绝），DELETE 无 body/query；不新增 GET 收藏列表，不把 `/v1/file-grants`、`/v1/files*`、`/internal/*`、MinIO 或任意 URL 加入 renderer 白名单。
- token/refresh token 只在 Main；账号/退出/窗口/非原地导航取消未完成文件/收藏任务并清理 Blob；普通 token refresh 不取消同账号任务。renderer 不接触 grant、token、Files endpoint、对象 URL/key、本机路径。
- CSP 只沿用 im-files 已批准的 `img-src 'self' data: blob:`；`connect-src` 打包 `'none'`/开发 `'self'`，不新增外部源、不放宽脚本/导航/权限。安全位图才可显示，普通文件不内联/打开。
- Radix `ScrollArea` 会在运行时注入内联 style/样式表，违反现有严格 `style-src`；表情面板滚动区使用 Tailwind `overflow-y-auto` 结构容器，不放宽 CSP。

## 5. 无障碍与验证

- 可读文字对比度 ≥4.5:1；主要操作约 44px；键盘可达、焦点可见、Dialog 关闭归还焦点；IME、reduced-motion、390px 与桌面窗口（960×640/1280×800/1440×900）无整页横向溢出，长文件名/嵌入内容不破坏布局。
- 错误 `role=alert`、上传/收藏/同步/发送进行状态 `role=status`，不只靠颜色；不使用 hover-only 操作。
- 旧测试/合同不删除安全断言；WS v3 正反例、sync v3 旧 token reset、v4 页段、Main 路由/预加载表面、CSP、对比度/键盘/390px 均有真实或静态证据。真实 Electron E2E 使用普通 ACL 临时路径和保持 sandbox 的最终打包应用；系统对话框仅在测试 harness 内替换，不进入生产开关（沿用 im-files 边界）。
- 证据目录：`docs/engineering/evidence/wechat-im-parity/im-stickers/web/<attempt>/`；独立验收由未参与实现的新 Agent 执行；未授权不提交/推送/归档。
