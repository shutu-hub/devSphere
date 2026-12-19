# P1 工程骨架专项验收计划

日期：2026-12-15；change：`p1-project-skeleton`；范围：S0/S1；状态：用户已授权实施并指定Electron Windows桌面，实际结果逐项记录，不预写运行通过；第二轮未参与实现的独立验收已在严格 S1 范围判 passed。

本轮实际执行证据、通过范围与未验证边界见 [S1证据摘要](evidence/p1-project-skeleton/20261215-s1/REPORT.md)；最终独立验收结论见 [第二轮报告](evidence/p1-project-skeleton/20261215-s1/independent-acceptance-v2.md)，不能从本计划文本推断。

关联：[总执行计划](../refactor/p1-execution-plan.md)、[骨架 proposal](../../openspec/changes/p1-project-skeleton/proposal.md)、[design](../../openspec/changes/p1-project-skeleton/design.md)、[spec](../../openspec/changes/p1-project-skeleton/specs/project-skeleton/spec.md)、[tasks](../../openspec/changes/p1-project-skeleton/tasks.md)、[验收标准](acceptance-standard.md)、[精炼提示词](lean-design-prompt.md)。

## 1. 本阶段交付和排除项

交付：Rust workspace、三个技术服务、Electron Windows桌面壳内React单SPA、真实PG/Redis/NATS、配置/日志/健康/退出与桌面打包；UI/安全见 [桌面合同](desktop-ui-design-contract.md)。

不交付：注册/登录、房间/消息/成员/已读、WS 业务投递、Outbox/Router Worker、同步业务、假聊天页面、Files/Notifications/Social、业务数据库迁移、生产 HA/容量/切换。健康页面是技术诊断，不是业务可用声明。后续阶段按自己的 change 实施。

只有 Identity/Collaboration 分配本服务开发 database/role，Realtime 无业务数据库。技术夹具可初始化角色/测试数据并验证连接，不生成无业务意义的迁移表或空 Outbox/Inbox。

## 2. 当前环境事实与入口条件

初次核对：工作区/分支refactor、Node v24.24.0/pnpm10.10.0可用，WindowsPATH未见cargo/rustc/docker。现已确认WSL Ubuntu-22.04运行、Docker29.8.1/Composev5.5.1后端可用并缓存PG17/Redis7/NATS2.11；优先复用固定镜像，Rust环境/工程创建与实际结果以本轮证据记录。PATH缺失不是未安装证明。

实施前完成并记录：

- Rust 与 Cargo 可用，固定经本项目测试的精确工具链版本；Node/pnpm和依赖锁文件可重现，不使用浮动 latest。
- Docker Engine/Compose 可用、真实 Linux 容器后端与持久卷可访问；镜像固定版本/摘要并核对许可。若采用另一隔离等价环境，须明确实际连接与故障注入方法并记录理由。
- 目标端口可用，不占用或停止遗留服务。建议开发端口：Identity 17001、Collaboration 17002、Realtime 17003、Web 5173；PG 15432、Redis 16379、NATS 14222，均可显式配置。
- 当前工件/计划已呈现，用户现已明确请求执行并加入Electron，授权当前S0/S1；不扩展到后续业务/生产发布/归档。避免安装/重启Windows系统，优先复用已存在的WSL/Docker与固定构建环境。
- 证据目录/fixture和运行配置准备好；缺工具或依赖只将对应实际执行项标 blocked，不编造成功。

## 3. 可测技术合同

### 3.1 健康入口

各服务提供 `GET /health/live`、`GET /health/ready`、`GET /metrics`，开发环境仅 loopback/受控测试网络可访问。

- live：进程/HTTP循环存活返回 200，不访问外部依赖。
- ready：按下表以真实客户端检查依赖，必需项正常返回 200，任一必需依赖失败/超时返回 503；可降级项失败可返回200但必须显示degraded/对应检查失败，不能伪装全部正常。响应只给服务名、状态和脱敏检查结果，不含 DSN、凭据、堆栈或敏感正文。
- metrics：提供基础请求/健康检查/错误与资源相关指标；不能把用户、消息或 token 当高基数标签。
- 一次 ready 请求对每项依赖最多一次应用级探测，无业务写入、任务表、同步或通用自动重试；底层连接池/传输重连属于明确资源生命周期，不重复执行业务操作。

