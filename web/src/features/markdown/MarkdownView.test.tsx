// @vitest-environment jsdom

import { cleanup, render } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'

import { MarkdownView } from './MarkdownView'

afterEach(cleanup)

describe('MarkdownView', () => {
  it('renders basic markdown and keeps the old body class', () => {
    const { container } = render(
      <MarkdownView text={'# 标题\n\n普通段落 **粗体**。'} className="extra" />,
    )

    expect(container.querySelector('.markdown-body.extra')).toBeTruthy()
    expect(container.querySelector('h1')?.textContent).toBe('标题')
    expect(container.textContent).toContain('粗体')
  })

  it('uses Streamdown GFM tables', () => {
    const { container } = render(
      <MarkdownView
        text={'| 名称 | 值 |\n| --- | --- |\n| a | 1 |'}
      />,
    )

    const table = container.querySelector('table')
    expect(table).toBeTruthy()
    expect(table?.textContent).toContain('名称')
    expect(table?.textContent).toContain('a')
  })

  it('uses the official math plugin', () => {
    const { container } = render(<MarkdownView text={'$$x^2$$'} />)

    expect(container.querySelector('.katex')).toBeTruthy()
  })

  it('keeps unsafe links from receiving a javascript href', () => {
    const { container } = render(
      <MarkdownView text={'[危险](javascript:alert(1))'} />,
    )

    expect(container.querySelector('a[href^="javascript:"]')).toBeNull()
  })

  it('relies on Streamdown default HTML sanitization', () => {
    const { container } = render(
      <MarkdownView text={'before\n\n<script>alert(1)</script>\n\nafter'} />,
    )

    expect(container.querySelector('script')).toBeNull()
  })

  it('does not enable the typing animation in streaming mode', () => {
    const { container } = render(
      <MarkdownView text={'**流式**'} streaming />,
    )

    expect(container.querySelector('[data-sd-animate]')).toBeNull()
  })

  it('is memoized for historical messages', () => {
    expect(
      (MarkdownView as unknown as { $$typeof: symbol }).$$typeof,
    ).toBe(Symbol.for('react.memo'))
  })
})
