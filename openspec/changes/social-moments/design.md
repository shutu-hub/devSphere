# Design

## Context

`syncwave-rust/services/social` 当前只有 README；`notifications` 同样未实现。现有 Identity、Collaboration、Files、Realtime 已经有真实 PostgreSQL、服务 token、文件引用、NATS Outbox 和 Electron IPC 边界可复用。用户选择 HuLa 的朋友圈模块作为成熟产品参考，但本变更不复制其 Java/MySQL 代码：沿用 Syncwave 的 Rust/PostgreSQL/React/Electron 技术基线，按当前唯一最终版本实现（不保留 v4/v5 双版本、旧客户端、旧数据或旧证据兼容）。

详细端点、请求/返回、DDL、SQL 和内部契约见 [Social Moments 契约](../../../docs/engineering/social-moments-contract.md)；规格见 [specs/social-moments/spec.md](specs/social-moments/spec.md)、[specs/social-moments-client/spec.md](specs/social-moments-client/spec.md)；UI 约束见 [UI 设计合同](../../../docs/engineering/social-moments-ui-design-contract.md)；验收门禁见 [验收计划](../../../docs/engineering/social-moments-acceptance-plan.md)。

## Goals / Non-Goals

**Goals:**

- 以独立 Social 服务和数据库实现朋友圈核心闭环：发布、好友 Feed、用户主页、详情、点赞、两级评论、删除、好友级隐私、封面和媒体生命周期。
- 保持业务事实唯一 owner：Social 不读写其他服务数据库；好友只来自 Collaboration，会话只来自 Identity，文件只来自 Files。
- 当前版本直接按最终契约实现；接口、DDL、权限、失败、并发、迁移和验收一次冻结，不预留兼容分支。
- 让真实 Electron/React 客户端可用、可操作、可恢复，并保持现有 shadcn/TanStack Query/Zustand/Main IPC 边界。

**Non-Goals:**

- 不实现通知/推送/互动 Inbox（Notifications 域）、WebSocket 朋友圈帧、统一 `/v1/sync` 的 Social 片段；不建立第二套同步机制。
- 不实现公共发现/时间线、联邦/ActivityPub、转发/引用、搜索/话题、位置、@提醒、好友标签可见性、编辑动态、审核/举报、仅时间范围可见、评论表情回应、投票。
- 不修改 legacy Java/Vue，不进行生产部署、签名或归档；不创建没有真实消费者的通用 Worker/Inbox/第二套缓存。

## Decisions

### D1：Social 独立服务、独立数据库、独立入口

新增 `syncwave-social` crate、`social-server`、`social-migrate`、`social-outbox`，拥有 `syncwave_social` 数据库和 `moments`、`moment_media`、`moment_targets`、`moment_privacy`、`moment_likes`、`moment_comments`、`moment_covers`、`outbox_events`。不复用 Collaboration 的数据库或迁移，不共享可写实体。模块按能力拆分：

```text
services/social/
  src/bin/{server,migrate,outbox}.rs
  src/{config,error,http,auth,files,cursors}.rs
  src/{moments,feed,likes,comments,privacy,covers}.rs
  src/{store,models,outbox}.rs
  migrations/0001_social_moments_init.sql
  tests/{migration_contract,schema_contract,moments_integration,interactions_integration,files_reference_integration,outbox_integration}.rs
```

`IdNamespace::Social` 已在 platform 中保留，直接使用；不新建第二套 ID 生成器。运行角色只做 DML，迁移角色独立。默认 HTTP 端口 `17006`（环境可覆盖），Electron 通过 `SYNCWAVE_SOCIAL_ENDPOINT` 指向 loopback。

备选：把朋友圈塞入 Collaboration 或 Realtime。拒绝，因为会破坏 Social 事实 owner、扩大消息库和连接层职责，并让通知/文件边界更难收敛。

### D2：好友事实只读 Collaboration，不复制第二份好友表

Social 通过两个仅允许 Social service token 的内部接口读取好友：

- `POST /internal/v1/relationships/friend-snapshot`：返回当前全部好友 ID 与 owner relationship 版本，用于 Feed 候选过滤；
- `POST /internal/v1/relationships/friend-status`：批量返回指定目标是否为当前好友，用于详情、发布目标、隐私设置和封面/资料读取。

