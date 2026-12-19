# 同频（Syncwave）设计加固：正常路径与最小恢复合同

日期：2026-12-15；工作分支：`refactor`；性质：本轮授权的文档修订，未实施业务代码、未验证生产能力。

关联：[设计复核：合理性与过度设计审查](design-review.md)、[完整 IM 系统目标](complete-im-system-scope.md)、[P1 核心消息链路与项目骨架设计](core-message-skeleton-design.md)、[生产级目标架构](production_architecture.md)、[技术架构与实施基线](technical_architecture.md)、[IM 源码级复核报告](im_source_research.md)、[精简设计提示词](../engineering/lean-design-prompt.md)、[开发规范](../engineering/development-standards.md)、[验收标准](../engineering/acceptance-standard.md)。

本文不再用“低于 8 分所以追加机制”的方式设计，也不保留乐观自评分作为结论。第一性原理是：用户正常动作由其 owner 一次完成；事务/约束保证事实；WS 加速展示；只有真实未知结果或故障才进入相应恢复。P1 范围仍为 Identity、Collaboration、Realtime 与 React 单 SPA 核心聊天，其他完整平台能力按阶段进入。

## 1. 正常动作表：先直走，再谈故障

| 动作 | 正常路径 | 正常完成依据 | 不默认做 |
|---|---|---|---|
| 普通 GET/列表/详情 | 认证与资源授权 → 一次主库查询 → 返回 | 查询结果与稳定分页 | 自动 retry、补偿、全量 `/sync`、通用幂等表 |
| 资料更新 | Identity 业务检查 → 一次本地事务 → 返回 | owner 提交结果 | 自动重试、跨服务事务、通用补偿表 |
| 创建/修改房间 | Collaboration 检查 → 一次本地事务 → 返回 | 房间事实及必要日志同事务 | 所有 mutation 统一重试包装 |
| 添加/移除成员 | room lock 下检查角色/当前关系 → 更新 epoch/ACL、必要日志与 Outbox → 提交返回 | 本地提交顺序 | 等待所有 Gateway 同步撤销、每帧远程鉴权 |
| 正常 message send | 一次请求 → 同房间本地事务 → 提交后原 `persisted` ACK | PG 消息事实 | 成功后再次发送、HTTP 核对、全量同步 |
| 正常 WS 正式事件 | 验证 room/epoch/ACL/floor → existing Query 缓存 merge → 展示或标 dirty | 事件身份、原 room_seq、实体 version | 每条事件触发 HTTP 补拉、第二份 normalized store |
| 正常已读 | 一次请求 → 授权/范围检查 → monotonic 更新 → 返回 | 用户级 `last_read_seq` | 默认 retry、借 read_seq 推进同步 cursor |
| 首次打开房间历史 | 一次有界 history 查询；初始空缓存取得短快照 baseline | 正式消息合并与初始化基线 | 每次 history 都重置 mutation cursor |

错误向用户/调用者明确返回。普通操作需要响应丢失语义时按该操作冻结，不自动给所有 API 套通用幂等/补偿表。只有发送结果未知时，用户显式重试或连接管理器在冻结恢复预算内复用原 `client_msg_id` 与原请求；不得把正常成功变成“提交 + 重试 + 同步”固定流水线。Outbox 是后台可靠发布职责，其真实失败重试与正常业务请求分开。

## 2. 状态与事实：每个进度只做自己的事

| 状态 | owner/语义 | 不可代替 |
|---|---|---|
| `room_seq` | Collaboration；同房间消息创建顺序 | mutation cursor、全局 cursor |
| 消息实体 `version` | Collaboration；同一消息编辑/撤回版本 | 扫描日志位置 |
| 房间 mutation cursor | Collaboration `room_events`；独立变更读取进度 | UI 展示位置、history 读取位置 |
| 用户控制 cursor/H | Collaboration `user_control_events`；房间增减、成员/ACL、隐藏/清除等控制变化 | 各房间消息进度 |
| `(membership_epoch, acl_version)` | Collaboration 权威成员关系与权限版本 | 会话认证、消息排序 |
| 用户聊天已读 | 用户级 `last_read_seq`；同用户多设备共享 | 设备送达、同步恢复进度 |
| 设备/连接 delivered ACK | Realtime/设备瞬态送达；P1 不默认持久化 | PG `persisted`、用户已读 |
| 同步 token | 设备/会话独立持有；服务端验证 | 用户级 read_seq |
| 草稿/待发/输入/连接状态 | 设备本地状态 | 正式消息事实 |

