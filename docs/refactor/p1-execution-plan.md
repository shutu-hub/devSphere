# 同频（Syncwave）P1 分阶段具体执行计划

日期：2026-12-15；工作分支：`refactor`；状态：S1已通过独立验收；2026-12-16用户确认下一目标为P1完整核心闭环（S2–S7，含真实聊天桌面页），并选择先建立P1核心表；详细目标与验收见 [P1核心验收计划](../engineering/p1-core-acceptance-plan.md)。S1.5 `p1-backend-foundation` 已实现并完成真实PG自测，证据见 [P1-F证据](../engineering/evidence/p1/P1-F/20261216-s1/REPORT.md)；S2 `p1-identity-auth` 后端、内部 caller/票据合同与真实 Electron auth 页面已实现并自测，证据见 [S2证据](../engineering/evidence/p1/S2/20261216-s1/REPORT.md)；S3 `p1-collaboration-message` 真实房间/成员/消息/已读与 Outbox 源事件已实现并自测，证据见 [S3证据](../engineering/evidence/p1/S3/20261216-s1/REPORT.md)；S4 `p1-realtime-delivery` 真实 Outbox Worker、JetStream、单 Router、双 Gateway、租约/会话撤销/协议/故障与预算已实现并自测，证据见 [S4证据](../engineering/evidence/p1/S4/20261216-s1/REPORT.md)；S5 `p1-sync-recovery` 真实 sync BFF/内部分页、history/after_change、早期撤回、message.updated 路由与独立校准已实现并自测，证据见 [S5证据](../engineering/evidence/p1/S5/20261216-s1/REPORT.md)；S6 React 聊天页已实现并完成真实 Electron E2E 自测，证据见 [S6证据](../engineering/evidence/p1/S6/20261216-s1/REPORT.md)；S7 尚未执行，且 ID 基线变更后必须在 BIGINT 基线上重新验收。

上一轮已编制计划；本轮按用户请求实施S0/S1并加入Electron/微信式原创现代UI，见 [桌面合同](../engineering/desktop-ui-design-contract.md)。不展开S2–S7，不提交/归档/发布。

**2026-12-16 ID 基线更新：** 按用户要求执行 `bigint-snowflake-ids`，目标系统所有业务/协议资源 ID 统一为 BIGINT Sonyflake（`sonyflake = 0.5.1`）的十进制字符串，旧 UUID 数据、token、游标、Outbox/JetStream 事件按授权不再兼容并已重建；S1–S6 的 UUID 证据仅作历史，S7 必须在新的 BIGINT 基线上重新验收，G2 尚未 Apply 且以本变更为前置。实现者自测摘要与阻塞项见 [ID 基线证据](../engineering/evidence/bigint-snowflake-ids/20261216-apply/REPORT.md)；独立复核结论为 `blocked`，见 [独立复核记录](../engineering/evidence/bigint-snowflake-ids/20261216-apply/INDEPENDENT-ACCEPTANCE.md)。

依据：[P1 核心消息设计](core-message-skeleton-design.md)、[生产架构](production_architecture.md)、[技术基线](technical_architecture.md)、[完整范围](complete-im-system-scope.md)。
约束：[开发规范](../engineering/development-standards.md)、[验收标准](../engineering/acceptance-standard.md)、[精炼设计提示词](../engineering/lean-design-prompt.md)、[Agent 指南](../../AGENTS.md)。

## 1. 执行原则与阶段追踪

- 正常路径：可信身份 → 权限/规则 → SQL/必要本地事务 → 权威结果；普通查询、写入、已读一次执行。
- 恢复旁路：首次、重连、缺口、过期及独立轻量校准；正常 WS 直接 merge，不逐消息 HTTP 同步。
- 不预建空框架：真实职责出现才建 contracts/clients、业务表、Worker、Router bin；不建通用 Retry/Sync/UnitOfWork 引擎。
- 每阶段先冻结当前切片合同与验收计划，再取得新的明确 Apply 授权；阶段退出不自动授权下一阶段。
- 本计划的建议路径是未来产物位置，不表示文件或代码当前存在；后续 change 名仅候选，不现在批量创建。
- 当前独立 change 为 `p1-project-skeleton`；由主审使用 CLI 创建 proposal/design/specs/tasks 四类工件并校验。
- 阶段追踪使用 S0–S7，实际 tasks、场景和证据沿用编号；每项记录 owner、依赖、阻塞、最新 attempt。

