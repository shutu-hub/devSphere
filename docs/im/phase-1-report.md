# 阶段一交付报告：协议与迁移准备

- 工作树：`D:\GitHub\devSphere-im`
- 分支：`feature/backend-im-v1`
- 日期：2026-11-26
- 范围：规划 §17 阶段一（非 §1.2 完整基础 IM）

## 完成条件对照

| 条件 | 状态 |
| --- | --- |
| 接口契约可供前端开发 | **完成**（CONTRACT_ONLY 文档 + Java 协议组件） |
| 迁移在隔离库通过 | **完成**（Docker MySQL `im-phase1-mysql:3310` + `ImIsolationVerifyMain`） |
| 无未解释标识冲突策略 | **完成**（回填遇歧义退出码 3，V007 阻断） |
| 阶段一整体 | **完成**（业务接口仍为契约，未实现 Controller） |

## 与规划/源码差异

| 项 | 决策 |
| --- | --- |
| 规划路径写 `D:/GitHub/devSphere` | 实施落在 `devSphere-im` |
| 归档实体 `IdType.INPUT` vs DDL AUTO_INCREMENT | 回填按物理行处理，不依赖跨表 id 唯一 |
| `user_room_relate` 无独立 pinned 列 | V003 新增 pinned/muted/hidden，旧 `is_deleted` 兼容 |
| MyBatis Plus 3.5.7 vs core 3.5.12 | 阶段一未强行统一版本（阶段二 POM 再收） |
| LocalFileResourceConfig / OssFactory | 未复制；阶段一不依赖 |
| ShardingDataSourceConfig 流加载 | **已带入**（jar 必需） |

## 新增/修改文件（摘要）

### 协议

- `.../im/protocol/*`：Kind/Error/Event/Requests/Views/WsFrame/Codec/Cursor/Idempotency
- `DesktopSessionDTO`、`ImAttachmentDTO`
- 单测 `ImProtocolCodecTest`

### 迁移

- `deploy/sql/im/V001`–`V007`
- `ImSchemaMigrator`、`ImLegacyMessageBackfillJob`
- IT：`ImMigrationBackfillIT`、`ImShardingTransactionIT`

### 配置

- `ShardingDataSourceConfig` classpath 流加载
- `devSphere-chat-server/pom.xml`：jackson、Testcontainers、Failsafe

### 文档

- `docs/im/contracts/*`、`frontend-integration.md`、`im-backend-migration-runbook.md`、本报告
- 规划文档副本：`backend-electron-im-refactor-plan.md`、`frontend-electron-im-refactor-plan.md`

## 未实现（刻意停在阶段一）

- 正式发送落库 / Controller
- 联系人/群聊完整业务
- 发件箱发布、多节点、Bootstrap 服务
- 真实环境迁移与 Nacos 联调

## 阶段二推荐顺序

1. `ImMessageCommandService` + HTTP/WS 共用入口（DB 提交后 ACK）
2. 会话/已读/历史查询（查询不改已读）
3. 桌面会话签发与撤销
4. 私有附件上传与鉴权下载
5. 旧接口适配委托

## 验证结果

### 构建与单测

```text
mvn -pl shutu-auth/shutu-auth-server,shutu-module/shutu-oss/shutu-oss-client,devSphere-chat/devSphere-chat-server -am -DskipTests package
mvn -pl devSphere-chat/devSphere-chat-server -Dtest=ImProtocolCodecTest test
```

- `ImProtocolCodecTest`：Tests run: 10, Failures: 0

### Failsafe / Testcontainers

```text
mvn -pl devSphere-chat/devSphere-chat-server verify
```

- `*IT` 被发现但 **Skipped: 4**（Testcontainers 无法通过 npipe 使用 Docker Desktop API：`BadRequestException`）
- 因此未把 Testcontainers 结果算作通过

### 隔离 Docker MySQL（替代验证，已通过）

```text
docker run -d --name im-phase1-mysql -e MYSQL_ROOT_PASSWORD=... -e MYSQL_DATABASE=im_phase1 \
  -e MYSQL_USER=im -e MYSQL_PASSWORD=... -p 3310:3306 mysql:8.0

java -cp verify-runner.jar com.shutu.im.migration.ImIsolationVerifyMain \
  jdbc:mysql://127.0.0.1:3310/im_phase1?... im ***
```

输出：`ISOLATION VERIFY PASSED`（exit 0）

覆盖：

- V002–V007 结构（V007 前阻断重复 temp_id）
- dry-run / execute / 重复 execute 不重编号
- 跨分表相同自增 id、缺失 `server_msg_id`、热冷合并排序
- 已读/清空边界转换
- ShardingSphere 单表 `im_event` 与消息同事务提交；回滚后无残留

验证结束后已 `docker rm -f im-phase1-mysql`，未改动本机业务库。

### 未验证

- Nacos / 认证 / OSS / 网关联调（阶段一不要求启动）
- Redis Stream / 多节点
- 真实历史数据回填
- Testcontainers 原生通道（需修复本机 Docker API 与 Testcontainers 兼容后再跑 `*IT`）
