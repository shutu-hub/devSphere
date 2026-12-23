# Windows Agent 工作台独立验收

2026-12-21，结论 **blocked**。固定候选修复了上一轮发现的出站工具目录和窗口复验问题。真实供应商的并发、停止和同窗 IM 正确性已复核。冻结计划要求的首个模型增量到界面可见的分段计时，以及真实供应商配额记录仍缺。上一轮结论为 failed。

2026-12-20 独立报告记录了出站工具目录与窗口复验失败，原报告保存在本地证据备份。

## 被测范围与证据归属

依据 [冻结验收](../../../../../openspec/changes/desktop-agent-workbench/acceptance.md)、[设计](../../../../../openspec/changes/desktop-agent-workbench/design.md) 和 [规格](../../../../../openspec/changes/desktop-agent-workbench/specs/desktop-agent-workbench/spec.md)。我未参与实现。使用 Windows PowerShell 7.7.0、Node v24.21.0、Electron 45.7.0 和原生 Codex App Server 0.179.0。固定代码基点为 `4cda11caae719e9341481675174e7fb2992c66bc`，工作树带未提交变更。独立复跑使用 38101–38105 隔离栈的合成账户、真实 Collaboration/PostgreSQL 和回环 Responses。真实 DeepSeek HTTPS 的执行由既有证据提供。此轮独立复核未读取真实凭据或发起真实供应商调用。

- 重新计算三种包的 EXE、ASAR、运行时文件、九个构建输入和两个隔离测试的 SHA-256，均与清单相符。三个运行时的 SHA-256 均为 `0B2FFF4F7251CD133B451C667FE49F8E60D3D3F5F5B0B7493F128FA4869F68A1`，回环二进制的 `--version` 返回 `0.179.0`。同一适配器三种构建只在固定供应商 URL 处有差异，会话和 SQLite 源码一致。实际执行包的 ASAR 为回环 `CC6E721C9D262947971F3A4186FB8A752A7A401F7419A2FE55B6A6F4860CF501`、中转 `6A4A37A0C34EDAF48816EA689E45408D9700FCE05828940628081F74B1D9EB58`。 运行时与包清单
- 重新计算中转执行目录 247 项输入哈希，247/247 相符。窗口前后 11 个进程 PID、镜像路径与 SHA-256 一致，磁盘镜像重新取哈希相符。当前工作树同路径 246/247 相符，唯一差异为脱离本轮执行路径的 `syncwave-web/tests/rtc-p0/rust-browser-peer.mjs`，混合窗口按其已冻结的目录判定。`openspec validate desktop-agent-workbench --strict` 退出 0。 中转输入 · 结束镜像

## 冻结用例判定

