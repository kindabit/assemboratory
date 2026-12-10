import { describe, expect, it } from 'vitest'
import {
  acceptedMimeTypes,
  attachmentCapabilityLabel,
  formatBytes,
  mediaKind,
  mediaModality,
  shouldGeneratePreview,
  supportedAttachmentModalities,
  validateAttachment,
} from '../modality'
import {
  INITIAL_PREVIEW_QUALITY,
  MAX_PREVIEW_BYTES,
  MAX_PREVIEW_EDGE,
  PREVIEW_MAX_ATTEMPTS,
  planPreviewAttempts,
} from '../preview'
import type { Agent, Modality, Model, Provider } from '../types'

function model(id: string, name: string, inputModalities: Modality[]): Model {
  return {
    id,
    name,
    inputModalities,
    formats: ['OpenAIChatCompletions'],
    presets: ['Off'],
    outputModalities: ['Text'],
    contextLimit: 0,
  }
}

function provider(modalities: Modality[]): Provider {
  return {
    id: 'provider',
    name: '测试供应商',
    models: [model('model', '测试模型', modalities)],
  }
}

function agent(): Agent {
  return { providerId: 'provider', modelId: 'model' } as Agent
}

function file(name: string, type: string): File {
  return new File(['x'], name, { type })
}

describe('media modality validation', () => {
  it('maps only media MIME types to modalities', () => {
    expect(mediaModality('image/png')).toBe('Image')
    expect(mediaModality('video/mp4')).toBe('Video')
    expect(mediaModality('audio/mpeg')).toBe('Audio')
    expect(mediaModality('text/plain')).toBeNull()
    expect(mediaModality('application/pdf')).toBeNull()
    expect(mediaModality('')).toBeNull()
  })

  it('does not treat Text capability as file upload support', () => {
    const providers = [provider(['Text'])]
    expect(validateAttachment(providers, agent(), file('notes.txt', 'text/plain'))).toContain(
      '无法识别',
    )
    expect(validateAttachment(providers, agent(), file('photo.png', 'image/png'))).toContain(
      '不支持图片附件',
    )
    expect(supportedAttachmentModalities(providers, agent())).toEqual([])
    expect(acceptedMimeTypes(providers, agent())).toBe('')
  })

  it('accepts only modalities declared by the selected model', () => {
    const imageOnly = [provider(['Text', 'Image'])]
    expect(validateAttachment(imageOnly, agent(), file('photo.png', 'image/png'))).toBeNull()
    expect(validateAttachment(imageOnly, agent(), file('clip.mp4', 'video/mp4'))).toContain(
      '不支持视频附件',
    )
    expect(validateAttachment(imageOnly, agent(), file('voice.mp3', 'audio/mpeg'))).toContain(
      '不支持音频附件',
    )
    expect(acceptedMimeTypes(imageOnly, agent())).toBe('image/*')
    expect(attachmentCapabilityLabel(imageOnly, agent())).toBe('当前模型支持：图片')
  })

  it('lists every supported media modality', () => {
    const providers = [provider(['Text', 'Image', 'Video', 'Audio'])]
    expect(supportedAttachmentModalities(providers, agent())).toEqual([
      'Image',
      'Video',
      'Audio',
    ])
    expect(acceptedMimeTypes(providers, agent())).toBe(
      'image/*,video/*,audio/*',
    )
  })

  it('reports missing model metadata and text-only capability', () => {
    const textOnly = [provider(['Text'])]
    const missing: Agent = { providerId: 'missing', modelId: 'missing' } as Agent
    expect(validateAttachment(textOnly, missing, file('a.png', 'image/png'))).toContain(
      '模型能力信息尚未加载',
    )
    expect(attachmentCapabilityLabel(textOnly, missing)).toBe(
      '正在加载模型能力信息…',
    )
    expect(attachmentCapabilityLabel(textOnly, agent())).toBe(
      '当前模型仅支持文本输入，不能添加媒体附件',
    )
  })

  it('skips canvas preview for SVG and non-image files', () => {
    expect(shouldGeneratePreview(file('photo.png', 'image/png'))).toBe(true)
    expect(shouldGeneratePreview(file('vector.svg', 'image/svg+xml'))).toBe(false)
    expect(shouldGeneratePreview(file('clip.mp4', 'video/mp4'))).toBe(false)
  })

  it('classifies media and formats byte sizes', () => {
    expect(mediaKind('image/png')).toBe('image')
    expect(mediaKind('video/mp4')).toBe('video')
    expect(mediaKind('audio/mpeg')).toBe('audio')
    expect(mediaKind('application/octet-stream')).toBe('file')
    expect(formatBytes(512)).toBe('512 B')
    expect(formatBytes(512 * 1024)).toBe('512.0 KiB')
  })
})

describe('WebP preview plan', () => {
  it('uses the documented limits', () => {
    expect(MAX_PREVIEW_EDGE).toBe(640)
    expect(MAX_PREVIEW_BYTES).toBe(512 * 1024)
    expect(INITIAL_PREVIEW_QUALITY).toBe(0.82)
    expect(PREVIEW_MAX_ATTEMPTS).toBe(5)
  })

  it('starts at 640px longest edge and degrades quality at most five times', () => {
    const attempts = planPreviewAttempts(1280, 720)
    expect(attempts).toHaveLength(5)
    expect(attempts[0]).toEqual({
      width: 640,
      height: 360,
      maxEdge: 640,
      quality: 0.82,
    })
    expect(attempts.map((attempt) => attempt.quality)).toEqual([
      0.82, 0.7, 0.58, 0.5, 0.5,
    ])
    for (const attempt of attempts) {
      expect(Math.max(attempt.width, attempt.height)).toBeLessThanOrEqual(640)
      expect(attempt.width).toBeGreaterThan(0)
      expect(attempt.height).toBeGreaterThan(0)
    }
  })

  it('never upscales small images', () => {
    const attempts = planPreviewAttempts(100, 50)
    expect(attempts[0]).toMatchObject({ width: 100, height: 50, maxEdge: 640 })
    expect(attempts.every((attempt) => attempt.width <= 100)).toBe(true)
  })

  it('returns no attempt for invalid dimensions', () => {
    expect(planPreviewAttempts(0, 100)).toEqual([])
    expect(planPreviewAttempts(100, -1)).toEqual([])
  })
})
