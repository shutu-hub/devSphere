# Tasks

状态：Apply 前规划任务清单，全部未开始；本轮没有实现、配置、迁移、依赖或测试改动。完成以真实代码/配置、真实 PostgreSQL/Redis/NATS/MinIO/Identity/Collaboration/Realtime/Files/Electron 测试、规格场景与脱敏证据为准，不以 mock、内存替身、固定成功响应或实现者自测声明代替。任务按 owner 分工；共享文件归属见 design。前置顺序：**G2 → pin → im-files（0006、Files 服务/引用、WS v3）→ 本变更（0007、sync v4）**；前置未完成时后续任务保持 blocked，不复制/修改前序功能。

## 0. Lead/Platform — 前置门禁、接口冻结与跨服务缺口

- [ ] 0.1 核对并记录真实前置：G2 `0003`/`0004`、sync v3 与既有 UI、pin `0005`、`im-files` `0006_room_avatar`、Files DB/角色/MinIO/stream/consumer/DLQ/ACL、Identity Files caller、Files 服务与 WS v3 的迁移/实现/验收证据；记录最终 revision、工作区指纹、迁移版本、FK=0、环境与种子。任一缺失/未验收时，本变更 Apply/验收写 `blocked`，不跳过、不修改已冻结的 G2/pin/im-files artifacts，不复制前序功能。
- [ ] 0.2 Lead/各 owner 冻结本 change 契约：`0007_sticker_favorites.sql`、表/sequence/墓碑/Outbox CHECK、收藏 API 路径/body/状态码/错误码、Files reject 错误映射、`favorite_version` 分配与并发返回、`use_basis` 枚举（`owner`/`source_visible`/`favorite`）、Files reserve/verify/collect 事件字段、sync v4 token/页段字段、FileContext/Main IPC 与 UI 合同增补、验收种子/预算/故障窗口。修改任一默认值必须同步 spec/design/tasks/验收计划，不修改已冻结断言求通过。
- [ ] 0.3 由 lead/Files owner 在实现前确认并公布跨服务接口缺口清单与所有者：① Files reserve 支持 `sticker` 消息 `use_basis='favorite'` 及收藏引用 `owner`/`source_visible`；② Files worker/verify 支持 `sticker_favorite` 对账；③ Files 事件消费与 Outbox Worker 支持 `aggregate_type='user'` 收藏确认/释放；④ Files grant 验证 `purpose='sticker_favorite'` 的真实路径。缺口未在 im-files 交付的部分必须在本 change 的任务中实现并验收；如涉及 Files schema/迁移或 im-files artifacts 修改，先取得 lead 单独授权，否则记录 blocked，不用假接口绕过。
- [ ] 0.4 确认共享文件所有权与并行开发边界：platform 仅拥有工作区/配置/迁移编排/资源与前置；Collaboration、Files、Realtime、Web 各 owner 修改自身源码；本变更不修改 G2/pin/im-files artifacts、既有迁移、正在进行的其他变更或共享配置；跨 owner 改动必须协调，不并发覆盖。
- [ ] 0.5 Web owner 在实现前增补并评审 `docs/engineering/desktop-ui-design-contract.md` 与聊天/表情 UI 合同（表情入口/我的表情/添加/移除 Dialog/来源菜单/最近使用/账号隔离/Main FileContext/CSP/错误/无障碍），沿用 im-files 已批准的 `blob:` 与文件组件登记；未完成 UI 合同/CSP 审核前不进入前端 Apply。

## 1. Collaboration — 迁移、数据模型与仓库操作

