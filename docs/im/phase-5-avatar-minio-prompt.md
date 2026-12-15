# 阶段五实施提示词：MinIO 与 IM 桌面端头像上传闭环

你是 DevSphere IM 项目的后端主程，负责在现有多模块 Spring Boot 项目中完成“MinIO 对象存储 + IM 桌面端头像上传与保存”的可运行闭环。请先阅读仓库代码和现有未提交改动，再实施修改。不要凭空新建一套认证、用户表或文件存储体系；优先复用当前 `shutu-auth`、`shutu-oss`、桌面会话令牌、Nacos 配置、Feign 和现有用户资料模型。

## 一、当前代码事实

1. OSS 服务模块位于 `shutu-module/shutu-oss/shutu-oss-server`，服务上下文路径为 `/oss`。
2. OSS 已有 `CloudStorageConfig`、`OssFactory`、`MinioCloudStorageService` 和通用上传接口 `POST /oss/file/upload`。
3. `CloudStorageConfig.type=6` 表示 MinIO，字段包括 `minioEndPoint`、`minioAccessKey`、`minioSecretKey`、`minioBucketName`、`minioPrefix`。
4. `MinioCloudStorageService` 当前负责创建 bucket、写入对象并返回 `endpoint/bucket/object` URL。
5. 通用上传接口在 `shutu-oss-server/src/main/resources/bootstrap.yml` 的 `ignore_urls` 中，不能直接视为头像专用的鉴权接口。
6. 桌面登录会话接口位于 `shutu-auth/shutu-auth-server`：
   - `POST /auth/desktop/v1/sessions/login`
   - `POST /auth/desktop/v1/sessions/refresh`
   - `POST /auth/desktop/v1/sessions/logout`
7. 当前用户头像字段是认证服务用户表中的 `sys_user.head_url`，DTO 字段名为 `headUrl`。
8. 认证服务已有 `SysUserController` 和 `SysUserService.updateUserInfo`，但该接口带有管理端更新权限，不应直接作为普通桌面用户头像接口。
9. 前端已有通用 OSS 调用和头像展示逻辑，但桌面端需要一条路径明确、受桌面 access token 保护的后端接口。
10. 仓库可能存在阶段一至四未提交改动。不要回退、覆盖或格式化与本任务无关的改动。

## 二、最终目标

实现以下闭环：

```text
桌面端选择头像
  -> 认证后的桌面头像上传接口
  -> 校验图片并上传 MinIO
  -> 更新当前登录用户 sys_user.head_url
  -> 返回最新头像资料
  -> 桌面端刷新本地用户资料和各处头像
```

建议接口：

```http
POST /auth/desktop/v1/me/avatar
Content-Type: multipart/form-data
Authorization: <desktop-access-token>
```

请求字段：

```text
file: 图片文件
```

成功响应至少包含：

```json
{
  "userId": "123",
  "headUrl": "https://cdn.example.com/devsphere/avatars/123/....png",
  "updatedAt": "2026-11-30T12:00:00Z"
}
```

具体响应包装格式必须遵循当前桌面认证接口的格式，不要为了这个接口引入另一种响应协议。

## 三、实施要求

### 1. 认证与用户归属

1. 头像接口必须位于 `shutu-auth` 的桌面 API 范围内，使用现有桌面 access token 和 `SecurityUser` 获取当前用户。
2. 不允许从 multipart 字段、query 参数、请求头自定义用户 ID 或文件路径确定归属用户。
3. 未登录、token 过期、token 被撤销时返回当前项目约定的认证错误。
4. 不能复用要求 `sys:user:update` 的管理员接口作为桌面端普通用户修改头像入口。
5. 如果 OSS 上传由 `shutu-auth` 调用 `shutu-oss`，使用受控的 Feign/内部接口；不要让桌面端携带 MinIO access key 或 secret key。

### 2. 图片校验

接口至少校验：

1. 文件存在且非空。
2. 文件大小不超过配置上限，默认 5 MiB；上限应可通过配置覆盖。
3. 只允许 JPEG、PNG、WebP，拒绝 SVG、HTML、脚本和未知类型。
4. 不能只相信扩展名或客户端传来的 `Content-Type`，应读取文件头或使用可靠的图片解析器确认真实格式。
5. 拒绝损坏图片、无法解码图片和明显的路径穿越文件名。
6. 对图片尺寸设置合理上限，避免超大分辨率造成内存或 CPU 消耗。
7. 文件名不能直接拼接进对象路径；对象名由服务端生成。

### 3. MinIO 存储

1. 使用现有 `CloudStorageConfig` 和 `OssFactory`，不要在 Controller 中硬编码 MinIO client、bucket 或密钥。
2. 头像对象路径建议为：

```text
{minioPrefix}/avatars/{userId}/{randomId}.{validatedExtension}
```

3. 对象名必须随机且不可由客户端控制，避免覆盖其他用户文件。
4. 不要把 MinIO secret key、内部 endpoint 或管理凭据返回给客户端。
5. 明确 URL 访问策略：
   - 如果 bucket 为公开只读，返回浏览器可访问的 CDN/公开地址；
   - 如果 bucket 为私有，返回短期预签名 URL，或返回稳定的受鉴权头像读取接口地址；
   - 不要把仅容器内部可访问的 `127.0.0.1:9000` 地址保存为生产头像 URL。