| 编号 | 阶段 | 可交付边界 | 后续 change 候选 |
|---|---|---|---|
| S0 | 环境与当前切片合同 | 事实清单、前置缺口、当前 change 冻结 | 当前 change 的入口任务 |
| S1 | 工程骨架 | 健康入口/真实依赖、Electron内React桌面壳与Windows预览打包 | `p1-project-skeleton`（已完成独立验收） |
| S1.5 | 核心后端地基 | 服务目录/入口骨架、P1核心表、迁移/runtime角色、迁移执行入口 | `p1-backend-foundation` |
| S2 | Identity | 注册/登录/refresh/会话/一次性票据与真实 auth 页面 | `p1-identity-auth` |
| S3 | Collaboration HTTP | 房间/成员/消息/已读及原子事务 | `p1-collaboration-message` |
| S4 | 在线链路 | Outbox → JetStream → 单 Router → Gateway → WS | `p1-realtime-delivery` |
| S5 | 恢复合同 | 控制目录 sync、房间 after_change、早期撤回 | `p1-sync-recovery` |
| S6 | React 聊天 | rooms/chat、pending、merge、重连及真实页面 | `p1-react-chat` |
| S7 | 独立 P1 验收 | 整链故障矩阵、容量采样、独立结论 | `p1-core-acceptance` |

## 2. 全局验收方法、预算与证据模板

- 每阶段顺序：最小可执行规则失败 baseline → 实现 → 不同合法 fixture/参数/事件序列复验 → 真实集成/契约/E2E。
- baseline 要证明关键断言能失败，保留输入和退出码；环境不可用记 blocked，不用 mock green 冒充真实 baseline。
- 普通拒绝、权限、冲突、永久错误均 `noRetry`；超时/断连/取消的未知结果不假报确定失败，不盲目重发。
- 所有正式失败、超时、取消、重试保留分母；setup、预热、mock 不计正式调用，最终成功不覆盖早期失败。
- 公开业务每接口至少 20 次正式真实调用；核心功能以至少 100 次真实复验规划，适用核心性能每 1/5/10 档至少 1000 有效样本为起点。
- exact fixture、workload、deadline、轮次、数据档、合法安全等价方案在各阶段 Apply 前按风险冻结，不在此虚构 SLO。
- 样本量不等于容量；按接口/场景/档位报告 E/N、B/M、G/S、有效样本及全部尝试、P50/P95/P99、吞吐、错误和资源。
- 真实 PostgreSQL 证明事务/锁/约束；真实 Redis/NATS 证明连接与传输。规则 mock 只控制局部分支，不替代真实链路。
- 每阶段退出必须完成该阶段必需项且有有效证据；已发现失败不能被通过项抵消，未满足先决不能用假实现绕过。
- 最终结论仅 `passed / failed / blocked`，不预写结果；未参与实现的新独立 Agent 签署最终报告，实现者不得代签。

统一证据记录（每个 Sx 场景/attempt 都填，不含真实秘密）：

```text
stage/scenario/attempt/owner/independent_reviewer:
revision: commit + working-tree diff fingerprint + contract/plan version
environment: OS/toolchain/dependency versions, topology, ports, config fingerprint
fixture: seed, accounts/devices/rooms, scale, initialization/reset, fault injection
commands/exits: registered command, cwd, full exit code, key stdout/stderr/raw artifact
assertions: expected/actual, authoritative rows via independent connection, side-effect counts
window: start/end, observation/recovery window, timeout/cancel/unfinished states
budgets: per-interface attempts, E/N B/M G/S, 1/5/10 samples, latency/resource/SQL
conclusion: passed | failed | blocked; evidence paths, limitations, invalidation/retest
```

证据候选目录为 `docs/engineering/evidence/p1/Sx/<attempt>/`；实现或环境变化使相关旧证据失效，必须重跑。
建成后候选命令可含 `cargo build/test/clippy`、`pnpm build/test`、`docker compose ...`；须先由实际工程 README 注册精确工作目录、参数与依赖，当前不宣称可运行。

## S0. 环境事实与当前切片合同

**入口依赖**：本计划及权威规范已读；主审负责当前 change 工件，业务 Apply 尚未授权。
**具体任务**：
- S0-01 核对工作目录、branch、工作区差异与已有 change，保护遗留 Java/Vue 和他人未提交文件。
- S0-02 记录当前探查：`Get-Command` 未在 PATH 发现 cargo/rustc/docker；node v24.24.0、pnpm 10.10.0，git/openspec 可用。
- S0-03 “未在 PATH”不证明未安装；工具链安装/配置、Docker daemon 与镜像获取留给新的明确 Apply 范围，不现在安装。
- S0-04 当前分支为 refactor；目标 `syncwave-*` glob 未发现文件，不能把目录设计当现有工程。
- S0-05 冻结 S1 服务 dependencies、健康/探针协议、端口与资源、配置来源、UI shell Surface、测试和失败预算。
- S0-06 将跨阶段未决项分配 owner：令牌/撤销窗口 S2；成员/未读/锁 S3；队列/事件保留 S4；游标/校准 S5。
**产物建议**：当前 change 四工件、先决清单及 [骨架专项验收计划](../engineering/p1-skeleton-acceptance-plan.md)（由主审新增）。
**非目标**：不冻结所有后续 schema，不创建后续 change，不安装依赖、不重命名或迁移遗留工程。
**验收场景**：规则审查区分事实/目标；命令探查保留原输出与失败；工件范围与专项计划一致且 OpenSpec 校验。
**退出条件**：当前切片无关键歧义，先决缺口/责任/授权范围清楚；文档审查可完成，不以缺工具阻塞本计划。
**blocked 因素**：新的工具安装授权、PATH/daemon/网络条件缺失将阻塞 S1 真实构建和依赖验证；不得以 mock 填绿。

