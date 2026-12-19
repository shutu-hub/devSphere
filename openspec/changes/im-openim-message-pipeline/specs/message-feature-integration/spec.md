# Spec Delta

> **历史档案说明（2026-12-18，用户单一最终版本指令）**：本规格是历史消息功能接入档案；其中旧消息 Outbox/Router 迁移、旧版本/旧数据兼容和旧证据要求不再作为当前要求。当前唯一最终消息主链与测试以 `openim-im-parity` 的唯一最终契约原则为准，不保留旧版本/双版本分支。

## Purpose

定义现有联系人、群、文件、表情、撤回、已读、历史与同步功能如何接入“队列接受、Redis 序号、异步 PostgreSQL”的消息主链，包括入队前权限快照、读穿、加入可见性、旧消息 Outbox/Router 退役与迁移边界。任务 3.8 及 openim-im-parity 扩展后，本 capability 明确区分历史/持久消息和临时/仅在线消息：持久消息继续承担序号、缓存、读穿和 PostgreSQL 持久化；临时消息只走 `message.ephemeral` 在线终点，不进入历史、搜索、未读、同步或 Files 确认链路。v5 客户端/同步的实现由 openim-im-parity 2.1–2.8/11.x 负责。

> 任务 3.8 对齐修订（2026-12-18，openim-im-parity）：任务 3.1–3.7 扩展了 metadata/请求指纹 v2、11 个 Options 与服务端重算、64 KiB 内容上限、非历史/ephemeral 路径和内部事件 schema v1/v2 双版本；本文件保留既有权限、文件、撤回、已读、读穿和回归断言，把需要持久化/历史/同步的断言限定到历史/持久消息，并明确引用 v5 客户端/同步和后续文件类临时消息任务。旧 v4 断言的失效映射见 [design](../../design.md) 与 [EVIDENCE-INVALIDATION](../../../../../docs/engineering/evidence/openim-im-parity/phase0/20261217/EVIDENCE-INVALIDATION.md)。

## ADDED Requirements

### Requirement: 入队前权限快照与并发线性化
消息接受 MUST 在写入持久队列前以一致只读快照校验：房间为 active、发送者为该 epoch 的活跃成员、未被单独禁言、群聊未被全体禁言且发送者可用、单聊仍满足好友门禁、内容/消息类型符合既有规则、metadata/11 个 Options 与服务端重算规则合法（客户端只能提供允许声明的 metadata，不能提交服务端 Options/字段；非法组合不得入队）、内容在当前 64 KiB 全局上限内、表情消息满足当前发送资格、文件消息满足 Files 的 owner/ready/用途资格；文件类消息 MUST 在入队前以同一预生成 `message_id` 完成 Files 预留。校验期间 MUST NOT 占用房间写锁，也不得在发布消息队列的同一事务中写 PostgreSQL。已被接受的消息不会因随后发生的权限/成员关系变化而被撤销或回滚；未入队请求在撤销提交后完成校验时必须被拒绝。已被服务端 Options 分类为临时/仅在线的消息同样可以取得接受，但不因此获得序号、历史、搜索、未读或 Files 确认/持久化事实；文件类临时消息的完整预留/确认/释放生命周期不属于本 change 当前已完成范围，由 openim-im-parity 8.1/8.2/10.5 后续补齐。合法结果由“接受前只读快照”和“Redis 序号顺序”定义，不得再要求旧路径中“房间行锁提交后才算顺序”的时序。已接受的重复请求按幂等规则直接返回原确认，不重新校验当前权限；请求指纹按 v1/v2 版本核对。

#### Scenario: 活跃成员发送成功
- **WHEN** 活跃成员在房间允许发送时提交合法消息
- **THEN** 权限、内容、表情或文件资格检查在入队前通过，消息进入持久队列
- **AND** 发送链路未占用房间写锁，也未在 PostgreSQL 事务中写消息

