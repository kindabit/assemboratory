import { render } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { MessageCard } from './MessageList'
import type { Message } from '@/types/contract'

function userMessage(text: string): Message {
  return {
    id: 1,
    agentId: 'agent-1',
    cutIn: false,
    messageType: 'User',
    text,
    toolCallId: null,
    toolName: null,
    toolArguments: null,
    asyncToolExecutionId: null,
    createdAt: 0,
    medias: [],
  }
}

describe('MessageCard user provenance', () => {
  it('renders the source and plain-text body as separate blocks', () => {
    const { container } = render(<MessageCard message={userMessage('（真实用户）\n请输出 **Markdown**')} onError={vi.fn()} />)
    const source = container.querySelector('.message-source')
    const body = container.querySelector('.message-user-text')
    expect(source).toHaveTextContent('（真实用户）')
    expect(body).toHaveTextContent('请输出 **Markdown**')
    expect(body?.textContent).toBe('请输出 **Markdown**')
    expect(container.querySelector('.markdown-body')).toBeNull()
    expect(container.querySelector('strong')).toBeNull()
    expect(source?.nextElementSibling).toBe(body)
  })

  it('leaves ordinary user text and Markdown markers untouched', () => {
    const { container } = render(<MessageCard message={userMessage('# 标题\n（真实用户）')} onError={vi.fn()} />)
    expect(container.querySelector('.message-source')).toBeNull()
    expect(container.querySelector('.message-user-text')?.textContent).toBe('# 标题\n（真实用户）')
    expect(container.querySelector('h1')).toBeNull()
  })
})
