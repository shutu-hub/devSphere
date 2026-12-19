# Spec Delta

## Purpose

定义同频 P1 第一阶段可验证的技术工程地基：可重现构建、真实依赖与服务健康、隔离配置和受控生命周期、公共前端壳及独立证据。它不提供身份或消息业务，不以空服务、mock依赖或文档存在冒充核心聊天和生产可用。

## ADDED Requirements

### Requirement: 工程骨架可以按固定入口重现构建与验证

工程 SHALL 提供明确工具/依赖版本、锁文件、构建/测试/运行说明和可执行验证入口。验证 MUST 能发现真实注册的测试，不得以零测试、跳过必需集成或只构建成功替代本阶段验收。

#### Scenario: 新环境按文档重现构建

- **WHEN** 开发者在满足声明工具链的隔离环境按README执行
- **THEN** Rust与Web SHALL 完成约定构建/lint/typecheck，测试列表 SHALL 包含本阶段必需场景，失败 SHALL 返回非零退出并有明确诊断

#### Scenario: 工具或真实依赖不可用

- **WHEN** 工具链、容器后端或必需依赖无法使用
- **THEN** 实际执行结论 SHALL 为对应blocked，MUST NOT 用mock、skip或空成功结果冒充真实构建/集成通过

### Requirement: 健康状态真实区分进程存活和依赖就绪

服务 SHALL 提供独立live、ready和基础指标入口。live MUST 不依赖外部服务；ready SHALL 对声明的必需依赖使用真实客户端并在有界deadline内返回200或503。单次探测 MUST NOT 隐式应用级重试、写业务数据、生成任务或触发同步。

声明为可降级的依赖失败 SHALL 明确显示该项不可用/degraded，MUST NOT 假装全部正常，也不得被当作未依赖入口的硬前置。

#### Scenario: 正常健康检查一次完成

- **WHEN** 已启动服务及其必需依赖健康，调用技术健康入口
- **THEN** live/ready SHALL 返回200，ready每项依赖应用探测 SHALL 最多一次，响应与指标 SHALL 可关联且不宣称未实现业务可用

#### Scenario: 运行中依赖失联及恢复

- **WHEN** 必需依赖在服务正常启动后失联、超时或恢复
- **THEN** 进程仍存活时live SHALL 保持200，受影响ready SHALL 有界返回503并在真实依赖恢复后返回200；不相关服务 MUST NOT 因未依赖组件失联错误降级

### Requirement: 配置与依赖访问按服务隔离且不泄露秘密

runtime配置 SHALL 验证必需字段、使用受控凭据与共享有界客户端；Identity和Collaboration SHALL 仅使用其声明database/role，Realtime MUST NOT 拥有业务数据库或迁移。管理员凭据 MUST 不进入runtime，响应/日志/指标/前端构建 MUST NOT 泄露秘密。

#### Scenario: 缺失配置和错误凭据

- **WHEN** 必需配置缺失/非法，或依赖凭据错误
- **THEN** 启动或探测 SHALL 明确失败，不得假ready；诊断 MUST 脱敏，错误和探测 MUST 遵守声明时限与资源边界

#### Scenario: 服务角色越库访问被拒绝

- **WHEN** 某业务服务runtime角色尝试连接另一服务的数据库或使用管理员能力
- **THEN** 隔离配置 SHALL 拒绝越权，正常连接 SHALL 可验证目标角色与database，Realtime SHALL 不创建业务库/Inbox/Outbox

### Requirement: 本地依赖与验证夹具可隔离复现

工程 SHALL 提供真实PostgreSQL、Redis、Core NATS/JetStream开发依赖和隔离夹具，声明版本、持久存储、权限与访问边界。测试 SHALL 能证明基础连接/拒绝、瞬时收发与持久发布消费/本地重启恢复；健康入口 MUST NOT 为证明依赖可用而创建业务stream/consumer或发布业务事件。

#### Scenario: 依赖基础功能真实验证

- **WHEN** 隔离夹具执行PG只读连接、Redis功能、Core收发及JetStream持久烟测
- **THEN** SHALL 有真实客户端结果和重启前后持久终态证据，MUST NOT 用内存替身证明依赖语义

#### Scenario: 测试夹具不污染遗留环境

