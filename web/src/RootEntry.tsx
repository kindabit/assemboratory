import { buttonVariants } from '@/components/ui'

import { DESKTOP_BASE, MOBILE_BASE } from './entry'
import './RootEntry.css'

/**
 * 根路径与未知地址的兜底页面。
 *
 * 正常情况下根路径由 `index.html` 的内联脚本按设备跳转，不会走到这里；
 * 只有那段脚本没有执行（例如被内容拦截器去掉）时，才需要手动选择入口。
 */
export default function RootEntry() {
  return (
    <main className="app-fatal-error root-entry">
      <h1>Assemboratory</h1>
      <p className="root-entry__hint">选择要打开的界面</p>
      <div className="root-entry__links">
        <a className={buttonVariants()} href={MOBILE_BASE}>
          移动版
        </a>
        <a className={buttonVariants({ variant: 'outline' })} href={DESKTOP_BASE}>
          桌面版
        </a>
      </div>
    </main>
  )
}
