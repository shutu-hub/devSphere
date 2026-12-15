# ShardingSphere 新单表注册说明

## 现状（源码）

`devSphere-chat-server/src/main/resources/sharding-config.yml`：

- 逻辑表 `dev_sphere_message` → `ds0.dev_sphere_message_$->{0..2}`，分片列 `room_id`
- `!SINGLE` → `ds0.*`（未单独列出的表按单表）

因此阶段一新增：

- `im_command` / `im_event` / `im_user_state` / `im_message_attachment`
- 回填辅助表 `im_backfill_progress` / `im_legacy_msg_map`

在现配置下默认走单表路由，无需立刻改 YAML。

## 后续生效步骤

1. 隔离库用 `ImShardingTransactionIT` 验证 `im_event` 与消息同事务
2. 若收紧 SINGLE 白名单，显式加入上述表名
3. 勿把认证/OSS 表配进聊天分片数据源

## 事务边界

阶段一保持单物理源 `ds0`。消息、房间、事件本地事务；OSS 跨服务无分布式事务。

## JDBC 凭证

`ShardingDataSourceConfig` 解析顺序：

1. 环境变量 / 系统属性 `IM_JDBC_URL`、`IM_JDBC_USERNAME`、`IM_JDBC_PASSWORD`（可选覆盖）
2. Nacos `datasource.yaml` 中的 `spring.datasource.druid.*`（及 `spring.datasource.*` 兜底）
3. `sharding-config.yml` 中的默认 URL/用户名；密码缺失则启动失败并提示

IDEA 本地一般无需再配 `IM_JDBC_PASSWORD`，只要 Nacos 可达且 `datasource.yaml` 有密码即可。
