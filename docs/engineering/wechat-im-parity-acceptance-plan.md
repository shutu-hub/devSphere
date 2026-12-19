# 微信式基础 IM 最终验收计划

日期：2026-12-17；状态：**已执行最终独立验收**；结论与范围/未验证限制见 [最终验收报告](evidence/wechat-im-parity/final/20261217-final/REPORT.md)（passed，仅限 Lead 定义范围）。本计划继续作为验收基准；报告 §7 列出的 Lead 收尾项（OpenSpec tasks/README 等）在用户审核后按授权处理。适用目标见 [执行计划](../refactor/wechat-im-parity-plan.md) 与当前 goal：在已实现/自测的 BIGINT 雪花 ID、无外键基线上，完成联系人/好友申请/备注/黑名单/好友门禁、群资料/成员/角色/禁言/转让/退出/解散、单聊只读、会话置顶、撤回、文件/图片/文件消息、群头像、个人表情收藏与同步 v4、真实同步/实时/Electron，并用真实 PostgreSQL/Redis/NATS/MinIO/Electron 做链路、故障、安全、SQL EXPLAIN 与 P99 验收。本计划是对各 change 验收计划的最终汇总补充，不替代其冻结断言。

依据：[验收标准](acceptance-standard.md)、[开发规范](development-standards.md)、[G2 验收计划](g2-contacts-groups-acceptance-plan.md)、[置顶验收计划](im-conversation-pin-acceptance-plan.md)、[Files 验收计划](im-files-acceptance-plan.md)、[表情验收计划](im-stickers-acceptance-plan.md)、[群聊布局验收计划](group-chat-layout-acceptance-plan.md)、[ID 验收计划](bigint-snowflake-ids-acceptance-plan.md)、[P1 核心验收计划](p1-core-acceptance-plan.md)、[环境注记](../refactor/wechat-im-parity/research/08-environment-notes.md) 与 [Lead 裁决](../refactor/wechat-im-parity/phase-1-decisions.md)。各 change 的规格/设计/验收计划是行为事实来源。

## 1. 冻结范围

**功能（必须实现/验证）**：精确用户名加好友、好友申请状态机、双向好友关系、私有备注、拉黑/解禁、好友门禁（新 direct/新消息/群创建/邀请）、群创建/邀请、群资料/公告、owner/admin/member、个人禁言、全员禁言、管理员任免、群主转让、退出/移除/解散、单聊好友解除后的只读历史；每会话置顶/取消置顶与客户端排序；既有撤回语义及其文件引用生命周期；图片/文件/sticker 单文件消息、Files 独立服务、读 grant 30s 窗口、对象存储/GC/引用事件；群头像；个人表情收藏（我的表情）、自上传图片、Unicode emoji、账号隔离本地最近使用；sync v3/v4、WS v2→v3、Electron Main 安全边界、真实 UI 与无障碍；**群聊消息/群基本信息按用户 2026-12-17 提供的参考布局重构**（常驻右侧群信息侧栏/成员网格/真实资料与管理，Web-only）。

**非本次功能（如实记录）**：DND/通知/离线推送、语音/视频/RTC、消息搜索/编辑、Social、支付/小程序、公开群/二维码/邀请链接/入群审批、群聊备注、我在本群的昵称、群系统消息、命名 custom emoji/shortcode、表情 pack/商店/导入分享、语音消息、生产发布/签名分发。禁止为了“全部完成”在实现中偷偷扩展这些能力；参考布局中这些项目不渲染假入口。

**变更顺序/事实来源**：

| 顺序 | Change | 当前状态（2026-12-17 计划编写时） |
|---|---|---|
| 基线 | `bigint-snowflake-ids`、`im-no-foreign-keys` | 已实现并自测；ID 独立复核有旧阻塞项，无外键待最终统一复核 |
| 1 | `g2-contacts-groups`（0003/0004，sync v3） | 后端/Realtime/Web 实现并自测、真实 Electron 回归通过；最终性能复验/独立验收待做（4 项 core P99 的分类与复验见工作负载分类） |
| 2 | `im-conversation-pin`（0005） | 后端/Web 实现并自测、真实 pin E2E 3/3；性能采样/独立验收待做 |
| 3 | `im-files`（Files 0001，Collaboration 0006，WS v3，群头像） | Files/平台/Identity/Realtime/Collaboration/Web 已实现并自测；live 0006/WS v3；最终性能/独立验收待做 |
| 4 | `im-stickers`（0007，sync v4） | 实现与离线/临时库测试完成；live 0007/sync v4 已切、Files favorite 链路通过；Web E2E/最终性能/独立验收待做 |
| 5 | `im-group-chat-layout`（Web-only 群聊/群信息布局） | 用户参考布局后设计/UI 合同/验收计划冻结；待实现 |

