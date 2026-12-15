# 阶段五后端报告：桌面头像上传与 MinIO

更新时间：2026-12-07。  
范围：仅后端、配置、测试与接口文档；不改前端业务代码。  
验证级别：受影响模块单元测试；无真实 MinIO / Testcontainers 联调。

## 1. 最终接口与错误契约

对外路径（认证服务 `server.servlet.context-path=/auth` + Controller `/desktop/v1/me/avatar`）：

```http
POST /auth/desktop/v1/me/avatar
Authorization: Bearer <desktop-access-token>
Content-Type: multipart/form-data

file: <image>
```

成功 HTTP 200，直接返回 DTO（与桌面会话接口一致，不用管理端 `Result`）：

```json
{
  "userId": "123",
  "headUrl": "https://cdn.example.com/devsphere/upload/avatars/123/....png"
}
```

约定：

- `userId` 为字符串。
- 客户端不提交 userId、headUrl、bucket、objectKey。
- 错误体：`{ code, message, requestId, retryable }`。

| HTTP | code |
| --- | --- |
| 401 | `AUTH_REQUIRED` / `SESSION_EXPIRED` / `SESSION_REVOKED` |
| 400 | `FILE_EMPTY` / `IMAGE_DECODE_FAILED` / `IMAGE_DIMENSIONS_EXCEEDED` / `ANIMATED_IMAGE_REJECTED` / `VALIDATION_FAILED` |
| 404 | `USER_NOT_FOUND` |
| 413 | `FILE_TOO_LARGE` |
| 415 | `UNSUPPORTED_MEDIA_TYPE` |
| 503 | `STORAGE_UNAVAILABLE` / `AVATAR_UPDATE_FAILED` / `SERVICE_UNAVAILABLE` |

网关：

- 客户端路径应为 `/auth/desktop/v1/me/avatar`；Nacos `gateway.json` 需把 `/auth/**` 转到 `shutu-auth-server` 并**保留** `/auth` 前缀（不要再 StripPrefix 掉 context-path）。
- 网关全局拦截 `/internal/**`，外部无法直调 OSS 内部头像接口。
- 网关对头像上传校验 `Content-Length`，上限 8 MiB（业务默认 5 MiB）。

本地直连完整 URL 示例：

`http://127.0.0.1:8071/auth/desktop/v1/me/avatar`

## 2. 修改文件与职责

### 认证服务

- `DesktopAvatarController`：桌面头像入口。
- `DesktopAvatarService`：校验 → OSS 上传 → 短事务写 `head_url` → 刷新缓存；失败补偿。
- `AvatarImageValidator`：真实格式识别 + 尺寸/动画限制 + 单帧解码。
- `DesktopAvatarAuthFilter`：头像接口对未登录/缓存失效会话返回桌面错误体。
- `DesktopSessionService`：会话分类、桌面 token 缓存头像刷新（保留剩余 TTL）。
- `SysUserDao.updateHeadUrl` / `SysUserService.updateOwnHeadUrl`：只改当前用户 `head_url`。
- `FeignAvatarStorageClient` + `AvatarStorageFeignClient`：内部存储调用；fallback 明确失败。

### OSS 服务

- `InternalAvatarController`：`POST/DELETE /internal/im/v1/avatars`，强制 `X-Internal-Token`。
- `AvatarObjectStorage`：对象路径、公开读策略、公开 URL。
- `MinioCloudStorageService`：修复 `available()` 长度问题；并发建桶；按真实 Content-Type 写入。
- `AvatarBucketPolicy`：仅给 `{prefix}/avatars/*` 增加公开读，不开放整个私有附件空间。

### 网关

- `GatewayImRouteGuardFilter`：拒绝外部 `/internal/**`，限制头像上传过大请求。

### 文档

- `docs/im/contracts/http-api.yaml`
- 本报告

## 3. 配置、环境变量与部署

| 配置 | 来源 | 说明 |
| --- | --- | --- |
| `CLOUD_STORAGE_CONFIG_KEY` 系统参数 | 管理端/参数服务 | `type=6` MinIO；含 endpoint/ak/sk/bucket/prefix |
| `im.avatar.public-base-url` / `IM_AVATAR_PUBLIC_BASE_URL` | OSS bootstrap / 环境变量 | 客户端可访问基址，例如 `https://cdn.example.com/devsphere` |
| `CloudStorageConfig.minioPublicEndPoint` | 系统参数 JSON | 可选；公开 S3 API 地址，回退 `minioEndPoint` |
| `im.attachment.internal-token` / `IM_INTERNAL_TOKEN` | auth + oss | 内部接口共享密钥；空则内部调用失败 |
| `im.avatar.max-bytes` | auth/oss | 默认 `5242880`（5 MiB） |
| `im.avatar.max-width/height/pixels` | auth | 默认 4096 / 4096 / 16777216 |
| servlet multipart | auth | `max-file-size=6MB`，`max-request-size=8MB` |
| gateway codec | gateway | `max-in-memory-size=8MB` |

MinIO 端口：

- **9000 / 本地 compose 默认 19000**：S3 API（应用必须用这个）。
- **9001 / 本地 compose 默认 19001**：控制台，禁止写入 `head_url` 或 `minioEndPoint`。

本地 compose 见 `deploy/minio/README.md`。不要把真实密钥提交进仓库。

系统参数示例（占位符）：