## S1. 工程骨架（仅当前 `p1-project-skeleton`）

**入口依赖**：S0 合同、四工件和专项验收计划冻结；新的 Apply 授权；可用 Rust 工具链/Docker/包管理与隔离资源。
**具体任务**：
- S1-01 最小 Rust workspace 固定工具链/依赖锁；platform 只放当前配置、日志、统一错误/请求 ID、HTTP 生命周期与真实探针。
- S1-02 必要 testkit 只支撑真实 PG/Redis/NATS 启停、fixture 与证据；无业务 fixture 的租户/令牌模板不提前建。
- S1-03 建 Identity API、Collaboration API、Realtime Gateway 三个 health 部署入口、配置示例、README、退出清理。
- S1-04 Compose 只启用 PG、Redis、NATS（JetStream 持久卷与认证）；明确每服务真实 dependencies 和最小权限凭据。
- S1-05 `/health/live` 无依赖返回200；ready按声明必需/可降级dependencies一次真实检查：必需失败503，可降级失败200/degraded且明确失败项。Identity PG必需/Redis可降级，Collaboration PG必需/NATS可降级，Realtime本阶段Redis/NATS必需、无PG；后续真实HTTP同步不能被broker故障绑死。
- S1-06 客户端级探针验证实际连接与权限；正常 probe 直接一次，不加 retry/任务链；不仅查端口、配置字符串或静态成功。
- S1-07 诊断用实际runtime role/infrastructure service credentials查询metadata，拒绝跨库/越权；不生成业务事实或使用管理员runtime。
- S1-08 fixture初始化独立database/角色；技术探针不写业务数据，真实业务迁移及其权限验证待S2/S3，不预建无职责迁移helper或空业务迁移。
- S1-09 Electron Main/Preload + React单SPA；三栏真实空态、窗口控制/技术状态、窄IPC/Node隔离/CSP、本地加载和Windowspreview，不造fake聊天。
- S1-10 README 注册构建、lint、测试、Compose、探针命令与清理；明确秘密不入源码/日志/前端产物。
**产物建议**：`syncwave-rust/{Cargo.toml,rust-toolchain.toml,crates/platform,crates/testkit,services/*/README.md,deploy/compose/}`、`syncwave-web/src/app/` 和状态页。
**非目标**：不建 contracts/clients 空 crate、Outbox/Router bin、业务 DTO/表/假 API、Files/Notifications/Social 空壳、auth/chat 假页面。
**规则验收**：先失败 baseline 检出静态 ready、依赖不足却 200、probe 自动 retry、错误吞掉与资源不释放；以不同合法配置复验。
**真实集成/契约**：真实依赖可用/停机/错误凭据/超时；live不受影响，ready按必需/可降级合同为200/503/degraded；检查metadata、一次调用和脱敏。
**真实入口/E2E**：三个进程启动/退出、真实Electron窗口/IPC请求与打包离线启动；960/1280/1440桌面尺寸、对比度≥4.5:1、键盘/焦点/reduced motion、安全拒绝/错误反馈，renderer开发视口另测。
**预算与退出**：health 每 endpoint ≥20 次真实检查是本专项计划预算，不证明业务能力；构建/探针/退出及专项必需项证据完整才退出。
**blocked 因素**：cargo/rustc/docker 未解析、daemon/镜像/依赖不可用、实际凭据或 UI 合同缺失；记录 blocked，不回退 mock green。

## S1.5 核心后端地基（`p1-backend-foundation`）

