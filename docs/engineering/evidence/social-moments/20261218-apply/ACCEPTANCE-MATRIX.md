# Social Moments 验收矩阵（Apply 证据）

日期：2026-12-18；对应验收计划：[social-moments-acceptance-plan.md](../../../../docs/engineering/social-moments-acceptance-plan.md)。
本表是执行记录，不是最终独立验收结论。状态含义：`passed` 已有本轮真实证据；`partial` 有部分证据/已知限制；`blocked` 真实依赖或并发外部条件阻塞；`pending` 待独立验收。
详细结果与命令见 [REPORT.md](REPORT.md) 与 `logs/`。

## 2. 环境、数据与迁移

| 验收项 | 状态 | 证据 / 说明 |
|---|---|---|
| 隔离容器/卷/网络、独立 Social DB/角色/server/outbox/NATS 用户 | passed | `BASELINE.md`、`start-services-social-it.sh`、当前服务 health 200；未触碰其他项目栈 |
| 真实 MinIO/S3 与同一工作树构建的 Identity/Collaboration/Files/Electron | passed | Social/Files/Identity 集成测试、真实打包 Electron E2E；Files 对象内容读取 |
| seed：≥5k 用户、≥50k 好友、≥100k 动态、≥300k 媒体、≥50k 目标、≥1M 赞/评论、≥20k 隐私、≥1k 封面 | passed | `logs/seed-counts.log`：10,677 users、52,630 friendships、101,209 moments、300,271 media、50,020 targets、1,005,045 likes、1,006,976 comments、20,004 privacy、1,038 covers |
| seed：500 好友用户、0 动态用户、大赞/大评论、隐私隐藏、9 图/视频 | passed | `seed-social-representative.sql`、`seed-collaboration-representative.sql`、`seed-identity-representative.sql`；500 好友用户与 100 个零动态用户 |
| seed：被拉黑/解除好友样本 | partial | 隐私隐藏样本与 50 组 `user_blocks` 样本已 seed；解除好友为运行时动作，非好友状态由零动态用户/非好友关系覆盖，未单独持久化“历史好友”样本 |
| 图片/视频合法/非法、超限、活动内容、非本人、已删除/不可见文件拒绝 | passed | `moments_integration.rs` 的媒体/九图/视频/错误 purpose/非法分布测试；Files 上传/引用回归 |
| Social 0001 fresh/升级/重复/失败回滚、FK=0/UUID=0/授权 | passed | `schema_contract.rs`、`migration_contract.rs`、`logs/social-unit.log`、`preapply-migration-rehearsal.log` |
| Files 0002 保留既有行升级、旧用例回归 | passed | `files-unit.log`、`files-nats-integration.log`、`files` integration tests；当前 Files 100,217 files 保留 |
| Identity/Collaboration 不新增迁移；token/caller 矩阵 | passed | Identity unit/tests；内部 friend/file token 测试；`logs/identity*`/`social-moments-integration.log` |
| runtime 不能 DDL/建角色/跨库；migrator 仅迁移 | passed | schema/role 合约测试与脚本检查；迁移演练使用 migrator 角色 |
| 本地开发库应用前备份/恢复校验与迁移 | passed（用户接受演练） | `preapply-migration-rehearsal-social-it.sh` 在临时真实 PostgreSQL 集群完成备份/恢复/迁移；用户确认接受该演练、不重建隔离库（`USER-DECISIONS.md`） |

## 3. 功能与契约矩阵

### 3.1 动态与媒体

| 验收项 | 状态 | 证据 / 说明 |
|---|---|---|
| 文本、1..9 图、1 视频、0 媒体边界；空/10 图/混合/重复/非法 kind/坏文件等拒绝且无副作用 | passed | `moments_integration.rs` 多个媒体/九图/视频/拒绝测试；`moments-transaction-integration.log` 错误 purpose 无 moment 行 |
| client_moment_id 幂等重放、同键冲突、删除后拒绝、并发同键只一条 | passed | `moments_integration.rs` 重放/冲突/删除/并发测试 |
| 仅作者删除、重复删除、删除后 Feed/详情/互动/grant 不可见 | passed | `moments_integration.rs`；E2E `moments.e2e.mjs` 作者删除 |
| 媒体确认/释放 Outbox 可恢复、延迟/重复/乱序安全；九图分块、Worker 重启/故障 | passed | `outbox_fault_integration.rs`、Files NATS/引用测试、`files-nats-integration.log`；NATS/Worker 重启证据 |
| 真实 Files 上传/grant/读取；错误 issuer/purpose/session/file、过期/篡改 grant 拒绝；非媒体/不可见不可获签 | passed | `moments_integration.rs` media/grant/视频读取与错误 grant；Files grant 测试 |

