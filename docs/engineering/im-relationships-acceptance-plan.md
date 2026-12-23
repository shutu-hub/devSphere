# 同频关系链验收计划（im-relationships，任务 5.1 冻结）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；状态：**验收计划冻结；任务 5.2-5.8 已形成局部真实证据；5.7 已通过真实双 Gateway 完成双设备/节点切换/失败/撤销验收；任务 11.5 已通过真实打包 Electron 联系人/批量备注 UI 自测（见 §1）；整体独立验收尚未执行，不是最终通过声明**。对应任务：[im-core-capabilities tasks](../../openspec/changes/im-core-capabilities/tasks.md) 5.1，覆盖关系链 5.2-5.8 及相关 UI/最终验收；冻结依据是 [im-relationships-contract.md](im-relationships-contract.md) 与 [关系链规格](../../openspec/changes/im-core-capabilities/specs/im-relationships/spec.md)。

关联：[关系链契约](im-relationships-contract.md)、[G2 联系人/群验收计划](g2-contacts-groups-acceptance-plan.md)、[G2 UI 合同](contacts-groups-ui-design-contract.md)、[Identity 契约](im-identity-contract.md)、[IM 核心设计](../../openspec/changes/im-core-capabilities/design.md)、[验收标准](acceptance-standard.md)、证据索引。

## 1. 范围、门禁与当前状态

本计划覆盖 `im-relationships` 的 5 个 Requirement、14 个 Scenario、关系链契约的全部公开关系端点（22 个方法/路径）、真实 PostgreSQL/Identity/Realtime/Electron 依赖、并发/隐私/故障/性能与证据要求。契约冻结本身不是功能证据。

- **5.1 当前交付**：仅完成契约/计划冻结和文档覆盖校验；5.2 迁移、5.3-5.6 关系实现、5.7 sync v5 关系片段及 11.5/11.15 UI 均未由本任务实现。
- **前置顺序**：5.2 迁移和真实 PG 升级/约束/权限测试 → 5.3-5.6 在全部关系写入路径接入事务与 `relationship_versions`/`relationship_changes` → 5.7 接入 `/v1/sync` v5。6.9 已提供 `/v1/sync` v5 token 与 `contacts`/`friend_requests`/`blocks` 片段载体；5.7 已通过真实双设备/节点切换/分页失败/撤销验收，不能以旧 v4 结果替代 REL-SYNC。
- **批量导入权限前置**：契约冻结平台管理员的 `POST /v1/contacts/import`（只能操作本人关系）。5.5 已由 Identity 提供并测试窄内部接口 `POST /internal/v1/auth/platform-admin/verify`（仅 Collaboration caller、只读平台管理员 allowlist，不查用户表/不返回列表），并在 [Identity 契约](im-identity-contract.md) §3.7 登记；Collaboration 只以已认证会话的真实 `user_id` 调用该接口并通过真实 Identity/PG 验证管理员导入与普通用户/服务 token/匿名拒绝。在该依赖不可用时导入端点整体失败且无写入，不能退化为普通用户自助导入。
- **5.6 当前边界**：黑名单读面、block 自身事件、原子清理、隐私与新并发基础测试已落地；完整 `contacts_integration` 的既有消息历史用例仍受 live msgtransfer 旧 schema 阻断。
- **5.8 当前交付（2026-12-18）**：真实 PG 并发（重叠批量导入/备注、快照后增量、批量导入与 block 同对竞争）与真实 Identity 会话撤销/权限/响应安全测试已补；前端关系数据契约已冻结在 [关系链前端数据契约](im-relationships-frontend-data-contract.md)。任务 5.7 的 `/v1/sync` v5 token、关系片段载体及双设备/节点切换/失败/撤销验收已完成（见 任务 5.7 REPORT）；故障/性能 12.4 与真实 Electron 11.5/11.15 仍待后续；本计划不用旧 v4 结果冒充 v5 或 UI 验收。
- **6.9 当前交付（2026-12-18）**：`/v1/sync` 已升级为唯一最终 v5，`contacts`/`friend_requests`/`blocks` 作为 v5 关系片段继续按完整枚举读取；同时新增 group/member/join-request 片段，验证双设备、分页失败、移除重入与重建恢复。5.7 已单独执行关系片段自身的双设备/节点切换/失败/撤销验收，REL-SYNC-01..04 功能项通过；不能把 6.9 的分页测试直接等同于 5.7，但 5.7 自身真实 Gateway 证据已补齐。
- **5.7 当前验收结果（2026-12-18）**：真实双 Gateway、真实 Identity/Collaboration/PostgreSQL/Redis/NATS 上完成 A1/A2 与 B1/B2 双设备关系片段、双方私有备注、pending incoming/outgoing、拉黑/解除、解除好友、节点移除后原令牌恢复、新会话重登、分页失败重试与 HTTP/sync 一致性；注销会话后 `/v1/sync` 与关系 HTTP 均 401，伪造 header、用户 token 访问内部端点被拒，另一会话继续有效；解除好友后旧 direct room 新消息与群邀请均返回 `403 friendship_required`。证据见 任务 5.7 REPORT。REL-PERF-03/2MiB 规模、主依赖停服恢复与浏览器/Electron UI 仍归 12.4/12.3/11.x；`sync_v5_integration` 服务级重跑因并行隔离栈被外部停止而环境阻塞，保留原始日志且不计入通过项。
- **真实依赖**：真实 PostgreSQL（Collaboration 独立库/runtime/migrator）、真实 Identity HTTP/PostgreSQL/Redis（access session、用户存在性、平台管理员 allowlist/校验）、真实 Redis 序号与既有好友门禁、真实 Realtime Gateway（5.7）、真实打包 Electron（UI 用例）。禁止 mock/内存替身/固定成功/SQLite；外部依赖不可用时记录 `blocked` 并保留真实失败日志。
- **11.5 UI 当前状态（2026-12-20）**：G2 联系人/好友申请/黑名单/单条备注入口保留，新增标题栏批量备注 Dialog 与逐行结果；隔离 `syncwave-contacts-ui` 栈上的真实打包 Electron 既有 `chat-contacts.e2e.mjs` **1/1** 与新 `chat-contacts-batch.e2e.mjs` **1/1** 通过。新套件覆盖空态、实际待处理计数、精确用户名指定查询及未找到错误、键盘/焦点、真实加载态、批次成功、部分成功与真实好友关系变化行错误、390px 无横向溢出和对话框对比度。精确用户名查询、公开资料按 ID、pending 计数继续使用既有 v5/Identity 权威路径；renderer 仅新增 `PATCH /v1/contacts`（批量备注）精确 allowlist，其他关系 HTTP 查询/ID/增量/批量导入端点仍未允许。REL-UI-01/02 的本任务证据见 任务 11.5 REPORT；REL-UI-01..04 的最终 UI/无障碍与独立验收仍由 11.13/11.15 承担。
- **不执行的用户数据操作**：不操作 live 服务，不清理/复用 12 个历史 `ccb` 用户或既有测试关系；测试使用受控前缀/隔离数据库或明确列出的测试用户；身份/会话/关系清理必须验证最终行数。不得对生产数据执行迁移或回滚。
- **安全隐私原则**：精确用户名加好友、黑名单不反显、不返回公开资料副本、撤销会话后拒绝访问、所有关系查询绑定认证用户；禁止 service token 当用户、禁止 `owner_user_id` 越权读取/写入、禁止把请求附言/备注/block 信息写入日志或错误。任何放宽需要新变更和用户确认。

