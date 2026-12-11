import { memo, type ReactNode } from 'react'
import { CornerDownRight } from 'lucide-react'

import { splitMessageSource } from '@/features/conversation'
import { MarkdownView } from '@/features/markdown'
import { userMessageCutIn } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import { cn } from '@/lib/utils'
import type { Message } from '@/types/contract'

import { MobileMediaList } from './MobileMedia'
import { formatTime, MESSAGE_LABELS, previewLine } from './messageFormat'

function UserMessageContent({ text }: { text: string }) {
  const { source, body } = splitMessageSource(text)
  return (
    <>
      {source && <div className="m-msg__source">{source}</div>}
      {body && <div className="m-msg__text">{body}</div>}
    </>
  )
}

/** 折叠块：思考过程、工具调用与工具结果默认收起，点按展开。 */
function Fold({ kind, summary, children }: { kind: 'cot' | 'tool'; summary: string; children: ReactNode }) {
  return (
    <details className={cn('m-fold', kind === 'cot' && 'm-fold--cot')}>
      <summary>{kind === 'tool' ? <span className="m-fold__preview">{summary}</span> : summary}</summary>
      {children}
    </details>
  )
}

function MessageBody({ message }: { message: Message }) {
  switch (message.messageType) {
    case 'User':
      return <UserMessageContent text={message.text ?? ''} />
    case 'Cot':
      return (
        <Fold kind="cot" summary="思考过程">
          <div className="m-fold__body">
            <MarkdownView text={message.text ?? ''} />
          </div>
        </Fold>
      )
    case 'ToolCall':
      return (
        <Fold kind="tool" summary={previewLine(message.toolArguments) || '无参数'}>
          <code className="m-fold__code">{message.toolCallId}</code>
          <pre className="m-fold__pre">{message.toolArguments}</pre>
        </Fold>
      )
    case 'ToolResult':
      return (
        <Fold kind="tool" summary={previewLine(message.text) || '无内容'}>
          <pre className="m-fold__pre">{message.text}</pre>
        </Fold>
      )
    case 'System':
      return <div className="m-msg__system">{message.text}</div>
    default:
      return <MarkdownView text={message.text ?? ''} />
  }
}

export interface MobileMessageCardProps {
  message: Message
  /** 仍在 inbox 中、尚未被 Agent 处理的待发送消息。 */
  inbox?: boolean
  onError(message: string): void
}

export const MobileMessageCard = memo(function MobileMessageCard({ message, inbox = false, onError }: MobileMessageCardProps) {
  const { messageType } = message
  const label = inbox ? '待发送' : messageType === 'ToolCall' ? (message.toolName ?? MESSAGE_LABELS.ToolCall) : MESSAGE_LABELS[messageType]

  async function cutIn() {
    try {
      await userMessageCutIn(message.id)
    } catch (error) {
      onError(`插队失败：${errorMessage(error)}`)
    }
  }

  return (
    <article className={cn('m-msg', `m-msg--${messageType.toLowerCase()}`, inbox && 'm-msg--inbox')} data-message-id={message.id} data-inbox={inbox}>
      <header className="m-msg__meta">
        <span>{label}</span>
        <time>{formatTime(message.createdAt)}</time>
        {inbox && !message.cutIn ? (
          <button type="button" className="m-msg__cut" onClick={() => void cutIn()}>
            <CornerDownRight aria-hidden="true" />
            插队
          </button>
        ) : null}
      </header>
      <MessageBody message={message} />
      <MobileMediaList medias={message.medias} />
    </article>
  )
})
