# IM 后端迁移操作手册（阶段一）

## 范围

仅协议与结构准备。不在本手册对真实业务库执行写迁移。

## 库分离

| 脚本 | 目标库 |
| --- | --- |
| V001–V004、V007、回填工具 | 聊天库（含 `dev_sphere_message_0..2`） |
| V005 | 认证库（`sys_user_token` 所在库） |
| V006 | OSS 库（`sys_oss` 所在库） |

若当前环境三库合一，仍按表归属审核，勿把聊天分片配置套到错误库。

## 顺序

1. **备份**隔离库
2. `V001__preflight.sql`（只读）——任一阻断结果则停止
3. `V002` → `V003` → `V004`（聊天库）
4. `V005`（认证库）、`V006`（OSS 库）
5. 回填 dry-run → execute → 对账
6. `V007` 校验 SELECT 全 0 后再加约束

幂等演练可用 Java：`com.shutu.im.migration.ImSchemaMigrator`。

## 回填命令

工作目录：`D:\GitHub\devSphere-im`

```text
mvn -pl devSphere-chat/devSphere-chat-server -am -DskipTests package

java -cp "devSphere-chat/devSphere-chat-server/target/classes;..." ^
  com.shutu.im.migration.ImLegacyMessageBackfillJob ^
  --jdbc-url=jdbc:mysql://127.0.0.1:PORT/im_phase1 ^
  --user=... --password=... ^
  --mode=dry-run ^
  --report-dir=tmp/im-backfill ^
  --id-seed=1000000
```

### 隔离一键验证（Docker CLI，不依赖 Testcontainers）

```text
docker run -d --name im-phase1-mysql -e MYSQL_ROOT_PASSWORD=*** \
  -e MYSQL_DATABASE=im_phase1 -e MYSQL_USER=im -e MYSQL_PASSWORD=*** \
  -p 3310:3306 mysql:8.0

# 在 chat-server/target 下用 dependency classpath 的 verify-runner.jar 运行：
java -cp verify-runner.jar com.shutu.im.migration.ImIsolationVerifyMain \
  "jdbc:mysql://127.0.0.1:3310/im_phase1?useSSL=false&allowPublicKeyRetrieval=true" im ***

docker rm -f im-phase1-mysql
```

若本机 Testcontainers 因 Docker Desktop npipe API 报错而 Skip，以此入口为准。

- `--mode=execute` 才写消息序号
- `--resume-after-room-id=N` 从大于 N 的房间续跑
- 退出码：0 成功；2 参数；3 数据阻断；4 SQL 失败
- 报告：`blocking.txt` / `warnings.txt` / `reconcile.txt`

**默认不自动运行。** 重复 execute：已编号房间不重编号；部分编号阻断。

## ShardingSphere

- 分片键：`room_id`；物理表 `dev_sphere_message_0..2`
- 新表 `im_*`：当前 `SINGLE: ds0.*` 覆盖；上线前用 `ImShardingTransactionIT` 同类验证
- `ShardingDataSourceConfig` 已改为 classpath 流加载（兼容 jar）

生产 `sharding-config.yml` 含数据源密钥：**不要提交密钥变更**；测试使用动态 YAML。

## 回退边界

- V002–V006 回填前：可删新列/空表
- 回填后：不可简单丢弃序号语义
- V007 约束可 DROP INDEX，但数据已依赖序号

## 禁止

- 对现网业务库执行本手册写步骤
- 用 Mock 宣称分片/事务通过
- V007 在存在重复/空值时强行加约束
