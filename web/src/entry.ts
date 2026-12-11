/**
 * 入口分流：同一份构建里，桌面端与移动端各自挂载自己的应用外壳。
 *
 * 根路径只是跳转入口（见 `index.html` 里的内联脚本），两套界面各有自己的地址前缀，
 * 地址本身就说明当前是哪一端，刷新和返回都不会改变。
 */

/** 移动端地址前缀。 */
export const MOBILE_BASE = '/mobile'

/** 桌面端地址前缀。 */
export const DESKTOP_BASE = '/desktop'

export function isMobilePath(pathname: string): boolean {
  return pathname === MOBILE_BASE || pathname.startsWith(`${MOBILE_BASE}/`)
}

export function isDesktopPath(pathname: string): boolean {
  return pathname === DESKTOP_BASE || pathname.startsWith(`${DESKTOP_BASE}/`)
}