- [ ] 1.1 在 G2/pin/im-files 已应用且证据成立后新增 `syncwave-rust/services/collaboration/migrations/0007_sticker_favorites.sql`：按 design D2 创建 sequence/table/CHECK/GRANT，并扩展 `outbox_events.aggregate_type` CHECK 与 user-only 文件事件约束；不修改 `0001`–`0006`、不建 FK/UUID/触发器/文件元数据列。真实 PG 覆盖空库 fresh（0001→0007）、已有数据升级（0006→0007）、重复 migrator 幂等、约束负向、FK/UUID 计数 0、runtime/migrator 权限负向、旧数据保留；前置缺失/迁移失败保持 blocked/回滚，不自动修复。
- [ ] 1.2 实现收藏 repository：事务外 sequence 分配；按 `favorite_version < incoming` 的条件 INSERT/UPDATE、取消条件 UPDATE、墓碑保留/再收藏；只在版本更高且目标变化时写状态；所有 SQL 参数化、无外部调用/无跨库查询。覆盖空号、单调性、旧版本不能覆盖、重复/并发、sequence 并发/锁等待、墓碑与 `saved_at` 语义的规则/真实 PG 测试。
- [ ] 1.3 为 `0007` 与全部受影响 Collaboration SQL 建立查询清单和真实参数（含热/冷用户、大量墓碑、并发 add/remove/re-add、同步 keyset、点查、Outbox 插入）；在真实 PostgreSQL 代表性数据上执行 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，保存查询计划/延迟/锁/连接证据；确认无未批准的大表 Seq Scan/无界排序/OFFSET。若预算不达标，先修 SQL/数据模型或按设计新增独立迁移，不降低门槛。

## 2. Collaboration — 收藏 API、发送资格、Outbox、verify 与读授权

- [ ] 2.1 实现 `POST /v1/stickers/favorites`（用户 Bearer；严格 JSON/ID 校验；活跃目标幂等；来源消息校验：active 房间/成员/`room_seq > join_seq`/未撤回/sticker/规范 content file_id 一致；无来源走 Files owner 路径；不提供第二列表）。非活跃时按 D3 顺序分配版本、Files reserve（`sticker_favorite`、`ref_id=user_id`、`scope_id=NULL`、`ref_version`、`items` 的 `use/favorite` 与 `use_basis`）、本地事务 + `file.reference.confirmed` Outbox、200 `{file_id,saved_at}`；Files/本地失败零行/零事件，不自动重试。真实 HTTP/PG/Files/Identity 测试覆盖成功、来源/普通 image/错误文件/不可用/拒绝、响应与错误映射、无 metadata、无消息/房间副作用。
- [ ] 2.2 实现 `DELETE /v1/stickers/favorites/{file_id}`（用户 Bearer；活跃→墓碑+更高版本+`file.reference.released` Outbox+204；已取消/不存在幂等；不删文件/消息/其他用户；不调用 Files HTTP）。真实 HTTP/PG/Files 测试覆盖成功、幂等、并发冲突、旧版本/旧事件不复活、取消后新操作拒绝。
- [ ] 2.3 实现并验证收藏版本并发协议：并发 add/remove/re-add、目标态幂等与冲突返回、更高版本胜出、旧版本不覆盖、序列空号、同一 `file_id` 不重复；跨两次客户端请求/不同连接/真实网络和 Files 版本交互均覆盖。客户端收到 `sticker_favorite_version_conflict` 必须触发完整 `/sync`，不自动重试旧动作；接口响应/错误契约测试冻结。
- [ ] 2.4 实现收藏 Outbox：添加同事务 `file.reference.confirmed`、取消同事务 `file.reference.released`，`schema_version=2`、`aggregate_type='user'`、`aggregate_id=user_id`、`aggregate_version=favorite_version`、最小 payload（ref 身份/版本/file_ids），不含文件元数据/消息正文/URL/对象 key；验证 Outbox Worker 将两类事件发布到既有独立 Files stream（不发布 `events.collaboration.>`），Router/Realtime 不消费/不产生帧，Files 流缺失/错误配置 fail-closed。真实 PG/NATS/JetStream/Files consumer/Outbox Worker 的重复、乱序、失败、重放测试。
- [ ] 2.5 扩展 Collaboration 内部 `POST /internal/v1/file-references/verify` 支持 `ref_type='sticker_favorite'`（仅受信 Files caller、≤50、最小 active/current_version 响应，active 仅当活跃行且版本匹配）；与 Files worker 真实互调，覆盖 active/inactive/版本不匹配/无行/超时/不可用和批量边界。若 Files worker 尚未支持收藏 verify，按 0.3 任务补齐并由 owner 协调；不得跳过对账或伪造确认。
- [ ] 2.6 扩展 `sticker` 消息发送资格（`im-files` owner-only → owner 或当前活跃收藏）：事务外查活跃收藏选择 `use_basis='favorite'`/`owner`，预生成 message_id 并带 `ref_type=message`/`use='sticker'` reserve；本地事务按 D5 复验收藏并在失败时不写消息/序号/Outbox；不改消息 content/指纹/幂等/撤回/WS v3。真实 HTTP/WS/PG/Files 测试覆盖非 owner 收藏发送、owner 发送、无资格拒绝、取消与发送并发、同键重试、`image`/`file` owner-only 回归；Files `favorite` basis 未实现时按 0.3 阻塞，不以 owner 检查替代。
- [ ] 2.7 扩展 `POST /v1/file-grants`：支持 item context `{"kind":"sticker_favorite"}`，最多 50 项，只按当前用户活跃收藏签发 `purpose='sticker_favorite'` grant；活跃项与来源房间/消息/好友无关；非活跃/取消项省略，不调用 Files、不返回元数据/存在性；沿用 im-files 的 `grants` 响应、签名、TTL≤30s。真实多用户/多设备/取消/离开房间/来源撤回/群解散/重加/过期/TTL 窗口测试；grant 不进入 renderer/URL/日志。
- [ ] 2.8 完成收藏 API 的权限/隐私与最小响应测试：未认证/跨用户/伪造 user_id/服务 token/管理员旁路拒绝；来源不可见/文件不可用不泄露存在性；请求/响应/错误/日志无 token/grant/文件名/MIME/URL/对象 key；不生成消息/控制事件/WS 帧；不新增 HTTP GET 列表。更新受影响 HTTP 契约/fixture 并运行真实服务回归。

