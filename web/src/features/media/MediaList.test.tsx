import { describe, expect, it } from 'vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MediaList } from './MediaList'
import type { Media } from '@/types/contract'

function media(overrides: Partial<Media>): Media {
  return {
    id: 'media-1',
    position: 0,
    mime: 'image/png',
    size: 2048,
    hasPreview: true,
    ...overrides,
  }
}

describe('MediaList', () => {
  it('renders image thumbnails from the preview endpoint and previews the original', async () => {
    render(
      <MediaList
        medias={[
          media({ id: 'image/1', mime: 'image/png', size: 2048, hasPreview: true }),
        ]}
      />,
    )

    const thumbnail = screen.getByRole('img', { name: '附件 image/1 预览' })
    expect(thumbnail.getAttribute('src')).toContain(
      '/blob/get-preview/image%2F1',
    )

    fireEvent.click(screen.getByRole('button', { name: '预览附件 image/1' }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('附件预览')).toBeInTheDocument()

    const original = within(dialog).getByRole('img', { name: '附件 image/1' })
    expect(original.getAttribute('src')).toContain(
      '/blob/get-media/image%2F1',
    )

    const download = within(dialog).getByRole('link', { name: /下载/ })
    expect(download).toHaveAttribute(
      'href',
      expect.stringContaining('/blob/get-media/image%2F1'),
    )
    expect(download).toHaveAttribute('download', '附件 image/1')
  })

  it('renders video and audio thumbnails with original media sources', () => {
    const { container } = render(
      <MediaList
        medias={[
          media({ id: 'video-1', mime: 'video/mp4', hasPreview: false }),
          media({ id: 'audio-1', mime: 'audio/mpeg', hasPreview: false }),
        ]}
      />,
    )

    const video = container.querySelector('video')
    expect(video).not.toBeNull()
    expect(video?.getAttribute('src')).toContain('/blob/get-media/video-1')
    expect(screen.getByRole('button', { name: '预览附件 audio-1' })).toBeInTheDocument()
  })

  it('renders nothing for an empty media list', () => {
    const { container } = render(<MediaList medias={[]} />)
    expect(container).toBeEmptyDOMElement()
  })

  it('opens unsupported previews without embedding them', async () => {
    render(
      <MediaList
        medias={[media({ id: 'bin-1', mime: 'application/zip', hasPreview: false })]}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: '预览附件 bin-1' }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('此类型无法内嵌预览')).toBeInTheDocument()
    await waitFor(() => expect(dialog).toBeInTheDocument())
  })
})
