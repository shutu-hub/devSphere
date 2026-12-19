# Tasks

## 1. Chat Design Freeze 与依赖

- [x] 1.1 将 `design.md` 的 S6-A–S6-F Surface、状态矩阵、待发/合并/恢复/连接合同落成 `docs/engineering/chat-ui-design-contract.md`，并更新 `docs/engineering/desktop-ui-design-contract.md` 中 S6 主内容（S1 健康检查迁入设置诊断；S1 安全边界不放宽）；核对文档相对链接与实现边界后任务完成。
- [x] 1.2 在 `syncwave-web` 固定加入 `zustand@5.1.0`、`@tanstack/react-virtual@3.15.1`，从官方 shadcn registry 增加 `Textarea` 源码；验证 `pnpm install --frozen-lockfile`、`pnpm typecheck`、`pnpm lint` 成功且没有引入第二套 UI/缓存/测试框架。
- [x] 1.3 为 Node 24 native TypeScript strip 配置 `tsconfig` 的相对 `.ts` 导入（保持 `noEmit`），添加一个纯 TS reducer 的 Node 测试 smoke；验证现有 `pnpm test` 与新增纯测试都能通过，不引入 Vitest 等第二套 runner。

## 2. Identity 精确用户名解析

- [x] 2.1 在 Identity 外部路由增加 `GET /v1/users/by-username/{username}`，复用真实 `normalize_username` 与 `store::find_user_by_username`，处理认证/规范化/404/非法格式/依赖错误并保持现有用户读取语义；`cargo fmt --check` 与相关编译检查通过后任务完成。
- [x] 2.2 为精确解析补充真实 PostgreSQL/Identity 集成测试：认证命中、大小写规范化、不存在 404、未认证 401、非法 400、不误匹配 `/v1/users/{user_id}`/`/v1/users/me`，并运行 `cargo test -p syncwave-identity`（或实际 workspace 包名命令）通过。
- [x] 2.3 用真实 Identity 进程重建并验证新路由的 HTTP 响应和现有 S2 auth/refresh/logout 回归；不修改运行环境秘密文件内容，只在证据中记录命令/状态/脱敏结果。

## 3. Electron Main/Preload 网络边界

- [x] 3.1 将 `auth-policy.mjs` 的有界 HTTP 传输抽为内部 helper，保留 `identityRequest` 固定路径、64 KiB 响应上限、10 s deadline、无重定向/自动重试语义；现有 auth/security 测试与新增 helper 测试通过。
- [x] 3.2 增加 `electron/chat-policy.mjs`：实现固定方法与路径/query 白名单、受控 JSON body、参数数量、路径穿越/内部路由/任意 host 拒绝及有界错误投影；为允许/拒绝路由、方法/query、编码路径、body/response 上限写纯 Node 测试并运行通过。
- [x] 3.3 在 Main 实现 `chat.request`：按路由映射真实服务、注入 Bearer、401 单飞 refresh 后仅重试一次、错误/依赖失败映射、清除会话并发出 `auth:expired`；覆盖并发 401、refresh 失败、服务不可用和请求取消，使用真实 HTTP 边界/受控测试验证。
- [x] 3.4 在 Main 用真实 Identity `ws-ticket` 与内置 Node WebSocket 建立/关闭实时连接，向前端转发带上限的帧和带 `connectionId` 的状态，重复 connect 幂等，不向 renderer 返回票据；沿用现有 Gateway Origin/CSP 边界，运行时验证未放宽 Origin。
- [x] 3.5 扩展 Preload/`desktop.ts` 的窄 API 到 `chat.request`、`chat.realtime.connect/disconnect/onState/onFrame`、`auth.onExpired`，验证原始 `ipcRenderer`/token/fs/shell 不可见；更新安全测试并跑 `pnpm test`。

## 4. 纯状态模型与失败基线

