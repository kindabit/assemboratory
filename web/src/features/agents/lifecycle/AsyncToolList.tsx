import { useState } from 'react'
import { X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { cancelAsyncTool } from '@/lib/api'
import type { AsyncToolCallInfo } from '@/types/contract'

export function AsyncToolList({ agentId, calls, onError }: { agentId: string; calls: readonly AsyncToolCallInfo[]; onError(message: string): void }) {
  const [cancelling, setCancelling] = useState<string | null>(null)
  if (calls.length === 0) return null
  async function cancel(id: string) {
    setCancelling(id)
    try { await cancelAsyncTool(agentId, id) }
    catch (error) { onError(`取消异步工具失败：${error instanceof Error ? error.message : String(error)}`) }
    finally { setCancelling(null) }
  }
  return <div className="async-tool-list">{calls.map((call) => <div className="async-tool-item" key={call.asyncToolExecutionId}>
    <div><strong>{call.toolName}</strong><span>异步执行中</span><code title={call.asyncToolExecutionId}>{call.toolParameter}</code></div>
    <Button variant="outline" size="sm" aria-label={`取消 ${call.toolName}`} disabled={cancelling !== null} onClick={() => void cancel(call.asyncToolExecutionId)}><X />取消</Button>
  </div>)}</div>
}
