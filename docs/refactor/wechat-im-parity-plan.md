# Syncwave 微信式基础 IM 功能执行计划

日期：2026-12-16；分支：`refactor`；授权：用户明确要求制定并执行计划、由 lead 自行决策、最终再审核；状态：**Phase 0/Phase 1 已完成并执行最终独立验收；结论与范围/未验证限制见 [最终验收报告](../engineering/evidence/wechat-im-parity/final/20261217-final/REPORT.md)；未提交/未归档，最终用户审核待进行**。

当前进度（2026-12-17 最终）：Phase 0 调研完成（见 [research/](wechat-im-parity/research/README.md)）；[im-no-foreign-keys](../engineering/evidence/wechat-im-parity/no-foreign-keys/20261216-apply/REPORT.md)、[g2-contacts-groups](../../openspec/changes/g2-contacts-groups/proposal.md)、[im-conversation-pin](../../openspec/changes/im-conversation-pin/proposal.md)、[im-files](../../openspec/changes/im-files/proposal.md)、[im-stickers](../../openspec/changes/im-stickers/proposal.md)、[im-group-chat-layout](../../openspec/changes/im-group-chat-layout/proposal.md) 的当前范围实现、真实依赖/live 链路、SQL/核心接口性能、两轮故障和真实 Electron/Web 验证已执行；最终 Rust binaries 已冻结，Web 最终打包/群聊参考布局（含真实 500 成员）与 500 成员管理/搜索验证通过，最终性能 A 类/C 类、SQL P99、Files/Stickers JSON、字节预算、100k 真实 MinIO 对象、两轮 11 服务组故障/恢复已留证。[最终独立验收报告](../engineering/evidence/wechat-im-parity/final/20261217-final/REPORT.md) 结论为 **passed（仅限 Lead 定义范围）**；未验证/waived 项包括旧 UUID DB-rejection、旧 S7/P1、100k Files GC worker 短宽限吞吐、Snowflake 微基准/negative baseline、完整 S4 WS/DLQ/poison 故障 fixture 全量重跑；G2 单热房间 B 类容量限制/部分接口未单独 1000 采样、EXIF/病毒扫描/配额/限流等仍为已知债务。本段为进度叙述；详细失败/未测/waived 以最终验收报告 §5 与各证据报告为准。

关联入口：[完整 IM 系统目标](complete-im-system-scope.md)、[生产架构](production_architecture.md)、[技术基线](technical_architecture.md)、[P1 验收计划](../engineering/p1-core-acceptance-plan.md)、[开发规范](../engineering/development-standards.md)、[验收标准](../engineering/acceptance-standard.md)、[现有 G2 联系人/群聊规划](../../openspec/changes/g2-contacts-groups/design.md)、[ID 基线自测报告](../engineering/evidence/bigint-snowflake-ids/20261216-apply/REPORT.md) 与 [独立复核](../engineering/evidence/bigint-snowflake-ids/20261216-apply/INDEPENDENT-ACCEPTANCE.md)。

## 1. 完成定义

用户要的是**微信式基础 IM 的核心闭环**全部达到可真实使用、可审核的质量，而不是 demo 或若干孤立接口。完成必须同时满足：

