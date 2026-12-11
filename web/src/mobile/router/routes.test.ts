import { describe, expect, it } from 'vitest'

import { agentConfigHref, agentsHref, cacheHeartbeatHref, chatHref, createAgentHref, editorHref, filesHref, parseMobileRoute } from './routes'

describe('parseMobileRoute', () => {
  it('maps the mobile base path to the agent list', () => {
    expect(parseMobileRoute('/mobile', '')).toEqual({ name: 'agents' })
    expect(parseMobileRoute('/mobile/', '')).toEqual({ name: 'agents' })
  })

  it('maps the create page', () => {
    expect(parseMobileRoute('/mobile/new', '')).toEqual({ name: 'create' })
  })

  it('decodes agent ids', () => {
    expect(parseMobileRoute('/mobile/agents/agent%201', '')).toEqual({ name: 'chat', agentId: 'agent 1' })
  })

  it('distinguishes absent, root and explicit directory paths', () => {
    expect(parseMobileRoute('/mobile/agents/a/files', '')).toEqual({ name: 'files', agentId: 'a', path: undefined })
    expect(parseMobileRoute('/mobile/agents/a/files', '?path=')).toEqual({ name: 'files', agentId: 'a', path: null })
    expect(parseMobileRoute('/mobile/agents/a/files', '?path=C%3A%5Cwork')).toEqual({ name: 'files', agentId: 'a', path: 'C:\\work' })
  })

  it('requires a path for the editor', () => {
    expect(parseMobileRoute('/mobile/agents/a/edit', '?path=%2Fsrc%2Fmain.rs')).toEqual({ name: 'editor', agentId: 'a', path: '/src/main.rs' })
    expect(parseMobileRoute('/mobile/agents/a/edit', '')).toEqual({ name: 'missing', pathname: '/mobile/agents/a/edit' })
  })

  it('maps the agent settings pages', () => {
    expect(parseMobileRoute('/mobile/agents/a/config', '')).toEqual({ name: 'config', agentId: 'a' })
    expect(parseMobileRoute('/mobile/agents/a/heartbeat', '')).toEqual({ name: 'heartbeat', agentId: 'a' })
  })

  it('reports desktop paths and unknown mobile paths as missing', () => {
    expect(parseMobileRoute('/', '')).toEqual({ name: 'missing', pathname: '/' })
    expect(parseMobileRoute('/mobile/agents/a/settings', '')).toEqual({ name: 'missing', pathname: '/mobile/agents/a/settings' })
    expect(parseMobileRoute('/mobile/agents/a/files/extra', '')).toEqual({ name: 'missing', pathname: '/mobile/agents/a/files/extra' })
  })
})

describe('href builders', () => {
  it('round-trips through the parser', () => {
    const cases = [
      { href: agentsHref(), route: { name: 'agents' } },
      { href: createAgentHref(), route: { name: 'create' } },
      { href: chatHref('agent 1'), route: { name: 'chat', agentId: 'agent 1' } },
      { href: filesHref('a'), route: { name: 'files', agentId: 'a', path: undefined } },
      { href: filesHref('a', null), route: { name: 'files', agentId: 'a', path: null } },
      { href: filesHref('a', 'C:\\work & more'), route: { name: 'files', agentId: 'a', path: 'C:\\work & more' } },
      { href: editorHref('a', '/src/main.rs'), route: { name: 'editor', agentId: 'a', path: '/src/main.rs' } },
      { href: agentConfigHref('a'), route: { name: 'config', agentId: 'a' } },
      { href: cacheHeartbeatHref('a'), route: { name: 'heartbeat', agentId: 'a' } },
    ]
    for (const { href, route } of cases) {
      const url = new URL(href, 'http://localhost')
      expect(parseMobileRoute(url.pathname, url.search)).toEqual(route)
    }
  })
})
