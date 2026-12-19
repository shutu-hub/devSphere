# Tasks

以下为用户已明确授权执行的S0/S1清单，并包含本次Electron桌面要求；未完成项保持未勾选，对应 [专项计划](../../../docs/engineering/p1-skeleton-acceptance-plan.md) 与 [桌面UI合同](../../../docs/engineering/desktop-ui-design-contract.md)。S2–S7不计当前门禁。

## 1. S0 工具、当前合同和隔离入口

- [x] 1.1 核对现有Rust/Cargo、Node/pnpm、Docker/Compose后端及端口，定位PATH缺口；只有具体授权后安装/配置缺失工具，固定兼容工具与镜像版本/许可；验证：实际版本/daemon/依赖可用性输出与先决清单，无授权或环境缺失记录blocked（K01/K03）。
- [x] 1.2 审查并冻结本 change 健康必需/可降级矩阵、1秒探测/2秒ready/5秒退出/pool5技术预算、脱敏schema和fixture/证据目录；验证：spec/design/验收计划一致，无后续业务规则冒入（K03/K04/K05/K13）。
- [x] 1.3 固定桌面960×640/1280×800/1440×900公共壳Surface/状态合同（renderer 390仅开发检查）、真实shadcn组件与测试注册/命令清单；验证：UI只技术状态/真实空态、每次主动检查一次HTTP，无假登录/聊天或隐式retry/sync（K02/K10/K11）。

## 2. S1 Rust技术骨架

- [x] 2.1 新增syncwave-rust workspace、锁文件/工具链、只含真实共用配置/日志/错误的platform及必要夹具；验证：build/fmt/clippy通过，无无职责contracts/clients/InterfaceImpl/通用引擎，遗留目录不改（K01）。
- [x] 2.2 建立各服务独立配置/启动装配与非秘密示例，必需启动连接一次失败则非零退出，可降级项明确degraded；验证：缺字段/非法URL/凭据与启动策略，日志无秘密、不无限重试（K03/K06）。
- [x] 2.3 创建Identity、Collaboration、Realtime三个真实技术HTTP入口的live/ready/metrics；验证：live不探测，ready真实一次并按矩阵200/503/degraded，Realtime无业务DB/迁移，未实现业务路由不返回假成功（K04/K05/K06）。
- [x] 2.4 限制共享客户端/PG池和探测期限，实现Ctrl+C/适用环境SIGTERM优雅退出、取消在途与关闭端口；验证：预算内退出、资源回落，强杀不冒充passed（K07/K09/K12）。
- [x] 2.5 注册配置、health、依赖故障、退出的顶层Cargo测试/必要testkit；验证：--list可见必需测试，规则失败基线非零，恢复后单元/契约及真实集成按清单执行，禁止skip求绿（K02/K13）。

## 3. S1真实依赖与最小隔离

- [x] 3.1 建立开发Compose PG/Redis/NATS及JetStream持久卷，版本与凭据受控，端口/fixture project独立；验证：compose config有效，真实启动/网络/存储可用，不使用生产数据或无范围清卷（K03/K08）。
- [x] 3.2 为Identity/Collaboration配置各自database/runtime role和fixture初始化账号，Realtime无PG凭据；验证：runtime正向metadata与越库/管理员拒绝、错误凭据脱敏、池边界（K06/K07）。
- [x] 3.3 实现真实依赖探针与fixture烟测，Redis PING/TTL、Core专属收发、JS持久发布/消费/本地重启；验证：K08预算和恢复终态，ready不创建stream/consumer或业务写入，无应用级通用重试（K04/K06/K08）。

## 4. S1 Electron React桌面公共壳

- [x] 4.1 创建Electron Main/Preload与TS/Vite/React单SPA、锁文件及必要组件/构建测试；验证：typecheck/lint/test/build通过，安全选项/最小IPC，无第二UI/store或假业务（K01/K02）。
- [x] 4.2 实现微信式原创现代桌面三栏/真实空态/技术状态，经固定ID IPC一次HTTP检查，明确loading/degraded/不可用；验证：可信发送者/参数/URL边界、无retry/WS/sync、秘密不入renderer（K10/D01–D05）。
- [x] 4.3 在真实Electron验证窗口控制/设置/布局/状态/退出；验证：960×640/1280×800/1440×900、对比度≥4.5:1、键盘/焦点/无溢出/reduced motion、Node不可见/导航拒绝和截图证据（K11）。
- [x] 4.4 构建Windows unpacked与portable开发预览包并离线启动；验证：无Viteserver可加载、本地窗口和错误状态正确，记录产物哈希；未签名明确、不引入自启动/自动更新/系统安装（K14）。

## 5. S1完整验收与阶段交付

- [x] 5.1 按K01–K08执行构建/注册/配置/真实依赖与正常和失败健康调用；验证：每服务live/ready每1/5/10档≥20正式尝试、故障/拒绝/烟测预算及所有失败分母，不只报告2xx或最终成功。
- [x] 5.2 按K09–K12执行3轮实际信号退出、Web状态/可访问性、至少10分钟资源窗口；验证：端口/任务释放与配置上限、资源前后样本和恢复，不能把本地重启称HA或生产容量。
- [x] 5.3 完成各服务/Web README中的实际构建/测试/运行/fixture清理命令，整理revision/未提交哈希/环境/fixture/退出/原始断言证据；验证：独立环境照文档可执行，K01–K13映射完整，未测项明确（K13）。
- [x] 5.4 启动未参与实现的新独立Agent复验当前版本与范围，修复failed并重跑受影响证据；验证：独立passed/failed/blocked报告无必需失败/阻塞才退出S1，结论不授权提交/发布/归档，不声称完整P1/生产IM。

完成本change后，S2身份和其余阶段另行编制/冻结对应change与验收计划，并等待明确授权；路线与依赖见 [总执行计划](../../../docs/refactor/p1-execution-plan.md)。
