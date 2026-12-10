import { lazy, Suspense, useEffect, useState } from 'react'
import { Activity, ArrowUpRight, Bot, Menu, Plus, Settings2, SlidersHorizontal, Sparkles } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { TooltipProvider } from '@/components/ui/tooltip'
import { WorkspaceProvider, useWorkspace } from './workspace/WorkspaceProvider'
import { AgentTreeView } from '@/features/agents/tree/AgentTreeView'
import { CreateAgentDialog } from '@/features/agents/create'
import { AgentConfigDialog, CacheHeartbeatDialog } from '@/features/agents/config/AgentConfigDialog'
import { AgentPanel } from '@/features/conversation/panel/AgentPanel'
import { PresetListDialog } from '@/features/presets'
import { SettingsDialog, useEditorSettings } from '@/features/settings'
import { UsageDialog } from '@/features/usage'
import { ToastRegion } from './components/ToastRegion'
import type { Agent } from '@/types/contract'
import './app.css'

type Modal = 'create' | 'presets' | 'settings' | 'usage' | null
type AgentModal = { type: 'files' | 'config' | 'heartbeat'; agentId: string } | null

const FileBrowserDialog = lazy(() => import('@/features/files/FileBrowserDialog').then((module) => ({ default: module.FileBrowserDialog })))

function WorkspaceApp() {
  const { agents, providers, presets, openAgentIds, initialized, serverConnection, toasts, openAgent, upsertAgent, refreshPresets, dismissToast } = useWorkspace()
  const { settings, updateSettings } = useEditorSettings()
  const [modal, setModal] = useState<Modal>(null)
  const [agentModal, setAgentModal] = useState<AgentModal>(null)
  const [sidebarOpen, setSidebarOpen] = useState(false)
  const modalAgent = agentModal ? agents.find((agent) => agent.id === agentModal.agentId) ?? null : null

  useEffect(() => {
    if (!initialized) return
    let cancelled = false
    void import('@/features/files/monaco/setup').then(({ scheduleMonacoPreload }) => {
      if (!cancelled) scheduleMonacoPreload()
    }).catch((error) => console.warn('Monaco preload failed', error))
    return () => { cancelled = true }
  }, [initialized])

  function openAgentModal(type: 'files' | 'config' | 'heartbeat', agent: Agent) {
    setAgentModal({ type, agentId: agent.id })
  }

  return <TooltipProvider delayDuration={350}>
    <div className="workspace-app">
      <aside className={`workspace-sidebar ${sidebarOpen ? 'is-open' : ''}`}>
        <div className="workspace-brand"><div className="brand-symbol"><Bot /></div><div><strong>ASSEMBORATORY</strong><small>REACT WORKSPACE</small></div></div>
        <div className="sidebar-actions"><Button className="min-w-0 flex-1" onClick={() => setModal('create')}><Plus />新建 Agent</Button><Button variant="ghost" size="icon" aria-label="管理 Agent 预设" onClick={() => setModal('presets')}><SlidersHorizontal /></Button></div>
        <div className="sidebar-section-title"><span>AGENTS</span><small>{agents.length}</small></div>
        <div className="sidebar-agent-scroll"><AgentTreeView agents={agents} openAgentIds={openAgentIds} onOpen={(id) => { openAgent(id); setSidebarOpen(false) }} /></div>
        <div className="sidebar-footer">
          <div className="server-state"><span className={`server-state-dot state-${serverConnection}`} /><div><strong>{serverConnection === 'connected' ? '已连接' : serverConnection === 'offline' ? '连接失败' : '正在连接'}</strong><small>127.0.0.1:4000</small></div></div>
          <div><Button variant="ghost" size="icon-sm" aria-label="用量统计" onClick={() => setModal('usage')}><Activity /></Button><Button variant="ghost" size="icon-sm" aria-label="输入设置" onClick={() => setModal('settings')}><Settings2 /></Button></div>
        </div>
      </aside>
      {sidebarOpen && <button className="sidebar-scrim" aria-label="关闭导航" onClick={() => setSidebarOpen(false)} />}
      <main className="workspace-main">
        <header className="workspace-topbar"><Button variant="ghost" size="icon-sm" className="mobile-menu" aria-label="打开导航" onClick={() => setSidebarOpen(true)}><Menu /></Button><div><h1>并行工作台</h1><p>独立上下文，共享一个视野</p></div><span className="workspace-count">{openAgentIds.length} 个分屏</span></header>
        {!initialized ? <div className="workspace-loading"><span className="loading-spinner" /><p>正在恢复工作区…</p></div> : openAgentIds.length === 0 ? <div className="workspace-welcome"><div className="welcome-icon"><Sparkles /></div><p className="welcome-eyebrow">ASSEMBORATORY</p><h2>把不同的思路，放在同一张桌面上。</h2><p>创建多个独立 Agent，在同一工作区比较推理、审查代码并操作本地项目。</p><div><Button onClick={() => setModal('create')}><Plus />新建 Agent</Button><Button variant="outline" onClick={() => setModal('presets')}>管理预设<ArrowUpRight /></Button></div></div> : <div className="agent-panes">{openAgentIds.map((id) => {
          const agent = agents.find((item) => item.id === id)
          if (!agent) return null
          return <AgentPanel key={id} agent={agent} providers={providers} settings={settings} onOpenFiles={(value) => openAgentModal('files', value)} onConfigure={(value) => openAgentModal('config', value)} onCacheHeartbeat={(value) => openAgentModal('heartbeat', value)} />
        })}</div>}
      </main>
      <CreateAgentDialog open={modal === 'create'} onOpenChange={(open) => !open && setModal(null)} presets={presets} onCreated={(agent) => { upsertAgent(agent); openAgent(agent.id) }} />
      <PresetListDialog open={modal === 'presets'} onOpenChange={(open) => !open && setModal(null)} onChanged={() => { void refreshPresets() }} />
      <SettingsDialog open={modal === 'settings'} onOpenChange={(open) => !open && setModal(null)} settings={settings} onChange={updateSettings} />
      <UsageDialog open={modal === 'usage'} onOpenChange={(open) => !open && setModal(null)} providers={providers} />
      {modalAgent && agentModal?.type === 'files' && <Suspense fallback={<div className="dialog-loading">正在加载文件编辑器…</div>}><FileBrowserDialog agent={modalAgent} open onOpenChange={(open) => !open && setAgentModal(null)} /></Suspense>}
      {modalAgent && agentModal?.type === 'config' && <AgentConfigDialog agent={modalAgent} providers={providers} open onOpenChange={(open) => !open && setAgentModal(null)} onSaved={upsertAgent} />}
      {modalAgent && agentModal?.type === 'heartbeat' && <CacheHeartbeatDialog agent={modalAgent} open onOpenChange={(open) => !open && setAgentModal(null)} onSaved={upsertAgent} />}
      <ToastRegion items={toasts} onDismiss={dismissToast} />
    </div>
  </TooltipProvider>
}

export default function App() {
  return <WorkspaceProvider><WorkspaceApp /></WorkspaceProvider>
}