#### Scenario: 禁言或非成员被拒绝
- **WHEN** 发送者在该只读快照中已被禁言、已不是活跃成员、群聊处于禁止成员发言的全体禁言状态，或单聊好友门禁已失效
- **THEN** 服务在入队前返回相应的永久拒绝结果，不产生消息事件、序号或文件预留

#### Scenario: 接受后权限撤销
- **WHEN** 消息已被持久队列接受后，发送者或接收者才被禁言、移除、退出或解除好友关系
- **THEN** 已接受消息仍按同一消息身份完成后续阶段，不因后续撤销而回滚或被重复接受
- **AND** Push 只按当前成员快照、版本门槛和 `join_seq` 决定在线投递，不能把已失效成员当作已验证目标

#### Scenario: 已接受重复请求跳过重新校验
- **WHEN** 已接受消息的同一幂等键请求在原房间/权限已经变化后重试，且内容指纹一致
- **THEN** 服务返回原接受确认，不重新执行权限校验，也不再次调用 Files

#### Scenario: 文件资格在预留前校验
- **WHEN** 文件消息的发送者不是可用文件的所有者，文件未就绪、类型/用途不符或 Sticker 收藏发送资格已失效
- **THEN** Files 预留/接受前检查失败，消息不进入持久队列

#### Scenario: 非法 metadata、Options 或超限内容
- **WHEN** 发送者提交非法 metadata、非法 @/Options 组合、请求服务端 Options 字段，或内容超过当前 64 KiB 上限
- **THEN** 服务在入队前返回永久拒绝，不产生消息事件、Redis 序号、缓存、推送或 Files 预留
- **AND** 服务端重算的 11 个 Options/发送者平台不会采用客户端伪造值

### Requirement: 文件与表情消息的异步引用生命周期
历史/持久文件、图片与 Sticker 消息 MUST 继续只在消息内容中携带文件 ID，MUST NOT 复制文件元数据。发送接受阶段在 Files 中为消息引用预留；`toPersist` 等价阶段成功提交后 MUST 生成 `file.reference.confirmed` Outbox 事件；若消息在持久化前所在房间已失效，则 MUST 生成释放而非新增确认。撤回继续生成对应的 `file.reference.released`，房间解散范围释放继续使用既有 `file.scope.released`。消息已接受但尚未持久化时，文件授权、消息可见性、文件引用验证和 Sticker 来源读取 MUST 通过 Redis/PG 读穿识别该消息的存在及其房间/成员/序号权限，不能因为 PostgreSQL 尚未有行而把消息判为不存在、提前释放引用或拒绝合法读取。历史/持久文件消息的推送可以在引用确认之前发生，但接收者的文件读取仍须满足既有授权边界。

本 requirement 的读穿、确认与释放承诺适用于历史/持久消息。若文件、图片或 Sticker 消息被 Options 分类为临时/仅在线，当前旧 change 不声称其完整 Files 预留→确认/释放与读穿生命周期已完成；该边界由 openim-im-parity 8.1/8.2/10.5 的任务与验收明确。任何报告不得把临时文件消息当作已持久或已取得确认/历史读穿事实。

#### Scenario: 文件消息推送早于持久化确认
- **WHEN** 文件消息已取得序号并推送给在线成员，但 `toPersist` 尚未提交
- **THEN** 该成员的消息历史、文件授权与文件引用验证路径能够识别这条已接受消息的必要事实
- **AND** Files 对账不得把它当作不存在而提前释放刚预留的引用

#### Scenario: 正常持久化后的文件确认
- **WHEN** 文件消息完成 PostgreSQL 持久化且房间仍为 active
- **THEN** 同一事务写入文件引用确认 Outbox，后续 Files Worker 按既有路径确认引用

#### Scenario: 房间失效后的晚到消息
- **WHEN** 文件消息已被接受但房间在持久化前解散或失效
- **THEN** 消息作为已接受历史保存，文件引用按释放处理，不产生新的可访问文件引用或在线推送

