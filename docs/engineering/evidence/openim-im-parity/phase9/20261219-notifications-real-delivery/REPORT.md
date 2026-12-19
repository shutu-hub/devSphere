# openim-im-parity Phase 9：真实供应商凭据与目标设备离线送达验收（任务 9.10）——环境 blocked

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 9.10（task_id=90）。状态：**blocked（按任务允许的环境 blocked 路径记录）**。本任务没有完成真实 FCM/GeTui/JPush 请求/响应/目标设备送达验收，也没有产生真实设备结果；**不是真实送达通过，禁止把本记录当作 9.10 的真实供应商验收结论**。任务 9.10 已在 OpenSpec 按环境 blocked 分支收尾；OpenSpec 进度 **81/126**（remaining 45，task_id=90 done=true）。未提交/推送/归档/部署，未重启或切换 live，未触碰 `social-it` 或用户数据。

关联：[通知契约](../../../../../../docs/engineering/openim-notifications-contract.md)、[通知验收计划](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 结论与依据

- **任务要求**：使用可用的真实 FCM/GeTui/JPush 凭据和目标设备完成离线送达验收，或按环境明确记录 blocked；真实送达验收必须包含真实请求/响应/设备结果，不能用 mock、本地 stub 或固定成功替代。
- **当前环境**：`.env` 与进程环境没有配置任何真实 FCM/GeTui/JPush 凭据；Windows 宿主可访问 `adb`，但 `adb devices` 没有连接设备，宿主也没有 iOS 设备工具（`idevice_id` 不存在）。没有真实供应商测试项目、真实设备端客户端或已注册的真实推送目标的输入。
- **结论**：无法发起真实供应商请求，也无法向真实设备目标验证通知到达；因此本任务按环境记录 **blocked**。没有真实 provider HTTP 请求、响应或设备结果可供证据引用，也没有用 9.8 本地 JPush 协议 stub 或 9.9 未监听端口故障注入来冒充真实供应商。
- **本任务范围**：未新增或修改 production 代码、API、schema、迁移、环境模板或部署；未启动隔离服务栈（没有本任务可进行的真实供应商/设备验收运行）；未修改应用或 Notifications 依赖。

## 2. 环境与阻塞证据

- **真实 provider 输入检查**（[provider-real-state.log](logs/provider-real-state.log)）：`fcm_credentials_configured=false`、`getui_credentials_configured=false`、`jpush_credentials_configured=false`、`provider_real_inputs_configured=false`、`test_fixture_used_as_real_credential=false`，结论为 `blocked_missing_real_provider_credentials`。检查只读取 `.env`/进程环境的设置状态，不打印密钥值；FCM credentials file/auth URL、GeTui push URL/app key/master secret/intent/channel、JPush push URL/app key/master secret/intent 均未配置。
- **宿主目标设备检查**（[host-device-probe.log](logs/host-device-probe.log)）：`adb_present=true`，`adb devices` 返回空设备列表；`idevice_id_present=false`；结论为 `no_connected_target_device_detected_by_host_probe`。该检查只读，未安装/运行移动客户端，未写入或读取真实设备 token；没有设备被当作目标。
- **目标输入缺失**：没有提供真实 FCM 设备 registration token、GeTui CID、JPush registration_id，也没有可运行并接收通知的真实移动客户端/设备。生产 `notifications-server`/`notifications-worker` 与 9.6 token API 从未在本任务中以真实供应商配置启动；本任务没有真实 token 可注册。
- **时间与环境**：上述检查在 2026-12-19T03:03:12Z 至 2026-12-19T03:03:14Z 采集；当前分支和 HEAD 与本证据一致。

## 3. 已有证据能覆盖什么、不能覆盖什么

- 9.7 已实现并测试 FCM/GeTui/JPush 配置校验、HTTP 适配器请求构造、响应分类和启用 provider 过滤；其真实凭据/真机部分原本记录为 blocked。
- 9.8 已用真实 Notifications worker、PostgreSQL/Redis/NATS/Identity/Collaboration/Realtime 和本地 JPush 协议 stub 验证任务 claim/attempt/退避/终态/DLQ/replay/lease 恢复；该 stub 是协议级测试 fixture，不是真实 JPush 响应。
- 9.9 已用真实消息主链、真实 realtime-push/Gateway 与未监听的本地 JPush endpoint 验证 provider 故障/retry_wait 积压下消息接受、room_seq、持久化和在线 Push 不被阻塞；连接失败不是真实供应商错误分类或设备送达。
- 上述证据均不能证明真实 FCM/GeTui/JPush 请求成功、真实错误码/响应分类、真实设备收到通知或真实角标/后台结果。`NTF-PROV-01`、`NTF-PROV-03` 与真实设备验收继续为 **blocked**；`NTF-PROV-02` 的真实供应商部分也未被本任务验证，只能引用 9.8/9.9 的本地故障/状态机范围。9.7/9.8/9.9 不能被回填成 9.10 的通过证据。

## 4. 解除阻塞后的执行条件

满足以下输入后，应新建独立运行并替换本 blocked 记录，而不是修改本结论：

1. 提供一个真实测试项目/环境的 FCM credentials file 或 auth URL（含可发送测试消息的权限）；或 GeTui app 凭据及测试目标 CID；或 JPush app 凭据及测试 registration_id。凭据只能通过本地秘密输入/受控 secret 挂载进入运行环境，不写入仓库、日志或证据。
2. 提供一个真实目标设备/客户端（Android 或 iOS，具备对应供应商推送能力并能注册/接收测试推送），或在真实 FCM 支持的平台上提供可验证的真实 Web 推送目标；测试消息需使用不包含用户敏感内容的安全文本。
3. 在真实栈上用真实 provider 配置运行 provider 启用/验证、真实 token 注册、真实消息/离线意图、真实 provider HTTP 调用与设备接收观察；证据必须保存请求/响应状态与设备结果（不保存 token/凭据/完整响应），再更新 9.10 真实验收报告。
4. 若只提供任意一个 provider 的真实凭据/设备，则按该 provider 和能力范围重新执行，其余 provider 仍单独记录 blocked；不能用 stub 补齐。

当前环境未满足条件 1/2，因此本任务保持环境 blocked，不执行真实 provider 调用。

## 5. 证据检查与状态

- 本次任务不修改代码，因此没有新增或重跑 9.9 的完整真实栈回归；同一 revision 下最近一次完整真实栈 driver（9.9）已通过，见 [9.9 REPORT](../20261219-notifications-decoupling/REPORT.md)。
- 环境阻塞证据：[provider-real-state.log](logs/provider-real-state.log)、[host-device-probe.log](logs/host-device-probe.log)。
- 文档/证据完整性与 secrets 检查：[link-check.log](logs/link-check.log)（4564 条相对链接 / 130 个 Markdown 文件，全部存在）、[secret-scan.log](logs/secret-scan.log)（19 个 env 文件 / 81 个疑似秘密值 / 12 个证据文件，`matches=0`）。
- OpenSpec：[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)（change valid）、[openspec-progress.log](logs/openspec-progress.log)（81/126，remaining 45，task_id=90 done=true）、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)。
- 版本：[git-revision.log](logs/git-revision.log)。

