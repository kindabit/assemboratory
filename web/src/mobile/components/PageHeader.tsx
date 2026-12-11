import type { ReactNode } from 'react'
import { ChevronLeft } from 'lucide-react'

import { TouchIconButton } from './TouchButton'

export interface PageHeaderProps {
  title: string
  /** 标题前的状态标记，例如连接或运行状态的光点。 */
  status?: ReactNode
  /** 标题下方的单行说明；`compact` 时隐藏。 */
  subtitle?: ReactNode
  /** 显示返回按钮。 */
  onBack?: () => void
  backLabel?: string
  /** 没有返回按钮时显示在标题前的固定图标，例如品牌标。 */
  leading?: ReactNode
  actions?: ReactNode
  /** 输入法弹出时收成单行。 */
  compact?: boolean
}

/** 页面顶部栏：返回、标题与操作区。 */
export function PageHeader({ title, status, subtitle, onBack, backLabel = '返回', leading, actions, compact = false }: PageHeaderProps) {
  return (
    <header className={compact ? 'm-header m-header--compact' : 'm-header'}>
      {onBack ? (
        <TouchIconButton label={backLabel} onClick={onBack}>
          <ChevronLeft aria-hidden="true" />
        </TouchIconButton>
      ) : leading ? (
        <span className="m-header__lead">{leading}</span>
      ) : null}
      <div className="m-header__text">
        <h1 className="m-header__title">
          {status}
          <span className="m-header__title-text">{title}</span>
        </h1>
        {subtitle ? <p className="m-header__subtitle">{subtitle}</p> : null}
      </div>
      {actions ? <div className="m-header__actions">{actions}</div> : null}
    </header>
  )
}

/** 路径文本：过长时省略开头。 */
export function PathText({ path }: { path: string }) {
  return (
    <span className="m-path" title={path}>
      <bdi dir="ltr">{path}</bdi>
    </span>
  )
}
