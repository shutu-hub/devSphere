# im-openim-message-pipeline 基线记录

日期：2026-12-17（Asia/Shanghai）；状态：Apply 前只读基线采集完成；不是实现/验收通过声明。

本记录只证明切换前环境、数据、备份与旧运行态，不代表新消息链已实现或任何验收通过。代码/二进制/容器在采集时保持旧消息链运行，未停止或重启任何服务。

## 1. 环境与版本

- 工作区：`C:\Project\开发项目\devSphere`；分支 `refactor`；HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。`git status` 采集时含 690 个已修改文件和 8 个未跟踪顶层条目（这是接手时已有的未提交状态，未清理/覆盖）。
- 执行环境：WSL Ubuntu-22.04，Docker 29.8.1 后端；固定 Rust 镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；项目网络 `syncwave-s1-20261215_default`；项目容器 `syncwave-s1-*`。
- 采集时所有项目应用与基础设施容器为 Up：Identity、Collaboration、Outbox、Files、Files Worker、Router、Realtime A/B、PostgreSQL、Redis、NATS、MinIO。旧 Router 与旧消息 Outbox 消费者仍在运行，这是切换前状态。
- 健康检查：`17001/17002/17003/17004/17005` 的 `/health/ready` 均为 `200`。
- 参考的旧证据目录：[旧最终报告](../wechat-im-parity/final/20261217-final/REPORT.md)；旧证据对本变更新消息主链不构成通过依据。

## 2. 数据基线（真实项目 PostgreSQL）

查询使用项目 PostgreSQL 管理员只读 SQL；未打印密码/DSN。

| DB | 指标 | 值 |
|---|---|---:|
| `syncwave_collaboration` | messages | 80,128 |
| `syncwave_collaboration` | rooms | 9,007 |
| `syncwave_collaboration` | room_members | 68,099 |
| `syncwave_identity` | users | 4,624 |
| `syncwave_collaboration` | migration 版本 | 1–7（collaboration init、remove foreign keys、contacts and blocks、group management、conversation pin、room avatar、sticker favorites） |
| `syncwave_collaboration` | outbox 总计 / pending | 206,436 / 0 |

`outbox_events` 按类型/状态：`message.created` published 80,133；`message.updated` published 6,238；`room.created` published 9,006；`room.member.changed` published 77,413；`file.reference.confirmed` published 18,497；`file.reference.released` published 15,090；`file.scope.released` published 59。切换前没有 pending 的旧消息 Outbox 行；迁移验证需在受控 fixture 中显式制造并清理样例。

现有系统中存在多组 500 成员群（`rooms.type=group`，active member 上限 500）；验收 B 类 500 成员群可复用/冻结其中一个独立 group，但须在最终 fixture 中明确 ID、成员账号、校验和，并保证不破坏非测试数据。B 类在线 500 个不同成员的真实 WS 连接仍需构造/验证，不能把成员行当作在线接收证据。

其他数据库包括 `syncwave_files`、以及历史测试用的 `syncwave_collab_fresh_*`/`syncwave_collab_upgrade_*` 临时库；基线和后续切换不得清理它们，除非用户另行授权。

## 3. 备份

在 WSL 的 `/root/syncwave-backups/20261217-openim-pre/` 保存了只读采集前 PostgreSQL custom-format 备份（不在仓库内，不包含在证据提交中）：

| 文件 | 大小 | SHA-256 |
|---|---:|---|
| `syncwave_collaboration.dump` | 20M | `6fb129eda51f972afa27303288228b7947e2d6de24d8aec419fe18f38648e2fa` |
| `syncwave_files.dump` | 2.2M | `8aa2419129a2b3bf73b3fbd6e9bb2aebec205dad2759116a31cdc51a9e816864` |
| `syncwave_identity.dump` | 1.2M | `675fccfdc5e067fc6f2d25a68763f309fe95b7c78359743d913c9f6e7adfbfc6` |

备份文件含测试数据/凭据派生值，不写入文档、不加入版本控制、不打印内容。Redis/NATS/文件对象未做整库备份；本变更的消息持久事实以 PostgreSQL 为长期历史，切换前旧消息/文件数据保留在原卷。

