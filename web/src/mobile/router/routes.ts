/**
 * 移动端路由的纯函数：URL 与路由对象之间的互相转换。
 *
 * 移动端页面全部挂在 `/mobile` 之下，与桌面端页面不共用任何路由：
 *
 * ```text
 * /mobile                                       Agent 列表
 * /mobile/new                                   新建 Agent
 * /mobile/agents/:agentId                       与 Agent 对话
 * /mobile/agents/:agentId/files[?path=]         浏览目录（缺省为 Agent 工作目录，`path=` 为文件系统根）
 * /mobile/agents/:agentId/edit?path=            编辑文件
 * /mobile/agents/:agentId/config                配置模型与网络
 * /mobile/agents/:agentId/heartbeat             缓存保活
 * ```
 */

import { MOBILE_BASE } from '@/entry'

export { MOBILE_BASE }

export type MobileRoute =
  | { readonly name: 'agents' }
  | { readonly name: 'create' }
  | { readonly name: 'chat'; readonly agentId: string }
  | {
      readonly name: 'files'
      readonly agentId: string
      /** `undefined` 表示 URL 没有指定目录（使用 Agent 工作目录），`null` 表示文件系统根。 */
      readonly path: string | null | undefined
    }
  | { readonly name: 'editor'; readonly agentId: string; readonly path: string }
  | { readonly name: 'config'; readonly agentId: string }
  | { readonly name: 'heartbeat'; readonly agentId: string }
  | { readonly name: 'missing'; readonly pathname: string }

function decodeSegment(segment: string): string {
  try {
    return decodeURIComponent(segment)
  } catch {
    // 手工输入的非法转义按原样保留，避免整个路由解析失败。
    return segment
  }
}

function readPathParam(search: string): string | null | undefined {
  if (!new URLSearchParams(search).has('path')) {
    return undefined
  }
  const value = new URLSearchParams(search).get('path') ?? ''
  return value === '' ? null : value
}

export function parseMobileRoute(pathname: string, search: string): MobileRoute {
  if (pathname !== MOBILE_BASE && !pathname.startsWith(`${MOBILE_BASE}/`)) {
    return { name: 'missing', pathname }
  }

  const segments = pathname
    .slice(MOBILE_BASE.length)
    .split('/')
    .filter((segment) => segment !== '')
  const [first, second, third, ...rest] = segments

  if (first === undefined) {
    return { name: 'agents' }
  }
  if (first === 'new' && second === undefined) {
    return { name: 'create' }
  }
  if (first === 'agents' && second !== undefined) {
    const agentId = decodeSegment(second)
    if (third === undefined) {
      return { name: 'chat', agentId }
    }
    if (rest.length === 0) {
      if (third === 'files') {
        return { name: 'files', agentId, path: readPathParam(search) }
      }
      if (third === 'config') {
        return { name: 'config', agentId }
      }
      if (third === 'heartbeat') {
        return { name: 'heartbeat', agentId }
      }
      if (third === 'edit') {
        const path = readPathParam(search)
        if (typeof path === 'string') {
          return { name: 'editor', agentId, path }
        }
      }
    }
  }
  return { name: 'missing', pathname }
}

function agentHref(agentId: string, suffix = ''): string {
  return `${MOBILE_BASE}/agents/${encodeURIComponent(agentId)}${suffix}`
}

export const agentsHref = (): string => MOBILE_BASE

export const createAgentHref = (): string => `${MOBILE_BASE}/new`

export const chatHref = (agentId: string): string => agentHref(agentId)

export function filesHref(agentId: string, path?: string | null): string {
  const base = agentHref(agentId, '/files')
  if (path === undefined) {
    return base
  }
  return `${base}?path=${path === null ? '' : encodeURIComponent(path)}`
}

export const editorHref = (agentId: string, path: string): string =>
  `${agentHref(agentId, '/edit')}?path=${encodeURIComponent(path)}`

export const agentConfigHref = (agentId: string): string => agentHref(agentId, '/config')

export const cacheHeartbeatHref = (agentId: string): string => agentHref(agentId, '/heartbeat')
