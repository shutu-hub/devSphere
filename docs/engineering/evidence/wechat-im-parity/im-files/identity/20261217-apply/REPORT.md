# im-files / Identity Files caller 实现自测证据

- 日期：2026-12-17（UTC 06:17–06:33，Asia/Shanghai 14:17–14:33）
- 范围：仅 `syncwave-rust/services/identity/**`（任务组 2.1）与本节自测。未修改 OpenSpec/tasks/docs、其他服务、platform/部署/根 Cargo；未提交/推送/归档/部署；本人未重启/停止/重建任何现有容器。live `syncwave-s1-identity-app` 由 **lead** 在协调窗口重建（06:32:26Z 启动，含 `SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN`，`http_started`，health 200）。
- 结论：实现、真实 PG/Redis 自测与 **live Files-caller 验证全部通过**（实现者自测，非独立验收）。live 验证 23/23 检查通过，测试用户已清理（残留 0），全程未重启/停止容器；Files 服务→Identity 真实联调仍由 impl-files 在其窗口验证。
- Revision：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（branch `refactor`；本工作区 `syncwave-rust/` 与证据目录为未跟踪状态，以下 SHA-256 绑定实际文件内容）：
  - `services/identity/src/config.rs` = `be9699796ae727157316848a04d7b02f75c048559c3ad171c8e890e4fd6d250d`
  - `services/identity/src/http.rs` = `583a8331527425ec6ffae4f81c5f747f23d5dcd70515dafc66f29122830af7ba`
  - `services/identity/tests/auth_integration.rs` = `16a82cce700f3ea929e87d272f5087bf224cf392046854fddc18f403a549479f`
  - `services/identity/README.md` = `9d9029f2ec01a69665b720993d0a76e5715537af5185c55e1c69130f6ce58b08`
