# Apply 基线记录

- 工作区：`C:\Project\开发项目\devSphere`
- 分支：`refactor`
- HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`
- 工作树：无提交；新增 `docs/engineering/evidence/social-moments/20261218-apply/`、`openspec/changes/social-moments/`、`syncwave-rust/services/social/`，并修改 Identity/Collaboration/Files/Rust web 的窄扩展和客户端代码。未提交、未推送、未归档。
- 隔离测试栈：Compose project `syncwave-social-it`、network `syncwave-social-it_default`、独立 PostgreSQL/Redis/NATS/MinIO 卷；基础设施端口 45432/46379/44222/49000/49001；应用 loopback 端口 17001/17002/17005/17006。
- 初始未引入 Social/Notifications：Social 本次新建；Notifications 未改动。
- 秘密：仅存在于本地忽略 env（`social*.social-it.env` 等），未写入源码、日志或本记录。
