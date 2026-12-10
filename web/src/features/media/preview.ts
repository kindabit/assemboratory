import { createBlobUrl, revokeBlobUrl } from './objectUrl'

/** 预览最长边上限（像素）。 */
export const MAX_PREVIEW_EDGE = 640
/** 预览文件大小上限（字节）：512 KiB。 */
export const MAX_PREVIEW_BYTES = 512 * 1024
/** 初始 WebP 质量。 */
export const INITIAL_PREVIEW_QUALITY = 0.82
/** 质量/尺寸逐级降低的最大次数。 */
export const PREVIEW_MAX_ATTEMPTS = 5
/** 每次重试把最长边缩小到 75%，但不低于 32px。 */
const EDGE_RETRY_FACTOR = 0.75
const MIN_PREVIEW_EDGE = 32
/** 每次重试把质量降低 0.12，但不低于 0.5。 */
const QUALITY_STEP = 0.12
const MIN_PREVIEW_QUALITY = 0.5

export interface PreviewAttempt {
  width: number
  height: number
  /** 本次尝试的最长边上限。 */
  maxEdge: number
  quality: number
}

/**
 * 计算最多 5 次 WebP 预览尝试的尺寸/质量序列。
 *
 * 第一次使用 640px 最长边与 0.82 质量；失败或超过 512 KiB 时把最长边乘以
 * 0.75（不低于 32px）、质量降低 0.12（不低于 0.5）。该函数是纯函数，便于
 * 单元测试验证与服务端契约一致。
 */
export function planPreviewAttempts(
  sourceWidth: number,
  sourceHeight: number,
  maxAttempts = PREVIEW_MAX_ATTEMPTS,
): PreviewAttempt[] {
  if (sourceWidth <= 0 || sourceHeight <= 0) return []
  const attempts: PreviewAttempt[] = []
  const longestEdge = Math.max(sourceWidth, sourceHeight)
  const attemptCount = Math.min(
    PREVIEW_MAX_ATTEMPTS,
    Math.max(0, Math.floor(maxAttempts)),
  )
  let maxEdge = MAX_PREVIEW_EDGE
  let quality = INITIAL_PREVIEW_QUALITY

  for (let index = 0; index < attemptCount; index += 1) {
    const scale = Math.min(1, maxEdge / longestEdge)
    attempts.push({
      width: Math.max(1, Math.round(sourceWidth * scale)),
      height: Math.max(1, Math.round(sourceHeight * scale)),
      maxEdge,
      quality: Number(quality.toFixed(2)),
    })
    maxEdge = Math.max(MIN_PREVIEW_EDGE, Math.round(maxEdge * EDGE_RETRY_FACTOR))
    quality = Math.max(
      MIN_PREVIEW_QUALITY,
      Number((quality - QUALITY_STEP).toFixed(2)),
    )
  }
  return attempts
}

export interface GeneratedPreview {
  blob: Blob
  width: number
  height: number
  quality: number
  attempts: number
}

export interface GenerateWebPPreviewOptions {
  maxBytes?: number
  maxAttempts?: number
  signal?: AbortSignal
}

/**
 * 在浏览器中把图片缩放并压缩为 WebP。
 *
 * - 最大边 640px，文件不超过 512 KiB；
 * - 初始质量 0.82，最多重试 5 次；
 * - 源图 Object URL 在成功或失败后都会释放。
 */
export async function generateWebPPreview(
  file: File,
  options: GenerateWebPPreviewOptions = {},
): Promise<GeneratedPreview> {
  const maxBytes = options.maxBytes ?? MAX_PREVIEW_BYTES
  const sourceUrl = createBlobUrl(file, file.type)
  if (!sourceUrl) throw new Error('当前环境不支持创建图片预览地址')

  try {
    const image = await loadImage(sourceUrl, options.signal)
    const attempts = planPreviewAttempts(
      image.naturalWidth,
      image.naturalHeight,
      options.maxAttempts,
    )
    if (attempts.length === 0) throw new Error('图片尺寸为 0')

    for (let index = 0; index < attempts.length; index += 1) {
      throwIfAborted(options.signal)
      const attempt = attempts[index]
      const canvas = createCanvas(attempt.width, attempt.height)
      const context = canvas.getContext('2d')
      if (!context) throw new Error('浏览器不支持 Canvas 2D')
      context.imageSmoothingEnabled = true
      context.drawImage(image, 0, 0, attempt.width, attempt.height)

      const blob = await canvasToBlob(canvas, 'image/webp', attempt.quality)
      if (blob.type !== 'image/webp') {
        throw new Error('浏览器未生成 WebP 预览')
      }
      if (blob.size <= maxBytes) {
        return {
          blob,
          width: attempt.width,
          height: attempt.height,
          quality: attempt.quality,
          attempts: index + 1,
        }
      }
    }

    throw new Error(`WebP 预览仍超过 ${Math.round(maxBytes / 1024)} KiB`)
  } finally {
    revokeBlobUrl(sourceUrl)
  }
}

function throwIfAborted(signal?: AbortSignal): void {
  if (signal?.aborted) throw new Error('预览生成已取消')
}

function loadImage(src: string, signal?: AbortSignal): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    if (typeof Image === 'undefined') {
      reject(new Error('当前环境不支持图片加载'))
      return
    }
    const image = new Image()
    const cleanup = () => {
      image.onload = null
      image.onerror = null
      signal?.removeEventListener('abort', onAbort)
    }
    const onAbort = () => {
      cleanup()
      reject(new Error('预览生成已取消'))
    }
    image.onload = () => {
      cleanup()
      resolve(image)
    }
    image.onerror = () => {
      cleanup()
      reject(new Error('图片解码失败'))
    }
    signal?.addEventListener('abort', onAbort, { once: true })
    image.decoding = 'async'
    image.src = src
  })
}

function createCanvas(width: number, height: number): HTMLCanvasElement {
  if (typeof document === 'undefined') {
    throw new Error('当前环境没有 document')
  }
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  return canvas
}

function canvasToBlob(
  canvas: HTMLCanvasElement,
  type: string,
  quality: number,
): Promise<Blob> {
  return new Promise((resolve, reject) => {
    if (typeof canvas.toBlob !== 'function') {
      reject(new Error('浏览器不支持 Canvas 导出'))
      return
    }
    canvas.toBlob(
      (blob) => {
        if (blob) resolve(blob)
        else reject(new Error('浏览器未能导出图片预览'))
      },
      type,
      quality,
    )
  })
}
