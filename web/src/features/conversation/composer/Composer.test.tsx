import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import type { Agent, Modality, Provider } from '@/types/contract'
import { DEFAULT_EDITOR_SETTINGS } from '@/features/settings/editorSettings'
import { generateWebPPreview } from '@/features/media/preview'
import { Composer } from './Composer'
import type { ComposerProps, ComposerSubmission } from './types'

vi.mock('@/features/media/preview', async (importOriginal) => {
  const actual =
    await importOriginal<typeof import('@/features/media/preview')>()
  return {
    ...actual,
    generateWebPPreview: vi.fn(),
  }
})

const mockedGeneratePreview = vi.mocked(generateWebPPreview)

function makeProvider(
  modalities: Modality[] = ['Text', 'Image', 'Audio'],
): Provider {
  return {
    id: 'provider',
    name: '测试供应商',
    models: [
      {
        id: 'model',
        name: '测试模型',
        formats: ['OpenAIChatCompletions'],
        presets: ['Off'],
        inputModalities: modalities,
        outputModalities: ['Text'],
        contextLimit: 0,
      },
    ],
  }
}

const agent = { id: 'agent', providerId: 'provider', modelId: 'model' } as Agent

function renderComposer(
  overrides: Partial<ComposerProps> & { onSubmit?: ComposerProps['onSubmit'] } = {},
) {
  const onSubmit =
    overrides.onSubmit ?? vi.fn(async (_submission: ComposerSubmission) => {})
  const props: ComposerProps = {
    agent,
    providers: [makeProvider()],
    settings: DEFAULT_EDITOR_SETTINGS,
    onSubmit,
    ...overrides,
  }
  return { ...render(<Composer {...props} />), onSubmit }
}

function textarea(): HTMLTextAreaElement {
  return screen.getByTestId('composer-textarea') as HTMLTextAreaElement
}

beforeEach(() => {
  mockedGeneratePreview.mockImplementation(() => new Promise(() => {}))
})