**入口依赖**：S1 最新有效证据；用户 2026-12-16 确认 P1 完整核心闭环并选择先建 P1 核心表；本阶段 change 及 [P1 核心验收计划](../engineering/p1-core-acceptance-plan.md) 冻结；用户在工件审查后给出新的明确 Apply 授权。
**具体任务**：
- S1.5-01 整理 Identity/Collaboration/Realtime 三个真实服务的库/二进制入口与目录职责（`server`，数据库服务另有 `migrate`；Realtime 无业务迁移）；Files/Notifications/Social 仅建立目录边界 README，不建空包/空二进制。
- S1.5-02 冻结并创建 P1 核心表：Identity 的 `users/user_credentials/devices/sessions`；Collaboration 的 `rooms/room_pairs/room_members/messages/room_events/user_control_events/user_sync_counters/outbox_events`；字段、约束、索引和所有权以 change design 为准。
- S1.5-03 建立独立 runtime/migrator 角色与最小授权：runtime 只能对所属库业务表 DML，不能 DDL、建角色、跨库或使用管理员；Realtime 无业务数据库/迁移凭据；已有的本地开发卷通过不删卷的角色补齐方式升级。
- S1.5-04 注册迁移执行入口和配置（服务 runtime 不自动 DDL、不把迁移凭据带入运行配置）；新增凭据不打印；Compose/初始化脚本/示例和 README 同步；禁止以 `down -v`、删卷或修改遗留库替代迁移。
- S1.5-05 注册真实 PG 迁移/约束/角色测试与失败 baseline：空库迁移、重复执行、每类关键约束故意失败、runtime DDL/跨库拒绝、服务健康回归；无业务假路由、无未注册测试。
- S1.5-06 补齐服务 README/所有权与模块边界说明、Compose/fixture/命令入口和本阶段证据；不修改前端、遗留 Java/Vue、既有 S1 健康合同或已验收证据。
**产物建议**：`syncwave-rust/services/{identity,collaboration,realtime}/{Cargo.toml,src,migrations,README.md}`、`crates/platform` 必要迁移/配置辅助、`deploy/compose` 与角色初始化/升级脚本、`tests` 迁移/约束夹具及阶段证据。
**非目标**：不实现注册/登录/房间/消息/成员/已读/WS/Outbox Worker/Router 或前端聊天；不创建 Files/Notifications/Social 表/服务；不建假 API、空业务表、无消费者 Inbox、通用重试/同步/事务引擎；不做生产部署、HA/容量或正式签名。
**规则验收**：先写迁移约束/角色断言与失败 baseline；不能用 mock 或跳过真实 PG；关键失败输入、迁移顺序和权限拒绝保留。
**真实集成/契约**：在隔离 PostgreSQL 上从空 schema 到最新迁移、重复执行无额外副作用；P1 表/约束/索引存在；runtime DDL/跨库/管理员拒绝；已有开发卷角色补齐不丢数据；服务入口构建并通过现有 S1 健康/退出合同。
**预算与退出**：所有 P1 关键约束至少真实负向验证一次、迁移正向/重复执行各验证；每个服务入口可构建启动；本阶段是后续 S2–S7 的数据/权限先决条件，不能把本阶段交付称作业务完成；最终 P1 独立验收在 S7。
**blocked 因素**：PG/迁移角色/凭据或真实迁移环境不可用；已有卷只允许安全角色补齐而无法在不删数据的前提下完成；P1 表语义存在关键未决；不得用清库/回退已发布迁移或不安全管理员 runtime 绕过。

本轮结果（2026-12-16）：P1-F 已实现并自测，真实 PG 空业务库→P1 表迁移、重复 no-op、runtime/migrator 分权、已有卷无损补齐、空卷 init、约束负向、故意失败断言、S1 健康/真实依赖/退出回归与未实现 `/v1` 404 均有证据，见 [P1-F REPORT](../engineering/evidence/p1/P1-F/20261216-s1/REPORT.md)。本阶段没有业务接口/Worker，最终 P1 独立验收仍在 S7。

## S2. Identity 真实身份与 auth 页面

