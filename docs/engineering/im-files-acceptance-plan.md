# im-files 文件、图片/表情消息与群头像验收计划

日期：2026-12-16；适用变更：[im-files](../../openspec/changes/im-files/proposal.md)；状态：Apply 前冻结草案，执行结果与证据在实现及独立验收后填写；本文件当前没有实现/测试通过结论。

依据：[开发规范](development-standards.md)、[验收标准](acceptance-standard.md)、[P1 核心验收计划](p1-core-acceptance-plan.md)、[im-files design](../../openspec/changes/im-files/design.md)、[im-files specs](../../openspec/changes/im-files/specs/)、[Lead 裁决](../refactor/wechat-im-parity/phase-1-decisions.md)、[Files 设计草案](../refactor/wechat-im-parity/design-drafts/files-design.md)、[Realtime 设计草案](../refactor/wechat-im-parity/design-drafts/realtime-design.md)、[Web 设计草案](../refactor/wechat-im-parity/design-drafts/web-design.md)、[Collaboration 设计草案](../refactor/wechat-im-parity/design-drafts/collaboration-design.md)、[G2 design](../../openspec/changes/g2-contacts-groups/design.md)、[置顶 design](../../openspec/changes/im-conversation-pin/design.md)、[环境注记](../refactor/wechat-im-parity/research/08-environment-notes.md) 与 [Files 调研](../refactor/wechat-im-parity/research/04-files-media.md)。

## 1. 范围与结论

本计划验证“真实 Files 服务与受控文件读取 + 文件/图片/表情消息与 WS v3 + 群头像 + Electron 真实界面”的完整切片。**本变更只在 G2 联系人/群（含 sync v3、rooms/成员/角色/`profile_version`）和置顶 `0005` 已实现/应用并记录前置后进入 Apply/验收；G2/pin 的内容不在此重做验收，仅检查依赖和本变更引入后的回归。**

**不验证/非目标**：收藏关系 `user_sticker_favorites`、收藏 API/“我的表情”/保存收到的表情/“最近使用”、收藏同步 v4、命名 custom emoji、sticker pack/商店；把 Files 草案中的收藏接口当作已交付用户功能；通知/DND/搜索/消息编辑/转发/@/语音视频/RTC/Social/公开群/审批入群；G2/置顶自身功能；生产部署、签名发布、备份/回滚演练、提交/推送/归档。Files 的 `sticker_favorite` 引用类型、favorite reserve/confirm/release 接口与 grant purpose 可在本变更做 Files 合同级验证，但完整收藏用户链路归后续 `im-stickers`，本报告不得将其记为 E2E passed。旧 HTTP 客户端没有新增版本 gate，其残余风险必须如实记录，不能用 WS v2 拒绝冒充全部旧客户端均已拒绝。

最终结论只能是 `passed`、`failed` 或 `blocked`。任一必需场景失败/阻塞不能被其它通过项抵消；实现者自测不是最终结论，必须由未参与实现的新独立 Agent 在集成后的真实 revision 上复验。当前状态是执行前草案。

## 2. 前置条件与门禁

1. **基线与前置变更**：`bigint-snowflake-ids`、`im-no-foreign-keys`、`im-files` 前置的 G2 `0003`/`0004` 与置顶 `0005` 已实现、应用并保存其自身验证记录；入口迁移版本记录（Collaboration 在 pin 后为 5，本变更后为 6；Files 新库从 0 到 1）；两库+Files 新库 FK=0。G2 目前仍进行中，前置未满足时 Enter/Apply 与验收为 `blocked`，不得跳过、复制 G2/pin 或把其未完成内容当成本变更完成。
2. **设计与迁移冻结**：OpenSpec change 校验通过，迁移 `0006_room_avatar.sql`（Collaboration）与 Files `0001_init_files.sql` 冻结；所有新表/字段无 FK、无 UUID、BIGINT 雪花 ID、最小复用；runtime 与 migrator 分离；runtime 不自动迁移、不删卷。群头像 `rooms.avatar_file_id` 无元数据/URL，direct 为空；群解散按 room scope 释放 message+room_avatar，不释放收藏。
3. **真实依赖**：真实 PostgreSQL（本机/项目数据库）、真实 Identity、Collaboration、Realtime Gateway/Router、Files server/worker、NATS/JetStream（含 Files stream/consumer/DLQ）、真实 MinIO、真实 Electron。Files HTTP 本地 endpoint `127.0.0.1:17005`；MinIO API/console 为 `127.0.0.1:29000`/`127.0.0.1:29001`，镜像固定 `minio/minio:RELEASE.2025-07-23T15-54-02Z@sha256:d249d1fb6966de4d8ad26c04754b545205ff15a62e4fd19ebd0f26fa5baacbc0`。不得使用/触碰其它项目的 19000/19001 端口、容器、卷或数据；不得用 mock/SQLite/内存对象存储/伪 Router/固定成功响应替代，Git/环境故障如实记录。
4. **权限与配置**：Files DB `syncwave_files` 的 runtime/migrator 角色、MinIO bucket/服务用户、NATS stream/consumer/DLQ/ACL、Identity Files caller、Files/Collaboration 服务 token、`SYNCWAVE_FILES_READ_GRANT_SECRET`、`SYNCWAVE_FILES_ENDPOINT`（仅 Main）、Object storage bucket 私有都已 provisioning；秘密不落证据；Files `/health/ready` 真实包含 `postgres`+`object_storage`。
5. **冻结契约**：消息 `text/plain|image|file|sticker`、每文件消息恰一 file_id、规范 JSON；file grant TTL 30s、response `grants`、purpose claims/文件级上下文、无 Collaboration 回调、无上传者永久豁免；WS `Sec-WebSocket-Protocol: syncwave.ws.v3` 在 ticket/租约前 gate，帧 version=3，Router 不订阅 Files 流；群头像迁移/API/`profile_version`/授权/释放与 room scope event；具体帧/错误码/资源名/大小限制按冻结设计。未冻结或变更设计须先更新 spec/design/tasks/本计划，不得放宽断言。
6. **界面合同**：Web owner 已增补桌面 UI 合同与 G2 群资料 UI 合同的文件/群头像 Surface、CSP `blob:` 审核、Main/IPC/错误/状态；G2 草案“群头像后置/无字段”的旧说法不能作为最终合同；不得用未来收藏 UI/假数据填界面。真实打包 Electron 按环境注记复制到普通 ACL 临时路径并保留 Chromium sandbox，禁止 `--no-sandbox` 或关闭安全选项。
7. **无高风险未决冲突**：G2/pin 本波次的同步/权限语义、Files `sticker_favorite` 接口只预留不交付、`0006_room_avatar` 与未来收藏迁移 0007 的编号、room scope release、缩略图/限额默认、旧 HTTP 客户端风险均已记录并有 owner；实现/环境变化使旧证据失效时必须重跑。

