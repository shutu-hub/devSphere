# im-stickers 个人表情收藏验收计划

日期：2026-12-16；适用变更：[im-stickers](../../openspec/changes/im-stickers/proposal.md)；状态：Apply 前冻结草案，执行结果与证据在实现及独立验收后填写；本文件当前没有实现/测试通过结论。

**im-core-capabilities 8.7 后续状态（2026-12-19）**：Sticker 来源可见性在既有 active 房间/成员、`join_seq`、未撤回、`content_type=sticker` 与 file_id 一致性之外，继续要求 `room_seq > GREATEST(join_seq,min_seq)`，且来源消息不存在调用者的 `message_user_deletions`；PG 行路径与 Redis pending 缓存路径都执行这些谓词。已确认收藏不因来源删除/清除失效，但删除/清除后不能以该来源新增收藏。真实证据见 任务 8.7 REPORT。

依据：[开发规范](development-standards.md)、[验收标准](acceptance-standard.md)、[P1 核心验收计划](p1-core-acceptance-plan.md)、[im-stickers design](../../openspec/changes/im-stickers/design.md)、[im-stickers specs](../../openspec/changes/im-stickers/specs/)、[im-stickers tasks](../../openspec/changes/im-stickers/tasks.md)、[Lead 第一阶段裁决](../refactor/wechat-im-parity/phase-1-decisions.md)、[im-files 验收计划](im-files-acceptance-plan.md)、[G2 验收计划](g2-contacts-groups-acceptance-plan.md)、[Web 设计草案](../refactor/wechat-im-parity/design-drafts/web-design.md)、[Collaboration 设计草案](../refactor/wechat-im-parity/design-drafts/collaboration-design.md)、[Files 设计草案](../refactor/wechat-im-parity/design-drafts/files-design.md)、[表情调研 05](../refactor/wechat-im-parity/research/05-stickers-emoji.md)、[schema/性能调研 07](../refactor/wechat-im-parity/research/07-schema-perf.md)、[环境注记](../refactor/wechat-im-parity/research/08-environment-notes.md)、[G2 design](../../openspec/changes/g2-contacts-groups/design.md)、[置顶 design](../../openspec/changes/im-conversation-pin/design.md) 与 [im-files design](../../openspec/changes/im-files/design.md)。

## 1. 范围与结论

本计划验证**个人表情收藏 M1**完整切片：Collaboration 收藏事实/迁移 0007/版本墓碑/API、Files `sticker_favorite` 引用与授权/生命周期、从收藏发送 sticker 的 owner/active-favorite 资格、`/v1/file-grants` 的 `sticker_favorite` context、`/sync` v4 完整枚举、Web/Electron “我的表情”/表情入口/本地 Unicode/本地最近使用/自上传图片成为表情，以及真实 PostgreSQL/Redis/NATS/MinIO/Files/Identity/Collaboration/Realtime/Electron 证据。

**进入 Apply/验收的强制前置**：G2（含迁移 `0003`/`0004`、sync v3 与联系人群 UI 基础）→ pin（迁移 `0005`）→ im-files（`0006_room_avatar`、真实 Files 服务/存储/引用事件流/ACL、WS v3 与实际验收）必须已完成并留证；本变更在其上追加 Collaboration `0007_sticker_favorites.sql` 与 sync v4。前置未完成时本计划结论为 `blocked`，不得跳过、复制 G2/pin/im-files 功能、修改其 artifacts/既有迁移或以 mock Files 求通过。

**明确不验证/非目标**：命名 custom emoji/`:shortcode`、sticker pack/多 pack/共享/导入分享/商店/付费/iframe/外部 GIF 搜索/reaction；普通 `image`/`file`/`text/plain` 消息直接收藏；服务端最近使用或最近使用同步；收藏通知/WS 帧/收藏 HTTP 列表/第二同步；新消息类型或消息文件列；修改 G2/pin/im-files 既有 artifacts；新 Files/Identity 服务/库/端口；生产部署、签名发布、备份恢复演练、提交/推送/归档。Files 的 `sticker_favorite` 引用/use_basis 断言/worker verify/事件消费/`aggregate_type=user` 属于本变更必须补齐或记录阻塞的依赖任务，不能以 im-files 的接口预留冒充已交付收藏 E2E。

