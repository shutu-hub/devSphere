# 任务 1.3 证据：当前业务基线、迁移前备份与恢复验证

日期：2026-12-17（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；状态：**任务 1.3 已完成**。对应任务见 [openim-im-parity tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)，Phase 0 审计见 [REPORT.md](REPORT.md)。

## 1. 范围与结论

- 在只读查询和成功恢复的前提下，记录了当前真实 PostgreSQL/Redis/NATS JetStream/MinIO 的业务基线；在服务器运行状态下完成 PostgreSQL 逻辑备份、Redis 数据目录归档、NATS JetStream 文件存储归档、MinIO 对象存储文件归档。
- 备份位于 WSL 的 `/root/syncwave-backups/20261217-openim-im-parity-pre`，目录权限 `700`；完整清单与 SHA-256 见 [backup-manifest.txt](baseline/backup-manifest.txt)，校验见 [backup-verification.txt](baseline/backup-verification.txt)。
- 四个依赖的备份均完成了恢复演练：PostgreSQL 恢复为临时数据库、Redis/NATS/MinIO 恢复为临时实例，并比对计数；没有发现错误或丢失。备份校验全部为 `OK`。
- 原 PostgreSQL 源库计数在备份和恢复后保持不变；全程未执行 schema 迁移、DDL、清空、删除或修复操作，未停止项目服务。临时数据库、临时容器、临时网络和临时恢复目录均已清理，备份保留。
- 未使用 mock、内存替身或固定成功结果；所有计数来自真实服务或从真实备份恢复出的实例。
- 说明：本轮没有可执行的 OpenIM parity schema 迁移，因此没有对真实 DDL 做迁移/回滚演练；已做的是迁移前备份/恢复演练并验证既有数据不被删除。真实迁移/回填/回滚边界的演练由任务 12.7 负责，届时使用本基线及新的备份证据。
- 备份包含业务数据及身份库中的凭据摘要，必须按敏感数据管理；本证据目录只保存计数、摘要、脚本和任务元数据，不保存密码、token、DSN 或备份内容。

## 2. 备份集合

| 文件（位于备份目录） | 字节 | 内容 |
|---|---:|---|
| `syncwave_identity.dump` | 1,223,190 | `syncwave_identity` 的 `pg_dump -Fc` |
| `syncwave_collaboration.dump` | 20,714,233 | `syncwave_collaboration` 的 `pg_dump -Fc` |
| `syncwave_files.dump` | 2,291,465 | `syncwave_files` 的 `pg_dump -Fc` |
| `redis-data.tar` | 5,304,320 | 运行中 Redis 的 `/data`（AOF 目录与 RDB） |
| `nats-data.tar` | 84,240,384 | 运行中 NATS 的 `/data/jetstream` 文件存储 |
| `minio-data.tar` | 14,942,009,344 | 运行中 MinIO 的 `/data` 对象存储 |
| `nats-server.conf` | 4,642 | 当前 NATS 配置副本 |
| `nats-server-verify.conf` | 4,658 | 原配置副本 + 临时验证用 `http_port: 8222` |

每个大文件旁保留对应 `.sha256` 文件；NATS 配置哈希见 `nats-config.sha256`。备份目录本身的生成时间集中在 2026-12-17 22:30–22:36 +08；校验时间见校验记录。`syncwave_*` 之外的两个临时 Postgres 数据库（`syncwave_collab_fresh_*`、`syncwave_collab_upgrade_*`）不属于业务库，未纳入备份。

## 3. PostgreSQL 当前业务基线

源库大小（[postgres-sizes.txt](baseline/postgres-sizes.txt)）：`syncwave_identity` 13 MB、`syncwave_collaboration` 208 MB、`syncwave_files` 37 MB。

### 3.1 Identity（`syncwave_identity`）

| 项目 | 计数 |
|---|---:|
| users | 4,624 |
| user_credentials | 4,624 |
| devices | 4,869 |
| sessions | 4,869 |
| 已应用迁移（`_sqlx_migrations`） | 2 |
| public 索引数 | 9 |

原始计数见 [postgres-identity.txt](baseline/postgres-identity.txt)。

