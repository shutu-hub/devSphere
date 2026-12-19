# Final backend binary freeze（2026-12-17）

状态：验证/冻结证据，不是最终独立验收，不宣称最终 `passed`。运行 revision：分支 `refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a` + 未提交工作树；冻结前 Rust 源码由所有 owner 确认为最终（im-stickers Collaboration/Files 实现完成；Web `im-group-chat-layout` 为 Web-only，后续不影响这些二进制与 API）。工作树尚含未提交改动/未跟踪文件；最终独立 Agent 必须用最终 revision 的完整 source manifest 复核。

## 1. 为什么冻结

Verification 发现共享 `/target/debug` 在服务容器运行期间被新构建覆盖；按路径 sha256 不能证明容器运行中的 exe（旧进程 `/proc/1/exe` 显示 `(deleted)`）。本 attempt 重新构建最终 Rust workspace，并把全部项目 app 容器重启到新 exe，随后采集 `/proc/1/exe` 与 `/target/debug/<bin>` 哈希；冻结后禁止再向共享 target 构建（验证/验收测试须使用隔离 `CARGO_TARGET_DIR`）。

## 2. 构建与重启

- 构建：`rust cargo build --workspace --locked`（固定 Rust 镜像 digest 见 `logs/build-freeze.sh`），输出 `logs/build.log`；日志结尾 `Finished dev profile ...` 与 `BUILD_EXIT=0`（2026-12-17T08:40:39Z）。
- 重启范围：仅本项目 `syncwave-s1-{identity,collaboration,files,files-worker,outbox,router,realtime,realtime-b}-app` 八个容器（`docker restart`，保留各容器 env、网络、卷、端口与启动命令）；未重启 PostgreSQL/Redis/NATS/MinIO 或其他项目容器。日志 `logs/restart-services.log`；2026-12-17T08:40:47Z–08:41:00Z；`health=all200 after 2 attempts`。
- 重启后核对 `logs/post-state.log`（2026-12-17T08:41Z 重新完整采集）：容器 Up；17001–17005 health 均为 200；Collaboration 迁移版本 7、Files 迁移版本 1；`initial_dependency_check`/`http_started`、`outbox_started`、`files_worker_started`、`router_started protocol_version=3`、两个 `gateway_started protocol_version=3` 均出现，无 ERROR/panic 匹配。Identity/Collaboration/Outbox 等容器 env 变量名核对（仅名称，无值）已记录为 `logs/pre-state.txt`，所需 Files caller/service token 键存在；未输出任何值。

## 3. 运行 exe 绑定（/proc/1/exe 与 target 路径哈希相等）

| 容器 | 二进制 | `/proc/1/exe` sha256 = `/target/debug/<bin>` sha256 |
| --- | --- | --- |
| syncwave-s1-identity-app | identity-server | `e00d96db39f6a4d03c1a2a1cd7daa5c0ad10e2ea0aea8c7cc576e435c8526e2b` |
| syncwave-s1-collaboration-app | collaboration-server | `e9c333e4dc69561b32be6a284ad98193cf8f5abe2ef969d0683f6c299bc421fd` |
| syncwave-s1-outbox-app | collaboration-outbox | `19be24179e14b2505448c7fdd13951c2b8144bc6e7bdb28094e858c763f8a957` |
| syncwave-s1-files-app | files-server | `55d4b8b4335ab4b028d789470afe97828aed66d59a73df9c3320781e36464c16` |
| syncwave-s1-files-worker-app | files-worker | `a350fc9482e8d14a8e251accd7f3fab6796a78172fc9fea2d060f7cc29cda204` |
| syncwave-s1-router-app | realtime-router | `eef73d5808374507f52d250a07f68a928e4c8081eb8899ba364bfa22722a2b47` |
| syncwave-s1-realtime-app | realtime-gateway | `2b5514681b63033fe39b741bf5b4702cdc1303a4c59985d4d6faf9b9d091035e` |
| syncwave-s1-realtime-b-app | realtime-gateway | `2b5514681b63033fe39b741bf5b4702cdc1303a4c59985d4d6faf9b9d091035e` |

完整行（readlink / exe hash / target hash）见 `logs/post-state.log`。任何后续共享 target 构建都会再次使运行 exe 脱节；若发生，须重新构建/重启/采集并标记旧性能证据失效。

## 4. 冻结后的状态

- 后端运行 exe 已与构建产物绑定；数据库仍为 Collaboration 0007 / Files 0001；无数据迁移/清理/回滚。 
- Web 的 `im-group-chat-layout`（用户 2026-12-17 参考布局）仍待实现/验证；最终独立验收须等该变更与最终 Web build、性能窗口、验证证据完成后进行。 
- 新的冻结/重启必须重新采集本目录式证据；不使用旧路径 sha 冒充运行进程。 
