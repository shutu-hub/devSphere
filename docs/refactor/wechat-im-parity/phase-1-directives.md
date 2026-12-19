# 微信式基础 IM Phase 1 设计指令

日期：2026-12-16；状态：Phase 0 调研已完成，Phase 1 设计进行中。本文是 lead 给服务设计/实现 owner 的边界与决策，不是验收结论；最终 schema/API/版本必须进入 OpenSpec 并冻结。研究证据见 [research/](research/README.md) 下 01–07 与 [环境注记](research/08-environment-notes.md)。

## 1. Lead 已定范围

1. **联系方式**：好友申请、好友关系、私有备注、解除好友、黑名单/解除黑名单。采用无序对式好友关系、独立申请/备注/黑名单表；无外键；每次新申请新雪花 ID；未处理申请按无序对部分唯一；关系写使用项目现有用户对事务锁。好友门禁、仅好友可邀请/初始群成员、反向申请处理是**明确的产品策略**，研究已标出精确先例不足，不得写成“三家共识”；方向和权限矩阵见 [01-contacts.md](research/01-contacts.md) 与现有 G2。
2. **群**：复用 `rooms`/`room_members` 不新建群表；群名/公告/状态/全员禁言/资料版本、owner/admin/member、唯一 active owner、禁言/转让/退出/解散。保留 `join_seq` 加入前隐藏和 `membership_epoch`；群头像在 Files 可用后按独立变更接入，不提前保存不可用 URL 或伪造头像。见 [02-groups.md](research/02-groups.md)。
3. **会话置顶**：per-user 置顶存储在当前 active 成员状态（或经设计证明为更小的同域模型），跨端/服务端持久，不建第二同步；不改变已读/未读事实。**免打扰后置**：当前无 Notifications/本地通知链路，不能只写一个不会产生任何实际效果的空开关；等通知能力进入时一起实现。见 [03-conversation-actions.md](research/03-conversation-actions.md)。
4. **撤回**：保留现有 P1 语义（原发送者、可见且 active、幂等、保留消息行/版本/room_events/Outbox、无服务端时限、无管理员代撤、无物理删除）。新增文件/图片/sticker 消息必须与撤回后的内容/引用清理一致；不能解决时先做设计，不得假实现。
5. **文件/图片**：新设 Files 服务作为文件元数据/对象存储/引用生命周期的唯一 owner，真实 MinIO；上传走服务端代理/受控字节流（不做证据不足的客户端预签名直传）；消息只保存 file ID 与必要业务引用，不复制文件名/大小/MIME/URL/宽高；一个事实一个 owner。下载/预览授权必须由拥有消息/群/收藏权限的业务 owner 证明，Files 不能因为 ID 可猜就用“不可猜测”当授权。见 [04-files-media.md](research/04-files-media.md)。
6. **表情**：最小可用 M1：Unicode emoji（文本）；独立 `sticker` 消息引用 Files 的 file ID；服务端个人表情收藏、跨端；最近使用仅本地、不同步。**Lead 默认把“用户表情收藏关系”归 Collaboration**（消息可见性/保存资格/同步均在业务侧），Files 拥有文件事实与对象；如设计证明确有致命问题再回报改派。不做命名 custom emoji 目录、`:` shortcode、多 pack/共享/导入/商店/付费/reaction、iframe/GIF widget；不做平行图片存储。见 [05-stickers-emoji.md](research/05-stickers-emoji.md)。
7. **UI**：按 [06-client-ux.md](research/06-client-ux.md) 的最小 Surface 设计：通讯录/新的朋友/备注/黑名单入口、群信息/群管理、置顶、撤回动作、图片/文件/表情/我的表情；现有 shadcn/Tailwind 语义 token、TanStack Query 权威缓存、Zustand 本地状态与受控 Main/Preload 边界。不新引入 UI 框架/第二缓存。
8. **不在本轮**：语音/视频消息与通话、搜索、离线/移动推送、邮件/短信、Social、RTC、支付/小程序/公众号、公开群/二维码/审批入群、消息编辑、回复/转发/@提及/群昵称（除非后续单独决策）、消息硬删除/仅我删除；生产部署、提交/推送/归档。