## 3. 证据与预算

### 3.1 证据格式

每个场景/attempt 至少保留（不含真实密码、token、票据、grant、生产数据）：

```text
scenario/attempt/owner/independent_reviewer:
revision: 可追踪版本 + 工作区指纹 + 冻结设计/变更版本
environment: OS、工具链、依赖版本、真实服务拓扑、Files/Realtime/MinIO 端口、NATS/DB 版本、配置指纹
fixture: 种子、账号/设备/群/文件数、真实 MinIO 对象、初始化/清理、故障注入方式（真实停止/重启/丢包）
commands/exits: 工作目录、完整命令、退出码、关键 stdout/stderr/原始日志
assertions: 期望/实际、独立 DB 连接查询的权威行/数量/副作用、MinIO 对象头/字节 SHA、Identity/NATS/Redis 观察
window: 起止时间、超时/取消/恢复窗口、未完成状态
budgets: 每接口尝试数、成功率分母、并发档、样本分位/吞吐/资源、SQL/锁/连接
conclusion: passed | failed | blocked，证据路径、限制、失效/重跑条件
```

候选证据目录：`docs/engineering/evidence/wechat-im-parity/im-files/<attempt>/`；最终以实际目录/revision 绑定为准。命令失败先调查并保留，不静默忽略；环境变化/实现修改导致失效的证据必须重跑；秘密扫描覆盖所有证据文件。

### 3.2 最低预算

- **每个新公开业务接口**至少 20 次正式真实调用，覆盖正常、输入拒绝、Identity/权限、重复/冲突、404/撤销、依赖失败；20 次不是覆盖替代（至少含 Files 上传/元数据/content/thumbnail、Collaboration `/v1/file-grants`、文件消息发送/撤回、群头像 PATCH、WS v3 握手/协议拒绝）。
- **核心功能场景**（上传、文件/图片/表情消息发送与读取、授权/撤销、引用确认/释放/对账/GC、群头像设置/替换/清空、WS v3 gate）按 1/5/10 个持续工作者/等价安全机制各至少 100 次真实功能复验；纯读/协议握手不适用并发项的需说明理由，但不得省掉安全/重复/竞态场景。
- **核心 JSON 性能采样**：Files 元数据/授权验证、`POST /v1/file-grants` 签发的文件/头像项、文件类消息发送/撤回、群头像资料路径等核心 JSON 接口按 1/5/10 各至少 1000 个有效样本，报告全部尝试/失败分母、P50/P95/P99、吞吐、错误/超时、CPU/内存、SQL 次数/锁/连接、压力后回落；不能以字节传输时长充当元数据 P99。
- **字节传输独立预算**：上传/下载按 1KiB/1MiB/10MiB 等尺寸与 1/5/10 并发记录有效成功/失败、首字节、总时长、吞吐、取消/断连、范围/416、大小边界（25MiB 通用上限、5MiB sticker/avatar 上限）与对象字节 SHA 核对；各尺寸/并发档至少 100 个有效样本（25MiB 边界单独按 20+ 样本和行为拒绝测试，记录分母），与元数据 P99 分开报告。不得用 JSON 成功样本替代真实字节。
- **SQL/性能门槛**：所有新增/受影响运行时 DML 及 worker/GC/对账查询在代表性数据与真实参数下保存 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；点查/唯一键/索引范围 P99≤5ms、多表列表/同步页≤10ms，JSON 硬门槛 P99<100ms、核心接口目标≤50ms；无未批准大表 Seq Scan、无界排序/OFFSET；报告实际索引/锁/连接/GC 批量。影响清单至少覆盖 design D11 的 Files 全部查询、Collaboration 发送预检查/消息/撤回/Outbox/群头像/grant/verify 查询与 RoomSummary/RoomDetail/`/v1/sync` 字段读取、Identity 现有 session verify；Realtime 无新 SQL 也要记录回归。
- **真实故障/时间**：涉及 MinIO、NATS/Outbox、PG、Files server/worker/consumer、Collaboration、Realtime、Identity 的故障/恢复至少两轮真实停机/重启或服务中断恢复；保留观察窗口，不使用假时钟/缩短 TTL 替代真实依赖恢复（验收专用的可配置宽限/超时需记录配置）。GC/对账使用真实宽限或明确测试配置，证据写实际值。
- **真实种子**：至少 100k Files 及真实 MinIO 对象；G2/置顶代表性用户/房间/成员/消息/群规模（至少 G2 计划要求的 5 万用户、2 万房间、100 万消息、30 万成员等可用规模），覆盖空/满页、索引边界、热点群、撤回/解散分布；不允许小数据估算。

## 4. 核心验收矩阵