- 单聊、群聊、好友申请与好友关系、备注、会话置顶、撤回、表情包、文件等用户点名的能力全部端到端存在；为它们所必需的群资料/成员/角色/禁言、好友请求处理、文件访问控制、同步/实时、Electron/React 界面一并完成。
- **每个功能实现前**，至少阅读 3 个开源项目的**具体实现代码**（表结构/迁移、服务逻辑、API、客户端行为、边界测试）；先写调研与适配方案，再冻结设计，再实现。不得先拍脑袋建表。
- 表结构遵守：**BIGINT 雪花 ID**（展示/传输为十进制字符串）、**无外键**、最小化字段/表、优先复用现有 `rooms/room_members/messages/room_events/user_*` 等事实表；任何新增表/字段都必须有 3 开源对照与“为什么不能复用”的证据。
- 所有**运行时 DML SQL**（现有与新增）经过代表性数据下的真实 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` 审查；查询计划、索引和实测时间达标。迁移 DDL 不做 EXPLAIN，但需 schema/索引审查。
- 接口延迟毫秒级：硬门槛和测量方法见第 6 节；不得通过 mock、假分页、跳过失败或关闭安全边界达标。
- 真实 PostgreSQL、Redis、NATS/JetStream、MinIO、Electron 和真实服务链路；每个功能有正常、并发/幂等、权限拒绝、故障/恢复和回归测试。
- 每个实施切片有 OpenSpec proposal/design/spec/tasks/验收计划；最终由未参与实现的新独立 Agent 按验收标准复核，交用户最终审核。用户已授权不中途请示；lead 对技术选择负责并记录。

## 2. 本轮范围

### 2.1 必做（用户点名与直接支撑）

| 域 | 功能 | 说明 |
| --- | --- | --- |
| 单聊 | 已有真实一对一会话 | 保持真实发送/幂等/已读/撤回/同步；新建单聊及新消息遵循好友关系门禁；历史不被误删 |
| 群聊 | 已有真实群聊 + 群资料/成员/角色/禁言/管理 | 群名、群头像、群公告；群主/管理员/成员；邀请/加入/移除/退出/解散、群主转让、单成员禁言与全员禁言；具体权限矩阵由 3 开源对照后冻结 |
| 好友 | 好友申请/关系/删除/拉黑与解除 | 精确用户名查找、申请附言、接受/拒绝/取消、反向待处理申请、好友列表与资料、解除好友；拉黑对申请/单聊/邀请的约束由调研冻结；不提供全站用户目录或模糊搜索 |
| 备注 | 私有联系人备注 | 每用户私有，不污染对方资料，不跨服务写 Identity；显示优先级与删除好友后的处理由调研和现有数据事实决定 |
| 会话状态 | 会话置顶、未读/已读 | `置顶` 指会话列表置顶（跨设备/服务端同步）；保留现有真实已读/未读语义。**免打扰在 Phase 0 后明确后置**：当前没有 Notifications/本地通知链路，只存偏好不会产生任何实际通知抑制，不应交付空设置；待 Notifications 或本地桌面通知进入时一起实现（调研见 [03-conversation-actions.md](wechat-im-parity/research/03-conversation-actions.md)） |
| 消息 | 撤回、文本、图片、文件、表情包 | 撤回语义和时限按调研/现有事实冻结；图片/文件/表情包走可复用消息与文件引用，不在消息表复制文件元数据；拒绝伪造/越权内容 |
| 文件 | Files 服务 + MinIO 真实对象存储 | 上传/下载/预览授权、文件记录/引用生命周期、删除/失效/对账边界；真实 MinIO 与访问控制；本轮不扩展异步病毒扫描/多机房 |
| 表情包 | Unicode emoji；图片 sticker；个人表情收藏/最近使用 | Phase 0 外部代码已补齐证据。首期最小模型：内置 Unicode emoji（text/plain）；独立 `sticker` 消息仅引用 `file_id`；**服务端个人表情收藏**（跨端权威，文件与对象归 Files，行为与所有者由 Phase 1 冻结）与**本地最近使用**（不同步）；不自造命名 custom emoji 目录、多 pack/共享/导入/商店/付费/reaction；不在消息里复制文件元数据 |
| 客户端 | 以上全部 Electron/React 界面 | 通讯录、新的朋友、联系人资料/备注、群资料/管理、置顶、撤回、表情包/我的表情、图片/文件收发与下载；沿用 shadcn/Tailwind 语义 token、TanStack Query、Zustand 与既有安全边界 |
| 同步/实时 | 新增状态进入现有不透明 `/sync` 与实时链路 | 不新增第二套同步/缓存；不建 per-device 投影；版本不兼容时明确重置而非静默丢状态 |

### 2.2 调研后可作为同程序后续切片纳入

以下仅当 3 开源实现都证明是基础 IM 强相关且不引入新架构域时才纳入本计划后续 Wave：

- 消息回复/引用、转发、@提及、群昵称；
- 消息置顶或群公告置顶（若用户意图/开源实现证明会话置顶之外还需要）；
- 其他在 3 开源中一致出现、且能用现有模型低成本补齐的基础交互。

### 2.3 明确不在本轮

- 语音/视频消息、音视频通话/RTC、会议、直播（需要独立媒体采集/转码/呼叫/传输体系）；
- 消息全文搜索（需要独立搜索投影/检索架构；不得用全表 LIKE 冒充）；
- 离线 OS/移动推送与 Notifications 服务；朋友圈/动态/Social；支付/红包、小程序、公众号/服务号、公开群/二维码/邀请链接、附近的人、位置/名片消息、消息编辑、云端草稿、机器人与开放平台、内容审核/反滥用平台；
- 生产部署、移动端、正式签名、归档、提交/推送（最终审核前不自行执行）。

若 Phase 0 研究显示某项被排除能力是实现用户点名功能的不可分割前提，lead 先记录冲突和最小方案，再在该约束下纳入；不得默默扩展成一个新大类。

## 3. 硬约束

1. **Snowflake ID**：所有持久业务实体/资源/引用 ID 为 BIGINT Sonyflake；JSON/WS 字符串；禁止 UUID 重新出现。纯关系表若没有独立生命周期，可用规范化复合键，不为了“每表一个 id”添加冗余列；一旦需要被独立引用则必须有雪花 ID。
2. **无外键**：任何新增或调整表不得创建 FK。现有 P1 的 10 个内部 FK 与用户新规则冲突，Phase 0 末的独立 schema 规范迁移将移除，并以事务、业务约束、唯一/部分唯一索引和孤儿检查测试替代。已有索引/约束的语义不能因去 FK 而丢。
3. **不冗余、不随意加表/字段**：一个事实只有一个可写 owner；不得在消息/日志/Outbox/文件/关系表之间无边界复制权威数据。已有的 `room_seq`、`last_read_seq`、`membership_epoch`、`acl_version` 等是带事务不变量的物化计数，保留且不因“觉得冗余”删除；新增物化字段必须证明查询收益并经 EXPLAIN。
4. **复用优先**：先证明现有 `users`(Identity)、`rooms/room_members/messages/room_events/user_control_events/outbox_events` 等不能满足，才建新表/字段。任何 schema 变更都附“3 开源对照 + 现有模型为何不够 + 替代方案比较 + 字段/索引/清理责任”。
5. **三开源代码调研门禁**：每个功能实现至少有 3 个开源项目的真实代码证据（commit、文件路径、类/函数/SQL/迁移、行为与边界）。只有博客/文档/README 不算；3 个项目缺代码证据时不得把该功能设计冻结。调研范式与候选矩阵见第 4 节。
6. **性能是验收条件**：所有运行时 SQL 的 EXPLAIN 与接口 P99 必须实测达标，不能只用估算或小数据；量测、冻结门槛见第 6 节。若达不到，先优化索引/SQL/事务边界/模型，不能降低断言。
7. **真实依赖、禁止 mock**：真实 PostgreSQL/Redis/NATS/JetStream/MinIO/Electron；真实文件链路和真实 WS/HTTP/同步链路。受控代理/时钟只在验收标准允许的边界用于故障注入。
8. **工程/安全边界**：不引入新 UI/状态框架；Main/Preload 持 token 和受控网络，renderer 不拿 token；CSP/sandbox/contextIsolation/navigation/permission 不放松；不新增任意 URL IPC/原始转发；沿用服务独立数据库、runtime/migrator 角色和最小授权。
9. **OpenSpec 节奏**：先调研、再 proposal/design/specs/tasks/验收计划、冻结设计、再代码、再真实测试与证据；设计未冻结前不动业务代码；不得通过修改冻结断言让失败变绿。用户本轮已授权无需中途选择，lead 自主决策；最终交用户审核。
10. **操作阈值**：不提交、不推送、不归档、不删除非本项目数据、不做生产部署；需要清理开发数据时只清理已归属本项目的测试/开发资源并留证。

## 4. Phase 0 调研协议

### 4.1 方法

- 只读本地 `research/repos/` 克隆（OpenIM、Mattermost、Rocket.Chat、Matrix Synapse、Openfire、Stoat/Revolt、Zulip、Tinode 等）及必要官方规格；每个被引用的克隆记录 `git rev-parse HEAD` 与路径；如仓库缺失所需实现，可补克隆/外部代码证据，仍需至少 3 个项目。
- 对每个功能，固定输出：3 项目代码对照表 → 表/字段/索引/约束 → 服务流程/API/事件/并发一致性 → 客户端行为与边界 → 可借鉴/不可照搬原因 → 适配方案（含现有表复用/最小新增/替代方案）→ 未决问题。
- 研究产物放 `docs/refactor/wechat-im-parity/research/`，一个功能一份 brief，另有一个总索引。所有 brief 必须包含代码路径/行号或可复现定位、项目 commit、关键 SQL/结构摘录和明确结论。
- **不能只看文档**：涉及表结构时必须看实际迁移/DDL/模型定义；涉及行为时必须看服务处理、校验和测试。
- 候选项目矩阵（最终以代码证据为准，少于 3 个代码实现就扩展来源）：

| 功能族 | 候选开源代码 |
| --- | --- |
| 好友申请/关系/备注/拉黑 | OpenIM、Stoat、Openfire/Tinode；Mattermost/Synapse 的关系与私聊语义作对照 |
| 群资料/角色/成员/禁言/转让/解散 | OpenIM、Mattermost、Matrix Synapse、Rocket.Chat、Stoat |
| 会话置顶/免打扰/未读 | OpenIM、Mattermost、Rocket.Chat、Matrix Synapse |
| 撤回/消息删除策略 | OpenIM、Mattermost、Rocket.Chat、Matrix Synapse、WuKongIM |
| 图片/文件/上传下载/授权 | Mattermost、Rocket.Chat、Matrix Synapse、OpenIM、Zulip |
| 表情/自定义表情/表情包/收藏 | Mattermost、Rocket.Chat、Stoat、Zulip、Matrix/Element |
| Electron/React 交互与边界 | Mattermost webapp、Rocket.Chat、Stoat 客户端；以真实代码与可访问性行为为准 |
| no-FK/索引/查询与性能 | Mattermost、OpenIM、Matrix Synapse、Rocket.Chat 的迁移与查询代码 |

### 4.2 Phase 0 必须回答的问题

- 好友请求与好友关系是一表状态机还是请求表 + 对称关系表？备注/拉黑/黑名单事实用哪张表现有模型最省且并发正确？解除、反向申请、重复申请、并发接受/拒绝/取消怎样线性化？
- 群资料、角色、禁言、转让、解散的最小字段与权限矩阵；哪些复用 `rooms`/`room_members`，哪些必须新增表/字段？群头像如何引用文件而不复制元数据？
- 会话置顶/免打扰是否存在现有 `room_members` 字段可复用？是否要为“离开后重入/删除会话”保留独立设置？排序、上限、跨设备同步怎样定？
- 撤回的时限/可见性/幂等/并发语义是什么？历史与已读/未读如何收敛？是否需要调整现有行为？
- 文件上传：服务端代理、预签名直传还是两者结合？文件元数据/归属/访问控制/绑定消息/删除清理/引用校验/失败补偿最小模型；如何避免把文件元数据复制进消息？
- 表情包：内置 emoji 与自定义表情/贴纸包的边界；pack、收藏、最近使用、消息引用各自归谁；如何复用 Files 和消息模型而不建平行存储？
- UI 在等待/失败/离线/重连/权限不足/多端并发状态下的真实表现；用现有 shadcn/TanStack Query/Zustand，不造第二缓存。
- 上述每个新增/调整表的替代方案与 EXPLAIN 预期；哪些现有查询会被触碰；是否需要补索引、是否有数据迁移/孤儿处理。

## 5. 数据模型与代码策略

- 现有 ID 基线已完成并作为唯一前提；ID 架构不回退。Phase 0/最终验收会保留并关闭 ID 基线中的阻塞证据（见 [ID 独立复核](../engineering/evidence/bigint-snowflake-ids/20261216-apply/INDEPENDENT-ACCEPTANCE.md)）；用户本轮授权把最终人工审核后移，不授权降低技术标准。
- 先冻结 holistic 数据模型，再写各 Wave 迁移；不允许 Wave 各自随意新增语义重复表/字段。现有 `g2-contacts-groups` 只作为输入，研究后若需调整/拆分/改名，先更新 OpenSpec 再实现；它的旧设计没有被当作既定 schema 直接执行。
- **Files 服务边界**：新增 Files 服务是有理由的（文件事实/对象所有权/上传授权/引用生命周期独立于聊天和历史），不是“为了微服务而微服务”。它拥有自己的库、迁移、runtime/migrator 角色和对象存储引用；Collaboration 只保存业务消息/资料中的文件 ID 与必要的业务引用，不复制文件元数据。具体接口和跨服务授权由调研/设计冻结。
- 除必要新服务外，不预建 Notifications/Social 等服务；不增加 Redis 作为事实源、不增加新搜索/消息中间件。
- 新内容类型优先复用既有 `messages` 的 `content_type`/`content` 与稳定消息契约；若需要结构化引用（文件 id、回复引用等），先证明 JSON 内约定是否足够/可索引/可验证。任何跨服务文件引用没有数据库 FK，靠消息授权、服务事务和真实负向测试。
- 所有代码保持精炼：业务规则在 owner 服务，HTTP/WS 只是适配器；不建通用 DTO 映射器、通用事件框架或新缓存层；不为每个 Service 建立无实际替换价值的 Interface/Impl。
- 新表/字段命名、类型、`timestamptz`、非空/默认值、唯一/部分唯一索引、清理条件、runtime 权限按项目规范；不使用新建/修改已发布迁移的捷径（新 schema 变化用新的显式迁移；必要的预发布基线策略由 OpenSpec 单独冻结）。

## 6. SQL、EXPLAIN 与接口性能合同

### 6.1 范围

- “所有 SQL”指目标服务运行时执行的 DML/查询语句（HTTP/WS/内部 API/BFF/Outbox Worker/健康探针/测试 fixture 触发的业务查询）以及被本轮触及的现有查询；迁移和 DDL 语句不做 EXPLAIN，但必须经过真实 PG 迁移/约束/权限验证和索引审查。
- 为每个服务建立查询清单：SQL、参数来源、调用入口、预期索引、数据规模、EXPLAIN 证据路径。任何新增查询没有清单/证据不能合并为完成。
- 用 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`（真实数据、真实参数、真实事务边界）检查计划、扫描方式、循环次数、缓冲区和耗时；不能只看 `EXPLAIN` 估算。代表性数据初始最低规模冻结为：5 万用户、2 万房间、100 万消息、30 万成员关系、25 万好友关系、10 万文件；Phase 0 可通过测量调整但只能提高不能降低到看不出问题的小样本。

