# im-stickers / Web + Electron 自测证据

日期：2026-12-17；负责人：impl-web；分支：`refactor`；基线 HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（改动全部未提交）。状态：**Web v4 实现自测通过（覆盖项见下）；最终独立验收尚未执行**。未覆盖项在 §7 列出；本文件不能替代独立验收。

## 1. 环境与构建绑定

- Windows `10.0.26300.0`，Node `v24.24.0`，pnpm `10.10.0`，Electron `45.7.0`；最终打包在普通 ACL 临时路径 `%TEMP%\syncwave-im-stickers-web-v4`（保持 sandbox/contextIsolation/webSecurity，未使用 `--no-sandbox`）。
- 最终包（与最终测试一致）：
  - `同频.exe` SHA256：`6E58AB377D7A9E16D88D9D6085FA5A35391BF7A4B605C5678F31AE6E3709AE8C`
  - `resources/app.asar` SHA256：`B2C098BF432F4CCD9565C92FBD66F922A55EF531013785DB93AB49909C2A4BE9`
- 详见 [logs/environment.txt](logs/environment.txt)；关键源码 SHA256 见 [file-manifest-sha256.txt](file-manifest-sha256.txt)。
- 最终源码（用户要求）与 [im-stickers 设计](../../../../../openspec/changes/im-stickers/design.md) 以及 live v4 契约一致。
- 依赖：本切片没有新增依赖；`ws@8.23.3` 是 im-files Web 已批准并记录的 Main-only 依赖（MIT；用于精确的 WS 握手状态）。WS 仍为 protocol v3，未新增收藏 WS 帧。
- live v4 服务由 impl-collaboration-files/impl-realtime-files 协调切换；本 Web 未重启任何共享服务。切换证据见 [im-stickers collaboration REPORT](../../collaboration/20261217-apply/REPORT.md)。live v4 观察：17001/17002/17003/17004/17005 `/health/ready` 均 200（[logs/live-services.txt](logs/live-services.txt)）；旧 v3 sync/room token 按重置语义处理。

## 2. 交付摘要

- UI 合同新增：[im-stickers-ui-design-contract.md](../../../../../im-stickers-ui-design-contract.md)，并更新 [desktop-ui-design-contract.md](../../../../../desktop-ui-design-contract.md) 与 [chat-ui-design-contract.md](../../../../../chat-ui-design-contract.md)。
- Sync/房间 codec 客户端升 v4：`v4.` token 校验；`/v1/sync` 必填 `sticker_favorites` 页段 `{items:[{file_id,saved_at}],has_more}`；旧 v3 token 拒绝；收藏作为现有权威集合的缓冲 segments，仅在完整轮次 `has_more=false` 后发布；旧完整集合在错误/重置期间保留；房间 after_change token 随 v4 共享 codec。
- Main 用户会话 JSON 白名单仅新增 `POST /v1/stickers/favorites` 与 `DELETE /v1/stickers/favorites/{file_id}`（严格 body、无 GET 收藏列表）；`FileContext` 增加 `{kind:'sticker_favorite'}`，支持每次操作授权后的缩略图/原图/元数据读取；无 token/grant/path 泄露；CSP/导航/权限规则保持。
- 写入与同步：添加/移除调用真实 `chatSession` 写路径，符合协议终态写门禁；写成功响应不作权威全集，等待完整 v4 收藏页确认；409 触发同步重读，不自动重试旧动作。UI 用 `chatSession.addStickerFavorite/removeStickerFavorite` 的返回区分 API 成功与同步未确认。
- Composer 表情入口：官方 Popover 面板含“我的表情”“最近使用”“Emoji”“添加表情”。Unicode 为仓库内静态码点数据（9 个分类、中文名称/关键词搜索，无网络/无第三方数据集/字体）；选择支持光标位置插入并归还 Textarea 焦点，不自动发送。
- 我的表情：只读 v4 完整页；真实缩略图/加载/空/错误/权限/不可用状态；从收藏发送 sticker（只发规范 `{"file_id":"..."}`，非 owner 时走 active favorite 发送）；移除经官方确认 Dialog；不显示文件名/MIME/墓碑/版本/URL；不新建 HTTP 列表/第二 store/收藏 WS 帧。
- 来源 sticker 消息：“添加到我的表情”只在已确认未撤回的 `sticker` 消息上出现，带 `source_message_id`；进行中禁用；仅完整页确认后显示“已收藏”；普通 image/file/text 无此操作。
- 添加自己的表情：Main 原生选择单文件 → Files `purpose='sticker'` 上传 → ready → favorites API（无 source）；不自动发消息；上传/收藏/同步状态分开展示；失败/取消不假收藏；显式重试重新选择并生成新文件 ID。
- 最近使用：按账号键的 IndexedDB 本地记录；约 27 条、去重、最新在前；只存 Unicode 插入值或图片 `file_id`；不存储文件元数据/字节/路径/URL；不产生服务端请求；图像项经 Main `sticker_favorite` 上下文读取缩略图，失效项显示受控占位并可显式移除；账号切换/退出不跨账号复用内存状态。
- CSP 缺陷修复：Radix `ScrollArea` 会注入内联 style/样式表，违反现有严格 `style-src`（实测控制台 CSP 违规）；表情面板滚动区改用 Tailwind `overflow-y-auto` 容器，未放宽 CSP；合同已记录。
- 测试补充：`tests/chat-stickers.e2e.mjs`（真实打包 Electron + live v4）；`tests/emoji-data.test.mjs`、`tests/recent-store.test.mjs`；更新 sync/token/validation/main-route/FileContext/security 断言；新增 npm 脚本 `test:e2e:stickers`。

