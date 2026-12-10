# media

附件选择与历史媒体展示。

## 目录

| 文件 | 职责 |
| --- | --- |
| `types.ts` | feature 私有的运行时类型（`PendingAttachment`、`AttachmentPreviewDescriptor` 等）；后端 DTO 直接从 `@/types/contract` 引入 |
| `modality.ts` | 模型 `inputModalities` 校验、MIME 识别、附件能力文案、字节格式化 |
| `preview.ts` | Canvas WebP 预览生成与尺寸/质量重试计划 |
| `previewKind.ts` | 预览类型判定（image/video/audio/embedded/unsupported） |
| `objectUrl.ts` | Blob Object URL 创建/释放，非浏览器环境安全降级 |
| `urls.ts` | 复用 `@/lib/api` 的 `blobUrl`，构造原始媒体/预览路径 |
| `usePendingAttachments.ts` | 待发送附件状态、校验、预览生成与 Object URL 生命周期 |
| `MediaPreviewDialog.tsx` | 图片/视频/音频/文本/PDF/未知类型的预览 Dialog |
| `MediaList.tsx` | 历史媒体缩略图、预览与下载 |
| `index.ts` | 公开入口：只导出其它模块使用的组件、hook 与函数 |

## 模型能力与附件校验

- 只把 `image/*`、`video/*`、`audio/*` 视为媒体模态。
- `Text` 仅代表提示词输入能力，**不代表**支持上传文本文件；`text/plain` 会被拒绝。
- 模型能力未加载时不接受附件。
- 添加附件、粘贴附件、发送前都会校验当前 `agent.providerId` / `agent.modelId` 对应模型的 `inputModalities`。
- `acceptedMimeTypes()` 生成 `<input type="file" accept>` 的 MIME 列表；没有媒体能力时返回空字符串。

## 图片 WebP 预览

- 最长边上限 `640px`，大小上限 `512 KiB`。
- 初始质量 `0.82`；超过大小或失败时最长边乘以 `0.75`（不低于 32px）、质量降低 `0.12`（不低于 0.5），最多 5 次。
- `planPreviewAttempts(width, height)` 是纯函数，可直接单元测试。
- SVG 保留原文件但不走 Canvas 解析。
- 预览生成失败不会删除附件，只标记附件级提示并继续上传原文件。
- 源图 Object URL 在生成成功或失败后都会 revoke。

## `PendingAttachment`

```ts
interface PendingAttachment {
  id: string
  file: File             // 原始文件
  media: Blob            // 最终上传的媒体 Blob（当前等于 file）
  preview: Blob | null   // 上传用 WebP 预览
  previewUrl: string | null // 缩略图用 Object URL
  status: 'preparing' | 'ready' | 'error'
  error?: string
}
```

`usePendingAttachments` 会在移除附件、发送成功清空、组件卸载时释放 `previewUrl`。

## `MediaList`

- 历史图片缩略图直接使用 `GET /blob/get-preview/{id}`（`hasPreview` 为 true 时）。
- 视频使用原文件 `<video preload="metadata">` 作为缩略图，音频/文件使用图标。
- 点击缩略图或预览按钮打开 Dialog；Dialog 内使用 `GET /blob/get-media/{id}` 原始文件。
- 下载链接直接指向原文件，带 `download` 属性。

## Blob URL 与 API 路径

`urls.ts` 直接复用 `@/lib/api` 的 `blobUrl(mediaId, preview)`，因此开发环境 `/api` 前缀与生产同源规则由共享 API 层统一维护。`objectUrl.ts` 只处理浏览器 Object URL 生命周期（并在 jsdom 等缺少 `URL.createObjectURL` 的环境中安全降级）。