最终验收只能针对所有已应用迁移与代码的**同一最终 revision/工作树指纹**；前置 change 未完成时只能对已完成部分给出结论，不能把“计划/实现者自测/中间 revision”宣称为最终 `passed`。

## 2. 前置与证据规则

- 最终工作区必须是当前用户授权的未提交/未跟踪状态；记录 HEAD、完整 diff/untracked 文件 SHA-256 清单、时间、工具链/Rust/Node/Electron 版本、容器镜像 digest、端口/卷/网络归属；不输出 `.env`/秘密内容。证据目录：`docs/engineering/evidence/wechat-im-parity/final/<attempt>/`，各 change 下已有 attempt 目录可作输入，但最终必须重跑关键子集并标明可复用的有效范围。
- 真实依赖：PostgreSQL、Redis、NATS/JetStream、Identity、Collaboration、Files、MinIO、Realtime Gateway A/B、Router、Outbox Worker（各真实容器/进程），以及真实打包 Electron 从普通 ACL 临时路径启动并保持 sandbox；禁止 `--no-sandbox`、mock、SQLite、内存替身、固定 HTTP 成功、只改断言求绿。不得触碰其他项目容器/卷/端口；不得用 `19000/19001` 等其他项目资源。
- 当前所有新增表/字段遵守 BIGINT 雪花 ID、无外键、无冗余/重复文件元数据；迁移必须可 fresh、升级、重复和失败回滚，runtime 角色不能 DDL；所有已执行迁移版本、FK/UUID 计数、runtime 授权、索引与孤儿检查作为证据。
- Electron/API/同步测试必须使用真实认证、真实服务、真实数据库/对象存储；OS 文件对话框等不可稳定自动化的外部 UI，只能在明确边界内使用受控真实文件选择适配，不能替换 Files 业务/权限/字节。所有此类适配必须在报告中列出。
- 证据包含：命令/退出码/完整原始日志、观察窗口、独立 DB/Stream/Redis 查询、失败/错误分母、资源采样、UI 截图/对比度/键盘记录、失效条件和已知限制；证据不能包含密码/token/grant/DSN/敏感文件名。
- 运行进程与源码/二进制绑定：最终性能/验收必须记录每个服务容器的 `/proc/1/exe` readlink + sha256，并与同一冻结构建的 `/target/debug/<bin>` 哈希一致；禁止在服务运行/冻结后继续向共享 target 构建，验证测试使用隔离 target。若 target 被覆盖或 exe 显示 `(deleted)`，须重建/重启并重新采集（2026-12-17 `final-freeze/20261217-01` 已采集当前绑定与哈希；后续变更必须重新冻结）。

## 3. 验收矩阵（最终独立 Agent 必须覆盖）

### 3.1 基线与迁移

- Identity/Collaboration/Files 数据库 migration 版本、全部迁移 fresh/已有数据升级/重复执行、无外键/无 UUID、主键/UNIQUE/CHECK/部分唯一索引/普通索引、runtime/migrator 权限、迁移失败回滚。最终版本至少覆盖 Identity 0001–0002、Collaboration 0001–0007（若 stickers 已完成）、Files 0001；不得修改早前迁移来修失败。
- 旧 direct active pair 补 friendship 幂等且历史不变；G2 0004 owner preflight 失败中止；pin 0005、room avatar 0006、sticker 0007 顺序与前置数据保持；无未授权数据清理。
- 独立连接核对关键不变量：无好友不能新建 direct/新消息/群邀请；block 与 friendship/pending/remarks 不变量；group 恰一 active owner；disbanded 无 active 成员；favorite 墓碑/活跃集合一致；Files 引用保护对象，GC 不删有引用文件；Outbox schema 2/事件白名单。

### 3.2 API/业务/权限