### 6.2 数据库门槛

- 点查/唯一键/索引范围读取：目标 P99 ≤ 5ms；复杂列表/同步页的多表查询：目标 P99 ≤ 10ms（单条 EXPLAIN 在代表性数据与真实并发下复验；均以真实测量为准）。
- 大表（>1 万行）上不得出现未获批准的全表扫描/大排序/无界 OFFSET；必须使用 keyset、覆盖/部分索引或拆分查询。每个例外必须记录原因、数据下界和替代方案。
- 禁止 N+1、循环内查询、无界 IN/OR、跨服务 JOIN/跨库读取；并发/事务锁顺序和热行更新必须有可解释的计划和压测。
- 每个新增/变化索引必须关联到真实查询和 EXPLAIN 证据；不凭直觉加索引/字段。若目标达不到，先证明瓶颈再改模型/SQL/索引，不以“数据量小”通过。

### 6.3 接口门槛

- 所有新增/受影响的 JSON HTTP/WS/内部接口：在真实依赖、warm、真实账号/房间数据下测 P50/P95/P99、成功率分母、吞吐/错误、CPU/内存、SQL/锁/连接等待；并发档 1/5/10 个持续工作者；最终每档每接口至少 1000 个有效样本、预热后统计、全部预期成功，失败分母如实记录。
- 硬门槛：JSON 接口 **P99 < 100ms**；热点 JSON 接口（发送/ACK、好友/群资料列表、置顶、联系人/成员页面）目标 **P99 ≤ 50ms**。P99 为服务端 loopback 请求到完整响应结束（含序列化），不含客户端渲染和外部 ISP 网络；必须保留真实原始样本/计算脚本。
- 文件字节上传/下载不硬套相同 P99；元数据与授权接口按 JSON 门槛；传输按 1KiB/1MiB/10MiB 的有效样本测量首字节、吞吐、失败、取消/重连，门槛在 Phase 0 冻结并记录硬件/网络前提。禁止以文件大传输延迟作为接口 ms 级不达标借口，也不能把字节传输伪装成 JSON 延迟。
- 任何接口失败、超时、取消、并发重试语义必须与现有真相一致；不能用自动重试掩盖延迟。达到性能目标后必须重复验证，并在性能测试数据清理/重建后复验，不以缓存命中冒充持久查询速度。