## 6. 证据入口

- 脚本：[collect-provider-real-state.sh](scripts/collect-provider-real-state.sh)、[collect-host-device-probe.ps1](scripts/collect-host-device-probe.ps1)、[collect-openspec-progress.js](scripts/collect-openspec-progress.js)、[check-links.js](scripts/check-links.js)、[check-secrets.js](scripts/check-secrets.js)。
- 日志：[provider-real-state.log](logs/provider-real-state.log)、[host-device-probe.log](logs/host-device-probe.log)。
- 相关契约与计划：[Notifications 契约](../../../../../../docs/engineering/openim-notifications-contract.md)、[通知验收计划](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)。
- 前置证据：[9.7 真实 provider 适配/阻塞报告](../20261219-notifications-providers/REPORT.md)、[9.8 任务状态机/本地 stub 报告](../20261219-notifications-task-retry/REPORT.md)、[9.9 故障解耦报告](../20261219-notifications-decoupling/REPORT.md)。

## 7. 结论

任务 9.10 在允许的环境 blocked 路径下收尾：真实 FCM/GeTui/JPush 凭据和目标设备均未提供，本任务没有真实供应商请求/响应/设备结果，不能报告真实送达通过；blocked 结论已记录，后续需在提供真实凭据与目标设备后重新验收。9.11、Phase 11/12 与最终独立验收仍未完成。