- 联系人/好友申请/备注/黑名单的真实 HTTP、两方向/反向自动接受、并发终态、重复/冲突/幂等、block 原子性/隐私/历史保留；好友门禁与原 ACK 优先。
- 群创建/邀请/500 上限、资料版本/权限矩阵、角色变更、个人/全员禁言、群主转让/竞争、退出/移除、解散/survival/snapshot、事件最小化（仅成员集合变化写单条房间级事件），角色/资料/禁言无虚假 Outbox/WS 事件。
- Pin API/同步/重入默认/版本合并/排序；设置不改变消息/已读/权限/时序。
- Files 上传（真实 MinIO、流式/已知长度/25MiB/5MiB/单请求/取消/失败清理）、元数据/字节/缩略图/Range/ETag/安全头、读 grant 格式/TTL 30s/无回调/会话撤销/取消/旧 grant 窗口、无 owner 永久豁免、未绑定预览仅 owner、绑定后所有读取需 grant。
- 图片/文件/sticker 消息预生成 message_id + 事务外 Files reserve + 本地事务/Outbox/ack、同键 ACK 优先/异内容冲突、撤回释放 message ref、群解散 room scope release 同时覆盖 message/room_avatar 且不释放 favorite、成员/好友变化不释放消息 ref、重入/历史/朋友门禁真实组合。
- 群头像设置/替换/清空/profile_version/sync 字段/引用/读取授权；不得暴露对象 key/URL/文件元数据填充到 sync/消息。
- 表情收藏添加/取消来源（当前可见 sticker 消息或本人上传 sticker；排除普通 image）、墓碑/版本并发、重新收藏、Files reserve/confirm/release/verify/GC、grant context、离开/撤回/解散后收藏仍可读、取消后新请求拒绝、发送 owner 或活跃收藏、普通 image 不加入；sync v4 收藏页完整枚举/失败保留。

### 3.3 同步/实时/协议

- `/v1/sync` v3/v4 共享 token 与 room after_change：真实 contacts/friend_requests/blocks、rooms/control、sticker_favorites 页完整枚举、keyset、limit+1、reset_required、失败/取消/非法页不假空、旧 token 明确重置；不新增 HTTP 联系人/黑名单/收藏列表/第二同步，不依赖联系人/收藏 WS 帧。
- WS：G2 仍 v2；Files 后 v3 子协议 gate（缺失/错误在 ticket 消费/租约前 HTTP 400 `unsupported_protocol`，101 回显、帧/ready version=3、旧 v2 拒绝、新帧/未知帧处理、重连收敛）；Router 不消费 Files 流，Outbox->Files stream/DLQ/ACL 真实；角色/资料/禁言变化无 WS 广播；disbanded 空成员快照与 fail-closed 路由。
- 2MiB 真实最坏页：BFF 稳定 502 `sync_response_too_large` 无 token/页段、不推进 cursor；Electron/Web 保留旧集合/cursor，同一 cursor 有界递减 limit（最小 1），其他 5xx 不触发；最小仍失败真实错误；不截断/不无限重试/不假成功。HTTP 旧客户端无版本 gate 的残余风险记录在报告。

### 3.4 UI/Electron/无障碍/安全

- 真实打包 Electron：S1/S2/S6 既有回归仍通过；G2 页面（通讯录、新的朋友、添加朋友、资料/备注/黑名单、建群/群信息/群管理、单聊只读/群禁言）、pin、Files 文件/图片/群头像/读取、Stickers 表情/我的表情/最近使用/添加来源；真实注册/登录、切换账号、cancellation、401 refresh 单飞、pending、历史/重连/reset、错误/冲突/离线/空/加载状态。
- 真实验证所有新增 UI 文案、aria 名称、状态文本、键盘焦点/Escape/焦点归还/IME、约 44px、对比度 ≥4.5:1、reduced-motion、390px/960×640/1280×800/1440×900 无横向溢出；不使用假用户/假头像/假收藏/假未读数/假系统消息。
- Main/Preload/CSP/导航/新窗/权限/可信 frame/参数验证不退化；token/refresh/WS ticket/file grant/对象 URL 不进入 renderer，renderer 不直接访问 Files/MinIO；文件字节仅经窄 IPC/受控通道；图片预览仅使用已批准 `img-src 'self' data: blob:`，不得放宽 connect-src/脚本/沙箱；权限撤销/退出/账号切换取消任务并清理。
- 文件对话框等 OS 边界若使用受控适配，必须在报告中列出并验证其不改变文件字节/授权；禁用以 mock 业务替代真实 Files。
- 群聊参考布局：宽桌面群聊主区与常驻群信息侧栏并排，真实群名/成员数、成员搜索/网格/添加/移出、群资料/头像与现有管理；960–1279px 可收起/Sheet、390px 全屏 Sheet；范围外参考字段不渲染假入口；真实 Electron 截图/键盘/焦点/对比度/无横向溢出与既有 G2/Files/Stickers/聊天回归全部通过。

### 3.5 故障、并发、安全