6. 检查现有 `MinioCloudStorageService` 的流式上传实现，修复使用 `InputStream.available()` 作为对象长度可能导致的截断或错误问题。
7. bucket 不存在时可以自动创建，但必须考虑多节点并发初始化和权限不足时的清晰错误。
8. MinIO 上传失败时不能更新数据库中的头像字段。

### 4. 数据库更新

1. 只更新当前用户的 `sys_user.head_url`，不能覆盖用户名、角色、状态、部门、密码、邮箱等其他字段。
2. 更新应使用当前用户 ID 作为条件，并检查受影响行数。
3. 返回最新用户资料时重新读取数据库，不能只回显请求内容。
4. 如果头像上传成功而数据库更新失败，应记录可检索的错误日志，并提供清理孤儿对象或后续补偿策略；不能把失败伪装成成功。
5. 如果项目已有用户资料缓存或 token 用户缓存，更新后要明确刷新策略，避免重新登录前仍返回旧头像。
6. 不要求本次实现删除旧头像；如果实现删除，必须保证数据库更新成功后再删除，并避免误删当前头像。

### 5. 接口错误语义

沿用当前项目错误处理风格，至少区分：

- 未登录或会话失效
- 文件为空
- 文件类型不支持
- 文件过大
- 图片解析失败
- MinIO 不可用
- 用户不存在或更新失败

不要把所有异常都转换成成功响应或笼统的 200；错误消息中不能泄露 MinIO 密钥、内部路径或数据库敏感信息。

### 6. 配置与部署

补充开发环境和生产环境所需配置说明，不能提交真实密钥。至少说明：

```yaml
type: 6
minioEndPoint: http://127.0.0.1:9000
minioAccessKey: ${MINIO_ACCESS_KEY}
minioSecretKey: ${MINIO_SECRET_KEY}
minioBucketName: devsphere
minioPrefix: upload
```

开发环境可以提供 Docker 启动示例：

```powershell
docker run -d `
  --name devsphere-minio `
  -p 9000:9000 `
  -p 9001:9001 `
  -e MINIO_ROOT_USER=minioadmin `
  -e MINIO_ROOT_PASSWORD=change-this-password `
  minio/minio server /data --console-address ":9001"
```

文档必须明确：9000 是 S3 API 端口，9001 是管理控制台端口；应用的 `minioEndPoint` 应指向 9000，而不是 9001。

## 四、代码边界

优先修改以下位置：

- `shutu-auth/shutu-auth-server/src/main/java/com/shutu/im/desktop/`
- `shutu-auth/shutu-auth-server/src/main/java/com/shutu/controller/` 或新增明确的桌面 profile 包
- `shutu-auth/shutu-auth-server/src/main/java/com/shutu/service/`
- `shutu-module/shutu-oss/shutu-oss-server/src/main/java/com/shutu/cloud/`
- `shutu-module/shutu-oss/shutu-oss-client/src/main/java/com/shutu/feign/`
- `docs/im/`

不要：

1. 把头像业务写进消息落库、WebSocket 消息消费或接待业务。
2. 让桌面端直接访问 MinIO 管理接口。
3. 把 access key、secret key 写进前端、桌面客户端、Git 文件或日志。
4. 直接依赖通用匿名 `/oss/file/upload` 作为最终头像接口，除非同时完成鉴权、类型限制和归属校验。
5. 为了通过测试而关闭现有认证、限流、文件大小限制或权限检查。

## 五、测试要求

补充单元测试和集成测试，至少覆盖：

1. 未登录请求被拒绝。
2. 正常 PNG/JPEG/WebP 上传成功，`sys_user.head_url` 更新并返回新值。
3. 空文件、非图片、伪造扩展名、超过大小上限、损坏图片被拒绝。
4. 用户 A 不能修改用户 B 的头像，即使请求中伪造用户 ID 也无效。
5. MinIO 不可用时接口返回明确错误，数据库不写入新头像。
6. 数据库更新失败时不会返回成功，并能记录待清理对象。
7. 新头像在重新查询用户资料、重新建立桌面会话以及联系人/消息展示链路中可读。
8. token 撤销后头像接口立即失效。
9. 多节点同时首次上传时 bucket 初始化不会造成错误的重复创建或不可恢复失败。
10. 如果返回预签名 URL，验证过期时间和权限范围；如果返回公开 URL，验证对象不会暴露超出头像用途的权限。

没有可用 MinIO/Testcontainers 时，至少提供可替换的存储端口和基于 mock/fake storage 的单元测试，并在报告中说明未执行的真实环境验证。

## 六、完成标准

只有同时满足以下条件才算完成：

1. 桌面端 access token 可以调用专用头像接口。
2. 图片经过服务端真实格式和大小校验。
3. 文件实际写入配置的 MinIO bucket。
4. 当前用户的 `sys_user.head_url` 被正确更新，其他用户和其他资料字段不受影响。
5. 私有 bucket 与公开 URL/预签名 URL 的策略明确且可验证。
6. MinIO、数据库、认证失败时错误语义和回滚行为正确。
7. 测试覆盖主要成功、权限、校验、失败和重试场景。
8. 文档说明本地启动、MinIO 配置、接口请求示例和生产部署注意事项。
9. 运行相关编译和测试，并在 `docs/im/phase-5-avatar-minio-report.md` 中记录：修改文件、接口契约、配置方式、测试命令、测试结果、未完成项和风险。

实施结束后请先输出变更摘要和测试证据，再说明仍需前端联调的内容。不要只报告“接口已返回 200”，必须证明对象、数据库字段和重新查询结果都一致。