| 用例 | 判定 | 观察 |
| --- | --- | --- |
| AGT-RUNTIME | passed | 固定 Windows 运行时、临时线程、真实流和凭据边界有对应证据。独立回环录得 12 次普通请求工具列表为空，18 次来源请求只含 `read_selected_messages`，均带 `store: false`。停流、切号和意外退出均收敛。Goose/Codex 源码、许可证和取舍见[运行时评估](../20261219-runtime-review/REPORT.md)。 |
| AGT-UI | passed | 独立复跑 1280/960/390 的来源选择、焦点归还、无横向溢出和来源状态对比度。另从已恢复的 10 轮普通问答通过键盘加载较早历史，并在三档宽度用键盘选中会话，窄窗抽屉关闭后焦点归还。合成 Key 经过模型设置保存，账户文件无明文、设置界面无回显，切号后配置和历史均隔离。真实中转日志覆盖前台问答、工具成功、跳转、重开和删除。 真实中转日志 |
| AGT-SOURCE | passed | 独立 Windows 回环复跑真实 Collaboration 来源、引用跳转、撤回后原引用拒绝、读取中停止、流式停止、切号和重新授权。真实权限矩阵覆盖私聊/群聊、伪造参数、陌生人、移除成员、清除、撤回、20 条/16 KiB 边界、60 秒过期和查后切号。带假指令的真实测试消息以不可信摘录返回，宿主拒绝未知动作，实际出站目录只有读取工具。另确认私聊和群聊用户删除均能阻断原片段读取。合成片段、来源回复和凭据标记没有进入扫描的 SQLite、运行时文件或审计。 打包回归记录 · [权限矩阵源码](../../../../../syncwave-web/tests/agent-source-policy.e2e.mjs) |
| AGT-LOAD | blocked | 样本规模、终态、10 次限额拒绝、401/429/503 与连接拒绝均有证据。独立验证测试子进程意外退出后失败终态、HTTP 流关闭和原问答恢复。真模型负载只有从测试提交到 renderer IPC 收到首增量的合计时钟，缺模型首增量与实际会话界面可见的分段观测和分位数。 真模型样本 · [计时入口](../../../../../syncwave-web/tests/agent-workspace-load.e2e.mjs) · 回环故障 |
| AGT-ISOLATION | blocked | 同窗 600 秒的 IM 分母与 Agent 重叠已复算。SQLite、模型连接和 IM 实时推送分别持有各自状态，来源仅经 Collaboration 受权 HTTP。回环具备三活跃流、拒绝和清理证据。同窗采样覆盖 IM 积压、进程镜像及运行器 RSS。缺少中转配额或可观测范围的当轮记录，亦无同窗 Agent/Codex 进程资源曲线。B10 超限单独归入 IM `CHAT-A/B`。 混合结果 · 采样 |

## 独立 Windows 和权限复跑

在 `syncwave-web` 运行，绑定清单中 `loopback` 包的 `同频.exe`，`SYNCWAVE_TEST_AGENT_RUNTIME_READY=1`。`SYNCWAVE_TEST_{IDENTITY,COLLABORATION,REALTIME,REALTIME_B,FILES}_ENDPOINT` 依次指向 38101–38105 的本机服务，Responses 回环为 39296。

- `node --test --test-concurrency=1 tests/agent-selected-source-catalog.e2e.mjs tests/agent-sqlite-conversations.e2e.mjs tests/agent-workspace-local.e2e.mjs` 退出 0，3/3，62.31 秒。来源有 8 次允许读取日志，读取中和流式停止的界面终态分别为 62.54 和 75.80 ms，三路流全部释放，第四路连续拒绝十次后能使用释放的名额。读取中退出登录令旧进程归零，旧响应未产生第二次模型请求。普通回合以原用户/助手角色注入最近八轮，重开后回读 10 轮，已中断请求同键未重复出站。22 个会话跨两页，无重复。原账号删除后，SQLite 原文标记不再可检出。 [来源夹具](../../../../../syncwave-web/tests/agent-selected-source-catalog.e2e.mjs) · [SQLite 夹具](../../../../../syncwave-web/tests/agent-sqlite-conversations.e2e.mjs) · [窗口测试](../../../../../syncwave-web/tests/agent-workspace-local.e2e.mjs)
- `node --test tests/agent-source-policy.e2e.mjs` 退出 0，2/2，62.32 秒。补充 `node --input-type=module -`，在一对新合成测试账号的私聊、群聊各发送一条，持久确认后真实调用 `POST /v1/rooms/{room_id}/messages/delete` 和 `POST /v1/messages/by-seq`。两种房间均验证删前允许、跨房参数拒绝、只对删除账号不可读，退出 0。现有并发来源样本经清单核对，110 次真实 Collaboration HTTP P50/P95/P99 为 2.00/21.78/31.49 ms，分母包括因账号切换在宿主被拒绝的 10 次。该数据测量 Collaboration 查询耗时。 来源数据 · 输入清单
- 两次用 `node --input-type=module -` 在内存中扩展普通回合夹具，测试源码保持原样。一轮等到第 11 次回环首增量后，仅按专用 profile 精确匹配并停止该测试的一个 Codex 子进程，观察 `failed`、HTTP 流关闭、重开恢复 10 轮、同键无新请求及新键成功，1/1，5.96 秒。内存脚本首次命令字面量引号错误，未执行测试，修正后复跑。另一轮在重开后通过「加载更早的消息」和会话列表完成三档键盘检查，1/1，8.34 秒。

