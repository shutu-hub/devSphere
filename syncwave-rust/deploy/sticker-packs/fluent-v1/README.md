# Fluent 官方表情套装素材

包含「日常」和「立体」两套静态 PNG，各 12 张。运行态使用 `manifest.json` 与对应的两个素材目录。清单提供包内稳定标识、中文搜索词、分发路径和 SHA-256。授权原文随目录分发。

上游文件固定到 [Microsoft Fluent Emoji `1ffb34c`](https://github.com/microsoft/fluentui-emoji/tree/1ffb34c752ecf5d402f04cfb4b392c77f57c54bc)。Flat SVG 由 `@resvg/resvg-js@2.6.2` 转为 128px 宽 PNG，3D 使用原 PNG。包完整校验与素材部署使用生成清单。

在已经应用 Files 迁移的隔离环境，使用 Files 运行角色和指向专属实例的 MinIO 配置执行发布。为发布进程配置单独的 Files 雪花实例号。发布完成后通过 `GET /v1/sticker-packs` 检查两个目录及条目。撤下会关闭目录预览及新发送，之后可用原清单恢复发布。历史读取与撤回沿用正常 Files 授权。下列命令从 `syncwave-rust` 执行。

```powershell
cargo run --locked -p syncwave-files --bin files-sticker-catalog -- publish deploy/sticker-packs/fluent-v1
cargo run --locked -p syncwave-files --bin files-sticker-catalog -- withdraw fluent-everyday
```

若需复现，在临时目录安装固定的转换器。下列命令在仓库根以 PowerShell 执行。

```powershell
$stickerToolDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ('syncwave-sticker-tool-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stickerToolDirectory | Out-Null
npm install --prefix $stickerToolDirectory --no-save --ignore-scripts --no-audit --no-fund '@resvg/resvg-js@2.6.2'
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$resvg = Join-Path $stickerToolDirectory 'node_modules/@resvg/resvg-js'
./syncwave-rust/deploy/sticker-packs/fluent-v1/build-assets.ps1 -ResvgModule $resvg
```