describe('Composer', () => {
  it('sends with Ctrl/Cmd + Enter and clears on success by default', async () => {
    const { onSubmit } = renderComposer()
    const field = textarea()

    fireEvent.change(field, { target: { value: 'hello' } })
    fireEvent.keyDown(field, { key: 'Enter' })
    expect(onSubmit).not.toHaveBeenCalled()

    fireEvent.keyDown(field, { key: 'Enter', ctrlKey: true })
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1))
    expect(vi.mocked(onSubmit).mock.calls[0]?.[0]).toMatchObject({
      text: 'hello',
      attachments: [],
    })
    await waitFor(() => expect(field).toHaveValue(''))
  })

  it('sends with Enter and keeps Shift + Enter as newline in enter mode', async () => {
    const { onSubmit } = renderComposer({
      settings: { ...DEFAULT_EDITOR_SETTINGS, sendMode: 'enter' },
    })
    const field = textarea()

    fireEvent.change(field, { target: { value: 'hello' } })
    fireEvent.keyDown(field, { key: 'Enter', shiftKey: true })
    expect(onSubmit).not.toHaveBeenCalled()

    fireEvent.keyDown(field, { key: 'Enter' })
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1))
  })

  it('does not send while an IME composition is active', async () => {
    const { onSubmit } = renderComposer({
      settings: { ...DEFAULT_EDITOR_SETTINGS, sendMode: 'enter' },
    })
    const field = textarea()

    fireEvent.change(field, { target: { value: '你好' } })
    fireEvent.compositionStart(field)
    fireEvent.keyDown(field, { key: 'Enter' })
    expect(onSubmit).not.toHaveBeenCalled()

    fireEvent.compositionEnd(field)
    fireEvent.keyDown(field, { key: 'Enter' })
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1))
  })

  it('inserts spaces or a raw tab at the caret', async () => {
    const { rerender } = renderComposer()
    const field = textarea()

    fireEvent.change(field, { target: { value: 'ab' } })
    field.setSelectionRange(1, 1)
    fireEvent.keyDown(field, { key: 'Tab' })
    await waitFor(() => expect(field).toHaveValue('a    b'))
    await waitFor(() => expect(field.selectionStart).toBe(5))

    rerender(
      <Composer
        agent={agent}
        providers={[makeProvider()]}
        settings={{
          ...DEFAULT_EDITOR_SETTINGS,
          tabMode: 'tab',
          spaceCount: 2,
        }}
        onSubmit={vi.fn(async () => {})}
      />,
    )
    fireEvent.change(field, { target: { value: 'ab' } })
    field.setSelectionRange(1, 1)
    fireEvent.keyDown(field, { key: 'Tab' })
    await waitFor(() => expect(field).toHaveValue('a\tb'))
  })

  it('keeps the draft and shows an error when sending fails', async () => {
    const onSubmit = vi.fn(async () => {
      throw new Error('network down')
    })
    renderComposer({ onSubmit })
    const field = textarea()

    fireEvent.change(field, { target: { value: 'please retry' } })
    fireEvent.keyDown(field, { key: 'Enter', metaKey: true })

    const alert = await screen.findByTestId('composer-error')
    expect(alert).toHaveTextContent('network down')
    expect(field).toHaveValue('please retry')
  })

  it('adds an accepted attachment and includes it in the submission', async () => {
    const { onSubmit } = renderComposer()
    const audio = new File(['audio'], 'voice.mp3', { type: 'audio/mpeg' })

    fireEvent.change(screen.getByTestId('composer-file-input'), {
      target: { files: [audio] },
    })
    expect(await screen.findByTestId('composer-attachment')).toHaveTextContent(
      'voice.mp3',
    )

    const field = textarea()
    fireEvent.change(field, { target: { value: 'listen' } })
    fireEvent.keyDown(field, { key: 'Enter', ctrlKey: true })

    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1))
    const submission = vi.mocked(onSubmit).mock.calls[0]?.[0] as ComposerSubmission
    expect(submission.attachments).toHaveLength(1)
    expect(submission.attachments[0]?.file).toBe(audio)

    await waitFor(() =>
      expect(screen.queryByTestId('composer-attachment')).not.toBeInTheDocument(),
    )
  })

  it('rejects attachments not declared by the model', async () => {
    renderComposer({ providers: [makeProvider(['Text', 'Image'])] })
    const audio = new File(['audio'], 'voice.mp3', { type: 'audio/mpeg' })

    fireEvent.change(screen.getByTestId('composer-file-input'), {
      target: { files: [audio] },
    })

    const error = await screen.findByTestId('composer-error')
    expect(error).toHaveTextContent('不支持音频附件')
    expect(screen.queryByTestId('composer-attachment')).not.toBeInTheDocument()
  })

  it('blocks sending while a WebP preview is being generated and allows removal', async () => {
    const { onSubmit } = renderComposer()
    const image = new File(['image'], 'photo.png', { type: 'image/png' })

    fireEvent.change(screen.getByTestId('composer-file-input'), {
      target: { files: [image] },
    })
    expect(await screen.findByTestId('composer-preparing')).toBeInTheDocument()

    const field = textarea()
    fireEvent.change(field, { target: { value: 'look' } })
    expect(screen.getByTestId('composer-send')).toBeDisabled()

    fireEvent.keyDown(field, { key: 'Enter', ctrlKey: true })
    expect(await screen.findByTestId('composer-error')).toHaveTextContent(
      '预览仍在生成',
    )
    expect(onSubmit).not.toHaveBeenCalled()

    const remove = screen.getByRole('button', { name: '移除附件 photo.png' })
    expect(remove).toBeEnabled()
    fireEvent.click(remove)
    await waitFor(() =>
      expect(screen.queryByTestId('composer-attachment')).not.toBeInTheDocument(),
    )
    expect(screen.queryByTestId('composer-preparing')).not.toBeInTheDocument()
  })
})