## 3. 最终执行结果

所有命令在最终打包后执行；原始日志见 [logs/](logs/) 与 [commands-executed.txt](commands-executed.txt)。

| 命令 | 退出码 | 结果 | 日志 |
|---|---:|---|---|
| `pnpm.cmd typecheck` | 0 | 通过 | [logs/typecheck.log](logs/typecheck.log) |
| `pnpm.cmd lint` | 0 | 通过（0 warnings） | [logs/lint.log](logs/lint.log) |
| `pnpm.cmd test` | 0 | **85/85** 单元测试通过 | [logs/unit-tests.log](logs/unit-tests.log) |
| `pnpm.cmd build` | 0 | Vite + Electron Main 构建通过 | [logs/build.log](logs/build.log) |
| `node --test tests/chat-stickers.e2e.mjs` | 0 | **1/1** 最终真实 v4 Electron E2E 通过（18.0s） | [logs/stickers-electron-e2e.log](logs/stickers-electron-e2e.log) |
| 同上（可访问性/截图增强后） | 0 | 通过；含 panel contrast、>=44px 控件、焦点归还、Unicode 插入焦点、390px 无横向溢出 | 同上 |
| `node --test tests/electron.e2e.mjs` | 0 | **2/2** 打包 Electron 非 live 安全/Preload fixture 通过 | [logs/electron-fixture.log](logs/electron-fixture.log) |
| `node --test tests/realtime-v3.e2e.mjs` | 0 | **1/1** WS v3 正反例通过（WS 仍 v3） | [logs/realtime-v3-fixture.log](logs/realtime-v3-fixture.log) |
| `node --test tests/chat.e2e.mjs` | 0 | **1/1** v4 live 聊天 UI smoke 通过 | [logs/chat-v4-smoke.log](logs/chat-v4-smoke.log) |
| `node --test --test-concurrency=1 tests/chat-files.e2e.mjs tests/chat-files-faults.e2e.mjs` | 0 | **2/2** 既有 Files Electron E2E 在 v4 live 下通过 | [logs/files-v4-e2e.log](logs/files-v4-e2e.log) |
| `node --test tests/files-runtime.e2e.mjs` | 0 | **1/1** 真实 Files Main 集成在 v4 live 下通过 | [logs/files-runtime-v4.log](logs/files-runtime-v4.log) |
| `node --test tests/chat-stale-state.e2e.mjs` | 0 | **1/1** 经测试代理的 v4 live 聊天 smoke 通过 | [logs/chat-stale-state-v4.log](logs/chat-stale-state-v4.log) |
| `node --test tests/chat-sync-limit.e2e.mjs` | 0 | **1/1** v4 live 大页/limit 回退回归通过 | [logs/chat-sync-limit-v4.log](logs/chat-sync-limit-v4.log) |
| `node --test tests/chat-sync-recovery.e2e.mjs` | 0 | **1/1** v4 live 恢复回归通过 | [logs/chat-sync-recovery-v4.log](logs/chat-sync-recovery-v4.log) |

说明：最终 E2E 使用的 `chat-stickers.e2e.mjs` 经过真实的 live v4 Identity/Collaboration/Files/Realtime BFF；系统对话框只在测试进程内替换 Main 的 `dialog.showOpenDialog`。最终 Web 包的构建/测试与 live v4 切换窗口由 lead/impl-files/impl-collaboration-files 协调；在 v4 切换前用该 v4 客户端跑 live v3 会按设计触发 reset，因此未把这种失败当作通过。

## 4. 最终真实 Electron Stickers E2E 覆盖

`tests/chat-stickers.e2e.mjs` 的最终通过运行包含：

