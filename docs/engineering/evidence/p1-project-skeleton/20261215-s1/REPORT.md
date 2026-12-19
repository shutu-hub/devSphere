# P1 项目骨架 S0/S1 执行与验收证据摘要

日期：2026-12-15（Asia/Shanghai）；change：`p1-project-skeleton`；范围：S0/S1 技术地基 + 用户指定的 Electron Windows 桌面与 shadcn/ui 公共壳。状态：**第二轮独立验收（未参与实现的新 Subagent）在严格 S1 范围内判 `passed`**，见 [independent-acceptance-v2.md](independent-acceptance-v2.md)；首轮 `blocked` 的 B1–B5 均已关闭。该结论不授权提交、发布、归档或进入 S2–S7。

本目录是本轮由主审统一执行的真实原始证据。最终结论以未参与实现的新独立 Subagent 报告为准；本摘要不是独立验收签署，也不能证明完整 IM、生产 HA 或容量。

## 1. 版本、环境与隔离

- 工作区：`C:\Project\开发项目\devSphere`；分支 `refactor`；基线 HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。本轮文档/新工程大部分为工作区未跟踪文件，因此证据同时绑定下方文件和哈希，不能只看 HEAD。
- Windows 11 build 26300；WSL Ubuntu-22.04；Docker 29.8.1、Docker Compose v5.5.1；Cargo/Rust 在固定镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57` 中执行。
- Windows 可见 Node v24.24.0、pnpm 10.10.0；Electron 45.7.0、React 19.3.1、Vite 8.4.3、TypeScript 6.0.3、electron-builder 26.18.0、Playwright 1.66.0。
- 真实依赖：`postgres:17-alpine@sha256:266d3c257594e195b309ae9d1805e54c788f1d7b375f56bf6c367aac6c917e7b`、`redis:7-alpine@sha256:ff02b58f971e7d7d156a1267e283fcbbeee91773b6aa36c49dac28ecfe28eadf`、`nats:2.11-alpine@sha256:e4bf19f15fd3218814a4e3c9e0064e1334bd8aa20d5984b9f1a0afd084f8cc00`。
- 默认基础设施端口 15432/16379/14222 已被其他项目占用，未停止/修改它们。本次使用自己的 Compose project `syncwave-s1-20261215`、端口 25432/26379/24222、独立卷和项目内生成的 `.env`/`*.local.env`（已由 nested `.gitignore` 忽略，凭据未写入证据）。三服务使用 17001/17002/17003；临时退出/故障夹具使用 17101/17102/17201–17203。
- 真实服务与依赖在 WSL Docker 中运行；Windows Electron 桌面通过固定 loopback 端点和窄 IPC 访问它们。

## 2. 可执行实现范围

- `syncwave-rust/`：Cargo workspace（`platform` + 三个服务包）与四个技术二进制功能：`identity-server`、`collaboration-server`、`realtime-gateway`（Realtime 包只有当前真实入口，无业务 DB/迁移）。`platform` 包含配置、脱敏健康检查、HTTP/指标和受控退出；无业务域表、无 Outbox/Inbox、无假业务路由。
- 依赖矩阵：Identity PostgreSQL 必需/Redis 可降级；Collaboration PostgreSQL 必需/NATS 可降级；Realtime Redis+NATS 必需、无 PG。live 无外部访问，ready 每依赖一次真实检查；超时1s/ready2s/退出5s/PG pool max5。
- 已修复真实缺陷：PostgreSQL 重启后 SQLx 陈旧池连接导致 Identity/Collaboration ready 持续 503；改为 `test_before_acquire(true)` 后连接池验证/替换陈旧连接，复验两轮故障恢复通过。未新增应用级重试或业务副作用。
- `syncwave-web/`：Electron Main/Preload + React/TS/Vite 单 SPA（React Router、TanStack Query、Tailwind、真实 shadcn/ui 官方 Registry 组件）。当前主界面使用官方 `Button/Dialog/Input/Badge/Label/Card/Alert/Separator/Empty`；`Message/Bubble/Avatar` 按官方 message 文档安装并保留安全检查，S1 无真实消息所以不填样例。微信式三栏只作布局结构，视觉全部采用 shadcn 语义 token 的中性主题；移除自造色板、大段视觉覆盖 CSS、阶段徽标/免责声明/页脚口号等碎片化文案，只保留导航、搜索、真实空态、真实技术状态和必要操作。
- Electron 安全：nodeIntegration 关闭，contextIsolation/sandbox/webSecurity 开启，Preload 仅 5 个窄方法，验证本窗口可信主 frame/参数；固定 loopback 健康地址、2s deadline、16KiB 上限、无重定向/重试、并发有界。CSP 无 `unsafe-inline`/`unsafe-eval`；只按精确 SHA-256 允许固定 Radix scroll-lock 官方 CSS。
- 已修复真实缺陷：Radix Dialog 被条件渲染提前卸载，导致关闭后焦点不能返回设置按钮；保持 Radix Presence 正常挂载并用真实 Dialog 测试验证。手写 Button/原生 dialog 已移除并替换为实际 shadcn 组件。

## 3. 分层证据与结果

### K01/K02 构建、静态检查、测试注册和失败基线

- 最终 Rust 容器命令（`rust-tests-final.txt`）：`cargo fmt --all -- --check`、`cargo build --workspace --locked`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked`、真实依赖集成测试均退出 0。单元/HTTP 契约 3+3 项，真实 PG/Redis/NATS 集成 5 项。
- 最终 Web 命令：`pnpm typecheck`、`pnpm lint`、`pnpm test` 9/9 通过、`pnpm build`/`pack:dir`/`pack:win` 退出 0。
- 失败基线证明：`k02-web-failure-baseline.txt`（仓库保留的 `tests/fixtures/negative-baseline.test.mjs` 故意使用错误 CSP hash，预期退出 1）与 `k02-rust-failure-baseline.txt`（隔离 `/tmp` 副本故意改断言，Cargo 测试失败 `expected_baseline_failed_rc=101`）。负向 Web fixture 不加入正常测试 glob；原始断言未放宽。
- 过程纠正：最初 Rust 失败基线复用了真实 target，导致旧测试二进制污染后续一次运行；已清理 `syncwave-platform` 产物、重跑并最终全部通过。基线脚本已改为独立 `/tmp` target（`k02_failure_baseline_inner.sh`）。

