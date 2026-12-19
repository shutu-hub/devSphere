# Social 服务（social-moments）

独立 Social 业务服务：拥有 `syncwave_social` 数据库（动态、媒体引用、受众、好友级隐私、点赞、两级评论、封面、Social Outbox）和 `POST/GET/DELETE /v1/moments*` 外部 API。Social 不读取 Collaboration/Identity/Files 的业务数据库：好友事实只通过 Collaboration 内部只读接口获取，会话只通过 Identity `sessions/verify` 验证，文件元数据、对象与引用生命周期归 Files。Social server 不依赖 Redis 或 NATS。

- 二进制：`social-server`（HTTP 17006）、`social-migrate`（显式迁移，启动不自动迁移）、`social-outbox`（仅发布 `file.reference.confirmed`/`file.reference.released` schema_version 2）。
- 迁移：`migrations/0001_social_moments_init.sql`；`syncwave_social_runtime` 仅 DML、`syncwave_social_migrator` 仅显式迁移；无 FK/UUID/触发器；运行时角色不能 DDL。
- 外部 API：`POST /v1/moments`、`GET /v1/moments/feed`、`GET /v1/moments/users/{userId}`、`GET/DELETE /v1/moments/{id}`、`PUT/DELETE /v1/moments/{id}/like`、`GET /v1/moments/{id}/likes`、`POST/GET /v1/moments/{id}/comments`、`GET /v1/moments/{id}/comments/{rootId}/replies`、`DELETE /v1/moments/{id}/comments/{commentId}`、`GET/PUT /v1/moments/privacy/{targetUserId}`、`PUT/DELETE /v1/moments/cover`、`POST /v1/moments/file-grants`。内部 API：`POST /internal/v1/file-references/verify`（仅 Files worker caller token）。
- 规则摘要：正文 0..2000 字符；媒体 0..9 图片或恰好 1 视频，不可混合；纯文本允许。`client_moment_id` 幂等指纹覆盖正文、有序 `(file_id,kind)`、visibility、排序后的 target IDs。可见性为 `friends/private/selected/excluded`；好友隐私双向记录在解除/恢复好友后保持，直到用户修改。评论两级；根删除级联软删除回复；点赞/评论计数与互动同事务维护。媒体先按 ≤8 个文件在事务外预留，再在本地事务写动态/媒体/目标/确认 Outbox；删除/清封面写释放 Outbox。grant 为 30 秒、issuer `social`、audience `files`、purpose `moment`，绑定用户/会话/文件。
- 可靠性与失败：Identity/Collaboration/Files 调用失败返回 503 `dependency_unavailable`，不返回空 Feed/假成功；Social PostgreSQL 的 pool/IO 失败映射为 503。Outbox Worker 使用 claim/lease/fencing，JetStream ack 后才标记 published；失败有界重试、失败记录，重启后继续处理 pending。
- 运行配置示例：`deploy/config/social*.env.example`。关键 token 映射：Identity `SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN` = Social `SYNCWAVE_IDENTITY_SERVICE_TOKEN`；Collaboration `SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN` = Social `SYNCWAVE_COLLABORATION_SERVICE_TOKEN`；Files `SYNCWAVE_FILES_SERVICE_SOCIAL_TOKEN` = Social `SYNCWAVE_FILES_SERVICE_TOKEN`；Social `SYNCWAVE_SOCIAL_SERVICE_FILES_TOKEN` = Files worker `SYNCWAVE_SOCIAL_SERVICE_TOKEN`；`SYNCWAVE_FILES_READ_GRANT_SECRET` 与 Files 共享独立 HMAC 密钥。所有 token/secret 必须不同且不得写入日志或证据。
- NATS：新增 `social` 用户只允许发布 `events.files.file_reference.>` 及必要的 JetStream INFO/ack 权限；不新建 stream，不发布通知事件，不创建 Inbox。
- 健康：`GET /health/live` 无依赖探测；`GET /health/ready` 实时包含 required `postgres`，失败 503；`/metrics` 使用平台低基数指标，并暴露 5xx/依赖失败计数与 Outbox pending/failed/oldest-age gauge。请求/Outbox/verify/依赖失败路径记录契约要求的低基数结构化 `code`，不记录正文、文件名、token 或 grant。优雅退出由平台 server 提供。
- 服务端口/角色：`syncwave_social` / `syncwave_social_runtime` / `syncwave_social_migrator`，默认 `127.0.0.1:17006`。

## 测试

真实依赖测试需要项目隔离网络和本地 env（不 mock）：

```bash
cargo test -p syncwave-social --lib --locked
cargo test -p syncwave-social --features integration --locked -- --test-threads=1
```

测试覆盖真实 PostgreSQL schema/迁移/失败回滚、Identity/Collaboration/Files/MinIO/Social PG/NATS/Outbox 全链、幂等并发、可见性/隐私、媒体/视频/9 图分块、文件 grant/verify、Outbox Worker/文件确认释放、依赖故障与 NATS 中断恢复。证据见 `docs/engineering/evidence/social-moments/20261218-apply/`（种子、EXPLAIN、性能、故障矩阵、日志与后续报告）。最终独立验收不由实现者自测替代。
