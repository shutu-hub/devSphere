# 同频全量 IM 对齐验收计划（骨架）

日期：2026-12-17（Asia/Shanghai）；更新：2026-12-20；分支：`refactor`；状态：**骨架；全部八类 capability 的详细契约与验收计划已冻结；任务 2.3 WS v5 客户端发送/帧接入真实双 Gateway 自测已完成；任务 2.4/2.5 唯一最终 `/v1/sync` v5 token/组合游标与全部最终权威页段已收口；任务 2.6 唯一最终 v5 协议解析器/旧版本测试清理已完成真实 Gateway 自测；任务 2.7 协议/同步测试与验收计划清理已完成真实发送/同步 E2E；任务 4.9 Identity 本人资料/设置/权限接入 `/v1/sync` v5 已完成真实依赖自测；任务 7.7 会话保留/销毁清理、任务 7.8 会话置顶/不通知/离线推送候选内部读取端点与任务 7.9 `/v1/sync` 会话权威片段已完成真实依赖自测；任务 11.2 参考 Web/Electron v5/sync/消息结果/缓存合并已完成真实依赖自测；任务 11.9 已读/未读、多端已读、会话最大序号与待发阶段已通过真实打包 Electron 双设备/重连/ACK 丢失自测；任务 11.5 联系人/申请/指定查询/计数/备注/黑名单/批量备注 UI 与真实状态已完成真实打包 Electron E2E；任务 11.12 在线状态订阅/多设备、联系人资料卡与群成员 UI 已通过真实打包 Electron + 双 Gateway E2E；任务 11.16 参考 Web/Electron 最终协议入口与旧版本测试夹具清理已完成真实打包 Electron 协议 E2E 与真实后端 E2E；任务 12.1 验收计划审计已完成（见 §6）；任务 12.9 配置/秘密管理与运行手册已完成真实隔离启动自测；任务 12.7 唯一最终 schema 的隔离迁移/恢复、无外键、角色权限与搜索索引重建演练已完成（见 §4）；任务 8.16 消息选项到 Push/会话/Notifications 的真实联动已完成自测；任务 4.10 Identity 真实依赖端到端、身份撤销、跨用户访问与资料泄漏检查已完成真实 Gateway 自测；不是通过声明**。

> **唯一最终版本原则（2026-12-18 用户指令）**：只验收当前唯一最终契约；不保留旧版本/双版本、旧客户端协议拒绝/迁移特例、旧同步 token 重置、旧消息行兼容、旧数据回填或旧证据兼容任务。历史文档/旧证据只作档案；测试只验证当前最终契约，旧版本断言按当前契约改写或删除。

关联：[proposal](../../openspec/changes/im-core-capabilities/proposal.md)、[design](../../openspec/changes/im-core-capabilities/design.md)、[tasks](../../openspec/changes/im-core-capabilities/tasks.md)、[IM 核心设计](../../openspec/changes/im-core-capabilities/design.md)、[项目验收标准](acceptance-standard.md)、[开发规范](development-standards.md)、[消息主链验收计划](im-message-pipeline-acceptance-plan.md)、Phase 0 对账报告。

## 1. 范围与总原则

本计划覆盖 `im-core-capabilities` 的 8 个 capability：`im-identity`、`im-relationships`、`im-groups`、`im-conversations`、`im-messages`、`im-notifications`、`im-object-files`、`im-client`。每个 capability 的实现前必须把本文件对应章节扩展为可由独立 Agent 执行的阶段验收计划，冻结测试用例、数据规模、并发档、性能门槛、环境依赖和证据路径；未冻结的阶段不得开始实现。

总原则：

- 所有验收使用真实 PostgreSQL/Redis（AOF）/NATS JetStream+Core NATS/MinIO/Identity/Files/Collaboration/Realtime Gateway A/B/Notifications 和真实打包 Electron；禁止 mock、内存替身、固定成功结果或只验证纯函数。
- 每个阶段开始前先完成该阶段的数据基线与可恢复备份（Phase 0 任务 1.3/12.7）；测试不得清理或覆盖既有用户数据、旧消息链历史和未授权测试环境。
- 历史消息链/旧实现/旧协议证据只作档案，不得替代当前唯一最终契约或新 capability 证据；受影响项按当前最终契约重新验证。
- 以当前工作树、构建产物/进程身份、环境变量键名（值不输出）、脚本、命令、退出码、观察窗口和原始输出绑定证据；未提交工作树需记录最终工作树哈希/清单。最终证据必须可由未参与实现的新独立 Agent 复核。
- 外部供应商凭据、真实设备权限、网络条件等缺失时，相关验收项只能登记 `blocked`；不能用 mock 或固定成功代替，且 blocked 不能被其他通过项抵消。
- 不执行生产部署、生产数据操作、提交、推送或归档；不触碰其他项目的容器或进程。

## 2. 证据布局与共同夹具

证据根目录：`本地验收证据`（索引见 README）。

建议阶段路径：`<phase>/<date-or-run>/REPORT.md`、`logs/`、`scripts/`、fixture manifest、环境/revision 信息；命令输出中不得含秘密。阶段报告必须列出范围边界、fixture、真实依赖地址/容器名、测试数据规模、失败分母、原始日志路径和未测项。

共同夹具在阶段验收前由真实服务生成并冻结 ID/计数/校验和：

- 可重复 seed 的普通用户、多平台用户、好友/黑名单、单聊/群聊（普通群与 500 成员群）、群主/管理员/普通成员、禁言用户、已撤回/已删除/已销毁消息样本。
- 多消息类型/发送选项样本：文本、图片、语音、视频、文件、@、合并、卡片、位置、自定义、Typing、引用、高级、Markdown、不触发/仅在线、回应修饰/删除、Stream 和业务通知；媒体对象进入真实 MinIO。
- 多设备/多平台在线连接（目标 500 个在线设备）、离线/后台设备、真实推送令牌/凭据（可用时）。
- 搜索语料、消息历史长尾、已撤回/已删除/用户清除/保留策略样本、文件引用与对账边界样本。
- 用户、房间、成员、消息、关系、群、文件引用、Outbox、搜索/索引和通知任务的计数基线；不得使用内存数组或假数据。

## 3. 逐 capability 验收骨架

### 3.1 `im-identity`

任务 4.1 已冻结：[Identity 契约](im-identity-contract.md)、[Identity 详细验收计划](im-identity-acceptance-plan.md)。下方为本 capability 的验收摘要；具体用例、真实依赖/fixture、权限负向、并发/故障、性能和证据路径以详细计划和 OpenSpec 冻结链接为准。Identity 4.2-4.10 已按各自任务实现并有阶段证据；4.9 与 4.10 执行状态见下；相关 UI/Electron 最终验收仍待，IDN-PERF/IDN-FAIL 完整矩阵仍与 12.3/12.4 共担，本摘要不代表整个 capability 通过。

必测：真实注册/登录/刷新/登出、多端会话、本人/管理强制下线、令牌和 WS 票据失效；公开资料与扩展资料、按权限查询/账户检查/分页检索；全局接收选项、客户端配置、用户命令；在线状态查询/订阅/断线重连；通知账号管理等级与普通用户自升拒绝；资料变更跨服务/多端收敛。

真实依赖与场景：Identity PostgreSQL、Redis 会话/租约、Realtime Gateway A/B、NATS Core 提示、真实 v5 WS、打包 Electron；至少双设备、并发登录/登出、撤销后的请求/建连、跨用户越权、资料更新失败无半写。具体调用量、并发档和 P50/P95/P99 由阶段计划冻结，至少达到 [项目验收标准](acceptance-standard.md) 的公开/核心接口基准。

证据：真实数据库迁移/回填/约束、账号/会话/资料/设置接口、WS 订阅、失败/权限负向、Electron 页面与 IPC 证据；所有测试名、命令和日志路径写入阶段报告。

**4.9 执行状态（2026-12-19）**：`/v1/sync` v5 新增 `profile`、`user_commands`、`client_configs` 本人页段，token 继续唯一 v5 并增加对应游标/完成位；profile 复用 `/internal/v1/users/batch`，命令/客户端配置通过新增 Collaboration-only 内部 keyset 分页接口读取，不跨库访问 Identity。隔离 136 栈上：Identity 内部接口/权限边界新用例 **1/1**、Collaboration `sync_v5_integration` **7/7**（双设备 profile/命令/配置与 HTTP 完全一致、limit=1 分页、旧 token 重连更新、跨设备/非同步 token 拒绝、缺失用户 fail-closed、stale upper reset_required）、真实 Identity 不可达分页失败/恢复用例 **1/1**、真实双 Gateway 多设备 E2E 通过（含登出后分页 401 无 token），既有命令/客户端配置回归及 Collaboration/Identity unit **70/70、19/19** 通过。无新迁移。边界：4.10/11.11/11.15 最终端到端与 UI 未执行；2.4/2.5 已收口最终组合（见 任务 2.4/2.5 REPORT）。详见 任务 4.9 REPORT。