## 3. Files、Outbox Worker/Platform — 收藏接口与生命周期缺口

- [ ] 3.1 Files reserve 扩展：接受并验证 `sticker` 消息的 `use_basis='favorite'`（不要求 owner、信任受信 Collaboration，校验 ready/安全位图/版本）；接受 `sticker_favorite` 引用的 `use='favorite'` + `use_basis='owner'|'source_visible'`（owner 校验 owner/purpose='sticker'/安全位图；source_visible 校验文件自身 ready/安全位图并信任来源断言）；未知 basis/类型/非安全位图/非 ready/版本冲突/部分失败原子拒绝；不回调 Collaboration、不把引用表当授权。真实 Files/PG/HTTP/Identity 测试覆盖 owner/source_visible/favorite、合法/非法组合、并发版本、失败零部分预留；若 im-files 实现缺此行为，本任务补齐或按 lead 决定阻塞。
- [ ] 3.2 Files 引用事件消费：处理收藏 `file.reference.confirmed`/`released`（aggregate_type=user、sticker_favorite、scope_id=NULL），确认只更新匹配预留、释放只删除严格更高版本，重复/乱序/迟到安全；`file.scope.released` 只清理 message/room_avatar，必须保留 sticker_favorite；毒事件按 im-files DLQ/ACK 规则；不解析消息正文、不被 Router 消费。真实 NATS/JetStream/Files consumer/DB 测试，含版本竞争、旧释放不能删新版本、群解散保留收藏。
- [ ] 3.3 Files worker 收藏对账：对超过 horizon 的未确认 `sticker_favorite` 预留按 ≤50 批量调用 Collaboration verify；active 确认、明确 inactive 且未更高版本取代释放、失败/超时/不可用不释放不确认；与本地事务失败/确认事件丢失/服务重启互测。真实 Files worker/PG/NATS/Collaboration 测试；未实现该路径时按 0.3 阻塞。
- [ ] 3.4 Files grant 验证 `purpose='sticker_favorite'`：使用 Collaboration 真签发的 grant，验证签名/claims/当前 Identity 会话/文件 ready/未删除/安全位图/内容读取；错误用户/会话/文件/purpose/过期/撤销拒绝，不回调 Collaboration，不读 MinIO（拒绝路径），不返回其它用户 metadata/存在性。与 2.7 联动做真实 Files/Identity/Collaboration 集成；如 im-files 实现缺口，补齐或 blocked。
- [ ] 3.5 真实 Files/MinIO/引用/GC 验收：收藏预留/确认/释放、离开来源房间/来源撤回/群解散保留收藏、取消后 release、发送 sticker 的 message ref 与收藏 ref 独立、无引用超宽限后先对象后 DB 行清理；Files/MinIO/NATS/worker 故障/重启、对象缺失/不一致、GC 与 reserve/confirm/release 竞争、未确认预留对账。测试使用真实 MinIO 对象与真实 PostgreSQL，不用 mock/SQLite；证据包含引用行/对象/字节/版本与失败分母。
- [ ] 3.6 Outbox Worker/平台配置核对：沿用既有 `file.reference.confirmed`/`released` subject 映射与 Files stream/ACL；验证 Worker 接受 `aggregate_type='user'`、不把收藏事件投递到 `events.collaboration.>`/Router、不新增服务/端口/NATS 资源；缺失/错误 stream/ACL/配置启动/启用失败可见，不用降级改投其它流。记录 `im-files` 现有资源证据和本变更是否需要配置改动（如无则明确记为验证项）。