### 4.1 前置、迁移、平台与资源

| 场景 | 期望与证据 |
| --- | --- |
| G2/pin 前置门禁 | 在最终 revision 核对 G2 `0003`/`0004`、sync v3、`profile_version`/角色/成员语义与 pin `0005` 真实应用/验证记录；缺失时本变更 `blocked`，不跳过/复制 G2/pin |
| Files DB 迁移 | 真实 PG 空库从 0→1、迁移前已有数据升级、重复 migrator 幂等、约束负向；`files`/`file_references` 无 FK/UUID；`file_references` 复合主键/版本/scope 规则（message+room_avatar 有 scope，sticker_favorite 无 scope）；indexes/GRANT 快照；runtime 仅 DML、migrator 仅显式迁移 |
| 群头像迁移 | G2 `0004`/pin `0005` 后应用 `0006_room_avatar.sql`；只加 nullable `avatar_file_id`/positive/direct CHECK，无 FK/新表/索引/元数据；旧群 NULL、direct 恒 NULL；重新执行/失败 preflight 不产生部分状态；FK/UUID 计数仍 0；不修改 `0001`–`0005` |
| 真实资源 provisioning | 独立 SQL DB/角色、真实 MinIO bucket（默认 `syncwave-files` 或记录的实际名，测试桶独立、服务用户非 root、非匿名）、Files 17005、MinIO `29000`/`29001`、固定镜像 digest；记录 source/revision/配置；未触碰其它项目 19000/19001/容器/卷/data；旧卷不删除 |
| 平台服务与健康 | `Service::Files` 默认 17005/无 Redis-NATS 依赖；`Config` 校验/显式 migrator；`/health/ready` 真实包含 `postgres`+`object_storage`；MinIO 故障 503、恢复 200；bucket 缺失启动失败；现有 service 健康/指标回归；Files 服务不启动时自动建库/迁移/建桶 |
| NATS/Outbox provisioning | Files stream/consumer/DLQ、outbox publish ACL、Files 用户最小权限、setup 创建；现有 collaboration/realtime 事件流不混入文件事件；记录账户 `max_file_store`、新增流容量/保留与实际使用，测量不挤占既有流 |
| 雪莲花 ID/最小字段 | Files ID 由 Files namespace/实例生成（测试为测试 namespace），无随机/UUID/复用；`file_references` 无独立行 ID；无多余元数据/URL/对象 key 字段；真实 DB 断言 |

### 4.2 Files 上传、存储与安全质量

| 场景 | 期望与证据 |
| --- | --- |
| 合法上传 | 已认证用户分别以 message/sticker/room_avatar purpose 上传真实字节；Files 认证在 body 前；Content-Length 必需；服务端流式 staging→校验→final→ready；只有 ready 提交后 `201`；响应 FileView 字段精确（id/name/content_type/size/width/height/has_thumbnail），无 URL/owner/purpose/key；独立 MinIO 对象和 DB 行一致 |
| 内容类型与安全位图 | 客户端 MIME/扩展名不决定类型；PNG/JPEG/GIF/WebP 完整解码；SVG/HTML/XHTML/XML/JS/CSS 拒绝；损坏/截断/伪装图、超像素/帧/累计像素、空文件、超大小均拒绝；`image`/`sticker`/`room_avatar` 只用安全位图，message content_type 不是安全依据；安全图片缩略图成功（PNG、≤320、剥离元数据），有界缩略图失败如实 `has_thumbnail=false` 而不假报/不破坏原图 |
| 上传边界与失败 | 缺 Content-Length 411、超限 413、非法 purpose/文件名 400、错误图像稳定错误；头部声明与实际读取计数不一致即中止；取消/断连/超时、MinIO/DB 失败后无 ready、无可见对象泄露；重试产生新文件 ID；不自动重放已发字节；上传路由不受 64KiB JSON 限制但受限 purpose 上限流式计数 |
| 读取与 headers | GET 单文件/批量元数据/content/thumbnail 行为；owner 未绑定可预览、绑定后 owner 与非 owner 均需 grant；批量≤50/只返回允许 ready、拒绝项省略；Range/206/304/416、强 ETag、`nosniff`/沙箱 CSP/`no-referrer`/`private no-store`；安全位图 inline，其它 attachment；无 MinIO 重定向；对象 key/bucket/endpoint 不进入响应/错误/日志；通用文件不被自动当图片 |
| 对象/DB 一致与清理 | GC/worker 停止重启、MinIO 删除失败/对象缺失/ready 缺对象、异常上传行等真实故障不伪造字节；清理先对象后 DB、失败可重试；不删仍被引用/有效预留文件；扫描仅限本 bucket/DB，不删未知对象；无用户/管理员硬删 API |
| 取消/账号/权限边界 | 真实取消/断连、重复 upload ID、长文件背压/超时、账号切换/会话撤销使任务失效；Files 拒绝任意 owner 绕过、上传者绑定后无 grant 读取；真实对象字节 SHA 与缩略图像素验证 |

### 4.3 授权、撤销与不做回调

