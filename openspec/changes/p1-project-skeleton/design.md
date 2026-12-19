# Design

## Context

参考 [proposal](proposal.md) 与 [P1总执行计划](../../../docs/refactor/p1-execution-plan.md)。已有基础规划 change 完成的是文档，不是代码；当前无 `syncwave-rust/`/`syncwave-web/` 工程。PATH可见Node/pnpm但未发现cargo/rustc/docker，真实实施前需解决工具/容器先决条件，本次只规划不安装。

本change是总计划S0/S1。规划已呈现，用户现已明确授权执行并新增Electron桌面方向；按本次请求实施当前切片，不展开后续业务。桌面具体Surface/安全/布局以 [Design Freeze v1](../../../docs/engineering/desktop-ui-design-contract.md) 为准。

## Goals / Non-Goals

**Goals:** 固定工具/依赖与验证入口；建立三服务技术启动、可观测健康与受控生命周期；使用真实本地PG/Redis/NATS隔离夹具；React单SPA公共壳有真实状态；专项验收可独立执行。

**Non-Goals:** 本阶段无注册/登录/房间/消息/成员/已读/WS业务/Outbox/Router Worker/同步，无假业务接口和假聊天页面；无Files/Notifications/Social空服务、业务迁移、生产部署、HA/容量承诺或遗留切换。不预建通用retry/sync/幂等/补偿/事务引擎、第二store、每Service Interface/Impl。

## Decisions

### 1. 在当前分支新增两个工程，不搬遗留目录

目标新增 `syncwave-rust/` 与 `syncwave-web/`；现有 Java/Vue 保留，根仓库不改名、不切分支。新目录自身忽略构建产物/秘密，必要README标清真实阶段和命令。

建议结构（尚未创建）：

```text
syncwave-rust/
  Cargo.toml / Cargo.lock / rust-toolchain.toml / README.md
  crates/platform/        # 真实共用配置、日志、错误/health辅助
  crates/testkit/         # 真实环境/HTTP/进程夹具，必要时才建
  services/identity/      # server技术入口，PG/Redis客户端
  services/collaboration/# server技术入口，PG/NATS客户端
  services/realtime/     # gateway技术入口，无业务数据库
  deploy/compose/docker-compose.dev.yml
  deploy/config/          # 非秘密配置示例与服务依赖声明
syncwave-web/
  package.json / pnpm-lock.yaml / README.md
  electron/              # Main/Preload及窄IPC，独立构建
  src/app/               # Router、providers、基础状态页
  src/shared/api/        # 技术状态一次HTTP读取
  src/shared/ui/         # 当前shell必要组件/token
  tests/                 # 注册的单元/浏览器测试
```

`contracts/clients` 在真实业务DTO/内部调用出现时才创建；Outbox/Router bin在S4出现，不生成空进程。domain/application/adapters只为真实职责分文件，不机械建空目录。统一workspace不意味着服务必须同步发布。

**理由**：可运行技术入口是基础设施职责，不是伪业务；不预建没有消费者的接口/抽象。**替代**：一次生成六套空服务或泛化框架没有当前收益。

### 2. 工具与依赖以可重现为准

S0定位/配置已有工具或在具体授权后安装：Rust/Cargo、Node/pnpm、Docker Linux后端/Compose。固定经本项目验证的精确Rust工具链和镜像版本/摘要、锁文件和许可；PATH缺失不当作安装证明。Node `v24.24.0`/pnpm `10.10.0`是当前观测，不等于所有依赖兼容已验证。

开发端口候选：17001/17002/17003、Web5173，PG15432、Redis16379、NATS14222；使用显式配置并检查冲突，不停止已有进程“腾端口”。初次依赖解析生成锁后再执行locked/frozen复验，不用latest。

**理由**：真实编译/依赖失败不应隐藏在mock绿色结果后。**替代**：若另一隔离环境等价，明确版本/真实连接/故障控制入口，不自动替换成内存或SQLite。

### 3. 配置、客户端和健康合同保持小而明确

每服务直接加载验证配置，初始化真实共享客户端和有界池，再装配HTTP。必需连接初始一次失败时非零安全退出；有效启动后依赖失联用ready状态反映，live不依赖外部。

入口：`GET /health/live`、`GET /health/ready`、`GET /metrics`。开发仅loopback/受控测试网络。live返回200并不探测；ready每项一次探测，必需失败503，可降级失败200但标degraded。建议响应 `{service,status,checks,request_id}`，checks只含脱敏状态。统一格式由契约测试固定，不建通用监控平台。

依赖矩阵：Identity PG必需/Redis诊断可降级；Collaboration PG必需/NATS可降级；Realtime技术基线Redis/NATS必需、无PG。正常PG SELECT与Redis PING、受限JetStream可用性请求均无业务写入/stream创建；runtime不用测试管理员账号。

技术预算固定：每依赖探测1秒，总ready2秒，PG每业务服务pool max5，退出5秒。测试使用记录值，不能失败后放宽。它们是开发生命周期边界，不是生产延迟SLO。配置/健康错误明确返回，不包自动应用重试；客户端连接池/传输恢复有owner和结束条件，不重复执行请求业务。

