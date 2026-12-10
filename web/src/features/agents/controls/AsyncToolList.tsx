import { useState } from 'react'
import { X } from 'lucide-react'

import { Button } from '@/components/ui'
import { cancelAsyncTool } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import type { AsyncToolCallInfo } from '@/types/contract'

/** 正在后台运行的异步工具；可以逐个取消。 */
export function AsyncToolList({ agentId, calls, onError }: { agentId: string; calls: readonly AsyncToolCallInfo[]; onError(message: string): void }) {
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
    <div className="async-tool-list">
      {calls.map((call) => (
        <div className="async-tool-item" key={call.asyncToolExecutionId}>
          <div className="async-tool-copy">
            <strong>{call.toolName}</strong>
            <span>异步执行中</span>
            <code title={call.asyncToolExecutionId}>{call.toolParameter}</code>
          </div>
          <Button variant="outline" size="sm" aria-label={`取消 ${call.toolName}`} disabled={cancelling !== null} onClick={() => void cancel(call.asyncToolExecutionId)}>
            <X />
            {cancelling === call.asyncToolExecutionId ? '取消中…' : '取消'}
          </Button>
        </div>
      ))}
    </div>
  )
}
