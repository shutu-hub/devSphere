# P1 S6 React 聊天自测报告

日期：2026-12-16；变更：`p1-react-chat`；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（工作区包含未提交的 S6 改动，`git status --porcelain --untracked-files=all` 当时 710 行，见 [git-status.txt](git-status.txt)）。

## 1. 结论与边界

本轮将 S6 的真实聊天主链从“空壳 + 已实现服务端”补到真实 Electron 页面，并完成了本轮表格内的真实 E2E 回归。**已执行范围的结论：通过；S6 整体仍有任务收尾项，S7 最终独立验收尚未执行。**

- 真实链路：Electron + 真实 Identity/Collaboration/Realtime（Gateway A/B）+ 真实 PostgreSQL/Redis/NATS；无 mock 业务页面、无假用户/假消息、无固定成功。
- UI：shadcn 官方 `Message/Bubble/Avatar/MessageGroup` 组合、连续同发送者分组、组末头像、`theme-blue` 蓝色语义主题、原生滚动 + `@tanstack/react-virtual`；S1 健康卡片迁入设置。
- 安全边界：renderer 不直连网络；HTTP/WS/ws-ticket 均在 Main；CSP/ sandbox/contextIsolation/导航/新窗/权限不退化；token/WS 票据不进入 renderer。
- 本报告只算 S6 自测，不是 S7 最终独立验收，也不授权提交、推送、归档或生产部署。

## 2. 被测版本与环境

- 版本/工具：Node `v24.24.0`、pnpm `10.10.0`、Electron `45.7.0`、React `19.3.1`、Playwright `1.66.0`、Rust 容器 `1.93.0`；Docker `29.8.1`、Compose `v5.5.1`；详见 [environment.txt](environment.txt)。
- 真实服务：Identity `17001`、Collaboration `17002`、Realtime A `17003`、Realtime B `17004` 的 live/ready 均 200；PostgreSQL/Redis/NATS 容器运行；详见 [service-health.txt](service-health.txt) 与 [containers.txt](containers.txt)。
- 打包：`pnpm --dir syncwave-web pack:dir` 生成 `release/win-unpacked/同频.exe`，再复制到独立临时目录运行 Electron E2E，避免从工作区直接启动的宿主 ACL 问题；构建日志见 [pack-build.log](pack-build.log)。

## 3. 已实现并验证的 S6 能力

- 真实注册/登录/刷新/退出；Main 单飞 refresh 与 401 仅重试一次。
- 会话目录、未读/已读、私聊/群聊创建、精确用户名查找、已有 direct 由服务端返回并打开。
- 消息历史、加载更早、长历史虚拟列表与前插锚点、底部跟随/跳到底部、250 条真实消息。
- 真实发送 pending / ACK / 正式实体对账 / 失败 / 未知、指数退避重试、移除、IndexedDB 存储失败不发送。
- Main 持有的真实 WS：Identity `ws-ticket` → Gateway、状态/帧转发、远程关闭、后台自动重连、重连后目录恢复与 `after_change` 漏消息恢复。
- Main `chat.request` 并发 401 单飞 refresh、refresh 失败清除会话并发出 `auth:expired`、阻塞中的真实请求在登出时取消；真实账号切换清空旧会话数据并重新加载新账号目录。
- 重复 `realtime.connect` 复用同一 `connectionId`，不向 renderer 返回 ws-ticket；S1 安全/CSP 与真实连接路径保持。
- 真实控制日志裁剪触发 `/v1/sync` `reset_required` 后，目录重建恢复、既有房间内容保持，并能继续在新会话发送。
- 真实房间日志裁剪触发 `reset_required/room` 后，丢帧尾部通过校准/after_change 失败恢复并重新加载历史；正常 WS 消息不触发 `/v1/sync`；30 s±20% 校准窗口实测一次 33.49 s；受控时钟下 90 s 无成功同步显示 stale 状态并在成功同步后清除。
- 历史加载慢于 WS 帧时，帧进入有界恢复缓冲并在基线完成后生效；两个房间的 after_change 在一个泵内完成恢复；测试代理统计/丢弃/延迟真实服务流量，不伪造成功数据。
- 已读、撤回 tombstone、成员列表分页/角色/epoch/禁言、owner 添加/移除/禁言/解除、普通成员主动退出、direct 只读、409 epoch 冲突刷新后显式重试。
- 中文 IME 组合 Enter 不发送、Shift+Enter 换行、Enter 发送。
- 960×640 / 1280×800 / 1440×900 真实 Electron 与 390px renderer 单栏路径、无整页横向溢出、主要按钮 44px、对比度≥4.5:1、reduced-motion、Dialog 焦点归还。
- S1 fixture、S2 真实 auth、真实健康 IPC 回归通过；S1 控制 HTTP fixture 仍只验证 IPC/安全/健康，不冒充 S6 业务。

