# DevSphere 前端

Dev-Sphere IM 前端 是一个面向现代实时通信场景打造的轻量级即时聊天 Web 客户端，采用 Vue3 + Vite + TypeScript 实现，提供流畅的消息发送体验与多端一致的消息同步能力。项目内置私聊、群聊、消息状态展示、重发机制、本地消息队列、WebSocket 长连管理等核心能力，并对接后端的 Redis Stream + MySQL 可靠消息系统，实现类似企业级 IM 的交互体验。代码结构清晰、组件划分合理，适合作为即时通讯学习参考、企业项目脚手架或个人聊天应用的前端基础工程。

## 项目结构概览

- **基础配置**:
  - `index.html`: 项目的主 HTML 文件。
  - `package.json`: 包含项目的元数据和依赖项。
  - `vite.config.ts`: Vite 的配置文件。
  - `tsconfig.json`: TypeScript 的配置文件。
  - `.gitignore`: 指定 Git 忽略的文件和目录。

- **源代码**:
  - `src/main.ts`: 项目的入口文件。
  - `src/App.vue`: 根组件。
  - `src/router/index.ts`: 路由配置。
  - `src/style.css`: 全局样式文件。
  - `src/assets/`: 静态资源文件。
  - `src/components/`: Vue 组件。
  - `src/views/`: 页面视图组件。
  - `src/services/`: 服务层，处理网络请求和业务逻辑。
  - `src/stores/`: 状态管理模块。
  - `src/utils/`: 工具类函数。

## 核心功能

- **用户认证**: 登录和注册功能。
- **聊天功能**: 支持一对一聊天、群组聊天、添加好友、创建群组等功能。
- **WebSocket 通信**: 使用 `WebSocketService` 处理实时通信。
- **通知系统**: 提供通知功能。
- **响应式设计**: 使用 Tailwind CSS 实现响应式布局。

## 环境要求

- Node.js：本机验证使用 `v24.15.0`（需满足 Vite 7 / electron-vite 6：`^20.19.0 || >=22.12.0`）
- npm：本机验证使用 `11.12.1`
- 包管理：npm + `package-lock.json`（不要改用 yarn/pnpm）

## 如何运行项目

1. **安装依赖**:
   ```bash
   npm ci
   ```
   如 Electron 二进制未下载成功（国内网络常见），可设置镜像后重装：
   ```powershell
   $env:ELECTRON_MIRROR="https://npmmirror.com/mirrors/electron/"
   $env:ELECTRON_BUILDER_BINARIES_MIRROR="https://npmmirror.com/mirrors/electron-builder-binaries/"
   node node_modules/electron/install.js
   ```

2. **启动原 Web 开发服务器**:
   ```bash
   npm run dev
   ```

3. **构建原 Web 生产版本**:
   ```bash
   npm run build
   ```

### 桌面端（阶段 A：外壳与基础契约）

桌面端使用独立入口 `desktop.html` → `src/main.desktop.ts`，**不**走原 `main.ts` / `App.vue` / `router/index.ts`。  
原 Web 的 `src/layouts/MainLayout.vue` 保留不动；桌面外壳为 `src/layouts/DesktopMainLayout.vue`。

| 命令 | 作用 |
| --- | --- |
| `npm run dev:desktop` | Electron 开发（main + preload + renderer） |
| `npm run dev:desktop-preview` | 同一套桌面 UI 的浏览器预览（端口 5175，默认 Fixture） |
| `npm run typecheck:desktop` | 检查 renderer / shared / main / preload / 桌面配置 |
| `npm run build:desktop` | 类型检查 + Electron 三端构建 → `out/` |
| `npm run build:desktop-preview` | 桌面 UI 浏览器构建 → `dist-desktop/` |
| `npm run preview:desktop` | 预览 `dist-desktop/`（端口 4175） |
| `npm run test:desktop` | 阶段 A 单元测试（vitest） |
| `npm run dist:win` | 构建并打包 Windows 安装包 → `release/`（需额外验证） |

开发加载：Electron 开发模式由 electron-vite 注入 `ELECTRON_RENDERER_URL`，主进程再打开 `/desktop.html`。  
生产加载：主进程加载 `out/renderer/desktop.html`，preload 为沙箱兼容的 `out/preload/index.cjs`。