| 场景 | 期望与证据 |
| --- | --- |
| 签发当前事实 | `POST /v1/file-grants` 在真实 Identity 用户会话下对 message/room_avatar context 逐项校验；只返回允许项的 `grants`（file_id/grant/expires_at）；实际用户/会话/文件/purpose 绑定，TTL≤30s；拒绝项省略且不返回存在性/元数据；超过 50/非法 body 拒绝；消息可见性/active 成员/join_seq/撤回/解散/旧头像/当前头像等负向全覆盖 |
| 无回调与 Files 本地验证 | 停止 Collaboration 后，在已签发且未过期 grant 的 TTL 内 Files 仍可读取（证明本地验证/无每次读回调）；过期后失败；Files 不读 Collaboration DB；不存在 callback authorize 路径；新 grant 在撤回/移除/解散/旧头像后立即拒绝；旧 grant 最多 30s；已开始字节流在该窗口内不承诺中断；owner 绑定后无永久豁免 |
| 撤销/会话/重放 | Identity 真实 session 撤销、用户登出/账号切换后 Files 401/不可读；篡改 grant/错 aud/错用户/错会话/错文件/错 purpose 被拒且不读 MinIO；过期 401 `file_grant_expired`（单文件；批量项省略）；grant 不出现在 URL/query/DOM/renderer/日志；Files 每次请求验证 Identity；Files 不缓存长期授权 |
| 恢复与错误 | Identity 故障/不可用返回 503 不伪装成功；MinIO 故障内容读返回依赖失败不被授权绕过；ACL/无权与不存在统一 `file_not_found`；Files 对 Files grant 的签发依赖/轮换无假成功；错误响应不含内部细节；读请求不因文件 ID 可猜而放行 |
| 权限拒绝矩阵 | 非成员/被移除/退出/重入旧 seq、撤回消息、解散群、旧头像/清空头像、非 active direct 违规成员等均拒绝；解除好友不撤销既有 active direct 历史文件读取；Files 引用表不替代授权；上传 owner、群 owner/admin 均无免授权读取 |

### 4.4 文件消息、幂等、撤回与生命周期

| 场景 | 期望与证据 |
| --- | --- |
| 四类内容 | `text/plain` 行为不变；image/file/sticker content 严格为单键规范紧凑 JSON 单 file_id；无元数据/URL/base64；8192 字节上限；未知类型 400 `invalid_content_type`、畸形/多键/多文件/超长 400 `invalid_content`；请求指纹保持；消息/历史/last_message/sync/WS 只含 file_id/content；无新消息文件列/表 |
| 发送前预留与事务 | 新键文件消息先预生成 message_id、事务外 Files reserve；本地事务锁房间/复验/写消息/序号/room_events/`message.created`+`file.reference.confirmed`，零外部调用；之后提交，读不等待 Files confirm；Files 不可用/非 owner/非安全位图/失败时无消息/无 room_seq/无 Outbox；同时确认旧 ACK 完全跳过 Files |
| 幂等/并发 | 同键同内容/同指纹重试返回原 ACK（即使文件失效/撤回/解散），同键不同 content 409 `message_conflict`；并发同键最多一条消息/序号/确认；同键竞争/事务失败预留由 Files 对账释放；不新建文件 ID 绕过消息幂等；真实 PG/WS 入口一致 |
| 资格与收藏边界 | image/file/sticker 必须上传 owner（本变更无活跃收藏事实，非 owner sticker 拒绝）；Files 校验 ready/purpose/owner/安全位图，不信任客户端；本变更不创建收藏表/UI/sync v4/aggregate_type user；Files 收藏接口合同测试存在但不作为用户 E2E 通过依据；真实消息发送/读取路径没有收藏假入口 |
| 撤回/引用释放 | 发送者撤回文件消息清空 content、保留 content_type、version+1，同事务写 `message.updated`+`file.reference.released`；Files 按版本释放 message 引用、确认/释放事件的重复/乱序安全；新 grant 拒绝；已收藏逻辑不在本变更；撤回不改请求指纹/发送资格历史 |
| 成员/好友/解散/重入 | 退出/移除不释放引用但新 grant 拒绝；解除好友/拉黑不撤销既有 active direct 历史读取；群解散同事务/Outbox 写 room scope release，Files 批量释放 message+room_avatar（不释放 sticker_favorite），不逐消息；被移除后重入旧 seq 无 grant；旧 ACK/回放安全；真实 G2 成员/解散路径回归 |
| 事件隔离 | schema_version 2；三个 event type 的 subject 只发独立 Files stream、绝不发 `events.collaboration.>`；Router 仍只消费既有四类事件，不产生文件事件帧/不解析正文/不订阅 Files stream；Outbox Worker 映射未知失败；Files stream 缺失时启动/启用失败可见，不降级冒充 |
| 撤回/消息/群资料兼容 | `GET messages`/history/after_change/`/sync`/`last_message` 对四种类型行为一致；撤回不再发送文件；客户端先判撤回；即时 WS 不新增文件引用帧；组/同步不暴露文件元数据；旧 v2 sync token 按 G2 规则 reset，文件变更不升 v4、不新增同步页段 |

### 4.5 WS protocol v3 与 Realtime/同步边界

| 场景 | 期望与证据 |
| --- | --- |
| 子协议 gate | 真实 Gateway 原始 WebSocket 握手提供 `Sec-WebSocket-Protocol: syncwave.ws.v3` 成功 101 并回显；缺失、v2、错误/非法协议头在升级前 HTTP 400 `unsupported_protocol`；观察 ticket 未消费、Redis 未写租约、Identity/消息路径未调用；同一 ticket 随后合法升级可用（一次性语义不破坏）；精确 header 检查 |
| 帧与连接 | 101 后 `connection.ready.version=3`，所有收/发帧 version=3；version 2/错误版本/未知帧按既有 1008 关闭，不静默处理；无新业务帧类型；Gateway 不解析文件 content；重复证书/租约/会话撤销/重连语义回归 |
| 客户端兼容 | 新客户端/Main 提供子协议并核对 101 子协议 + ready v3 + 帧 v3；缺/错时进入终止协议错误不循环重连；旧 v2 客户端升级前 400 明确拒绝，不能出现 connected but silently dropped；真实 Electron/Main 验收；旧 HTTP 客户端风险如实记录 |
| 版本协调 | Gateway/Router 协议常量/发布同版本；混合版本节点投递 fail-closed、无 v3→v2 包装、无假成功、低基数日志/指标；真实混合版本注入 |
| Router/同步隔离 | Router 不订阅 Files stream、不解析文件 content/file_id、不发文件字节/元数据/新帧；`/v1/sync` BFF v3 透传、2MiB 上限、既有 reset/错误语义；无 v4 页段；新消息类型/文件字段仅按既有 MessageView/房间头像加性字段收敛；Files 事件不进 WS；既有 S4/S5/S6 协议/同步回归按 v3 更新 |