最终结论只能是 `passed`、`failed` 或 `blocked`。任一必需场景失败或被阻塞不能被其它通过项抵消；实现者自测不是最终结论，必须由未参与实现的新独立 Agent 在集成后的真实 revision 上复验。当前状态是执行前草案。

## 2. 前置条件与门禁

1. **前置变更与迁移**：`bigint-snowflake-ids`、`im-no-foreign-keys` 已完成基线；G2、pin、im-files 已实现/应用并保存各自真实验证记录；入口数据库版本：Collaboration 在 im-files 后为 6，本变更后为 7；文件库/角色/MinIO bucket/stream/consumer/DLQ/ACL 与 Files 服务（默认 127.0.0.1:17005，MinIO 127.0.0.1:29000/29001，固定镜像 digest 按 im-files）真实就绪。前置未满足时 `blocked`，不继续。
2. **冻结设计与迁移**：本 change 的 proposal/design/specs/tasks 与本验收计划通过评审/OpenSpec 校验；`0007_sticker_favorites.sql` 冻结为 `user_sticker_favorites`、复合主键、无 FK/UUID/触发器/文件元数据、DDL sequence、`removed_at` 墓碑、Outbox `aggregate_type` 扩展及 user-only 文件事件 CHECK、runtime/migrator 权限；不修改 `0001`–`0006`；本轮不自动清理墓碑；不新增索引，除非按设计流程更新并另立迁移。设计变更必须同步四类 artifacts 与本计划。
3. **Files 接口缺口冻结**：在实现前按 design D4 确认 Files reserve 的 `use_basis`（`owner`/`source_visible`/`favorite`）、Files worker 对 `sticker_favorite` 的 verify/对账、Files 事件消费/Outbox Worker 对 `aggregate_type='user'` 的确认/释放、Files grant `purpose='sticker_favorite'` 的真实路径。缺口必须在本 change 的跨服务任务中补齐并获 Files/lead 协调；若涉及 Files schema/迁移或需修改 im-files 冻结 artifacts 而无法授权，则本验收写 `blocked` 并说明缺口，不能跳过或用假实现。
4. **真实依赖**：真实 PostgreSQL（项目库，含 Collaboration/Files/Identity）、真实 Redis、真实 NATS/JetStream（含独立 Files stream/consumer/DLQ/ACL 与 Outbox Worker）、真实 MinIO、真实 Identity/Collaboration/Realtime/Files 服务、真实打包 Electron。不得以 mock/SQLite/内存对象存储/假 Router/固定成功响应替代；不得使用/触碰其它项目 19000/19001 端口、容器、卷或数据。环境故障/Git 问题如实记录。
5. **权限、配置、密钥**：Collaboration runtime/migrator 角色、Files 独立 DB/角色、Identity Files caller、Collaboration→Files reserve 服务凭据、Files→Collaboration verify caller、sync token secret、`SYNCWAVE_FILES_READ_GRANT_SECRET`、Files endpoint 仅 Main 可见、Files bucket 私有/最小权限、NATS ACL、Outbox Worker Files 发布权限均已真实 provisioning；秘密不落证据；Files `/health/ready` 真实探测 PostgreSQL + MinIO（沿用 im-files）。
6. **同步/实时契约**：sync/room codec v4；`sticker_favorites` 必需页段形状；旧 v3/更早 token reset；WS 保持 im-files 的 v3、无收藏帧；Realtime BFF 透传且 2MiB 上限有真实最坏样本。旧 HTTP 客户端无版本 gate 的残余风险按 im-files 记录，不伪装所有旧客户端被拒绝。
7. **UI 合同与安全**：Web owner 已增补 `desktop-ui-design-contract.md` 与聊天/表情相关 UI 合同：composer 表情入口、我的表情/添加/移除 Dialog/来源菜单/本地最近使用、Main `FileContext`/`sticker_favorite` 授权、上传 `purpose='sticker'`、CSP 只使用 im-files 已批准 `blob:` 图片预览、错误/加载/空/权限/文件不可用/离线上传失败/无障碍；不引入新 UI/缓存/网络框架。真实 Electron 从普通 ACL 临时路径运行并保持 sandbox，禁止 `--no-sandbox` 或关闭安全选项；UI 合同/实现未完成前前端验收 `blocked`。
8. **无高风险未决冲突**：无未解决的范围/接口/错误码/版本/迁移顺序/依赖阻塞；有冲突先更新 OpenSpec 与合同再继续，不修改冻结断言求通过。

