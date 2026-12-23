# 有序落库候选验收

原型阶段与既有系统验收分别记录。所有测试使用同一明示的合成数据范围及实际 broker、数据库和 Worker。依照[聊天工作台](../im-chat-workbench-quality/acceptance.md)和[消息主链](../../../docs/engineering/im-message-pipeline-acceptance-plan.md)已有门槛。

| 原型场景 | 必须观察的实际结果 |
| --- | --- |
| 同分片未确认后持续入队 | 重启 consumer 后实际可按原输入身份得到确认前沿。跨分片流序号存在空洞时仍可识别前沿。 |
| 接管、ACK 延迟和重投 | 原批提交前后分开断开连接，观测首个未确认元素，以及较新输入被 broker 派发的顺序。已确认项与 PostgreSQL 持久状态逐一对应。 |
| 缺口、冲突、数据库故障 | 记录实际成功前缀和重试范围。后续输入继续可恢复。失败或重复无新增房间序号及伪造确认。 |
| 资源 | 逐批输入和字节上限生效，报告锁、事务、内存、JetStream pending、ack pending 和 redelivery。重跑实际同房历史、历史清除、撤回、已读与授权变更。 |

原型只有在顺序和重投证据达到设计条件后才成为实施候选。实施后，A/B 各档 ≥1,000 条，双 Gateway 500 在线/50 发送者原速率 ≥10 分钟，真实权限路径、媒体、通知、Agent 和故障次数按原计划。使用独立新 Agent 执行最终验收。证据绑定工作树、实际二进制、启动参数与退出码。

2026-12-20 从 Windows PowerShell 运行 `research/run-worker.ps1 -NativeRoot <原生隔离工具链>`。启动独立 JetStream 39229，复用隔离 PostgreSQL 38132 和 Redis 38379 的指定 runtime 角色，使用第 16 分片的合成消息。真实 Worker 在原输入未确认时观察到同分片的较新输入。PG 中另一个房间保持零行。重投后 broker 确认 11 条输入，房间内序号连续，PG 事务号证实若干连续行共同提交且两个房间事务独立。第二项实际 PG 测试验证缺口前缀、幂等、真实约束失败整批回滚。2/2，退出 0。命令和输出

02:49 C 盘可用空间为零，一次写入额外回归的操作截断了 `message_persist.rs`。清理两个本轮生成的临时打包输入副本后，从操作记录恢复源码。早期恢复版本以 LF 计算的 SHA-256 等于上文通过测试的 `BCE8CBC81502D68709E028945604AA45014E4F5E8557496CDF0DB8B77357F2C2`。补上截断前同工作树的当前 v2 指纹改动，核对最近的 32 行补丁上下文和记录中连续 199 行文件尾部。恢复后同一真实 Worker 与 PostgreSQL 测试重新执行 2/2，退出 0。恢复后源文件 SHA-256 为 `0689D4A0B8859E365C60B8CFC847FAADF6EFC4A44574AD4F255D44AE1B6D210F`。截断时拟加入的额外用例没有纳入本轮。恢复后的真实复测

05:16 在 381xx 原生隔离夹具对候选发布物 `1D704B8168A66F56368A3FB8D1A823A78BE806B2759C3741B2DF5740EC041207` 补验。真实私聊/群消息的通知源各一条，重放保持唯一；撤回、清除、隐藏、拉黑后复验授权；读取现有合成 500 人房间的 499 个非发送者，按 100/100/100/100/99 返回，3/3，退出 0。用于分发测试的合成账号没有推送目标。通知与授权边界

05:20 在空闲的原生 Persist 分片 0（8 条待确认）向真实 broker 送入单条无效信封。收到源流 PubAck，DLQ 保留原信封和 `invalid_envelope` 分类，源流确认位置随后推进至该消息，pending 与 ack pending 均归零。验明 DLQ 中源序号及原字节，退出 0。Persist 毒输入

05:22 用 Windows 解包客户端接入相同 Worker。双 Gateway 群聊的跨节点收发、未读/已读、撤回、禁言和成员变更通过。Files 用例在负向上传阶段遇到 Files staging 失败。05:35 用真实隔离 MinIO 对一份极小测试对象执行签名 PUT，返回 HTTP 507 `XMinioStorageFull`；对象未写入。所用 MinIO 源码基点 `7ced9663e6a791fef9dc6be798ff24cda9c730ac` 在写入后要求可用空间大于盘容量的 1%，当前卷对应约 9.53 GiB。此环境的 Files 复验保留失败，完整媒体与混合容量需要恢复存储写入。桌面原始结果 · 对象存储探测

05:48 执行 `research/run-worker.ps1 -NativeRoot C:/Project/syncwave-native-toolchain-d38f430b -OwnerHandoff`。候选 `1D704B81…` 的两个真实 Worker 接入隔离 JetStream 39229、第 16 分片及原生 PG/Redis。旧 Worker 被实际 PostgreSQL 房间锁阻塞，Redis 租约转移后已开始的事务仍完成。旧 owner 的 ACK floor 保持 0，新 owner 重投核对后推进至 1。最终数据库中消息和通知源各一条，退出 0。接管实测

05:50 在同一候选的 381xx 夹具用 Windows 解包应用运行 `node --test tests/chat-message-boundary.e2e.mjs`。500 人群、500 个提及、65,536 字节最坏转义文本走真实 JetStream 到达 v5 客户端，接收帧 492,924 字节。重开历史、按序号恢复与按消息变更恢复各读取两页，最大响应分别为 1,968,115、1,968,115、1,968,065 字节。测试关闭离线通知，1/1，退出 0。运行期最低可用空间 330,616,832 字节。打包实测 · 退出记录

06:08–06:09 在当前候选补跑两项。打包客户端 100 次真实丢 ACK 全量恢复，其中同键重试和权威状态查询各 50 次，历史 100 条序号连续。两套已发布贴图各经真实私聊和群发送、持久化和授权下载，4/4 字节校验一致，非成员的 4 次授予均为空。两项退出 0。Files 完整回归仍需恢复新对象写入。[容量报告](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#当前落库候选补验丢-ack-与已发布贴图)

2026-12-20 18:34–18:38，在 39229 使用独立真实 JetStream，PostgreSQL 与 Redis 仍使用原生隔离角色。五条 64 KiB 全转义消息各可单独拉取，任意两条超 768 KiB。旧 Worker 在相同 5 秒窗口只提交和确认一条，四条留在 broker 待确认。修复后保留收到的合法前缀，通过实际 broker 队首及 owner 核对再提交，不依赖客户端错误字符串。相同用例五条落库、五条确认、两个 pending 为零，退出 0。现有真实队首恢复和 SQL 回滚两项均退出 0。复验命令为 `research/run-worker.ps1 -NativeRoot <原生隔离工具链> -TestFilter worker_persists_delivered_prefix_when_next_message_exceeds_pull_bytes`；该参数运行独立 broker 用例。基线 · 修复