**4.10 执行状态（2026-12-19）**：隔离 142 栈上完成 Identity 真实端到端/负向/身份撤销/资料泄漏收口：`auth_integration` **31/31**、Identity lib **19/19**；新增真实 Gateway 安全 E2E（A 对 B 的 7 条跨用户/管理路径全部 403、B 私密数据不变且不进入 A 响应/公开资料、B 登出后 access token 401 且独立 Gateway WS 关闭 4401、A 的 HTTP/WebSocket 保持、11 个容器日志敏感值 0 命中；任务 4.10 REPORT）。边界：IDN-PERF/IDN-FAIL 完整性能/故障矩阵仍与 12.3/12.4 共担、本轮未宣称通过；相关 UI 最终验收未执行。

### 3.2 `im-relationships`

任务 5.1 已冻结：[关系链契约](im-relationships-contract.md)、[关系链详细验收计划](im-relationships-acceptance-plan.md)。下方为 capability 摘要；具体端点/字段/权限/状态机/迁移计划、真实依赖/fixture、用例和证据门槛以详细文档为准，不代表任何行为已执行或通过。关系链 5.2-5.8 已有实现/验收证据；6.9 已提供 `/v1/sync` v5 token 与关系片段载体，5.7 真实 Gateway 双设备/节点切换/失败/撤销验收已完成；批量导入依赖 Identity 平台管理员内部校验；REL-PERF-03/2MiB 规模、UI/Electron 与最终独立验收仍待后续。

必测：好友申请收/发/指定/计数/接受/拒绝/取消与反向申请；好友列表、指定好友、ID、`isFriend`、全量与增量；私有备注、解除好友、批量导入/更新；黑名单分页/指定/全量/增量及原子关系语义；既有好友门禁和隐私不反显；多端同步失败不假空。

真实依赖与场景：Collaboration PostgreSQL（真实约束/锁/并发）、Identity 资料查询/v5、真实 Redis 序号用于消息/单聊门禁、真实 Electron；并发接受/拒绝/取消、拉黑/解除与申请/好友操作并发、部分非法批量、撤销会话后拒绝、重启/重试后集合一致。阶段计划冻结调用量/并发/P99 与数据规模。

证据：迁移/约束、接口契约、并发/权限负向、同步/多端、真实 Electron 联系人流程和数据库计数；不能以旧 G2 自测替代。

### 3.3 `im-groups`

任务 6.1 已冻结 [群组契约](im-groups-contract.md) 与 [群组验收计划](im-groups-acceptance-plan.md)；任务 6.2 的迁移 0010 已实现并经真实 PostgreSQL 迁移/回填/无外键/权限验证（见 6.2 证据）；任务 6.3 的群创建/资料查询/修改/扩展策略/HTTP 群列表过滤与真实 Files 群头像创建已实现并经真实 PostgreSQL/Identity/Files 集成测试（见 6.3 证据）；任务 6.4 的入群申请/接受/拒绝/查询/计数、任务 6.5 的成员读面/增量/资料/群摘要、任务 6.6 的邀请/角色/生命周期、任务 6.7 的禁言/公告/策略及群内成员加好友、任务 6.8 的成员快照/ACL/群资料版本及 Push 权限收敛、任务 6.9 的唯一最终 `/v1/sync` v5 群/成员/申请集合、group IDs/group changes、任务 6.10 的真实群端到端与任务 6.11 的群权限/隐私/并发负向测试已实现并经隔离真实 PostgreSQL/Identity/Redis/NATS/Files/MinIO/Gateway/消息/推送集成测试（见 6.4 证据、6.5 证据、6.6 证据、6.7 证据、6.8 证据、6.9 证据、6.10 证据、6.11 证据，live 容器因 WSLService 重启停止，未重启 live）；11.6 尚未实现或验收，以下为整体阶段要求，具体用例/数据/证据以群组验收计划为准。

必测：创建/群资料扩展/策略、入群申请审批与计数、成员/角色（owner/admin/member）、邀请/踢出/退出/转让/解散、个人/全员禁言、公告/通知、全量与增量群/成员查询、群摘要和资料刷新；成员/角色变化对消息读写、推送、会话/离线通知的影响；好友门禁保持与越权拒绝。

真实依赖与场景：真实 Collaboration PG/Redis/NATS、Realtime Push/Gateway/Notifications、Files/MinIO（群头像/文件）、Identity 资料、打包 Electron；含 500 成员群、并发申请/处理/角色/禁言/转让/解散、成员被移除后的旧快照 fail-closed、重入 epoch、版本落后/快照失败；阶段计划冻结调用量、并发、P99 与现有 fixture 计数。

证据：迁移、权限矩阵、接口/并发/隐私负向、真实群端到端、成员变化后的推送/读取、同步和数据库对账；无新外键。

### 3.4 `im-conversations`

必测：按用户会话列表/排序/置顶/全部/指定/owner conversation/全量与增量；会话设置（接收选项、附加信息、私聊标记、扩展、保留/销毁、min/maxSeq、群 @、隐藏等）；已读/未读/最大序号边界及多端单调；清除会话消息、隐藏/删除会话、批量更新与恢复显示；不通知/置顶/离线推送候选；保留/销毁清理对历史/搜索/推送一致；越权和失败不假空。

