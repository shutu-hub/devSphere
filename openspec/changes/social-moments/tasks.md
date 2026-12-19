# Tasks

## 1. 冻结与开工前置

- [x] 1.1 由用户确认本 change、契约、UI 设计合同与验收计划冻结，并给出明确 Apply 授权；冻结前不修改业务代码、迁移或配置。
- [x] 1.2 在 Apply 首轮记录基线：分支/HEAD/工作树指纹、现有服务/迁移/角色/端口/容器/环境、Social/Notifications 现状与未提交文件；不提交、不推送、不归档、不清库。
- [x] 1.3 将 [Social Moments 契约](../../../docs/engineering/social-moments-contract.md)、[UI 设计合同](../../../docs/engineering/social-moments-ui-design-contract.md)、[验收计划](../../../docs/engineering/social-moments-acceptance-plan.md)、本 change 工件与权威文档链接核对一致，运行 OpenSpec `validate --strict`（或项目可用严格校验）并保留输出；不一致先修文档。
- [x] 1.4 为每个核心规则先写规则断言/真实失败基线的计划记录（例如幂等指纹、可见性判定、两级评论线程、隐私方向、封面/文件引用、游标绑定）；后续实现必须替换失败基线为真实依赖通过证据，不得删除断言。

## 2. Social 服务地基与数据库

- [x] 2.1 将 `syncwave-social` 加入 Rust workspace，建立 `services/social` 的 crate、`social-server`、`social-migrate`、`social-outbox` 二进制、feature/测试入口和 README；`cargo check --workspace --locked` 通过。
- [x] 2.2 实现 Social 配置加载：`SYNCWAVE_BIND` 默认 `127.0.0.1:17006`、Postgres URL、Snowflake instance、Identity/Collaboration/Files URL 与服务 token、Files grant secret、cursor secret、迁移/Outbox 配置；严格校验缺失/重复/长度/URL，覆盖失败测试，禁止日志打印秘密。
- [x] 2.3 编写并应用 Social `migrations/0001_social_moments_init.sql`：按契约建立 moments/moment_media/moment_targets/moment_privacy/moment_likes/moment_comments/moment_covers/outbox_events、CHECK/UNIQUE/索引与 runtime DML 授权；无外键、无 UUID、无触发器。
- [x] 2.4 实现 `social-migrate` 与真实 PostgreSQL 迁移测试：fresh、重复执行、已有版本升级、失败回滚/重入、runtime 不能 DDL、FK=0/UUID=0、授权/约束/索引核对；迁移测试不依赖 mock/SQLite。
- [x] 2.5 创建 `syncwave_social` 数据库、`syncwave_social_migrator`/`syncwave_social_runtime` 角色及本地 provision/Compose/环境示例（新增服务 container、迁移入口、Social endpoint 配置）；不触碰其他项目容器/卷；不执行生产部署。
- [x] 2.6 Social server 基础骨架：strict JSON/body 限制、统一错误信封/request id、Identity 会话验证中间件、`/health/live`、`/health/ready`（Postgres required）、`/metrics` 低基数指标、优雅退出；真实 PostgreSQL/Identity 启动验证。
- [x] 2.7 实现 Social `outbox_events` claim/lease/fencing/publish/mark 与 `social-outbox`：仅发布 `file.reference.confirmed/released` schema_version 2；JetStream publish ack 后才标记；失败/重试/失败记录/重启恢复；不新增无消费者 stream/Inbox。

## 3. 既有服务的窄接口扩展

- [x] 3.1 Identity：增加 `SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN`、Social caller 与 `internal_verify_session` 许可；更新 config/caller 矩阵测试、环境示例与真实 Social→Identity 验证；不新增 DB 迁移。
- [x] 3.2 Collaboration：实现仅 Social caller 可用的 `friend-snapshot` 与 `friend-status` 内部接口（分页/数量/去重/顺序/不存在用户/批量限制/错误响应），真实 PG 测试与既有联系人回归；不新增迁移、不复制好友事实。
- [x] 3.3 Files：新增 `0002_moment_purposes.sql` 扩展 purpose/ref 类型/scope CHECK；实现 `moment` 上传用途（图片安全转码、MP4/WebM 视频、25MiB、非法/活动内容拒绝）和上传真实测试；保留既有 Files 数据/回归。
- [x] 3.4 Files：扩展内部 reserve 支持 `moment`/`moment_cover`（每批 ≤8、owner/purpose/scope/use 校验、caller 只能使用对应 ref 类型、Social token 校验）并补真实并发/拒绝测试；不改变既有 message/room_avatar/sticker ref 行为。
- [x] 3.5 Files：扩展 grant 校验（`purpose=moment` 只接受 issuer `social`，既有 purpose 仍只接受 collaboration；issuer/audience/TTL/绑定/过期/篡改测试）与 Files 读取/缩略图/metadata/video 路径的真实测试；不向 renderer 暴露 grant。
- [x] 3.6 Files Worker：对 `moment`/`moment_cover` 引用校验调用 Social `/internal/v1/file-references/verify`（其余类型仍调 Collaboration），实现 caller token/URL/路由/分组、`valid_reference_data` 新类型与 scope 规则、延迟/重复/乱序/失败/重启测试；真实 Files+Social+NATS 集成。
- [x] 3.7 扩展部署配置/环境示例/NATS 用户 ACL（`social` 仅发布 `events.files.file_reference.>`）与依赖健康说明；验证 token 不同值、NATS 权限最小化、服务不会因缺配置静默降级。