## 7. 阶段与交付

### Phase 0：调研、基线审查、标准和工具（当前）

- 开启研究 agents，完成第 4 节 briefs 与总索引；研究阶段只读源码，可新增研究文档，不改业务代码。
- 查清现有 schema/索引/FK/运行时 SQL，并形成 no-FK 迁移和查询清单初步方案；建立数据种子、EXPLAIN/P99 测试方法和证据目录。定位并尝试修复 Electron 测试环境；当前已确认工作区 ACL/Windows Electron sandbox 限制可通过普通 ACL 临时路径中的真实打包 Electron 绕行，记录见 [环境注记](wechat-im-parity/research/08-environment-notes.md)，后续真实 Electron 测试使用该路径并保留安全设置。
- 交付：research briefs + feature matrix + schema/perf 基线报告 + 初步 OpenSpec 切片计划。**未完成此阶段不冻结表/接口。**

### Phase 1：综合数据模型、Slice 契约与 OpenSpec 冻结

- Lead 汇总 Phase 0，冻结功能清单/表/索引/接口/事件/同步与客户端合同；优先复用现有模型，评审每个新增表/字段。
- 建立/修订 OpenSpec changes（现有 `g2-contacts-groups` 可在保留其已冻结内容的基础上修订；新切片可如 `im-conversation-state`、`im-files-media`、`im-stickers` 等，以最终调研为准）。每个 change 先 proposal/design/specs/tasks/验收计划，再获准进入代码。
- 明确 schema 规范迁移（含现有 FK 去除）、迁移动序号、runtime 权限、互操作版本；更新 AGENTS/docs/验收预算。

