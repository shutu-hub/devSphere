# 会话能力验收计划（im-conversations）

日期：2026-12-18（Asia/Shanghai）；对应任务：[im-core-capabilities tasks](../../openspec/changes/im-core-capabilities/tasks.md) 7.1（计划冻结）；配套契约：[im-conversations-contract.md](im-conversations-contract.md)；规格：[im-conversations spec](../../openspec/changes/im-core-capabilities/specs/im-conversations/spec.md)。状态：**冻结计划；7.2 的 0011 迁移、7.3 的会话读面、7.4 的设置写入、7.5 的已读/最大序号与 7.6 的清除/隐藏/批量已实现并通过真实依赖验证；7.7 保留/销毁清理、7.8 内部偏好读取与 7.9 会话权威同步片段已实现；除已执行用例外的其余用例仍未执行，本文件不是整体通过声明**。7.2-7.6 执行证据见 任务 7.2 REPORT、任务 7.3 REPORT、任务 7.4 REPORT、任务 7.5 REPORT、任务 7.6 REPORT、任务 7.7 REPORT、任务 7.8 REPORT、任务 7.9 REPORT。

## 1. 范围与证据规则

- 验证按用户会话视图、排序、接收/置顶/扩展设置、已读/未读与序号边界、清除/隐藏/删除、保留/销毁、增量集合、owner/内部读取、批量更新及这些状态对消息/推送/通知的影响。涉及 7.3-7.9 的后端、真实 PostgreSQL/Redis/NATS、真实房间/消息/群成员与必要的 Identity/Realtime/Notifications 路径；最终 UI/Electron 归 11.7/11.15，不把本后端证据写成 UI 完成。
- 证据目录由各实现任务建立（`本地验收证据>/` 或对应任务目录）；必须绑定 revision、迁移 0011 版本、真实环境/端口、fixture 用户/房间/序号、命令/退出码、原始日志、SQL/事务结果、成功与失败分母、限制；禁止 token/密码/DSN/原始资料副本。不可用依赖记录 `blocked`，不能用 mock/内存替身/固定成功或旧 v4/旧 slot 证据代替。
- 7.1 只验证契约文档、规格/OpenSpec 一致性和文档链接；其“测试用例覆盖”是计划覆盖，不代表测试已执行。7.2 已完成迁移执行、7.3 已完成读面执行、7.4 已完成设置写入执行、7.5 已完成已读/最大序号执行、7.6 已完成清除/隐藏/批量执行，7.7 已完成保留/销毁清理执行，7.8 已完成内部偏好读取，7.9 已完成会话权威同步执行，分别见任务 7.2-7.9 报告；本计划不把任务 7.1 的文档检查当作 7.7-7.9 通过。
- 不重启/切换 live，不提交、不推送、不归档、不生产部署；需要清库/切换 live 或修改既有业务数据时另取明确授权。测试用户/房间必须可追踪、可清理并核对最终行数，不得破坏非测试数据。

## 2. 前置与基线

1. 任务 7.2 的前向迁移 `0011_conversation_settings.sql` 已实现并在真实 PostgreSQL 隔离库验证 fresh、升级、重复、默认值、现有成员/历史消息保持、无外键、runtime/migrator 权限；`user_control_events` 新事件类型约束与既有 `room.added/room.removed` 语义都通过（见 任务 7.2 REPORT）。后续用例以该迁移为前置。
2. 既有 `/v1/rooms` 房间/成员/权限、消息/已读/置顶当前实现、Identity 会话/接收设置、Realtime 推送候选/WS v5 与真实 PostgreSQL/Redis/NATS 可用；需要时以真实 Files/Notifications 栈作为后续任务的前置，不得用替身。真实依赖的未完成项（如最终 Web/Electron 会话 UI）在相应证据中明确 `blocked`；7.7 的搜索/文件可见性与 7.9 的会话同步已通过真实自测。
3. 现有旧 pin/read 端点与用户会话字段的退休按任务 7.3-7.5 的最终状态验收，见 CONV-COMPAT-01；不得保留“旧端点+新端点”双写或双版本以通过回归。

## 3. 冻结边界与核心断言