## 4. NATS 基线

只读查询（setup 凭据，不输出消息正文）：

| Stream | messages | first_seq | last_seq | subjects |
|---|---:|---:|---:|---|
| `SYNCWAVE_COLLABORATION_EVENTS` | 86,986 | 85,805 | 172,790 | `events.collaboration.>` |
| `SYNCWAVE_FILES_REF_EVENTS` | 33,681 | 1 | 33,681 | `events.files.file_reference.>` |
| `SYNCWAVE_REALTIME_DLQ` | 1 | 1 | 1 | `events.realtime.dlq` |
| `SYNCWAVE_FILES_REF_DLQ` | 6 | 1 | 6 | `events.files.dlq` |

当前源码/既有 setup 记录的消费者：`SYNCWAVE_COLLABORATION_EVENTS` 的 `realtime-router`；`SYNCWAVE_FILES_REF_EVENTS` 的 `files-reference-reconciler`。旧协作事件流还包含大量历史 `message.created`/`message.updated` 事件；最终验收时旧 Router/旧消息事件路径必须退役。新消息流/新 consumer 尚未存在。

基线 JetStream 配置来源为 `nats_p1_setup` 与 `nats.conf`：旧业务流 7d、协作流 64MiB/256KiB、duplicate window 120s；全局 file store 256MiB（新消息流容量需在实现前重新配置并按真实验收记录）。

## 5. Redis 基线

Redis 容器启动命令使用 `--aclfile /tmp/syncwave.acl --appendonly yes`。ACL（密码已脱敏）只有：默认用户关闭；`health`（ping）；`fixture`（仅 `syncwave:fixture:*` 的 set/get/ttl/del）；`identity`（仅 `syncwave:identity:*` 的 set/getdel/ttl）；`realtime`（仅 `syncwave:realtime:*` 的 get/set/del/expire/ttl/sadd/srem/smembers）。尚未有 message 用户、owner registry 或消息序号/缓存键权限。Redis 是单节点真实项目容器；AOF 开启，尚未有 HA 拓扑。

## 6. 旧运行二进制与健康

采集时 target volume 中各应用二进制 SHA-256（与旧最终冻结清单一致，说明尚未构建/部署新代码）：

| 二进制 | SHA-256 |
|---|---|
| `identity-server` | `e00d96db39f6a4d03c1a2a1cd7daa5c0ad10e2ea0aea8c7cc576e435c8526e2b` |
| `collaboration-server` | `e9c333e4dc69561b32be6a284ad98193cf8f5abe2ef969d0683f6c299bc421fd` |
| `collaboration-outbox` | `19be24179e14b2505448c7fdd13951c2b8144bc6e7bdb28094e858c763f8a957` |
| `files-server` | `55d4b8b4335ab4b028d789470afe97828aed66d59a73df9c3320781e36464c16` |
| `files-worker` | `a350fc9482e8d14a8e251accd7f3fab6796a78172fc9fea2d060f7cc29cda204` |
| `realtime-gateway` | `2b5514681b63033fe39b741bf5b4702cdc1303a4c59985d4d6faf9b9d091035e` |
| `realtime-router` | `eef73d5808374507f52d250a07f68a928e4c8081eb8899ba364bfa22722a2b47` |

`nats_p1_inspect` 基线帮助查询的 SHA-256：`c556a454931de1ee489bf7d3191904dea7256c4b8b79209c39cb4b4770ca9e25`。

## 7. 采集限制

- 尚未修改产品源码；本目录只记录切换前状态与备份。新消息流/新 Worker/Push/Redis 键/新协议均未开始实现。
- Redis/NATS 监控/管理端未启用 HTTP 监控端口；消费者名称来自当前 setup/运行证据，最终验收须以真实 NATS API/项目工具再次核对实际消费者状态。
- 任何旧最终验收中的 80k 数据、4.6k 账号、500 成员群是本次基线/验收种子的一部分，而非生产容量承诺。