### 3.2 Feed、用户页、详情与可见性

| 验收项 | 状态 | 证据 / 说明 |
|---|---|---|
| 本人+好友 Feed、空 Feed、多页 keyset、并发增删、游标非法/篡改/跨用户 | passed | `moments_integration.rs`；E2E 分页/刷新；SQL P99 Feed |
| 本人/好友/非好友/不存在/隐藏目标/拉黑/解除好友后的用户页与封面 | passed | `moments_integration.rs` 隐私/受众/解除好友重加；E2E 隐私双向 |
| private 仅本人、selected/excluded 受众边界、发布受众校验 | passed | `moments_integration.rs` selected/excluded/privacy 测试 |
| Feed/详情/用户页计数、媒体顺序、viewer_liked、预览一致；删除/隐藏/解除后旧缓存 | passed | 后端集成测试通过；Web 已对齐 v5；`chat-contacts.e2e.mjs` 与 `moments-relations.e2e.mjs` 验证解除好友/拉黑及 Moments 缓存隐藏 |

### 3.3 点赞、评论与并发

| 验收项 | 状态 | 证据 / 说明 |
|---|---|---|
| 点赞重复/并发/取消/不可见/已删除；唯一键、非负、终态一致；B 类热点单独压测 | passed | `moments_integration.rs`、`moments-transaction-integration.log`、`performance-b-class.log` |
| 一级/回复/回复的回复/跨动态/已删除目标；根删除级联；回复删除一条；权限矩阵；计数 | passed | `moments_integration.rs`；E2E interactions；事务测试删除根评论计数 |
| 评论/动态删除、点赞/动态删除并发、失败无半写 | passed | 事务集成测试的并发点赞/评论/删除；`outbox_fault_integration.rs`；`moments-transaction-integration.log` |

### 3.4 隐私、封面与用户边界

| 验收项 | 状态 | 证据 / 说明 |
|---|---|---|
| 双向隐私默认/持久化/全 false 删除/非好友拒绝/好友解除重加/Feed/用户页/详情/封面/媒体 grant 生效 | passed | `moments_integration.rs` 隐私/受众/解除好友测试；E2E `moments-privacy.e2e.mjs` |
| 封面设置/替换/清除、重复/并发、非图片/非本人拒绝、旧引用释放、可见性联动 | passed | `moments_integration.rs` cover；E2E `moments.e2e.mjs` 封面设置 |
| 会话撤销/过期、跨用户 ID 冒用、伪造作者/受众/回复对象拒绝且无副作用 | passed | `moments-privacy.e2e.mjs`/`moments-session.e2e.mjs`；`moments_integration.rs` 权限断言 |

### 3.5 依赖失败与恢复

| 验收项 | 状态 | 证据 / 说明 |
|---|---|---|
| Identity 不可用/超时：不伪造身份；有效请求不受影响；恢复 | passed | `observability-dependency.log`；`moments-a11y.e2e.mjs` 依赖失败态 |
| Collaboration 不可用/超时/非预期：不空集假成功；恢复后正确 | passed | `failure-matrix-social-it.log`；`dependency_failure_integration.rs` |
| Files 预留/校验/对象存储不可用：发布/封面不假成功；grant/字节失败可恢复；Outbox 对账 | passed | `failure-matrix-social-it.log`；`moments-resilience.e2e.mjs` 上传失败/取消；Files/Worker 测试 |
| PostgreSQL 重启、NATS 中断/重启、Outbox Worker 中断；续投/无孤儿 | passed | `postgres-restart-social-it.log`、`nats-outage-social-it.log`、`outbox_fault_integration.rs` |
| 旧/重复/乱序确认/释放、错误 ref/version/未知事件：DLQ/失败记录、不误确认/释放 | passed | Files NATS/引用生命周期/Stickers 回归、`files-nats-integration.log` |

## 4. SQL、索引与性能