## 3. 证据与预算

### 3.1 证据格式

证据目录建议：`docs/engineering/evidence/wechat-im-parity/im-stickers/<attempt>/`。每个必需场景至少绑定：最终 revision/工作区指纹、环境和依赖版本、迁移版本/角色/权限、真实种子及数据规模、执行命令与退出码、原始日志/查询结果、独立 DB 断言、Files/MinIO 对象/字节或引用核对、NATS/JetStream/Outbox 观察、真实打包 Electron 路径/截图或可访问性记录、失败分母、耗时/资源/限制与残余风险。禁止把 token/grant/Authorization/文件字节/本机路径/敏感数据写入报告；失败与 `blocked` 如实列出，不能被其它通过项抵消。

### 3.2 最低预算

- 普通公开接口至少 20 次真实正式调用；核心收藏/同步/授权/发送流程 1/5/10 并发档各 ≥100 次正式调用；核心 JSON 性能 1/5/10 档各 ≥1000 有效样本，逐接口/场景/档报告成功率、P50/P95/P99、吞吐、错误/超时、CPU/内存、SQL/锁/连接/回落。点查/唯一键/索引范围 P99 ≤5ms；多表列表/同步页 P99 ≤10ms；公开 JSON 接口 P99 <100ms、核心 ≤50ms（沿用项目/G2/im-files 已冻结门槛）。
- 种子至少覆盖：5 万用户、2 万房间、100 万消息、30 万成员关系、10 万 Files、至少 5 万收藏行（含大量墓碑、热/冷用户、取消/重加版本）、500 成员群、真实 room/文件引用/Outbox；保留 P1/G2/pin/im-files 既有代表性种子与失败分母，不用小数据/内存估算。
- Files 元数据/授权 JSON 与**文件字节传输**分开测量；上传/预览/读写沿用 im-files 的 `purpose=sticker` 5 MiB、安全位图/解码上限、缩略图/失败边界与字节预算；`/sync` 在最坏联系人/收藏/房间组合下验证 2MiB 上限，超限显式失败、不截断、不推进错误游标。
- 所有受影响运行时 SQL 必须真实执行 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；不接受未批准的大表 Seq Scan、无界排序或 OFFSET。至少两轮真实的 Files/MinIO/PG/NATS/服务停止/恢复观察窗口；并发/故障/重启场景记录真实锁等待、连接、重试/超时和恢复结果。
- 证据需要包含失败分母和未测/阻塞项；任何预算不达标先记为 `failed` 并修复复验，不以降低预算/缩小种子使结论通过。

## 4. 核心验收矩阵

### 4.1 前置、迁移、角色与资源

| 场景 | 期望与证据 |
| --- | --- |
| G2/pin/im-files 前置门禁 | 在最终 revision 核对 G2 `0003`/`0004`、sync v3、pin `0005`、im-files `0006_room_avatar`、Files 服务/stream/ACL/Identity caller/WS v3 的真实实现与应用/验收证据；迁移版本 Collaboration=6、Files=1、FK=0；缺失则 `blocked`，不跳过、不修改前序 artifacts/迁移、不复制功能 |
| 0007 迁移 | 真实 PG 空库 fresh（0001→0007）、已有 G2/pin/im-files 数据升级（0006→0007）、重复 migrator 幂等；表/复合主键/sequence/CHECK/runtime-migrator 权限；`removed_at` 墓碑规则；FK/UUID=0、无文件元数据/触发器；旧数据行/消息序号/已读/其他表不变；失败整体回滚不自动修复 |
| Outbox 聚合约束 | `aggregate_type` 允许 room/message/user；user 仅用于 `file.reference.confirmed`/`file.reference.released`；违反约束/旧数据兼容负向测试；`aggregate_version=favorite_version`；不新增 Outbox/控制事件类型除非设计冻结 |
| Files/平台资源 | 复用 im-files 的 Files DB/角色/MinIO bucket/stream/consumer/DLQ/ACL/Outbox Worker/服务端口与健康；provisioning 只用本项目资源且不触碰其它项目；Files `/health/ready` 真实 `postgres`+`object_storage`；不新增服务/端口/数据库/表 |
| 缺口门禁 | 对照 design D4/任务清单检查 Files reserve use_basis、verify/worker、事件消费/user aggregate、grant purpose 四个缺口是否有真实实现与归属；缺失/需改 Files schema 时 `blocked` 并记录，不以假接口/假确认绕过 |