## 4. 本轮定位并修复的关键缺陷

1. **`after_change` 单飞泵竞态**：`pumpAfterChange` 在“无候选”时可能不经过真实异步等待就同步完成，`finally` 先把 `afterChangePump` 清空，随后外层赋值又把它永久设为已完成 Promise。之后本轮会话的 after_change 恢复全部被跳过，表现为断线重连后目录摘要更新但房间漏消息不恢复。修复为 IIFE 首部 `await Promise.resolve()`，确保共享 promise 赋值先于清理；同步单飞也做了同类防御。真实 Gateway B 断线恢复 E2E 现通过。
2. **严格 CSP 下虚拟列表样式**：`@tanstack/react-virtual` 的动态定位不能用 React 内联 `style` 属性；改为通过 ref 写入 CSSOM（`element.style.*`），保持 `style-src` 不放宽且控制台无 CSP 错误。
3. **主题对比度**：采用用户指定的 `theme-blue` 蓝色 primary；为 AA 将 `muted-foreground` 加深、保留对比安全 destructive，并通过真实页面对比度扫描。
4. **减少冗余请求**：私聊标题对当前用户不是创建者的房间直接使用 `created_by` 解析对端；成员列表查询只在成员 Dialog 打开时启用，避免 Room 打开即拉取成员。
5. **Dialog 可访问名称与焦点**：DialogContent 支持 `closeLabel`，设置/新建会话/成员各有准确名称；新建会话和成员 Dialog 显式归还焦点到触发控件。
6. **成员列表 fresh 读取**：成员 Dialog 打开时强制读取第一页，避免外部成员变化后显示旧 epoch/旧成员；409 冲突触发刷新后，显式重试可成功。

## 5. 验证矩阵

| 范围 | 命令（实际执行） | 结果 | 日志 |
|---|---|---|---|
| Web 静态/单元 | `pnpm --dir syncwave-web typecheck`；`pnpm --dir syncwave-web lint`；`pnpm --dir syncwave-web test` | 通过；45/45 单测 | [web-typecheck.log](web-typecheck.log)、[web-lint.log](web-lint.log)、[web-unit-tests.log](web-unit-tests.log) |
| 打包 | `pnpm --dir syncwave-web pack:dir` | 成功，Electron 45.7.0 x64 unpacked | [pack-build.log](pack-build.log) |
| S1 受控 fixture | `node --test tests/electron.e2e.mjs` | 2/2 通过 | [s1-electron-fixture.log](s1-electron-fixture.log) |
| S2 真实认证 | `node --test tests/auth.e2e.mjs` | 2/2 通过 | [s2-auth-real.log](s2-auth-real.log) |
| 真实健康 IPC | `node --test tests/real-backend.e2e.mjs` | 1/1 通过 | [real-backend-health.log](real-backend-health.log) |
| S6 同步 reset | `node --test tests/chat-sync-reset.e2e.mjs`（真实 PG 控制日志裁剪） | 1/1 通过；裁剪后先确认新会话不可见，校准命中 reset 后目录重建并出现两个新会话，既有房间内容保留 | [chat-sync-reset-e2e.log](chat-sync-reset-e2e.log) |
| S6 聊天 E2E 套件 | `pnpm --dir syncwave-web test:e2e:chat`（`--test-concurrency=1`，真实服务与容器停机/恢复） | 18/18 通过，exit 0；覆盖单应用全流程、双 Gateway、成员 409 与主动退出、长历史/IME、布局/对比度、并发 401 与 refresh 失败、请求取消、realtime 重复连接幂等、账号切换、待发/存储失败、断线恢复、sync/room reset、正常 WS 零逐条 sync、静默丢帧与恢复缓冲、双房间补拉、受控时钟 90s stale | [chat-e2e-suite.log](chat-e2e-suite.log) |
| 故意失败基线 | `node tests/negative/chat-negative-baseline.mjs` | 预期失败：7/7，exit 1，unexpected_passes=0 | [negative-baseline.log](negative-baseline.log) |
| Rust 工作区 | 固定 Rust 1.93.0 容器内 `cargo fmt --all -- --check; cargo build --workspace --locked; cargo clippy --workspace --all-targets --features integration --locked -- -D warnings; cargo test --workspace --locked` | fmt/build/clippy/test 全部通过 | [rust-workspace.log](rust-workspace.log) |
| Identity 真实集成 | 固定 Rust 1.93.0 + 真实身份/PostgreSQL/Redis 的 `cargo test -p syncwave-identity --features integration --test auth_integration --locked` | 6/6 通过 | [rust-identity-integration.log](rust-identity-integration.log) |
| OpenSpec | `openspec validate p1-react-chat --strict` | `Change 'p1-react-chat' is valid` | [openspec-validate.txt](openspec-validate.txt) |
| 敏感值扫描 | 对比 18 个环境秘密值，扫描 S6/相关源码/文档 199 个文本文件 | 0 findings | [secret-scan.txt](secret-scan.txt) |
| 文档链接 | 相对链接解析检查（S6 报告、README、AGENTS 与相关设计/验收/OpenSpec 文档） | 97 个相对链接，0 missing | [link-check.txt](link-check.txt) |