| 服务 | S1 必需/可降级依赖 | 探测与角色约束 |
|---|---|---|
| Identity | PG必需，Redis可降级诊断 | 只读查询/PING，预备身份和票据存储；不能连接 Collaboration 业务库 |
| Collaboration | PG必需，NATS/JetStream可降级诊断 | 只读查询、受控 JetStream 可用性检查；MQ失败不能成为后续消息本地提交的前置，不能连接 Identity 业务库 |
| Realtime 技术入口 | Redis、NATS/JetStream | 无 PG/业务表；真实路由在 S4 才建立 |

S1 Realtime ready只描述本阶段连接技术基线；S4/S5加入真实Gateway/Router和HTTP `/sync`时须按角色明确降级，不用broker故障阻断可工作的数据库同步。无需通用能力健康框架，相关入口简单分开并验证即可。

开发测试预算：单依赖探测 timeout 1 秒，ready 总 deadline 2 秒，退出排空预算 5 秒，PG 每服务 pool max 5；这些是 S1 可配置技术边界，不是生产 SLO/容量承诺。验收使用记录的固定值，不能运行失败后临时放宽断言。

本阶段启动基线为“必需依赖初始连接一次，失败则非零安全退出”；可降级项失败不阻断启动但明确degraded。依赖已正常启动后失联，live保持200，必需项失败ready503、可降级项失败200/degraded；恢复后真实再次探测回到正常，不报假空/假ready。

### 3.2 隔离配置与正常执行

- 服务 runtime PG角色非超级用户、只连接自身 database；初始化/运维角色不进入业务进程。测试夹具管理自己的 database/role，禁止使用生产数据。
- Redis/NATS 使用开发隔离凭证与声明权限，错误凭证被拒绝；开发账号不被宣称为生产 ACL 全部验证。业务 subject 细则在 S4 冻结。
- JS/Core 功能烟测使用 fixture 专属 subject/stream，只在测试中执行；业务服务的 ready 不创建 stream/consumer或发布消息。
- 缺失/错误配置非零启动失败；日志保留 request_id/服务名/错误码，不打印密码/token/完整连接串。
- 共享已建立客户端和池，探测本身不叠加应用级重试；不为每条 HTTP 请求建永久后台任务。

### 3.3 Electron桌面 Design Freeze

本阶段只做真实公共壳/技术状态页，不做假登录或聊天：

- 显示 Syncwave 名称、当前“技术骨架”范围说明和真实服务状态；没有数据写成“未检查/不可用”，不能显示业务成功。
- 用户主动检查刷新一次调用对应技术入口；HTTP 503/不可达显示明确错误，TanStack Query 的该查询 `retry` 禁用，无 WS/周期 sync。
- Main固定服务ID映射健康URL，Preload只窄IPC/窗口控制，不接受renderer任意URL。校验可信frame/参数、不跟随重定向、读取大小有界；Node隔离/sandbox/CSP/导航/新窗/权限拒绝。开发/打包用同一IPC路径，不依赖Viteproxy，产物无秘密。
- 默认/检查中/正常/degraded/不可用状态明确，每服务一次请求，不建聚合平台。按桌面合同960×640/1280×800/1440×900验证微信式原创现代三栏、窗口/键盘/焦点/reduced motion/文本≥4.5:1；390只renderer开发检查，不承诺原生窗口390。无fake会话/消息/账号，未实现控件明确不可用。

## 4. 测试矩阵与预算