S4/S5启用真实功能时重新按角色验证降级：NATS/Redis故障不得阻断可工作的HTTP消息本地提交与数据库同步。S1技术ready不是所有未来路由的唯一准入，不预建能力健康引擎。

### 4. Compose和fixture只管理自己的开发资源

PG为Identity/Collaboration建立独立database/runtime role，管理员只做fixture初始化；不创建无业务意义的迁移。禁止runtime跨库CONNECT/管理员能力；Realtime没有业务PG凭据。Redis/NATS开发凭据有声明权限，生产细则后续冻结，不冒领完整安全验证。

fixture专属project/database/Redis前缀/Core subject/JS stream用于烟测与重启验证；健康检查不创建stream/consumer。NATS使用持久卷，测试确认PubAck、durable消费、本地重启保留；不因此宣称HA。只清理核对过的fixture资源，不无范围down -v、不触碰生产/遗留数据。

**理由**：基础真连接与隔离即可为后续提供可信环境。**替代**：mock烟测、共享生产数据或管理员runtime不能证明目标结果。

### 5. Electron桌面公共壳与最小UI合同

Electron Main管理窗口和固定ID健康请求，Preload仅暴露窗口控制/app info/checkHealth，不提供Node/fs/shell/任意URL。contextIsolation/sandbox/webSecurity启用、nodeIntegration关闭，验证可信主frame和参数，限制导航/新窗口/权限，CSP无任意脚本或unsafe-eval。开发/打包走同一窄IPC，packaged加载本地产物无需Vite proxy。

React单SPA仍为feature-first，保留现有Tailwind/shadcn主体系。微信式三栏只做真实空态和技术状态，不填fake头像/消息。初始1280×800、最小960×640，验证960/1280/1440桌面尺寸，390只作renderer开发检查。正文/禁用文字≥4.5:1，键盘/焦点/窗口控制/reduced motion可测。每服务用户检查一次HTTP，无retry/WS/sync，明确degraded/不可用。

Windows先构建unpacked/portable开发预览包，正式签名、自动更新、多OS、托盘/自启动和文件权限不在S1。Node/Electron是桌面包装基础设施，不改变Rust业务owner；后续auth/chat复用同一Reactrenderer。

### 6. 测试注册、命令和证据也是地基

Cargo顶层tests/显式注册必须能列出全部核心场景；配置/health/依赖故障/生命周期按单元、真实集成、契约与浏览器层验证，不默认skip。先保留真实规则断言与未实现/错误fixture下的非零失败基线，再正确实现并以不同fixture复验，不修改断言求绿。

README/package scripts注册构建/fmt/clippy/typecheck/lint/test/build/E2E命令；候选命令见 [专项验收计划](../../../docs/engineering/p1-skeleton-acceptance-plan.md)，当前不声称能执行。依赖缺失应blocked，不空跑通过。

专项K01–K13覆盖构建、角色、正常health一次、依赖故障/超时、JS/Core/Redis、真实信号退出、Web状态与资源。live/ready每服务每端点每1/5/10档≥20调用，故障/拒绝预算按计划；≥10分钟资源观察只证明该窗口，不称生产容量。后续业务预算仍按项目标准，不拿health预算替代核心100/1000级规划。

证据绑定revision/未跟踪哈希、环境/fixture、命令/退出、原始状态/网络次数/资源/时间窗口；未参与实现的新agent独立签passed/failed/blocked。自测不替代独立验收，所有失败/blocked单列。

## Risks / Trade-offs

- **[工具/容器不可用]** → S0明确先决，获授权后定位/配置；缺环境标blocked，不用mock替代真实集成。
- **[技术骨架被误当业务完成]** → 路由/页面只health状态，无假登录/聊天/同步；报告明确S1不是完整P1/生产IM。
- **[依赖健康绑死未来恢复]** → 当前依赖分必需/可降级，后续按真实角色验证，MQ不可用不成为消息本地事务前置。
- **[测试未注册或只有构建绿]** → `--list`与故意失败基线，真实依赖和浏览器单列证据。
- **[端口/卷/秘密污染遗留]** → fixture独立命名/最小凭据、无生产数据、无范围删除禁止，配置和日志脱敏。
- **[代码抽象膨胀]** → 少量真实共用platform/夹具，不空contracts/clients、不通用retry/sync框架。

## Migration Plan

无数据迁移或生产切换。未来Apply仅新增本阶段目标目录/开发环境，保留用户已有修改；停止只针对自己的进程/fixture，不回滚别人的文件。S1独立通过后，S2身份与后续能力分别经规格/计划/授权实施。G3安全/备份恢复/HA/SLO/回滚必须先于生产切换，本change不包含这些操作。

## Open Questions

实际Rust/依赖精确版本与可用容器后端在S0按兼容/许可选择并记录，不改变本change的技术骨架范围；真实信号/浏览器环境缺失不能补假证据。后续私聊/未读、token/撤销、消息schema/保留/校准等产品或业务决定属于S2–S7对应change，不提前塞进当前骨架；影响对应实现的决定须先解决再Apply。