- [x] 4.1 实现并测试 `shared/realtime/protocol.ts` 的服务端帧严格校验（已知帧、畸形帧、未知字段/类型、逐帧文本）；Node native TypeScript 测试通过。
- [x] 4.2 实现并测试消息 Query 纯 reducer：按 id/version 合并、较旧 REST 不覆盖较新 WS、tombstone、ACK 不制造 MessageView、after_change 只扩展连续窗口并为窗口下实体保留当前版本；覆盖正常和故意错误输入。
- [x] 4.3 实现并测试房间/成员 Query 纯 reducer：`membership_epoch`/`acl_version` 守卫、旧 epoch/旧摘要不复活、重入清内容、显式控制移除、单页缺席不删、reset_sync 完整重建才替换集合；测试通过。
- [x] 4.4 实现并测试 pending 纯 reducer/存储适配器：`sending→acked|unknown|failed`、ACK 只更新原 pending、官方 `client_msg_id` 对账、显式重试同 ID、403/409 noRetry、账号 generation 隔离、reset/移除不误删 pending；Node 测试与既定失败断言符合预期。
- [x] 4.5 实现并测试 sync 进度纯 reducer：opaque token 不解析、页预算/单在途、控制/目录与房间进度独立、trigger/reconciled 只在本轮完成后推进、过滤空页推进、reset 分域与未完成轮续传；Node 测试通过。
- [x] 4.6 实现并测试连接退避/会话 generation 纯状态：1→2→4→8→16→30 s ±20% 抖动、握手超时、最多 6 次自动重连、认证/协议终态停止、手动重置；Node 测试通过。
- [x] 4.7 建立独立的故意错误预期失败基线（至少 duplicate/迟到 REST/tombstone、ACK 误覆盖、账号切换、缓冲溢出、存储失败、权限错误 noRetry）；验证其按约定 exit 1 且不包含在普通 `pnpm test` 中，不能当通过测试。

## 5. Query、会话运行时、同步与待发接线

- [x] 5.1 定义并实现 `['chat','rooms']`、房间消息 `{byId,orderedIds,hasMoreOlder,nextBeforeSeq}`、成员分页、user profile 的 Query 类型/包装与 preload 调用；验证正式实体不在 Zustand，聊天 query/mutation 默认不自动 retry/refocus，`pnpm typecheck` 通过。
- [x] 5.2 实现模块级 `chat-session` 运行时：认证后幂等 start、退出/过期/账号切换 stop、generation 隔离、订阅清理、StrictMode 不重复、切房不重连、运行时开始/重连连接；用纯测试与真实 Electron reload/退出场景验证。
- [x] 5.3 实现 `/v1/sync` 协调器与房间 history/after_change：真实控制/目录合并、opaque token、单在途/页预算、空页推进、分域 reset、独立 30 s±20% 校准（max stale 90 s）、正常 WS 触发 HTTP sync=0、2 房间补拉并发和有界恢复缓冲；验证正常、丢页、reset、预算和重连路径。
- [x] 5.4 实现 IndexedDB pending 适配器与会话加载：写入先于发送、同账号/房间/client_msg_id 恢复、reload 把 sending 转 unknown、ACK 更新、官方消息对账、失败/未知的显式重试/移除、存储失败不发送；通过 Electron 真实 IndexedDB 场景验证。
- [x] 5.5 接入实时帧：`message.created`/`message.updated` 合并 Query、房间摘要展示更新、自己的发送镜像真实已读边界、`message.updated` tombstone、控制移除/epoch 变化；保证不推进 sync/after_change 扫描游标，测试通过。

## 6. Renderer 真实聊天 Surface