### Wave 1：联系人与群（后端+同步+客户端垂直切片）

- 好友申请/关系/删除/拉黑、备注、群资料/角色/成员/禁言/转让/离群/解散、单聊好友门禁和必要 Realtime/sync/UI。
- 交付：OpenSpec、真实迁移、服务/内部 API/同步/实时与 UI、正常/并发/权限/失败/重启测试、查询 EXPLAIN 与 P99、证据。G2 的相关项在此 Wave 统一交付，不另做第二套联系人模型。

### Wave 2：会话状态与消息交互

- 会话置顶、会话排序/未读收敛（已有已读语义不篡改）、撤回行为按调研冻结；免打扰后置到 Notifications 能力；若调研确认必要，纳入引用/转发/@提及/群昵称等。
- 交付：与 Wave 1 同级的真实测试、EXPLAIN/P99 和 Electron 验证；不建重复消息/第二同步机制。

### Wave 3：Files 服务与图片/文件消息

- Files 真服务/真 MinIO、文件上线/授权/绑定/清理、聊天图片/文件消息和客户端上传/下载/预览；群头像等文件引用接入。
- 交付：新服务独立 DB/迁移/角色/健康/内部 API；真实 MinIO 集成、权限/越权/失败重试/取消/清理；元数据 P99 与大文件吞吐实测。