## 2. 服务所有权与数据边界

| owner | 拥有的事实 | 不应拥有 |
| --- | --- | --- |
| Collaboration | 好友申请/关系/备注/黑名单；rooms/room_members/messages/room_events；群资料/角色/禁言/转让/解散；置顶；消息/撤回；用户表情收藏关系 | 文件字节/对象元数据；Redis 事实；设备/身份资料副本 |
| Files（新服务） | 文件元数据、对象存储引用、上传/下载字节、引用生命周期/清理；群头像/表情的文件事实；真实 MinIO | 房间/消息权限事实；消息内容；用户身份库；跨服务业务规则 |
| Identity | 身份、密码、设备和公开资料；精确用户名与批量的内部解析 | 联系人/黑名单/群/收藏事实；不为本轮新建用户特征表 |
| Realtime | 认证后的 `/sync` BFF 与 WebSocket 传输/路由、协议适配 | 业务库、联系人/群/文件授权规则、第二同步来源 |
| Web/Electron | UI/交互/权威缓存消费、可控 IPC、CSP、可访问性 | 业务事实、token 泄漏给 renderer、任意 URL/文件下载代理 |

- 所有强事务留在本服务 PostgreSQL 事务；事务内不调用 Identity/Files/NATS/Redis 或任何外部网络。跨服务失败用版本化 API/Outbox/Inbox/补偿，不宣称跨系统 exactly-once；引用生命周期不能因为一次请求失败就静默丢文件。
- Files 需要独立数据库/迁移/runtime 与 migrator 授权；新增 Files 的 Snowflake 命名空间/实例配置须经 lead/platform 分配；不能复用未声明的 namespace。MinIO 只存对象，数据库仍是元数据事实。
- 新服务连接配置/本地 compose/测试夹具必须真实可用；发现端口/卷/容器所有权时只操作本项目资源，不能碰其它项目容器或数据卷。

## 3. 必须由 Phase 1 设计回答的跨服务契约

1. 上传：用户到 Files 的认证、内容嗅探/大小/图像像素与帧数限制、上传完成/失败/重试、幂等、对象最终化。
2. 发送引用：Collaboration 如何在事务外验证 sender 对 file_id 的资格（所有权/可用状态/purpose），如何阻止“校验后被删除”的竞态；Files 的引用登记与清理如何可靠收敛。
3. 读取：消息/群头像/表情收藏的下载/预览如何由 Collaboration 的权限事实授权，再由 Files 服务字节；不能公开任意对象 URL；需要在离开群/重入/撤回/解散/删除好友/跨端等场景正确拒绝或允许。
4. 收藏：如何把收到的 sticker 保存为个人收藏（原消息可见性 + 离开房间后仍可读）；如何上传自己的图片成为表情（若纳入 M1）；Files 引用与 Collaboration 收藏关系如何对齐/清理。
5. 协议/同步：当前 ID 基线为 sync token v2、WS protocol v2。G2 联系人/申请/黑名单需要新的同步页段（预计 token v3）；新消息内容类型将影响当前只认 `text/plain` 的 server/client/待发/fingerprint 解析。设计必须明确每个可观察新语义的版本、兼容/重置行为、旧客户端处理，不能静默丢帧/丢字段。Designers 提出最小版本递增方案由 lead 冻结。
6. 群事件写放大：解散/成员移除的控制事件与 Outbox 语义（是否保留逐成员事件）以现有代码可验证为准，不能以新机制掩盖性能问题。
7. 查询/索引：所有新增/受影响运行时 SQL 的查询清单、索引与代表性 `EXPLAIN (ANALYZE, BUFFERS)` 计划；当前 `list_rooms`/sync 目录的排序路径已被调研标为需要优先验证的索引风险，见 [07-schema-perf.md](research/07-schema-perf.md)。

## 4. 版本与迁移顺序（建议，最终由 lead 冻结）