## 2. 真实依赖、fixture 与预算

### 2.1 真实依赖和数据规模

- **真实 PostgreSQL**：在受控测试窗口/隔离库执行 0001-0009 全量迁移、0008 到 0009 升级、重复 no-op、约束负向、runtime/migrator 权限、旧关系数据保持不变与查询 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；禁止只测纯 SQL 或内存模型。
- **真实 Identity**：至少 200 个普通注册用户（含 3-32 字符用户名边界样本），至少 2 个 allowlist 平台管理员会话；所有用户通过真实注册/登录和真实 access/refresh token 产生。平台管理员 allowlist 通过受控测试配置提供，不能由 `app_manager_level` 代替。
- **关系 fixture（最低）**：至少 200 个用户之间构造 ≥500 条申请（pending/accepted/rejected/cancelled 均覆盖、请求 ID 不复用、同对唯 pending）、≥300 条当前好友（含备注与无备注）、≥200 条黑名单（含拉黑时解除好友/备注/pending 的历史样本）；另有至少 2 个真实多设备用户与 2 个真实 Realtime Gateway（REL-SYNC 用）。关系数据以真实写端点/受控 SQL fixture 构造，不绕过业务不变量。
- **真实 Redis/NATS/Realtime/Gateway**：好友门禁与单聊新消息使用真实 Redis 序号、真实消息接收/主链与真实 Realtime Gateway；5.7 需要真实 Identity/PostgreSQL/Redis/Realtime Gateway BFF 和真实 `/v1/sync` v5（token/关系片段载体已由 6.9 提供）。
- **真实 Electron**：REL-UI 在真实打包 Windows Electron（普通 ACL 临时路径、sandbox/contextIsolation/nodeIntegration=false、CSP/窄 IPC）连接真实后端；浏览器静态页或 mock 不算，媒体/权限缺失时记录 `blocked`。
- **故障注入**：真实停止/恢复 Identity、PostgreSQL、Realtime Gateway 或网络拒绝（非业务 mock）；至少两轮真实依赖故障/恢复，观察关系查询、写入、增量日志和同步恢复；不以缩短 TTL 之外的假时钟替代数据库/网络恢复。

### 2.2 最低调用量与证据

- 每个新增/扩展公开关系端点至少 20 次正式真实调用，覆盖正常、输入拒绝、权限/隐私、幂等/冲突、依赖失败和状态边界；20 次不是覆盖替代。
- **核心关系写场景**（发送/接受/拒绝/取消、反向申请、备注、解除好友、拉黑/解除、批量导入/更新）按 1/5/10 个持续工作者/并发档各至少 100 次真实操作；接受/拒绝/取消/反向、拉黑/申请/接受、移除/block、批量重叠 pair 必须覆盖并发竞争；成功/失败分母、终态 DB 行和副作用次数都保留。
- **核心查询/分页/增量**（申请与好友/黑名单列表、指定查询、count、ids、isFriend、changes）按 1/5/10 档各至少 1000 个有效样本，记录成功率、错误/超时、P50/P95/P99、吞吐和 DB/连接/锁/资源；有效请求错误/超时不得以剔除分母求绿。
- **SQL/索引**：对请求/好友/黑名单列表、指定查询、`/changes`、批量校验做代表性数据下的 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；沿用项目目标（点查/索引目标 P99 ≤5ms、多表/列表同步页 ≤10ms、JSON 硬门槛 P99 <100ms、核心接口目标 ≤50ms；HTTP 具体分位和容量以 12.4 复核），无未批准 Seq Scan/无界排序/OFFSET。
- **同步 5.7 性能**由 5.7/12.4 扩大数据规模；REL-PERF-03 只冻结计划，不在 5.1 产生性能通过声明。
- **证据字段**：场景/attempt/owner/independent reviewer、revision/工作区指纹、环境（OS/工具链/镜像/依赖/端口/配置键名）、fixture（账号/关系/数据规模/初始化与清理）、命令与退出码、断言/独立 DB 查询/副作用次数、窗口/超时/恢复、全部预算和失败分母、结论 `passed|failed|blocked` 与限制。日志不含密码/token/票据/allowlist/DSN/未脱敏用户资料。
- 采用独立 PostgreSQL 连接核对关系/申请/备注/黑名单/版本/变更日志计数与约束；自测报告不是最终独立验收，最终由未参与实现的新 Agent 复核。