#### Scenario: Sticker 来源读取
- **WHEN** 用户尝试把一条已接受、尚未持久化的有效 Sticker 消息作为收藏来源
- **THEN** 来源可见性检查通过 Redis/PG 读穿得到与已持久化消息一致的授权结论，仍然拒绝不可见、已撤回或非 Sticker 来源

### Requirement: 撤回的同步状态与通知兼容
消息撤回 MUST 保持既有用户语义：只有原发送者、在可见房间/成员 epoch 中且目标消息可见时可撤回；已撤回消息保持幂等结果。撤回的状态变更（消息版本、`recalled_at`、`recalled_by`、房间变更日志和文件引用释放 Outbox）SHALL 继续在 Collaboration 的本地 PostgreSQL 事务内提交，MUST NOT 再生成 `message.updated` Outbox 行。撤回状态提交后，系统 MUST 通过新 Push 的 `toPush` 阶段发布 v5 `message.updated` 通知；该通知用于在线加速，发布失败或延迟不得回滚已提交状态，客户端仍可由 `/v1/sync` v5 收敛。目标消息仅存在于消息缓存/队列而尚未落入 PostgreSQL 时，撤回 MUST NOT 在未持久化时返回成功；系统 MUST 等待到可见持久化完成或在冻结的有界等待后返回稳定的可重试结果。临时/仅在线消息没有持久事实，不属于该撤回路径。撤回通知 MUST 在时间顺序上晚于该消息的创建事件，且新成员/可见性过滤沿用消息序号规则。

#### Scenario: 在线设备收到撤回
- **WHEN** 发送者成功撤回一条已持久化消息并完成本地事务提交
- **THEN** 发起者收到更新后的消息实体，其他在线成员的设备通过新 Push 收到 v5 `message.updated`
- **AND** 不再产生用于该撤回的 PostgreSQL `message.updated` Outbox 行

#### Scenario: 撤回仍在途消息
- **WHEN** 发送者尝试撤回一条已被接受但尚未持久化的消息
- **THEN** 服务不返回“已撤回”成功状态，而是等待可见持久化完成或返回可重试结果
- **AND** 撤回不会因为一次失败请求而产生半更新的消息/文件引用状态

#### Scenario: 撤回通知发布失败
- **WHEN** PostgreSQL 撤回状态已提交但 `toPush` 发布或 Push 在线投递暂时失败
- **THEN** 撤回状态保持持久有效，客户端经同步/历史收敛，不会把原正文重新当作正常消息显示

### Requirement: 已读回执以 Redis 当前序号为合法上界
既有 `message.read`/内部已读入口 SHALL 保留单调写入 PostgreSQL 的语义；其 `last_read_seq` 上界 MUST 取 Redis 当前房间序号，而不是尚未追上异步持久化的 PostgreSQL `rooms.last_seq`。低于当前成员 `last_read_seq` 的回归和高于 Redis 当前序号的越界 MUST 被拒绝；读取 Redis 当前序号失败或房间序号键缺失时 MUST fail-closed。发送者在持久化提交后的已读推进仍由持久化阶段完成，且只在对应成员 epoch 仍活跃时推进。已读回执不进入消息序号阶段的 `toRedis`/`toPersist` 分叉。临时/仅在线消息没有房间序号，不改变 `last_read_seq`，也不参与已读缺口/越界判断。

#### Scenario: 读取尚未持久化的序号
- **WHEN** 接收者已通过推送看到房间当前最大序号，而该序号尚未出现在 PostgreSQL 摘要中
- **THEN** 该接收者可以成功把已读推进到不超过 Redis 当前序号的值，并持久化到成员已读状态

#### Scenario: 越界已读
- **WHEN** 客户端提交大于 Redis 当前房间序号的已读值
- **THEN** 服务拒绝请求，已读值不前进

#### Scenario: 已读回归
- **WHEN** 同一成员的并发请求提交较小已读值
- **THEN** 服务拒绝回归，既有的较大已读值保持不变