**入口依赖**：S1.5 核心后端地基完成并验证；Identity 当前切片合同/验收计划及新的 Apply 授权；独立 PG database/API role/migration role、Redis。
**具体任务**：
- S2-01 冻结 ID/时间/错误码、密码处理、opaque access/refresh token、会话/设备模型、TTL、撤销发现与缓存窗口。
- S2-02 独立迁移 users/credentials/sessions/devices，refresh 只存哈希；真实注册、登录、me、轮换 refresh、logout。
- S2-03 refresh 已提交响应丢失按冻结安全合同重新认证或明确恢复，不默认旧 token 宽限重试。
- S2-04 Identity签发/验证短期一次性WS ticket，绑定用户/设备/会话、Redis原子消费与身份日志脱敏；Gateway的Origin、query/代理脱敏及真实升级失败清理在S4实现，S2只冻结双方票据合同。
- S2-05 内部 sessions/verify、ws-tickets/verify、受控 profiles/batch 定义 caller 允许列表与可信 AuthContext 来源。
- S2-06 真实 DTO/共享协议或内部调用出现才建 contracts/clients；服务凭证不授权任意 actor，不直连其他服务表。
- S2-07 冻结 auth Surface 后实现真实注册/登录/会话过期/退出页面，错误/未知/loading 与后端结果一致。
**产物建议**：`syncwave-rust/services/identity/{migrations,src,tests}/`、按需共享 crate、`syncwave-web/src/features/auth/`、auth 设计合同与专项证据。
**非目标**：OAuth/SSO/MFA、完整租户/审计平台、Identity Outbox/Worker、假用户列表与 fake 聊天。
**规则验收**：失败 baseline 覆盖 token/票据重用、假 uid、普通拒绝 noRetry、refresh 未知；不同账号/设备和合法参数复验。
**真实集成/契约**：真实 PG/Redis 验注册唯一/密码/哈希、会话撤销、refresh 竞争、TTL、票据并发一次消费、跨用户及内部伪造拒绝。
**E2E**：真实 auth 页面注册→登录→me→刷新→退出，错误凭据/依赖失败/过期状态；验证焦点、对比度、账号隔离与清理。
**退出条件**：身份接口预算及必要安全/清理场景完成，独立连接查会话终态；S3/S4 可使用真实认证合同。
**blocked 因素**：密码/TTL/撤销窗口/refresh 未知规则未定、凭据/数据库/Redis 或 auth Design Freeze 缺失。

本轮结果（2026-12-16）：S2 已实现并完成真实 PostgreSQL/Redis 自测；注册/登录/refresh/退出/资料/一次性 WS 票据/内部 caller 矩阵、真实会话撤销与并发矩阵、真实 auth 页面与 Main 内存 token 边界均有证据。未执行阶段独立验收，最终 P1 独立验收仍在 S7；S3–S7 尚未实现。

## S3. Collaboration 房间、成员、消息与已读 HTTP 事务

**入口依赖**：S2 可信身份与内部认证可用；Collaboration 独立 PG/迁移角色；当前切片合同、验收计划、新 Apply 授权。
**具体任务**：
- S3-01 冻结私聊成员对规则、群成员角色、禁言/踢人范围、重入 epoch、默认加入前不可见、精确未读或 has_unread。
- S3-02 迁移 rooms/members/messages/room_events/user_control_events/outbox_events 与索引/约束，API role 不可跨 Identity 库。
- S3-03 实现创建/列表/详情/成员分页/添加/移除、HTTP 发送/历史、用户级单调已读；成员条件写验证期望 epoch/版本。
- S3-04 同房间固定锁顺序：原键查原请求指纹/最小 ACK；新键才复验成员权限、分配 room_seq、写消息/日志/Outbox 后提交 ACK。
- S3-05 原请求身份及 ACK 不随编辑/撤回改变，唯一约束覆盖房间 seq 与 sender/client_msg_id；事务内不调用外部网络。
- S3-06 计数锁与日志同事务，不用 nextval 最大值当提交水位；普通消息不逐成员复制控制日志或写未读行。
- S3-07 内部发送/已读与 HTTP 复用同一业务操作；独立连接核对 ACK 对应已提交行和副作用次数。
**产物建议**：`syncwave-rust/services/collaboration/{migrations,src/application,src/adapters,tests}/`、API/SQL/锁合同与阶段证据。
**非目标**：此阶段不启动 Outbox Worker/Router，不复制实时领域逻辑、不建 Inbox 空表、通用幂等/已读任务引擎。
**规则验收**：失败 baseline 检出早 ACK、同键冲突、普通 GET/写/已读 retry、旧 epoch 移除和非单调已读；不同合法房间/发送序列复验。
**真实集成/契约**：PG 独立连接/并发事务验证唯一约束、回滚无半成品、锁顺序；发送与踢人/禁言竞争、身份撤销、新键拒绝与原键最小 ACK。
**真实入口/E2E**：真实 HTTP 从注册账号到建房→成员操作→发送→历史→已读；查消息/日志/Outbox 各一次、非成员历史和加入前正文拒绝。
**退出条件**：核心功能/公开接口预算、SQL EXPLAIN/实际执行/锁连接/增长档完成，S4 有真实事件源而不是仅 success 返回。
**blocked 因素**：成员/可见性/未读规则、锁与游标分配协议未冻，真实 PG/权限或可隔离竞争 fixture 缺失。

## S4. Outbox 与 Gateway/单 Router 真实在线链路

