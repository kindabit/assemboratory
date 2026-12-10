import { Activity, Plus, Settings2, SlidersHorizontal, Sparkle } from 'lucide-react'

import { Starfield } from '@/app/atmosphere/Starfield'
import { Button, connectionLabel, connectionTone, StatusDot } from '@/components/ui'
import { AgentList } from '@/features/agents'

import { useWorkspace } from './workspaceContext'
import type { WorkspaceDialogActions } from './dialogs'

/** 开发时 API 由 Vite 代理到本地后端；生产环境与页面同源。 */
const SERVER_ADDRESS = import.meta.env.DEV ? '127.0.0.1:4000' : window.location.host

/** 左侧导航：品牌、新建与预设、Agent 列表、连接状态与全局入口。 */
export function Sidebar({ dialogs }: { dialogs: WorkspaceDialogActions }) {
  const { workspace, agents, openAgentIds, serverConnection } = useWorkspace()

  return (
    <aside className="workspace-sidebar">
      <Starfield width={320} height={2000} count={38} seed={11} />

      <div className="workspace-brand">
        <span className="brand-mark">
          <Sparkle aria-hidden="true" />
        </span>
        <div>
          <strong>Assemboratory</strong>
          <small>多 Agent 工作台</small>
        </div>
      </div>

      <div className="sidebar-actions">
        <Button onClick={dialogs.openCreate}>
          <Plus />
          新建 Agent
        </Button>
        <Button variant="outline" onClick={dialogs.openPresets}>
          <SlidersHorizontal />
          预设
        </Button>
      </div>

      <div className="sidebar-section-title">
        <span>AGENT</span>
        <small>{agents.length}</small>
      </div>

      <div className="sidebar-agent-scroll">
        <AgentList
          agents={agents}
          openAgentIds={openAgentIds}
          onOpen={(agentId) => workspace.openAgent(agentId)}
          onClose={(agentId) => workspace.closeAgent(agentId)}
          onOpenFiles={dialogs.openFiles}
          onConfigure={dialogs.openConfig}
          onCacheHeartbeat={dialogs.openCacheHeartbeat}
        />
      </div>

      <div className="sidebar-footer">
        <div className="server-state">
          <StatusDot tone={connectionTone(serverConnection)} pulse={serverConnection === 'connecting' || serverConnection === 'reconnecting'} />
          <div>
            <strong>{connectionLabel(serverConnection)}</strong>
            <small>{SERVER_ADDRESS}</small>
          </div>
        </div>
        <div className="sidebar-footer-actions">
          <Button variant="ghost" size="sm" onClick={dialogs.openUsage}>
            <Activity />
            用量统计
          </Button>
          <Button variant="ghost" size="sm" onClick={dialogs.openSettings}>
            <Settings2 />
            输入设置
          </Button>
        </div>
      </div>
    </aside>
  )
}