## 3. 规格覆盖

### 3.1 Requirement 覆盖

| Requirement（来自 im-relationships spec） | 主要用例 |
|---|---|
| 好友申请的完整生命周期与查询 | REL-REQ-01、REL-REQ-02、REL-REQ-03、REL-REQ-04、REL-REQ-05、REL-REQ-06、REL-CONC-01、REL-CONC-02、REL-SYNC-01、REL-SYNC-02、REL-UI-01、REL-UI-02 |
| 好友关系的全量、增量与批量能力 | REL-FRIEND-01、REL-FRIEND-02、REL-FRIEND-03、REL-FRIEND-04、REL-FRIEND-05、REL-FRIEND-06、REL-REMARK-01、REL-REMARK-02、REL-REMARK-03、REL-BATCH-01、REL-BATCH-02、REL-BATCH-03、REL-BATCH-04、REL-CONC-03、REL-CONC-04、REL-PERF-02、REL-SYNC-01、REL-SYNC-02、REL-UI-01、REL-UI-02 |
| 黑名单与隐私边界 | REL-BLOCK-01、REL-BLOCK-02、REL-BLOCK-03、REL-BLOCK-04、REL-BLOCK-05、REL-SEC-02、REL-CONC-03、REL-SYNC-01、REL-SYNC-02、REL-UI-02 |
| 既有好友门禁与消息边界继续成立 | REL-GATE-01、REL-GATE-02、REL-REMARK-02、REL-SYNC-02、REL-UI-03 |
| 关系状态的可靠查询与多端同步 | REL-FRIEND-02、REL-FRIEND-03、REL-SYNC-01、REL-SYNC-02、REL-SYNC-03、REL-SYNC-04、REL-FAIL-02、REL-FAIL-03、REL-SEC-01、REL-UI-03、REL-UI-04 |

### 3.2 Scenario 覆盖

| Requirement | Scenario | 用例 |
|---|---|---|
| 好友申请的完整生命周期与查询 | 申请、查询与接受 | REL-REQ-01、REL-REQ-02、REL-REQ-04、REL-SYNC-02、REL-UI-01、REL-UI-02 |
| 好友申请的完整生命周期与查询 | 反向申请合并 | REL-REQ-03、REL-CONC-02 |
| 好友申请的完整生命周期与查询 | 并发终态 | REL-REQ-05、REL-CONC-01、REL-SYNC-01 |
| 好友关系的全量、增量与批量能力 | 增量好友集合收敛 | REL-FRIEND-02、REL-REMARK-03、REL-SYNC-01、REL-SYNC-02 |
| 好友关系的全量、增量与批量能力 | 私有备注 | REL-REMARK-01、REL-SEC-02、REL-UI-02 |
| 好友关系的全量、增量与批量能力 | 批量操作部分非法 | REL-BATCH-01、REL-BATCH-02、REL-BATCH-03、REL-BATCH-04 |
| 黑名单与隐私边界 | 拉黑原子清理关系 | REL-BLOCK-01、REL-CONC-03、REL-GATE-01 |
| 黑名单与隐私边界 | 被拉黑方隐私 | REL-BLOCK-04、REL-SEC-02 |
| 黑名单与隐私边界 | 解除拉黑不恢复好友 | REL-BLOCK-02、REL-GATE-01 |
| 既有好友门禁与消息边界继续成立 | 解除好友后的历史与新消息 | REL-REMARK-02、REL-GATE-01 |
| 既有好友门禁与消息边界继续成立 | 群聊不受好友关系影响 | REL-GATE-02 |
| 关系状态的可靠查询与多端同步 | 第二设备收敛关系变化 | REL-SYNC-02、REL-UI-03 |
| 关系状态的可靠查询与多端同步 | 关系查询失败不假空 | REL-FAIL-02、REL-SYNC-03、REL-UI-03 |
| 关系状态的可靠查询与多端同步 | 撤销身份后读取被拒绝 | REL-SEC-01、REL-SYNC-04、REL-UI-04 |

### 3.3 关系端点覆盖（契约全部 22 个方法与路径）

