import { StrictMode, Suspense } from 'react'
import { createRoot } from 'react-dom/client'

import { AppErrorBoundary } from './app/AppErrorBoundary'
import { isDesktopPath, isMobilePath } from './entry'
import { DesktopApp, MobileApp } from './lazyApps'
import RootEntry from './RootEntry'
import './styles/index.css'

const root = createRoot(document.getElementById('root')!)
const pathname = window.location.pathname

// `/mobile` 之下是移动端，`/desktop` 之下是桌面端。
// 根路径由 `index.html` 的内联脚本按设备跳转；脚本没有执行时显示入口选择。
root.render(
  <StrictMode>
    <AppErrorBoundary>
      <Suspense fallback={null}>
        {isMobilePath(pathname) ? <MobileApp /> : isDesktopPath(pathname) ? <DesktopApp /> : <RootEntry />}
      </Suspense>
    </AppErrorBoundary>
  </StrictMode>,
)