## 4. Realtime — `/sync` v4 透传与 WS v3 回归

- [ ] 4.1 验证 Realtime BFF 透传 `/v1/sync` v4 token/响应（含新 `sticker_favorites` 页段），不实现收藏业务规则；验证 v3/更早 sync 与 room token reset、客户端完整重建、2MiB 响应上限/超限显式失败、不截断/不推进错误游标；更新受影响 Realtime 测试/numeric/JSON 回归。
- [ ] 4.2 确认 WS protocol 保持 `im-files` 的 v3：无收藏 WS 帧、无收藏通知/事件消费、Router 不订阅 Files stream；真实 Gateway/Router、旧 v2 拒绝、v3 连接/消息/撤回/重连/租约/会话撤销回归通过。同步 v4 不要求 WS 升版，不得顺手新增协议版本/帧。

## 5. Web/Electron — sync、Main 文件边界与表情 UI

- [ ] 5.1 更新 Web 类型/校验器/Query：编译目标 sync token v4；严格校验 `sticker_favorites` 页段及 item `{file_id,saved_at}`，旧 v3 token/缺失页段必须失败/reset 而非当空；收藏集合只有一份权威 Query，完整轮次 `has_more=false` 后原子替换，失败/取消/非法页保留旧集合/进度；写成功后触发并等待新轮次，不用写响应当权威全集；不新增收藏 HTTP 列表/第二同步/第二实体 store/收藏 WS 逻辑。
- [ ] 5.2 扩展 Main/Preload Files 通道：`FileContext` 增加 `sticker_favorite`，支持收藏缩略图/元数据/预览与 `purpose='sticker'` 上传交接；客户端不接触 token/grant/endpoint/对象位置/路径，Main 每次具体操作获取 grant、验证可信 frame/参数/当前账号/句柄并映射稳定 FileError；`/v1/file-grants`、Files API/MinIO 不加入 renderer 白名单；auth/sessionEpoch 与任务取消/清理、token refresh 不取消同账号任务。真实 Node/Main 边界、失败/伪造参数/账号切换测试；CSP 只使用 im-files 已批准 `blob:` 图片预览。
- [ ] 5.3 实现 composer 表情入口和内置 Unicode emoji 本地数据（分类/中文搜索、无运行时远端请求/后端；无 pack/shortcode/商店/iframe/GIF 搜索/reaction 入口）；按 UI 合同登记所需 shadcn 组件/无障碍名称，不引入新 UI/缓存/网络框架；支持键盘/IME/焦点/reduced-motion/390px。数据来源/许可/静态构建方式记录，若需新依赖先更新合同并取得授权。
- [ ] 5.4 实现“我的表情”：只读 v4 完整集合；Files 缩略图/元数据经 Main，覆盖加载/空/错误/权限/文件不可用；添加/移除（移除 Dialog 确认）/从收藏发送；写后等待完整 sync 确认，不假收藏/假缩略图；409 触发同步刷新，不自动重试；无第二列表缓存。与消息的 sticker 发送流程、既有 pending/幂等/错误状态对接。
- [ ] 5.5 实现来源 sticker 消息菜单“添加到我的表情”（仅 sticker，不包含普通 image/file/text；携带 `source_message_id`+`file_id`，进行中/待同步状态）与自己的图片上传成为收藏（Main 选文件→Files purpose=sticker ready→收藏 API；不自动发消息；上传/收藏/同步状态分离；失败/取消不假 ready/假收藏，显式重试得到新文件；离线上传失败真实展示）。
- [ ] 5.6 实现最近使用 IndexedDB：按账号键、不同步/无服务端接口、约 27 条去重/最新在前、不存文件元数据/字节/路径；记录 Unicode 插入值与图片 file_id；账号退出/切换清内存/取消任务/不跨账号显示；失效文件/取消收藏后发送按服务端真实错误显示，可显式移除失效最近项、不回退为 image/file。
- [ ] 5.7 扩展 Main renderer 用户会话 JSON 路由/参数白名单：只新增固定 `POST /v1/stickers/favorites` 与 `DELETE /v1/stickers/favorites/{file_id}`，严格校验 method/path/body/query/长度并由 Main 持 Bearer 调用；不新增 GET 收藏列表，不把 `/v1/file-grants`、`/v1/files*`、`/internal/*`、MinIO/任意 URL/任意本地路径加入 renderer 白名单；真实 Main 正负向、账号会话、错误/响应边界与无令牌泄漏测试。该任务与其他 Main/文件改动协调，不覆盖其它 owner。
- [ ] 5.8 真实打包 Electron E2E：从最终 revision 构建、复制到普通 ACL 临时路径并保持 sandbox（禁止 `--no-sandbox`/开发模式替代），使用真实 Identity/Collaboration/Realtime/Files/MinIO/PG/Redis/NATS；覆盖表情入口、Unicode 本地、添加/移除、来源 sticker 保存、自上传成为表情、收藏发送、取消后拒绝、离开房间仍可读、跨设备 sync v4、加载/空/错误/权限/文件不可用/离线上传失败、CSP/Main IPC/账号切换、无障碍/对比度/键盘/焦点/390px/reduced-motion 与既有聊天回归；不显示假数据。