```json
{
  "type": 6,
  "minioEndPoint": "http://127.0.0.1:19000",
  "minioPublicEndPoint": "http://127.0.0.1:19000",
  "minioAccessKey": "${MINIO_ACCESS_KEY}",
  "minioSecretKey": "${MINIO_SECRET_KEY}",
  "minioBucketName": "devsphere",
  "minioPrefix": "upload"
}
```

生产建议：

```text
IM_AVATAR_PUBLIC_BASE_URL=https://cdn.example.com/devsphere
IM_INTERNAL_TOKEN=<shared-secret>
```

## 4. 内部地址 vs 客户端访问地址

策略：**持久化稳定公开 URL，不存预签名 URL。**

- 对象键：`{minioPrefix}/avatars/{userId}/{randomId}.{ext}`
- `head_url`：`{publicBase}/{objectKey}`
- `publicBase` 优先 `IM_AVATAR_PUBLIC_BASE_URL`，否则 `minioPublicEndPoint/bucket`，再否则 `minioEndPoint/bucket`
- 拒绝控制台端口 9001、集群内部主机名作为公开地址
- 仅对 `{prefix}/avatars/*` 合并公开 `s3:GetObject` 策略；IM 私有附件仍走本地/私有链路，互不影响
- 联系人/会话头像当前直接使用 `UserDetail.headUrl` / `SysUser.headUrl` 作为图片 URL，因此必须是浏览器可加载的稳定地址

## 5. 数据库、缓存、补偿

1. 先上传对象，再短事务 `UPDATE sys_user SET head_url=?, updater=?, update_date=NOW() WHERE id=? AND del_flag=0`。
2. 上传失败不写库。
3. 写库成功后重新读取 `head_url` 再返回。
4. 写库失败：删除**本次**新对象；若删除失败写入 Redis 队列 `im:avatar:orphan`；绝不删除当前有效头像或其他用户对象。
5. 本次不主动删除旧头像。
6. 并发上传：各自新对象名；后写入 `head_url` 生效；不因重试误删已生效对象。
7. 缓存：刷新仍存在的桌面 access token 与管理端 token 的 `UserDetail.headUrl`，使用剩余 TTL；不重建已撤销/过期/缺失会话。
8. 重新查询 `GET /auth/user/info`、重新登录/刷新会话都会从 DB 拿到新头像；其他设备需重新拉取资料或依赖下次登录/刷新。

## 6. 测试命令与结果

```powershell
$mvn = "$env:USERPROFILE\.m2\wrapper\dists\apache-maven-3.9.11-bin\*\apache-maven-3.9.11\bin\mvn.cmd"
& $mvn -pl shutu-module/shutu-oss/shutu-oss-client,shutu-module/shutu-oss/shutu-oss-server,shutu-auth/shutu-auth-server,shutu-gateway -am test `
  "-Dtest=AvatarImageValidatorTest,DesktopAvatarServiceTest,DesktopHeadUrlCacheTest,DesktopAccessDecisionsTest,DesktopAvatarAuthFilterTest,AvatarUrlsTest,DesktopHttpStatusTest,DesktopSessionServiceTest,AvatarObjectKeysTest,AvatarBucketPolicyTest,AvatarObjectStorageTest,MinioBucketInitTest,MinioUploadIOTest,ImPrivateAttachmentExceptionTest,GatewayImRouteGuardTest" `
  "-DfailIfNoTests=false" "-Dsurefire.failIfNoSpecifiedTests=false"
```

结果（2026-12-07 本地执行，`BUILD SUCCESS`）：

| 模块 | Tests | Failures |
| --- | --- | --- |
| `shutu-oss-server` | 10 | 0 |
| `shutu-gateway` | 1 | 0 |
| `shutu-auth-server` | 18 | 0 |

覆盖：

- JPEG/PNG/WebP 解析；空文件/伪造/损坏/超尺寸/动画拒绝
- 存储失败不写库；DB 失败补偿；补偿跳过当前有效头像；孤儿记录
- 缓存 TTL 保留；会话缺失/撤销/过期判定
- 对象键归属；公开策略合并；`available()` 全量读取；网关拦截内部路径

**真实 MinIO 环境未执行。** 业务逻辑用 fake/mock storage 验证。

## 7. 未完成项

1. 未在真实 MinIO / 网关 / 双服务联调环境跑通端到端上传。
2. Nacos `gateway.json` 生产路由需运维确认保留 `/auth` 前缀。
3. 生产 CDN / 公开 bucket 策略需按环境落地；开发可用 `minioPublicEndPoint`。
4. 旧头像对象清理未做。
5. 前端业务代码未改；需自行调用新接口并刷新本地资料。

## 8. 前端联调示例

```http
POST /auth/desktop/v1/me/avatar HTTP/1.1
Host: 127.0.0.1:8081
Authorization: Bearer <accessToken>
X-Request-Id: 6f1c2b3a-1111-2222-3333-444455556666
Content-Type: multipart/form-data; boundary=----bound

------bound
Content-Disposition: form-data; name="file"; filename="avatar.png"
Content-Type: image/png

<binary>
------bound--
```

成功：

```json
{
  "userId": "123",
  "headUrl": "https://cdn.example.com/devsphere/upload/avatars/123/....png"
}
```

前端建议：

1. 上传成功后用返回的 `headUrl` 更新本地当前用户资料。
2. 再调一次 `GET /auth/user/info` 确认持久化。
3. 联系人/会话列表若缓存了旧头像，按现有刷新策略重拉；服务端不会推送全员头像变更事件。
4. 图片标签直接加载 `headUrl`，不要拼 MinIO 管理地址或内部 endpoint。
