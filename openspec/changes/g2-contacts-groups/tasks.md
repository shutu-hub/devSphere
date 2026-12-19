# Tasks

## 1. 前置门禁与契约冻结

- [x] 1.1 核对并记录 `im-no-foreign-keys` 已实现自测、Identity/Collaboration 当前 migration version=2 且 FK=0；记录工作树/分支基线、共享文件 owner（迁移号/sync codec/协议/共享类型由 lead 持有）和禁止提交/推送/归档边界。验证：真实 PG `_sqlx_migrations`/`pg_constraint` 查询、工作树指纹、owner 清单与无越权 Git 操作为证；旧 ID 基线阻塞项继续列入程序最终独立验收，不以本任务宣称 S7 passed。
- [ ] 1.2 冻结并写入契约测试/期望失败基线：联系人写 API、黑名单 API、群管理 API、错误码，以及 `/v1/sync` v3 的 contacts/friend_requests/blocks 页段、token 版本/reset 与无版本 HTTP 联系人列表禁止规则。验证：Rust 契约测试文件与实际失败基线存在且按预期失败，失败记录原因/退出码；真实实现后再转绿。
- [x] 1.3 冻结 G2 专用 UI Design Freeze：`docs/engineering/contacts-groups-ui-design-contract.md`，覆盖通讯录/新的朋友/添加朋友/资料/备注/黑名单、群创建/群信息/群管理、单聊只读/群禁言、加载/空/错误/权限/409/离线和真实同步等待；登记 shadcn 组件/token/无障碍/响应式；引用 Web 设计草案并按既有 UI 合同校验。验证：合同存在、链接可解析、无冲突且覆盖全部 G2 Surface。
- [x] 1.4 在现有 Collaboration 代码边界内记录联系人/群能力的模块落点、路由挂载与迁移编号（0003/0004）；只允许与本变更有直接关系的最小重构（如拆分 contacts/rooms/sync 的现有实现）。验证：计划与文件所有权明确；不做无业务收益的全仓库重写。

## 2. 数据库迁移与约束

- [x] 2.1 新增 `services/collaboration/migrations/0003_contacts_and_blocks.sql`：`friend_requests`、`friendships`、`contact_remarks`、`user_blocks`，含未处理申请无序对部分唯一、双向索引、CHECK、无 FK 与 runtime DML 授权；从既有 direct active pair 幂等回填 friendship。验证：真实 PG fresh/升级/重复迁移、约束负向、无 FK/UUID、runtime 权限、回填仅覆盖 active direct pair，既有消息/房间/群不被改写。
- [x] 2.2 新增 `services/collaboration/migrations/0004_group_management.sql`：`rooms.profile_version/announcement/status/mute_all` 与 CHECK，`room_members.role` 扩展 admin，active owner 部分唯一索引，preflight 校验 group 恰一 active owner/direct 零 owner；验证 fresh/升级/失败回滚/重复迁移、旧群默认 active、direct 群字段受限、runtime DML 与无 FK。
- [x] 2.3 更新 Collaboration `migration_contract`/`schema_contract`（迁移数、表清单、列/约束/索引/无 FK/UUID/runtime 隔离），并补充联系人关系/黑名单孤儿检查与服务负向测试；验证真实 PG 测试通过且不修改既有 0001/0002/无外键基线断言。
- [x] 2.4 审计/更新现有 P1/S3/S4/S5/S6 测试与 fixture 清理：所有 direct/group 前置按真实好友关系准备；涉及信任关系/群成员的旧断言按新权限矩阵与最小事件更新，不能以直接 SQL 绕过门禁制造通过；迁移后表/索引快照与旧数据保留证据留存。

## 3. Collaboration 联系人后端与门禁

- [x] 3.1 实现好友申请状态机：真实目标存在性（事务外 Identity）、无序用户对 advisory lock、pending 唯一/终态幂等冲突、反向申请自动接受、接受与建立 friendship 同事务、block 影响与通用失败。验证：真实 PG 并发接受/取消/拒绝/拉黑、重复/反向申请、无效用户与半写检查通过。
- [x] 3.2 实现私有备注、解除好友、拉黑/解除拉黑：原子删除双方备注/结束 pending、保留房间/历史/群、解除不恢复关系、幂等与并发；权限/归属仅 owner。验证：真实 PG 多用户数据隔离、历史未变与失败零副作用测试通过。
- [x] 3.3 在既有 direct 建房与消息发送路径加入好友门禁：已存在 direct open 幂等、新建需好友、新 `client_msg_id` 需好友；保留原 ACK 优先级与群聊不受限；事务/锁/错误码稳定。验证：真实 HTTP 与 WS 内部发送、同键异内容/同键重试、解除好友/重加好友、并发解除与发送测试通过。
- [x] 3.4 实现群创建初始成员/邀请门禁：创建者与全部初始成员当前好友、至少 1 名其他成员、最多 500 active；邀请人为 active 且与目标当前好友；新 epoch/join_seq；不追溯旧群非好友成员。验证：真实 PG/Identity 测试覆盖非好友、非成员、重复、满员、重入、失败无房间/成员/事件。
- [x] 3.5 注册联系人/黑名单写 API 与错误映射（POST 申请/accept/reject/cancel、PATCH 备注、DELETE 解除、PUT/DELETE block 等），不添加无版本联系人 GET 列表；验证真实认证、路径/参数/长度/非法 ID、越权/隐私/幂等/冲突与契约测试通过。