### 4.6 引用事件、NATS 消费者、对账与 GC

| 场景 | 期望与证据 |
| --- | --- |
| Outbox/事件消费 | 文件消息事务与 `file.reference.confirmed` 同提交；撤回/头像/解散生成相应 release/scope；schema v2；实际 NATS subject 仅为 `events.files.file_reference.*`；Files consumer durable 显式 ACK/ack_wait/最大投递按冻结配置；ACK 只在 DB 提交后；Outbox Worker 发布权限与 Files 流启动检查；不建 Inbox |
| 失败/重复/乱序/毒消息 | 重复确认/释放幂等；旧版本/迟到 release 不复活/不删新引用；未知/畸形/不支持事件持久进 DLQ 后才 ACK，DLQ 失败不 ACK；真实 NATS/PG/Files worker 重启、Outbox 重放、NATS 中断/恢复至少两轮；无消息正文/元数据进入事件或 DLQ |
| 引用保护/对账 | reserve 在业务事务提交前保护对象；本地失败/并发同键未确认预留由 Collaboration verify 对账 active→确认/inactive→释放；verify 失败/超时不释放/不删对象；真实 Files worker/Identity/NATS 依赖；确认事件丢失可恢复；`sticker_favorite` 仅在 Files 合同级验证，verify/收藏 E2E 归 im-stickers |
| 群解散 scope 释放 | 真实 G2 owner 解散 + Files 消费：批量释放该房间 message+room_avatar 引用，不逐消息、不释放收藏/其它房间；成员退出/移除/好友删除不释放；重新入群旧引用/旧消息不可读；scope 释放失败/重复/延迟安全；新 grant 立即拒绝；不新增 room 事件/消息修改 |
| GC/对象/竞态 | 引用存在时永不删；无引用超宽限才进入 deleting；对象成功后删行，MinIO 删除失败/重启重试；staging/未绑定/失败上传/孤儿对象清理；GC 与 reserve/confirm 竞争不误删；ready 缺对象只能告警/失败，不伪造；真实 MinIO 故障/恢复、worker 重启、批量锁/连接；默认宽限/测试配置在证据中明示 |
| 流/ACL 隔离 | 真实负向测试：Realtime 用户不能消费/订阅 Files stream；Files 用户不能读 collaboration stream；outbox 只能发布获准前缀；setup/文件 stream/consumer/DLQ 与 platform 配置一致；Router 无文件事件消费者或 ACL；文件事件不会 poison Router；未 provisioning 失败不会静默降级 |

### 4.7 群头像

| 场景 | 期望与证据 |
| --- | --- |
| 迁移与权限 | 真实应用 0006 后 owner/admin 可设置/替换/清空，member/非成员/direct/disbanded 被拒且无副作用；普通成员 UI 不提供编辑、伪造请求服务端也拒；无全局管理员绕过；无消息/room_event/WS/系统消息/序号变更；direct 恒 NULL |
| Files 预留/确认/释放 | 新头像须操作者自己上传、purpose=room_avatar、ready 安全位图；事务外 Files reserve，事务内复验/锁/版本；同一事务写新文件 confirmed、旧文件 released（aggregate=room）；版本冲突/角色变化/Files 失败不改变原头像；清空不需新文件、写 release 且 Files 不可用时本地清空/排队释放可行但不伪造成功；未确认预留由对账处理 |
| 版本/no-op/并发 | `profile_version` 在真实资料变化时递增一次，全 no-op 不递增/不发事件/不调 Files；并发 name/announcement/avatar 用同 expected 版本最多一个成功，其余 `profile_version_conflict` 不回退/覆盖；RoomDetail 响应/摘要一致；不推进消息序号/已读/`last_activity_at` |
| 读授权/撤销 | 当前 active 成员、active 群、当前 avatar_file_id 才签 room_avatar grant；被移除/退出/解散/旧头像/无头像/直接房间的新请求立即拒绝；旧 grant 最多 30s；开始字节流不撤回；上传 owner 绑定后无 grant 不可读；无公开 URL/Mediatype 元数据；Files 不回调 |
| 同步/资料/UI | RoomSummary/RoomDetail/`/sync` 返回 avatar_file_id + profile_version，无文件名/MIME/大小/缩略图/URL；另一设备 sync/详情/重进群收敛，旧版本迟到覆盖被拒；无新 WS 帧；真实 Electron 群列表/顶部/群信息显示真实头像、owner/admin 上传/替换/清空、版本冲突刷新、无权限/无头像/失败占位、键盘/焦点/对比度/390px/reduced motion；群头像 UI 合同已增补 |
| 生命周期 | 替换/清空释放旧引用，无引用宽限后 GC，仍被其它房间/引用使用的对象不删；解散 room scope 释放头像+消息，收藏引用不释放；成员移除不释放引用；新 grant 拒绝；Files 真实 storage/对象一致性；不新增收藏/同步 v4 |
| 依赖/回归 | G2 群角色/资料/成员 API/同步/UI 回归通过；pin `0005` 及 preferences 不因 0006 回归；迁移版本=6、无 FK；G2 UI 合同最终结论不再说群头像后置/无字段；前置未完成则群头像验收 `blocked` |

### 4.8 平台、Identity、NATS 与服务凭据隔离