- 会话唯一 ID 是 `room_id`；公开只能读自己，内部 owner 路由只能由服务 allowlist 调用，不接受用户 token 冒充。
- `min_seq` 是排他下界，`max_seq` 是包含上界；所有读取/历史/未读/搜索/推送/文件授权必须使用同一用户边界，不能仅凭证客户端声称。
- `preferences_version` 是成员状态版本；开启 expected 校验时冲突无写入；同值/重复/无变化不递增。成员 removed/新的 epoch 不复活旧设置。
- `hidden` 只影响用户列表/全量/IDs/增量展示，不改变成员/房间/消息；只有**持久可见**的新消息越过 `hidden_through_seq` 才恢复显示。
- `recv_msg_opt=0/1/2` 不删除历史/未读，只区分离线/在线推送/通知权限；隐藏不等于免打扰。离线候选必须由真实 active 成员与设置派生，并由真实通知/推送路径最终核验。
- `is_msg_destruct`/`msg_destruct_time` 的清理只推进本用户 `min_seq`，其他成员保持原文；任何清理/重试都不改变房间 ACL/seq/成员或跨用户数据。

## 4. 用例矩阵（计划；覆盖 6 Requirement / 16 Scenario / 18 端点）

### 4.1 迁移与生命周期

| ID | 必须证据/断言 | 对应任务 |
|---|---|---|
| CONV-MIG-01 | 真实 PostgreSQL fresh/升级/重复 `0011`；新增列默认值/约束/CHECK；既有 active/closed 成员、消息、房间、Outbox、文件引用行数与内容保持；无外键；runtime/migrator 权限；`user_control_events` 约束扩展；回滚只能备份/恢复且记录。 | 7.2 |
| CONV-AUTH-01 | 注销/撤销 session 的公开 GET/PATCH/READ/CLEAR/DELETE/CHANGES 全部 401；非成员/不存在/已离开旧 epoch 返回 404/409 无写入；用户不能借 `user_id`/owner 参数读写其他用户；服务 token 不能调用公开用户端点。 | 7.3/7.4/7.5/7.6 |
| CONV-COMPAT-01 | 7.4/7.5 后旧 `/v1/rooms/{room_id}/pin` 与 `/v1/rooms/{room_id}/read` 不再是最终写入口（按实现任务删除），`/v1/rooms` 会话字段不再是第二权威；只有 `/v1/conversations` 写/读最终状态，无旧版本 token/字段分支。证据必须检查路由/代码/客户端 allowlist，不以测试名称通过代替。 | 7.3-7.5/11.7 |
| CONV-FAIL-01 | Redis 序号、消息状态、PG、必要 Identity 依赖不可用/超时时，对应请求稳定 503/错误，不返回空/0/旧会话成功，不推进游标/版本；恢复后重新读取得到真实状态；失败无半写。 | 7.3-7.7 |

### 4.2 视图、排序与集合

| ID | 必须证据/断言 | 对应任务 |
|---|---|---|
| CONV-VIEW-01 | ConversationView 18 字段/派生值与契约一致；隐藏过滤；直接 GET 可读取隐藏行；`min_seq/max_seq` 与消息边界一致；`latest_message` 仅取当前用户可见持久消息；无资料/URL/凭据副本。 | 7.3 |
| CONV-LIST-01 | 按 `pinned DESC,last_activity_at DESC,room_id DESC` 排序；置顶组内/未置顶组内正确；`all` 与列表结果/`/ids` 一致；分页首末页/重复内容/空结果；无分页丢行。 | 7.3 |
| CONV-PAGE-01 | `limit` 默认 50/最大 200；非法游标/跨用户/损坏 cursor 拒绝；`next_cursor` 不推进时重试同一页一致；依赖失败不返回空页；`all/ids` 的完整性与过滤（type/pinned/notify）一致。 | 7.3 |
| CONV-CHANGES-01 | `conversation.changed` 覆盖设置、已读、清除、隐藏、保留变化；`room.added/room.removed` 覆盖成员进出；同房间批次去重取当前状态；cursor 仅本用户有效、无效 400；hidden 会话返回当前快照，移除返回 tombstone；同值/no-op 不产生变更；消息到达导致未读/latest/@ 变化不伪装成会话状态事件。 | 7.3/7.9 |