| 验收项 | 状态 | 证据 / 说明 |
|---|---|---|
| 代表性 seed 上的全部核心 DML EXPLAIN、索引/扫描/排序 | passed | `logs/explain-social.log`、`logs/explain-files.log`；Feed 容量限制单列 |
| 单表/关键多表 SQL P99 预算 | passed | `logs/sql-p99-social.md`、`logs/sql-p99-files.md`；Feed 500 好友 P99=35.07ms>10ms 已记录限制；其余满足 |
| 1/5/10 并发、每档≥1,000 样本、A/B 分离 | partial | `performance-a-class.log`（1,198 样本/档；A 总 P99@10 40.87ms，`a_feed` P99@10 52.10ms 未持续满足 50ms 目标；含 cover PUT/clear、回复创建/删除）、`performance-b-class.log`（1,500 样本/档；B 总 P99@10 45.69ms） |
| CPU/内存/连接/锁/Outbox/JetStream 积压与回落 | passed | `soak-resources.log` 采样 CPU/内存/连接/锁/Outbox；NATS 采样 FILES_REF_EVENTS/DLQ；压力后 outbox pending/failed=0，consumer ack/pending=0（`nats-consumer-after-soak.log`） |
| 10 分钟持续压力及恢复 | passed | `soak-social-it.log`：600s、525,655/525,655、0 失败、P99=30.24ms、A-feed P99=49.88ms、恢复 Feed 200 |
| Files/媒体字节与授权延迟 | passed | `performance-media.log`：upload/grant/content 三档；上传 p99@10=568.15ms 单列 |
| 24 小时与客户端帧率/规模容量 | blocked/limit | 未执行 24h soak 与独立客户端帧率；仅在 REPORT §4 记录为限制，不伪造容量结论 |

## 5. UI / Electron / 无障碍

| 验收项 | 状态 | 证据 / 说明 |
|---|---|---|
| 真实打包 Electron、普通 ACL、sandbox、真实 IPC/服务 | passed | `e2e-moments*.log`、`electron-fixture-e2e.log`；打包副本运行 |
| 文本/多图/视频/Feed 分页/详情/点赞/评论/回复/删除/作者删除/用户页/封面/隐私/媒体/清理 | passed | 主路径、九图/视频、分页、互动、隐私、依赖失败已覆盖；v5 对齐后解除好友/拉黑真实 UI 与 Moments 缓存隐藏已通过 |
| 安全边界、错误 grant、上传策略、Main 不泄露 token/grant | passed | 主进程 bridge fixture、Files grant 测试、E2E 断言 |
| 1280/960/760/390、对比度/44px/焦点/ARIA/reduced-motion | passed | `e2e-moments-a11y.log` 4/4；亮/暗双主题未单独截图，按限制记录 |

## 6. 观测、秘密与文档

| 验收项 | 状态 | 证据 / 说明 |
|---|---|---|
| health、请求/错误/依赖失败/锁/Outbox/资源指标 | passed | `/metrics` 指标、`observability-dependency.log`、`soak-resources.log` |
| 日志无正文/文件名/token/grant/DSN；秘密扫描 | passed | `secret-scan.log`、`gitignore-env-check.log`、`observability-dependency.log` |
| 服务 token 不同、恒时校验、错误 caller 拒绝；NATS ACL | passed | Identity/Files/Social token tests、`files-nats-integration.log` |
| 运行文档/环境示例/启动顺序/备份/恢复/已知限制 | passed | `syncwave-rust/README.md`、`syncwave-web/README.md`、`REPORT.md`、`BASELINE.md` |

## 7. 最终独立验收

| 验收项 | 状态 | 证据 / 说明 |
|---|---|---|
| 所有代码/OpenSpec/证据绑定同一工作树；最终独立 Subagent 重跑关键子集并给结论 | passed（用户接受非冻结工作树） | 第 4 轮 [独立验收报告](../final/20261218-independent-4/REPORT.md)：passed；按用户决定记录并发/非冻结与容量限制；前 3 轮 failed 保留为历史 |

## 未执行、阻塞与限制（不得被其他通过项抵消）

1. **1.4 预实现规则/失败基线记录**：实现前时间顺序未留存；用户已确认接受补录的 `RULE-BASELINE.md`（见 `USER-DECISIONS.md`）。
2. **同步/关系写入 UI**：Web 已按用户授权对齐到 v5；`chat-contacts.e2e.mjs` 与 `moments-relations.e2e.mjs` 通过，已解除阻塞。
3. **24 小时 soak、客户端帧率/规模容量**：未执行；6.2 只完成 10 分钟 soak 与媒体字节测量，不能推断长期或无限容量。
4. **seed 被拉黑/解除好友样本**：已补 50 组 `user_blocks` 样本；解除好友为运行时动作，非好友状态由零动态用户/非好友关系覆盖。
5. **Files/媒体上传吞吐**：P99@10=568.15ms，已记录为媒体链路限制，未做进一步优化。
6. **Feed 500 好友 A 类**：最新总 P99@10=40.87ms，`a_feed` P99@10=52.10ms，略超 50ms 目标（独立干净复跑曾 39.85ms），保留为容量限制/波动。
7. **Outbox 长时间故障/重放**：NATS 中断/恢复、unsupported-schema 毒消息 failed 记录、Files poison/DLQ 与 Worker 回归已覆盖；尚未做长时间重放全矩阵。