### Wave 4：表情包/表情与最终整合

- 按 Phase 0 调研冻结的最小模型（Unicode emoji、图片 sticker 消息、服务端个人收藏、本地最近使用）完成消息、Files 引用、同步和客户端集成；不复制文件元数据；不做命名 custom emoji 目录、多 pack/共享/导入/商店/付费/reaction。
- 完整回归、性能、故障/恢复、CSP/安全/可访问性、真实 Electron 与打包，形成用户最终审核材料。

每个 Wave 都是**垂直切片**：后端 owner、Realtime/sync、Web/Electron 和测试一起完成，避免“等全部后端完成后再补 UI”；Wave 之间可并行准备，但不能越过表/接口冻结和前序依赖。

## 8. 服务 owner 与 Agent 分工

| 角色 | 范围 | 约束 |
| --- | --- | --- |
| Lead/Architect | 范围、schema 规范、跨服务契约、OpenSpec、迁移序号、共享文件、集成、性能门槛、用户最终交付 | 不替代独立验收；不以用户授权跳过冻结/测试 |
| Phase 0 研究 agents | 按功能族只读 OSS 代码、写 briefs；覆盖好友/群、会话状态、文件/图片、表情包、UI、schema/perf | 每功能至少 3 个代码证据；不改业务代码；不凭空建表/API |
| Collaboration owner | Contacts、friendships、rooms/groups、pins/DND、消息/撤回、同步与业务 Outbox | 只修改 Collaboration 及显式分配给它的文件；共享接口由 lead 冻结 |
| Files owner | Files 服务、MinIO、文件记录/授权/清理、文件附件和归属 | 新服务边界必须由调研/设计证明；不复制文件元数据到 Collaboration |
| Identity owner | 仅在需要时提供受控用户资料/批量查询/需要的身份契约 | 不为本轮联系人/群字段随意新建 Identity 表 |
| Realtime owner | `/v1/sync` BFF 透传、WS 协议/投递、内部读取与版本处理 | 无业务 DB、不复制业务规则；协议由 lead 冻结 |
| Web/Electron owner | 所有新 Surface、受控 Main/Preload 路由与 IPC、状态/待发/同步/校验 | 只用既定 UI/缓存/安全体系；不绕过真实后端；不伪造状态 |
| Verification/Perf owner | 真实依赖夹具、EXPLAIN/P99、故障/并发、Electron/E2E 与原始证据 | 不修产品代码；发现 问题交回服务 owner；不以 mock 求绿 |
| Independent acceptance | 功能完成后的新独立 Agent | 未参与实现；结论只能 passed/failed/blocked；证据绑定最终工作树 |