| 方法与路径 | 主要用例 |
|---|---|
| `POST /v1/contacts/requests` | REL-REQ-01、REL-REQ-03、REL-REQ-04、REL-REQ-06、REL-CONC-02、REL-UI-02 |
| `POST /v1/contacts/requests/{request_id}/accept` | REL-REQ-01、REL-REQ-04、REL-REQ-05、REL-CONC-01、REL-UI-02 |
| `POST /v1/contacts/requests/{request_id}/reject` | REL-REQ-01、REL-REQ-04、REL-REQ-05、REL-CONC-01、REL-UI-02 |
| `POST /v1/contacts/requests/{request_id}/cancel` | REL-REQ-01、REL-REQ-04、REL-REQ-05、REL-CONC-01、REL-UI-02 |
| `PATCH /v1/contacts/{user_id}` | REL-REMARK-01、REL-REMARK-03、REL-SEC-02、REL-UI-02 |
| `DELETE /v1/contacts/{user_id}` | REL-REMARK-02、REL-GATE-01、REL-SYNC-02、REL-UI-02 |
| `PUT /v1/contacts/blocks/{user_id}` | REL-BLOCK-01、REL-BLOCK-04、REL-BLOCK-05、REL-CONC-03、REL-UI-02 |
| `DELETE /v1/contacts/blocks/{user_id}` | REL-BLOCK-02、REL-BLOCK-04、REL-SYNC-02、REL-UI-02 |
| `GET /v1/contacts/requests` | REL-REQ-01、REL-REQ-02、REL-REQ-04、REL-REQ-05、REL-SYNC-01、REL-UI-01 |
| `GET /v1/contacts/requests/count` | REL-REQ-02、REL-REQ-04、REL-UI-01 |
| `GET /v1/contacts/requests/{request_id}` | REL-REQ-02、REL-REQ-04、REL-SEC-02 |
| `GET /v1/contacts` | REL-FRIEND-01、REL-FRIEND-04、REL-FRIEND-05、REL-SYNC-01、REL-PERF-01、REL-UI-01 |
| `GET /v1/contacts/ids` | REL-FRIEND-02、REL-FRIEND-06、REL-PERF-01、REL-SYNC-01 |
| `GET /v1/contacts/changes` | REL-FRIEND-02、REL-REMARK-03、REL-SEC-03、REL-SYNC-01、REL-SYNC-02 |
| `GET /v1/contacts/{user_id}` | REL-FRIEND-01、REL-FRIEND-03、REL-FRIEND-05、REL-SEC-02、REL-UI-01 |
| `GET /v1/contacts/{user_id}/is-friend` | REL-FRIEND-01、REL-FRIEND-03、REL-SEC-02、REL-UI-01 |
| `GET /v1/contacts/blocks` | REL-BLOCK-03、REL-BLOCK-04、REL-PERF-01、REL-UI-01 |
| `GET /v1/contacts/blocks/ids` | REL-BLOCK-03、REL-FRIEND-06、REL-SYNC-01 |
| `GET /v1/contacts/blocks/changes` | REL-BLOCK-02、REL-BLOCK-03、REL-SEC-03、REL-SYNC-01、REL-SYNC-02 |
| `GET /v1/contacts/blocks/{user_id}` | REL-BLOCK-03、REL-BLOCK-04、REL-SEC-02、REL-UI-01 |
| `POST /v1/contacts/import` | REL-BATCH-01、REL-BATCH-02、REL-BATCH-04、REL-SEC-01、REL-SYNC-02 |
| `PATCH /v1/contacts` | REL-BATCH-03、REL-BATCH-04、REL-SEC-01 |

### 3.4 G2/ 差异与前端入口