| 编号 | 场景/层次 | 具体执行与断言 | 最低计划预算 |
|---|---|---|---|
| K01 | 构建/静态边界 | Rust build/fmt/clippy；Web typecheck/build/lint；无业务跨库实体/循环依赖/空通用引擎 | 所有目标，1轮全量；修复后重跑受影响项 |
| K02 | 测试注册/失败基线 | 测试列表包含配置、health、依赖故障、退出和Web状态；未完成实现/不符合规则的fixture保持真实断言应非零，实现后按同一断言及不同fixture复验，不改断言求绿 | 每类至少1个真实可执行入口，无0测试/skip求绿 |
| K03 | 配置错误/脱敏 | 缺必需项/非法配置/必需依赖错误凭据：非零启动退出；可降级依赖错误凭据：不阻断启动，明确degraded/失败检查且脱敏，不将进程退出码与HTTP状态混写 | 每类至少3个不同合法/非法fixture |
| K04 | 正常 live/ready | 实际启动三服务，用HTTP逐端点调用；live无依赖查询，ready真实检查且一次操作 | 每服务、每live/ready端点，在1/5/10持续工作者档各≥20正式调用 |
| K05 | 依赖失联 | 分别停PG/Redis/NATS；live200、必需项失败ready503，可降级项失败200/degraded且检查失败，未依赖服务不误报失败 | 每种必需/可降级项失联至少10次ready调用，2轮恢复 |
| K06 | 错凭据/超时/noRetry | 真实错误凭据/可控不可达地址，次数证据证明一次应用探测；ready在固定deadline内按必需/可降级矩阵返回503或200/degraded，失败检查不伪装正常 | 每依赖类型≥3fixture，拒绝/超时各至少10次 |
| K07 | PG角色/资源 | runtime角色验证current_database/current_user；越库连接拒绝，池不超max；取消/错误后连接归还 | 各业务库正/负至少10次，池饱和1/5/10档 |
| K08 | Redis/Core/JetStream烟测 | fixture PING/TTL键、Core专属subject收发、JS publish ack/durable消费与本地重启后保留 | 各功能≥20次正式尝试；JS持久恢复2轮 |
| K09 | 启停/优雅退出 | 真实Ctrl+C或适用环境SIGTERM；停止接入、排空/关闭、端口释放、无遗留任务 | 3轮启动/退出；每轮至少含在途健康请求 |
| K10 | 桌面真实状态/无假业务 | 真实Electron目标服务IPC检查、健康/degraded/503/不可达，网络一次；非法ID/URL/来源/重定向/超大响应拒绝；无fake业务 | 五状态×960/1280/1440，关键操作各3轮；HTTPfixture仅桌面合同，真实Rust另验 |
| K11 | 桌面可访问性与窗口 | 背景对比度、键盘/焦点、窗口拖动/min/max/close、无溢出、Node不可见、CSP/导航拒绝、生命周期 | 三桌面尺寸、D01–D05全Surface；renderer390开发另记 |
| K12 | 持续运行/资源回落 | 真实服务+依赖运行，观察CPU/RSS/pool/请求数/指标；取消与故障后没有持续增长/残留任务 | ≥10分钟观察；1/5/10工作者档记录样本/分位/错误，测试前后至少5次资源取样 |
| K13 | 文档/独立验收 | README命令真实可执行、版本/fixture/退出码完整；新的独立执行者复查终态 | 全Requirement/Scenario映射，所有必需失败/blocked单列 |
| K14 | Windows打包/离线启动 | 构建unpacked/portable预览，无Viteserver加载，窗口和后端不可用真实反馈，记录Electron/包/哈希，未签名不称发布 | 两产物构建/启动，packaged真实Electron smoke；不安装自启动/正式签名 |

健康入口不是公开业务接口，以上≥20是本专项重复检查预算；不能据此声称核心接口已验收。后续公开业务≥20、核心≥100功能与每1/5/10档≥1000有效性能样本为阶段规划起点，仍遵循 [项目标准](acceptance-standard.md) 在对应 change 冻结数据/时长/场景，不靠次数证明容量。

所有正式失败/超时/取消/重试保留在分母；预热/setup/fixture不计。报告各端点/场景/档成功率、预期符合率、P50/P95/P99、吞吐、错误、CPU/RSS、连接与恢复。低样本分位只作该窗口观察，不冒充生产容量。

### 4.1 规格到用例映射

