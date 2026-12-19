# 设计复核：合理性与过度设计审查

日期：2026-12-15；工作分支：`refactor`；性质：本轮授权范围内的文档修订，不涉及代码实施，也不是对生产能力或全部仓库的验证。

关联：[低分项设计加固](design-hardening.md)、[完整 IM 系统目标](complete-im-system-scope.md)、[P1 核心消息链路与项目骨架设计](core-message-skeleton-design.md)、[生产级目标架构](production_architecture.md)、[技术架构与实施基线](technical_architecture.md)、[IM 源码级复核报告](im_source_research.md)、[精简设计提示词](../engineering/lean-design-prompt.md)、[开发规范](../engineering/development-standards.md)、[验收标准](../engineering/acceptance-standard.md)。

## 1. 复核方法与结论边界

从第一性原理出发：先说明用户正常做什么、事实由谁持有、一次操作如何完成，再说明一个真实故障为什么需要额外机制。正常路径直走，不默认重试、同步或套通用包装。

每个机制回答：

1. 没有它会违反什么业务不变量，产生什么可观察后果？
2. 更简单的现有事务、约束、缓存合并或分页是否已经足够？
3. 是 P1 真实必需、正常待冻结、启用时再做，还是前审过重？
4. 用什么真实入口、数据库终态、故障序列与预算验证？

**结论不使用乐观自评分。** 原有 7.8→8.6 等分数及复核后的 8.x/成熟度分数不是可复现证据，本轮删除其结论作用。本文仅给出设计判断、适用条件和未决项；既不预写 `passed`，也不宣称 Rust/React 目标系统已实现。范围仍是 Identity、Collaboration、Realtime（Gateway + Router）与 React 单 SPA 的核心聊天；Files、Notifications、Social、搜索、开放平台、治理、运营、RTC 等保持后续阶段边界。

## 2. 正常动作先行

| 正常动作 | 最短完成路径 | 不默认附加 |
|---|---|---|
| 普通 GET | 认证、授权、一次查询、返回 | 自动 retry、全量 `/sync`、通用幂等表 |
| 资料/房间/成员操作 | 业务检查、owner 本地事务、返回结果 | 自动重试、通用补偿表、跨系统撤销屏障 |
| 正常消息发送 | 一次发送、一次 PG 提交、提交后 ACK | 正常成功后重复提交/核对/补拉 |
| 正常 WS 正式事件 | 在既有 TanStack Query 缓存按身份/版本 merge 展示 | 每条事件 HTTP 补拉、每帧远程鉴权、第二份 normalized store |
| 正常已读 | 一次提交，服务端 monotonic 更新 | 将 read_seq 当同步 cursor、无条件重试 |

客户端缺 ACK/未知结果时，才允许按发送合同复用原键显式恢复；后台 Outbox 发布失败的预算内重试是其真实职责，不是每个业务动作的默认模板。首次进入、重连、缺口、日志失效及实际不可检测的静默丢失属于独立恢复场景。

## 3. 真实必需：不可因简化删除的合同

### 3.1 消息事实、幂等与并发线性化

- Collaboration 拥有房间、成员、消息、已读、日志和 Outbox。同一房间统一锁顺序；新键在房间锁下复验当前成员/禁言权限，分配 `room_seq`，写消息、`room_events` 与 Outbox 同一 PG 事务；提交后才返回 `persisted` ACK，事务内没有外部网络调用。
- `(room_id, sender_id, client_msg_id)` 唯一；发送时保存**原始 `request_hash` 与原 ACK，均 immutable**。编辑/撤回不能改变原发送请求的冲突判断；同键不同原请求返回冲突。
- 可信 sender 认证后，在 room lock 下先查已有 key：匹配则返回原 **minimal ACK**，不重新判断“现在还能否新发”、不带当前消息正文；新 key 才做当前成员复验。被移除后原请求结果恢复不等于获准再发或再读，也不绕过身份/会话撤销。
- 用户已读、设备/连接 delivered、用户控制 cursor、房间 mutation cursor、消息创建 seq 必须分开；已读单调、受当前可见范围约束。

### 3.2 必须纠正的两类故障判断

