# 独立复核记录（摘要）

日期：2026-12-16；复核者：未参与实现的独立 Agent（`id-acceptance`）；复核对象：`bigint-snowflake-ids` 当前工作树与真实运行服务。

**结论：`blocked`（不通过，非 `passed`）。** 本摘要由主 Agent 根据独立复核者的交付结果整理保存；它不是新的实现者自测，也不是 S7 结论或 G2 Apply 授权。

## 独立复核已验证

- `sonyflake = 0.5.1`（默认特性关闭）在 Cargo.toml/Cargo.lock 固定；Cargo/pnpm 依赖中无 uuid；目标 Rust 代码无 UUID 生成/导入；SQLx/Web 的 Snowflake ID 严格十进制字符串、正 63 位范围、无 Number 转换。
- `SnowflakeId`/`IdGenerator` 实现与 Sonyflake 39/8/16 位布局、默认起始时间、共享互斥并发安全一致；worker = 3 位 namespace + 13 位 instance；首号跨时间片，库错误失败关闭，无 UUID/随机回退。
- 固定 Rust 1.93 镜像下 `fmt`、`clippy -D warnings`、`build`、`test` 通过（55 tests，http_contract 在默认 Docker 网络 3/3；host 网络受宿主端口行为影响）；Web typecheck/lint/54 tests（复核时点）/Vite 与 Electron main 构建通过。主 Agent 随后按低优先级发现补充比较器测试，Web 现为 55 tests。
- 当前运行服务的四个健康端点均 200；数据库 0 个 uuid 列，bigint 列 Identity 10 / Collaboration 34，migration version 1 success，outbox schema_version 全为 2 且 ID 为字符串。
- 真实 HTTP/WS 探针：所有实体 ID 为字符串且 > 2^53；低 16 位与 namespace/instance 实测一致（例如用户 8192、房间/消息 16384、Gateway A/B 连接 24576/24577）；`swa2`/`swr2`/`wst2`、WS/Sync v2 生效；旧 token/ticket/WS 版本/sync v1、UUID 路径/JSON ID、数字 ID 被拒绝。
- 真实 `message.created` 经 Outbox→JetStream→Router→Gateway 到达，event/message/room/sender ID 字符串一致；缺/非法实例号时 Identity 与 Gateway 在监听前安全失败；G2 工件保持 BIGINT 前置依赖。

## 仍 blocked / 未验证

1. **Electron**：Playwright `Electron.launch` 报 `Process failed to launch!`；直接运行 `electron.exe --version` 也退出 `-2147483645 (0x80000003)`，属主机级启动失败。完整 S1/S2/S6、Electron 内 >2^53 往返、重新登录、待发/重连/快照与 `pack:dir` 未执行。
2. **旧 UUID 库拒绝**：旧数据库已按用户授权销毁，没有旧库上运行新 migrator 的真实失败日志，仅有 pre-reset 快照。
3. **故障/重启矩阵**：服务/Redis/NATS/PostgreSQL 重启恢复、租约与双节点清理、Outbox/Router 毒消息/重放、旧事件实时拒绝未执行。
4. **预算与负向基线**：生成器 1/5/10 档各 10 万样本、时钟回拨/错误注入、接口每档 1000 样本未执行；ID 专项负向基线（tasks 7.2）未完成。复核者未重跑实现者的预算脚本，也未独立重跑全部 `--features integration` 套件。
5. **证据绑定**：报告未提供绑定的最终 revision/工作区指纹、原始命令退出码和完整日志；工作树当前未提交/未跟踪，不能视为最终验收证据。
6. **S7**：未执行；旧 S1–S6 UUID 证据仅作历史。

## 低优先级发现与处理

- 文档曾称 `sonyflake` 为 Sony 官方实现；实际是第三方实现（发布者 Arne Bahlo，仓库 `codeberg.org/enra/sonyflake-rs`）。更正见 `openspec/changes/bigint-snowflake-ids/design.md` 与 `docs/refactor/snowflake-id-research.md`。
- Web 在活动时间/room_seq 相同时用 `localeCompare` 排序；已改为 `compareSnowflakeIds`（BigInt，不大转 Number）并补充测试，Web 现为 55 tests。
- tasks.md 仍未勾的项（2.4、3.2、4.6、5.3、6.3、6.4、7.2–7.9 中尚未满足者）不得因本次复核而直接补勾。

## 操作边界与测试数据

- 复核者未修改工作区文件、任务勾选或提交；未停止/重启/删除项目容器；未执行数据库重建、清 Redis/清 JetStream。其临时构建容器均已回收；曾因参数位置失误短暂运行 Identity/Gateway 约 30s 后被超时回收，无残留测试容器，四个健康端点仍 200。
- 复核者新建且未清理的探针数据：用户 `acc_1797422506952`（`650776310825623552`）、房间 `650776532402323456`、消息 `650776532402454528` 及关联行；后续统计/证据需排除这些数据。

## 主 Agent 后续

在可启动 Electron 的环境完成完整 S1/S2/S6 与打包验证；按用户授权决定旧 UUID 库拒绝的替代验证方式；执行故障矩阵、生成器/接口预算和 ID 专项负向基线；冻结最终代码与工作树指纹/原始证据后重新安排独立复核与 S7。G2 Apply 等待新的 S7 结论。