| 场景 | 期望与证据 |
| --- | --- |
| Identity caller | Files server 使用 Files caller 调用真实 Identity session verify；Files caller 只能访问允许接口；用户/服务 token 不能混用；错误/撤销/超时稳定；Identity 认证/多设备/ws-ticket 既有回归通过，未给 Files 越权 |
| Files 服务凭据/角色 | Collaboration reserve 服务 token、Files→Collaboration verify caller token、Files server→Identity token 互相独立/常量时间/配置校验；内部 API 不接受用户 token/伪造 actor；Files runtime DB 角色不能连其它库/DDL，migrator 仅显式；Files server 不需要 Redis/NATS；worker 凭据最小 |
| Files/MinIO 健康与故障 | Files ready 真实 `postgres`+`object_storage`，MinIO 停止→503/恢复→200，bucket 不存在启动失败，不自动建桶；MinIO 服务用户非 root/无匿名；Files 不是 mock；Files 不可用时文本消息继续、文件消息/读真实失败，不假成功；NATS stream/consumer/DLQ/ACL 与 outbox 映射真实测试；不触碰其它项目资源 |
| 错配/日志/隐私 | 空/错配置、重复 token、无 bucket、Identity/Collab 不可用、缺 Files stream 启动失败或明确门控；不静默降级；日志/错误不含 token/grant/Authorization/SQL/DB URL/MinIO 凭据/对象 key/本机路径；真实秘密扫描 |
| 部署/迁移平台 | Files crate/workspace/platform Service/健康扩展/DB/Migrate/NATS 新配置在同一窗口就绪；不修改/破坏其它服务；G2/pin/现有平台回归；旧数据不删除；容器/卷/端口归属与固定镜像 digest 有证据 |

### 4.9 Web/Electron 界面、IPC 与安全

| 场景 | 期望与证据 |
| --- | --- |
| Main/IPC 边界 | 真实打包 Electron 中 `window.syncwave.files` 方法/返回受控；renderer 无法直接调用 `/v1/file-grants`、`/v1/files*`、MinIO 或任意 URL/本地路径；无 token/grant/对象 URL/key/path 进入 DOM/日志/错误；非可信 frame、篡改参数、跨账号句柄、任意 headers/method/body 拒绝；chat 白名单不含 Files/grant；每操作重新取 grant，token refresh 不取消同账号任务，账号切换/登出/关闭取消并隔离旧任务 |
| 上传/取消/重试 | 原生选择器单文件；targets image/file/sticker/room_avatar 映射 purpose；实时进度/取消/失败/超时；未 ready 不可发送；上传失败/取消重试新文件 ID；发送结果未知的重试保持同 client_msg_id/content/file_id 幂等；Files/MinIO/Identity 故障真实失败、文本聊天不崩；无自动重放/断点续传 |
| 文件/图片/表情 UI | 严格解析四类消息；撤回优先；图片仅 Files 安全位图、文件用文件卡、sticker 安全位图；元数据批读≤50/合并不 N+1；不把元数据写入消息/待发权威状态；未知/畸形/不可用/GC/无权限安全占位；预览 Dialog/保存系统对话框/用户手势、不自动打开/不导航/不 HTML/SVG inline；自有图片经 sticker target 上传并发送；本变更无“我的表情/收藏/最近使用”菜单或假数据；撤回/账号切换不显示旧图 |
| 群头像 UI | 群列表/聊天顶部/群信息真实显示，owner/admin 设置/替换/移除（purpose=room_avatar + PATCH expected_profile_version），member 只读，direct/disbanded 无编辑；无头像/不可用使用安全占位；版本冲突显示真实错误并刷新、不自动重试；同步收敛；UI 真实状态/无假；群头像合同增补 |
| WS v3 客户端 | Main 发送 `Sec-WebSocket-Protocol: syncwave.ws.v3`，验证 101 子协议/ready.version=3/全部帧=3；协议不兼容进入终止状态不无限重连；renderer 不接触 WS/票据；新类型消息/同步/待发 validation 严格，未知/畸形不破坏真实历史；与服务端真实握手/拒绝一致 |
| CSP/安全/无假 | CSP `img-src` 只按批准增加 `blob:`（或审核后的等价受控源），`connect-src` 保持 none/self，其它指令不放宽；远程 URL/任意 scheme/外部导航/新窗/权限/webview 被拒；`nodeIntegration=false/contextIsolation/sandbox/webSecurity` 保持；无 `dangerouslySetInnerHTML`；真实打包应用复制到普通 ACL 临时路径并保持 sandbox；命令/环境证明无 `--no-sandbox`、无安全关闭、无 mock 文件 API |
| 状态/无障碍 | 新 Surface 用既有 shadcn/Tailwind 主题/组件，覆盖 loading/empty/error/权限/冲突/离线/重连；对比度≥4.5:1、主要操作约 44px、键盘可达/焦点可见/Dialog 焦点归还/reduced-motion、390px 与桌面窗口无整页横向溢出；截图/键盘/焦点证据；无技术免责声明堆叠；不显示假头像/假图片/假“已保存” |
| 回归 | P1/S6 文本聊天/同步/待发/长历史/重连/认证安全在 v3/新消息类型下回归；G2 UI 群资料/成员/角色/同步与 pin UI 无回归；旧 v2 客户端明确失败、旧 HTTP 风险记录；收藏 UI/v4 不出现；文件失败不阻断文本聊天 |

### 4.10 安全、权限与失败基线（独立负向矩阵）