- 真实重启/停止/恢复至少两轮覆盖 Identity/Collaboration/Files/Realtime/Router/Outbox/Redis/NATS/PostgreSQL/MinIO；观察窗口与最终服务健康/队列/连接/对象/DB 状态；故障后已提交消息/文件/收藏/引用/租约/游标/重放正确、无重复业务消息、无丢失对象被误删。
- 故障注入 Files reserve 不可用、MinIO 不可用、NATS/stream/DLQ 不可用、Identity session revoke、Files/worker 崩溃、grant 过期/会话撤销、取消收藏/撤回/解散/移除并发、群转让/解散竞争、500 成员/多组共享成员并发、Outbox/Router poison 与 DLQ、慢客户端/背压、sync 2MiB 最坏页；不能用响应伪造故障成功。
- 安全负向基线：无好友放行、block 绕过/隐私泄漏、越权群操作、陈旧 epoch/ACL、旧 token/旧 WS 协议接受、文件 ID 不可猜授权、grant 绑定错误/过期后读取、取消后新授权、无引用对象误删、renderer token/grant/任意 URL、跨账号缓存/本地最近使用泄漏；按预期失败并保留 exit/失败分母。安全审计/越权/注入/畸形 JSON/超大 body/文件类型欺骗/危险文件名至少覆盖冻结规格要求。

### 3.6 性能与观测

- 所有新增/受影响运行时 SQL 的真实 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；按 G2/文件/表情设计与研究 07 的种子规模（至少 5 万用户、2 万房间、100 万消息、30 万成员、251k friendships/100k remarks/100k pending+blocks、25 万 Files/收藏墓碑/热点等，具体以各验收计划冻结值为准），无未批准大表 Seq Scan/无界排序/OFFSET；点查/索引范围目标 P99 ≤5ms、多表/同步页 ≤10ms（或各 change 冻结的等价值）。
- 核心 JSON 接口 1/5/10 并发档每档 ≥1000 有效样本（至少每接口 20 次正式调用；核心 ≥100 次功能复验），报告 P50/P95/P99、吞吐、错误/超时/取消分母、资源/锁/连接；JSON 硬门槛 P99 <100ms、核心目标 ≤50ms（以既有验收标准/各计划冻结为准）；字节上传/下载与 JSON 分开测量。
- **性能负载分类（Lead 2026-12-17，依据真实测量）**：核心接口目标在 **(A) 独立房间/用户/群的接口级容量场景**测量；同时必须执行 **(B) 单热房间并发压力场景**，单独报告 P99/吞吐/锁等待/Outbox 积压/连接池限制，作为已记录容量约束，不能用 A 类结果替代 B 类，也不得删除 B 类。阈值数值不因分类调整；B 类受房间行锁与顺序一致语义影响可能超过 ≤50ms，必须如实报告实际值、失败分母和原因，不能宣称 B 类满足核心目标。G2 follow-up 的 48k 原始运行和 Verification 的 clean1–3/独立 invite/send 运行保留作为该分类的根据；最终公开结论必须同时列出 A/B 两类结果、对应 workload、v4/final revision 的复验状态与是否满足各自门槛。
- **后台维护查询类 C（Lead 2026-12-17，依据 Verification SQL P99）**：Files GC 候选选择、未确认预留对账扫描等后台批量维护查询不属于用户在线点查/列表；该类使用独立预算 **100k files/195k refs 代表性种子下 P99 ≤50ms**，当前实测 `gc_ready_unbound` 37.974ms、`gc_ready_released` 21.340ms，保留原始分布/样本与失败分母，必须单独列在最终报告；用户在线 JSON/SQL 门槛不因此放宽。若后续调整 GC 批量/索引导致 >50ms 或影响在线延迟，须优化/复验；GC 的耗时/锁与资源需与在线查询分开报告。
- 观测/日志不泄露 token/grant/DSN/文件内容/对象 key/本地路径；错误码/请求 ID 足够定位；指标低基数；验证负载后资源/队列/连接回落或解释。

## 4. 执行顺序与独立性

1. Lead/服务 owner 完成所有 change 实现、迁移、自测及各自真实链路证据；G2 的 SQL/EXPLAIN/P99、根 fixture、Web/Electron 和 Files/Stickers 的跨服务接口缺口必须先关闭或在报告中明确 blocked；相关代码/测试冻结。
2. 生成最终 revision/工作区指纹、环境/迁移/健康/容器状态基线；确认运行时不自动迁移，数据/卷/服务归属。
3. 最终独立 Agent（**未参与任何实现、设计实现或实现者自测组织**的新 Agent）按本计划与各 change 验收计划执行/重跑关键真实子集，独立连接核对 DB/NATS/Redis/MinIO/HTTP/WS/Electron 终态；可使用既有有效证据但必须标明复用边界，不得复用旧 UUID/pre-ID 证据或旧 revision 的 UI/性能数字。
4. 汇聚最终 report、失败/阻塞项、证据清单、秘密扫描、已知债务。结论只能是 `passed`/`failed`/`blocked`，任一必需项失败/阻塞不被其他项通过抵消；pass 不等于提交/推送/归档/生产授权。
5. Lead 仅在结论成立后更新 AGENTS/README/执行计划/证据索引并交付用户审核；如失败，保留原始失败证据并修复后重跑。