同一时间不并行改同一共享文件（Cargo/package/Root route/Shared protocol/migration number）；每个文件单一 owner。研究阶段按功能族并行，实施阶段按上述服务归属并行。只有共享契约冻结后才启动跨服务实现。

## 9. 验收与证据

- 每个 Wave：真实 PG 迁移/约束/角色、真实 Redis/NATS/JetStream、真实 MinIO（涉及文件时）、真实 HTTP/WS/同步、真实 Electron/Web、失败/并发/权限/幂等/重启；查询清单和 EXPLAIN 证据、1/5/10 档 P99 证据。
- 本计划的最终整体独立验收还必须纳入 ID 基线未闭合的阻塞项（Electron 主机级启动、旧库迁移拒绝替代验证、故障矩阵、生成器/接口预算、证据 revision 绑定等）；解决或如实保留 blocked，不得用新功能通过抵消 ID/旧证据缺口。
- 证据目录计划：`docs/engineering/evidence/wechat-im-parity/<phase-or-wave>/<attempt>/`；包含 revision/工作树指纹、环境、fixture、命令退出码、原始日志、SQL/计划/P99 原始样本、测试数据清理、限制与失效条件。旧 UUID/旧协议证据继续仅作历史。
- 最终由新独立 Agent 复核并交用户审核。`passed` 不自动授权提交、推送、归档、发布或生产部署；本轮执行只到“可供用户审核”的完成态。

## 10. 风险与处理

- **范围大、跨服务多**：用 Phase 0 统一研究和数据模型、Wave 垂直切片、明确服务 owner；不一次性改全部 schema；每个 Wave 真实交付。
- **用户新规则与现有基线冲突**：无 FK 要求与现有 P1 FK 冲突 → 作为独立 schema 规范迁移处理并真实验证；雪花 ID 保持；不在新功能中重新引入 UUID/FK。
- **“3 个开源代码”证据不足**：候选项目缺某项实现时扩展仓库/用明确相邻实现对照；没有 3 个代码证据就不冻结该功能。不得只引文档。
- **性能目标**：先冻结测量与种子；不达则优化查询/索引/事务边界，必要时调整模型（仍受无 FK/不冗余约束）；不降低门槛、不以小数据通过。
- **Electron 宿主机无法从工作区启动**：Phase 0 已定位为工作区 ACL/宿主 Electron sandbox 限制；将打包产物复制到普通 ACL 的临时安装路径后真实 Electron 可运行（保持 sandbox），不得通过 `--no-sandbox` 降级产品安全设置绕过；Windows 安装路径/用户环境的最终审核仍须验证。
- **Files/MinIO 新依赖**：按真实服务接入和权限测试推进；未真正可用前不宣称文件功能完成。
- **过度设计**：每张新表/字段、每个新服务和每项新抽象都要三开源证据 + 复用评估；拒绝为假设规模预建搜索集群、多机房、通用工作流或第二缓存。

## 11. 立刻执行（无需用户再选择）

1. 启动 Phase 0 研究 agents，覆盖：联系人/群、会话状态/撤回、文件/图片、表情包、UI、schema/EXPLAIN/性能；按第 4 节产出可核查 briefs。
2. Lead 在等待研究期间审计现有 schema、FK、运行时 SQL 清单与性能测试环境；记录 Electron 启动阻塞并尝试定位。
3. Phase 0 结束后先交 lead 综合数据模型和 OpenSpec 切片冻结，再开始实现；不直接依据旧 G2 表设计开工。
4. 每个 Wave 按第 7/9 节交付真实代码、测试、EXPLAIN/P99 与证据；全部完成后由新独立 Agent 验收，交用户最终审核。