- 环境：WSL Ubuntu-22.04，Docker 29.8.1，项目 compose 网络 `syncwave-s1-20261215_default`，固定 Rust 镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`，真实项目 PostgreSQL/Redis（`syncwave-s1-20261215-postgres-1`/`-redis-1`）。采样时 9 个项目容器均 Up，live `identity` `/health/ready` 返回 `status=ok`（`logs/final-state.log`）。

## 改动

1. `src/config.rs`
   - `ServiceTokens` 新增 `files: String`；Identity 启动必填 `SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN`。
   - 加载校验：非空、长度 32–256、全部可见 ASCII、与 `SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN`/`SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN` 两两不同；缺失返回 `config_missing_service_token`、非法返回 `config_invalid_service_token`、重复返回 `config_duplicate_service_tokens`；错误只含固定 code，不含 token 值。
   - 单测覆盖 Files token 缺失/空/短/超长/含空白、与另两个 token 重复、合法配置及“错误不含秘密值”。
2. `src/http.rs`
   - `ServiceCaller` 新增 `Files`；`resolve_caller` 用 `security::constant_time_eq` 识别 Files token（与现有两个 caller 同样模式）。
   - Files caller 仅加入 `internal_verify_session` 的 allowlist（`POST /internal/v1/auth/sessions/verify`）；`/internal/v1/auth/ws-tickets/verify`、`/internal/v1/users/batch`、`/internal/v1/auth/sessions/status` 保持原 allowlist，Files 访问返回 403 `service_not_allowed`。外部用户接口仍只接受用户 access token。
   - 未改任何认证/session/设备/撤销/错误 envelope 语义，未新增路由或查询。
3. `tests/auth_integration.rs`
   - 新增真实 PG/Redis 测试 `files_caller_is_limited_to_session_verify_without_widening_other_callers`：Files 可验证当前会话；Files 访问其余三个内部端点 403；Files 服务 token 不能作为外部用户 token（GET/PATCH `/v1/users/me`、`/v1/auth/ws-ticket`、`/v1/auth/logout` → 401）；篡改 Files token → 401；Collaboration/Realtime 的既有 allowlist 与 `/internal/v1/users/batch` 行为不变；logout 后 Files 验证立即 401。
   - 既有 7 个测试未改动并全部回归通过（注册/登录/资料/logout、refresh 轮换/重放/并发、WS 票据 Redis 单次消费、内部 caller 矩阵、错误 envelope/限制、Realtime session status/撤销、旧 v1 拒绝）。
4. `README.md`
   - 补充 Files caller 必填 env、allowlist 范围、Files 侧 `SYNCWAVE_IDENTITY_SERVICE_TOKEN` 对应关系与新增回归测试说明。
5. 跨 owner 协调
   - impl-files 已确认：Files server 使用 `SYNCWAVE_IDENTITY_INTERNAL_URL` + `SYNCWAVE_IDENTITY_SERVICE_TOKEN`（值等于 Identity `SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN`）调用 `POST /internal/v1/auth/sessions/verify`（Bearer + `{"access_token":"..."}`），期望现有 AuthContext JSON；只调用该端点；401→Files 401，其它失败→503。
   - lead 已在 `syncwave-rust/identity.local.env` 写入该 token（值未在证据中出现）、在 `syncwave-rust/deploy/config/identity.env.example` 写入占位键；impl-files 负责 Files 侧本地 env 与示例。

## 环境/配置新增项（仅 key 名）

- Identity 运行 env 必填新增：`SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN`（≥32 可见 ASCII，不得与 collaboration/realtime token 相同）。
- Files server env：`SYNCWAVE_IDENTITY_INTERNAL_URL`、`SYNCWAVE_IDENTITY_SERVICE_TOKEN`（= 上述 Identity Files token）。
- 真实集成测试进程读取 Identity env，因此 `syncwave-rust/identity.local.env` 必须包含该 key（lead 已补）。`deploy/config/identity.env.example` 已由 lead 补占位；`syncwave-rust/README.md` 的 env 表（platform/lead 所有）若尚未更新，需由 lead 增补。
- 现有 live Identity 容器在执行重建前仍是旧二进制（不识别 Files caller）；重建时必须注入新 env，之后 Files→Identity 实测才能启用。

## 执行与结果

| 项 | 命令 | 退出码 | 结果 | 原始日志 |
| --- | --- | --- | --- | --- |
| 格式检查 | `cargo fmt -p syncwave-identity -- --check` | 0 | 通过 | [logs/cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Clippy | `cargo clippy -p syncwave-identity --all-targets --features integration --locked -- -D warnings` | 0 | 通过（无 warning） | [logs/cargo-clippy-identity.log](logs/cargo-clippy-identity.log) |
| Identity 单测 | `cargo test -p syncwave-identity --lib --locked` | 0 | 12 passed / 0 failed | [logs/cargo-test-identity-unit.log](logs/cargo-test-identity-unit.log) |
| Identity 全部真实集成/契约 | `cargo test -p syncwave-identity --features integration --tests --locked -- --test-threads=1`（真实 PG/Redis，含 Files token 共享 env） | 0 | 12 unit + 8 auth + 1 migration + 1 schema = 22 passed / 0 failed / 0 ignored；新增 Files caller 用例通过；既有认证/多设备/refresh/撤销/票据/内部 caller 回归全部通过 | [logs/cargo-test-identity-integration.log](logs/cargo-test-identity-integration.log) |
| auth_integration 单独复跑 | `cargo test -p syncwave-identity --features integration --test auth_integration --locked -- --test-threads=1` | 0 | 8 passed / 0 failed | [logs/cargo-test-identity-auth-integration.log](logs/cargo-test-identity-auth-integration.log) |
| 真实二进制构建 | `cargo build -p syncwave-identity --bin identity-server --locked` | 0 | 通过 | [logs/cargo-build-identity-server.log](logs/cargo-build-identity-server.log) |
| 启动安全失败：缺 Files token | 真实 `identity-server`，env 过滤掉 `SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN` | 1 | 绑定前退出，输出 `identity: config_missing_service_token`，无 `http_started`，秘密未出现在日志 | [logs/startup-missing-files-token.log](logs/startup-missing-files-token.log) |
| 启动安全失败：重复 token | 真实 `identity-server`，Files token 设成 collaboration token 值（值未记录） | 1 | 绑定前退出，输出 `identity: config_duplicate_service_tokens`，无 `http_started`，秘密未泄漏 | [logs/startup-duplicate-files-token.log](logs/startup-duplicate-files-token.log) |
| 启动安全失败：非法 token | 真实 `identity-server`，Files token 设为 `short` | 1 | 绑定前退出，输出 `identity: config_invalid_service_token`，无 `http_started`，秘密未泄漏 | [logs/startup-invalid-files-token.log](logs/startup-invalid-files-token.log) |
| 最终状态/秘密扫描 | `scripts/collect_final_state.sh` | 0 | revision/branch、源文件 SHA-256、9 个项目容器 Up、live identity health ok；扫描 30 个本地 env 秘密值在证据目录 `leaked_files=0`（UTF-8 转换后重扫） | [logs/final-state.log](logs/final-state.log) |
| **Live Files-caller 验证**（lead 重建后） | `python3 scripts/validate_live_files_caller.py`（真实 live `17001` HTTP + 清理用真实 PG） | 0 | **23/23 checks true**：Files `sessions/verify` 200；Files ws-tickets/users-batch/sessions-status 403；Files token 外部用户 GET/PATCH 401；invalid user token 401；篡改 Files token 401；collaboration/realtime `sessions/verify` 200；realtime users/batch、collaboration session-status 仍 403；Files 不消费真实 ws ticket（Realtime 随后消费 200）；logout 后 Files 验证 401；测试用户清理成功 | [logs/live-files-caller-validation.log](logs/live-files-caller-validation.log) |
| 重建后状态/清理核查 | `scripts/collect_post_recreate_state.sh` | 0 | live 容器 started 06:32:26Z、env keys 含 `SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN`、日志含 `http_started`、health ok；`livefiles%` 残留用户=0 | [logs/post-recreate-state.log](logs/post-recreate-state.log) |

说明：
- 首次进程内测试用临时生成的独立 Files token（`logs/attempt1-temp-token-*`）已通过；随后使用 lead 写入共享 `identity.local.env` 的 Files token 重跑，结果见上表最终日志。
- 首次静态检查因容器 workspace 挂载到仓根而非 `syncwave-rust/` 报 `could not find Cargo.toml`（工具调用错误，非产品失败），已修正挂载后重跑；最终日志为上表通过结果。
- 真实启动成功路径未另起常驻 Identity 服务（遵守“不重启/不额外启动服务”约束）；成功配置校验由 `build_router_with_generator`/`build_router_from_env` 同路径的真实 PG/Redis 集成测试覆盖。
- 未跑 workspace 全量 `fmt/clippy/test`（其他 owner 正在并行修改 Collaboration/Realtime/Files/平台，避免把其进行中状态混入本证据）；本变更仅影响 `syncwave-identity` crate。
- 本报告为实现者自测，不代表独立验收；live Identity 二进制与 Files 服务端到端仍需在 lead 协调窗口后验证。

## 脚本与日志

- `scripts/probe_env.sh`、`scripts/probe_containers.sh`：只读环境探测（仅打印 env key、容器/网络/卷/镜像）。
- `scripts/run_static_checks.sh`：fmt/clippy/unit 检查。
- `scripts/run_identity_integration.sh`：读取共享 `identity.local.env` 的 Files token（值不打印，校验三者互异），在项目网络内用真实 PG/Redis 跑集成/契约测试。
- `scripts/run_startup_checks.sh`：用真实 `identity-server` 验证缺失/重复/非法 Files token 均绑定前安全失败、日志不泄漏秘密。
- `scripts/collect_final_state.sh`：最终 revision/环境/健康/秘密扫描。
- `scripts/probe_live_identity_env.sh`：只读检查 live Identity 容器 env key 与挂载；输出见 [logs/live-identity-env-keys.log](logs/live-identity-env-keys.log)。
- `scripts/probe_identity_app_config.sh`：只读检查 live Identity 容器网络/端口/挂载/cmd；输出见 [logs/live-identity-container-config.log](logs/live-identity-container-config.log)。
- `scripts/recreate_identity_app.sh`：重建窗口脚本（默认 `--plan` 只读；`--apply` 才执行）。先以临时容器名 `syncwave-s1-identity-files-preflight` + 主机端口 17101 验证新二进制与更新 env 的健康，再停/删旧 `syncwave-s1-identity-app` 并以相同网络/端口/卷/env-file 启动，轮询 `/health/ready`；preflight 失败不会动旧容器。**尚未执行 `--apply`，等待 lead 窗口。**
- `scripts/validate_live_files_caller.py`：重建后的 live Files-caller 正负向验证（真实 HTTP，含 Files allowlist/外部用户接口/其他 caller 回归/logout 撤销/真实 WS ticket 不被 Files 消费/测试用户清理；不打印 token）。**已执行，23/23 通过**（`logs/live-files-caller-validation.log`）。
- `scripts/check_validation_prereqs.sh`：验证脚本语法检查与清理 psql 通道只读探测（`SELECT 1`）。
- `scripts/collect_post_recreate_state.sh`：重建/验证后的容器 env keys、日志尾部、health 与测试用户残留检查。

## 剩余项 / 阻塞

- **Live Identity 已重建并验证**：lead 于 06:32:26Z 重建 `syncwave-s1-identity-app`（含 `SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN` keys、`http_started`、health 200）；本人执行 live 验证 23/23 通过；未由本人重启/停止容器；`logs/recreate-plan.log` 的 `--apply` 未执行（lead 完成实际重建）。
- **窗口风险已解除**：重建后的 live 容器 env 已含 Files token，不再存在“新二进制+旧 env”的 `docker restart` 风险；后续若再次重建仍必须用更新后的 `identity.local.env` 并注入该 key。
- **Files→Identity 真实联调**：Identity 侧 live 端点已就绪并验证；impl-files 仍需用匹配的 `SYNCWAVE_IDENTITY_SERVICE_TOKEN` 跑真实 Files server→Identity 读取（不属本任务范围）。
- **共享文档**：`syncwave-rust/README.md` env 表与 `deploy/compose`/部署注入（platform/lead 所有）需同步新必填 env，否则用旧 env 启动新 Identity 会安全失败（预期行为）。
- **独立验收**：由未参与实现的 Agent 在最终 revision 上复核；本报告不宣称最终验收通过。

## 重建窗口程序与现场记录（实际重建由 lead 执行）

输入：`identity.local.env`（已含 Files token）、`syncwave-s1-target:/target/debug/identity-server`（本次已构建，SHA-256 见 `logs/recreate-plan.log` 采样）。只操作 `syncwave-s1-identity-app`，不触碰其他容器。本人仅执行了只读 `--plan`，未执行 `--apply`；lead 在 Web all-clear 后的窗口完成正式重建（06:32:26Z 启动，见 `logs/post-recreate-state.log`）：

```bash
# 只读检查（已执行，无变更）
bash docs/engineering/evidence/wechat-im-parity/im-files/identity/20261217-apply/scripts/recreate_identity_app.sh --plan
# 窗口内执行（先隔离 preflight，再切 live；会短暂停止旧 Identity 容器）
bash docs/engineering/evidence/wechat-im-parity/im-files/identity/20261217-apply/scripts/recreate_identity_app.sh --apply
# 重建后 live Files-caller 验证（不打印 token）
python3 docs/engineering/evidence/wechat-im-parity/im-files/identity/20261217-apply/scripts/validate_live_files_caller.py
```

等价手动命令要点：`docker stop -t 10 syncwave-s1-identity-app`、`docker rm syncwave-s1-identity-app`、`docker run -d --name syncwave-s1-identity-app --network syncwave-s1-20261215_default -p 127.0.0.1:17001:17001 -v syncwave-s1-target:/target --env-file /mnt/c/Project/开发项目/devSphere/syncwave-rust/identity.local.env rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57 /target/debug/identity-server`。**不得只 `docker restart`**（旧容器 env 缺 Files token，会按设计启动失败）。