不在 Social 建好友投影表。理由：

- 好友事实只有一个可写 owner；同步晚到的投影会让撤销好友/拉黑出现可见性窗口，违反 fail-closed；
- 第一版朋友圈的读路径可以通过一次受权的当前好友快照 + 单次批量状态查询完成，不引入第二套关系同步/补偿；
- 架构文档预留的 `social-friends-projection` 是未来规模优化；若后续 P99/容量证明需要，另立变更并带版本/撤销边界，不能在本次偷偷加入。

身份只通过 Identity `/internal/v1/auth/sessions/verify` 验证；不接受请求体 `user_id` 作为身份。好友、隐私、Files 任一依赖不可用返回 503，Feed/详情不得返回空集假成功。

### D3：可见性与隐私规则

`visibility` 使用当前唯一枚举：`friends`（仅当前好友）、`private`（仅作者）、`selected`（作者+指定好友）、`excluded`（当前好友中排除指定用户）。不存在公开互联网可见；`selected`/`excluded` 的目标发布时必须是当前好友、非本人、无重复、1..1000 个。作者始终可见自己的动态（含 private）。

读取时按顺序判定：未删除 → 作者本人直接可见 → 当前好友（Collaboration）→ 双向 `moment_privacy` 未命中 → visibility/`moment_targets` 条件。任一失败按 404 `moment_not_found`/`profile_not_found`，不泄露存在性。解除好友/拉黑/隐藏设置变更立即影响旧动态、评论、点赞、封面和文件授权；历史交互行保留但不作为访问依据。

`moment_privacy` 由 Social 拥有（属朋友圈隐私，不污染 Collaboration 的好友事实）。行 owner 是设置者，`hide_their_moments` 表示不看对方，`hide_my_moments` 表示不让对方看自己；两项全 false 时删除行。仅好友可读写；好友删除/拉黑不删除隐私行，重新成为好友后继续生效，直到用户修改。此行为在本变更中冻结。

备选：把隐藏标志放进好友表（HuLa 做法）。拒绝，因为那是 Social 语义，且会让 Collaboration 感知朋友圈产品规则。

### D4：动态不可变、发布幂等与删除

动态发布后不可编辑，只有作者能删除（软删除）。不建立版本编辑链，避免额外媒体/引用/幂等语义。发布使用 `(author_id, client_moment_id)` 唯一键 + SHA-256 请求指纹：

- 同键同指纹、未删除 → 200 原动态；
- 同键不同指纹 → 409 `moment_conflict`；
- 同键对应已删除 → 410 `moment_deleted`，不复活；
- 并发同键由数据库唯一约束兜底；败者按现有行返回/冲突，失败请求的未确认 Files 引用由现有宽限 GC 处理。

指纹规范：`content`、按顺序的 `(file_id,kind)`、`visibility`、排序后的 `target_user_ids` 的长度前缀 UTF-8 编码后 SHA-256；不包含 `client_moment_id` 或作者（唯一键已包含作者）。

### D5：媒体走 Files，grant/issuer/ref 类型显式扩展

Files 新增 `moment` 上传用途（图片安全重编码、视频 MP4/WebM、单文件 ≤25 MiB）和 `moment`/`moment_cover` 引用：

- 发布前由 Social 在事务外调用 Files `POST /internal/v1/files/references/reserve`；每批最多 8 个，>8 的媒体分块；`ref_id=moment_id`、`scope_id=NULL`、`ref_version=1`、`use=image|video`、`use_basis=owner`；
- 本地发布事务写 `file.reference.confirmed` Outbox（每批 ≤8 个 `file_ids`）；删除/替换封面写 `file.reference.released` Outbox；
- Files Worker 对 `moment`/`moment_cover` 校验改调 Social `/internal/v1/file-references/verify`；其他 ref 类型继续 Collaboration；Files GC 对未确认引用仍按既有宽限处理；
- 读取 grant 由 Social 签发：`iss=social`、`aud=files`、`purpose=moment`、`sub/sid/fid`、TTL 30 秒；Files 的 grant 校验按 purpose 绑定 issuer（moment 只接受 social）；不改变既有 collaboration grant 语义；
- 封面的 `ref_version` 使用持久化 `moment_covers.revision`（Snowflake）；媒体使用固定 1。

