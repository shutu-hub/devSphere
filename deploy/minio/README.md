# 本地 MinIO（Docker）

在仓库根目录执行：

```powershell
docker compose -f deploy/minio/compose.yaml up -d --build
```

首次构建从官方 Go 模块下载 MinIO 源码并在 Linux 容器内编译，不需要在 Windows 安装 Go。
源码版本固定为 `RELEASE.2025-10-15T17-29-55Z`。
构建需要访问 Docker Hub、Go 模块代理及其依赖；无法绕过本机的网络或代理问题。

如果构建时下载 Go 依赖发生 DNS 错误或超时，可以显式通过 Docker Desktop 的内部代理构建：

```powershell
docker compose -f deploy/minio/compose.yaml build --build-arg HTTP_PROXY=http://host.docker.internal:7897 --build-arg HTTPS_PROXY=http://host.docker.internal:7897
docker compose -f deploy/minio/compose.yaml up -d
```

将 `7897` 替换为宿主机实际的 HTTP / Mixed 代理端口。
下载和编译缓存会在后续构建中复用。

- 控制台：http://127.0.0.1:19001
- S3 API：http://127.0.0.1:19000
- 默认本地开发账号：`minioadmin`
- 默认本地开发密码：`DevSphereLocal123`
- 数据卷：`devsphere-minio-data`

可在运行 Compose 前设置 `MINIO_ROOT_USER` 和 `MINIO_ROOT_PASSWORD` 环境变量覆盖默认凭据。
端口仅绑定本机回环地址，适用于后端直接运行在同一台 Windows 电脑的开发环境。
默认使用 `19000` 和 `19001`，避免本机 `9000` 端口冲突；可设置
`MINIO_API_PORT` 和 `MINIO_CONSOLE_PORT` 环境变量覆盖。

查看日志和停止服务：

```powershell
docker compose -f deploy/minio/compose.yaml logs --tail 100 minio
docker compose -f deploy/minio/compose.yaml stop
```

后续启动无需重新构建：

```powershell
docker compose -f deploy/minio/compose.yaml up -d
```

在控制台创建 `devsphere` 桶，然后将系统参数 `CLOUD_STORAGE_CONFIG_KEY` 配置为：

```json
{
  "type": 6,
  "minioEndPoint": "http://127.0.0.1:19000",
  "minioAccessKey": "minioadmin",
  "minioSecretKey": "DevSphereLocal123",
  "minioBucketName": "devsphere",
  "minioPrefix": "upload"
}
```

若覆盖了默认凭据，上述系统参数也需使用对应值。
项目当前返回直接访问地址；公开图片需要对相应对象配置匿名只读权限，私有附件应保留私有访问。
