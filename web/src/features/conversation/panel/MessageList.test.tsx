import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { createInitialConversationState } from '../model'
import type { ConversationStore } from '../store'
import { MessageCard, MessageList } from './MessageList'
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

describe('MessageList scroll lock', () => {
  function setup(followOutput: boolean) {
    const store = {
      setFollowOutput: vi.fn(),
      loadOlderHistory: vi.fn(async () => false),
    } as unknown as ConversationStore
    const state = { ...createInitialConversationState('agent-1'), followOutput }
    const result = render(<MessageList store={store} state={state} onError={vi.fn()} />)
    const viewport = result.container.querySelector<HTMLDivElement>('.message-viewport')
    if (!viewport) throw new Error('viewport not found')
    let scrollHeight = 1200
    Object.defineProperty(viewport, 'scrollHeight', { configurable: true, get: () => scrollHeight })
    Object.defineProperty(viewport, 'clientHeight', { configurable: true, value: 400 })
    // 让布局 effect 在真实尺寸下记录一次程序化贴底位置。
    result.rerender(<MessageList store={store} state={state} onError={vi.fn()} />)
    return { ...result, store, viewport, setScrollHeight: (value: number) => (scrollHeight = value) }
  }

  it('锁定在底部时不显示滚动到底部图标', () => {
    setup(true)
    expect(screen.queryByRole('button', { name: '滚动到底部' })).toBeNull()
  })

  it('上翻后显示图标，点击滚到底部并重新锁定', () => {
    const value = setup(true)
    value.viewport.scrollTop = 200
    fireEvent.scroll(value.viewport)
    expect(value.store.setFollowOutput).toHaveBeenCalledWith(false)

    value.rerender(<MessageList store={value.store} state={{ ...createInitialConversationState('agent-1'), followOutput: false }} onError={vi.fn()} />)
    const button = screen.getByRole('button', { name: '滚动到底部' })
    fireEvent.click(button)
    expect(value.viewport.scrollTop).toBe(800)
    expect(value.store.setFollowOutput).toHaveBeenCalledWith(true)
  })
})