**入口依赖**：S3 原子消息/事件源及 S2 身份票据；真实 Redis/NATS；当前事件/队列/在途窗口合同、计划、新 Apply 授权。
**具体任务**：
- S4-01 此时才建 Collaboration outbox bin：租约/SKIP LOCKED、fencing、publish ack 后 published、有界退避与源事件保留。
- S4-02 冻结事件 envelope/schema/subject/Stream Limits/consumer/重试与 DLQ；JetStream 持久业务与 Core 节点瞬时 subject 隔离。
- S4-03 此时才建 Realtime router bin，P1 单 Router；版本化成员缓存 + Collaboration 快照回源，不建业务库/Inbox。
- S4-04 Router 按原 room_seq/epoch/floor 和 ACL 筛选目标，租约按节点聚合；版本不足/回源失败 fail-closed。
- S4-05 Gateway 消费票据、租约、心跳、HTTP/WS 共享业务操作；两个 Gateway 与多用户多 device 验证节点和连接代次。
- S4-06 writer 独占 socket，消息数/字节双限队列、写/空闲超时/关闭码；共享 Redis/NATS 客户端，不每连接订阅 broker。
- S4-07 Router 本轮路由尝试结束才 ACK，不等客户端送达；毒消息先持久失败/DLQ publish ack 后 ACK，转移失败保留原事件。
- S4-08 冻结撤销前在途范围/最大窗口，发现撤销清无权队列，新 ACL 排除已踢成员；不承诺追回网络已发字节。
**产物建议**：`services/collaboration/src/bin/outbox.rs`、`services/realtime/src/bin/router.rs`、WS/路由/租约适配、NATS 配置和故障证据。
**非目标**：多 Router projector/CAS、中央跨库 Worker、端到端 exactly-once、每帧远程鉴权、生产 HA。
**规则验收**：失败 baseline 检出提前 published/ACK、陈旧权限放行、无限队列/重投/订阅；不同消息尺寸/成员/节点序列复验。
**真实集成/契约**：Outbox publish 前后崩溃/lease 接管/fencing；JetStream 重投乱序/毒消息/DLQ 转移失败；Redis 冷缓存/失败，票据重用拒绝。
**E2E**：两 Gateway 单 Router 多 device 登录→WS 发送→PG 提交 ACK→在线正式事件；独立 PG 连接验证 ACK，区分 persisted/delivered/read。
**退出条件**：正常在线真实链路、权限/背压/清理与预算证据完整；故障后的数据库事实保留，最终恢复由 S5/S7 验证，不能先宣称已通过。
**blocked 因素**：NATS 权限/持久卷/保留/失败入口、在途与队列窗口未冻，真实多节点/故障注入条件缺失。

本轮结果（2026-12-16）：S4 已实现并完成真实 PostgreSQL/Redis/NATS 自测；Outbox 租约/fencing/发布 ack/退避/失败记录、JetStream 事件与 DLQ、单 Router 成员/ACL/租约路由、双 Gateway 票据/连接租约/协议/会话撤销/有界队列、真实故障注入与 1/5/10 预算均有证据，见 [S4 REPORT](../engineering/evidence/p1/S4/20261216-s1/REPORT.md)。未执行阶段独立验收，最终 P1 独立验收仍在 S7；S5–S7 尚未实现。Core NATS 瞬时丢失只证明 S4 事实保留/可观察边界，恢复由 S5/S7 验证。

## S5. 控制目录 sync 与房间 after_change 恢复

