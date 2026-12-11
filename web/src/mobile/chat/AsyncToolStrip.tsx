import { useState } from 'react'
import { X } from 'lucide-react'

import { cancelAsyncTool } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import { TouchIconButton } from '@/mobile/components/TouchButton'
import type { AsyncToolCallInfo } from '@/types/contract'

interface AsyncToolStripProps {
  agentId: string
  calls: readonly AsyncToolCallInfo[]
  onError(message: string): void
}

/** 正在后台运行的异步工具；可以逐个取消。 */
export function AsyncToolStrip({ agentId, calls, onError }: AsyncToolStripProps) {
  const [cancelling, setCancelling] = useState<string | null>(null)

  if (calls.length === 0) {
    return null
  }

  async function cancel(id: string) {
    setCancelling(id)
    try {
      await cancelAsyncTool(agentId, id)
    } catch (error) {
      onError(`取消异步工具失败：${errorMessage(error)}`)
    } finally {
      setCancelling(null)
    }
  }

  return (
    <div className="m-async">
      {calls.map((call) => (
        <div className="m-async__item" key={call.asyncToolExecutionId}>
          <div className="m-async__copy">
            <strong>{call.toolName}</strong>
            <span>异步执行中</span>
            <code title={call.toolParameter}>{call.toolParameter}</code>
          </div>
          <TouchIconButton label={`取消 ${call.toolName}`} disabled={cancelling !== null} onClick={() => void cancel(call.asyncToolExecutionId)}>
            <X aria-hidden="true" />
          </TouchIconButton>
        </div>
      ))}
    </div>
  )
}
