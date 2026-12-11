import { useEffect, useLayoutEffect, useMemo, useRef } from 'react'
import { ArrowDown, ArrowDownToLine, History } from 'lucide-react'

import { EmptyState, Spinner } from '@/components/ui'
import type { ConversationState } from '@/features/conversation/model'
import type { ConversationStore } from '@/features/conversation/store/conversationStore'
import { TouchButton } from '@/mobile/components/TouchButton'

import { MobileLiveResponse } from './LiveResponse'
import { MobileMessageCard } from './MessageCard'

export interface MessageListProps {
  store: ConversationStore
  state: ConversationState
  onError(message: string): void
}

/** 对话消息区：贴底跟随、加载更早消息与实时输出。 */
export function MessageList({ store, state, onError }: MessageListProps) {
  const viewport = useRef<HTMLDivElement>(null)
  const { messages, inboxIds } = useMemo(() => {
    const merged = [...state.messages, ...state.inbox].sort((left, right) => left.createdAt - right.createdAt || left.id - right.id)
    return { messages: merged, inboxIds: new Set(state.inbox.map((item) => item.id)) }
  }, [state.messages, state.inbox])

  useLayoutEffect(() => {
    const node = viewport.current
    if (node && state.followOutput) node.scrollTop = node.scrollHeight
  }, [state.followOutput, state.messageVersion, state.live])

  useEffect(() => {
    const node = viewport.current
    if (!node || typeof ResizeObserver === 'undefined') return
    // 输入法弹出、输入框长高都会让可视区域骤变；仍在贴底时把最新消息留在输入法上方。
    const observer = new ResizeObserver(() => {
      if (store.getSnapshot().followOutput) node.scrollTop = node.scrollHeight
    })
    observer.observe(node)
    return () => observer.disconnect()
  }, [store])

  async function loadHistory() {
    const node = viewport.current
    const before = state.history.oldestMessageId
    if (!node || before === null || state.history.loading) return
    const selector = `[data-message-id="${before}"][data-inbox="false"]`
    const anchor = node.querySelector(selector)
    const previousTop = anchor?.getBoundingClientRect().top
    const previousScroll = node.scrollTop
    await store.loadOlderHistory()
    requestAnimationFrame(() => {
      const nextAnchor = node.querySelector(selector)
      if (nextAnchor && previousTop !== undefined) {
        const delta = nextAnchor.getBoundingClientRect().top - previousTop
        node.scrollTop = previousScroll + delta
      }
    })
  }

  const jumpToLatest = () => {
    const node = viewport.current
    if (node) node.scrollTop = node.scrollHeight
  }

  return (
    <div className="m-chat__stream">
      <div
        className="m-chat__viewport"
        ref={viewport}
        onScroll={(event) => {
          const node = event.currentTarget
          store.setFollowOutput(node.scrollHeight - node.scrollTop - node.clientHeight < 64)
        }}
      >
        <div className="m-chat__column">
          {state.history.hasMore ? (
            <TouchButton variant="ghost" className="m-chat__history" disabled={state.history.loading} onClick={() => void loadHistory()}>
              {state.history.loading ? <Spinner /> : <History aria-hidden="true" />}
              {state.history.loading ? '读取中…' : '加载更早消息'}
            </TouchButton>
          ) : null}
          {state.history.error ? <p className="m-msg__error">{state.history.error}</p> : null}
          {messages.length === 0 && !state.live.hasContent ? (
            <EmptyState icon={<ArrowDownToLine />} title="从一个想法开始" description="发送消息，或让 Agent 在当前工作目录中执行一项任务。" className="m-empty" />
          ) : null}
          {messages.map((message) => {
            const inbox = inboxIds.has(message.id)
            return <MobileMessageCard key={`${inbox ? 'inbox' : 'message'}-${message.id}`} message={message} inbox={inbox} onError={onError} />
          })}
          <MobileLiveResponse live={state.live} />
        </div>
      </div>

      {!state.followOutput ? (
        <button type="button" className="m-chat__jump" aria-label="跳到最新消息" onClick={jumpToLatest}>
          <ArrowDown aria-hidden="true" />
        </button>
      ) : null}
    </div>
  )
}