**Core NATS 漏最后事件**：WS/TCP 只保证已进入该连接的字节流，并不证明 Router→Core NATS→Gateway 全链路不丢。最后一条事件在 Core NATS 丢失后，没有下一条形成缺口，连接仍可能存活。后果是**在线视图陈旧**，不是 PG 已提交消息永久丢失。必须允许按预算的独立轻量校准任务发现它；不能据此给每条业务操作或每条 WS 消息加全量同步。校准间隔和最大陈旧窗口待冻结。

**旧 M 在 kick 前提交、kick 后到达**：按房间提交顺序，旧消息已在合法权限下产生，迟到本身不自动构成越权。必须阻挡的是 kick 后提交的新消息向已移除成员投递；新消息携带新版 ACL，Router 未知/落后时 fail-closed 或回源。已收到的旧消息不能靠撤销让对端“忘记”。如果产品要求撤销后绝不再发出任何旧在途内容，这是更强合同，应单独冻结同步撤销屏障、代价与验收，不能作为 P1 隐含前提。

### 3.3 新成员 floor 与跨源 guard

- **新成员 `join_floor` 必需**：重入生成新 `membership_epoch`，按加入时边界阻挡加入前历史；清除/删除与保留 floor 也参与有效可见下界。不是可推迟的安全装饰。
- 成员状态从 HTTP 摘要、控制/WS 事件和本地缓存合并时用 `(membership_epoch, acl_version)`/相应成员版本守卫；不同 epoch 不混合，旧 epoch tombstone 不清新 epoch。消息用自己的实体 version，已读同 epoch 单调取最大值，不把成员 tuple 当所有状态的万能版本。
- `message.updated` 必须携带被更新消息的原 `room_seq`，不能用更新日志位置绕过新成员 floor。成员未知或版本不能证明时 fail-closed。

### 3.4 分页恢复不是每条同步

- 用户控制轮次固定高水位 H，只扫描 `(since,H]`，完整完成后才推进控制进度；H 必须是可安全扫描的提交水位，不拿可能跳过未提交事务的 identity 自增值冒充。
- 可见房间目录按稳定 `room_id` keyset 分页，不能按不断变化的 last_message 排序分页；目录/摘要可看到 H 后当前状态，**不是 H 时刻跨源快照**。扫描后的加入/移除由下一轮控制增量或校准收敛，成员 guard 阻挡旧摘要复活/覆盖。
- 房间 mutation cursor 独立于控制 cursor、`room_seq` 与实体 version。复用 messages 的 `after_change` 读取模式消费已有 `room_events`，不必新建独立 mutation API/第二套日志。
- 每页依据实际扫描日志位置给出 `next`，不是返回实体的最大 version；filtered-empty 页仍能推进。每页检查当前权限、epoch、floor。初始空缓存用短快照 history + baseline；后续 history 仅补显示历史，不能跳过 mutation cursor。
- 正常 WS 事件直接合并；补拉确认进度与 UI 已展示位置分离。未打开房间只标 dirty/失效，按需加载，不为每条后台事件下载全历史。

### 3.5 可靠后台、安全与有界资源

- Outbox 使用 poll + 索引 + 小批量 lease/fencing + JetStream PubAck，崩溃窗口允许重复发布；仅真实消费持久副作用的消费者建 Inbox，禁止无消费者空表。毒消息先持久 failure 再 ACK；失败记录不可用不能冒充已处理。不存在 PG/NATS/Redis 的跨系统 atomic。
- 同步日志、Outbox、失败记录允许有限保留，但清理必须保护未完成发布/恢复范围；过期 cursor 明确 `reset_required`。**安全清理必需，永久保留非必需**；分区、专用归档系统按测量启用。
- P1 单 Router：本地带版本成员缓存、必要时 Collaboration 快照回源；新旧 epoch 不转投、版本未知 fail-closed。Gateway 连接/缓存/缓冲有界；慢客户端断开后恢复。
- opaque token、一次性 WS 票据、服务 caller allowlist、Origin 校验、query/token 日志脱敏是最小安全基线。refresh 失败明确重认证是可选的简单策略，无需默认引入 token 宽限引擎或每帧远程鉴权。
- 前端使用 existing Query 单缓存 merge；IndexedDB 按 account generation 隔离并拒绝旧代异步写回，buffers 有界；不新建第二个可写实体 store。