### 4.2 收藏 API、来源、幂等与并发

| 场景 | 期望与证据 |
| --- | --- |
| 添加来源 | 用户 Bearer；body `{file_id, source_message_id?}` 严格校验/未知字段拒绝；带来源时验证 active 房间、active 成员、`message.room_seq > join_seq`、未撤回、`content_type='sticker'`、file_id 一致；普通 `image`/file/text、不可见/已撤回/不匹配来源返回 `sticker_favorite_source_not_visible` 且不泄露无关存在性；不带来源时 Files 以 owner/purpose=sticker 成功证明 |
| 添加流程/响应 | 事务外分配新版本并调 Files reserve（`ref_type=sticker_favorite`、`ref_id=user_id`、`scope_id=NULL`、`ref_version`、`use='favorite'`、`use_basis=owner/source_visible`）；本地事务条件写入与同事务 confirmed Outbox；200 `{file_id,saved_at}`；无文件名/MIME/尺寸/URL/对象 key/版本；无消息/已读/房间/控制事件副作用；未确认/失败不留半行 |
| 添加幂等/冲突 | 已活跃重试 200 当前 saved_at，不分配新版本/不调 Files/不写事件；并发 add/remove/re-add 最大版本胜出，旧版本不覆盖/不复活；目标未达成且有更高版本时 409 `sticker_favorite_version_conflict`；客户端同步重读，不自动重试；同一 file_id 不重复 |
| 取消 API | 已取消/不存在 204 幂等无新事件；活跃→墓碑+更高版本+同事务 released Outbox（aggregate_type=user）→204；不删文件/原消息/其它用户收藏，不调用 Files HTTP；并发旧删除不能删除新收藏/更高版本；历史旧 grant 至多 30s 可用 |
| Files reserve/并发/失败 | Files 不可用/拒绝/超时：零收藏行/零确认事件、无消息/序号/ACK 假成功、稳定错误映射；Files 已有的未确认预留受保护并由 verify 对账；超时/本地事务失败/同版本或更高版本竞争均有真实测试；序列空号允许 |
| 权限/隐私 | 未认证/跨用户/伪造 user_id/服务 token/管理员旁路拒绝；用户不能查询/修改/删除他人收藏或通过存在性探测获取无关信息；错误/日志/响应不含文件元数据/URL/对象 key/token/grant；无收藏 GET 列表、无第二同步/WS 帧 |

### 4.3 Files 引用、事件、verify、读 grant 与 GC