事务内绝无 HTTP/Files 调用；如果预留成功而本地事务失败，不把引用写成已确认，Files GC 负责回收。Files 拒绝或不可用时不创建动态。

### D6：Feed 查询、游标与计数

Feed 先用 Collaboration friend-snapshot 得到当前好友集合（加本人），再在 Social 内用 `author_id = ANY($friends)`、双向隐私 `NOT EXISTS`、visibility/`moment_targets` 条件查询；按 `(created_at DESC, id DESC)` keyset 分页；详情/用户主页复用相同可见性谓词（用户主页先完成好友/隐私校验）。不在列表查询中逐动态调用外部服务或 N+1 查询；媒体、点赞预览、评论预览、viewer_liked 按当前页批量查询后组装。

计数：`moments.like_count/comment_count` 是 Social 域内的派生计数，发布初始 0；点赞/取消、评论创建/删除与计数在同一本地事务更新，动态行锁为第一锁；`GREATEST(...,0)` 防止负值。若后续数据证明行锁热点瓶颈，通过新的变更设计计数分片/投影，不预先引入。

游标为签名不透明串，绑定 viewer/scope/subject/用途，格式与密钥见契约。分页只取决于当前授权结果，不缓存陈旧可见性。`comments_preview` 取最近 5 条后按时间升序；点赞预览最多 10 条；评论根列表只返回根评论线程。

### D7：两级评论与删除

评论只有两级：根评论（`root_comment_id IS NULL`）与回复（`root_comment_id` 指向根，`reply_to_comment_id` 指向同一动态内任意未删除评论，`reply_to_user_id` 服务端取目标作者）。回复一级评论时根=该评论；回复回复时根=目标的根。删除根评论时同事务软删除该根及所有未删除回复；删除回复只软删除一条；`comment_count` 按实际未删除行数变更。评论作者或动态作者可删除评论，否则 403（若动态不可见则 404）。不实现深层树、编辑、置顶、点赞评论或表情回应。

### D8：封面与隐私边界

`moment_covers` 每用户一行，`file_id` 可空、`revision` 为每次设置的 Snowflake；`PUT` 先在事务外预留 `moment_cover`，再锁行更新并写确认/释放 Outbox；`DELETE` 释放旧引用并清空；无封面/重复清除幂等。封面的可见性跟随好友与双向隐私；`GET /feed` 返回本人封面文件 ID，`GET /users/{id}` 返回目标封面文件 ID（不可见目标为 404）。

### D9：服务间认证、文件授权与 Outbox

新增 token：

- Identity 入站 `SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN`；Collaboration 入站 `SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN`；Files 入站 `SYNCWAVE_FILES_SERVICE_SOCIAL_TOKEN`；Social 入站 Files 校验 token `SYNCWAVE_SOCIAL_SERVICE_FILES_TOKEN`；
- Social 出站分别用 `SYNCWAVE_IDENTITY_SERVICE_TOKEN`、`SYNCWAVE_COLLABORATION_SERVICE_TOKEN`、`SYNCWAVE_FILES_SERVICE_TOKEN`（各服务环境内值不同、不得复用）；Files Worker 出站 `SYNCWAVE_SOCIAL_SERVICE_TOKEN` 调 Social verify；所有 token 做恒时比较并拒绝重复秘密值；
- 新 `social` NATS 用户只发布 `events.files.file_reference.>`；Social Outbox 只写确认/释放事件，不创建 Social 事件 stream/Inbox，不预建通知事件；
- Files Worker 事件校验按 ref_type 路由到 Collaboration 或 Social；Social verify 只接受 `moment`/`moment_cover`、scope 为空、items≤50、服务 token，返回已有 `active/current_version` 语义。

### D10：不新增 WebSocket 与统一同步

本变更新增的可见状态通过 Social 权威 HTTP 和文件授权读取；不新增 WS 帧，不改统一 `/v1/sync`，不在 Social 内新建第二套 sync token/change log。当前客户端以 Feed/详情/交互查询作为真实读取和恢复路径，TanStack Query 为唯一正式缓存。未来若统一同步/WS 需要朋友圈片段，应扩展已冻结的 sync/BFF 架构并由新变更验证；不兼容旧客户端数据。

通知属于 Notifications 服务。本变更不写通知记录、不显示假通知；点赞/评论的交互事实可直接由 Social 查询。需要互动提醒时，必须在 Notifications 能力中实现，不在 Social 里复制通知表。