## 真实供应商和 600 秒窗口

中转记录固定模型 `deepseek-flash`。`node --test tests/agent-workspace-provider.e2e.mjs` 退出 0，1/1，22.08 秒。它验证真实设置和普通问答、已授权群聊片段、引用跳转、普通 SQLite 恢复以及删除后重开。受控 HTTP 故障记录各两次 401、429、503 和两次连接拒绝，四组退出 0。回环的三类 HTTP 各收到两次用户主动请求，界面恢复发送入口。 真实中转 · 受控故障

由 39 个原始在线样本及持续时长复算，S 约为 05:28:13–05:38:13 UTC，双 Gateway 初始分布 250/250，全窗口采样为 500 在线。50 并发发送者，固定 50 文本/秒，零跳槽。30,000 条文本和 20 条媒体均受理、落库并完成全目标投递，共 15,010,000 次端点接收，120 次历史和 120 次已读均成功。文本受理/持久观察/在线尾收 P99 为 49.11/97.09/42.01 ms。采样未确认持久、投递峰值分别 24、5，通知 Outbox 最大 24 并归零，末端五个流的 pending、ack pending 和 redelivered 均为 0。运行器 RSS 峰值 457,601,024 字节。Agent 来源跳转和重开分别在约 05:28:27 和 05:28:30 UTC。 逐阶段原始数据 · 窗口日志 · 来源重开时间

| 真模型分组 | 同窗终态 | 本机开始 P50 / P95 / P99（ms） | 提交到 renderer IPC 首增量 P50 / P95 / P99（ms） |
| --- | --- | --- | --- |
| 单会话串行 | 20/20 完成 | 4.20 / 6.00 / 7.30 | 2,903.50 / 4,360.70 / 4,707.60 |
| 三会话并行 | 21/21 完成 | 8.10 / 14.90 / 15.10 | 2,284.40 / 3,816.60 / 5,451.70 |
| 首增量后中断 | 20/20 停止 | 5.20 / 9.40 / 40.40 | 3,834.20 / 5,645.80 / 6,357.90 |

20 次本机停止受理 P50/P95/P99 为 0.60/1.00/1.10 ms，终态为 1.90/2.70/4.40 ms。第四路 10/10 返回 `agent_runtime_busy`。由各样本开始时间加实际持续时间复算，61 次回合均在窗口内。混合命令整体退出 1，原始 `CHAT-S` 子窗口满足上述分母和对账。独立的前置 IM B10 虽然 1,000/1,000 完成，受理 P99 101.85 ms 超出 `CHAT-A/B` 小于 100 ms 门槛。 原始 Agent 样本 · 命令状态 · [IM 门槛](../../../../../openspec/changes/im-chat-workbench-quality/acceptance.md)

## 仍需补齐的验收证据

1. `AGT-LOAD` 的真模型并发测量需采集模型首增量和实际消息界面可见之间的独立时钟，按 1/3 档给出 P50/P95/P99。当前测试在 renderer 中监听 IPC，正式 React 对话由运行状态触发渲染，现有数据无法从 IPC 收件时钟推导出该差值。
2. `AGT-ISOLATION` 需为该固定模型与已授权中转记录真实配额，或记录该供应商是否公开并实际返回配额指标的限度。当前原始样本能确认运行次数和无配额错误，受控 429 只提供故障收敛证据。同窗资源复验还缺实际 Agent/Codex 进程峰值与收尾采样，现有负载日志中的 RSS 属于运行器。