| 场景 | 期望与证据 |
| --- | --- |
| 预留/确认/释放与版本 | 收藏 add 的 reserve→本地 confirmed Outbox→Files 确认；cancel 的 release 只删除严格更高版本；重复/乱序/迟到/旧版本事件幂等安全；更高版本重加不被旧 release 损坏；Files `file_references` 使用真实 `sticker_favorite`、`ref_id=user_id`、`scope_id=NULL`；未确认引用保护对象 |
| 事件/消费者的隔离 | 收藏 confirmed/released 为 schema 2、aggregate_type=user、最小 payload（无正文/文件元数据/URL/对象 key）；Outbox Worker 发布到独立 Files stream，不进入 `events.collaboration.>`；Router/Realtime 不消费、不产生 WS；Files 范围释放 `file.scope.released` 只释放 message/room_avatar，保留收藏；DLQ/失败规则按 im-files |
| verify/worker 对账 | Collaboration internal verify 只接受受信 Files caller、≤50；收藏 active 仅当活跃行且版本匹配；Files worker 对超 horizon 未确认 `sticker_favorite` 预约调用 verify：active 确认、明确 inactive 且未更高版本取代释放；超时/不可用/失败不释放、不伪造；worker/NATS/PG/Collaboration 重启与事件丢失可恢复 |
| 来源生命周期 | 离开来源房间/被移出/退群、来源消息撤回、群解散都不删除有效收藏/墓碑/引用；`scope.released` 不删除收藏；收藏仍可按当前活跃事实读取/发送；原消息/房间读取权限仍按原规则拒绝；取消后新读取/新发送立即拒绝 |
| 读 grant 与撤销 | `POST /v1/file-grants` context `sticker_favorite` 只按当前活跃收藏签发 `purpose=sticker_favorite`，最多 50 项、拒绝项省略、TTL≤30s；活跃收藏与来源房间成员无关；Files 验证签名/当前 Identity 会话/文件 ready/未删除/安全位图、不回调 Collaboration、不用引用表授权；错用户/会话/文件/purpose/过期/取消后读被拒，旧 grant ≤30s；无 grant/token/对象 URL 到 renderer/日志 |
| GC/对象/字节 | 有有效收藏/消息引用时 GC 不删文件；取消后 release 成功且无其它引用，按宽限先对象后 DB 行回收；失效/删除文件新读取拒绝；Files/MinIO 真实停止/恢复、对象缺失/DB 对象不一致、GC 与 reserve/confirm/release 竞争、未确认预留对账；不复制文件字节/元数据，无用户硬删 |

### 4.4 从收藏发送 sticker、消息与幂等

| 场景 | 期望与证据 |
| --- | --- |
| 资格扩展 | `sticker` 新消息允许文件 owner 或当前活跃收藏；非 owner 的活跃收藏可成功发送；owner 未收藏仍按 owner 路径成功；`image`/`file` 仍只 owner；既非 owner 又无活跃收藏拒绝且无消息/序号/Outbox；Files reserve `use='sticker',use_basis='favorite'` 真实支持/验证 |
| 事务与并发 | 发送在事务外按当前收藏选 basis、Files reserve；本地事务锁房间并复验收藏仍活跃；取消与发送并发时复验失败不写消息/序号/事件；事务内无外部调用；无回退伪造 owner；未确认预约可对账 |
| 消息契约/幂等/撤回 | 消息 content_type/content 仍为四种类型/单 file_id 规范 JSON；无文件元数据/收藏版本/来源字段；同 `client_msg_id` 同内容重试跳过 Files 返回原 ACK（即使取消/撤回/解散），不同内容 `message_conflict`；撤回/字段保留/消息顺序/读已读与既有规则无回归；发送后消息 ref 与收藏 ref 独立 |
| 协议边界 | WS 保持 v3 protocol、无收藏帧/新类型；Router 不消费 Files 事件；发送结果/取消/失败可见；不从最近/缓存把收藏失败改成 image/file 或伪造成功 |

### 4.5 `/sync` v4 与 Realtime

| 场景 | 期望与证据 |
| --- | --- |
| codec/响应 | sync 与 room after_change 共享 codec v4；sync token 带收藏页进度；响应必含 `sticker_favorites`，items `{file_id,saved_at}`、`has_more`；仅活跃行、file_id keyset/limit+1、与其它页段同一只读快照；不返回墓碑/`favorite_version`/文件元数据；页大小沿用现有 limit |
| 旧 token/reset | 旧 v3/更早 sync 与 room after_change token 返回 reset 语义；不将旧响应当空/最新；客户端完成新轮次前保留旧完整集合；v4 reset 后从新轮次重建 |
| 客户端集合规则 | 唯一权威收藏 Query；只在完整收藏页段 `has_more=false` 后原子替换；失败/取消/非法页保留旧集合/进度；删除通过缺失收敛；写成功后驱动新轮次并等待确认，不以写响应当全集；无 HTTP 收藏列表、第二同步/轮询、第二实体 store |
| Realtime/BFF/边界 | Realtime BFF 仅透传 v4 token/响应，无收藏业务逻辑；2MiB 上限在最坏响应下真实验证，超限显式失败不截断；WS 仍 v3、无收藏帧、无 Files 事件消费；旧客户端 v3 reset 与旧 HTTP 残余风险在报告记录；P1/G2/pin/im-files 同步/WS 回归通过 |