### 4.3 设置、权限与批量

| ID | 必须证据/断言 | 对应任务 |
|---|---|---|
| CONV-SET-01 | `recv_msg_opt 0/1/2`、pinned、attached_info/ex 边界、is_private_chat（direct true、group 拒绝）、is_msg_destruct/msg_destruct_time（0/1..2592000/开启约束）真实写入；未知字段、`burn_duration`、越界、服务端字段（min/max/last_read/unread/group_at/hidden/versions 等）全部拒绝；同值不增版本/不写事件。 | 7.4 |
| CONV-SET-02 | `expected_membership_epoch`/`expected_preferences_version` 冲突返回稳定 409 且无半写；并发同字段/交叉字段由行锁串行、最终版本单调；removed/重入旧 epoch 不可覆盖新 epoch；写后另一设备读取收敛。 | 7.4 |
| CONV-BATCH-01 | 1..100 项、唯一 room_ids、请求层未知字段/超限拒绝；合法项写入、非法项返回逐项错误、无伪造成功；版本/事件只给实际变化项；DB 故障全批回滚；`update-all` 只按当前用户 active 行更新 `ex`，不影响其他用户/hidden/消息边界。 | 7.3/7.6 |

### 4.4 已读、未读与序号

| ID | 必须证据/断言 | 对应任务 |
|---|---|---|
| CONV-READ-01 | `target=all/messages/sequence` 三种推进；指定消息消息 ID 校验、可见性、取最大序号；回退/越界分别返回 `read_seq_regression`/`read_seq_out_of_range`；同值幂等；清除后边界与已读一致；多设备/重启后保持一致。 | 7.5 |
| CONV-READ-02 | max_seq 使用真实 Redis 当前序号与持久边界组合，不能滞后或伪造 0；发送者/接收者未读语义、Options `is_unread_count`、撤回消息、已清除/已过期消息、隐藏会话 unread 计数符合合同；`unread_count` 不是简单 max-read。 | 7.5/7.7 |
| CONV-READ-03 | 真实并发读取/推进、Redis/PG 暂时分歧与恢复、WS `message.read` 与 HTTP 共享校验；不广播伪造房间已读事件；其他设备通过查询/同步收敛；旧 epoch 不复活。 | 7.5/7.9 |

### 4.5 清除、隐藏与保留

| ID | 必须证据/断言 | 对应任务 |
|---|---|---|
| CONV-CLEAR-01 | clear 单会话只推进该用户 min_seq/last_read，其他成员历史与房间事实不变；新消息仍可见；重复清除幂等；clear-all 逐会话边界、事务/锁序、部分失败不半写；hidden 会话清除后的列表/详情/未读行为一致。 | 7.6 |
| CONV-HIDE-01 | DELETE 只隐藏当前用户视图、不删成员/消息、不改其他用户；列表/all/ids 隐藏，直接 GET 返回 hidden；只有新的持久可见消息越过 hidden_through_seq 才恢复；重复隐藏/新消息后再隐藏、与清除/移除并发；隐藏不改变 unread/通知偏好。 | 7.6 |
| CONV-DESTROY-01 | 开启/修改/关闭策略的范围和版本；清理任务真实到期、推进 min_seq/latest_msg_destruct_time、重启/重试/重复幂等；不追溯删除窗口外消息、不恢复已隐藏消息；其他成员原文/房间事实不变；历史/列表/搜索/文件/推送/通知路径对同一用户一致过滤；失败可观察/重试。 | 7.7（与 8.x/10.x 联动项必须列明） |

### 4.6 内部读取、推送、通知与同步