## 5. 已知残余/需要最终 Agent 明确记录的事项

- **ID 基线旧阻塞（Lead 2026-12-17 范围决定）**：Electron 主机启动问题已通过“打包后复制到普通 ACL 临时路径”绕过并用于真实 E2E；旧 UUID 数据库已被用户授权销毁，无法在原旧库上重演拒绝日志（pre-reset schema 快照仍保留），该项以 **waived/unverified（旧库已销毁）** 记录，不伪称已验证；旧 S7/P1 最终验收不在本程序执行/不宣称，当前程序最终验收以当前 BIGINT 基线为准；ID 生成器 1/5/10×100k 预算与 ID 负向基线由 Verification Phase 2 补测/或报告 blocked。最终 Agent 必须如实列出这些范围和未验证项。
- **HTTP 客户端版本**：WS 在 Files 后有 v3 gate，但 HTTP `/sync` 未加客户端版本 gate，依赖同窗口升级；旧 HTTP 客户端可能读到新字段/类型，残余风险进入报告。
- **2MiB 最坏页**：合法内容可超过 2MiB；当前方案为 BFF 明确 502 + 客户端有界降 page limit。最终验证必须覆盖确有超限页及客户端行为，不把“正常页小”当最坏情况。
- **隐私债务**：原始图片保留 EXIF/GPS（缩略图去元数据）为已记录债务；病毒扫描/配额/限流/用户删除不在本轮；收藏无数量上限/限流。最终报告不能宣称这些已实现。
- **S7/旧验收证据**：旧 UUID S1–S6/S7 结果仅为历史；最终以本计划与各 change 的当前 revision 证据为准。旧 G2 “群头像后置”等早期表述已被 Files 变更覆盖，以最终实现和当前合同为准。
- **最终程序的未验证规模/旧基线限制（Lead 2026-12-17，Phase 2 后）**：本程序最终验收以用户 goal 的功能、真实依赖链路、SQL EXPLAIN/P99、核心接口 P99、两轮故障/恢复与最终独立验收为准。_files GC worker 在 100k 对象/短宽限隔离实例下的吞吐与资源_、_Snowflake 生成器 1/5/10×100k 微基准与 ID negative baseline_、以及_完整 S4 WS/DLQ/poison/在途故障 fixture 在最终 revision 的全量重跑_未完成，须在最终报告作为**未验证限制**如实列出，不宣称通过；不阻止本程序对已完成并在范围内的真实功能/性能/两轮故障验收签字。若用户要求生产容量、旧 ID baseline 或完整 S4 故障矩阵，须另开窗口补测。旧 UUID DB-rejection 与旧 S7 按前条 waived/未宣称。
- **文件/表情未实现前置时**：相关 change 的验收只能 `blocked`，不得用 G2 或部分 Files 证据替代；最终日期以实际完成时的报告为准。

## 6. 最终退出条件

- [ ] G2、pin、im-files、im-stickers 各 change 的 proposal/design/specs/tasks/验收计划与实现、迁移、证据一致；OpenSpec `validate --strict` 通过；必要的任务勾选在真实证据成立后更新。
- [ ] 真实迁移/fresh/升级/重复/权限/无外键/无 UUID/索引/约束、真实 PG/Redis/NATS/MinIO/Electron 链路、安全负向、故障/重启、UI/无障碍、同步/实时/文件引用/收藏生命周期均通过冻结规格。
- [ ] 全部受影响运行时 SQL 有代表性种子下 EXPLAIN 目标与 P99 预算证据；A 类核心接口 1/5/10 样本/失败分母/资源/锁/连接满足门槛或明确未满足并失败；B 类单热房间压力独立报告实际限制；不能以自测或一类结果替代另一类。
- [ ] 最终独立 Agent 使用最终 revision/环境证据签署 `passed`/`failed`/`blocked`，列出所有复用/未测/waived/残余；通过不自动授权 Git 操作/发布/归档/生产。
- [ ] Lead 完成文档/AGENTS/README 状态更新和用户交付说明；未完成/失败项如实保留。