同一事实只有一个可写 owner，服务不跨库读写。P1 全部权威读取走各服务主库；不引入读副本追平协议。读副本、分片和跨服务聚合启用时再冻结追平/fence 与部分失败合同；不存在跨库全局快照。

## 3. 发送合同：一次提交与未知结果恢复

1. 在事务外完成可信 sender 的会话认证、必要的输入/外部预检；浏览器不能伪造内部用户上下文，事务内无网络 I/O。
2. 按统一锁顺序取得 room lock。查询 `(room_id, sender_id, client_msg_id)`：已有 key 时比较保存的**原 `request_hash`**，相同则返回保存的**原 minimal ACK**，不同则冲突。不因消息被编辑/撤回而改原 hash/ACK；不得从当前正文重算发送 hash。
3. 已有 key 的 minimal ACK 只证明原提交，包含冻结的原 message_id/room_id/room_seq 等必要字段，不返回当前正文、不赋予当前读取权；可信原 sender 被移除后恢复原 ACK 不等于允许新发，也不绕过身份/会话撤销。
4. 新 key 才在 room lock 下复验当前成员、禁言/角色/房间状态，分配 `room_seq`，写消息、必要房间状态、`room_events`、Outbox，同一 PG 事务提交后返回 `persisted`。
5. 消息唯一约束覆盖 `(room_id,room_seq)` 和 `(room_id,sender_id,client_msg_id)`。同键原请求冲突不得靠覆盖/新建消息解决。原 hash/ACK 的保留与键复用政策需与消息保留一起冻结。

同一房间接受串行写入；不同房间可并行。消息写入不逐个更新所有成员的会话/未读行：房间保存 last_seq/摘要，成员保存已读与可见边界，避免每条群消息 O(成员数) 写放大。

发送与 kick/禁言按房间锁提交顺序线性化：kick 前已提交的旧 M 在 kick 后到达不自动越权；kick 后的新提交必须用新版 ACL，并阻挡已移除成员。不能把旧在途内容“物理消失”当作既有合同；更强撤销屏障需另案授权与冻结。

## 4. 恢复入口与预算：独立校准，不是每条同步

### 4.1 何时恢复

| 触发 | 最小恢复动作 | 不做的扩张 |
|---|---|---|
| 首次登录/首次初始化 | 建 WS、开启有界缓冲；读取控制与目录分页，按需初始化房间 | 倾倒全部房间消息正文 |
| 断线/重连/队列满 | 重建连接，按原进度做控制/摘要校准与必要房间补拉 | 依赖进程内重放作为唯一恢复 |
| 已打开房间 seq/mutation 缺口 | 合并/去重请求，按该房间 `after_change` 补拉 | 每条正常 WS 事件 HTTP 拉取 |
| 日志/token 失效 | 结构化 `reset_required`/`reset_scope`，重建受影响投影 | 静默返回空页、清空无关服务状态 |
| Core NATS 最后事件静默丢失 | 独立轻量校准任务分批查控制/摘要，变化房间按需补拉 | 每业务操作/每消息全量同步 |
| 未打开房间变化 | 标 dirty/失效，打开时加载；校准维护必要目录摘要 | 后台持续下载全部历史 |

Core NATS 不是持久端到端送达路径；漏掉最后事件时没有下一条暴露缺口，WS 仍可能存活。TCP 可靠只覆盖已进入连接的字节，不能据此宣称没有静默窗口。此时 PG 事实/日志仍存在，问题是在线视图陈旧而非 DB 永久丢失。

恢复按批次、分页、并发、字节和时间预算执行，去重相同房间请求，失败退避有上限，缓冲超限明确终止本轮并进入恢复。周期仅用于**独立校准任务**，不得偷偷挂在每次业务操作或每条消息之后。间隔、最大陈旧窗口和预算仍待冻结；本文不虚构“立即一致”或容量数值。

### 4.2 用户控制轮次与目录