- **WHEN** 创建、重跑或清理本次夹具
- **THEN** 操作 SHALL 仅作用于已核对的测试project/数据库/前缀/stream/存储，MUST NOT 删除他人卷、生产数据或停止遗留服务

### Requirement: 服务生命周期与资源可以受控结束

服务 SHALL 在启动、依赖故障、取消和退出时限制池、任务、探测与等待预算，提供真实优雅退出路径。失败 MUST NOT 导致无限重试或资源积压；退出 SHALL 释放端口/客户端/任务，不得用强杀冒充优雅退出。

#### Scenario: 在途请求与退出

- **WHEN** 服务收到支持环境的真实退出信号且存在在途健康请求
- **THEN** 服务 SHALL 停止接入并在声明预算内排空或明确取消，正常退出并释放资源；无法执行真实信号验证的环境 SHALL 保留对应blocked

#### Scenario: 连续运行与故障取消后资源回落

- **WHEN** 在声明观察窗口执行1/5/10工作者健康检查和故障/取消
- **THEN** 池/任务 SHALL 不超过配置边界，结束后无持续增长或残留资源，报告 SHALL 记录实际资源与恢复，不承诺未测生产容量

### Requirement: Electron桌面公共壳呈现真实状态且隔离渲染权限

桌面应用 SHALL 用Electron承载单React SPA，提供微信式三栏的原创现代公共壳、真实空态及技术状态，主动检查一次请求并明确失败。MUST NOT 填假会话/消息、假登录或隐式WS/同步/重试链；文字、键盘、焦点、窗口控制和reduced motion SHALL 满足桌面合同。

渲染层 MUST 不具备Node/任意文件/命令执行权限；Preload SHALL 仅暴露经发送者/参数验证的最小窗口/元信息/固定ID健康操作。任意URL、重定向越界、导航、新窗口和未声明权限 MUST 被拒绝，健康响应/并发 SHALL 有界，打包应用 SHALL 加载本地产物并不依赖开发server。

#### Scenario: 用户检查服务状态

- **WHEN** 用户主动检查健康、503或不可达的服务
- **THEN** Web SHALL 展示真实对应状态，每操作 SHALL 一次请求，不把失败当空成功，不额外执行业务/WS/sync

#### Scenario: 两视口和键盘操作

- **WHEN** 在960×640/1280×800/1440×900桌面尺寸与键盘操作公共壳的声明状态
- **THEN** 可读文字对比度 SHALL 至少4.5:1，有效焦点/操作可达且无整页溢出，页面不得假称聊天业务已实现

#### Scenario: 桌面IPC与页面权限受控

- **WHEN** 渲染层/非可信frame请求非法服务ID、任意URL/窗口动作或打开任意页面
- **THEN** 桌面 SHALL 拒绝未授权操作，不泄露Node/fs/shell/原始IPC，正常主窗口合法操作仍可完成

#### Scenario: Windows桌面打包与离线壳启动

- **WHEN** 构建Windows开发预览包并在无Vite开发server时启动
- **THEN** 应用 SHALL 正常显示本地桌面壳、真实窗口控制和明确后端不可用状态，MUST NOT 伪称代码签名/自动更新/完整聊天或生产验收通过

### Requirement: 阶段范围和独立验收证据保持真实

工程阶段 SHALL 保留必要README、版本/fixture/命令/退出码/观察证据和未参与实现者的独立验收。第一阶段 MUST NOT 提前实现业务API、Worker或后续空服务，不修改遗留写入口；passed/failed/blocked SHALL 仅描述被测范围，不授权提交/发布/归档。

#### Scenario: 骨架验收完成

- **WHEN** 独立执行者检查构建、真实健康依赖、隔离、退出、公共壳与专项证据
- **THEN** SHALL 逐必需项给passed/failed/blocked，失败和阻塞不能被其他通过项抵消；结论不得扩展为身份/消息/生产IM已验收

#### Scenario: 后续业务尚未进入范围

- **WHEN** 骨架路由被请求注册/房间/消息/同步等尚未实现业务，或开发者查看后续路线
- **THEN** SHALL 明确未提供该业务，MUST NOT 返回假成功或创建假Worker/空业务表；后续阶段 SHALL 通过自己的合同与明确授权进入