### K03/K06 配置、错误凭据与超时

- `k03-config-real.txt`：缺必需 env、非法 bind、跨 owner/database URL 三种真实进程均退出 1，并返回安全固定错误码（不输出敏感 URL）。
- `k06-summary.txt`（扩充后）：PostgreSQL 错误凭据/PG 黑盒 TCP 超时/PG 拒绝端口启动失败各 10/10；Redis 必需错误凭据/Realtime 必需 NATS 错误凭据、黑盒超时、拒绝端口启动失败各 10/10（`pg_wrong_credential_startup_nonzero`、`pg_timeout_startup_nonzero`、`pg_refused_startup_nonzero`、`redis_wrong_credential_startup_nonzero`、`redis_refused_startup_nonzero`、`nats_wrong_credential_startup_nonzero`、`nats_timeout_startup_nonzero`、`nats_refused_startup_nonzero`）。
- `k06-badredis-ready.json`/`k06-badnats-ready.json`：可降级依赖错误凭据时进程保持运行，ready 10/10 为 200/degraded；`k06-redis-timeout-body.json` 与 `k06-nats-timeout-body.json` 显示实际 `status:"timeout"` 检查项，不伪装 ok。
- `k06-probe-counts.txt`：真实服务端计数下，对 10 次显式 Collaboration ready 调用，NATS 黑盒只接受 10 次 TCP 连接；对 10 次显式 Identity ready 调用，PostgreSQL 语句日志只出现 10 条 `SELECT 1`。因此每个 ready 请求对对应依赖至多执行一次探测，未发现隐式重试/额外查询。夹具已恢复 PG `log_statement` 为默认值。
- `identity-wrong-redis-ready.txt`、`realtime-wrong-redis-startup.txt` 是早期真实原因调查证据；K06 的修正黑盒文件名证据为最终口径。

### K04 正常 live/ready 预算（1/5/10 并发档）

- `health-*.json` 共 18 份：3 服务 × live/ready × workers 1/5/10，每份 `attempts=20, conforming=20`；全部退出 0。响应保留全部尝试、低样本分位和吞吐，不把这些小样本当生产容量。
- 归档说明：这批 K04 明细在最终 `health.rs` 连接池修复之前生成；第二轮独立验收已在最终运行服务上独立重测 18 组 × 20 次，全部 20/20，复测记录见其报告。该归档时点差异已明示，不冒充最终版本 JSON。

### K05 真实依赖失联与恢复