| 场景 | 期望与证据 |
| --- | --- |
| 访问控制 | 无 Identity/过期 token/撤销会话、伪造 user 头、错 grant 用户/会话/文件/用途、错误/缺失/过期 grant、猜 file_id、跨账号/非成员/成员移除/重入旧 seq/撤回/解散/旧头像读取全部失败；上传 owner 绑定后无永久豁免；不授权不读 MinIO；`file_references` 不被当授权；文件 ID 不可猜不是安全边界 |
| 上传/内容攻击 | 路径穿越/控制字符/超长文件名；伪造 MIME/扩展名；SVG/HTML/XML/JS/CSS；截断/畸形/解压炸弹/超大尺寸/多帧；Content-Length 缺失/不符/超限；取消/断连/超时；真实字节对象与 DB 核对；恶意对象响应不被 files UI 当作安全位图/HTML 渲染 |
| 跨服务/流/凭据 | 非 Collaboration 调用 Files reserve；用户 token 调内部接口；错误/重复/缺失服务 token；Files 用户读 collaboration stream/Realtime 用户读 Files stream/outbox 越权 publish；Files worker verify 越权；Files 服务凭据不出现在日志/响应；MinIO 非匿名、root 不用于 Files；DB 角色不能跨库/DDL |
| 协议/客户端 | 旧 v2 WS 子协议/帧、缺协议、错误/非法 header 在 ticket/租约前拒绝，ticket 不消费/无 lease；错误者无法静默丢帧；协议不兼容不无限重连；旧 HTTP 客户端风险明示；WS ticket 不能被重放；Main/Preload 不暴露 token/grant/path/任意 URL；CSP/sandbox 未降级 |
| 失败保持失败 | 各故意失败基线在实现后能真失败/真通过区分；不靠放宽断言/样例特判/吞错误/固定响应/改旧证据求绿；真实依赖不可用时 blocked；秘密扫描证据；不允许 mock/内存替身代替 MinIO/PG/NATS/Electron |

### 4.11 规模、SQL/EXPLAIN 与性能

| 场景 | 期望与证据 |
| --- | --- |
| 种子与隔离 | 真实 PG+MinIO 至少 100k Files（真实对象）、代表性 G2/pin 用户/房间/成员/消息/群/撤回/解散/文件消息分布；种子/清理/运行时间与 revision 绑定；不碰其它项目数据；测试 DB/bucket 独立 |
| Files 查询计划 | 上传 INSERT/finalize、单查/批量 id、GC 选择（状态+updated_at+id）、reserve 版本 upsert/行锁、confirm/release、scope 批量选择/删除、未确认选择、删除/更新、worker 对账/批量查询：在真实数据下 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；点查≤5ms/列表≤10ms；无未批准 Seq Scan/无界排序/OFFSET；索引/锁/连接/批大小证据；大范围 scope/GC 有界 |
| Collaboration/Identity 受影响 SQL | 发送前幂等预检查、发送/撤回/Outbox（确认/release/scope/头像）事务查询、grant message/room_avatar 查询、verify message/room_avatar 查询、群头像 PATCH/锁/资料查询、RoomSummary/RoomDetail/`/sync` 房间字段查询、Identity session verify 回归：全部 EXPLAIN/P99；不新增无依据索引；`/v1/sync` 2MiB 预算与代表性页段；Realtime 无新 SQL 回归 |
| 性能预算 | 核心 JSON 接口 1/5/10 并发各≥1000有效样本，P50/P95/P99、成功率/失败分母、吞吐、CPU/内存、SQL/锁/连接、压力后回落；P99 硬/目标门槛见 §3.2；Files 元数据/授权 P99 与字节传输分开报告 |
| 字节传输 | 1KiB/1MiB/10MiB × 1/5/10 上传/下载真实字节（含 25MiB/5MiB 边界/拒绝/取消/Range/416）；通过/失败分母、首字节/总时长/吞吐/错误、对象 SHA、背压/取消、低带宽等价故障；不把静态文件上传成功/内存拷贝当网络证据；不得与元数据 P99 混为一项 |
| GC/worker 性能 | 在真实 MinIO/PG 与代表性引用/对象量下运行批量 GC/对账/consumer，记录吞吐、延迟、锁等待、连接、对象删除/重试、对文本聊天/读路径影响；证明有界/不饥饿，不仅凭小样本估算 |
| 容量/资源 | Files/worker 连接池、并发图像解码信号量、内存/临时存储、MinIO bucket 用量、NATS 文件存储预算、磁盘/CPU、重启回落；超出预算记录失败/阻塞；不冒充生产容量承诺 |

### 4.12 回归与范围边界

| 场景 | 期望与证据 |
| --- | --- |
| 旧功能回归 | P1/S2/S3/S4/S5/S6 认证、会话/租约、文本消息幂等/历史/已读/撤回、Outbox/Router、/sync、长历史/待发/重连、S1 安全保持；WS 相关按 v3 更新，旧 v2 测试明确拒绝；文本消息路径不因 Files 故障/新类型阻塞；原有 G2/pin 群/联系人/置顶回归 |
| G2/pin 依赖输出 | 记录 G2/pin 的实现/revision/验证记录与迁移版本；本变更不宣称重做 G2 联系人/群/置顶验收；前置缺失/失败使本变更 blocked；本变更新增字段（头像）与 G2 RoomSummary/RoomDetail/角色语义兼容 |
| 收藏/非目标 | 不出现收藏表/收藏 API/我的表情/保存收到的表情/最近使用/收藏 v4/`aggregate_type user`；Files `sticker_favorite` 只作为接口合同测试且报告列明“无用户 E2E”；不加入 Notifications/DND/搜索/编辑/转发/RTC 等；不实现/宣称 G2/pin 内容或生产部署 |
| 配置/构建/文档 | 真实 cargo fmt/build/clippy/test、Web typecheck/lint/test/build、E2E；共享文件无越权修改；平台/Identity/Collab/Realtime/Web 接口一致；Files/群头像 UI 合同与实现一致；变更文档/迁移/验收记录同步但未经授权不提交/推送/归档；证据脱敏 |

## 5. 验证层次与故障注入

