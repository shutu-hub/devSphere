# 阶段三实施报告（可靠投递与多端）

日期：2026-11-29。仓库：`d:\GitHub\devSphere-im`，分支 `feature/backend-im-v1`。未提交改动均保留。

## 1. 实施摘要

阶段三在阶段二消息/会话闭环上补齐：**数据库发件箱租约发布、多连接租约、Bootstrap/增量同步、联系人与群写路径进入事件链、设备撤销传播、REMOVED 权限与若干阶段二缺口修复**。`MESSAGE_ACK stage=PERSISTED` 仍只表示数据库提交。

## 2. 当前实现状态表

| 能力 | 当前实现 | 契约状态 | 代码位置 | 阶段三动作 | 风险 |
|---|---|---|---|---|---|
| 数据库事件/发件箱 | 已实现 | IMPLEMENTED（同步侧） | `im_event` + `ImEventWriter` + `ImOutboxPublisher` | 租约领取、失败退避、DEAD | Redis 不可用时事件积压 PENDING/FAILED |
| 多设备连接租约 | 已实现（本机+fencing） | WS v2 | `ImConnectionLease` + `ImWsV2Service` | connectionId+version 条件删除 | Redis 全量连接目录仍以本机登记+旧 `im:location` 为主 |
| 跨节点投递 | 部分 | WS | `RedisImEventBroker` 广播 + 本机 fanout | PubSub 广播 | 节点宕机窗口靠增量同步补偿 |
| Bootstrap | 已实现 | IMPLEMENTED | `ImSyncService` / `ImSyncController` | 一致会话快照+水位 | 超过 500 会话报错不截断 |
| 用户事件增量 | 已实现 | IMPLEMENTED | `GET /im/v1/sync/user-events` | 签名游标+upperBound | 过滤无权后仍推进扫描 |
| 房间事件增量 | 已实现 | IMPLEMENTED | `GET /im/v1/rooms/{id}/events` | 同上 | REMOVED 拒绝整接口 |
| 会话撤销传播 | 已实现 | IMPLEMENTED（auth 已有） | Redis `im:session:revoked` + WS close | 丢失靠 Token 缓存校验 | 跨库 USER 事件非认证同事务 |
| 联系人/好友关系事件 | 已实现 | IMPLEMENTED | `ImContactService` | 申请/接受幂等+USER 事件 | 用户搜索仅为数字 ID |
| 群资料/成员事件 | 已实现 | IMPLEMENTED | `ImGroupService` | 建群幂等+ROOM/USER 事件 | 旧 `/group` 成功不等于自动写新事件，除非走新接口 |
| 附件权限同步 | 已实现（查询侧） | IMPLEMENTED | `ImAccessPolicy` + 下载 | REMOVED/LEFT 拒绝 | 事件不返回 object key |

## 3. 修改文件和每个文件的目的

- `im/application/ImEventWriter`：同事务写 ROOM/USER 事件与序号。
- `im/messaging/ImOutboxStore|Publisher|Broker|Fanout|Projector`：发件箱与投递。
- `im/application/ImSyncService` + `ImSyncController`：Bootstrap/增量。
- `im/application/ImContactService|ImGroupService` + Controller：新 HTTP 写路径。
- `ImAccessPolicy`：REMOVED/LEFT 不可读。
- `ImMessageCommandService`：`search_text` 截断 1024。
- `ImConversationService`：稳定分页 + USER 事件。
- `ImMessageQueryService`：搜索含归档表。
- `ImWsV2Service` / `AuthHandler`：多连接与慢连接跳过。
- `DesktopSessionService` + `ImSessionRevokeListener`：撤销广播。
- `deploy/sql/im/V008__event_outbox_ops.sql`：发件箱索引。

## 4. 数据库迁移和回退说明

见 `docs/im/phase-3-migration.md`。未连接生产库、未执行高风险 SQL。