**入口依赖**：S3 持久日志、S4 事件/权限版本；恢复切片合同、验收计划、保留/校准窗口与新 Apply 授权。
**具体任务**：
- S5-01 总 opaque token 绑定用户/设备/会话/协议，仅用户控制水位；Realtime 认证转接 Collaboration，不预建假通知聚合。
- S5-02 主库固定控制 H，读 (old,H]；全部房间摘要 room_id keyset 分页，控制/目录各位置绑定 token，完成合并才保存 H。
- S5-03 不持跨 HTTP 页事务/不声称原子快照；epoch/同 epoch 版本合并，旧移除不清新重入、旧摘要不复活移除，单页缺席不删除。
- S5-04 房间 messages after_change 扫 room_events 固定 (L,U]，批量最新实体/tombstone；扫描位置决定 next/has_more，过滤空页仍可推进。
- S5-05 每页复验权限/epoch/floor，原消息 room_seq 控制历史可见性；初始空缓存历史与基线用短快照，合并成功才推进 cursor。
- S5-06 **早期撤回按现 spec 必须覆盖**：本 change 明确撤回写入口路径/方法、授权、消息版本/tombstone、同事务日志/Outbox 与事件范围，不悄悄跳过。
- S5-07 如编辑进入范围同样冻结写合同；原指纹/原 ACK 不变，验证 ACK 丢失后撤回/踢人原键确认与新键权限；不以无新消息隐藏旧变更。
- S5-08 reset_required/reset_scope、保留中途过期、partial failure 不假空；目录 dirty 与房间内容进度独立，不等全历史才提交 H。
- S5-09 为健康 WS 静默漏尾部冻结独立带抖动分批摘要校准间隔/陈旧窗口/扫描预算；缓冲条数/字节/持续时间及补拉并发有界。
**产物建议**：Collaboration sync/after_change/撤回操作、Realtime sync BFF、恢复 schema/规则测试和阶段证据；确切入口在本 change 登记。
**非目标**：每条 WS/普通查询自动 sync、多服务通用聚合、per-device 服务端投影、全账号正文镜像、无限热重试。
**规则验收**：失败 baseline 覆盖 H 提前提交、空页不推进、旧 epoch 覆盖、WS 跳高 cursor、恢复溢出；不同分页/合法日志序列复验。
**真实集成/契约**：跨页新群/重入、低 ID 晚提交、离线早期撤回无新消息、过滤/合并空页、日志中途裁剪、身份/epoch 改变与 reset 范围。
**E2E**：协议级真实客户端首次/重连恢复、健康 WS 最后事件漏投由独立校准发现；正常 WS 事件自身触发 HTTP sync=0，校准另计。
**退出条件**：恢复接口/核心预算完成、token 与房间独立进度/窗口/资源证据完整，早期撤回真实写入到恢复闭环无缺项。
**blocked 因素**：撤回写入口/授权未明确、游标/保留/校准数值或主库恢复条件未冻；不能以只测新消息替代。

本轮结果（2026-12-16）：S5 已实现并完成真实 PostgreSQL/Identity/NATS/Outbox/Router/Gateway 自测；`/v1/sync` BFF/内部 H 控制与房间 keyset 分页、history baseline、`after_change` 固定 U/过滤空页、早期撤回与 `message.updated` 无正文路由、floor/epoch reset、30s±20% 独立校准和 1/5/10 预算均有证据，见 [S5 REPORT](../engineering/evidence/p1/S5/20261216-s1/REPORT.md)。未新增业务表/迁移，未执行自动日志清理 Worker 或 S6 React 页面；最终独立验收仍在 S7。

## S6. React auth/rooms/chat 真实页面与客户端恢复

**入口依赖**：S2 auth 页面、S3–S5 真实合同/后端可用；chat Design Freeze、Surface/状态矩阵、预算、新 Apply 授权。
**具体任务**：
- S6-01 在 S1 shell、S2 auth 上分期建立真实 rooms/chat，房间列表、历史、composer、成员/已读/撤回反馈，不堆 fake 数据页面。
- S6-02 正式实体唯一 TanStack Query 缓存，HTTP/WS 按 ID/seq/version/tombstone merge；迟到 REST 不覆盖 WS 新版本。
- S6-03 Zustand 仅本地交互/待发；IndexedDB 按账号/房间/client_msg_id 先持久化后一次发送，刷新同 ID，存储失败明确提示。
- S6-04 ACK 只确认原 pending，不覆盖新版实体；未知结果展示待确认/显式恢复，同键重试不生成新身份，不叠加 HTTP/WS 自动重发。
- S6-05 连接管理器独立生命周期，切房不重连，账号 generation 隔离回调；退出/StrictMode/刷新取消旧任务、清订阅与定时器。
- S6-06 目录/房间独立进度、首次/重连/缺口/reset 与分批校准落地；超限取消保留旧 cursor，reset 不误删未确认待发。
**产物建议**：`syncwave-web/src/features/{rooms,chat}/`、`shared/realtime/`、pending 持久化、chat 设计合同、真实浏览器 E2E 及 Surface 证据。
**非目标**：Garfish、第二正式 store、跨账号发送/展示、每 WS 补拉、Files/RTC/动态假页面和假业务成功态。
**规则验收**：失败 baseline 覆盖 duplicate/迟到 REST/tombstone、ACK 误覆盖、账号切换/溢出/存储失败；不同合法事件和分页复验。
**真实集成/契约**：真实后端验证 pending 刷新恢复、同 ID 未知确认、权限错误 noRetry、重入 epoch、目录/内容 cursor 原子合并约束。
**E2E**：真实注册→建房→跨节点收发→已读→撤回→断线/漏投恢复；长历史前插/底部跟随、中文 IME、移动键盘和虚拟列表位置稳定。
**UI/退出条件**：真实 loading/empty/error/pending/权限状态、≥4.5:1 对比度、焦点归还/键盘/触控/响应式/reduced motion、无泄漏，全部必需预算与场景有证据。
**blocked 因素**：chat 合同/目标浏览器 Surface、真实后端或 IndexedDB/网络故障 fixture 不具备；截图/mock 不能替代 E2E。

