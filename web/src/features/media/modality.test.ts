import { describe, expect, it } from 'vitest'
import type { Agent, Modality, Model, Provider } from '@/types/contract'
import { acceptedMimeTypes, attachmentCapabilityLabel, formatBytes, mediaKind, shouldGeneratePreview, validateAttachment } from './modality'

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
  it('does not treat Text capability as file upload support', () => {
    const providers = [provider(['Text'])]
    expect(validateAttachment(providers, agent(), file('notes.txt', 'text/plain'))).toContain('无法识别')
    expect(validateAttachment(providers, agent(), file('photo.png', 'image/png'))).toContain('不支持图片附件')
    expect(acceptedMimeTypes(providers, agent())).toBe('')
  })

  it('accepts only modalities declared by the selected model', () => {
    const imageOnly = [provider(['Text', 'Image'])]
    expect(validateAttachment(imageOnly, agent(), file('photo.png', 'image/png'))).toBeNull()
    expect(validateAttachment(imageOnly, agent(), file('clip.mp4', 'video/mp4'))).toContain('不支持视频附件')
    expect(validateAttachment(imageOnly, agent(), file('voice.mp3', 'audio/mpeg'))).toContain('不支持音频附件')
    expect(acceptedMimeTypes(imageOnly, agent())).toBe('image/*')
    expect(attachmentCapabilityLabel(imageOnly, agent())).toBe('当前模型支持：图片')
  })

  it('lists every supported media modality', () => {
    const providers = [provider(['Text', 'Image', 'Video', 'Audio'])]
    expect(acceptedMimeTypes(providers, agent())).toBe('image/*,video/*,audio/*')
    expect(attachmentCapabilityLabel(providers, agent())).toBe('当前模型支持：图片、视频、音频')
  })

  it('reports missing model metadata and text-only capability', () => {
    const textOnly = [provider(['Text'])]
    const missing: Agent = { providerId: 'missing', modelId: 'missing' } as Agent
    expect(validateAttachment(textOnly, missing, file('a.png', 'image/png'))).toContain('模型能力信息尚未加载')
    expect(attachmentCapabilityLabel(textOnly, missing)).toBe('正在加载模型能力信息…')
    expect(attachmentCapabilityLabel(textOnly, agent())).toBe('当前模型仅支持文本输入，不能添加媒体附件')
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