- 外部 `/sync` 使用版本化 opaque token，绑定 user/device/session 与必要权限上下文；P1 内部仅有服务控制水位，不塞全部房间 cursor，也不维护服务端 per-device 消息副本。Notifications 启用时才增加对应服务水位。
- 每轮固定可安全扫描的控制高水位 **H**，扫描 `(since,H]`；不能把可乱序提交的 identity 自增值当成提交水位。控制页/目录页/缓冲处理完成后才推进至 H；未完成或响应丢失保留旧进度，后续恢复允许重复且 guard merge。
- 可见房间目录按稳定 **room_id keyset** 分页并拉完，不能按随消息变化的最后活动时间分页或以第一页充当全列表。摘要包含 room_seq、mutation 高水位、membership_epoch/acl_version、用户已读和必要未读信息。
- 目录与摘要允许看到 **H 后当前状态**，不是 H 快照；跨页新增/移除可能由下一轮控制或校准收敛。成员状态跨源使用 `(epoch,acl_version)`/相应成员版本 guard，旧响应不能复活移除关系；旧 epoch tombstone 仅清旧 epoch，不能清新 epoch。消息用自己的实体 version，已读同 epoch 单调取最大值，不通用比较所有数字。
- 房间补拉失败与用户控制进度分别记录：推进控制 H 不冒充所有房间 mutation 已补齐。摘要的高水位只是“需要追到”的目标，不能直接写入已完成 mutation cursor。
- 跨服务聚合时明确各服务成功/失败，超时不能伪造空结果；不承诺跨服务顺序/atomic。

### 4.3 房间消息变更：复用读取模式

使用既有 messages 读取能力的 `after_change` 模式读取已有 `room_events`，保持 history 的 before_seq/after_seq 展示用途；**不为此新增独立 mutation API、第二套日志或第二个实体 store**。最终路由/字段在直接消费者合同中冻结。

- 房间 mutation cursor 与 room_seq、实体 version、用户控制 token 独立；创建/编辑/撤回/可见性变更均按日志恢复。
- 页游标 `next` 按实际 **scan log position** 推进，不取返回实体最大 version。扫描到不可见记录导致 filtered-empty 页时，也要返回可推进的 next/has_more；不能因空 items 卡死或冒充日志末尾。
- 每页检查当前资源权限、membership_epoch 与有效 floor。加入/重入/清除/保留边界组合出可见下界；旧 epoch 请求拒绝或结构化 reset，不转成新 epoch 请求。`message.updated` 带被更新消息的**原 room_seq**，避免加入前旧消息借更新事件穿过 floor。
- 初始 **empty cache** 用有界短快照读取 history + mutation baseline，已加载 history 在该快照下形成基线状态，未加载历史不冒充已经下载；基线后日志继续补拉，并合并有界 WS 缓冲。后续分页 history 读取当时的权威可见状态、只扩展显示范围，**不能跳 mutation cursor**。
- 正常 WS 直接 merge 展示，不能以“已看到某实体新 version”跨过未扫描日志；只有合同证明连续区间或补拉完成才确认恢复进度。补拉 cursor、UI 已展示 seq、历史加载位置分别管理。
- 未打开房间只保留必要摘要/dirty/失效标记；打开时按预算加载。客户端不让恢复下载阻塞正常消息展示，但必须明确尚未校准状态。

### 4.4 已读与前端单缓存

- 已读一次提交，服务端 monotonic 更新并检查当前可见范围/最新消息；旧请求不能回退已读，同用户多设备共享，设备 delivered 独立。
- HTTP history、补拉、ACK 与 WS 正式消息全部合并进 **existing TanStack Query** 单一正式实体缓存，以 message_id、原 room_seq、version 与 client_msg_id 去重/排序。没有 normalized 第二 store；Zustand 只放交互/草稿/待发/连接展示。
- 迟到 ACK 仅消除仍待发项，不能以原 ACK 覆盖较新编辑/撤回。guard 不仅比较消息 version，还阻挡旧 epoch/ACL 响应。
- IndexedDB 按账户 **account generation** 隔离，切换/退出递增代号并拒绝旧代异步读写结果回灌；旧 epoch tombstone 不影响新 epoch。持久缓存不是权限事实，受会话/成员 guard 约束。
- WS 缓冲、待发、恢复队列与内存缓存有消息数/字节/时间边界；连接对象、媒体/计时器生命周期独立清理，不能无限保留。

## 5. Realtime、Outbox 与有限保留

### 5.1 P1 单 Router 与 Gateway

P1 以单 Router 为部署基线（Gateway 可多实例），可同进程/镜像部署但职责不混淆。Router 消费持久事件并维护本地带版本成员缓存；缺失/落后时回源 Collaboration 快照，回源失败放弃该内容的实时投递，由恢复协议收敛。不要正常每帧远程鉴权，也不能陈旧 Redis 直接冒充成员权威。

事件携带原 room_seq 与提交 ACL；投递目标受 epoch、ACL、join/clear/retention floor 约束。旧 epoch 路由不得自动转投到重入后的新 epoch；未知 fail-closed。新消息的新版本必须阻挡已经移除的成员；旧合法消息迟到与新越权内容分开验收。缓存比旧事件新时使用当前授权与可见边界判定，不把旧目标列表当事实。

