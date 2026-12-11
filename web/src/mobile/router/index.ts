/**
 * 移动端路由的公开入口：全局唯一的 history 实例、React hooks 与地址构造。
 */

import { useCallback, useMemo, useSyncExternalStore } from 'react'

import { MobileHistory } from './history'
import { parseMobileRoute } from './routes'

/** 全局唯一的路由实例；页面之间通过它跳转和登记守卫。 */
export const mobileHistory = new MobileHistory(window)

export { agentConfigHref, agentsHref, cacheHeartbeatHref, chatHref, createAgentHref, editorHref, filesHref, MOBILE_BASE, parseMobileRoute } from './routes'
export type { MobileRoute } from './routes'

export function useMobileRoute() {
  const location = useSyncExternalStore(mobileHistory.subscribe, mobileHistory.getSnapshot, mobileHistory.getSnapshot)
  return useMemo(() => parseMobileRoute(location.pathname, location.search), [location])
}

/** 返回一个稳定的跳转函数；`href` 必须是 `/m` 开头的站内地址。 */
export function useMobileNavigate(): (href: string, options?: { replace?: boolean }) => void {
  return useCallback((href: string, options?: { replace?: boolean }) => {
    void mobileHistory.navigate(href, options)
  }, [])
}