- 真实用户 A/B、好友关系、群；B 通过真实 Files 上传 `purpose='sticker'` 文件并发送真实 sticker 消息。
- A 通过 UI 登录真实 v4 后端；Main 拒绝非白名单的 `GET /v1/stickers/favorites`（`invalid_request`，无网络副作用）。
- 来源 sticker 消息显示“添加到我的表情”；点击后为 `source_message_id` + `file_id` 调用真实 favorites API；完整 v4 收藏页确认后显示“已收藏”；添加不产生消息；随后通过 `window.syncwave.files.readMetadata` + `context:{kind:'sticker_favorite'}` 读取真实 metadata（201/ok 断言）。
- 打开表情面板：Tab/添加按钮可见；面板内对比度检查通过；所有可见操作控件高度 ≥44px；首屏无假收藏/假数据；截图 [screenshots/stickers-panel.png](screenshots/stickers-panel.png)。
- “添加表情”：Main 原生选择（test harness 替换对话框）→ Files upload `purpose='sticker'` → favorites API；状态“已添加到我的表情。”后 My Stickers 出现第二项；上传/收藏期间不发送消息；结果通过 v4 `/v1/sync` 确认同时包含来源收藏和本人上传收藏。
- 从收藏发送来源文件（A 不是文件 owner，走 active favorite 资格）：群消息数增加；面板关闭；随后 Recent 可读取。
- 移除来源收藏：官方确认 Dialog → 移除 → 行恢复“添加到我的表情”，来源 sticker 消息仍在；v4 sync 断言只剩本人上传收藏；Dialog 关闭后焦点回归表情入口。
- 最近使用：来源收藏移除后本地 recent 图片项仍在（先可显式移除），不会因收藏取消自动消失；移除后 Recent 项消失。Unicode 搜索“笑”→选择结果 → 插入 composer（未发送，焦点回到 Textarea）→ 本地 recent 出现 Unicode 项；截图 [screenshots/stickers-recent.png](screenshots/stickers-recent.png)。
- 账号隔离：A 退出后真实登录 B；B 的“我的表情”为空、“最近使用”为空，不显示 A 的本地 recent 或收藏；截图 [screenshots/stickers-member-empty.png](screenshots/stickers-member-empty.png)。面板/聊天在 390px 宽度无整页横向溢出。
- 收集 pageerror/console error 为空（最终通过运行）。

## 5. 本轮发现并修复的缺陷

1. **CSP 安全缺陷（真实产品缺陷）**：首版 Sticker picker 使用了 Radix `ScrollArea`，其内联 style/样式表被严格 CSP 拦截，Electron 控制台出现 14 条 inline-style CSP 违规。已移除 ScrollArea 使用、改用 `overflow-y-auto` 容器，保留了 CSP；最终 E2E 控制台无错误。该缺陷也促使安全测试加入“stickers 不使用 ScrollArea”的回归断言。
2. 测试对比度初版在 Popover 入场/缩放动画中采样，读到了 opacity 动画中间值；现等待动画稳定后采样，最终对比度检查通过（非产品缺陷，已将真实可访问性断言保留）。
3. 表情数据/最近使用规则的纯函数测试覆盖了 27 条上限、去重、最新在前、非法记录清理；E2E 覆盖了真实账号隔离与失效 recent 的显式移除。

## 6. 证据与范围

- 证据目录含：REPORT、环境/哈希、34 项源码指纹清单、命令退出码、全部原始日志与 3 张截图。`commands-executed.txt` 中 live 回归命令的退出码均来自实际运行。
- 真实 live v4 切换证据（Collaboration/Files/Realtime）由各 owner 提供；本证据只覆盖 Web/Electron 的 v4 客户端行为。
- 表格/列表均使用现有 shadcn 组件；未引入新 UI 框架、缓存框架、网络框架或新依赖；未修改后端/OpenSpec 业务规格/任务勾选；未提交/推送/归档。

## 7. 未覆盖/未完成（不得被通过项掩盖）

以下项未被本轮实现者自测 E2E 逐项覆盖，独立验收应补跑或明确接受：

1. 真实双设备/两次应用重启、离线→重连、会话撤销/账号切换发生在进行中的上传/收藏请求上的完整恢复；本轮覆盖了账号隔离（A 退出 B 登录）、正常 session 生命周期与实际 v4 sync 确认。
2. 收藏添加/删除的 409 `sticker_favorite_version_conflict`、文件 reserve 拒绝（错误 purpose/普通 image 来源的负向、source 不可见）、上传取消/失败/API/同步部分失败的 Electron E2E 注入；实现已有状态和错误路径，部分只在规则/静态层覆盖。
3. Recent/我的表情超过同步页大小（>50）时的多页 UI 与长列表滚动性能；已覆盖 v4 页段校验、通用 sync 缓冲和 limit 回退回归。
4. 960×640、1440×900 的独立 Stickers 面板截图与对照度、reduced-motion/IME 专项、完整键盘遍历；本轮做了 390px 溢出、Popover 对比度、44px 尺寸、焦点归还与 Textarea 焦点。
5. 本地 Unicode 数据是仓库内人工维护的常用子集（非全量 CLDR/第三方数据包）；搜索/分类已覆盖常用中文关键词。许可/来源已记录在合同。
6. 独立 Agent 的最终验收未执行。本轮是自测证据；v4 切流由其他 owner 协调，未标记 OpenSpec tasks。