Gateway writer 独占 socket，每连接发送队列同时限制消息数/字节；满队列、写超时、心跳/空闲失效明确断开。连接租约带 TTL/epoch，节点退出按预算排空；不按 region 清空共享 presence。共享 NATS/Redis 客户端、本地 fanout，不每连接创建 subscriber，不跨 await 持 writer Mutex 阻塞全组。

多 Router 启用前另行冻结共享版本化投影/CAS/重建/竞争测试；同一 durable consumer 是工作分配而非广播，不能假设所有 Router 都收到成员事件。多 Router projector 不是当前单 Router 的默认前置。

### 5.2 后台可靠发布与消费者

- 本地业务与 Outbox 同事务。Worker **poll + 合适索引 + 小批量 lease/SKIP LOCKED + fencing** 领取；JetStream **PubAck** 后记录发布成功。PG 标记与 NATS 发布不是跨系统 atomic，崩溃窗口可重复发布，event_id 幂等。
- 仅有实际持久副作用的消费者创建 Inbox，唯一 event_id 与本地业务/自身 Outbox 同事务提交后 ACK；不存在无消费者的统一 Inbox 空表。Router ACK 表示本轮路由按策略处理，不表示 Gateway/客户端送达，不等待端到端 ACK。
- Core NATS 瞬时投递失败不回滚消息事实，也不无限重试每个目标；处理完成按冻结策略 ACK，客户端恢复补齐。
- 毒消息/重试耗尽先持久 **failure**（含原事件、错误、次数/状态、重放定位）再 ACK；持久记录失败不能吞掉并 ACK。DLQ 是可选组织方式，不替代持久失败证据和可控重放。
- JetStream 保留/consumer lag/重投、Outbox 年龄与租约/fencing 可观测；不声称 PG、NATS、Redis exactly-once 或跨系统 atomic。

### 5.3 有限保留与扩展路线

日志、已完成 Outbox/Inbox 和失败记录可有限保留；**P1 仍需安全清理规则**，保护未发布/未处理/有效恢复窗口，分批清理且可观察。过期 cursor 显式 reset；不要求永久保留、不用“分区后再说”取消基本清理。

P1 简单索引、poll、主库与单消息表足够作为起点。分区、LISTEN/NOTIFY、摘要索引/读模型、读副本追平、room_id 分片/Cell、热点房间独立 owner 仅在启用和实测瓶颈后冻结；不自研 Raft/Pebble，不通过加 API 副本掩盖单房间锁瓶颈。

## 6. 安全与可观测性：最小必需，生产阶段不冒领

- **P1 opaque token**：高熵 access/refresh token，Identity 存哈希、内部 sessions/verify 与必要受控短时缓存；refresh 轮换/重用检测。refresh 失败明确提示重认证是可选简单合同，不默认 token 宽限引擎；正常请求无隐式无限 refresh/retry。
- **会话撤销**：HTTP 校验与 WS 握手/固定间隔或心跳验证按冻结窗口发现撤销；不每帧远程鉴权，不依赖尚无实际消费者的 Identity Outbox/Worker。撤销窗口要测量，不能宣称零窗口。signed JWT/密钥轮换/deny-list 在实测需要且撤销可证明时再做。
- **WS 票据**：一次性、短 TTL、原子消费，绑定 user/device/session；失败不建租约。长期 token 不放 URL；票据若在 query 必须 **query redact**，代理/应用/追踪均不记录完整票据/token。
- **可信 caller**：内部接口服务身份 + caller allowlist/受控网络，清理并拒绝浏览器伪造用户头。内部服务凭证不替代资源授权。WS **Origin** allowlist、输入大小/深度/速率限制、输出转义、NATS/Redis/PG 最小权限必需。
- **登录**：带参数版本的 Argon2id/bcrypt 慢哈希、失败退避/限流、必要验证码、会话/设备管理，凭据重置撤销会话；秘密不进入仓库/日志/指标。URL 预览 SSRF、文件扫描/路径与引用生命周期在 Files 能力进入时冻结。
- **P1 基础安全日志/指标**：登录/撤销/成员权限变化；连接/握手拒绝/队列字节/慢客户端，persisted ACK/锁等待/幂等冲突，Outbox 年龄/failure/lag，reset/校准/部分失败与权限拒绝。HTTP/WS/JetStream/Core NATS 通过 trace_id/request_id/event_id 关联并脱敏，指标避免用户/消息 ID 高基数。
- **分阶段**：完整租户/组织隔离与配额、审计存储/查询/导出、mTLS、完整 SLO/告警/运行手册/HA/灾备按能力或 G3 进入；P1 必须保证用户/设备/会话作用域与跨用户拒绝。推迟不等于生产发布免测，也不能以本文宣称完整生产可用。

