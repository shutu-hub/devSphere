# Phase 0 校验记录

日期：2026-12-17（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；工作树保留既有未提交改动。执行环境：Windows Node 直接调用 OpenSpec CLI。本文件是 2026-12-17 22:43 的汇总记录；最初（任务 1.3 完成前）的记录为 6/126，现更新为 7/126。

当前状态：Phase 0 任务 1.1–1.7 全部完成；任务 1.3 的基线/备份/恢复证据见同目录 `BASELINE-BACKUP.md`。本变更任务进度为 **7/126**（剩余 119 项）。

## 执行的校验

| 校验 | 命令/方法 | 结果 |
|---|---|---|
| 旧消息主链未完成任务 | `openspec instructions apply --change im-openim-message-pipeline --json` | 2/60 已勾选，58 项未完成；逐项见 `IM-OPENIM-MESSAGE-PIPELINE-OPEN-TASKS.md` |
| 全部 change 进度 | `openspec list --json` | 本报告表格中的任务计数逐项采集自该命令 |
| 本变更任务进度 | `openspec instructions apply --change openim-im-parity --json` | `complete=7`、`total=126`、`remaining=119`、`state=ready` |
| OpenSpec 校验 | `openspec validate openim-im-parity --strict` | `Change 'openim-im-parity' is valid`，退出码 0 |
| OpenSpec 状态工件 | `openspec status --change openim-im-parity --json` | `schemaName=spec-driven`，changeRoot 为 `openspec/changes/openim-im-parity` |
| 文档相对链接检查 | 对 7 个新/更新 Markdown 文档解析相对链接并检查目标存在 | 112 个相对链接全部存在（`checked_relative_links=112`） |
| 备份完整性 | 对 PostgreSQL、Redis、NATS、MinIO 备份与 NATS 配置执行 `sha256sum -c` | 全部 `OK`（`baseline/backup-verification.txt`） |
| PostgreSQL 恢复 | 3 个库的备份恢复到临时库，比较全部 public 表精确计数与索引数 | 全部 `MATCH`；源库计数前后不变；`pg_restore` 退出码 0 |
| Redis 恢复 | 从 `/data` 归档启动隔离临时 Redis | 可启动并可读；`DBSIZE=9007`，全部为房间序号键 |
| NATS 恢复 | 从文件存储归档启动隔离临时 NATS（同一配置副本） | 8 个 stream、49 个 consumer、120,674 条消息恢复；服务 ready；无 `realtime-router` |
| MinIO 恢复 | 从数据归档启动隔离临时 MinIO | 健康；桶/对象/字节计数与源完全一致（104,981 对象 / 14,745,469,980 字节） |
| Git 事实 | `git rev-parse HEAD`、`git branch --show-current` | HEAD 为上述提交，分支 `refactor`；未提交、未推送、未归档 |

检查的 7 个文档（路径）：

- `docs/refactor/openim-im-parity-program.md`
- `docs/engineering/openim-im-parity-acceptance-plan.md`
- `docs/engineering/evidence/openim-im-parity/README.md`
- `docs/engineering/evidence/openim-im-parity/phase0/20261217/REPORT.md`
- `docs/engineering/evidence/openim-im-parity/phase0/20261217/EVIDENCE-INVALIDATION.md`
- `docs/engineering/evidence/openim-im-parity/phase0/20261217/VALIDATION.md`
- `docs/engineering/evidence/openim-im-parity/phase0/20261217/BASELINE-BACKUP.md`

## 任务 1.3 证据范围

- 备份目录：WSL `/root/syncwave-backups/20261217-openim-im-parity-pre`（权限 700）；清单与哈希、原始计数、恢复日志、恢复脚本均在 `docs/engineering/evidence/openim-im-parity/phase0/20261217/baseline/`。
- 基线采集：真实 PostgreSQL（Identity/Collaboration/Files 三库）、Redis（从备份恢复的实例，因 ACL 无通用管理命令）、NATS JetStream（从备份恢复的实例，因在线配置未启用监控端口）、MinIO（运行中实例与恢复实例比对）。
- 所有备份校验通过；源 PostgreSQL 计数未变；源容器未停止；没有修改任何源数据或源配置。临时数据库、恢复实例、临时网络和恢复副本在验证后清理，备份保留。

## 未执行/未验证

- 本轮没有实现或验证任何 v5 协议、新 capability 或旧消息主链 apply 验收；OpenSpec 有效性只覆盖工件格式与一致性，不代表实现通过。
- 未执行真实 schema DDL 迁移/回填/回滚演练；这是任务 12.7 的范围，且迁移实施前需更新当前基线/备份。任务 1.3 完成的是前置基线和备份/恢复演练。
- 未提交、未推送、未归档、未执行生产部署。

## 结论

Phase 0 任务 7/7 完成，OpenSpec 变更有效，7 个文档的 112 个相对链接全部存在，任务进度 7/126。下一步按计划冻结 v5 协议契约（任务 2.1）并继续对应实现。本记录不构成任何 capability 的验收通过声明。