| ID | 必须证据/断言 | 对应任务 |
|---|---|---|
| CONV-INTERNAL-01 | owner conversations/ids/pinned-ids/not-notify-ids 与 offline-push-candidates 只允许服务 allowlist/服务凭据；非认证/越权 401/403；结果从真实 active 成员/设置派生；用户 token 不能冒充；不在响应泄露资料/凭据；失败 fail-closed。 | 7.8/9.x |
| CONV-PUSH-01 | `recv_msg_opt=0/1/2` 与隐藏分别驱动真实在线/离线推送/通知候选；候选不包含非 active/已移除/不通知用户；全局接收设置由 Identity 叠加；不通知仍保留历史/未读；真实通知/推送发送路径最终核验（Notifications 尚未实现时标记 blocked 并在 9.x 补测）。 | 7.8/9.x |
| CONV-SYNC-01 | `/v1/sync` v5 会话权威片段、全量/增量/失败/重连/双设备、与 ConversationView/min_seq/max_seq/保留策略一致；`conversation.changed` 与 room added/removed 的事件分区不被错误投影；只接受当前 v5 token；非当前/非法 token 按统一恢复语义处理，不读取旧格式；最终真实 Gateway/Web/Electron 证据见 7.9/12.x。 | 7.9 |
| CONV-PERF-01 | 真实代表性规模下列表/all/ids/changes、PATCH、read、clear 的目标 SQL EXPLAIN/真实 P50/P95/P99、并发 1/5/10、错误率、连接/锁/恢复；执行证据须达到项目公开/核心接口预算（核心 JSON API P99 <100ms，核心路径目标 ≤50ms；代表性点读/更新 SQL P99 ≤5ms；1/5/10 档每档 ≥1000 有效样本，记录失败分母/资源/锁）；`all` 与大规模集合预算在 7.3/12.4 用真实规模证据复核，不以小样本假装全量；不得用空结果/截断后的 `all` 通过。 | 7.3-7.9/12.4 |
| CONV-UI-01 | 真实 Web/Electron 会话列表/排序/置顶/免打扰/已读/清除/隐藏/保留设置与全量增量收敛；跨设备、删除恢复、失败/权限和可访问性；真实打包 Electron/浏览器与真实后端；不把后端用例当 UI 完成。 | 11.7/11.15 |

## 5. Requirement / Scenario 覆盖

- 覆盖规格 6 个 Requirement、16 个 Scenario：
  1. 按用户会话视图/排序/集合（置顶排序、增量、读取失败）：CONV-VIEW-01、CONV-LIST-01、CONV-PAGE-01、CONV-CHANGES-01、CONV-FAIL-01。
  2. 会话级接收/置顶/扩展设置（免打扰、越权、多端）：CONV-SET-01、CONV-SET-02、CONV-READ-03、CONV-PUSH-01。
  3. 已读/未读/序号边界（标记消息、已读不可倒退、超出当前序号）：CONV-READ-01、CONV-READ-02、CONV-READ-03。
  4. 清除/隐藏/删除用户边界（清除自己的、删除隐藏恢复、批量部分越权）：CONV-CLEAR-01、CONV-HIDE-01、CONV-BATCH-01。
  5. 消息保留/销毁（窗口到期、同步与搜索一致）：CONV-DESTROY-01、CONV-SYNC-01。
  6. 集合/推送候选/多端收敛（不通知与离线推送、重连）：CONV-INTERNAL-01、CONV-PUSH-01、CONV-SYNC-01。