## 5. HTTP/WS/同步接口状态变化

新接口由 `CONTRACT_ONLY` 改为 `IMPLEMENTED`（含联系人/群/同步）。WS `version=2` 保持；`PERSISTED` 语义未改。

## 6. 事件序号、游标、Bootstrap 和权限语义

- ROOM/USER 各自单调 `event_seq`。
- 游标 HMAC 绑定 scope/scopeId/upperBound；篡改 `INVALID_CURSOR`；保留期外 `SYNC_RESET_REQUIRED`。
- Bootstrap 与会话列表同一查询路径；REMOVED 不出现在列表。
- 撤回投影走当前消息状态，不回放原文。

## 7. 多设备、多节点和故障恢复行为

- 本机多 Channel；租约 version fencing，旧 unregister 不能删新连接。
- Redis 暂停：事件留在 DB，恢复后 `drainOnce` 继续。
- 租约超时：其他 owner 可领取；同批只有一个成功 markPublished。
- 毒消息：`FAILED`/`DEAD`，不标 PUBLISHED。

## 8. 测试命令及实际结果

Maven Wrapper 不存在。实际命令：

```powershell
& 'C:\Users\legion\.m2\wrapper\dists\apache-maven-3.9.11-bin\6mqf5t809d9geo83kj4ttckcbc\apache-maven-3.9.11\bin\mvn.cmd' -pl devSphere-chat/devSphere-chat-server -am test
& 'C:\Users\legion\.m2\wrapper\dists\apache-maven-3.9.11-bin\6mqf5t809d9geo83kj4ttckcbc\apache-maven-3.9.11\bin\mvn.cmd' -pl devSphere-chat/devSphere-chat-server -am verify
```

实际结果（本机 JDK 17、Docker 29.9.2、无 mvnw，Maven 3.9.11 完整路径）：

- `test`：chat-server Surefire 25 通过；auth-server 2 通过。
- `verify` Failsafe：`ImHttpQueryIT` 6、`ImMessageCommandIT` 3、`ImSyncRecoveryIT` 5、`ImContactGroupIT` 2、迁移 IT、`ImOutboxRecoveryIT` 3 通过（发件箱领取不再用 lease_until 精确匹配）。

## 9. 阶段二遗留问题

### 已修复

- REMOVED/LEFT 不可读历史/事件/附件鉴权入口。
- 1025 字符 CODE 截断写入 `search_text`。
- 同活跃时间会话分页加入 `roomId` 平局键。
- 归档纳入搜索 UNION。
- 撤回/已读/偏好写入 USER/ROOM 事件。
- 发送/撤回已持久化 `eventId/eventSeq`（阶段二已有插入，阶段三补发布器）。

### 仍存在

- 旧 `/chat` `/friend` `/group` 成功路径不会自动写完整新事件链，除非改走 `/im/v1` 或后续适配。
- 用户搜索无跨服务关键字检索（仅数字 ID）。
- 真实双进程多节点 WS 联调用 Testcontainers 模拟租约/发件箱，未拉起两套 Netty 进程。

### 无法验证

- 生产分片与 Nacos 路由拓扑。
- 真实 Redis 暂停对正在运行的本机 chat-server 进程（IT 用内存 broker 模拟）。

### 阻断项

- 无。本地 Docker/MySQL/Redis 可用于 IT。

## 10. 未验证环境条件与后续动作

- 未自动对真实 `dev_sphere` 库跑 V008。
- 建议在副本执行 V008 后观察 `im_event` 积压。
- 阶段四业务（公开接待等）未做。

## 11. 是否满足阶段三验收条件

仅在对应 IT 有证据的范围内：发件箱恢复、租约互斥、Bootstrap+增量、REMOVED 拒绝、撤回不泄原文、幂等建群/申请。双节点物理部署与 Redis 真暂停需环境联调补证，故**阶段三核心代码已落地，完整生产验收未宣称完成**。