## 4. Social 核心业务与 API

- [x] 4.1 实现 Social 领域输入校验、ID/limit/cursor/签名/密钥处理、发布请求指纹、严格 JSON 字段和错误映射；针对游标篡改/过期/跨用户、指纹排序/Unicode、边界值写失败基线并替换为规则测试。
- [x] 4.2 实现 `POST /v1/moments`：校验可见性/受众/媒体形状；Collaboration 好友目标校验；Files 分块预留（事务外）；本地事务插入动态/媒体/目标/确认 Outbox；唯一键幂等/冲突/删除后 410；真实 PG/Files/Identity/Collaboration 测试，含并发同键、预留失败、事务失败与媒体 9 图分块。
- [x] 4.3 实现 Feed、用户朋友圈与详情查询：好友快照、可见性/隐私/受众谓词、keyset 游标、批量媒体/预览/viewer_liked/封面查询、has_more、错误映射；真实 PG+Collaboration 测试覆盖本人/好友/非好友/隐藏/selected/excluded/删除和依赖失败不假空。
- [x] 4.4 实现点赞接口与计数：PUT/DELETE 幂等、动态行锁、唯一键、计数非负、列表分页与签名游标、可见性/删除检查；真实并发/重复/越权测试。
- [x] 4.5 实现两级评论接口：根评论/回复/回复列表、根/目标校验、reply_to_user_id 服务端写入、根删除级联、删除权限与计数事务；真实并发/权限/计数/游标测试。
- [x] 4.6 实现 `DELETE /v1/moments/{id}`：作者/可见性权限、软删除幂等、媒体引用释放 Outbox（原 ref_id/ref_version、≤8 分块）、已删/非作者/不可见路径；真实 PG+Files Worker 测试。
- [x] 4.7 实现好友级隐私 GET/PUT：好友校验、默认值、全 false 删除、方向语义、持久化与并发；真实 PG+Collaboration 测试覆盖非好友、重加好友、隐私影响 Feed/用户页/详情/授权。
- [x] 4.8 实现封面 PUT/DELETE：Files `moment_cover` 预留/确认/释放、revision、并发/重复/清除、非本人/非图片拒绝与可见性；真实 Files+PG 测试。
- [x] 4.9 实现 `POST /v1/moments/file-grants` 与内部 `POST /internal/v1/file-references/verify`：当前可见性、媒体归属、封面匹配、grant claims/TTL/issuer/purpose、省略不可授权项、Files caller 校验、active/current_version 规则与真实 Files Worker 测试。
- [x] 4.10 实现预览/列表批量 SQL 与计数事务的可执行规则测试；验证无 N+1、无外部调用事务、锁顺序、失败无半写，并与契约 §6 核对。
- [x] 4.11 运行真实依赖集成测试矩阵：Identity/Collaboration/Files/MinIO/Social PG/NATS/Social Outbox 全链；覆盖成功、拒绝、重复、冲突、并发、依赖失败、Worker/NATS/PG 重启、文件确认/释放重放；证据保存到 `docs/engineering/evidence/social-moments/`。
- [x] 4.12 完成已授权本地开发库备份/恢复校验后应用 Social 迁移和 Files 迁移（若用户授权）；不清理其他项目数据，不重启/切换 live，除非另行授权。

## 5. Electron/React 客户端