### 3.2 Collaboration（`syncwave_collaboration`）

| 项目 | 计数 |
|---|---:|
| rooms（总数） | 9,007 |
| └ direct | 301 |
| └ group | 8,706 |
| └ active | 8,894 |
| └ disbanded | 113 |
| room_members（总行数） | 68,099 |
| room_members（active，`left_at IS NULL`） | 25,092 |
| room_pairs | 301 |
| messages（总数） | 80,129 |
| └ text/plain | 70,860 |
| └ image | 6,193 |
| └ sticker | 3,055 |
| └ file | 21 |
| room_events | 86,341 |
| outbox_events（总数，全部 published） | 206,436 |
| └ message.created / published | 80,133 |
| └ message.updated / published | 6,238 |
| friend_requests | 4,007 |
| friendships | 3,604 |
| contact_remarks | 227 |
| user_blocks | 270 |
| user_control_events | 100,631 |
| user_sticker_favorites | 140 |
| user_sync_counters | 6,862 |
| 搜索相关表（`%search%`） | 0 |
| 已应用迁移（`_sqlx_migrations`） | 7 |
| public 索引数 | 30 |

原始计数见 [postgres-summary.txt](baseline/postgres-summary.txt)（查询结果）与 [postgres-collaboration.txt](baseline/postgres-collaboration.txt)（全部表逐行计数）。当前 Outbox 没有 pending/failed 状态行；旧消息事件留在 outbox 的历史 published 行中，业务队列为空。

### 3.3 Files（`syncwave_files`）

| 项目 | 计数 |
|---|---:|
| files | 104,075 |
| file_references（总数） | 3,378 |
| └ message | 3,220 |
| └ room_avatar | 33 |
| └ sticker_favorite | 125 |
| 已应用迁移（`_sqlx_migrations`） | 1 |
| public 索引数 | 6 |

原始计数见 [postgres-summary.txt](baseline/postgres-summary.txt) 与 [postgres-files.txt](baseline/postgres-files.txt)。

## 4. Redis 当前业务基线

- 当前 Redis ACL 故意不授予业务用户 `DBSIZE`、`SCAN`、`BGSAVE`、`CONFIG` 等命令；没有管理员凭据，因此没有修改 ACL，也没有从在线实例执行通用命令。计数来自同一份备份恢复到临时 Redis 后的读取。
- 恢复实例的计数（[redis-counts.txt](baseline/redis-counts.txt)）：`DBSIZE=9007`，`db0:keys=9007,expires=0`。
  - `syncwave:message:*` = 9,007；全部为 `syncwave:message:room:*:seq`（9,007 个）。
  - `syncwave:message:idem:*`、`prepare:*`、`id:*`、`room:*:msg:*`、`owner:*` = 0。
  - `syncwave:realtime:*`、`syncwave:identity:*`、`syncwave:fixture:*` = 0。
  - 这与 PostgreSQL 的 9,007 个房间一致；快照时没有活跃会话/在线租约/幂等键。
- 恢复日志显示加载了 AOF 基础文件（基础 RDB 读到 0 个键），随后恢复实例暴露 9,007 个键；备份中同时保留 `/data` 的 AOF 目录与 RDB。

## 5. NATS JetStream 当前业务基线

当前运行配置未启用 HTTP 监控端口；计数来自备份恢复到临时 NATS 后的 `/jsz?accounts=true&streams=true&consumers=true`，原始输出见 [nats-jsz.json](baseline/nats-jsz.json)，摘要见 [nats-streams.txt](baseline/nats-streams.txt)，恢复日志见 [nats-restore-log.txt](baseline/nats-restore-log.txt)。

- 账户 `SYNCWAVE_P1`：**8 个 stream、49 个 consumer、120,674 条消息、83,818,254 字节**。
- 逐 stream：