- 迁移、认证、旧入口退休、失败和性能分别由 CONV-MIG-01、CONV-AUTH-01、CONV-COMPAT-01、CONV-FAIL-01、CONV-PERF-01 单独覆盖；任何一个 Require/Scenario 的必需证据失败或阻塞，不被其他通过项抵消。
- 当前 7.1 只执行契约文档覆盖/链接/OpenSpec 检查（见会话契约 REPORT）；7.2 已完成迁移/约束/备份恢复检查（见任务 7.2 REPORT）；7.3 已完成读面/排序/分页/owner/update-all/changes 检查（见任务 7.3 REPORT）；7.4 已完成设置写入/字段范围/本人/权限/版本冲突/并发/多端收敛检查（见任务 7.4 REPORT）；7.5 已完成读目标/read-state/Redis 上界/未读/并发/失败检查（见任务 7.5 REPORT）；7.6 已完成清除/隐藏/恢复/批量部分结果/DB 回滚/并发检查（见任务 7.6 REPORT）；7.7 已完成保留/销毁清理执行（见下）；7.8 已执行（见下）；7.9 已完成会话权威同步执行（见下）；其余未完成用例为后续 UI/最终验收。7.9 的 Web/Electron 会话 UI 消费与真实 Notifications worker/provider 回归仍须在后续任务记录为边界。
- 7.7 执行状态（2026-12-19）：新增真实 PostgreSQL retention worker（`collaboration-conversation-retention`），无新迁移/公开 API；隔离 134 栈上真实 worker `conversation_retention_e2e` **2/2**、当前工作树 `conversation_read_integration` 新用例 **1/1**、Collaboration unit **70/70** 通过。覆盖真实到期推进、策略关闭/开启、重启、幂等、其他/删除成员隔离、真实数据库连接故障可观察与重试；以及 A 的旧文本/文件消息被隐藏后，会话视图/历史/搜索/文件授权/push-eligibility 对 A 一致、B 原文/未读不受影响。worker 不删除共享消息/其他成员事实；主动用户删除/物理删除、全局物理消息回收、Notifications 真实 provider 链路不属本任务。详见 任务 7.7 REPORT。
- 7.8 执行状态（2026-12-19）：已完成 pinned-ids/not-notify-ids/offline-push-candidates 内部服务读取；真实隔离 133 栈上的当前工作树 `conversation_read_integration::conversation_preference_read_paths_are_real` **1/1**（42.64s）覆盖真实 PATCH 设置变更、服务/用户/匿名 token 边界、active 成员移除、请求校验，以及 Notifications 当前 `push-eligibility` 对 `recv_msg_opt=1/2` 返回 `recv_opt_blocked`、恢复 0 后不再被该偏好阻断。该端点仍不是最终通知判定；9.5 的真实 worker/全局接收设置/供应商前复核与 Push 前置候选消费边界不因本任务被改写；详见 任务 7.8 REPORT。
- 7.9 执行状态（2026-12-19）：`/internal/v1/sync` 新增 `conversations` 权威页段，返回与 HTTP 相同的 `ConversationView`（含 hidden、`min_seq/max_seq`、未读/最新消息等），按 `room_id` 升序分页；token 继续 v5，增加该页段游标/完成位；room `control` 只投影 `room.added/room.removed`，`conversation.changed` 仍由 `/v1/conversations/changes` 提供。真实隔离 135 栈：`sync_v5_integration` **6/6**（新用例覆盖双设备、单页分页、应用重建、控制事件分区、篡改 token 不签发、Redis 序号缺失返回 503 后恢复）、`conversation_read_integration` 两个定向用例（保留 Worker 后同步页段等于 HTTP ConversationView 且搜索/文件授权/push-eligibility 回归）、`pin_integration` **4/4**、Collaboration unit **70/70**；真实双 Gateway E2E（A1/A2 跨 Gateway、隐藏变更后重连、缺少 Bearer 401、篡改 token 400）通过。边界：Web/Electron 会话 UI 消费归 11.7/12.x；真实 Notifications worker/provider 未重跑；Identity 资料与通知接收设置等 2.4/2.5 其余片段已收口（见 任务 2.4/2.5 REPORT）。详见 任务 7.9 REPORT。
- OpenSpec `im-conversations` spec 的 6 Requirement/16 Scenario 及跨能力边界与本契约 §1-§7 互相对应；任何新增字段/端点必须先修订契约/验收计划/设计并在 OpenSpec 严格校验通过，不静默增加旧兼容分支。

## 6. 退出条件

- [ ] 0011 迁移、契约字段/约束/defaults、旧成员保留和真实 PG 迁移测试通过（7.2）。
- [ ] 公开/内部端点、视图/排序/分页/全量/增量/owner/batch 用真实 PG/Identity/消息状态验证（7.3-7.5）。
- [x] 设置/已读/清除/隐藏/保留/批量的事务、并发、失败、权限与多设备收敛通过（7.4-7.7）。
- [ ] 内部不通知/置顶/离线候选与真实推送/通知联动（7.8/9.x）、`/v1/sync` v5 会话片段与真实 Gateway/Web/Electron 回归（7.9/11.x）分别有真实证据；未实现者标 `blocked`，不伪造通过。
- [ ] 最终新独立 Subagent 基于本契约复核；通过不自动授权提交、推送、归档或生产部署。