- [x] 5.1 新增共享 API 类型/严格校验/客户端（`shared/api/moments*`）：发布、Feed、用户页、详情、删除、点赞、评论/回复、隐私、封面、file-grants、分页游标与错误；类型/单元测试覆盖非法 ID/limit/未知字段/错误码。
- [x] 5.2 Electron Main：`ServiceId`/endpoint/health 增加 Social（`SYNCWAVE_SOCIAL_ENDPOINT` loopback 校验，ready 需 Postgres）；`chat-policy` 精确登记 Social 外部路由，拒绝 `/internal`、任意文件/授权/服务地址；策略测试覆盖跨服务/路径注入/方法/body/query/超限。
- [x] 5.3 Electron Files 边界：新增上传目标（朋友圈图片/视频/封面，purpose `moment`、大小/MIME/选择过滤）与上下文 `moment`/`moment_cover`；Main 按上下文向 Social 申请 grant、再向 Files 读取/元数据；更新策略/恢复/取消/过期/字节上限测试。
- [x] 5.4 实现视频/媒体受控播放路径：Main 以 Social grant 读取 Files 视频（25MiB/MIME 限制）或以受控方式播放；更新 CSP 的最小权限并验证 renderer 无法任意访问 Files/网络/本地文件；不关闭 sandbox/CSP/contextIsolation。
- [x] 5.5 实现 `features/moments` 的 TanStack Query keys/API hooks：Feed/用户页无限分页、详情、评论线程/回复、点赞/点赞列表、隐私、封面、file-grants；查询缓存与错误/重试/失效规则测试，无第二正式实体 store。
- [x] 5.6 实现朋友圈 Feed 页面与卡片：本人封面、真实分页、作者资料解析、文本/9 图/单视频、点赞/评论摘要、删除（作者）、真实加载/空/错误/重试、图片查看器与视频入口。
- [x] 5.7 实现发布器：文本计数、媒体上传进度/取消/重试/顺序、9 图/1 视频/不可混合、可见性与好友受众选择器、`client_moment_id` 重试、失败保留、成功清草稿并刷新；Zustand 仅本地草稿/上传状态。
- [x] 5.8 实现详情/点赞/评论 UI：详情媒体/正文、PUT/DELETE 点赞与失败回滚、一级评论/回复/查看全部回复/删除、权限显示、计数与缓存同步、真实加载/错误/空态。
- [x] 5.9 实现好友资料页“朋友圈权限”双向开关、封面设置/替换/清除、本人/好友用户朋友圈页与封面展示；隐私/封面变更后相关查询失效/刷新；非好友/不可见行为与服务端一致。
- [x] 5.10 实现缓存生命周期：登录/切换账号清缓存与草稿、注销/离开取消上传/定时器/对象 URL、错误/未知结果不假成功、点赞有界乐观回滚、分页失败不推进不可靠进度；无第二套 store。
- [x] 5.11 按 UI 合同完成 shadcn 语义 token、对比度 ≥4.5:1、44px、键盘/焦点/ARIA、reduced-motion、1280/960/760/390 响应式、加载/空/错/成功/禁用/权限状态；清理任何假入口/占位数据/技术文案；截图/录屏/截图对比证据。
- [x] 5.12 真实打包 Electron E2E（真实服务/数据库/文件/NATS，普通 ACL 路径，保持 sandbox）：发布文本/多图/视频、上传取消/失败重试、Feed 分页/刷新、详情、点赞/评论/回复/删除、作者删除、隐私/封面/好友资料、依赖失败、会话过期、媒体/视频读取与安全边界；断言无重复动态/越权内容/假成功。

## 6. SQL、性能、故障与最终验收

- [x] 6.1 冻结并生成代表性 seed（按验收计划规模）；对全部核心 SQL 执行 `EXPLAIN (ANALYZE, BUFFERS)`，保存索引使用、扫描/排序、锁等待和 SQL P99；不达标优化或记录容量限制。
- [x] 6.2 运行 1/5/10 并发 × 每档 ≥1,000 核心接口样本（另保持每公开接口 ≥20 次正式调用），记录 P50/P95/P99、成功/失败/超时、吞吐、CPU/内存、连接/锁、Outbox/JetStream 积压与压力后回落；A/B 类分开报告，不混用。
- [x] 6.3 执行[验收计划](../../../docs/engineering/social-moments-acceptance-plan.md)的完整权限/幂等/并发/故障/迁移/文件引用/依赖失败矩阵；所有失败均保留分母，真实依赖不可用标 `blocked`，不伪造数据。
- [x] 6.4 完成本地开发库应用前备份/恢复校验、迁移执行与运行验证（按授权范围）；不提交、不推送、不归档、不生产部署，不清空其他数据。
- [x] 6.5 更新 AGENTS/README/环境/运行/契约与受影响文档，保持链接、OpenSpec、代码、验收一致；运行秘密/日志扫描、`cargo fmt/check/clippy`、Web 类型/单测/构建等受影响门禁并保留输出。
- [x] 6.6 由未参与实现的新独立 Subagent 按验收计划执行最终验收，输出 `docs/engineering/evidence/social-moments/final/<attempt>/REPORT.md`；结论只能 `passed/failed/blocked`，失败/阻塞不得被抵消；`passed` 不自动授权提交/发布/归档。
