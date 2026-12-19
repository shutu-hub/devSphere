# S5 Sync/Recovery 真实实现与自测报告

日期：2026-12-16；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。工作区包含未提交的 S5 源码、测试、文档和证据（环境快照记录 601 行 `git status --porcelain --untracked-files=all`）；未执行提交、推送、归档、分支切换或生产部署。

**结论边界**：本报告是 S5 实现者自测证据，不是最终独立验收。S5 的真实同步/恢复/撤回/实时链、日志裁剪、过滤空页、epoch reset、依赖停机、独立校准、预算和 S1–S4 回归已执行；最终独立验收仍在 S7。S6 React 页面、消息编辑、自动日志清理 Worker 和生产能力未包含。

## 1. 环境与实现

- WSL Ubuntu-22.04、Docker 29.8.1、Compose v5.5.1、固定 Rust 镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`、Windows Node v24.24.0。新增标准依赖 `hmac=0.12.1`、`base64=0.22.1`。
- 真实服务/端口：Identity 17001、Collaboration 17002、Gateway A 17003、Gateway B 17004；Outbox/Router 无 HTTP；PostgreSQL/Redis/NATS 均使用项目真实容器和卷。
- **同步 token**：Collaboration `SYNCWAVE_SYNC_TOKEN_SECRET` 做 HMAC-SHA256，格式 `v1.<base64url(payload)>.<base64url(sig)>`；绑定 user/device/session、kind、协议版本、H/扫描位置/房间/epoch。Realtime 不持有该密钥、不读 PostgreSQL、不生成/解析 token。缺失密钥的启动失败和密钥不出现在日志已由配置测试/容器启动观测覆盖。
- **同步读取**：`GET /internal/v1/sync` 仅接受 Realtime service caller，从 BFF 受控身份头取得 user/device/session；控制日志固定 H 的 `(old,H]` 分页、全部 active 房间 `room_id` keyset 摘要、每页短只读事务、无跨页事务。`GET /v1/sync` 为 Realtime BFF，先真实 Identity `sessions/verify`。错误带 `reset_scope=sync`。
- **房间恢复**：history 模式在消息查询同一快照返回 `change_token` baseline；`after_change` 固定 U 按 `room_events.change_seq` 扫描、返回最新实体/tombstone、按当前 epoch 与原 `room_seq > join_seq` 过滤；过滤空页仍推进；错误带 `reset_scope=room`。
- **早期撤回**：`POST /v1/rooms/{room_id}/messages/{message_id}/recall` 在原发送者可见且 active 时事务内递增 version、清空正文、写 `recalled_at/recalled_by`、`rooms.last_change_seq`、`room_events` 和 `message.updated` Outbox；保持 `room_seq/client_msg_id/request_hash/created_at` 与原最小 ACK 不变；并发/重复幂等。S5 不实现编辑。
- **实时链**：Outbox subject 映射、Router 事件校验和按原 `room_seq` 过滤、Gateway `message.updated` 节点帧均已接通；payload/frame 无正文。
- **校准合同**：正常 WS 事件不触发 HTTP sync；协议级独立任务基础间隔 30s、±20% 抖动、最大陈旧 90s、每轮最多 4 页 `limit=50`、单设备最多 1 个 sync/2 个房间补拉；客户端缓冲 256 帧/1MiB/30s。
- **数据/迁移**：S5 没有新增业务表或迁移；使用现有 P1 表和索引。没有新增 Realtime PostgreSQL 配置。

## 2. 真实测试结果

| 证据 | 实测结果 |
|---|---|
| [sync-smoke.txt](sync-smoke.txt) | 无认证 401、未知 query/limit=0 400、未知/跨用户/跨设备 token 400 `invalid_cursor`、真实 `/v1/sync` 首轮目录包含房间、history `change_token`、`after_change` tombstone、history 撤回后正文为空、撤销会话 401；全部通过。 |
| [sync-pagination.txt](sync-pagination.txt) | 5 个真实房间、`limit=2` 控制/目录分页；控制轮精确 H=5、晚建房间进入目录但控制事件延后到下一轮；after_change 首轮 5 条、晚建消息延后下一轮；全部通过。 |
| [sync-low-id-late.txt](sync-low-id-late.txt) | 真实 PG 通过 fixture 插入 UUID 排在目录 cursor 之前的晚到房间及控制事件；固定 H 的当前轮不包含，下一轮控制/目录均包含。 |
| [sync-reset-trim.txt](sync-reset-trim.txt) | 真实删除控制日志/房间日志前缀后，`/v1/sync` 返回 409 `reset_required/sync`，`after_change` 返回 409 `reset_required/room`；没有假空页。 |
| [sync-epoch-filter.txt](sync-epoch-filter.txt) | 加入前消息对 latecomer 历史/after_change 不可见；撤回产生较新 change 位置但过滤空页返回空 items 仍推进；随后新消息在下一轮恢复；移除/重入 epoch 1→2 后旧 token 返回 409 reset room。 |
| [sync-ack-recall.txt](sync-ack-recall.txt) | 撤回后同键同内容仍返回原最小 ACK（无正文）、异指纹 409；被移除 sender 旧键 ACK 保留、新键 403、撤回 403；重入可见性/缺失消息 403/404；并发撤回只产生 version=2；全部通过。 |
| [sync-recall-realtime.txt](sync-recall-realtime.txt) | 真实发送→撤回→Outbox→Router→Gateway：成员收到 `message.updated`（version=2、无正文、原 `room_seq`），晚加入者不收到；全部通过。 |
| [sync-calibration.txt](sync-calibration.txt) | 健康 WS 在客户端边界丢弃最后一条已收到事件，独立校准 32.366s 发现并 `after_change` 恢复；正常 WS 事件触发 HTTP sync=0，校准 sync=1、room pull=1；窗口 30s±20%，max stale 90s。 |
| [sync-dependencies.txt](sync-dependencies.txt) | 真实停 Identity → BFF 503 `dependency_unavailable`、无 token；恢复 200；真实停 Collaboration → BFF 503、无 token；恢复后 200。 |
| [sync-budget.txt](sync-budget.txt) | 680 次真实请求、0 错误；`/v1/sync` 1/5/10 档各 100、after_change 1/5/10 档各 100、internal sync 20、recall 1/5/10 档各 20；P50/P95/P99 见下表。 |
| [sync-negative-baseline.txt](sync-negative-baseline.txt) | 故意错误期望的 5 项基线实际 5/5 失败、exit 1：H 提前提交、空页不推进、旧 epoch 覆盖、WS 代替 mutation 扫描、忽略页预算；不纳入正常通过集合。 |
| [s1-graceful-exit.txt](s1-graceful-exit.txt) | S1 真实 SIGTERM 3 轮 × 3 服务 exit 0、OOM false、每服务 20 个在途 ready 响应。 |
| [s2-auth-regression.txt](s2-auth-regression.txt) | S2 Identity 真实 PG/Redis auth 6/6。 |
| [s3-collaboration-room-regression.txt](s3-collaboration-room-regression.txt)、[s3-collaboration-schema-migration.txt](s3-collaboration-schema-migration.txt) | S3 房间/消息 6/6；schema/migration 契约各 1/1。 |
| [s4-realtime-smoke.txt](s4-realtime-smoke.txt)、[s4-realtime-membership.txt](s4-realtime-membership.txt)、[s4-realtime-security.txt](s4-realtime-security.txt) | S4 双 Gateway/单 Router 真实正常/成员可见性/票据与会话撤销回归通过（security 撤销发现约 20.4s）。 |
| [redis-acl.txt](redis-acl.txt)、[nats-setup.txt](nats-setup.txt)、[nats-negative.txt](nats-negative.txt) | Redis realtime 仅允许 `syncwave:realtime:*`，越界 key NOPERM、health SET NOPERM、fixture 可用；setup 用户幂等更新两个 Stream 并确认 durable consumer；真实 outbox 用户尝试运行 setup 被 NATS 拒绝（exit 1，`stream update failed`）。 |
| [static-checks.txt](static-checks.txt) | `cargo fmt --check`、`cargo build --workspace --locked`、含 integration feature 的 workspace clippy `-D warnings`、workspace 默认测试全部 exit 0。 |
| [link-check.txt](link-check.txt)、[secret-scan.txt](secret-scan.txt) | 116 个相对链接 0 失效；18 个本地秘密值/146 个文件扫描 0 命中；`openspec validate p1-sync-recovery --strict` 通过，tasks 28/28。 |

### 真实预算摘要（680/680 成功，0 错误）

| 场景 | 样本 | P50 | P95 | P99 | 平均响应字节 |
|---|---:|---:|---:|---:|---:|
| `/v1/sync` @1 | 100 | 3.982ms | 5.608ms | 6.717ms | 1495 |
| `/v1/sync` @5 | 100 | 5.010ms | 18.716ms | 39.202ms | 1495 |
| `/v1/sync` @10 | 100 | 6.890ms | 10.938ms | 11.354ms | 1495 |
| `after_change` @1 | 100 | 3.115ms | 4.113ms | 4.392ms | 841 |
| `after_change` @5 | 100 | 4.230ms | 6.494ms | 7.999ms | 841 |
| `after_change` @10 | 100 | 6.228ms | 9.609ms | 11.196ms | 841 |
| internal sync @5 | 20 | 3.283ms | 4.076ms | 5.091ms | 1495 |
| recall @1 | 20 | 4.427ms | 5.339ms | 5.817ms | 438–439 |
| recall @5 | 20 | 7.942ms | 24.062ms | 31.659ms | 439 |
| recall @10 | 20 | 27.885ms | 30.566ms | 32.909ms | 439 |

- 最终资源采样（[resources.txt](resources.txt)）：应用容器 RSS 约 3–27MiB，PG/Redis/NATS 运行正常；采样时所有 HTTP 入口 `live/ready` 200（[service-health.txt](service-health.txt)）。 
- 独立 PostgreSQL（[db-state.txt](db-state.txt)）：预算房间 `last_seq=61`、`last_change_seq=121`、`acl_version=1`、messages=61、recalled=60、room_events=121、message.created=61、message.updated=60；60 条撤回 Outbox 事件均已 published。最终全局 Outbox failed=5（S4 故意故障记录）、pending=0。
- 最终 `sync-recall-realtime` 房间消息：version=2、content 为空、`recalled_at` 非空；room last_seq/last_change_seq=1/2、acl_version=2；room_events 为 message.created(1)+message.updated(2)；对应 Outbox `message.updated` 已 published、payload 无 content。业务 Stream 7351 条，DLQ 2 条（S4 注入记录）。
- 校准/负向证据的环境注意：30s/32s 校准测试使用 WSL 会话保活；没有伪造时钟或跳过等待。`SYNCWAVE_SYNC_TOKEN_SECRET` 缺失的真实启动失败已观察到，但值未写入证据/日志。

## 3. 失败分母与限制

- 正常预算/回归均为 0 意外错误；负向基线 **5/5 预期失败**，日志裁剪/epoch/缺依赖分别保留 409/409/503 和恢复后 200。 
- 校准证据使用客户端边界丢弃已收到的最后一条 WS 变化来模拟“健康 WS 静默漏尾”；这验证了协议客户端校准合同。S4 的 Core NATS 节点丢失证据仍是服务端可观察失败边界，不能把二者混为“客户端已恢复”。 
- S5 没有新增自动日志清理 Worker；当前用真实受控前缀裁剪验证 reset；物理保留/清理与 S7 组合待 S7。没有消息编辑；不能把 S5 写成完整 IM。 
- NATS ACL 未在 S5 修改；S5 重跑了 Redis ACL 负向、NATS setup 幂等、outbox 用户越权 setup 负向和真实发布/消费链。 

## 4. 入口

- [S5 tasks](../../../../../../openspec/changes/p1-sync-recovery/tasks.md)、[design](../../../../../../openspec/changes/p1-sync-recovery/design.md)、[spec](../../../../../../openspec/changes/p1-sync-recovery/specs/sync-recovery/spec.md)。
- [syncwave-rust README](../../../../../../syncwave-rust/README.md)、[Collaboration README](../../../../../../syncwave-rust/services/collaboration/README.md)、[Realtime README](../../../../../../syncwave-rust/services/realtime/README.md)。
- 真实测试夹具：`syncwave-rust/tests/fixture/sync_*.mjs`；证据文件清单见 [file-manifest.sha256](file-manifest.sha256)。 