- `k05-*.json` 共 54 份：Redis/NATS/PostgreSQL 各停启 2 轮；失联期每服务 live/ready 每项 10 次正式调用，恢复后每服务 ready 10 次。全部 `conforming=10, attempts=10`，覆盖：
  - Redis 失联：Identity 200/degraded、Collaboration 200/ok、Realtime 503/unavailable；
  - NATS 失联：Identity 200/ok、Collaboration 200/degraded、Realtime 503/unavailable；
  - PostgreSQL 失联：Identity/Collaboration 503/unavailable、Realtime 200/ok；
  - live 在全部依赖失联时保持 200；恢复后三服务 ready 均回到 200/ok。
- 初测曾发现 PostgreSQL 恢复后 SQLx 池持续 503；修复并重跑后两轮上述恢复全部通过，见 `fault-down-*`/`fault-up-*` 早期与最终 K05 证据，报告只将修复后的 K05 作为最终结论。

### K07/K08 隔离、真实依赖烟测与两轮 JetStream 重启

- `rust-tests-final.txt` 中真实集成 5 项通过：PG runtime metadata/越库/管理员拒绝/pool 上限 1/5/10；新增真实 PG SQL 错误、池饱和、取消后再查询及连接归还/可复用断言（`postgres_sql_error_cancel_and_saturation_return_usable_connections`）；Redis PING/TTL/3 组错误凭据；Core 真实收发/3 组错误凭据；JetStream file publish ack、durable 消费 double ack。
- `k08-jetstream-restart-round1.txt`/`round2.txt`：每轮准备 20 条 file-backed 消息和 durable consumer，仅重启本项目 NATS，恢复后 20 条消息被读取并 double ACK，删除自己的随机 stream。两轮均通过。该验证不宣称 HA/多节点。

### K09/K12 生命周期与十分钟资源观察

- `k09-graceful.txt`：3 轮 × 3 服务真实 `docker stop --time 6` / SIGTERM；每轮启动在途 ready 请求并记录 20 个响应，每服务 `stop_rc=0`、`exited|0|false`（无 OOM），耗时约 465–680ms，低于 5s 预算。
- K12 最终补强（`k12v3-*`）：600 秒持续窗口，依次为 1/5/10 工作者档；每档持续 200 秒，逐服务尝试数为 785 / 3905 / 7677（总计 37,101 次），复用了每工作者/服务的 HTTP 长连接并记录正常/注入故障分层。正常阶段 33,243 次全部 200/ok（`normal_bad=0`）；计划故障窗口内 Identity 因 Redis 失联返回 777 次 200/degraded，Realtime 返回 777 次 503/unavailable 并在自身重启时出现 40 次网络连接中断，Collaboration 7677 次均 200/ok；窗口内真实执行 Redis 停止/恢复各一次和 Realtime 优雅停止/启动各一次（`k12v3-summary.json` 事件时间与返回码均 0），窗口结束后三服务 ready 全部 200/ok。前后各 5 次资源采样并保留窗口内约 5 秒间隔资源样本（`k12v3-pre-resources.jsonl`/`k12v3-resources.jsonl`/`k12v3-post-resources.jsonl`），仅证明该本地观察窗口，不等于生产容量。
- 中间运行 `k12v2-*` 因客户端多次新建连接出现非注入窗口的 URLError，不能作为最终无异常证据；已保留文件并在 v3 改为连接复用与故障窗口分层，不把 v2 的噪声计为服务通过。早期 `k12-*` 61 个样本/12 分钟只有单次健康与资源观察，已被本轮补强替代。

### K10/K11 Electron 桌面合同与真实后端

- `web-e2e-final.txt`：真实 Electron `_electron` 的受控 HTTP fixture 测试 2/2 通过；独立导航拒绝测试也通过。覆盖三尺寸/状态、真实 HTTP 次数、无 retry、非法 ID/端点、并发 busy、Node 不可见、第二窗口 sender 拒绝、窗口控制、Dialog 焦点归还、CSP/精确 CSS hash、对比度逐文本/禁用/placeholder（检查器已支持浏览器实际返回的官方 OKLCH/OKLab 色值，未放宽 4.5:1）、reduced motion、关闭窗口清理在途 socket。截图复制在 `screenshots/`；当前为极简微信/WhatsApp式界面与 shadcn 中性语义色。
- `real-backend-electron-final.txt`：同一最终打包产物通过窄 IPC 读取三个真实 Rust 服务的 `/health/ready`，显示 ok，不依赖 fixture。
- 环境限制：工作区 `syncwave-web/node_modules` 下的 Electron 二进制被本机 Workspace Low 完整性标记触发 Chromium 原生 CHECK；未改 ACL、未关闭 sandbox。使用普通用户临时目录的 unpacked 副本完成真实启动/E2E；这是部署环境差异，不替代 portable 启动结论。