1. **规则/单元与失败基线**：内容解析/规范 JSON/文件状态/版本/权限矩阵/grant 编码与验证/上传限制/缩略图/GC 选择/UI 纯状态/错误映射的规则测试；先建立故意失败基线（如允许旧 v2、无 grant 读取、refs 当授权、误解码/GC 误删）证明断言有效；单元不能替代真实数据库/对象存储/协议证据。
2. **真实集成**：真实 PostgreSQL（独立连接查询权威行/约束/权限/FK/锁/计划）、真实 MinIO（真实对象/字节 SHA/缩略图/私有/故障）、真实 NATS/JetStream（stream/consumer/DLQ/ACL/重放）、真实 Identity/Collaboration/Realtime/Files/Outbox Worker/worker（gateway/router 真实连接、ticket/租约、WS v3、grant 签发与本地验证）。不能用 mock、SQLite、内存队列、固定成功响应。
3. **真实入口/E2E**：真实打包 Electron 保留 sandbox，两个/三个真实账号与设备，通过真实 UI 完成选择上传/文件/图片/表情消息/自有图片 sticker/群头像/预览保存/撤回/权限撤销/协议不兼容/群解散等关键场景；文件与群头像 UI 合同/无障碍/响应式/CSP/IPC 安全验证；不以 API/开发模式或内存文件 API 代替 Electron。
4. **故障/恢复**：真实停止/恢复 MinIO、PostgreSQL、NATS/Outbox Worker、Files server/worker/consumer、Collaboration、Realtime、Identity、Redis（相关路由/租约）至少两轮并保留观察窗口；提交后响应丢失、确认/释放丢事件/重复/乱序、GC/预留竞争、stream 缺失/ACL、token 撤销、ticket 重放、旧 v2 拒绝、旧 HTTP 残余风险、Files 不可用时文本消息可用等。
5. **真实负载/性能/字节**：按 §3.2 运行种子与 1/5/10 压测；SQL `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`/P99；字节与元数据分开；GC/worker/连接/资源/恢复；失败分母与阈值不达标记录，不用小数据/抽样掩盖。
6. **独立验收**：集成后由未参与实现的新 Agent 按本计划在最终 revision/环境重跑关键子集并复核所有断言/原始日志/独立 DB 与 MinIO 终态/NATS/ACL/UI 截图，签署仅 `passed`/`failed`/`blocked` 的独立报告。实现者自测、自测报告和本计划不替代最终结论。

## 6. 退出条件与交付

- [ ] G2/pin 前置已完成并记录；最终 revision/环境/迁移版本明确（Collaboration 6、Files 1）；FK/UUID 计数 0；G2/pin 自身验收记录可用；无跳过/复制 G2/pin。
- [ ] Files DB/MinIO/NATS/Identity caller/平台 Service 健康/端口/固定镜像/ACL provisioning 已用真实资源验证；未使用其它项目 19000/19001/容器/卷；Files 只运行真实依赖，无 mock，runtime 不迁移、不删卷。
- [ ] Files 上传/读取/元数据/缩略图/grant/Identity/owner-unbound/撤销/无回调/错误/字节真实证据齐全；所有规格场景行为符合；无通过枚举/永久所有者豁免/对象 URL/对象 key 泄露/错误绕过。
- [ ] 文件类消息内容契约、发送前预留/本地事务/幂等/并发/撤回/群解散与引用事件/独立 Files stream/consumer/DLQ/对账/GC 的必需场景全部有真实证据；Router/Gateway 不消费 Files 事件；旧 v2 WS 被明确拒绝且未消费 ticket/lease；`/sync` v2→v3 由 G2 负责、本变更未新增 v4/页段。
- [ ] 群头像迁移/权限/`profile_version`/Files 引用/授权/替换/清空/解散/同步/UI 全场景通过；迁移 0006 与 pin 0005 顺序正确；API/UI 合同增补已落地；普通成员/direct/disbanded/无头像/失败占位行为真实。
- [ ] 所有新增/受影响运行时 SQL（Files + Collaboration 消息/撤回/Outbox/群头像/grant/verify/资料/sync + 现有 Identity 回归）已在代表性种子上完成 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` 与 P99，满足点查/列表/接口门槛且无未批准 Seq Scan/无界排序/OFFSET；核心 JSON 1/5/10 各≥1000有效样本，字节传输独立预算及样本满足；两轮以上真实重启/故障后恢复；预算/证据含真实分母/资源/连接/锁。
- [ ] 真实打包 Electron（普通 ACL 临时路径、保持 sandbox、无 `--no-sandbox`）完成 UI/群头像/文件/图片/表情/CSP/IPC/无障碍/响应式/离线错误与安全回归；P1/S6 与 G2/pin 回归通过；不显示假数据/假成功/收藏 UI；Web 合同与实现一致。
- [ ] 独立安全矩阵、失败基线、故障注入、秘密扫描与证据脱敏全部通过或有明确记录；旧 HTTP 客户端残余风险、EXIF/缩略图/限额/收藏接口边界、未测项均如实标注；未测项为 `blocked` 而非省略。
- [ ] Files `sticker_favorite` 接口合同验证结果与“无用户收藏/收藏 UI/sync v4；归 im-stickers”的范围声明写入报告，不把接口就绪写成收藏 E2E 通过；不验证/不宣称 G2/pin 之外其它非目标（通知/搜索/RTC/生产等）。
- [ ] 失败/阻塞项全部解决或明确列在最终报告且不被其它通过项抵消；由未参与实现的新独立 Agent 产出最终结论（只能是 `passed`/`failed`/`blocked`）；证据路径/命令/退出码/原始日志/revision/环境/种子/失败分母可复核；本计划执行记录与证据索引在授权后更新；当前不存在实现或通过声明，未授权不提交/推送/归档/发布。
