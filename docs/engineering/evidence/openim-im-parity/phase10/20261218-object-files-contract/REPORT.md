# openim-im-parity Phase 10：对象/文件端点、上传会话与访问契约冻结（任务 10.1）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 10.1。状态：**10.1 契约与验收计划已冻结；10.2-10.7 未实现。** 本轮未改 Rust/DB/MinIO/Web 代码，未新增迁移；未提交/推送/归档/部署；未启动/重启/切换任何容器或 live；未使用 mock。

关联：[对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[Files 服务说明](../../../../../../syncwave-rust/services/files/README.md)、[既有 Files 验收计划](../../../../../../docs/engineering/im-files-acceptance-plan.md)、[OpenSpec spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-object-files/spec.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 本轮交付

- 新增 [对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)：按 `open-im-server` 提交 `a101d85ec16cc21bec60005169725adc1ae5649a`、protocol `v0.0.73-alpha.20` 的 `third.proto`/`s3.go` 映射并冻结：
  - `GET /v1/object/part-limit`、`POST /v1/object/part-size`；
  - `POST /v1/object/multipart/initiate`、`/multipart/sign`、`/multipart/complete`、`GET/DELETE /v1/object/uploads/{upload_id}`；
  - `POST /v1/object/form/initiate`、`/form/complete`；
  - `POST /v1/object/access-url`、`GET /v1/object/redirect/{file_id}`；
  - 对应的 `OpenIM PartLimit/PartSize/InitiateMultipartUpload/AuthSign/CompleteMultipartUpload/AccessURL/InitiateFormData/CompleteFormData/ObjectRedirect/DeleteOutdatedData` 最终归属。
  - 既有 Files `POST /v1/files`、metadata/content/thumbnail、grant、reserve、引用事件、GC 保留并与对象 API 共用同一 `files` 行/同一对象存储/同一引用生命周期；明确无新建第二事实来源、无客户端 hash 去重/任意 object key/urlPrefix/绝对路径/长期 URL。
  - 冻结 purpose 上限（message/moment 25 MiB，sticker/room_avatar 5 MiB）、默认分片计算、idempotency key、24h 会话、10min upload URL/form URL、30s access URL/redirect Location、会话/文件状态机和 `file_upload_sessions` 迁移计划。
  - 冻结对象/文件错误码、MinIO/PostgreSQL/Identity 故障语义、GC/孤儿/引用保护、消息附件已接受未持久化/确认/撤回/删除/清除边界。
- 新增 [对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)：映射 OpenSpec 4 个 Requirement，列出 OBJ-LIMIT/MULTI/FORM/IDEM/RESTART/ACCESS/REDIRECT/BOUND/CLEAN/FAULT/REF/REG/E2E 场景，覆盖 10.2-10.7 的迁移、MinIO 真实上传、权限/授权/redirect、清理/GC、消息引用、既有 Files 回归和故障/重启。
- 同步更新 OpenSpec design 的 `openim-object-files` 行、总体验收计划、程序计划 §3.41、证据索引与 Files README；任务 10.1 勾选。其他任务 10.2-10.7 保持未勾选。
- 本轮仅文档/契约/验收计划/链接/OpenSpec 检查；未改 Rust/DB/MinIO/Web 代码、未增迁移、未运行真实 Files/对象测试，不把现有 Files 历史证据或 3.9/8.5 的结果当作 10.1 实现验收。

## 2. 来源与范围

- OpenIM protocol `third.proto` 的 RPC/字段映射：`PartLimitResp{minPartSize,maxPartSize,maxNumSize}`、`PartSizeReq/Resp`、`InitiateMultipartUploadReq/Resp`、`AuthSignReq/Resp`、`CompleteMultipartUploadReq/Resp`、`AccessURLReq/Resp`、`InitiateFormDataReq/Resp`、`CompleteFormDataReq/Resp`；`DeleteOutdatedData` 映射到 Files worker GC/会话过期清理而非公开删除端点；`FcmUpdateToken/SetAppBadge` 留给 Notifications 9.x。
- 当前 Files 真实能力/限制作为实现起点：单请求上传、purpose 大小上限、安全位图/缩略图、grant、reserve/verify/release、Files worker GC/孤儿扫描；对象 API 必须复用而非替换。
- 有意差异：Syncwave 不以客户端提供的 object name/hash 作为对象事实/去重依据，不接受 `urlPrefix/absolute/millisecond`，不返回长期 URL/存储凭据；对象 key 仅由 Files 从 file_id/服务端用途目录派生。

## 3. 检查结果

| 检查 | 结果 | 日志 |
|---|---|---|
| OpenSpec 两个 change strict valid | 通过 | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| OpenSpec 任务进度 | **55/126**，remaining 71，task_id=92，10.1 done=true | [openspec-progress.log](logs/openspec-progress.log) |
| 10.1 证据检查 | **13/13** | [object-files-evidence-check.log](logs/object-files-evidence-check.log) |
| Markdown 相对链接 | **2467 条全部存在（95 个文件）** | [links-check.log](logs/links-check.log) |
| Git/工作树/证据哈希 | HEAD/分支与 10.1 文档范围 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |
| 环境 | 仅文档核对；未启动/重启/切换任何容器或 live | [environment.log](logs/environment.log) |

## 4. 限制与下一步

- **10.2-10.7 尚未实现**：迁移、MinIO multipart/form/sign/complete、access URL/redirect、权限/清理、消息附件引用确认/释放、既有 Files 回归、真实 MinIO 故障/重启/取消/过期验收均未执行。
- 10.1 冻结了 `file_upload_sessions` 计划，但未修改 Files 迁移/代码；真实实现前必须按 10.2 的约束/索引/无 FK/runtime 权限验证，并保持既有 `files`/`file_references` 数据与语义不回退。
- 8.2/8.x 的语音/视频/文件消息、8.10/8.16/10.5 的消息读穿/附件引用仍依赖本契约实现与真实 Files/MinIO 验证；8.5 已实现的消息读取不等于对象/附件完成。
- Notifications 9.x、客户端 11.x、Electron/Web E2E、性能/故障最终矩阵和独立验收未完成；未提交/推送/归档/部署。

## 5. 主要文件

- [openim-object-files-contract.md](../../../../../../docs/engineering/openim-object-files-contract.md)、[openim-object-files-acceptance-plan.md](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)
- [openim-object-files spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-object-files/spec.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)
- [Files README](../../../../../../syncwave-rust/services/files/README.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)
- 本轮脚本/校验日志见本目录 `logs/`。