## 4. Collaboration 群后端

- [x] 4.1 实现群资料（名称/公告）与独立 `profile_version`：owner/admin、群名 1–60、公告 0–500、实际变化才递增、no-op 不增、不写消息/room_events/Outbox/控制流、不推进 last_seq/活动时间；direct 拒绝。验证：真实 PG 并发/版本冲突/边界/无副作用测试通过。
- [x] 4.2 实现 owner/admin/member 权限矩阵与成员操作：任免 admin、移除、退出、个人禁言/解除、全员禁言、群主转让的 epoch/acl 版本校验、唯一 owner 顺序更新、目标禁言清理；只对实际变化递增 acl_version；不写角色/禁言 Outbox。验证：真实 PG 并发、越权、no-op、1/5/10 竞争与 owner 唯一/至少一个测试通过。
- [x] 4.3 实现解散：`status=disbanded`、关闭全部 active 成员、acl_version 递增、逐成员 room.removed 控制事件、单条 room-level member.changed、消息/历史保留、后续访问失败；Router membership-snapshot 对 disbanded 返回空成员+acl_version。验证：真实 PG 事务/并发/回滚、控制事件顺序、snapshot 与访问拒绝测试通过。
- [x] 4.4 实现最小成员事件集合：创建沿用 room.created；邀请/移除退出写一条 room.member.changed+目标控制；角色/禁言/转让/全员禁言/资料不写 Outbox/控制流；核查 S4 Outbox Worker/Router schema_version=2 与消费不变，无新事件类型/路由。验证：真实 NATS/JetStream Worker/Router 计数与消费回归、事件最小化断言通过。
- [x] 4.5 注册群管理路由/DTO/错误与成员列表顶层 `acl_version`、角色/禁言/状态/资料字段；验证真实 HTTP 认证/权限矩阵/409 版本冲突/404 非成员、direct 群操作拒绝、群摘要/详情/成员响应契约与未知字段拒绝。
- [x] 4.6 对群创建/邀请/解散/转让/移除/禁言与发送并发做真实锁顺序/死锁/写放大测试（含 500 成员、共享成员同时解散两群）；验证无死锁、无半状态，必要时 set-based/升序批处理但不删除控制事件；记录锁等待/连接/事务容量。

## 5. 同步 v3、Realtime 与客户端数据

- [x] 5.1 扩展 Collaboration `/v1/sync` 与共享 token codec 到 v3：完整枚举 `contacts`、`friend_requests`、`blocks` 页段，分页/失败/完整替换语义、v2 token reset、旧 room after_change token reset；不新增联系人 Outbox、无 per-device 投影。验证：真实内部 `/v1/sync` 与 room token 集成测试、跨设备/中途变更/失败页/旧 token 测试通过。
- [x] 5.2 更新 Realtime BFF 透传/重置测试、2MiB 上限与非截断行为、sync v3 响应/错误契约；WS 保持 v2 且不新增联系人/群 WS 帧。验证：真实 BFF/Gateway/Router 与 Electron Main 最大页/旧 token/超大响应/真实重连测试通过（必要时按 Realtime 裁决采用显式同步错误码）。
- [x] 5.3 更新 Router 成员快照/缓存：角色 admin 不破坏解析；只有成员集合事件触发单条刷新；disbanded 空快照；刷新失败/版本不足驱逐缓存并 fail-closed；验证真实 PG/NATS/JetStream/Redis 的移除、解散、重启、故障注入和对已移除用户停止投递。
- [x] 5.4 在 Web 共享协议/同步校验中实现 v3：contacts/friend_requests/blocks 页段严格校验、RoomSummary 新字段与 `acl_version` 守卫、完整集合替换/失败保留旧集合、无假空；Realtime BFF 502 `sync_response_too_large` 时保留旧集合与 cursor，有界递减页 limit 重试（最小 1，不无限重试/不推进 cursor/不截断），最小 limit 仍失败显示真实错误；测试真实 Electron Main 的 2MiB 最坏页与有界回退；验证 typecheck/lint/纯 reducer 与真实 Main/Electron 回归。

