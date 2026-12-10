import type { Agent, Modality, Model, Provider } from './types'

const MODALITY_LABELS: Record<Modality, string> = {
  Text: '文本',
  Image: '图片',
  Video: '视频',
  Audio: '音频',
}

const ATTACHMENT_MODALITIES: readonly Modality[] = ['Image', 'Video', 'Audio']

export function modalityLabel(modality: Modality): string {
  return MODALITY_LABELS[modality]
}

export function findAgentModel(
  providers: readonly Provider[],
  agent: Agent,
): Model | undefined {
  return providers
    .find((provider) => provider.id === agent.providerId)
    ?.models.find((model) => model.id === agent.modelId)
}

/**
 * 只把真正的媒体 MIME 映射为模态。
 *
 * `Text` 表示模型的提示词输入能力，不代表模型支持上传文本文件。因此
 * `text/plain` 等非媒体类型不会被当作可上传附件。
 */
export function mediaModality(mime: string): Modality | null {
  const normalized = mime.toLowerCase()
  if (normalized.startsWith('image/')) return 'Image'
  if (normalized.startsWith('video/')) return 'Video'
  if (normalized.startsWith('audio/')) return 'Audio'
  return null
}

export function supportedAttachmentModalities(
  providers: readonly Provider[],
  agent: Agent,
): Modality[] {
  const model = findAgentModel(providers, agent)
  if (!model) return []
  return ATTACHMENT_MODALITIES.filter((modality) =>
    model.inputModalities.includes(modality),
  )
}

/** 直接用于 `<input type="file" accept>` 的逗号分隔 MIME 列表。 */
export function acceptedMimeTypes(providers: readonly Provider[], agent: Agent): string {
  return supportedAttachmentModalities(providers, agent)
    .map((modality) => `${modality.toLowerCase()}/*`)
    .join(',')
}

export function attachmentCapabilityLabel(
  providers: readonly Provider[],
  agent: Agent,
): string {
  const model = findAgentModel(providers, agent)
  if (!model) return '正在加载模型能力信息…'
  const modalities = supportedAttachmentModalities(providers, agent)
  if (modalities.length === 0) {
    return '当前模型仅支持文本输入，不能添加媒体附件'
  }
  return `当前模型支持：${modalities.map(modalityLabel).join('、')}`
}

/**
 * 返回附件校验错误；`null` 表示可以添加。
 */
export function validateAttachment(
  providers: readonly Provider[],
  agent: Agent,
  file: File,
): string | null {
  const model = findAgentModel(providers, agent)
  if (!model) return '模型能力信息尚未加载，暂时不能添加附件'

  const modality = mediaModality(file.type)
  if (!modality) {
    return `无法识别 ${file.name} 的媒体模态（MIME：${file.type || '空'}）`
  }
  if (!model.inputModalities.includes(modality)) {
    return `模型“${model.name}”不支持${modalityLabel(modality)}附件：${file.name}`
  }
  return null
}

/** SVG 可能引用外部资源，保留原文件但不通过 canvas 解析。 */
export function shouldGeneratePreview(file: File): boolean {
  return file.type.startsWith('image/') && file.type !== 'image/svg+xml'
}

export function mediaKind(mime: string): 'image' | 'video' | 'audio' | 'file' {
  const normalized = mime.toLowerCase()
  if (normalized.startsWith('image/')) return 'image'
  if (normalized.startsWith('video/')) return 'video'
  if (normalized.startsWith('audio/')) return 'audio'
  return 'file'
}

export function formatBytes(bytes: number): string {
  const units = ['B', 'KiB', 'MiB', 'GiB']
  let size = Math.max(0, bytes)
  let unit = 0
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024
    unit += 1
  }
  return unit === 0 ? `${Math.round(size)} B` : `${size.toFixed(1)} ${units[unit]}`
}