- [x] 6.1 将 S1 shell 主内容切换为真实会话/聊天布局：会话栏读取真实目录、排序/未读点/最近可见摘要/真实空态/加载/错误/重试/选中、保留明确不可用的联系人入口；验证旧健康卡片已迁入设置且健康按钮仍真实工作。
- [x] 6.2 实现新建会话 Dialog：精确用户名查找、真实资料结果、直聊/群聊、群名（1–60）、成员选择、创建/查找/错误状态和已有 direct 打开；用查找 API 与真实 `POST /v1/rooms` 验证，确认无搜索/联系人或假用户。
- [x] 6.3 实现成员 Dialog：真实成员分页/资料/角色/epoch/禁言显示，owner 添加（精确用户名）、禁言 24h/解除、移除，普通成员退出，direct 只读；409 刷新提示、权限隐藏与真实错误反馈；真实后端点测通过。
- [x] 6.4 实现聊天主区消息与 composer：真实历史/加载/空/错误、Message/Bubble/Avatar 展示、对方/自己/群发送者、时间、tombstone、撤回、pending/ACK/未知/失败、待发重试/移除、真实已读和真实读取动作；不得显示假逐成员回执。
- [x] 6.5 用 `@tanstack/react-virtual` 实现长历史虚拟列表：动态高度、前插锚点、底部跟随、跳转底部、房间切换清理、中文 IME（组合 Enter 不发送、Shift+Enter 换行）；以 100+ 条真实消息长历史和组合事件验证。
- [x] 6.6 完成设置诊断/退出、auth 过期回登录、连接中/重连中/离线/手动重连状态、单栏 390px 路径、Dialog 焦点归还、44px 目标、对比度与 reduced-motion；按 960×640、1280×800、1440×900 和 390px 检查无整页横向溢出。
- [x] 6.7 补齐真实 loading/empty/error/permission/stale/reset 状态和可访问名称/aria-live；确认没有假成功、假空、未实现业务假控件或技术免责声明堆入主界面，并使用既有 contrast 检查/截图验证。

## 7. 真实 E2E、回归与证据

- [x] 7.1 更新 S1 `electron.e2e`/security 测试与 S2 auth/real-backend E2E 以适配新 shell、设置中的健康诊断和新增 Preload 方法；保留 S1 安全/打包断言且明确 S1 控制 fixture 只验证 IPC/安全、不冒充 S6 业务。
- [x] 7.2 新增真实 Electron E2E：真实注册/登录、精确用户名建房（direct/group）、历史、发送 pending/ACK、实时接收、已读、撤回、成员/禁言、退出；使用真实 Identity/Collaboration/Realtime/PG/Redis/NATS 并通过。
- [x] 7.3 新增双用户名/双真实 Gateway 的跨节点 E2E：两个 Electron 实例分别连接 Gateway A/B，完成建房、跨节点收发、断线/重连与目录/房间恢复；验证互不依赖 renderer 直连、旧 generation/另一个账号不串数据。
- [x] 7.4 用真实服务/网络边界故障验证待发：透明转发代理或真实服务停机造成发送响应丢失/依赖失败，刷新后同账号/房间/ID pending 恢复，显式重试不重复；另用浏览器边界存储失败验证“不发送/明确提示”，并验证 403/409 不自动重发。
- [x] 7.5 验证同步/reset/校准 E2E：真实日志裁剪或 reset_scope=sync/room 触发 UI 恢复、正常 WS 不逐条 sync、静默漏尾部/恢复缓冲在标注的客户端边界注入下按预算恢复；任何注入不能冒充真实依赖成功。
- [x] 7.6 验证长历史前插/底部跟随/虚拟列表、中文 IME、键盘/焦点、390px、三个桌面尺寸对比度/44px/reduced-motion/无横向溢出并保存真实截图与失败基线结果。
- [x] 7.7 运行最终 S6 自测矩阵：`cargo fmt --check`、workspace clippy/test、真实 Identity 集成测试、`pnpm typecheck/lint/test/build`、真实后端 E2E、打包入口回归、S1/S2 回归；保留真实命令/退出码/服务健康/版本与未提交状态，失败不得跳过。
- [x] 7.8 生成 S6 证据目录（报告、环境/服务健康、打包/测试日志、截图、失败基线、清单/链接/秘密扫描）并更新相关 README/AGENTS/OpenSpec 状态与执行/验收计划；S6 自测结论不得冒充 S7 最终独立验收。
