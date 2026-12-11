import { lazy, Suspense } from 'react'

import { ToastProvider } from '@/app/toast/ToastProvider'
import { WorkspaceProvider } from '@/app/workspace/WorkspaceProvider'

import { MobileAtmosphere } from './atmosphere/MobileAtmosphere'
import { MobileToastRegion } from './components/MobileToastRegion'
import { MissingPage } from './components/MissingPage'
import { PageLoading } from './components/PageState'
import { AgentListPage } from './pages/AgentListPage'
import { CreateAgentPage } from './pages/CreateAgentPage'
import { agentsHref, mobileHistory, useMobileRoute, type MobileRoute } from './router'
import { useKeyboardOpen, useRevealFocusedInput, useViewportTracking } from './viewport'
import './styles/mobile.css'

// 对话（Markdown 渲染）与编辑器（CodeMirror）体积较大，按需加载。
const ChatPage = lazy(() => import('./pages/ChatPage'))
const FilesPage = lazy(() => import('./pages/FilesPage'))
const EditorPage = lazy(() => import('./pages/EditorPage'))
const AgentConfigPage = lazy(() => import('./pages/AgentConfigPage'))
const CacheHeartbeatPage = lazy(() => import('./pages/CacheHeartbeatPage'))

function MobileRoutes({ route }: { route: MobileRoute }) {
  switch (route.name) {
    case 'agents':
      return <AgentListPage />
    case 'create':
      return <CreateAgentPage />
    case 'chat':
      return <ChatPage agentId={route.agentId} />
    case 'files':
      return <FilesPage agentId={route.agentId} path={route.path} />
    case 'editor':
      return <EditorPage key={route.path} agentId={route.agentId} path={route.path} />
    case 'config':
      return <AgentConfigPage agentId={route.agentId} />
    case 'heartbeat':
      return <CacheHeartbeatPage agentId={route.agentId} />
    default:
      return <MissingPage title="页面不存在" description="这个地址在移动端没有对应的页面。" onBack={() => mobileHistory.back(agentsHref())} backLabel="返回 Agent 列表" />
  }
}

/** 移动端外壳：静态氛围背景、跟随可见视口的根容器、路由页面与通知。 */
function MobileShell() {
  useViewportTracking()
  useRevealFocusedInput()
  const keyboardOpen = useKeyboardOpen()
  const route = useMobileRoute()

  return (
    <>
      <MobileAtmosphere />
      <div className="m-app" data-keyboard={keyboardOpen ? 'open' : 'closed'}>
        <Suspense
          fallback={
            <div className="m-page">
              <PageLoading />
            </div>
          }
        >
          <MobileRoutes route={route} />
        </Suspense>
        <MobileToastRegion />
      </div>
    </>
  )
}

/** 移动端应用：与桌面端共用 store、HTTP 契约和设计令牌，页面与路由完全独立。 */
export default function MobileApp() {
  return (
    <ToastProvider>
      <WorkspaceProvider>
        <MobileShell />
      </WorkspaceProvider>
    </ToastProvider>
  )
}