### D11：客户端与 Electron 边界

现有 `window.syncwave.chat.request` 的受限网络策略可继续作为渲染层请求入口；新增 Social 路由策略映射到 `social` endpoint，新增 `ServiceId=social` 与健康检查。禁止 renderer 自选 endpoint/路径。`files-policy` 新增 `moment` 上传用途目标（图片/视频/封面）和文件上下文：

- `FileContext` 增加 `{kind:'moment', momentId}`、`{kind:'moment_cover', userId}`；
- Main 的 `acquireGrants` 按 context 选择 Collaboration 或 Social 的发 grant 端点；Files 读取仍由 Main 代理并校验 grant/字节上限；
- 视频播放使用受控 Main 读取/播放路径（保持 25 MiB 上限与 MIME 限制；如经 Blob URL 播放，CSP 只添加必要的 `media-src`，不得放开任意连接/文件权限）。

React 侧新增 `features/moments`，共享 API/校验在 `shared/api`，复用现有 shadcn/TanStack Query；Zustand 仅存草稿、受众选择、上传句柄和弹窗状态。好友资料复用 Identity 缓存；联系资料页增加两向朋友圈隐私开关；朋友圈入口、Feed、发布器、详情/评论/点赞、用户主页/封面按 UI 合同实现。所有界面必须真实加载/错误/空态，不填假数据，不增加第二套 UI/缓存/表单库。

### D12：迁移、运行与观测

新服务数据库与角色由本地 provision 脚本/Compose 创建；新增 `0001_social_moments_init.sql`；Files 新增 `0002_moment_purposes.sql`（扩展 purpose/ref CHECK，不改既有数据）；Identity/Collaboration 仅配置与路由变化、无迁移。迁移只前向、无外键、FK=0、UUID=0、runtime 不可 DDL/建角色；本地开发库应用前按既有流程备份/校验。回滚策略：本变更无生产数据、无兼容旧数据承诺；回滚代码时先停止 Social 写入并保留数据库，不设计旧版本数据降级兼容；执行清库/合并迁移须单独获得授权。

健康：Social server 暴露 live/ready（Postgres required，Redis/NATS 非必需）、metrics；Outbox Worker 提供租约/发布/失败计数与日志。日志只输出 code、请求 ID、对象 ID/版本、计数，不输出正文、文件名、媒体字节、token、grant、DSN。观测指标按契约 §9；不建立无真实消费者的告警/队列。

### D13：明确不在本次的规模机制

不在本次引入好友投影/缓存、Feed fan-out inbox、计数分片、通知事件/Inbox、统一 sync 片段、公共时间线、编辑/审核/媒体 CDN。它们必须有新契约与验收需求；当前实现用真实数据库 + 索引 + 批量查询满足冻结预算，未测规模不宣称容量。

## API 摘要

完整字段、限制、幂等、错误和 SQL 见契约 §5/§6。外部接口：

| 方法与路径 | 用途 |
|---|---|
| `POST /v1/moments` | 发布动态（正文/媒体、可见性、受众、幂等） |
| `GET /v1/moments/feed` | 本人+好友 Feed 分页 |
| `GET /v1/moments/users/{user_id}` | 用户朋友圈与封面分页 |
| `GET /v1/moments/{moment_id}` | 动态详情 |
| `DELETE /v1/moments/{moment_id}` | 作者删除动态（释放媒体引用） |
| `PUT/DELETE /v1/moments/{moment_id}/like` | 幂等点赞/取消 |
| `GET /v1/moments/{moment_id}/likes` | 点赞列表 |
| `POST /v1/moments/{moment_id}/comments` | 创建一级评论/回复 |
| `GET /v1/moments/{moment_id}/comments` | 一级评论线程分页 |
| `GET /v1/moments/{moment_id}/comments/{comment_id}/replies` | 回复分页 |
| `DELETE /v1/moments/{moment_id}/comments/{comment_id}` | 删除评论（根评论级联回复） |
| `GET/PUT /v1/moments/privacy/{target_user_id}` | 查询/设置两向好友隐私 |
| `PUT/DELETE /v1/moments/cover` | 设置/清除封面 |
| `POST /v1/moments/file-grants` | 签发动态媒体/封面文件读取 grant |