任务 7.1 已冻结 [会话契约](im-conversations-contract.md) 与 [会话验收计划](im-conversations-acceptance-plan.md)（18 个公开/内部端点、6 Requirement/16 Scenario 及 CONV-* 用例计划）；7.2 已实现 0011 会话迁移并通过真实 PostgreSQL/备份恢复验证；7.3 已实现会话读面（列表/排序/全量/IDs/增量/owner/update-all）并通过真实多设备与回归测试；7.4 已实现 PATCH 会话设置、字段/范围/本人/权限/版本冲突、并发/多端收敛，并删除旧 pin 路由、迁移 Web/Main 客户端白名单；7.5 已实现读目标 all/sequence/messages、read-state、Redis 当前序号上界/未读/版本/并发/失败与旧 read 路由删除、Web/Main 已读调用迁移；7.6 已实现单会话 clear、隐藏/恢复、clear-all、batch 部分结果/DB 回滚与并发边界；7.7 已完成保留/销毁清理并通过真实依赖自测，7.8 已完成内部偏好读取并通过真实依赖自测（见下），7.9 已完成会话权威同步并通过真实依赖与双 Gateway 自测（见下），契约/计划的覆盖检查不等于整体运行测试通过。最终会话权威入口/字段以该契约为准；`/v1/rooms` 的成员会话字段仍是过渡只读投影，不构成写权威。任务 8.1 已冻结 [消息契约](im-messages-contract.md) 与 [消息验收计划](im-messages-acceptance-plan.md)（内容类型注册表、11 键 Options/强制覆盖、端点/错误码、搜索/流式与 8 capability 映射）；8.5 已实现 `GET /v1/rooms/{room_id}/messages/max-seq` 与 `POST /v1/messages/by-seq`，并复用 7.5 已读目标/read-state，通过真实 max-seq/by-seq/多设备/群消息已读/清除下界与成员边界测试；8.4 已实现发送结果查询与服务端时间（真实读面/权限集成测试 2/2，真实 server+worker 进程 accepted→persisted→room_seq_conflict failed E2E 1/1；见 任务 8.4 REPORT）；8.11 已实现 Stream 初始规范信封校验、主链创建/持久化、幂等/权限一致（真实 server+msgtransfer+msgpersist E2E 1/1、Collaboration unit 55/55；见 任务 8.11 REPORT）；8.12 已实现 Stream HTTP 追加/读取、Redis 状态、活动 deadline 与真实并发/重启恢复（真实 server E2E 1/1、unit 60/60；见 任务 8.12 REPORT）；8.14 已实现 Stream 终态任务、PostgreSQL 最终信封/版本/变更日志/搜索任务、`completed` 读取与 worker 重试，并通过真实 PG/Redis/NATS 容器停机协调测试（正常 E2E 1/1、故障协调 1/1、8.12 回归 1/1、unit 62/62；见 任务 8.14 REPORT）；8.13 已实现 v5 流式在线 `stream.chunk`/`stream.completed`、Realtime Push/Gateway 严格校验与真实双 Gateway 多客户端断线 HTTP 恢复（真实 server/workers/Push/双 Gateway + PostgreSQL/Redis/NATS/Identity；见 任务 8.13 REPORT）；8.8 已实现消息搜索投影队列/Worker、重试状态、重建工具与迁移 0012 回填（真实 PG 迁移/worker 重启/重试/重建/计数证据见 任务 8.8 REPORT）；8.9 已实现 `POST /v1/messages/search` 查询 API、字段校验、连接权威消息的权限/清除/撤回/黑名单过滤、稳定游标分页与 `search_unavailable`（真实 server/Identity/PostgreSQL/搜索 worker E2E 1/1，unit 70/70；见 任务 8.9 REPORT）；8.16 已完成消息选项到 Push/会话/Notifications 传播及目标过滤（见 任务 8.16 REPORT）；8.2-8.3、8.6-8.7、8.17-8.18 的消息内容/批量/业务通知/删除/搜索性能/多客户端/完整矩阵尚未完成，消息主链与部分 3.x 证据不替代这些实现验收；9.1 已冻结 [通知契约](im-notifications-contract.md) 与 [通知验收计划](im-notifications-acceptance-plan.md)（独立 Notifications 边界/迁移计划、离线意图流/ACL/owner、令牌/角标、权限复核链、真实供应商/重试/DLQ/重放）；9.2 已实现 Notifications scaffold、独立数据库/角色、真实 PG/NATS 启动与迁移（见 任务 9.2 REPORT）；9.3 已实现离线意图流/分片 consumer、NATS ACL/ownership、Redis 分片所有权和 setup/readiness（见 任务 9.3 REPORT）；9.4 已实现 Realtime Push 持久离线意图生产、确定性幂等键、失败重试/DLQ/原始事件重放（见 任务 9.4 REPORT）；9.5 已实现 Notifications worker 离线意图消费、任务/幂等/调用前复核与 DLQ（见 任务 9.5 REPORT）；9.6 已实现 Notifications push token/角标公开 API、Identity 会话批量接口与 worker 会话复核（见 任务 9.6 REPORT）；9.7 已实现 FCM/GeTui/JPush HTTP 适配器、启用 provider 配置校验、响应分类、token 字符集校验与启用 provider 新任务过滤（见 任务 9.7 REPORT；真实供应商成功路径缺凭据时 blocked）；9.8 已实现 provider 任务派发/attempt/lease/退避重试/终态/DLQ/受信重放与可观察统计（见 任务 9.8 REPORT；真实供应商错误/真机结果仍 blocked，9.8 E2E 使用本地 JPush 协议 stub）；9.9 已通过真实故障 E2E 验证 provider 不可用/retry_wait 积压时消息接受、room_seq、持久化与在线 Push 仍独立通过（见 任务 9.9 REPORT；真实供应商/真机仍 blocked）；9.10 因环境无真实 FCM/GeTui/JPush 凭据与目标设备，按任务允许的 blocked 路径记录（不是真实送达通过；见 任务 9.10 REPORT）；9.11 已完成 Notifications 配置/密钥模板、NATS setup 幂等、健康/运维手册与重启恢复验证（任务范围；见 任务 9.11 REPORT；全仓 workspace check 受并发无关 realtime 改动影响未完成）。10.1 已冻结 [对象/文件契约](im-object-files-contract.md) 与 [对象验收计划](im-object-files-acceptance-plan.md)；10.2 已实现 [0003 上传会话迁移](../../syncwave-rust/services/files/migrations/0003_object_upload_sessions.sql) 并通过真实 PostgreSQL 迁移/schema/备份恢复验证（隔离库 files=104140、file_references=3426 保持，迁移 1→3、列 26→41、索引 6→10、FK=0；migration_contract 3/3、schema_contract 1/1，见 任务 10.2 REPORT）；10.3 已实现对象 API（part-limit/part-size、multipart initiate/sign/complete 与上传状态/取消、form initiate/complete、access-url 与 302 redirect），使用真实 MinIO 与 Files 的 SigV4 预签名/控制面，并通过真实 Identity/PostgreSQL/MinIO HTTP 路由、对象集成测试 7/7、HTTP E2E 1/1 与既有 upload 回归 2/2 验证（见 任务 10.3 REPORT）；10.4 已实现过期上传会话/孤儿对象清理、真实 Files/MinIO/Identity 对象访问授权与 URL 有效期、真实 Identity 会话撤销拒绝，以及真实 Collaboration 消息/成员移除/撤回后的 grant 拒绝与 Files access-url/redirect（Files session cleanup 2/2、授权 2/2、授权 HTTP 1/1、Collaboration 对象授权 1/1；见 任务 10.4 REPORT）；消息用户删除/清除/物理删除/销毁接口尚未实现，其对象拒绝场景未验证；10.5 已实现消息 `image`/`voice`/`video`/`file` 附件接入 Files 引用与主链读穿/确认/释放（真实 Identity/PostgreSQL/Redis/NATS/Files/MinIO + 真实 msgtransfer/msgpersist/outbox/Files worker 分阶段 E2E，Files unit 30/30、Collaboration unit 54/54、Files 附件 reserve 集成 1/1；见 任务 10.5 REPORT）；10.6 已在全新隔离 PostgreSQL/Collaboration-Files 数据库与空 NATS 流上完成 Files 全量回归（unit 30/30、integration 32/32）以及当前 Collaboration 房间头像、Sticker 来源、文件消息真实回归（当前头像用例 2/2、object grant 1/1、真实 worker Outbox E2E 2/2；旧同步 ACK 套件未作为当前通过证据，见 任务 10.6 REPORT）；10.7 已以宿主机协调器真实停止/启动隔离 MinIO 容器，验证写入前可用、停机期间 multipart/form complete/content/abort 503 且无伪造 ready、过期会话 GC deferred，重启后取消/完成/过期清理/真实 multipart 清理恢复，9 个未授权/未认证请求全部被拒且 `unauthorized_successes=0`，并通过 object upload/authorization/session cleanup/GC 等定向 Files 回归（见 任务 10.7 REPORT）；完整 OBJ-FAULT-01 的 PostgreSQL/worker 崩溃、超时/5xx 与性能/并发/EXPLAIN、最终独立验收仍未完成。11.1 已冻结 [客户端契约](im-client-contract.md) 与 [客户端验收计划](im-client-acceptance-plan.md)（唯一 SPA/路由/页面/消息注册表/媒体权限/通知/同步/无障碍/安全/真实打包；11.2/11.5/11.9/11.12/11.16 已有真实打包 Electron 证据，11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 尚未完成）。

**7.7 执行状态（2026-12-19）**：真实 PostgreSQL `collaboration-conversation-retention` Worker 已实现并通过隔离 134 栈自测：`conversation_retention_e2e` **2/2**（真实到期/策略关闭开启/重启/幂等/其他与删除成员隔离/真实 TCP 连接故障后重试）、`conversation_read_integration` 新用例 **1/1**（会话视图/历史/搜索/文件授权/push-eligibility 对开启策略用户一致，其他成员不受影响）、Collaboration unit **70/70**。无新迁移/公开 API；不包含主动用户删除/物理删除或全局物理回收；详见 任务 7.7 REPORT。

**7.8 执行状态（2026-12-19）**：已完成 Conversation 内部服务读取端点 `pinned-ids`、`not-notify-ids` 与 `offline-push-candidates`（Realtime internal service token；响应形状、1..1000 唯一输入校验、active 房间/成员与 `recv_msg_opt` 过滤）。真实隔离 133 栈上当前工作树 `conversation_read_integration::conversation_preference_read_paths_are_real` **1/1**（42.64s）覆盖真实 PATCH 设置变更、成员移除后 active 集合变化、用户/匿名 token 拒绝、请求校验，以及当前 `push-eligibility` 对 `recv_msg_opt=1/2` 返回 `recv_opt_blocked`、恢复 0 后解除该偏好阻断；全局接收设置与最终 worker/供应商前复核仍由 9.5 的真实路径负责，Push 尚未把候选端点作为前置过滤。详见 任务 7.8 REPORT。