## S7. 整链故障、容量采样与独立 P1 验收

**入口依赖**：S1–S6 最新有效自测证据；统一整链计划/授权隔离环境、新 Apply/测试授权；未参与实现的新独立 Agent。
**具体任务**：
- S7-01 固定两 Gateway + 单 Router + 多 device，revision/配置/数据规模绑定证据；独立验收者重跑真实入口和权威终态。
- S7-02 故障矩阵覆盖 ACK 丢失/同键冲突、并发踢人/禁言、Worker/Gateway/Router/NATS/Redis/PG 重启、离线新群/撤回/成员重入。
- S7-03 注入 Outbox publish ack 前后崩溃、DLQ 持久失败前后崩溃、乱序/重复、游标过期、健康 WS 漏尾部、慢客户端/背压。
- S7-04 用独立 PG 连接验证 persisted ACK 已提交、无重复消息/副作用和无半成品；Redis/NATS 故障不使已提交状态永久不可恢复。
- S7-05 正常 WS 自身 HTTP sync=0 与独立 calibration 分账；验证一次查询/发送/已读及未知不假失败、完整错误分母。
- S7-06 按冻结 1/5/10 workload 采样核心接口/热点房间/多端扇出，报告分位/吞吐、锁/连接、队列、Outbox lag/DLQ、CPU/内存与压力后回落。
- S7-07 审查 SQL EXPLAIN/实际执行/增长档、权限撤销、凭据脱敏、连接/订阅/浏览器任务清理、前端 Surface 和所有范围缺口。
**产物建议**：`docs/engineering/p1-core-acceptance-plan.md`、S7 原始证据、独立报告和限制清单；只在对应后续授权范围创建。
**非目标**：本轮不做生产发布/数据迁移，不用 P1 样本量推导百万连接或固定 SLO，不把单机重启冒充 HA 故障切换。
**验收与退出**：独立者按全局规则/真实集成/契约/E2E 与预算签署最新 attempt；所有 P1 必需项有效才可判 passed，失败/阻塞不被平均值抵消。
**blocked 因素**：关键窗口/workload/deadline/样本、真实故障/多节点环境、独立人员或终态证据缺失；保留具体未测项，不预写结论。

## 3. P1 结束边界与当前状态

P1 即使独立 `passed`，也只证明被测 revision 的隔离核心消息闭环，不等于完整 IM 或 production，不授权提交/合并/归档/切换。
G2 完整协作扩展、G3 HA/备份恢复/生产安全/容量 SLO/迁移回滚，必须在发布前另建独立 change 与验收；G4 分片/Cell/多 Router 等按实测瓶颈启用。
用户已授权S0/S1实施及Electron方向，S1已通过第二轮独立验收；2026-12-16用户确认下一目标为P1完整核心闭环（S2–S7，含真实聊天桌面页）并要求先建P1核心表。S1.5及S2–S7详细目标/验收见 [P1核心验收计划](../engineering/p1-core-acceptance-plan.md)；p1-backend-foundation、S2 p1-identity-auth、S3 p1-collaboration-message、S4 p1-realtime-delivery 与 S5 p1-sync-recovery 已实现并自测，证据分别见 [P1-F证据](../engineering/evidence/p1/P1-F/20261216-s1/REPORT.md)、[S2证据](../engineering/evidence/p1/S2/20261216-s1/REPORT.md)、[S3证据](../engineering/evidence/p1/S3/20261216-s1/REPORT.md)、[S4证据](../engineering/evidence/p1/S4/20261216-s1/REPORT.md) 与 [S5证据](../engineering/evidence/p1/S5/20261216-s1/REPORT.md)；S6–S7 业务实现仍按阶段取得Apply授权。已确认WSL Ubuntu-22.04 Docker/Compose可用，Rust固定环境按实际证据记录；缺环境的实际项仍blocked。

S1实际结果与证据索引见 [证据摘要](../engineering/evidence/p1-project-skeleton/20261215-s1/REPORT.md)：技术入口、真实依赖故障/恢复、资源窗口、Electron/shadcn 极简桌面合同及最终 portable 窗口/错误状态已验证；第二轮独立验收在严格 S1 范围判 passed。该通过不扩展为业务、生产交付或归档授权。
目视自检：S0–S7 及新增 S1.5 的入口、任务、建议产物、非目标、分层场景、退出和 blocked 均列出；正常路径/恢复旁路、真实依赖、早期撤回、预算及独立证据要求保持不变。
S1.5–S5已实现并完成各自自测；S6–S7仍规划。当前桌面preview和S1通过不能抵消未来阶段或生产未测项，不把未来产物/退出条件写成实际通过。