### 4.6 Electron 真实 UI 与无障碍

| 场景 | 期望与证据 |
| --- | --- |
| 表情入口与本地 emoji | composer 表情入口可键盘访问；Unicode 数据静态随应用提供、分类/中文搜索无远端请求；无 pack/商店/shortcode/iframe/GIF 搜索/reaction 入口；不自动发送、不破坏 IME/Enter/Shift+Enter |
| 我的表情 | 来自 v4 完整 `sticker_favorites`（唯一列表）；加载/空/错误/权限/文件不可用真实状态；缩略图/数据经 Main/Files 以 `sticker_favorite` grant 获取；添加/移除经确认 Dialog、写后等待完整同步；不假收藏/假缩略图/不把写响应当权威全集 |
| 来源保存 | 仅未撤回的 sticker 消息有“添加到我的表情”，携带 `source_message_id`+`file_id`；普通 image/file/text 无该入口；成功前显示进行中，完整同步后显示；来源撤回/离群/群解散不撤销已确认收藏；失败保留真实状态 |
| 自上传/发送 | 原生选择→Files `purpose=sticker` ready→收藏 API；不自动发消息；上传/收藏/同步状态分离；离线/取消/失败不假 ready/假收藏；显式重试新文件 ID；从收藏/最近发送 sticker 成功显示/失败真实，不转 image/file |
| 最近使用/账号隔离 | 本地 IndexedDB 按账号隔离、不同步/无服务端最近；约 27 条去重/最新在前；Unicode 插入与图片 file_id 记录；不存文件元数据/字节/路径；退出/切换账号清内存/任务、不泄漏其他账号；失效项可显式移除，发送失败真实 |
| Main/CSP/安全 | renderer 无 token/grant/Files endpoint/对象 URL/key/路径；Main 每次具体操作取 `sticker_favorite` 授权、校验 frame/参数/账号/句柄；收藏添加/取消经 Main 用户会话 JSON 路由，白名单只新增固定 POST/DELETE、不新增 GET 收藏列表；`/v1/file-grants`/Files/MinIO/任意本地路径不在 renderer 可调用白名单；CSP 仅已批 `blob:` 图片预览、无外部源/放宽 connect-src；sticker 只安全位图预览；真实打包 Electron 从普通 ACL 临时路径运行并保持 sandbox（禁用 `--no-sandbox`） |
| 无障碍/回归/证据 | 对比度≥4.5:1、约 44px 操作、键盘/焦点归还/IME/reduced-motion、390px 与桌面窗口无整页横向溢出；加载/空/错误/权限/冲突/离线/文件不可用均有真实可访问状态；P1 聊天/认证/同步/重连/WS v3/G2/pin/im-files UI 回归；截图/日志/无障碍检查与失败分母真实 |

### 4.7 安全、隐私、范围与回归

| 场景 | 期望与证据 |
| --- | --- |
| 认证/内部接口/隔离 | 收藏 API 只接受用户会话；Files reserve/verify 只接受对应服务凭据、不接受用户 token；伪造 actor/user_id/跨库访问/内部路径调用拒绝；Files 不读 Collaboration DB，Collaboration 事务内无外部调用 |
| 最小信息披露 | 来源不可见/其它用户文件不泄露存在性；响应/同步/消息/Outbox/日志/metrics 无 token/grant/Authorization/文件字节/文件名/MIME/URL/对象 key/数据库 URL/本机路径；日志/错误脱敏、证据秘密扫描通过 |
| 范围守卫 | 无 pack/多 pack/商店/命名 custom emoji/shortcode/iframe/GIF 搜索/reaction；无普通 image 消息收藏；无服务端最近使用/收藏通知/收藏 WS 帧/HTTP 列表/第二同步；无新 Files/Identity 服务/库/端口/NATS 资源；不改 G2/pin/im-files artifacts、前序迁移或业务范围外代码 |
| 回归 | P1 认证/房间/消息/已读/撤回/待发/长历史/同步/重连/WS v3，G2 联系人群，pin，im-files 文件/图片/表情消息/群头像/UI 全部回归；旧 v3 sync/room token reset、旧 HTTP 客户端残余风险和未测项在报告明示；旧测试不能通过删除权限/安全断言或 mock 保绿 |

