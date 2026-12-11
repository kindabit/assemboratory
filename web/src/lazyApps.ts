/**
 * 两套应用外壳的按需加载入口。
 *
 * 手机不需要下载桌面端的代码，桌面端也不需要下载移动端的代码。
 */

import { lazy } from 'react'

export const DesktopApp = lazy(() => import('./app/App'))
export const MobileApp = lazy(() => import('./mobile/MobileApp'))
