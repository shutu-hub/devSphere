# Social Moments 核心规则断言与失败基线记录

日期：2026-12-18；状态：**Apply 期间维护的规则断言/失败基线记录，最终补录**。
说明：实现前的完整失败运行时间序列未在本证据目录留存；本文件汇总各核心规则的断言、非法/失败输入基线，以及后续替换为真实依赖通过证据的位置。所有断言均保留在最终测试中，未通过删除断言求绿。2026-12-18 用户确认接受本补录记录作为 1.4 交付，并保留该时间顺序说明（见 `USER-DECISIONS.md`）。

| 规则 | 规则断言 | 失败/负向基线输入 | 最终真实依赖通过证据 |
|---|---|---|---|
| 幂等指纹 | 同 `client_moment_id`、同请求指纹重放只产生一条动态；同键不同语义拒绝；删除后不复活；并发同键只一条 | 同键不同正文、删除后重放、并发同键；重放响应不得带旧 preview | `moments_integration.rs`（replay/conflict/deleted/concurrent）；`moments_transaction_integration.rs`（失败发布无行）；独立验收发现的旧 preview 泄漏已修复并复验 |
| 可见性判定 | 非好友不可见；`private` 仅本人；`selected`/`excluded` 目标边界；拉黑/解除好友后不可见；作者本人可见 | 非好友 Feed/用户页/详情、非好友 target、重复 target、解除好友后旧可见性 | `moments_integration.rs` 隐私/受众/解除好友重加测试；`moments-privacy.e2e.mjs`、`moments-a11y.e2e.mjs` 权限拒绝 |
| 两级评论线程 | 一级评论/回复/回复对象；根删除级联、回复删除只一条；跨动态/已删除目标拒绝；计数一致 | 非作者删除、跨动态回复、重复/并发评论、根删除后列表 | `moments_integration.rs`、`moments-interactions.e2e.mjs`、`moments_transaction_integration.rs` 并发计数 |
| 隐私方向 | 双向隐藏独立持久化；全 false 删除；非好友拒绝；解除/重加保持；Feed/用户页/详情/封面/媒体 grant 全路径生效 | 非好友隐私 PUT、伪造方向、解除好友后读取 | `moments_integration.rs` 隐私测试；`moments-privacy.e2e.mjs` 开关后真实 Feed 隐藏/恢复 |
| 封面与文件引用 | 封面/媒体仅合法 purpose/kind/尺寸/活动内容；非本人/删除/不可见拒绝；9 图分块、视频 MIME、Files grant 与 Worker 确认/释放/重放 | 错误 purpose、10 图、双视频、重复媒体、非法 grant/issuer/purpose、未确认引用、重复/乱序事件 | `moments_integration.rs` 媒体/视频/九图/grant；`files-nats-integration.log`；`e2e-moments.log` 真实视频播放；独立验收发现的视频 MIME 缺陷已修复 |
| 游标绑定 | keyset 游标绑定 viewer/排序，非法/篡改/跨用户拒绝；分页稳定、不重复、不漏页 | 跨用户游标、非法游标、并发新增/删除、多页 | `moments_integration.rs` Feed 游标测试；`moments-pagination.e2e.mjs`；SQL P99 Feed |
| 批量预览/无 N+1 | 一批 moments 使用集合 SQL 取 likes/comment/media/viewer_liked；不在 item 内循环查询 | 20 条动态一次 Feed 预览；并发渲染计数 | `moments-transaction_integration.rs` 20 条批量 preview；`moments.rs` `ANY($1::bigint[])` 查询；`sql-p99-social.md` |
| 计数事务/失败无半写 | 点赞/评论/删除计数同事务更新，与行数一致；外部 Files/Identity/Collaboration 调用在本地事务开始前，事务内无外部网络调用；失败无动态/引用半写 | 错误 purpose 发布、并发点赞/评论/删除根评论、重复/失败发布 | `moments_transaction_integration.rs` 2/2；`moments_integration.rs` 幂等/删除/并发；`moments.rs` 事务边界审阅（reserve 在 `pool.begin()` 前）；`schema_contract.rs` |

## 失败基线保留说明

- 实现后的全部失败/拒绝断言仍在测试中，未被删除；独立验收报告中的失败与随后的修复记录保留在 `final/` 各轮报告与 `REPORT.md` §3.5。
- 本文件无法证明“失败基线运行早于实现”的时间顺序；该过程缺口在 `REPORT.md` §4 与验收矩阵中单列，不用当前通过结果掩盖。