## 5. 验证层次与故障注入

1. **规则/契约层**：状态/版本/错误/严格 JSON/来源规则、UI 校验器与本地最近使用账号隔离等纯规则；使用真实接口契约测试固定请求/响应/错误形状，不用规则替身代替真实依赖。
2. **真实依赖集成层**：真实 PostgreSQL（迁移/约束/角色/事务/EXPLAIN）、Redis、NATS/JetStream、MinIO、Identity、Collaboration、Realtime、Files；覆盖实际 HTTP/WS 入口、Files reserve/verify/事件、Outbox Worker/consumer/DLQ、sync v4、真实文件字节/缩略图与对象生命周期。禁止 SQLite/mock 对象存储/内存 Router 作为最终证据。
3. **真实入口与 Electron E2E**：真实打包 Electron（普通 ACL 临时路径、保持 sandbox）驱动完整登录/同步/表情入口/收藏/上传/发送/移除/跨设备/失败/权限/文件不可用/账号切换/CSP/IPC/无障碍；至少两轮应用重启/重连/会话撤销/离线恢复。
4. **故障/恢复**：真实停止/恢复 Files、MinIO、PostgreSQL、Redis、NATS、Identity、Realtime、Collaboration、Outbox Worker/Files worker；注入 Files reserve/verify 超时或拒绝、Outbox/事件丢失/重复/乱序、Outbox Worker/consumer 重启、G2/pin/im-files 依赖不可用、sync 中断/reset、上传离线/断连、会话撤销、GC 与 reserve/confirm/release 竞争。至少两轮观察窗口验证不假成功、不丢已提交收藏、不误删引用/对象、不越过授权/旧 grant 30s 边界、故障后对账/恢复。
5. **证据复核**：由未参与实现的新独立 Agent 在最终 revision 重跑关键证据，核对 revision/环境/种子/迁移版本/命令/退出码/原始日志/DB 与 MinIO/NATS 状态/失败分母/秘密扫描；最终只签 `passed`/`failed`/`blocked`。实现者自测、规划与本计划的检查清单不能替代最终独立验收。

## 6. 退出条件与最终结论

- [ ] 所有必需规格场景与第 4 节矩阵在真实 PostgreSQL/Redis/NATS/MinIO/Identity/Collaboration/Realtime/Files/Electron 上通过；命中率/样本/预算/种子/失败分母和证据路径可复核；无未批准 Seq Scan/无界排序/OFFSET。
- [ ] 迁移 0007 在 fresh/升级/重复/权限/无 FK/FK=0/no UUID 下通过；G2/pin/im-files 前置证据真实成立；Files 缺口全部补齐或明确列出并 `blocked`，不存在假设接口已就绪/假确认/假集合。
- [ ] `/sync` v4/reset/完整替换/2MiB、WS v3 无新帧、Realtime 透传、收藏 API/授权/发送/事件/verify/GC 与跨设备/权限撤销/旧 grant 30s 窗口全部覆盖；不出现 HTTP 收藏列表/第二同步/服务端最近使用/新 WS 帧。
- [ ] 真实打包 Electron（保持 sandbox、普通 ACL 临时路径）完成表情/收藏/上传/发送/移除/来源保存/最近/跨账号/CSP/无障碍/失败与回归；UI 合同已增补且实现一致；不显示假数据。
- [ ] 安全/隐私/秘密扫描/日志脱敏、权限隔离、最小错误、范围守卫与 P1/G2/pin/im-files 回归通过；残余风险（无收藏上限/限流、墓碑不自动清理、同步收敛延迟、旧 HTTP 客户端、外部先例覆盖限制、Files 缺口/环境限制）如实记录。
- [ ] 最终结论由未参与实现的新独立 Agent 签署，只能 `passed`/`failed`/`blocked`；失败/阻塞项不能被其它通过项抵消；未通过前不更新验收通过记录、不宣称实现/测试/独立验收通过。
- [ ] 仅在获得 lead 明确授权后更新执行记录/证据索引；不自动提交、推送、归档、发布或生产部署；本计划当前没有任何通过结论。