## 6. 测试、契约、性能、故障与证据

- [ ] 6.1 建立并运行真实依赖测试矩阵（PostgreSQL、Redis、NATS/JetStream、MinIO、Identity、Collaboration、Realtime、Files、真实打包 Electron）：迁移/权限/no FK/no UUID、收藏 API 与来源、版本并发、发送资格、Outbox/事件/verify、读 grant、sync v4、Files 生命周期/GC、UI/E2E 与既有 P1/G2/pin/im-files 回归；每项记录真实调用、失败分母、命令/退出码/日志，不用 mock/固定成功。
- [ ] 6.2 专项并发/竞态：同用户同/不同文件并发 add/remove/re-add、同键重试、跨连接/设备版本冲突、发送与取消并发、Files reserve/confirm/release/verify 乱序重复、worker/Outbox 重启与延迟事件、GC 与 reference 竞争；断言最高版本状态、无重复/半行、无越权读取、无未确认永久泄漏。
- [ ] 6.3 专项生命周期：离开来源房间/被移出/退群/群解散/来源撤回不删除收藏；取消后新 grant/发送/verify 拒绝且旧 grant ≤30s；file 仍被 message 引用时不删；取消后无引用按 Files 宽限/先对象后 DB 行 GC；未确认预留对账/失败不释放；真实 MinIO 对象与 Files 引用/GC 证据。
- [ ] 6.4 专项同步/协议：v4 完整枚举多页/空/非法页、失败保留旧集合、tombstone 不出现、跨设备/重连/reset、房间 after_change v4 reset、旧 v3 token reset、BFF 2MiB 上限；WS 仍 v3、无收藏帧/Router 文件事件消费者；不存在收藏 HTTP 列表/第二同步。
- [ ] 6.5 性能/EXPLAIN：对所有受影响运行时 SQL（D9 清单）在真实代表性种子上执行 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` 与延迟/锁/连接测量；至少 5 万用户、2 万房间、100 万消息、10 万 Files、5 万收藏/大量墓碑/冷热用户、500 成员群；公开接口 ≥20、核心 1/5/10 并发各 ≥100、JSON 性能 1/5/10 各 ≥1000 有效样本；点查/索引范围 P99≤5ms、列表/同步页≤10ms、JSON API P99<100ms/核心≤50ms 或沿用已冻结门槛；文件字节与 JSON 分开测量；无未批准 Seq Scan/无界排序/OFFSET；不达标记录 failed 并修复复验。
- [ ] 6.6 故障/恢复：至少两轮真实停止/恢复 Files、MinIO、PostgreSQL、Redis、NATS、Identity、Realtime、Collaboration、Outbox Worker/Files worker，注入 Files reserve/verify 超时、Outbox/事件丢失/重复/乱序、sync 中断/reset、会话撤销、上传离线/断连；验证不假成功、不丢已提交收藏、不误删引用/对象、授权立即拒绝/旧 grant≤30s、恢复后补偿/对账、错误码和日志稳定。
- [ ] 6.7 安全/隐私/范围回归：请求/响应/日志/grant/Outbox/同步/消息/renderer 不泄露 token/grant/Authorization/文件字节/文件名/MIME/对象 key/URL/路径；来源不可见/其它用户文件不泄露存在性；账号隔离/会话撤销/内部 API 权限；无新服务/端口/NATS 资源/数据库表/文件元数据副本；无 pack/shortcode/商店/iframe/GIF 搜索/reaction/普通 image 收藏/服务端最近/收藏通知/收藏 WS 帧；既有 P1、G2、pin、im-files、S1–S7 验证范围内回归通过。
- [ ] 6.8 形成脱敏证据报告：证据目录 `docs/engineering/evidence/wechat-im-parity/im-stickers/<attempt>/`，绑定 revision/工作区指纹/环境/迁移版本/种子/命令/退出码/原始日志/截图/独立 DB 与 Files/MinIO 核对/失败分母/限制；独立验收由未参与实现的新 Agent 在最终 revision 上复核，结论只能 `passed`/`failed`/`blocked`，失败/阻塞不被其它通过项抵消；实现者自测/规划不作为最终结论。未获授权不提交、推送、归档或修改验收结论。

## 7. 退出条件

- [ ] 7.1 所有必需规格场景/任务/验收矩阵有真实证据；任何未测/失败/依赖缺口均为 `blocked`/`failed` 并明示，不以其它通过项抵消；仅由独立 Agent 签署最终结论。
- [ ] 7.2 本变更只交付已冻结 M1；不将 G2/pin/im-files 未完成内容、Files 缺口、sync v4 未部署状态或本变更规划当作已实现/已通过；未获 lead 授权不开始实现、不提交/推送/归档。
