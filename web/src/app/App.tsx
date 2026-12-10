import { ToastProvider } from './toast/ToastProvider'
import { Workspace } from './workspace/Workspace'
import { WorkspaceProvider } from './workspace/WorkspaceProvider'
import { TooltipProvider } from '@/components/ui'

/** 应用根组件：只负责把各个 Provider 和工作台外壳串起来。 */
export default function App() {
  return (
    <ToastProvider>
      <WorkspaceProvider>
        <TooltipProvider delay={350}>
          <Workspace />
        </TooltipProvider>
      </WorkspaceProvider>
    </ToastProvider>
  )
}
