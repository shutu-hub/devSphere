# S3 Collaboration 房间与消息阶段执行证据

- 日期：2026-12-16（Asia/Shanghai）；change：`p1-collaboration-message`；范围：S3 真实房间/成员/消息/可见历史/已读、真实 Identity HTTP 认证、控制事件与 Outbox 源事务。
- 状态：**实现自测完成；未执行阶段独立验收，最终 P1 独立验收仍在 S7。** 本报告不把它写成最终 `passed`。
- 分支/HEAD：`refactor` / `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；多数实现/文档为未跟踪工作区文件，绑定见本目录 `file-manifest.sha256`。
- 环境：WSL2、Docker 29.8.1、Compose v5.5.1、Rust/Cargo 1.93.0、Node 24.24.0、pnpm 10.10.0；真实 PG/Redis/NATS/Rust 镜像 RepoDigest 与当前 Collaboration 应用容器配置见 `environment.txt`。项目 `syncwave-s1-20261215` 使用真实 PG/Redis/NATS 卷；未删除其他项目资源。

## 1. 已实现范围

- 外部 HTTP：`POST /v1/rooms`、`GET /v1/rooms`、`GET /v1/rooms/{room_id}`、`GET/POST /v1/rooms/{room_id}/members`、`DELETE/PATCH /v1/rooms/{room_id}/members/{user_id}`、`POST/GET /v1/rooms/{room_id}/messages`、`PUT /v1/rooms/{room_id}/read`。
- 内部 HTTP：`POST /internal/v1/rooms/{room_id}/messages`、`PUT /internal/v1/rooms/{room_id}/read`；只接受真实 Realtime 服务 caller token，外部 access token/缺失/错误凭据/伪造头拒绝。
- 真实认证与资料边界：外部 access 每次经真实 Identity `sessions/verify`；成员存在性经真实 Identity `users/batch`（每批最多 100 个、分块/去重/缺失拒绝）；不读取 Identity 数据库、不缓存身份、不信任 `X-User-Id`/`X-Actor`/`X-Syncwave-Service`。
- 房间/成员：direct 相同无序用户对唯一（真实 PostgreSQL advisory lock + `room_pairs`）且成员不可变；group owner/member、初始/添加/重入进入新 `membership_epoch`、500 active 上限；owner 不能退出/被移除/被禁言；移除/退出/禁言校验 `expected_epoch`；添加/移除/退出写控制事件与递增 `user_sync_counters`；禁言仅影响新发送。
- 消息：`text/plain`、UTF-8 ≤8192 字节、`client_msg_id` 约束；请求指纹 `SHA-256(content_type || 0x00 || content)`；聊天发送使用房间行锁，在一个 PostgreSQL 事务内分配连续 `room_seq`/`change_seq`，写 `messages`、`room_events`、`message.created` Outbox，并推进发送者 `last_read_seq`；无外部调用在事务中。相同 `(room_id,sender_id,client_msg_id)` 同指纹返回原最小 ACK，异指纹 409；原 ACK 不因之后移除/禁言失效，新 key 必须重新检查 active 成员与禁言。
- 历史/已读：当前 active 成员只能读取 `room_seq > join_seq`；`before_seq`/`after_seq` 互斥、升序分页、默认 50/最大 100、`has_more`/next 序号准确；S3 的 `after_change` 明确 400。已读锁房间行、单调且受限 `[当前值, rooms.last_seq]`，相等无副作用；移除/重入只按新 `join_seq` 可见。
- 源 Outbox：`room.created`（初始成员/类型/名称/版本）、`room.member.changed`（operation/epoch/acl/role/join_seq/muted_until）、`message.created`（消息必要数据、change_cursor、message_version、room_acl_version、受控内容）在业务事务中写 `status=pending`；S3 **不发布 JetStream、不实现 Worker/Realtime/WS/Router**。
- 配置/健康边界：Collaboration 新增必填 `SYNCWAVE_IDENTITY_INTERNAL_URL`、`SYNCWAVE_IDENTITY_SERVICE_TOKEN`、`SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN`；真实服务不再接受缺失配置。S1 `/health/live`、`/health/ready`、`/metrics` 与退出合同不变：PostgreSQL 必需、NATS 可降级；Identity 仅业务认证依赖，不加入 health。
- 无新增数据库迁移，复用 P1-F Collaboration 八张表。未实现登录/注册以外的资料 UI、聊天 React 页面、WS、`/sync`、after_change、编辑/撤回、Outbox 发布、Files/Notifications/Social 或生产部署。

## 2. 执行证据

| 检查 | 证据文件 | 结果 |
|---|---|---|
| Rust 格式、锁定构建、clippy、默认 workspace 测试 | `rust-workspace.txt` | fmt/build/clippy/test 均 rc=0；Collaboration 2 个配置单元测试与 Identity/Platform 既有单元测试通过 |
| Collaboration 真实集成 | `collaboration-tests.txt` | `exit=0`：6 个房间/消息真实集成测试、1 个真实网络 Identity 不可达 503 测试、migration/schema 2 个真实 PG 测试、2 个配置单元测试全部通过 |
| S2 Identity 回归 | `identity-auth-s2-regression.txt` | `exit=0`：真实 PG/Redis auth 5/5 通过 |
| S1 真实依赖回归 | `s1-real-dependencies.txt` | `exit=0`：真实 PG/Redis/NATS/JetStream 5/5 通过 |
| S1 优雅退出回归 | `s1-graceful-exit-regression.txt` | 3 轮 × 3 服务真实 SIGTERM：9 次 `stop_rc=0`、`exited|0|false`、每轮 20 在途响应 |
| 配置缺失/非法安全失败 | `collaboration-config-failures.txt` | 缺失 Identity URL/缺失服务 token/非法 Identity URL 三种启动均安全 `rc=1`，只输出固定 code，不输出秘密 |
| 真实 HTTP 接口预算 | `collaboration-budget.json`、`collaboration-budget.exit.txt` | `exit=0`；13 个公开/内部接口组各 ≥20 次；同 key、连续 room_seq、成员 add/mute/remove 在 1/5/10 档各 100 次，全部符合；终端 last_seq=343、last_change_seq=343、member_count=2 |
| 安全/正确性失败基线 | `collaboration-negative-baseline.txt` | 4/4 故意失败、`exit=1`：陈旧 epoch、同 key 异内容、禁言后新 key、已读倒退；证明断言可以真实失败 |
| 独立 PostgreSQL 终态 | `s3-db-inspection.txt` | 预算主房间：last_seq/last_change_seq=343、acl_version=963、messages=343（序号 1..343、distinct=343）、room_events=343、Outbox message/room/member=343/1/962、pending=1306、nonpending=0、control_events=644、active_members=2 |
| 服务健康与认证边界 | `service-health-and-auth-boundary.txt` | 三服务 ready 全为 200/ok；无认证访问 Collaboration `/v1/rooms` 为 401；Identity/Realtime 同路径为 404（未实现边界） |
| 环境/容器 | `environment.txt` | WSL/Docker/Compose/Rust/Node/pnpm、镜像 digest、HEAD 与实际 Collaboration 应用容器配置 |
| OpenSpec/预算 JSON 校验 | `validation-summary.txt` | `p1-collaboration-message` strict 校验通过、4/4 artifacts、19/19 tasks；预算 JSON 可解析（13 个接口组、9 个并发档） |
| 文档链接/秘密扫描 | `static-checks.txt` | 85 个本地链接 0 失效；扫描 S3 证据、源码与文档未命中本地 env/token 值 |

## 3. 真实事务/并发/失败结果

- 真实集成测试覆盖：direct/group 创建与真实 Identity 成员存在性；direct 并发创建唯一（一 201 一 200 同一房间）；group owner/member、添加/移除/退出/禁言、陈旧 epoch、owner 边界、500 上限、direct 不可变、控制事件/Outbox 终态；同 key 并发 1/5/10（各 100，全部同 ACK，仅一消息）、不同 key 连续序号、真实 500 约束失败回滚（不留下 message/room_events/outbox/序号增量）、发送与移除/禁言/已读竞争、历史可见/分页、已读单调/越界、内部入口、伪造头、401/400/404/405/413/415 和 Identity 不可达 503。
- 真实 HTTP 预算：`rooms.create.group` 20/20（201）、`rooms.create.direct` 20/20（一次 201、19 次 200）、list/detail/members 各 20/20、add 21/21、remove 21/21、mute 20/20、message send/history 20/20、read 20/20、internal send/read 20/20；所有 rejected=0；记录每个接口 P50/P95/P99（详见 JSON）。
- 并发档：same-key 100/100（unique message/seq 均 1）、unique-key 100/100 且 room_seq 连续 100 个、member add/mute/remove 各 100/100（1、5、10 workers），三档全部 `ok=true`；与独立 DB 终态和 HTTP terminal 一致。
- 失败基线故意断言脆弱行为，当前实现让它 4/4 失败；这是负向可失败性证据，不是功能通过项，也不属于正常通过测试 glob。

## 4. 限制与风险

- 本阶段只做实现自测，不替代 S7 独立验收；S4 Realtime/Outbox Worker、S5 同步恢复、S6 React 聊天页未实现。
- S3 只写 Outbox 源行，未发布 JetStream、未创建 stream/consumer、无 Worker 重试/失败记录；S4 必须在同一源行/版本/租约合同上实现并重新验证。
- 没有 `after_change`、消息编辑/撤回、群改名/转让/解散、管理员角色、README 中未列出的其他内部接口；传入 `after_change` 明确 400，不伪装恢复能力。
- 无身份验证缓存：每个外部请求都真实调用 Identity，Identity 不可用时返回 503；因此本阶段记录的是真实 HTTP 调用/延迟，不是生产 SLO，也没有认证性能优化。
- 测试使用真实已忽略本地 env、真实 Identity 服务与真实 PG；测试用户/房间保留在开发库作为审计记录，没有清库或删卷。协议/事务安全矩阵的独立重复、环境重启与 S7 性能窗口仍待最终验收。
- 测试未覆盖大规模并发/容量、生产 HA、备份恢复、签名发布、正式部署或多 OS；不做这些承诺。

## 5. 相关入口

- [Change proposal](../../../../../../openspec/changes/p1-collaboration-message/proposal.md)
- [Spec](../../../../../../openspec/changes/p1-collaboration-message/specs/collaboration-message/spec.md)
- [Design](../../../../../../openspec/changes/p1-collaboration-message/design.md)
- [Tasks](../../../../../../openspec/changes/p1-collaboration-message/tasks.md)
- [Rust README](../../../../../../syncwave-rust/README.md)
- [Collaboration 服务 README](../../../../../../syncwave-rust/services/collaboration/README.md)