### Requirement: 房间序号初始化与成员 join_seq 可见性
房间创建 MUST 在房间对客户端可用前建立初始 Redis 序号状态；既有房间切换 MUST 先播种到 PostgreSQL 已持久化最大序号。添加成员或成员重入 MUST 以 Redis 当前房间序号作为其 `join_seq`，不得继续使用滞后的 `rooms.last_seq`；房间创建时的初始成员使用起始序号边界。成员可见性 MUST 继续按成员 `join_seq` 与历史/持久消息 `room_seq` 的关系过滤历史和同步内容；消息是否可见以其被 Redis 分配序号的时点与成员边界关系为准，而不是以 API 接受与成员提交的时间先后为准。临时/仅在线消息不分配序号，不适用该序号可见性边界，也不得因成员 `join_seq` 被写入历史/同步。序号键缺失、成员边界无法读取或房间序号状态无法初始化时 MUST fail-closed，不得让新成员看到无法确认边界的消息。

#### Scenario: 新成员加入时的序号边界
- **WHEN** 房间已存在 Redis 序号 S，新成员加入成功
- **THEN** 新成员的 `join_seq` 为 S，所有 `room_seq` 不大于 S 的消息对其不可见
- **AND** 随后获得大于 S 序号的消息可以被读取和推送

#### Scenario: 加入与在途消息交错
- **WHEN** 一条消息在新成员加入边界前已被 API 接受，但其序号在边界之后才分配
- **THEN** 消息的可见性遵循 Redis 序号与 `join_seq` 的关系，系统按该规则处理，不要求恢复旧房间锁顺序

#### Scenario: 新房间首条消息的边界
- **WHEN** 新房间创建成功并完成初始成员加入
- **THEN** 房间存在初始序号状态，之后首条消息获得严格大于初始边界的序号并可正常可见

#### Scenario: 成员重入
- **WHEN** 旧成员离开后以新的 membership epoch 重入
- **THEN** 新 epoch 使用重入时的 Redis 当前序号作为新的 `join_seq`，旧 epoch 的消息边界不能泄漏到新的重入关系

### Requirement: 消息读取的 Redis/PG 读穿与游标兼容
房间历史与 `after_seq` 读取路径 SHALL 将已持久化的历史/持久消息（PostgreSQL）与已被接受、已分配序号但尚未持久化的历史/持久消息（Redis 缓存）合并，并继续按 `join_seq`、房间成员权限和消息/版本规则过滤；重复消息 MUST 只出现一次。临时/仅在线消息没有房间序号，MUST NOT 出现在历史、`after_seq`、同步或搜索中。`/v1/sync` v5 的持久化控制/目录与房间变更游标 MUST 更新至 v5 契约形状，`after_change` 只从 PostgreSQL 持久化变更读取；新持久消息在该路径可见的时间可以晚于发送接受和在线推送。房间摘要/`last_seq` 等可保留最终一致的持久化视图，但客户端不得因此永久丢弃由实时序号或读穿历史已经获得的消息。若某读取路径不能确认已接受但未持久化消息是否存在（例如所需的 Redis 读穿不可用），它 MUST 返回可重试依赖错误或安全拒绝，而不能把“PostgreSQL 未找到”当作确定不存在。

#### Scenario: 尚未持久化的消息可被历史读取
- **WHEN** 一条历史/持久消息已取得序号并写入 Redis 缓存但尚未写入 PostgreSQL
- **THEN** 有权限成员的历史/`after_seq` 读取包含该消息，且其 `room_seq`、`message_id` 与正文符合发送事实

#### Scenario: 持久化后的合并去重
- **WHEN** 同一条消息随后被写入 PostgreSQL 并进入同步日志
- **THEN** 历史读取与实时/同步合并只形成一条正式消息，不重复显示或重复推进已读

#### Scenario: 同步的持久化视图
- **WHEN** 历史/持久消息已接受并在 Redis 获得序号，但持久化阶段尚未完成
- **THEN** `/v1/sync` v5 的 `after_change` 不把它当作已持久化变更返回；推送或读穿历史仍可提供该消息