### K14 Windows 打包与离线启动

- 最终 `pack:dir` 与 `pack:win` 均退出 0，命令日志为 `web-pack-dir-final.txt`/`web-pack-win-final.txt`。最终产物（`final-artifacts.txt` 也记录路径/大小/哈希）：`release/win-unpacked/同频.exe` 250,777,088 B，SHA-256 `e5dbfd1a541151c0a7b0e10e000beaee2767b02f188658e331b6bf41db5c015d`；`release/win-unpacked/resources/app.asar` 50,551,629 B，SHA-256 `d28b6dc61b3bf5f4a6d29ddc8e2c76a20631edbfc30b2c5c907cafdae6d20a1f`；`release/Syncwave-0.1.0-win-x64-preview.exe` 112,928,563 B，SHA-256 `a8070eba52295b1e2a33fe919a6411f0b7208b76c209fb92a2debe4d9e2d5419`。
- unpacked 副本无 Vite server、真实 Electron 启动/窗口/健康/安全/E2E 均通过（见上）。早期 portable 启动采样脚本存在延迟（`k14-portable-launch*.txt`），不能据其判定应用未启动；最终采用从启动后立即每 2 秒轮询进程/窗口的独立检查：`k14-portable-livepoll-final.txt` 记录最终 portable 包装器启动后约 9 秒出现 `同频` 主进程与可见窗口（`同频 · 桌面技术预览`），随后由测试脚本关闭；`k14-portable-livepoll.txt` 为上一中间构建的同类证据。最终便携产物启动时没有 Vite server；未签名预览可能触发系统安全提示，本验证未修改系统安全或绕过提示。
- 最终 portable 的本地错误状态也在同一最终产物内验证（`k14-portable-error-state.txt`、`portable-error-state.png`）：仅该测试进程带临时远程调试参数并把三服务端点指向关闭的本机端口；真实本地页面加载成功，点击三个“检查”后均进入 `unavailable` 并显示 3 处“无法连接服务，请确认后端已启动。”，`window.require` 为 undefined，窄 bridge 可用。默认启动不启用调试参数；测试进程关闭，未改系统安全或应用默认设置。
- 预览包未签名，未构建系统安装器/自启动/自动更新；不具备正式发布签名。

### 首轮独立验收阻塞整改对照

首轮 `independent-acceptance.md`（未参与实现者）判定 `blocked`，列出 B1–B5。后续按原冻结预算补齐，不削弱断言或删除失败证据：

- B1/K14：按启动后立即轮询的方式重新观测 portable，最终构建取得真实可见窗口与主进程证据（`k14-portable-livepoll-final.txt`），并在最终 portable 本地壳内验证三服务 unavailable/错误提示/Node 隔离（`k14-portable-error-state.txt`）；早先延迟采样日志保留为过程证据，不再当作未启动结论。
- B2/K12：新增 `k12v3-*` 十分钟窗口，覆盖 1/5/10 持续工作者、正常/故障分层计数、窗口内 Redis 故障和 Realtime 优雅停启；正常阶段 33,243 次无坏样本，故障窗口与恢复记录完整。v2 客户端噪声保留但不作为通过依据。
- B3/K06：补齐 PostgreSQL/Redis/NATS 各三 fixture、Realtime 必需 NATS 错凭据/黑盒超时/拒绝端口各 10/10，并用 `k06-probe-counts.txt` 证明 10 次 ready 对 10 次 PostgreSQL SELECT 1 / 10 次 NATS TCP accept，无隐式重试。
- B4/K07：新增真实 PostgreSQL SQL 错误、池饱和、取消后查询及连接归还/复用测试，最终真实集成 5/5 通过。
- B5/K13：Web build 原始日志 `web-build-final.txt`、pack 原始日志 `web-pack-dir-final.txt`/`web-pack-win-final.txt`；Web 负向 fixture 保留在 `tests/fixtures/negative-baseline.test.mjs` 并登记；空闲态截图先于任何状态变更抓取；Requirement/Scenario 映射见 4.1；README 解析器前向兼容冲突已改为严格矩阵；最终产物哈希见 `final-artifacts.txt`；过期 `source-manifest.json` 已退役，明确命名的旧副本保留，最终以重新生成的 `file-manifest.sha256` 为准；`pnpm dev` 用普通用户 Electron 副本验证了真实窗口/正常退出（`dev-launch-final.txt`、`dev-launch-observation.txt`）。
- 仍明确不属于 S1 验证：Dockerfile 镜像构建（README 已标为可选/未验证）、390px 原生窗口承诺、真实后端在 Electron 内的 503/degraded 全状态复用、正式签名/安装器/自动更新、生产部署/HA/容量。`real-backend-electron-final.txt` 只覆盖真实后端 ok 状态；其余状态由受控 fixture 与 Rust 真实故障证据分别覆盖。

