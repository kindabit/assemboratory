import { Component, type ErrorInfo, type ReactNode } from 'react'

import { Button } from '@/components/ui'
import './AppErrorBoundary.css'

interface State {
  error: Error | null
}

/** 渲染失败时的兜底界面：显示错误并提供重新加载。 */
export class AppErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { error: null }

  static getDerivedStateFromError(error: Error): State {
    return { error }
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error('React workspace render failed', error, info)
  }

  render() {
    if (this.state.error) {
      return (
        <main className="app-fatal-error">
          <h1>工作台渲染失败</h1>
          <p>{this.state.error.message}</p>
          <Button onClick={() => window.location.reload()}>重新加载</Button>
        </main>
      )
    }
    return this.props.children
  }
}