| stream | messages | consumers |
|---|---:|---:|
| `SYNCWAVE_MESSAGE_TO_REDIS` | 0 | 16 |
| `SYNCWAVE_MESSAGE_TO_PUSH` | 0 | 16 |
| `SYNCWAVE_MESSAGE_TO_PERSIST` | 0 | 16 |
| `SYNCWAVE_MESSAGE_DLQ` | 0 | 0 |
| `SYNCWAVE_COLLABORATION_EVENTS` | 86,986 | 0 |
| `SYNCWAVE_REALTIME_DLQ` | 1 | 0 |
| `SYNCWAVE_FILES_REF_EVENTS` | 33,681 | 1 |
| `SYNCWAVE_FILES_REF_DLQ` | 6 | 0 |

- 没有 `realtime-router` consumer；49 个 consumer 与当前消息主链（3 × 16 分片）+ Files 对账一致。NATS 备份在运行中的源实例上归档，恢复验证副本只把配置副本追加临时监控端口 `8222`，源配置未变。

## 6. MinIO 当前业务基线

- 源 MinIO 与恢复实例的桶和计数完全一致（[minio-counts.txt](baseline/minio-counts.txt)）：

| bucket | objects | bytes |
|---|---:|---:|
| `syncwave-files` | 104,973 | 14,745,465,970 |
| `syncwave-files-test` | 8 | 4,010 |
| **合计** | **104,981** | **14,745,469,980** |

- 对象总数比 Files 表的 104,075 行多 906 个；报告只记录该差异，未删除或修正任何对象。

## 7. 恢复演练与验证

- **PostgreSQL**：使用 [restore-verify-postgres.sh](baseline/scripts/restore-verify-postgres.sh) 为三个库创建临时数据库，`pg_restore --no-owner --no-privileges` 恢复 schema、约束、索引和数据；逐个库比对全部 public 表的精确 `count(*)` 与索引数，全部 `MATCH`（[restore-verification.txt](baseline/restore-verification.txt)）。每个库恢复退出码为 0，源库计数前后不变，临时库随后删除。角色/所有权/授权不属于本次数据恢复演练的验证范围（数据备份不包含集群级角色）；真实灾难恢复需按 provisioning 先恢复角色。原始恢复计数见 `postgres-*-restored.txt`、`postgres-summary.txt`。
- **Redis**：使用 [restore-verify-redis.sh](baseline/scripts/restore-verify-redis.sh) 在隔离临时容器加载归档，读取 `DBSIZE`、keyspace 和关键前缀计数；服务可用且可读出 9,007 个键，未修改源 Redis。
- **NATS**：使用 [restore-verify-nats.sh](baseline/scripts/restore-verify-nats.sh) 在隔离临时网络恢复 JetStream 文件存储；日志显示全部 8 个 stream 和 49 个 consumer 成功恢复、服务 ready；`/jsz` 计数与上表一致。临时配置只增加监控端口，原配置副本另存并分别校验。
- **MinIO**：使用 [restore-verify-minio.sh](baseline/scripts/restore-verify-minio.sh) 恢复临时 MinIO；恢复实例健康并返回与源一致的桶/对象/字节计数。
- 全部备份通过 `sha256sum -c` 校验（[backup-verification.txt](baseline/backup-verification.txt)）；生成清单见 [backup-manifest.txt](baseline/backup-manifest.txt) 与 [verify-backups-and-manifest.sh](baseline/scripts/verify-backups-and-manifest.sh)。证明：没有新 schema 迁移；源 PG 计数与源服务状态未被备份/恢复动作改变。基线采集/汇总脚本见 [collect-postgres-detail.sh](baseline/scripts/collect-postgres-detail.sh)。
- 临时容器和网络已清理（检查结果为空）；临时恢复副本已删除，备份集合与校验文件保留。项目源容器在演练后仍全部运行且健康（PG `pg_isready`、Redis `PING`、MinIO ready；NATS/应用容器状态正常）。

## 8. 后续边界

任务 1.3 已在 Phase 0 的基线/备份/恢复门禁上完成并已在 [tasks.md](../../../../../../openspec/changes/openim-im-parity/tasks.md) 勾选；任务 12.7 仍将针对真实迁移执行 DDL/回填/回滚与权限演练。下一步按计划冻结 v5 协议契约（任务 2.1）并开始实现；本轮未提交、推送、归档或进行生产操作。