## 4. 正常待冻结：不是增加平台机制的理由

以下仍需要在对应操作的 OpenSpec/验收计划中冻结，不能假定本文已完成规格冻结：

- 原请求 hash 的规范化字段、minimal ACK 字段、幂等记录保留与键复用政策。
- 用户控制 H 的提交安全算法、目录分页与跨源 guard 的具体字段、分页中响应丢失与部分失败语义。
- `after_change` 的 cursor/分页/过滤、初始短快照 baseline、日志过期 reset scope、各类 floor 的精确包含/排除边界。
- 校准间隔、最大在线陈旧窗口、轻量批次/并发/字节/时间预算与失败退避；周期只属于独立校准任务。
- token TTL、受控缓存/会话撤销窗口、refresh 失败产品体验、队列消息数/字节数、写超时/关闭码。
- PostgreSQL 总连接池、单房间锁等待、Outbox/JetStream lag、有限保留和安全清理阈值。

不要求所有后续服务 schema 一次冻结；只冻结即将实施的操作及直接消费者合同。普通操作不为“也许响应丢失”自动新增重试与补偿框架。

## 5. 启用时再做与前审过重

| 机制 | 判断 | 触发条件/边界 |
|---|---|---|
| PG 事务、提交后 ACK、原 hash/ACK、join floor、版本 guard、恢复日志 | 真实必需 | P1 核心正确性 |
| 单 Router 本地成员缓存/回源、P1 全主库读取 | 当前基线 | 不依赖读副本及时追平 |
| 多 Router projector/共享版本投影 | 启用时再做 | 多 Router 前先冻结竞争、传播、重建，单 durable consumer 不是广播 |
| signed JWT/本地验签/密钥轮换 | 启用时再做 | Identity 校验实测瓶颈且撤销方案可证明 |
| 读副本追平/fence | 启用时再做 | 启用读副本时；P1 全主库不引入 |
| 分区、LISTEN/NOTIFY、摘要索引、分片/Cell | 启用时再做 | 实测扫描、写入或保留维护瓶颈 |
| 完整租户隔离/审计平台、mTLS、完整 SLO/HA/灾备 | 对应能力/生产阶段 | P1 保留可信身份、基础安全日志/指标；不得据此宣称已生产可用 |
| 独立 mutation API、normalized 第二 store、per-room token 窗口 | 前审过重 | 现有读取模式、Query 缓存及独立房间进度可承载 |
| 同步撤销屏障、每帧远程鉴权、token 宽限引擎 | 前审过重 | 更强业务合同/实测需要时另案，非正常默认 |
| 所有 schema 一次冻结、永久日志保留、每条消息全量同步 | 前审过重 | 没有对应 P1 必要性，增加成本与证明负担 |

## 6. 验收与本轮变更边界

正常成功路径必须通过调用轨迹证明“一次完成，无隐式 retry/全量 sync”；恢复场景单独计数并验证故障前后 PG 终态和 UI 收敛。必须覆盖 ACK 丢失、原请求编辑后重放、重复/冲突、发送与 kick 并发、旧 M 迟到/新 M 阻挡、新成员及重入 floor、filtered-empty 分页、静默漏最后事件、旧 epoch tombstone、未打开房间 dirty 与 account generation。

沿用 [验收标准](../engineering/acceptance-standard.md)：普通公开接口至少 **20 次正式真实调用**；核心接口**百次级功能复验、千次级性能采样**作为规划起点；默认 **1/5/10 并发档**。保留失败/超时/取消/恢复尝试，报告延迟、资源、SQL/锁/连接与恢复；不缩减预算、不修改断言求通过、不预写 `passed`。

本轮交付精简提示词及相关架构、P1链路、规范、索引与 OpenSpec 的文档修订；[P1 骨架](core-message-skeleton-design.md)、[目标架构](production_architecture.md)、[技术基线](technical_architecture.md) 与本报告由主审集成检查。提示词不替代具体合同和验收，文档验证不代表业务运行通过。

未决项见第 4 节；下一步先冻结将实施的正常动作及直接恢复合同，再经明确授权实施与独立验收。本文不替主审签署全仓库结论。
