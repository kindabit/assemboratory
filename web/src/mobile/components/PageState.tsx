import type { ReactNode } from 'react'

import { Spinner } from '@/components/ui'

/** 页面级加载态。 */
export function PageLoading({ label = '正在加载…' }: { label?: string }) {
  return (
    <div className="m-loading" role="status">
      <Spinner className="size-5" />
      <p>{label}</p>
    </div>
  )
}

/** 提示性段落，用于底部面板里的说明文字。 */
export function HintText({ children }: { children: ReactNode }) {
  return <p className="m-hint-text">{children}</p>
}