#### Scenario: 读穿依赖不可用
- **WHEN** 历史/授权读取需要确认是否有一条已接受但未持久化消息，而所需 Redis 读穿不可用
- **THEN** 服务返回可重试错误或安全拒绝，不把未查到直接判定为消息不存在

### Requirement: 旧消息 Outbox/Router 退役与切换清理
发送接受与异步持久化 MUST NOT 再产生 `message.created` 或 `message.updated` 类型的 PostgreSQL Outbox 事件；旧 `realtime-router` 消息推送路径和对应消息事件消费者 MUST 被停止并退出消息热链，新的 `realtime-push` 只消费新消息流水线的 `toPush` 阶段并使用 v5 节点投递。`collaboration-outbox` 可以继续用于 Files 引用及既有非消息房间/成员事件，但其消息事件映射和旧消息生产路径 MUST 被移除。切换前 MUST 停止旧消息写入口并处理完已有在途写入，再播种 Redis 序号；未投递的旧消息 Outbox 行必须被明确丢弃/归档/清理并留下可审计结果，不能在无消费者时静默堆积或被误当作新链路事件。旧 PostgreSQL 消息与房间/同步数据 MUST 保留，新链路不得与旧发送路径并存双写。

#### Scenario: 新消息不再写消息 Outbox
- **WHEN** 新流水线接受并持久化一条消息
- **THEN** `outbox_events` 中不出现该消息的 `message.created` 行
- **AND** 相关文件引用确认/释放事件仍按既有 Files Outbox 路径产生

#### Scenario: 切换前存在未发送的旧消息事件
- **WHEN** 旧发送路径停止后发现尚未发布的 `message.created`/`message.updated` Outbox 行
- **THEN** 系统按冻结的切换步骤显式处理这些行并记录清理结果，不启动旧 Router 让其与新 Push 并行推送

#### Scenario: 旧 Router 退役
- **WHEN** 新 `realtime-push` 服务启用
- **THEN** 旧的 `realtime-router` 消息消费者不再运行，Gateway 的消息帧只由新 Push 的 v5 节点投递

#### Scenario: 新旧路径不双写
- **WHEN** 切换完成后收到新消息发送请求
- **THEN** 只有新队列流水线处理该消息，PostgreSQL 不再与发送请求同步写入该消息，也不出现旧 ACK 语义

### Requirement: 既有非消息能力回归保持
本变更 MUST 保持现有的好友/联系人、好友申请、备注、黑名单、群创建/成员/角色/禁言/转让/退出/解散、会话置顶、文件/图片/群头像、Stickers 收藏与同步 v5、BIGINT Snowflake ID、无外键约束和既有权限拒绝行为。与消息序号/文件引用/已读/撤回直接相关的适配 MUST 被验证；其它非消息语义不可因流水线切换而放宽或删除。既有最终验收证据对本消息主链不再有效，但非消息能力的回归仍需在真实 PostgreSQL/Redis/NATS/MinIO/Files/Identity 与打包 Electron 上重新验证。

#### Scenario: 群管理与联系人回归
- **WHEN** 在切换后的系统执行好友门禁、群成员权限、禁言、退出/解散和置顶操作
- **THEN** 这些操作的授权与结果与既有契约一致，新增消息流水线不绕过或覆盖其状态

#### Scenario: 文件与 Sticker 回归
- **WHEN** 执行文件上传、消息发送、群头像、Sticker 收藏/取消和文件引用对账
- **THEN** 既有权限、引用释放和同步行为仍然成立；消息接受/异步落库/读穿适配不造成越权或引用泄漏

#### Scenario: 既有验收不能代替新主链验收
- **WHEN** 引用旧最终验收报告来声称新消息链路已通过
- **THEN** 该证据不被接受；必须提供绑定新 revision 与新协议/新依赖拓扑的真实验收结果