## 4. 未决/验证边界

- S1 主要验证项与本目录证据已完成并通过第二轮独立验收（`s1-independent-acceptance-v2`，严格 S1 范围）；实现者没有自签。`p1-project-skeleton` 任务 5.4 已据该报告勾选。
- S2–S7 身份/聊天/实时业务、生产 HA/RPO、备份恢复、SLO/容量、迁移回滚、多 OS、正式签名不在本轮实现；本轮不授权提交/推送/归档或切换。
- 测试注入的临时容器、项目自己的依赖和证据目录以外未改变遗留 Java/Vue；所有证据均为本地真实环境，未向生产环境发送数据。
- 关键文件哈希清单见同目录 `file-manifest.sha256`（包含文档、源码、配置、锁文件与两个打包产物的实际路径哈希；工作区未跟踪文件也纳入）。过期 `source-manifest.json` 已退役为明确命名的历史副本，不作为最终绑定证据。

## 4.1 Requirement/Scenario 到证据映射

| Spec Requirement / Scenario | 证据 |
|---|---|
| 工程骨架固定入口重现构建/验证；工具或真实依赖不可用 blocked | K01/K02/K13：`rust-tests-final.txt`、`web-build-final.txt`、`web-e2e-final.txt`、`k02-*.txt`、`file-manifest.sha256` |
| 健康 live/ready 区分；正常一次探测 | K04 18 份 `health-*.json`（20/20）；K06 可选 ready 10/10；代码 `server.rs`/`health.rs` |
| 依赖失联及恢复、不依赖组件不误报 | K05 54 份 `k05-*.json`（两轮，10/10 每项） |
| 配置/角色/秘密隔离；越库拒绝 | K03 `k03-config-real.txt`，K06 错误凭据/黑盒超时，K07 集成 `rust-tests-final.txt` |
| 本地真实依赖夹具与隔离清理 | K08 `k08-jetstream-restart-round1/2.txt`，集成测试 5 项；自身随机资源清理 |
| 受控生命周期、取消/退出与资源边界 | K09 `k09-graceful.txt`（3轮×3服务）；K12 `k12v3-summary.json` + resources（1/5/10持续工作者、窗口内Redis故障和Realtime优雅停启） |
| Electron 真实状态/无假业务；检查一次；视口/键盘/对比度 | K10/K11 `web-e2e-final.txt`、`screenshots/`、`packaged-contract.json`、`real-backend-electron-final.txt` |
| 桌面 IPC/页面权限/隔离；Windows 打包离线壳启动 | K10/K11/K14 `web-e2e-final.txt`、`k14-portable-livepoll-final.txt`、`k14-portable-error-state.txt`、`final-artifacts.txt` |
| 阶段范围、独立证据、禁止假业务/空表 | K13 本证据包、`independent-acceptance.md`（首轮历史）与 `independent-acceptance-v2.md`（最终独立验收） |

## 5. 入口索引

- P1 规范：[proposal](../../../../../openspec/changes/p1-project-skeleton/proposal.md)、[design](../../../../../openspec/changes/p1-project-skeleton/design.md)、[spec](../../../../../openspec/changes/p1-project-skeleton/specs/project-skeleton/spec.md)、[tasks](../../../../../openspec/changes/p1-project-skeleton/tasks.md)
- 实施说明：[Rust README](../../../../../syncwave-rust/README.md)、[Web README](../../../../../syncwave-web/README.md)
- 计划：[P1 分阶段计划](../../../../refactor/p1-execution-plan.md)、[骨架验收计划](../../../p1-skeleton-acceptance-plan.md)、[桌面 UI合同](../../../desktop-ui-design-contract.md)
- 独立验收：[首轮 blocked 记录](independent-acceptance.md)、[第二轮最终 passed 报告](independent-acceptance-v2.md)