| Requirement | 两个Scenario的验证落点 |
|---|---|
| 固定入口重现构建与验证 | 新环境重现K01/K02/K13；工具/依赖缺失K03及blocked证据 |
| 健康区分live/ready | 正常一次K04；失联/恢复与可降级K05/K06 |
| 服务隔离与秘密保护 | 配置/凭据K03/K06；越库/池与角色K07 |
| 真实隔离依赖夹具 | 基础功能/持久重启K08；fixture边界K03/K08/K13 |
| 生命周期与资源受控 | 真实在途退出K09；连续/取消回落K07/K12 |
| Electron真实技术状态/权限/包装 | 真实IPC与状态K10、桌面尺寸/安全/窗口K11、本地打包启动K14 |
| 阶段与独立证据真实 | 独立结论K13；无假业务接口/页面K01/K10/K13 |

## 5. 实施后注册的命令入口

以下是计划命令，当前目标工程不存在，不声称现在可运行。实施者在新目录 README/package scripts 注册并核对实际版本后执行：

```text
docker compose -p <fixture-project> -f syncwave-rust/deploy/compose/docker-compose.dev.yml config
docker compose -p <fixture-project> -f syncwave-rust/deploy/compose/docker-compose.dev.yml up -d
cargo build --manifest-path syncwave-rust/Cargo.toml --workspace --locked
cargo fmt --manifest-path syncwave-rust/Cargo.toml --all -- --check
cargo clippy --manifest-path syncwave-rust/Cargo.toml --workspace --all-targets -- -D warnings
cargo test --manifest-path syncwave-rust/Cargo.toml --workspace --locked -- --list
cargo test --manifest-path syncwave-rust/Cargo.toml --workspace --locked
pnpm --dir syncwave-web install --frozen-lockfile
pnpm --dir syncwave-web typecheck
pnpm --dir syncwave-web lint
pnpm --dir syncwave-web test
pnpm --dir syncwave-web build
pnpm --dir syncwave-web test:e2e
pnpm --dir syncwave-web pack:dir
pnpm --dir syncwave-web pack:win
openspec validate p1-project-skeleton --strict
```

首次初始化生成锁文件之后才执行 frozen/locked 复验。测试分类目录必须有真正被Cargo发现的顶层入口/注册；全mock或依赖不可用时skip不算真实集成通过。

健康/依赖/资源/真实Electron脚本参数记录在当前README/证据，K09信号不可执行则blocked、不强杀冒充。K10 fixture不可替代真实Rust健康，K14preview不冒领正式签名/多平台/自动更新。

## 6. Fixture 与证据

每attempt独立project/测试stream/Redis前缀与database，清理只针对明确核对的本次夹具，不执行无范围 `down -v`、不删除其他卷/业务数据、不停止遗留服务。测试管理员凭据仅夹具使用，服务无跨库管理员访问。

证据建议目录：`docs/engineering/evidence/p1-project-skeleton/<attempt>/`，当前不创建空证据或passed报告。至少记录：

- revision、已跟踪diff与未跟踪文件哈希清单，环境/工具/镜像版本、操作系统与时间窗口；HEAD不能单独代表未提交工程版本。
- 冻结合同/本计划版本、fixture/端口/凭据来源（脱敏）、命令、退出码和关键原始输出。
- K01–K13到spec Requirement/Scenario覆盖、所有尝试分母、HTTP状态/次数/独立依赖终态。
- browser截图/状态/网络/焦点/对比度证据，资源样本与故障前后恢复。
- 独立验收者、结论和不适用/未测/blocked项。

## 7. 退出条件与下一阶段

S1 passed：K01–K14构建/真实依赖/健康/隔离/资源/退出/Electron桌面与包装均有效，独立验收无必需failed/blocked；桌面通过不抵消Rust未测，preview不等于生产IM。

S1 failed：已证实假ready、重复探测/无界资源、秘密泄露、跨库runtime权限、假业务接口/界面、关键注册测试未执行或行为不符。

S1 blocked：缺工具链、容器后端、真实依赖、授权、信号/浏览器环境或必需证据；如实保留，不用SQLite/mock替代。

S1通过后进入S2 Identity变更，先冻结身份/会话/票据合同与对应验收计划；本change不自动展开全部P1。通过不授权提交、合并、发布或归档；S1只是技术地基，不是生产IM、消息容量或灾备验证。