## 7. 可执行验收条目：保持既有高预算

以下是待实施后执行的验收条目，不是已通过记录。遵守 [验收标准](../engineering/acceptance-standard.md)：普通公开接口至少 **20 次正式真实调用**，核心接口 **百次级功能复验/千次级性能采样**规划起点，默认 **1/5/10 并发档**；具体风险预算实施前冻结，不削弱断言，不删失败，不以 mock/构建成功证明 PG/NATS/Redis 语义。

1. 正常 GET/资料/房间/成员/发送/已读与 WS merge 的请求轨迹证明无默认 retry/补偿/每条 HTTP 同步；从独立 PG 连接核对提交与 ACK 顺序。
2. 重复/同键冲突、ACK 丢失、消息编辑/撤回后重放仍比较原 request_hash/返回原 minimal ACK；被移除 sender 的旧键恢复与新键拒绝分别断言。
3. 发送与 kick/禁言并发、旧 M kick 前提交后迟到、新消息新版 ACL 阻挡已移除成员；新成员 join floor、重入 epoch、clear/retention floor、updated 原 room_seq 均覆盖。
4. 固定 H 扫描时并发新增/移除/重入/隐藏、稳定 room_id 多页、摘要 H 后状态、旧 HTTP/WS/tombstone 不清新 epoch；响应丢失与部分失败不冒充已完成。
5. after_change 创建/编辑/撤回、多页 scan-log next、filtered-empty 推进、每页权限/epoch/floor 变化、空缓存 history+baseline、后续 history 不跳 cursor；补拉进度与 UI 展示分别断言。
6. WS 正常事件不每条补拉；强制 Core NATS 丢最后事件且 WS 保持存活，观察独立轻量校准在冻结窗口内恢复，PG 无永久丢失；未打开房间只 dirty/失效并按需加载。
7. 两设备独立 cursor、用户级 monotonic 已读、迟到 ACK 不覆盖新版本、账户切换期间 IndexedDB 旧代回写拒绝、buffer 满/慢客户端/重连资源回落。
8. Outbox PubAck 前后崩溃、lease 接管/fencing、重复消费、failure 持久后 ACK、failure 存储不可用不得 ACK、安全清理/日志过期 reset、Worker/Router/Gateway/NATS/Redis/PG 重启恢复。
9. opaque token/票据重放、Origin/caller allowlist、伪造头、query 脱敏、跨用户/设备拒绝、会话撤销窗口与 refresh 失败重认证；不以未启用的 JWT/租户/HA 计入通过。
10. 单房间与多房间吞吐分开，报告调用/场景/档位成功率、P50/P95/P99、SQL/锁/连接、CPU/内存/队列/Outbox lag、失败与恢复观察窗口；无实测容量承诺。

最终验收由未参与实现的独立执行者按被测 revision/环境/fixture/命令/退出码/原始观察出结论；只能 `passed / failed / blocked`，本文不预写结果。

## 8. 证据锚点与未决项

外部项目证据仍见 [IM 源码级复核报告](im_source_research.md)：WuKongIM visibility floor/单写者/fence、Synapse/Dendrite 多 stream token/room persister、Zulip 快照与事件重叠/过期重注册支持相关方向；Centrifugo 有界连接、Mattermost 队列/重放、Stoat 每连接 subscriber 反例支持资源边界；Rocket.Chat 合并守卫、Zulip IdempotencyRequest、OpenIM/Tinode 读/送达差异是设计参考。没有任何引用替本项目证明 PG Outbox + `/sync` + Core NATS 链路，也不是完整安全/合规审计。

待冻结：原 hash/ACK 规范及保留，控制 H 的提交安全算法，分页/guard/epoch/floor 精确字段，短快照 baseline，after_change/reset 合同，独立校准间隔与最大陈旧窗口/预算，token/撤销窗口，连接队列/关闭策略，PG 总连接池与安全清理阈值。只冻结即将实施的操作和直接消费者，不要求所有后续 schema 一次冻结。

本轮由主审集成本文、[设计复核](design-review.md)、P1/生产/技术架构、规范、提示词、索引与 OpenSpec 的文档修订；仅执行文档一致性验证，不实施业务代码或生产/全仓库运行验收，不提交、发布或归档。
