import { describe, expect, it } from 'vitest'
import { splitMessageSource } from './messageContent'

describe('splitMessageSource', () => {
  it('separates the real-user provenance line from Markdown', () => {
    expect(splitMessageSource('（真实用户）\n**body**')).toEqual({ source: '（真实用户）', body: '**body**' })
  })

  it('handles CRLF and agent/tool provenance', () => {
    expect(splitMessageSource('（智能体：上级/parent）\r\nwork')).toEqual({ source: '（智能体：上级/parent）', body: 'work' })
    expect(splitMessageSource('（异步工具）\n（工具执行成功：shell/test）')).toEqual({ source: '（异步工具）', body: '（工具执行成功：shell/test）' })
  })

  it('does not reinterpret ordinary Markdown or provenance outside the first line', () => {
    const markdown = '# Heading\n（真实用户）\nbody'
    expect(splitMessageSource(markdown)).toEqual({ source: null, body: markdown })
    expect(splitMessageSource('（真实用户）')).toEqual({ source: null, body: '（真实用户）' })
  })

  it('allows an empty body after the source line', () => {
    expect(splitMessageSource('（真实用户）\n')).toEqual({ source: '（真实用户）', body: '' })
  })
})