证据文件清单（SHA-256）见同目录 `file-manifest.sha256`；本报告不链接自身清单文件，避免哈希自引用。

## 6. 截图

- 三尺寸聊天主区：[chat-960.png](screenshots/chat-960.png)、[chat-1280.png](screenshots/chat-1280.png)、[chat-1440.png](screenshots/chat-1440.png)。
- 390px 会话列表/聊天：[chat-390-list.png](screenshots/chat-390-list.png)、[chat-390-chat.png](screenshots/chat-390-chat.png)。
- 长历史/IME：[chat-history.png](screenshots/chat-history.png)。
- 双节点：[chat-two-node-a.png](screenshots/chat-two-node-a.png)、[chat-two-node-b.png](screenshots/chat-two-node-b.png)。
- 断线恢复：[chat-reconnect.png](screenshots/chat-reconnect.png)。
- 同步 reset 后目录恢复与继续发送：[chat-sync-reset.png](screenshots/chat-sync-reset.png)。
- 同步恢复与状态：[chat-sync-recovery.png](screenshots/chat-sync-recovery.png)、[chat-two-room-recovery.png](screenshots/chat-two-room-recovery.png)、[chat-state-empty.png](screenshots/chat-state-empty.png)、[chat-state-loading.png](screenshots/chat-state-loading.png)、[chat-stale.png](screenshots/chat-stale.png)、[chat-muted-error.png](screenshots/chat-muted-error.png)。
- S6 单应用 UI：[chat-ui-1280.png](screenshots/chat-ui-1280.png)。
- S1 fixture 设置诊断：[s1-settings-1280.png](screenshots/s1-settings-1280.png)。

## 7. 未完成/不宣称

- S6 OpenSpec 任务清单已全部勾选；以上是 S6 实现者自测与真实 Electron E2E，不是 S7 独立验收，S7 的并发/故障/容量采样与独立签署尚未执行；不要用本报告代替 S7。
- 标注的测试边界：实时/协作代理只转发并向真实服务统计、丢弃或延迟流量；`user_control_events`/`room_events` 由真实 PostgreSQL 角色裁剪；校准触发、双房间补拉和 stale 用例用 Playwright 受控时钟推进计时（stale 用例同时让测试代理返回 503 触发真实失败路径后恢复）。没有任何代理或时钟注入伪造成功响应或替代真实数据库/消息服务。
- 对比度检查在状态稳定后采样；禁用按钮 150 ms 颜色过渡的中间帧未纳入，稳定态禁用按钮已满足 ≥4.5:1，状态控制台错误为 0。

用户随后给出的微信对齐方向（联系人/加好友/群聊发起与管理等）属于新的 OpenSpec 范围，须在 S6 收尾后按新变更规划与批准实施。