**7.9 执行状态（2026-12-19）**：`/internal/v1/sync` 新增 `conversations` 权威页段（ConversationView 同源、`room_id` 分页、包含 hidden、token 继续 v5），room control 仅房间事件，`conversation.changed` 由既有 `/v1/conversations/changes` 增量读取。隔离 135 栈上：`sync_v5_integration` **6/6**（新双设备/分页/应用重建/事件分区/篡改 token/Redis 缺失 fail-closed 后恢复）、`conversation_read_integration` 保留与读面两个定向用例（真实 retention Worker 后 sync==HTTP，并回归搜索/文件授权/push-eligibility）、`pin_integration` **4/4**、Collaboration unit **70/70**、任务文件 Rustfmt/check 通过；真实双 Gateway E2E（A1/A2、隐藏变更后重连、缺 Bearer 401、篡改 token 400）通过。无新迁移/新增公开端点；现有 `/v1/sync` v5 响应扩展 `conversations` 页段；Web/Electron 会话 UI 消费与真实 Notifications worker/provider 不在本任务执行范围。详见 任务 7.9 REPORT。

**8.10 执行状态（2026-12-19）**：搜索性能预算、折叠 1/2/3-gram 的不可变 GIN 索引（迁移 0013）、12 个真实 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`、真实 1/5/10 并发共 7,200 次查询（1/5/10 每层 2,400）和真实投影/索引重建时延已经执行并通过自测；实测每层整体 P95/P99 最高 57.741/67.462ms（门槛 80/100ms），重建 342,106ms（门槛 600,000ms）、REINDEX 12,768ms（门槛 60,000ms），详见 任务 8.10 REPORT。该执行不包含 8.17 的 1/5/10 分钟、500 成员/50 发送者持续矩阵，也不替代最终独立验收；用户删除/物理删除/销毁/保留过期仍归 8.6/8.7。

**8.15 执行状态（2026-12-19）**：真实双 Gateway/多客户端 Stream 端到端矩阵已完成：在全新 116 栈（13 迁移）上，4 个真实 WS 客户端（2 用户×2 设备）通过真实 `collaboration-server`、msgtransfer/msgpersist、stream-terminal、realtime-push、双 Gateway、真实 PostgreSQL/Redis/NATS/Identity/Files 覆盖创建/初始推送、3 个 chunk、A2 断线后跨 Gateway 重连与 HTTP 补齐、end/终态 worker/完成帧、双用户历史、双 Gateway `/v1/sync`、终态后真实搜索 Worker/API，并对 chunk 与完成帧做逐客户端恰一次断言。结果：消息流 E2E **1/1**（10.71s），8.14 终态回归 **1/1**（8.90s）、8.12 状态回归 **1/1**（9.42s）、8.9 搜索 API 回归 **1/1**（12.89s）、Collaboration unit **69/69**、Realtime unit **85/85**；目标消息最终 version=2、目标终态任务 0、目标搜索文档 1、搜索任务 0。post-test 另有 1 个非目标终态任务，来自随后运行的 8.12 状态回归的 `state-one-*` 夹具（目标消息终态任务为 0；未清理该回归夹具）。只完成 8.15 的流式多客户端/历史/同步/搜索验证；8.2/8.3/8.6/8.7、8.17 长窗口/500 成员/50 发送者矩阵、11.x 客户端 UI 与最终独立验收仍未完成。详见 任务 8.15 REPORT。

**9.2 执行状态（2026-12-19）**：全新 117 PostgreSQL 17.11/NATS 2.11.17 栈上已建立 `syncwave_notifications` 独立库、`syncwave_notifications_runtime`/`syncwave_notifications_migrator` 角色、六表 `0001` 迁移、`notifications-server`/`notifications-migrate` 和平台 `Service::Notifications` 配置；`/health/ready` 真实包含 required `postgres`/`nats`/`notifications_schema`。迁移/角色/约束测试 **2/2**、真实 PG/NATS 就绪与 NATS/PG 不可用启动失败测试 **3/3**、平台配置规则 **10/10**；workspace check、两 crate Clippy、任务文件 Rustfmt 通过；新 118 PG 上 `postgres-init.sql` + `provision-p1-roles.sh` 两次幂等并成功应用 `notifications-migrate`。`services/notifications` 已包含环境/角色示例，deploy/compose 初始化与角色补齐已增加 notifications 数据库/角色（未应用到 live 卷）。本任务未实现 NATS 流/consumer/ACL/ownership、Push 离线意图、Notifications 权限复核/消费、真实供应商、token/角标 API、重试/DLQ/重放或 provider 配置；`NTF-START-01` 的 9.2 部分已验证，完整场景仍待 9.3/9.7/9.8。未重启或切换 live，未触碰 `social-it` 或用户数据。详见 任务 9.2 REPORT。

**9.3 执行状态（2026-12-19）**：全新 119 PostgreSQL 17.11/NATS 2.11.17/Redis 7.4.11 栈上由 `nats_p1_setup` 创建 `SYNCWAVE_NOTIFICATION_INTENTS`/`SYNCWAVE_NOTIFICATION_DLQ` 与 16 个 `notification-intent-<shard>` durable consumer；`nats.conf` 冻结 `notifications`/`realtime-push`/setup ACL，`docker-compose.dev.yml` 增加 Notifications NATS/Redis 用户环境。`notifications-worker` 以 Redis token-CAS 所有权键持有分片；`/health/ready` 增加 required `notifications_nats_setup`/`notifications_redis`。单元 **4/4**、`migration_contract` **2/2**、`nats_infrastructure_e2e` **1/1**、`startup_integration` **4/4**、`worker_ownership_e2e` **1/1**、平台 `rules` **10/10**；workspace check/Clippy/Rustfmt 通过，setup 重跑幂等。意图生产/消费、权限复核、provider、token/角标 API 和重试/DLQ 仍待 9.4-9.11。未重启或切换 live，未触碰 `social-it` 或用户数据。详见 任务 9.3 REPORT。

**9.4 执行状态（2026-12-19）**：全新 120 PostgreSQL 17.11/NATS 2.11.17/Redis 7.4.11 栈上，真实 Identity/Collaboration、真实 `realtime-gateway` 与 production `realtime-push` 循环运行 [push_offline_intent_e2e](../../syncwave-rust/services/realtime/tests/push_offline_intent_e2e.rs) **1/1**，覆盖无在线目标仍发布 intent、真实 iOS 前台平台抑制、重复 `message.created` 仅存一个 target intent、`is_offline_push=false` 无 intent、发送者排除、字段/平台/序号/ACL 版本正确、无敏感内容；临时禁用 intent subject 时真实发布失败经重试后进入 message DLQ（`notification_intent_publish_failed`），恢复后从 DLQ 原始事件重放成功。现有 `push_ephemeral_gateway_e2e` **1/1** 回归、Realtime 单元 **91/91**。`NTF-INTENT-01` 的 9.4 意图层已验证，任务层去重与 `NTF-TARGET-01` 的 global/会话接收偏好、黑名单/移除/7.8 候选预过滤未实现，仍由 9.5/7.8/8.16 完成；不能把本状态当作完整 Notifications 验收。详见 任务 9.4 REPORT。

**9.5 执行状态（2026-12-19）**：全新 121 栈（PostgreSQL 17.11、NATS 2.11.17、Redis 7.4.11；Identity 迁移 3、Collaboration 13、Notifications 2）上，真实 `notifications-worker` 二进制消费真实意图流，并连接真实 Identity/Collaboration/Realtime Gateway 与真实 `collaboration-msgtransfer`/`msgpersist` 运行 [intent_processing_e2e](../../syncwave-rust/services/notifications/tests/intent_processing_e2e.rs) **1/1**（40.78s）：accepted-but-pending 消息恢复、重复 intent 不增任务、worker 优雅停/重启、真实 token 失效/无 token、成员移除/群解散/黑名单/recv/清除/隐藏/撤回、真实前台/后台租约、畸形 intent DB+NATS DLQ、依赖失败保持 received、超时 DLQ，以及三个内部接口正向/负向授权和响应形状；最终 `notification_attempts=0`、16 intents（processed 13/no_target 1/failed 2）、27 tasks（pending 11/skipped 16）、3 条 DLQ（invalid 1/timeout 2）、NATS intent stream 为空。回归：Notifications unit **11/11**、`migration_contract` **2/2**、`startup_integration` **4/4**、`nats_infrastructure_e2e` **1/1**、`worker_ownership_e2e` **1/1**、Identity/Collaboration/Realtime unit **19/19、70/70、93/93**；最终 driver exit 0，workspace check、四包 Clippy（保留未修改 Collaboration 的既有 warning）和任务文件 Rustfmt 通过；OpenSpec **76/126**（task_id=85 done=true）。`NTF-INTENT-01` 的“可去重任务/不重复通知”任务层和 `NTF-TARGET-01/02` 的已实现当前事实部分已验证；7.7 保留销毁、8.6 用户删除/销毁、7.8 候选读取、8.16 选项传播、Identity session status、provider 真机/重试和最终独立验收仍未实现/未执行。测试用真实 Notifications SQL fixture 写入/撤销 push token（9.6 API 未实现）并直接按冻结信封发布真实 JetStream intent（9.4 production Push 另有归档证据）；完整 Identity `auth_integration` 未重跑，9.4 历史 E2E env 未补新必填 Gateway token，相关未运行项不列为通过。详见 任务 9.5 REPORT。

**9.6 执行状态（2026-12-19）**：全新隔离 122 栈（PostgreSQL 17.11/NATS 2.11.17/Redis 7.4.11；Identity/Collaboration/Notifications 迁移 3/13/2；真实 Identity/Collaboration/Realtime Gateway、production `notifications-server` 与 `notifications-worker`）上 [push_token_badge_e2e](../../syncwave-rust/services/notifications/tests/push_token_badge_e2e.rs) **1/1**（25.07s）：真实公开 API 的 token 注册/幂等/轮换/删除、跨用户/会话冲突、旧注销会话重绑、provider/platform/启用校验、query/未知字段注入拒绝、伪造 header 不改变认证归属、角标多设备与边界、真实 Identity logout 后 worker 会话失效、Identity 批量状态依赖失败 fail-closed 和 token 轮换后新任务；Identity `auth_integration` **29/29**（54.63s，含 force-logout、refresh 过期、全部 caller 负向、1000 项合法/1001 项拒绝与 256KiB 路由限制），9.5 `intent_processing_e2e` 回归 **1/1**（40.43s，真实 WS v5 前后台）；Notifications unit **16/16**、`migration_contract` **2/2**、`startup_integration` **4/4**、`nats_infrastructure_e2e` **1/1**、`worker_ownership_e2e` **1/1**、Identity/Collaboration/Realtime unit **19/19、70/70、93/93**；最终 driver exit 0，workspace check、四包 Clippy、任务文件 Rustfmt 通过（Notifications/Identity 无 warning，未修改 Collaboration 既有 warning 保留）。运行态 18 intents（processed 14/no_target 1/failed 2/received 1）、29 tasks（pending 12/skipped 17）、`notification_attempts=0`、3 条 DLQ、24 push_tokens（active 15/invalid 2/revoked 7）、active 重复会话 0、4 个 badge 状态均在范围内、NATS intent stream 空。`NTF-TOKEN-01/02`、`NTF-SESSION-01` 的公开 API/会话复核与旧会话重绑已验证；`NTF-TOKEN-03` 的会话撤销/轮换子集已验证，供应商 `invalid_token` 结果和历史 attempts 留给 9.7/9.8；`NTF-BADGE-01` 的 API/多设备/边界已验证（unread/read-state 由 Notifications 无 Collaboration 访问路径的结构隔离保证，未构造未读前后对照），`NTF-BACKGROUND-01` 经 9.5 回归覆盖。provider 注册侧启用已实现，但真实凭据/适配器、禁用 provider 旧 token 任务、重试/DLQ 重放、真机与独立验收仍未完成。OpenSpec **77/126**（remaining 49，task_id=86 done=true）。详见 任务 9.6 REPORT。

**9.7 执行状态（2026-12-19）**：全新隔离 123 栈（PostgreSQL 17.11/NATS 2.11.17/Redis 7.4.11；迁移 3/13/2；真实 Identity/Collaboration/Realtime Gateway、production notifications-server/worker 与 9.5/9.6 回归）上实现并自测 FCM/GeTui/JPush 真实 HTTP 适配器、启用 provider 配置校验、响应分类、token 可打印 ASCII 校验、禁用 provider 的新任务过滤，并补齐 server/worker 启动配置与 FCM 凭据文件/auth URL、GeTui/JPush/iOS 配置示例。验证：Notifications unit **31/31**（含 17 个 provider 配置/JWT/请求/分类测试）、`startup_integration` **5/5**（启用 provider 缺配置启动失败、有效配置 ready）、`push_token_badge_e2e` **1/1**（25.51s；真实 server/worker，启用全部 provider + worker 仅 FCM，禁用 provider 新 intent 不产生 task）、9.5 `intent_processing_e2e` **1/1**（40.90s）、Identity `auth_integration` **29/29**（54.63s）、`migration_contract` **2/2**、`nats_infrastructure_e2e` **1/1**（23.02s）、`worker_ownership_e2e` **1/1**（3.55s）、Identity/Collaboration/Realtime unit **19/19、70/70、93/93**；workspace check、四包 Clippy（仅未修改 Collaboration 既有 warning）与任务文件 Rustfmt 通过；最终 driver exit 0。运行态 19 intents（processed 14/no_target 2/failed 2/received 1）、29 tasks（pending 12/skipped 17）、`notification_attempts=0`、3 DLQ、24 push_tokens（active 15/invalid 2/revoked 7）、4 badge 状态、NATS intent stream 空。**blocked**：环境未配置 FCM/GeTui/JPush 真实凭据，也没有真机目标；真实供应商 HTTP 成功/真实响应分类/真机结果未执行，未用 dummy/mock 代替（provider-real-state.log）；9.7 的 worker 仍不调用 provider、不写 `notification_attempts`，任务 lease/attempts/retry/终态/DLQ replay、provider 返回 invalid_token 的最终 DB 处理及已有旧任务跳过/重放归 9.8；9.9-9.11 与最终独立验收仍未执行。OpenSpec **78/126**（remaining 48，task_id=87 done=true）。详见 任务 9.7 REPORT。

**9.9 执行状态（2026-12-19）**：全新隔离 125 栈（PostgreSQL 17.11/NATS 2.11.17/Redis 7.4.11；Identity/Collaboration/Notifications 迁移 3/13/2；真实 Identity/Collaboration/Realtime Gateway、真实 `collaboration-msgtransfer`/`msgpersist`、production `realtime-push` 与 `notifications-worker`）上执行 [provider_outage_decoupling_e2e](../../syncwave-rust/services/notifications/tests/provider_outage_decoupling_e2e.rs) **1/1**（8.88s）；三条真实消息 API 均 accepted 且不暴露 room_seq、PostgreSQL 持久化 room_seq=1,2,3、在线接收者经真实 Gateway v5 WebSocket 收到全部 `message.created`；离线目标先产生 `retryable/provider_unavailable` 且任务进入 `retry_wait`（attempts=1、无成功 attempt），后续两条消息在该故障和积压存在时仍成功完成接受、持久化和在线 Push；最终三条 jpush 任务均为 `retry_wait`。回归 Notifications unit **34/34**、Identity auth **29/29**（49.70s）、9.5 E2E **1/1**（40.67s）、9.6 E2E **1/1**（24.82s）、9.8 E2E **1/1**（39.29s）、`migration_contract` **2/2**、`startup_integration` **5/5**、`nats_infrastructure_e2e` **1/1**、`worker_ownership_e2e` **1/1**、Identity/Collaboration/Realtime unit **19/19、70/70、93/93**，workspace check、changed-crates Clippy、任务文件 Rustfmt 通过，driver exit 0。运行态 messages=27（9.9 的 3 条 `task-9.9` 消息且 room_seq=1,2,3）、35 intents、42 tasks（3 条 jpush retry_wait）、17 attempts（9.9 新增 3 条 provider_unavailable）、7 DLQ、NATS intent stream 为空。验证 `NTF-FAIL-01` 的 provider 故障/积压子集和 `NTF-PROV-02` 的消息主链不阻塞子集；未覆盖 Identity/Collaboration/Realtime 其他依赖故障组合，未验证真实供应商/真机结果，9.10/9.11 未执行。真实 FCM/GeTui/JPush 凭据/设备仍 blocked（provider-real-state.log）。OpenSpec **80/126**（remaining 46，task_id=89 done=true）。详见 任务 9.9 REPORT。

**9.10 执行状态（2026-12-19）**：任务 9.10 按环境 blocked 路径记录。`provider_real_inputs_configured=false`（无 FCM credentials file/auth URL、GeTui 或 JPush 凭据）；Windows 宿主 `adb devices` 无连接设备、无可用 iOS 设备工具，未提供真实 token/设备客户端。未产生真实供应商 HTTP 请求/响应或设备结果，未用 9.8 本地 JPush 协议 stub 或 9.9 未监听端口故障注入替代；9.7/9.8/9.9 证据保持各自范围，不构成 9.10 真实送达通过。未修改 production 代码/迁移、未启动服务栈；`NTF-PROV-01/03` 与真实 `NTF-PROV-02` 响应分类/设备结果仍 blocked；提供真实凭据与设备后须重新执行真实请求/响应/设备验收。OpenSpec **81/126**（remaining 45，task_id=90 done=true）。详见 任务 9.10 REPORT。

**9.11 执行状态（2026-12-19）**：全新隔离 126 栈（PostgreSQL 17.11/NATS 2.11.17/Redis 7.4.11；迁移 3/13/2；真实 Identity/Collaboration/Realtime Gateway、production Notifications binaries）上完成发布前运维收口：新增 [Notifications 健康/运维手册](im-notifications-runbook.md)，更新 server/worker/ops/migrate/development env 模板的 secret 注入说明与 runbook 指针；新增 [nats_setup_idempotency_e2e](../../syncwave-rust/services/notifications/tests/nats_setup_idempotency_e2e.rs) 真实重跑 `nats_p1_setup` 两次并验证 16 个通知 consumer/stream/ACL 配置保持。验证：Notifications unit **34/34**、`migration_contract` **2/2**、`startup_integration` **5/5**、`nats_infrastructure_e2e` **1/1**（23.02s）、`nats_setup_idempotency_e2e` **1/1**（0.16s）、`worker_ownership_e2e` **1/1**（3.51s）、9.5 E2E **1/1**（40.33s）、9.6 E2E **1/1**（25.08s）、9.8 E2E **1/1**（39.92s）、`ops stats` 与 Notifications-scope check/Clippy/Rustfmt 通过；覆盖 SIGTERM/SIGKILL ownership 恢复、worker 停/重启后 received/pending 继续处理、killed worker lease unknown/新 worker 重领。`NTF-START-01` 的真实启动/就绪与重启恢复、`NTF-NATS-01` 的 NATS setup/ACL/consumer 验证在本轮范围内通过；没有测试 broker 停机期间 live worker 自动重连，未修改 production 代码/迁移/NATS setup 代码/ACL。真实 FCM/GeTui/JPush 凭据/真机按 9.10 **blocked**。全量 driver 首次运行在 Notifications 测试与 `ops stats` 通过后，因并发无关的 `syncwave-realtime/src/push_redis.rs` 变更而在 workspace-wide check 失败（本任务未改该文件，失败日志与范围说明保留在 任务 9.11 REPORT）；全仓检查需在共享工作树收敛后重跑。OpenSpec **82/126**（remaining 44，task_id=91 done=true）。详见 任务 9.11 REPORT。

真实依赖与场景：Collaboration PG 的 `room_members` 迁移/约束/回填、Redis 当前序号、Realtime Push/Gateway/Notifications、消息主链未持久化读穿、真实搜索/文件/Electron；阶段计划覆盖双设备、断线重连、保存/删除并发、清除边界、保留定时任务重启、500 成员群场景、真实调用/并发/P99。

证据：迁移/回填、设置/集合/已读/边界接口、清理任务/重启、跨服务通知联动、同步与 Electron 会话 UI 全链路。

### 3.5 `im-messages`

必测：消息选项允许集合/服务端重算/处置分类；全部内容类型与发送元数据；简单/批量/业务通知、发送结果/服务端时间；历史/序号/已读；撤回/删除/清除/物理删除/用户全部清除；搜索投影/索引/权限/删除排除/重建；Stream 创建/追加/读取/结束/终态持久化和超时恢复；离线推送信息到 Push/Notifications；幂等/冲突/ACK 丢失/顺序/分片/崩溃恢复。

真实依赖与场景：真实 PostgreSQL、Redis、NATS JetStream、Realtime Gateway A/B、Notifications/供应商（真实凭据可用时）、Files/MinIO、Identity、打包 Electron；覆盖 500 成员群、50 发送者持续 10 分钟、全部类型/选项矩阵、搜索语料和 EXPLAIN、流式并发/乱序/断线/重启、物理删除/墓碑/读穿、过期销毁、消息主链故障矩阵。定量门槛在 2.x/3.x/8.x/12.x 阶段计划中冻结，至少满足现有消息主链验收与项目标准。

证据：消息事件/持久化/读穿/搜索/流式/删除/通知的真实端到端；索引重建/EXPLAIN/P50/P95/P99/成功率/资源；旧版本断言按当前最终契约更新或删除并在最终契约重跑；无正文/秘密日志。

### 3.6 `im-notifications`

必测：设备推送令牌注册/更新/删除与登出/撤销失效；前后台状态、角标、全局/会话接收/不通知策略；在线/离线目标选择不重复；真实 FCM/GeTui/JPush 等基线供应商适配/配置/响应分类/无效令牌/重试/终态/DLQ；权限撤销/被移除/拉黑/撤回/删除后的迟到任务 fail-closed；与消息接受/序号/在线 Push/无数据库阻塞的解耦；Notifications 服务重启恢复。

真实依赖与场景：Notifications 独立 PG/迁移/runtime 角色、真实 NATS 离线意图流/ACL/consumer、Realtime Push/Gateway/Redis、身份/会话内部查询、真实供应商凭据和目标设备（若可用）；缺少凭据/设备时的项标 blocked。阶段计划冻结供应商测试清单、调用量/并发/吞吐/重试窗口及故障注入次数。

证据：真实供应商请求/响应（秘密脱敏）、任务/尝试/终态数据、重启/重复/故障、核心消息链不受影响、后台/角标/偏好测试及查询计数；不得使用 mock 或假送达。

### 3.7 `im-object-files`

必测：分片/表单上传初始化、分片限制、签名、完成、访问 URL、对象重定向；真实 MinIO；上传会话/分片持久化、缺片/重复完成/重启恢复；授权/URL 有效期/成员移除/撤回/删除/销毁后拒绝；孤儿/过期/取消清理；图片/语音/视频/文件附件与主链读穿、Files 引用确认/释放/对账；既有 Files/头像/Sticker 回归。

真实依赖与场景：Files PG/MinIO、消息主链 PG/Redis、Identity/Collaboration、Realtime/Notifications（通知引用）、真实 Electron 媒体上传/预览；阶段计划覆盖分片大小边界、并发/取消/过期/故障、上传会话重启、未授权访问为零、文件引用和现有数据不回归。

证据：迁移/约束、上传/访问/清理接口、真实 MinIO 故障、文件引用对账、Electron 上传与预览流程；不得将对象内容写入消息表。

### 3.8 `im-client`

必测：真实唯一最终 WS 与 `/v1/sync` 连接/当前契约校验/重连/多设备；资料/设置/在线状态；联系人/申请/黑名单；群申请/成员/角色/禁言/公告；会话设置/搜索/删除；全部消息类型/媒体/引用/位置/卡片/合并/自定义/业务通知与 Stream；撤回/删除/清除/搜索/已读/待发阶段；通知/角标/后台状态设置与 Electron 集成；未知类型降级；加载/错误/空态、键盘/焦点/ARIA/对比度/reduced-motion/响应式；大群/长历史性能；真实打包 Windows Electron 安全边界/IPC。

真实依赖与场景：真实打包 Electron 连接真实后端/Redis/NATS/MinIO/Notifications 与真实媒体权限（无麦克风/摄像头时相关项 blocked）、真实多设备/双 Gateway、断线重连/游标过期/ACK 丢失/索引延迟/通知权限拒绝；阶段计划覆盖全部用户可见 capability、性能、无障碍与真实 UI E2E。

证据：打包产物哈希/来源、Electron 窗口与流程日志、截屏、协议/同步/重连、错误/空态、无障碍/键盘、真实后端数据和 IPC/安全边界；禁止 mock 页面作为最终证据。

**任务 11.2 执行状态（2026-12-19）：** 当前打包 Electron 在全新隔离 128 栈通过 19 个 E2E 文件/25 个测试（其中 18 个文件/24 个用例为真实后端，1 个本地协议 fixture）；类型检查通过、Web 单测 123/123。覆盖 WS v5、`/v1/sync` v5、`message.accepted`/`send-status` 与 TanStack Query 正式缓存合并；完整 11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 的 UI/无障碍/性能/最终验收仍待完成。证据见 任务 11.2 报告；OpenSpec 进度 84/126（task_id=100 done=true）。

**任务 11.9 执行状态（2026-12-19）**：隔离 143 栈 + 当前工作树打包 Electron（Electron 45.7.0，打包/临时 ACL 副本哈希一致）上 5 个 E2E 文件/8 个测试通过：同用户双设备的已读/未读真实收敛（新测试，A2 不刷新通过 v5 sync 收敛）、双 Gateway 未读/已读、待发/延迟 ACK/IndexedDB/协作中断、断线重连和 100 次真实丢 ACK 同键恢复；真实 read-state 的 `max_seq`/`last_read_seq`/`unread_count` 与持久 `room_seq` 校对；Web typecheck exit 0、单元 123/123。证据见 任务 11.9 报告。无生产源码/迁移/package.json 变更；11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 的剩余 UI/无障碍/性能与最终独立验收仍未完成。
**任务 11.16 执行状态（2026-12-19）**：参考 Web/Electron 旧 v3 测试入口重命名为 `realtime-v5.e2e.mjs`，包脚本与当前 README 命令同步更新；删除 4 个无当前引用的 v3 协议夹具；搜索旧协议版本/token/入口/夹具为 0 匹配。当前工作树重新打包 Electron 后，协议测试 **8/8**、真实打包 Electron 协议 E2E **1/1**，隔离 144 真实后端 E2E **1/1**；Web 单测 **123/123**。无生产运行时/协议逻辑变化；`legacyUuid` 最终 ID 负向断言和文档化的头像预览按当前契约保留。证据见 任务 11.16 报告。剩余 11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 及 12.x 最终阶段未完成。

**任务 11.12 执行状态（2026-12-20）**：孤立 `syncwave-presence-ui` 栈（Identity/Collaboration/双 Gateway/消息 Worker；PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17；端口 41501-41504；Identity 3/Collaboration 21/Notifications 3 迁移）上，当前工作树打包 Electron 45.7.0（普通 ACL 副本）运行 `chat-presence.e2e.mjs` **1/1**。真实 B 的 iOS(Gateway A)/Android(Gateway B) 双连接使联系人资料卡显示 `在线 · Android、iOS`；Identity 定向 logout 撤销 iOS 会话后（约 19.9s）只显示 Android；断开 Android 显示 `离线`；群信息 Sheet 中 B 在线、C 离线；Gateway A 停机/恢复期间 UI 显示 `状态不可用`，重连后重新订阅并恢复，B iOS 重连后恢复双平台。新增 WS v5 presence 严格解析、Main 窄 IPC、连接级瞬时状态和 UI；Web typecheck exit 0、Web 单测 **132/132**。不启动 Files/MinIO/Social/Notifications server；群信息宽屏侧栏分支未单独重跑。证据见 任务 11.12 报告。剩余 11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 及 12.x 最终阶段未完成。

**任务 11.5 执行状态（2026-12-20）**：隔离 `syncwave-contacts-ui` 栈（Identity/Collaboration/双 Gateway/消息 Worker；PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17；端口 41601-41604；Identity 3/Collaboration 21/Notifications 3 迁移）上，当前工作树打包 Electron 45.7.0（普通 ACL 副本，exe/asar 哈希与工作区一致）运行既有 `chat-contacts.e2e.mjs` **1/1**（35.4s）与新 `chat-contacts-batch.e2e.mjs` **1/1**（23.6s）。既有套件覆盖申请、单条备注、解除好友/恢复、拉黑隐私与黑名单；新套件真实观察到空态、实际“新的朋友，1 条待处理申请”、精确用户名查询/未找到错误、键盘操作与焦点恢复、加载态、两行更新成功、部分成功与真实好友关系变化行错误、390px 无横向溢出及对话框对比度通过。Main 新增精确 `PATCH /v1/contacts` allowlist 与 1..100 唯一 SnowflakeId、0..60 Unicode 字符的 body 校验；renderer 新增 API/结果校验和标题栏批量备注 Dialog，写后等待新的完整 v5 `contacts` 轮次确认，不写第二关系缓存。Web typecheck exit 0、Web 单测 **135/135**、定向 ESLint exit 0、Rust 构建通过、`pnpm pack:dir` exit 0。证据见 任务 11.5 报告。剩余 11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 及 12.x 最终阶段未完成。
**任务 2.4/2.5 执行状态（2026-12-19）**：唯一最终 `/v1/sync` v5 的最终页段与组合 token 已按 2.4/2.5 收口，最终页段为 `control`/`rooms`/`conversations`/`profile`/`user_commands`/`client_configs`/`groups`/`group_members`/`group_join_requests`/`contacts`/`friend_requests`/`blocks`/`sticker_favorites`；通知接收设置由 `profile.global_recv_msg_opt` 与 `conversations.recv_msg_opt` 承载，搜索索引/推送令牌不经 sync 全量枚举；token 仍是唯一 v5，不读取 v1-v4 分支。隔离 137 栈上 `sync_v5_integration` **8/8**（含新增全最终页段双设备/limit=1/旧 token 重放复合用例与既有失败、重放、重启恢复用例）、真实 Identity 分页失败/恢复 **1/1**、真实双 Gateway 13 页段 E2E 通过、会话增量读取回归 **1/1**，Collaboration unit **70/70**、check/Rustfmt 通过；生产同步代码/Web token 校验的 v1-v4 前缀检索无命中。无新生产代码/迁移。边界：Web/Electron 对新页段的完整消费与 UI 仍归 11.7/11.11；真实 Files/MinIO 贴纸生产链本轮未重跑，复合用例使用真实 PG 贴纸收藏行覆盖 sync 读取；不替代最终独立验收。详见 任务 2.4/2.5 REPORT。

**任务 12.9 执行状态（2026-12-19）**：新增 [配置、秘密与运行手册](im-operations-runbook.md)，覆盖当前服务/Worker/迁移/NATS setup 的配置与秘密管理、首次启动与停止顺序、健康/重试/DLQ 和故障定位；补齐 `development.env.example` 的 Social 必需键并新增 `nats-setup.env.example`，README 必需环境清单改为 32 个 compose 必需键。真实隔离 139 栈（PostgreSQL 17.11/Redis 7.4.11/NATS 2.11.17；Identity 3/Collaboration 15/Notifications 3 迁移）启动 Identity、Collaboration、双 Realtime Gateway、Notifications server/worker、消息 Worker；39701-39705 的 `/health/ready` 与 `/metrics` 均 200，Notifications worker 持有 16/16 分片，优雅停止并清理。`docker compose ... config --quiet`、配置覆盖审计、secret scan（含 README/env 模板）通过。边界：Files/Social 与真实 provider 未在启动演练中运行；真实 FCM/GeTui/JPush 仍为 9.10 blocked；不是生产部署或最终独立验收。详见 任务 12.9 REPORT。

**任务 12.7 执行状态（2026-12-20）**：在隔离的真实 PostgreSQL 17.11 源/恢复双集群上完成当前最终 schema 迁移/恢复演练：Identity 3（6 表）、Collaboration 21（25 表；versions 1-18、20-22）、Files 5（5 表）、Notifications 3（7 表）、Social 1（8 表）均以 migrator 角色从空库应用成功，重复/恢复后重跑均为 no-op；五库 FK=0、UUID 列=0，runtime/migrator 均无 superuser/createdb/createrole/replication，跨服务 CONNECT 授权=0，runtime DDL 探针拒绝、migrator 允许并事务回滚。聚合 migration_contract **17/17** 与 schema_contract **5/5** 通过；初始 schema suite 因 Files 过期期望缺少 `files_duration_positive` 失败（cargo exit 101），修正后通过；同批最终化更新 Collaboration/Files 过期迁移/表数期望与搜索 E2E ignored 说明，未削弱断言。真实五库备份/恢复到第二集群的迁移版本/checksum、行计数、列、owner、表级/列级授权六类指纹全部一致，恢复后 migrator 全部 no-op；真实 `message_search_worker_e2e` **1/1**（`rebuild_enqueued=7`、`tasks=0`、`document_count=5`）且独立 rebuild+worker 收敛。本轮仅启动两个 PostgreSQL 与短暂真实搜索 Worker，未启动其他服务/Electron，未连接 live/开发库；不定义也不宣称旧版本兼容、旧数据回填或 down migration，回滚路径为备份恢复。证据见 任务 12.7 REPORT。剩余 8.17-8.18、11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15、12.2-12.6、12.8、12.10-12.12 仍未完成。

**任务 8.16 执行状态（2026-12-19）**：新增真实依赖 E2E（任务 8.16 REPORT）。隔离 140 栈上真实 HTTP 发送/Identity/Collaboration/两 Gateway/`msgtransfer`/`msgpersist`/outbox/`realtime-push`/Notifications server+worker/PostgreSQL/Redis/NATS 验证：默认消息 `message.created`（11 键全 true）、持久化/未读/历史、Notifications fanout targets=1 与 target B intent/task 各 1，`offline_push_info` 到达 intent 且 badge 不进入 payload；`not_offline_push` 仍持久化/未读并产生 `message.created`，但无 offline fanout；`online_only` 仅 `message.ephemeral`、不持久化/不增加未读、无通知；B/C 均注册 active JPush token，C 因 `recv_msg_opt=1` 被排除，D 在线无 token、A 为发送者。JPush 适配器为真实启用但目标 URL 不可达，provider 真实送达不宣称；完整 8.2/8.18 内容类型/选项矩阵、UI、性能与故障矩阵仍待。

## 4. 横切验收套件

- **唯一最终协议与同步**：唯一最终 WS 子协议/帧/version 校验、`/v1/sync` 当前最终 token/分页/组合游标/恢复、真实双 Gateway/多设备/断线重连；旧版本测试/证据只作档案，不保留兼容/拒绝/迁移分支。帧/字段/错误契约见 [WS v5 协议契约](im-ws-v5-protocol-contract.md)；任务 2.3 已完成 WS v5 客户端发送 metadata/平台及消息/撤回/仅在线帧接入的真实双 Gateway 证据（流式/在线状态帧由 8.13/8.15 与 4.7 的既有真实证据覆盖），见 任务 2.3 报告；任务 2.4/2.5 已完成唯一最终 `/v1/sync` v5 token/组合游标和全部最终权威页段的真实依赖收口（报告见 任务 2.4/2.5 报告）；任务 2.6 已完成参考 Web/Electron 与 Gateway 协议解析器最终化（报告见 任务 2.6 报告）；任务 2.7 已完成协议/同步测试与验收计划旧版本断言清理，并在真实隔离 131 栈复跑发送接受/序号/持久化/推送/`/v1/sync` v5 证据（报告见 任务 2.7 报告）；最终独立验收/UI 等仍待后续任务。
- **权限与隐私**：身份/群角色/会话/消息/搜索/通知/对象的授权矩阵、黑名单不反显、好友门禁、撤销会话、token/票据、跨用户/跨服务内部 caller、对象 URL、供应商秘密。
- **并发与幂等**：好友/群/会话/消息/搜索/流式/通知/上传的真实并发操作、重复/冲突/重试/乱序、无半写/重复/越权；既有消息主链故障语义在 v5/新类型下重跑。
- **故障与恢复**：PostgreSQL、Redis（AOF/序号键）、NATS、MinIO、Identity、Gateway A/B、Push、Notifications、搜索/流式 worker 的重启/断连/故障注入/DLQ/重放；覆盖至少 10 次故障、1/5/10 并发档；有效数据按保留范围不丢不重，fail-closed 不越权。
- **性能/容量/索引**：1/5/10 并发档、真实 1/5/10 分钟窗口、500 成员群、500 在线设备、50 发送者持续 10 分钟、搜索语料重建/EXPLAIN/索引大小、流式与离线供应商吞吐、Files/通知延迟；阶段计划冻结定量 P50/P95/P99、成功率、吞吐和资源门槛。
- **迁移/备份/回滚**：任务 1.3/12.7 的真实备份/恢复、无外键、migrator/runtime 权限、当前最终 schema/数据验证、搜索索引重建、唯一最终契约不可混跑和回滚边界；不定义旧数据回填/旧版本迁移。
- **观测与运维**：结构化指标/健康/就绪/低基数日志、DLQ/重放/恢复 runbook、无正文/秘密泄漏、真实故障演练可见；按 [观测/运维任务](../../openspec/changes/im-core-capabilities/tasks.md) 12.5 验证。平台级配置/秘密、启动/停止、健康与重试/DLQ 操作入口见 [im-operations-runbook.md](im-operations-runbook.md)；任务 12.9 已完成真实启动/优雅停止演练，但不使用该演练替代 12.5 的故障/告警演练。

## 5. 验收程序与结论

1. 每个能力/阶段先冻结详细验收计划与 fixture，再由实现者自测；自测报告不等同最终验收。
2. 最终由未参与实现的新独立 Agent 按本计划冻结版执行，结合真实依赖、打包 Electron、故障/性能/安全证据给出 `passed` / `failed` / `blocked`；不得自我签最终通过，不得用其他通过项抵消失败或未获批的 blocked。
3. 证据绑定最终工作树/revision、环境、构建产物、fixture、命令/退出码、观察窗口；版本/环境变化影响到的证据必须重跑。
4. 在本计划未扩展并冻结前，本文件仅证明验收骨架已建立，不证明任何 capability 通过。Phase 0 任务 1.3 已完成当前基线与迁移前备份/恢复演练（见 BASELINE-BACKUP），任务 12.7 已于 2026-12-20 完成当前最终 schema 的隔离迁移/恢复演练（见本计划 §4 与 任务 12.7 REPORT）；最终独立验收仍由 12.11 承担；历史旧消息链/旧版本证据只作档案，不等于当前最终契约证据。
5. 交付时仅提交审核材料与未提交工作树；不执行提交、推送、归档或生产部署。

## 6. 任务 12.1：capability 验收计划审计（2026-12-19）

八类 capability 的详细验收计划已按当前 spec/契约完成审计；**44 个 Requirement、133 个 Scenario** 均有计划覆盖，八份计划均保留 Apply 前冻结记录。审计同时确认每份计划中的阶段门槛/入口/退出、capability 内故障/失败/恢复规则、并发/规模/性能预算、blocked 规则及证据路径；跨服务故障矩阵统一由 §4 与任务 12.3 执行。本轮不修改八份计划内容，不替代 capability 实现、真实依赖执行或最终独立验收。完整审计、Requirement/Scenario 对照、等价分组与自定义用例 ID 的人工核对说明见 任务 12.1 REPORT 与 自动审计日志；OpenSpec 进度 **83/126**（task_id=115）。

- `im-identity`：[验收计划](im-identity-acceptance-plan.md)（4.1 冻结；6/17）。§1 执行门槛；§4.9 安全负向、§4.10 故障/恢复、§4.11 并发/SQL；§1/§5 blocked/证据。
- `im-relationships`：[验收计划](im-relationships-acceptance-plan.md)（5.1 冻结；5/14）。§1 门禁；§2.1/§4.7 故障/并发/安全；§2.2 调用量/预算；§1/§6 blocked/证据。
- `im-groups`：[验收计划](im-groups-acceptance-plan.md)（6.1 冻结；6/17）。§1 当前基线、§3 6.2-6.11 任务用例、§4 真实依赖/并发/预算/证据；跨服务故障由总体验收 §4/12.3 补充。
- `im-conversations`：[验收计划](im-conversations-acceptance-plan.md)（7.1 冻结；6/16）。§2 前置/§6 退出；CONV-FAIL-01、CONV-DESTROY-01；CONV-PERF-01；§1/§5/§6 blocked/证据。
- `im-messages`：[验收计划](im-messages-acceptance-plan.md)（8.1 冻结；7/25）。§1/§4 规则/退出；MSG-FAIL-01、MSG-PERF-01/02；§1/§4 blocked/证据。
- `im-notifications`：[验收计划](im-notifications-acceptance-plan.md)（9.1 冻结；5/16）。§1 依赖/并发/预算；§3.5/§4 任务/DLQ/故障/退出；§1/§4 blocked/证据。
- `im-object-files`：[验收计划](im-object-files-acceptance-plan.md)（10.1 冻结；4/11）。§1/§4 规则/退出；OBJ-FAULT-01；§1/§4 并发/预算/blocked/证据。
- `im-client`：[验收计划](im-client-acceptance-plan.md)（11.1 冻结；5/17）。§1/§4 规则/退出；CLI-SYNC/SEND/STREAM/PERF；§1/§4 blocked/证据；CLI-PERF-01 的数值阈值按计划留待 11.14/总体验收冻结，当前未冒称完成。