内部接口：

| 服务 | 方法与路径 | 调用方 |
|---|---|---|
| Identity | `POST /internal/v1/auth/sessions/verify`（既有，新增 Social 许可） | Social server |
| Collaboration | `POST /internal/v1/relationships/friend-snapshot`、`POST /internal/v1/relationships/friend-status` | Social server |
| Files | `POST /internal/v1/files/references/reserve`（既有，新增 caller/ref 支持） | Social server |
| Social | `POST /internal/v1/file-references/verify` | Files Worker |

## 关键 SQL 与失败语义

DDL、Feed/预览/点赞/评论/隐私/封面/Outbox/校验 SQL 在契约 §3/§6 固定。实现必须满足：

- 发布、点赞、评论、删除事务不包含外部网络调用；动态行是第一锁；“先外部校验、后本地锁内复验”的顺序固定。
- 以 `deleted_at IS NOT NULL` 动态不可见、不可互动；查询、授权、计数更新和删除走同一判定谓词。
- 任何依赖失败不返回假空集；不可见/删除资源不泄露存在性；服务 token/请求体身份不混用。
- 文件预留失败不建动态；本地事务失败不确认引用；Files Worker 对重复/延迟/乱序事件可安全重放。
- 错误分类为业务拒绝、暂时失败、冲突/未知结果；不自动重试普通请求、不在输入/权限错误上重试。

## Risks / Trade-offs

- **[Feed 每次依赖 Collaboration 好友快照的结构延迟]** → 第一版用单次受权快照 + fail-closed；性能验收包含该依赖；规模不满足时另立带版本的读投影变更，不在当前引入陈旧好友第二事实源。
- **[热点动态行锁导致点赞/评论串行]** → 统一锁序、事务短、批量查询、B 类热点单独压测报告；不预先做无依据分片/异步补偿。
- **[外部预留与本地事务之间崩溃留下未确认文件引用]** → 遵守 Files 宽限 GC，Outbox/确认事件重放；验收覆盖中断与重复。
- **[朋友圈依赖 Collaboration/Files 不可用时整体不可用]** → 这是明确的 owner 边界；返回 503 并让 UI 真实失败/重试，不降级为假数据或公开。
- **[不实现通知/统一同步导致产品功能边界有限]** → 在本变更记录为非目标；Notifications/同步接入另行 OpenSpec，不在 Social 预埋第二套表或假入口。
- **[无好友标签导致受众只能按用户选择]** → 当前产品没有好友标签 owner；标签可见性需 Collaboration 变更，明确延期，不能用 CSV/客户端临时标签冒充。
- **[封面/媒体视频处理较重]** → 文件内容和缩略图仍由 Files 负责；Social 只做引用、顺序和授权；视频播放受 Main 25 MiB/MIME 限制。

## Migration Plan

1. 冻结本变更与契约/验收计划；确认 Social 数据库/角色、`syncwave-rust` workspace member、Files migration 和配置。
2. 在项目自有隔离真实 PostgreSQL 上执行 fresh/升级/重复迁移验证并记录结果；本地开发库应用前备份/恢复校验（不清理其他项目数据）。
3. 先部署/启动 Social 数据库迁移、Social server/outbox 和 Files 迁移/新 worker 配置，再启用客户端入口；不声称生产灰度。
4. 回滚：停止客户端入口和 Social 写入，保留已提交数据与数据库，不提供旧版本兼容；未确认文件引用由 Files 生命周期处理；恢复备份/清理本地测试数据需单独授权。生产操作不在本变更授权内。

## Open Questions

无影响本次实现的未决问题。好友标签可见性、互动通知、统一 sync 片段、Feed 投影和容量优化均明确列为后续独立变更，不在实现时自行扩张。

## Acceptance Budget

按 [验收计划](../../../docs/engineering/social-moments-acceptance-plan.md) 冻结：真实依赖矩阵、每个公开接口至少 20 次正式调用、核心链路百次级复验、1/5/10 并发 × 千级性能样本、SQL EXPLAIN/锁/资源、迁移/备份、权限负向/并发/幂等/依赖故障、文件引用延迟/重复/重启、真实打包 Electron UI/无障碍与最终独立 Subagent `passed` 报告。未测/阻塞项不得以其他通过项抵消。