- 契约 [§2.2](im-relationships-contract.md#22-g2-与--的已冻结差异) 的 G2/ 差异表是任务 5.1 的差异审计基线：对称好友、反向自动接受、请求 ID 不复用、好友门禁、拉黑清理关系、无资料副本、增量日志、管理员受限导入、批量仅更新备注、请求扩展字段不含 `isPinned`/`ex`/`handleMsg` 等均为显式决定；后续实现不得用旧 G2 自测替代新约定。
- 契约 [§9](im-relationships-contract.md#9-前端入口与-electron-边界) 冻结了前端入口：G2-B/C/D/E/F/H 继续对应真实通讯录/新朋友/添加朋友/联系人资料/建群/只读态；管理员批量导入不进入 renderer allowlist，批量备注更新本阶段无新增 UI；新查询/增量端点只在更新 UI 合同后以精确白名单接入。
- **11.5 UI 更新（2026-12-20）**：上述“批量备注本阶段无新增 UI”由 [G2 UI 合同](contacts-groups-ui-design-contract.md) 的 11.5 扩展取代：通讯录新增批量备注 Dialog，renderer/Main 只新增 `PATCH /v1/contacts` 的精确 body+method+path allowlist；`GET` 关系查询/ID/增量端点与 `POST /v1/contacts/import` 仍未加入。该更新不改变计划中 REL-UI-01..04 的最终验收责任，11.13/11.15 仍需完成全量 UI/无障碍/最终打包验收。

### 3.5 跨切面前置与验证用例覆盖

| 用例组 | 任务 | 覆盖说明 |
|---|---|---|
| REL-MIG-01、REL-MIG-02 | 5.2 | 0009 迁移、约束、旧数据保持与 runtime/migrator 权限前置 |
| REL-CONC-01、REL-CONC-02、REL-CONC-03、REL-CONC-04 | 5.3/5.5/5.6/5.8 | 申请、反向、block、批量与 owner 版本的并发/死锁/事件一致性 |
| REL-SEC-01、REL-SEC-02、REL-SEC-03 | 5.8/4.10 | 全端点权限、隐私、日志与错误安全 |
| REL-FAIL-01、REL-FAIL-02、REL-FAIL-03 | 5.3-5.8 | Identity/PG/服务故障/重启恢复，不假成功、不半写 |
| REL-PERF-01、REL-PERF-02、REL-PERF-03 | 5.2/5.8/5.7/12.4 | EXPLAIN、接口预算、sync v5 规模（token/关系片段载体已由 6.9 提供；5.7 功能验收完成，规模/2MiB 待 12.4） |
| REL-UI-01、REL-UI-02、REL-UI-03、REL-UI-04 | 11.5/11.13/11.15 | G2 入口、操作、多端收敛与 Electron 安全边界 |

## 4. 测试用例（待实现，不表示已通过）

### 4.1 迁移/结构（任务 5.2）

| 用例 | 真实步骤与断言 | 任务/证据 |
|---|---|---|
| REL-MIG-01 | 在真实 PostgreSQL 升级窗口（由现有 0008 到 0009，含独立临时库）执行迁移；确认 `friendships`/`friend_requests`/`contact_remarks`/`user_blocks` 现有行与内容不变、旧字段不变、新表 `relationship_versions`/`relationship_changes` 及索引存在、FK=0、runtime 仅所需 DML、migrator DDL 权限、重复执行 no-op；保留备份/恢复说明。 | 5.2；真实 PG migration/schema 测试、SQL/计数、退出码。 |
| REL-MIG-02 | 对 `relationship_changes` 的非法 relation/action 组合、self、非正 seq、block 带 remark、remark 超 60 字符写入负向断言全部失败且无部分行；对版本表负值/DDL 权限、未知列/错误类型拒绝；查询旧关系数据仍正确。 | 5.2；约束负向与独立 PG 行计数。 |

### 4.2 好友申请（任务 5.3）

| 用例 | 真实步骤与断言 | 任务/证据 |
|---|---|---|
| REL-REQ-01 | 真实用户 A 向 B 发送申请、B 查询 incoming 并接受；A 查询 outgoing、详情与 count；覆盖发送/接受/拒绝/取消，请求 ID 新建、行状态和 `resolved_at`、好友建立、DB 唯一 pending/对称好友断言。 | 5.3；真实 Identity/PG/HTTP、独立 DB 行。 |
| REL-REQ-02 | 构造 pending/accepted/rejected/cancelled 及多页 fixture：`GET requests` 按 incoming/outgoing、status、peer_user_id、cursor/limit 排序分页、`GET requests/{id}`、`GET requests/count`（仅 incoming pending）；非法 query/cursor/limit 返回稳定 400；分页失败不伪空/不提前推进。 | 5.3；真实 PG 分页 fixture、游标负向、UI/同步后续引用。 |
| REL-REQ-03 | 反向 pending：B 已向 A 申请后 A 再申请，必须在一个事务内成为好友，pending 收敛 accepted、无两条 pending/半条好友；同方向 pending 幂等返回原请求；终态后新申请产生新 ID，旧请求 ID 不能影响新请求。 | 5.3；真实 PG 行、并发/反向夹具。 |
| REL-REQ-04 | 权限/隐私矩阵：只有 target 可 accept/reject，只有 requester 可 cancel，非双方请求 404；发送/接受遇到任一方向 block 返回通用 `friend_request_unavailable` 且无 DB 副作用；他人不能查询/计数/取消。 | 5.3；跨用户负向、真实 DB 前后对比。 |
| REL-REQ-05 | 修改/终态冲突：已 accepted 再 reject/cancel 返回 `contact_request_conflict`，同终态重放幂等；与 REL-CONC-01/02 一起验证并发唯一终态；重复请求不创建第二条 pending。 | 5.3/5.8；真实 PG 并发响应与终态。 |
| REL-REQ-06 | Identity 目标不存在/依赖不可用：返回稳定 `user_not_found`/`dependency_unavailable`，不插入申请/好友/日志；不支持自申请；请求 message 长度 200/201 与 Unicode 边界拒绝/接受正确。 | 5.3；真实 Identity 故障/目标不存在、DB 计数。 |

### 4.3 好友、备注、解除（任务 5.4/5.5）

| 用例 | 真实步骤与断言 | 任务/证据 |
|---|---|---|
| REL-FRIEND-01 | 真实接受好友后 `GET /v1/contacts`、`/{user_id}`、`/ids`、`/is-friend` 返回当前 ID/备注/创建时间和正确判断；解除后立即反映；排序、分页游标、limit 边界与空结果正确；响应无公开资料副本，客户端按 ID 从 Identity 读取最新资料。 | 5.4；真实 HTTP/PG、Identity 资料更新读取。 |
| REL-FRIEND-02 | 对真实好友/申请/备注/拉黑写入构造完整变更历史：`/ids` 返回快照游标，`/changes` 按升序返回 insert/update/delete，`has_more`/`next_cursor` 正确；从游标续读不漏事件、不重复状态；重新加好友产生新 ID/新事件；删除与重建收敛。 | 5.4；真实 PG 事件日志、游标边界、并发快照。 |
| REL-FRIEND-03 | 用户不得读取他人好友/ID/isFriend/增量；指定用户资料只按调用者自身关系；被拉黑/非好友的指定好友查询统一 404；会话撤销后所有查询 401 且不返回旧关系；不存在用户不用于枚举。 | 5.4/5.8；跨用户/撤销负向、真实 token。 |
| REL-FRIEND-04 | 列表分页：默认 50、最大 100、非法/篡改 cursor、未知 query、越界 limit、空页/最后一页；依赖失败保留客户端旧集合，不返回伪空、不把失败当删除；分页完成前不输出权威完整状态。 | 5.4；真实 PG 分页、失败注入、UI/同步引用。 |
| REL-FRIEND-05 | 指定好友查询/列表排序与创建时间并列 tie-breaker 符合契约；非好友 `contact_not_found`；重复查询幂等；详情不含公开资料副本。 | 5.4；真实 DB/HTTP 断言。 |
| REL-FRIEND-06 | 快照一致性：在 `/ids`/`/blocks/ids` 读快照与后续 `/changes` 之间并发插入/删除/备注/拉黑，游标无遗漏/无空洞；版本单调、快照 cursor 与好友/黑名单 ID 集合一致。 | 5.4/5.8；真实 PG 并发、版本日志和独立查询。 |
| REL-REMARK-01 | 当前好友 A 设置/清除 B 备注（0/1/60/61 字符、空串、null/未知字段）：仅 owner 可见、B 与其他用户不可见；非好友/被拉黑返回 `friendship_required`；不写 Identity；真实 PG `contact_remarks` 行断言与变更日志。 | 5.5；真实 PG/HTTP、跨用户隔离。 |
| REL-REMARK-02 | 解除好友：双方 friendship 行、双方备注删除；重复解除幂等；既有 direct 房间/消息/群成员不变；旧历史可读、新键发送被拒且无序号/消息副作用；重新好友恢复；变更日志 delete 双 owner；不删除 block 本身（若未拉黑）。 | 5.5；真实 PG/房间/消息门禁、独立行计数。 |
| REL-REMARK-03 | 备注列表/变更日志：实际值变更才新增 friend update 事件和版本；同值无事件；`GET /changes` 对备注快照、顺序、分页、删除备注与重建正确；非 owner 不读。 | 5.5；真实 PG 事件/游标、UI 后续引用。 |

### 4.4 黑名单（任务 5.6）

| 用例 | 真实步骤与断言 | 任务/证据 |
|---|---|---|
| REL-BLOCK-01 | A 拉黑当前好友 B：同一事务内 block 插入、friendship 对称删除、双方备注清理、pending 终结；A 的 block 列表/changes/指定查询反映；B 只看到好友删除变化，不收到 A 的 block 事件；会话/房间/历史不变。 | 5.6；真实 PG 事务/行计数/事件日志。 |
| REL-BLOCK-02 | 解除拉黑：只删 owner block、幂等、不恢复好友/备注/pending；block 列表/changes/ID 快照正确；未拉黑用户指定查询 `block_not_found`；重复解除无新事件。 | 5.6；真实 HTTP/DB、游标。 |
| REL-BLOCK-03 | 黑名单分页列表、ID 快照与增量日志：仅 owner 可见、按契约排序/分页、`snapshot_cursor` + changes 不漏删除；空/最后一页/非法游标；不泄漏锁定用户视角。 | 5.6；真实 PG fixture/并发。 |
| REL-BLOCK-04 | 隐私：被拉黑方 B 不能读取 A 的黑名单/原因；B 发起申请/接受/导入 A 得通用 `friend_request_unavailable` 且无副作用；公开资料/好友/申请响应不透露 blocker；任意用户不能指定其他 owner 查询。 | 5.6/5.8；跨用户负向、DB 不变。 |
| REL-BLOCK-05 | 拉黑并发：block 与发送申请、accept、remove friend、unblock 并发，最终 block/friendship/remark/pending/日志一致；重复操作幂等；无死锁/半状态；错误稳定。 | 5.6/5.8；真实 PG 并发。 |

### 4.5 批量导入/更新（任务 5.5）

| 用例 | 真实步骤与断言 | 任务/证据 |
|---|---|---|
| REL-BATCH-01 | 平台管理员权限：真实 Identity allowlist 管理员 session 可调用 `POST /v1/contacts/import` 操作本人范围；普通有效用户、service token、非管理员均 `403/401` 且无行变化；请求不接受 `owner_user_id`；Identity 平台管理员校验缺失时端点不可用并记录 blocked。 | 5.5；真实 Identity allowlist/负向、前置 Identity 校验接口。 |
| REL-BATCH-02 | 管理员批量导入：1..100 唯一用户，混合有效/已好友/不存在/黑/自身等行；合法行创建好友并收敛 pending，非法行在 results 返回 `user_not_found`/`friend_request_unavailable`/`invalid_request`；重复 ID/未知字段/超量 envelope 整体 400；Identity 不可用整次 503、无任何写入；变更日志/版本与 DB 行一致。 | 5.5；真实 PG/Identity、部分非法和幂等。 |
| REL-BATCH-03 | 批量备注 `PATCH /v1/contacts`：本人唯一 1..100 `user_ids` + `remark`（0..60）；当前好友更新、空串清除、同值 unchanged、非好友/blocked 行 `friendship_required`；结果顺序同输入；仅实际变更写 event/版本；重复 ID/非法长度整体 400；不跨用户。 | 5.5；真实 PG/HTTP 逐行结果、隔离。 |
| REL-BATCH-04 | 批量事务/并发：批量导入/更新与同时 block/remove/record 竞争、重叠对、数据库故障；合法行与日志原子，数据库错误整次回滚无非预期部分；锁顺序无死锁；错误不伪成功；结果与独立 DB 终态一致。 | 5.5/5.8；真实 PG 并发/故障注入。 |

### 4.6 好友门禁与消息边界（跨任务）

| 用例 | 真实步骤与断言 | 任务/证据 |
|---|---|---|
| REL-GATE-01 | 好友/非好友、解除好友、拉黑/解除后的真实单聊建群/消息：非好友新 direct/新键被拒且无 `room_seq`/消息/Outbox/已读副作用；原同 key+同内容 ACK 仍可用；旧历史可读；重新好友恢复；拉黑原子解好友。使用真实 Redis 序号/消息主链，历史读取不能伪造空。 | 5.4/5.6/5.8 与既有 S3/S6 回归；真实 PG/Redis/NATS/Realtime。 |
| REL-GATE-02 | 非好友但同有效群成员仍可按群角色/禁言发送和读取；群创建/邀请仍执行既有一致好友门禁，非好友邀请拒绝且无假成功；拉黑不删除共同群/群成员。 | 5.4/5.6（与群能力后续任务联动）；真实 PG/消息/群 API。 |

### 4.7 同步、并发、安全、故障、性能、UI 用例

| 用例 | 真实步骤与断言 | 任务/证据 |
|---|---|---|
| REL-SYNC-01 | `/v1/sync` v5 中关系片段：contacts/friend_requests/blocks 页形状、全量/增量边界、当前最终 token/组合游标、无效或非当前 token 不读取旧关系、分页完成前不推进进度；与 HTTP 查询/增量结果一致。**5.7 已通过真实 Gateway 验收；不把旧 v4 结果替代。** | 5.7；真实 v5 sync/Identity/PostgreSQL/Realtime BFF。 |
| REL-SYNC-02 | 双真实设备同步：A 发送/接受申请、改备注、拉黑/解除、解除好友，第二设备/新 session 通过 v5 全量或增量看到一致状态；离线重连恢复，不依赖 WS 偶然送达；资料展示经 Identity 授权读取。**5.7 双设备、备注、block/unblock、解除好友、Gateway 节点移除后恢复及新会话均通过。** | 5.7；真实双设备/多端、sync 证据。 |
| REL-SYNC-03 | 同步分页/失败：依赖不可用、页超 2MiB、非法响应、分页中断/重试，不把失败页当空/删除，不推进不可靠 token，旧集合保留；恢复后从正确游标继续。**5.7 已验证 tampered cursor 400/503 不假空与原游标恢复；2MiB/规模归 12.4。** | 5.7；真实故障、BFF 大小/错误映射。 |
| REL-SYNC-04 | 撤销/身份安全：已撤销会话的 `/v1/sync` v5、HTTP 关系查询/写入全部 401；非当前/无效 token 不能读取旧关系且不返回旧集合；服务 token/伪造 header 不得绕过；会话撤销后既有历史仍按既有规则。**5.7 已验证 `/sync`/HTTP 401、伪造 header、用户 token 访问内部端点拒绝及其他会话继续有效。** | 5.7/5.8/4.10；真实 token 撤销、负向。 |
| REL-CONC-01 | 并发 accept/reject/cancel 同一申请：恰好一个合法终态，好友/备注/申请行与事件一致；不同终态请求收到冲突；同终态重放幂等；无死锁/重复关系/错误计数。 | 5.3/5.8；真实 PG 并发。 |
| REL-CONC-02 | 反向申请并发：B→A pending 时 A 发送/接受/取消与 B 操作并发，收敛为唯一好友或无 pending，不能出现两条 pending、半条好友或丢失事件。 | 5.3/5.8；真实 PG 并发、版本日志。 |
| REL-CONC-03 | block 与申请/接受/解除好友/批量导入并发：所有路径按统一 pair/owner 锁序，终态、版本、change log 与计数一致；无死锁/丢失删除事件；外部身份故障时不部分写。 | 5.6/5.8；真实 PG 并发、数据库锁/版本审计。 |
| REL-CONC-04 | 批量重叠对与 owner 版本：并发批量导入/更新同对/不同对，owner 版本单调、变更 seq 单调无重复、快照 cursor 不漏事件；结果按输入顺序但锁序无死锁；DB最终状态唯一。 | 5.5/5.8；真实 PG 并发、事件日志。 |
| REL-SEC-01 | 全端点权限矩阵：未认证 401；普通用户不能查/改他人；service token 在公开关系端点不生效；撤销会话失败；只有平台管理员能导入本人，管理员不自动获得读取/修改他人关系；客户端 header 不产生可信身份；不暴露 allowlist/内部角色。 | 5.8/4.10；真实 token/session/allowlist、负向。 |
| REL-SEC-02 | 隐私/无副本：请求 message、私有备注、黑名单不反向暴露；被拉黑方只得到通用错误；公开资料/关系响应无密码/token/资料副本；关系事件不向非 owner 返回 block；按用户 ID 查询不枚举非好友。 | 5.8/4.10；响应/日志扫描、独立 DB、双向账户。 |
| REL-SEC-03 | 日志/错误安全：错误低基数、request_id 关联、无密码/token/密钥/DSN/allowlist；无效/超长/恶意 JSON 不产生堆栈、跨用户数据或错误成功；错误码与契约一致。 | 5.8/4.10；响应/日志扫描、日志注入样本。 |
| REL-FAIL-01 | Identity 故障：用户不存在/会话验证/目标存在性/管理员校验不可用时，各写端点返回稳定 404/403/503，不写关系/申请/日志；查询不伪造空；恢复后重试成功且无重复副作用。 | 5.3-5.8；真实停止/恢复 Identity 或网络拒绝。 |
| REL-FAIL-02 | 数据库故障/回滚：关系写与版本/日志同事务，注入 DB 故障/提交后响应丢失/并发冲突；失败不留下半关系、半日志或伪成功；重试按幂等语义恢复；查询保留真实错误。 | 5.8；真实 PG 故障、独立连接、操作窗口。 |
| REL-FAIL-03 | 服务重启/恢复：Collaboration/Identity/Realtime 重启或两轮故障恢复后，申请/好友/备注/黑名单/版本/change log 保持；`/ids`+`/changes`/sync v5 可恢复推进；无永久陈旧集合或丢失终态。 | 5.8/5.7；真实服务重启、DB/Redis/NATS 证据。 |
| REL-PERF-01 | 索引/EXPLAIN：对 request 列表（target/requester/direction/status）、friend 列表、block 列表、`/changes`、`/ids` 快照在真实数据规模执行 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，无未批准 Seq Scan/无界排序/OFFSET；报告 P99、数据库锁/连接、索引使用与回退。 | 5.2/5.8（12.4 最终复验）；真实 PG EXPLAIN 原始输出。 |
| REL-PERF-02 | 接口预算：每个新增/扩展关系端点 ≥20 次真实正式调用；关系写/读按 1/5/10 并发档各 ≥100 次（写）或 ≥1000 个有效样本（读），报告成功率/错误/超时、P50/P95/P99、吞吐和资源；不得以空库/单用户/失败分母剔除求绿。 | 5.8/12.4；真实 HTTP/PG/Identity 原始样本与统计。 |
| REL-PERF-03 | 同步/增量规模：在真实 500 成员群及大关系 fixture 下测 v5 关系片段/分页/BFF 2MiB 上限、重试和资源；v5 token/关系片段载体已由 6.9 提供，5.7 功能验收完成；2MiB/500 成员规模仍须在 12.4 执行，不用旧 v4 数据代替。 | 5.7/12.4；真实 sync v5/PG/Realtime。 |
| REL-UI-01 | 真实打包 Electron 的 G2-B/C/E 页面：联系人/新朋友/黑名单真实列表、待处理计数、空/加载/错误/重试、资料缺失占位；不假空/假 0/假用户；键盘/焦点/轮询/缓存与 G2 合同一致；数据来自真实关系/Identity 读取。 | 11.5/11.13/11.15；真实 Electron 截图/录屏/IPC/网络证据。 |
| REL-UI-02 | 真实 UI 操作申请发送/接受/拒绝/取消、备注、解除好友、拉黑/解除：成功/失败/403/404/409/503 显示真实结果，不乐观恢复；重复点击不产生额外副作用；被拉黑方不显示显式 blocker；键盘/ARIA/对比度/390px/桌面断点满足 G2 UI 合同。 | 11.5/11.13/11.15；真实后端+Electron、可访问性证据。 |
| REL-UI-03 | 多端收敛 UI：双设备/重连后通过统一同步 v5 或权威查询刷新联系人/申请/黑名单/备注；分页失败/未完成不显示空/假删除；离线/请求失败保留旧集合与真实进度；重试可恢复；不依赖未授权客户端本地伪装。 | 11.2/11.5/11.15/5.7；真实双设备/打包 Electron、sync 证据。 |
| REL-UI-04 | Electron 安全边界：renderer 不接触长期 token、不能访问内部服务端点、管理员批量导入不在允许列表、任意 host/路径/未知 query/超限参数被拒；账号切换/登出清理关系缓存、token、连接与 pending；sandbox/CSP/nodeIntegration 不退化。 | 11.13/11.15；真实 Electron/Preload/Main IPC 负向与安全扫描。 |

## 5. 迁移、故障与执行方法

1. **规则/单元**：关系对归一化、排序/游标编解码、状态机、变更事件组合、长度/权限校验均先用可失败测试固定预期，再作用于不同合法输入/并发序列；不能在纯函数测试通过后宣称真实关系权限通过。
2. **真实集成**：5.2 先验证 0009；5.3-5.6 使用真实 PostgreSQL/Identity/Redis/HTTP 并独立连接核对行；5.7 使用真实 v5 sync/Realtime；5.8 执行并发、隐私、故障和 UI 关联测试。每个用例先保留失败基线（若存在），不修改断言求绿。
3. **真实故障**：停止/恢复 Identity、拒绝网络、停/重启 Collaboration/Realtime、数据库错误/事务回滚、发布/读取窗口；禁止用 mock/内存替代依赖。记录失败分母、重试/恢复窗口、数据副作用和数据库最终状态。
4. **独立验收**：5.8 自测后，由未参与实现的新独立 Agent 在真实 revision/环境重新执行核心子集、复核所有断言/证据/DB 终态并签署最终报告；自测报告不是最终结论。`passed` 不自动授权提交/发布/归档/放宽范围。
5. **性能与 UI**：REL-PERF-* 与 REL-UI-* 的最终门槛/窗口在对应实现阶段和 12.4/11.15 冻结；本计划冻结用例和最低预算，不能拿未执行的 UI/性能用例抵消关系接口失败。

## 6. 退出条件与交付

- [ ] 契约/计划已冻结并由 OpenSpec design 链接；5.1 覆盖校验输出无缺失 endpoint/Requirement/Scenario/case 引用。
- [ ] 5.2 前向迁移在真实 PG 完成，旧关系/申请/备注/黑名单保持不变，新表/索引/权限/无外键/重复迁移验证通过；5.3-5.6 所有写路径在关系事务中写入 owner 版本和变更日志。
- [ ] 全部关系端点（22 个方法/路径）有真实实现与负向/权限/并发证据；批量导入的平台管理员内部校验已由 Identity 权威实现并被 Negative 测试证明；没有普通用户自助导入/自定义 owner 的旁路。
- [x] 5.7 在 6.9 提供的 `/v1/sync` v5 token/关系片段载体上完成双设备/节点切换/分页失败/撤销验收；REL-PERF-03 规模/2MiB 与最终独立验收仍待 12.4/12.11。
- [ ] REL-GATE-01/02、REL-FAIL-*、REL-CONC-*、REL-PERF、REL-UI 和真实 Electron 证据按预算齐备；无未批准的失败/阻塞；失败分母和限制完整。
- [ ] 结果只由未参与实现的新独立 Agent 按本计划签署 `passed/failed/blocked`；本文件、5.1 报告和覆盖校验不是最终验收通过声明。

## 7. 用例 ID 定义与任务映射

下表列出本计划定义的全部用例 ID，便于独立验收按 ID 追踪；每项均已在上文出现。

| 用例 ID | 任务 | 主要范围 |
|---|---|---|
| REL-MIG-01 | 5.2 | 真实 PG 升级/数据保持/结构/权限 |
| REL-MIG-02 | 5.2 | 新表约束/负向/旧数据 |
| REL-REQ-01..06 | 5.3 | 申请生命周期、查询、反向/幂等/权限/依赖 |
| REL-FRIEND-01..06 | 5.4 | 好友列表/指定/ID/isFriend/增量/快照/分页 |
| REL-REMARK-01..03 | 5.5 | 备注、解除好友与日志 |
| REL-BLOCK-01..05 | 5.6 | 黑名单原子语义/隐私/查询/并发 |
| REL-BATCH-01..04 | 5.5 | 管理员导入、批量更新、事务/并发 |
| REL-GATE-01..02 | 5.4/5.6 | 单聊/群好友门禁与历史 |
| REL-SYNC-01..04 | 5.7 | sync v5 关系片段、双设备、失败、撤销 |
| REL-CONC-01..04 | 5.3/5.5/5.6/5.8 | 并发终态/反向/block/批量/版本 |
| REL-SEC-01..03 | 5.8 | 权限、隐私、日志/错误安全 |
| REL-FAIL-01..03 | 5.3-5.8 | 依赖、数据库、重启恢复 |
| REL-PERF-01..03 | 5.8/5.7/12.4 | 索引、预算、同步规模 |
| REL-UI-01..04 | 11.5/11.15/11.13 | G2 入口、操作、收敛、Electron 安全 |