- 方案学/无外键基线单独变更，预计 Identity 与 Collaboration 各一条 `0002_remove_foreign_keys` forward-only 迁移；保留所有主键、唯一、CHECK、部分唯一索引；去掉依赖 FK 报错的现有测试/清理顺序，补孤儿检查。此变更先于/并行于功能迁移，不把删除外键混入 UI 功能迁移。
- 联系人/群组变更先以 G2 为工作输入，必须按本轮研究重写/补齐后再 Apply；预计 Collaboration `room`/联系人迁移号顺延。新表无 FK、雪花 ID、正式索引由设计冻结。
- 文件、置顶、表情各为独立设计/迁移；不预先添加无对应行为的字段（如不可用的群头像/免打扰）。所有迁移只追加，不编辑已发布 0001。
- 任何删除/修改现有约束或测试的迁移必须有明确设计选择和真实 PG 验证，不能为通过测试而放宽安全断言。

## 5. 性能/安全/验收要求

- 运行时 DML SQL 全部进入查询清单；每个核心/受影响查询在代表性数据上给出真实 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，点/keyset 目标 P99 ≤5ms、复杂页 ≤10ms；JSON 接口硬门槛 P99 <100ms、热点 ≤50ms（1/5/10 并发，每档每接口 ≥1000 有效样本，最终验收再加高样本复验）；文件字节传输单独测量首字节/吞吐/取消/失败。
- 服务端不得信任客户端提供的文件元数据/ID 授权/发送者归属；下载不能以 ID 不可猜当授权；CSP/sandbox/contextIsolation/nodeIntegration 不可降级；不得把 token 给 renderer；上传/下载的 Main/Preload IPC 必须窄、参数/大小/取消/跨账号回归覆盖。
- 每个实现切片都要有真实 PostgreSQL/Redis/NATS（Files 还必须有真实 MinIO）/Electron 链路；Electron 当前环境按 [环境注记](research/08-environment-notes.md) 使用真实打包应用到普通 ACL 临时路径运行，保持 Chromium sandbox；不得用 `--no-sandbox` 或浏览器 mock 替代。
- 真实数据最小种子规模（Phase 0 调研建议）：5 万用户、2 万房间、100 万消息、30 万成员关系、25 万好友关系、10 万文件；完整性能复验按工程验收计划执行。Phase 1 设计必须列出 seed 生成、查询枚举、计划/预算脚本和验收证据落点。
- 研究与决策引用真实代码（仓库 commit/路径行号），不伪造已执行性能/测试；当前所有性能测量都需后续真实运行。

## 6. 当前设计任务（Phase 1 并行）

- **Collaboration owner（服务设计，不写业务代码）**：基于研究 01/02/03/05/07 与现有 G2/服务代码，提交联系人/黑名单/群/置顶/消息内容/个人表情收藏的集成设计草案（候选 schema/索引/API/同步/事件/并发/权限/迁移号、跨服务契约、真实测试与 EXPLAIN 计划、与 Files/Realtime 接口）。必须明确哪些现有 G2 设计需保留/替换/删除。
- **Files owner（服务设计，不写业务代码）**：提交 Files 新服务设计草案（独立 DB/迁移角色、files/引用表、上传/下载/授权/引用/清理、MinIO/对象布局、认证与内部契约、素材/群头像/表情文件、错误/幂等/失败恢复、测试与性能、部署/本地联调步骤）。与 Collaboration 的边界按本指令默认归属，发现致命问题及时回报。
- **Lead**：整合两份设计为 holistic 数据模型/API/协议/变更集合，解决文件引用与同步/协议版本、迁移号、FK 移除和查询索引；之后启动 Realtime/Web/Verification 设计/实现与 OpenSpec 冻结。

设计草案只写各自的 `docs/refactor/wechat-im-parity/design-drafts/*.md`，不得改业务代码、OpenSpec、tasks、AGENTS、配置、依赖、容器或数据库；不得 commit/push；不得把建议当已冻结结论。