## 6. Electron Main 与联系人/群界面

- [x] 6.1 扩展 Main 受控路由白名单/参数校验到联系人写、黑名单和群管理路径；保持 token 仅在 Main、401 单飞 refresh 仅一次、非法 host/路径/内部路由/超限 body 拒绝、CSP/sandbox/contextIsolation 不降级；验证 policy/security 测试和真实 Electron 回归。
- [x] 6.2 扩展 Preload/共享类型/Query 模型：联系人/申请/黑名单/房间角色/资料/成员版本守卫与完整同步合并；不建第二正式实体 store、不使用写响应覆盖无版本集合；验证 TanStack Query/类型/合并测试。
- [x] 6.3 实现通讯录工作区：真实好友列表、新的朋友、添加朋友、联系人资料/备注、解除好友、拉黑/解除拉黑、黑名单列表；加载/空/错误/并发/隐私状态；无假用户/假计数；验证真实 Electron UI 与后端终态。
- [x] 6.4 实现群创建与群信息/群管理 UI：从真实联系人建群、名称/公告、成员与角色、邀请、移除、个人禁言、admin 任免、全员禁言、群主转让、退出、解散；权限显示/禁用/确认/403/409 刷新；验证真实 Electron 多角色与后端终态。
- [x] 6.5 实现单聊好友门禁只读态与群禁言/全员禁言状态：历史可读、真实禁用原因、重新加好友/解除拉黑入口、owner/admin 豁免、pending 不丢；验证真实错误映射、键盘可达与状态文本（非仅颜色）。
- [x] 6.6 完成 G2 新 Surface 的 shadcn/Tailwind 语义 token、焦点/Escape/焦点归还/IME/44px/对比度 ≥4.5:1/reduced-motion、390px 与 960×640/1280×800/1440×900 真实 Electron 检查、截图/对比度/无横向溢出/无 CSP 错误；禁止技术说明堆 UI。
- [x] 6.7 更新/新增真实 Electron E2E：真实注册/登录双/三账号，申请/接受/拒绝/取消/并发、备注/拉黑隔离、好友门禁、建群/邀请/角色/禁言/转让/退出/解散、sync v3/reset/重连；使用真实打包 Electron 的普通 ACL 临时路径（保持 sandbox），不以浏览器或 mock 代替；记录真实依赖与证据。

## 7. 真实测试、性能、失败与证据

- [x] 7.1 建立故意失败的安全/权限基线（非好友门禁放行、block 泄漏、旧 token 假更新、旧角色越权、角色/禁言错误写 Outbox、disbanded 仍路由等）；验证按约定失败、exit 非零且不纳入普通绿灯测试，保留原始输出。
- [ ] 7.2 建立 G2 运行时 SQL 清单与代表性种子（至少 5 万用户、2 万房间、100 万消息、30 万成员、25 万 friendship、500 成员群及申请/备注/黑名单分布）；在真实 PG 执行 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，验证点查/索引范围 ≤5ms、列表/同步页 ≤10ms 目标和大表无未批准 Seq Scan/无界排序；不达标先改 SQL/索引/模型并复验，禁止小数据估算。
- [ ] 7.3 执行真实集成/故障/恢复矩阵：Identity 不可用、PG/Redis/NATS/JetStream/Collaboration/Realtime 重启、提交后响应丢失、版本竞争、移除/解散后 fail-closed、旧 token reset、同步页失败、Worker/Router 重放；保留观察窗口、独立连接核对和失败分母。
- [ ] 7.4 执行全量真实静态/构建/测试与预算：Rust fmt/build/clippy/test/真实集成、Web typecheck/lint/test/build、真实打包 Electron、核心接口 1/5/10 每档 ≥1000 有效样本与 P50/P95/P99、SQL/锁/连接/资源；覆盖原 P1/S6 回归，失败先调查记录。
- [ ] 7.5 产出 G2 证据目录（报告、revision/工作树指纹、环境、迁移/约束/索引/grants、命令/退出码、真实日志、fixtures、独立 DB 断言、预算/截图/失败基线/清单与秘密扫描）；证据不含 token/密码/票据，失效条件明确。
- [ ] 7.6 仅在证据成立后更新 `docs/engineering/g2-contacts-groups-acceptance-plan.md` 执行记录、README/AGENTS/执行状态与最终证据索引；不得把规划/自测写成独立验收通过，不宣称 S7 passed，不提交/推送/归档或生产操作。
- [ ] 7.7 由未参与实现的新独立 Agent 按 G2 验收计划在最终集成 revision 上重跑/复核关键真实证据，独立连接检查权威终态，仅输出 `passed`/`failed`/`blocked`；阻塞/失败不被其他通过项抵消。此任务完成前本变更保持 in-progress。
