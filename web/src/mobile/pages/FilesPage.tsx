import { useRef } from 'react'
import { ArrowUp, RefreshCw } from 'lucide-react'

import { useWorkspace } from '@/app/workspace/workspaceContext'
import { FullscreenButton } from '@/mobile/components/FullscreenButton'
import { MissingPage } from '@/mobile/components/MissingPage'
import { PageHeader, PathText } from '@/mobile/components/PageHeader'
import { PageLoading } from '@/mobile/components/PageState'
import { TouchIconButton } from '@/mobile/components/TouchButton'
import { DirectoryList } from '@/mobile/files/DirectoryList'
import { useDirectoryListing } from '@/mobile/files/useDirectoryListing'
import { fileNameFromPath } from '@/features/files/paths'
import { useScrollRestoration } from '@/mobile/hooks/useScrollRestoration'
import { chatHref, editorHref, filesHref, mobileHistory, useMobileNavigate } from '@/mobile/router'

export interface FilesPageProps {
  agentId: string
  /** `undefined` 表示使用 Agent 的工作目录，`null` 表示文件系统根。 */
  path: string | null | undefined
}

/**
 * 文件浏览：每次只展示一层目录，路径写在地址里，返回手势逐层回退。
 */
export default function FilesPage({ agentId, path }: FilesPageProps) {
  const { agents, initialized } = useWorkspace()
  const navigate = useMobileNavigate()
  const agent = agents.find((item) => item.id === agentId)
  const currentPath = path === undefined ? (agent?.cwd ?? null) : path
  const { listing, loading, error, reload } = useDirectoryListing(currentPath, initialized && agent !== undefined)
  const bodyRef = useRef<HTMLDivElement>(null)
  useScrollRestoration(bodyRef, `files:${agentId}:${currentPath ?? ''}`)

  const back = () => mobileHistory.back(chatHref(agentId))

  if (!initialized) {
    return (
      <div className="m-page">
        <PageLoading label="正在连接服务器…" />
      </div>
    )
  }
  if (agent === undefined) {
    return <MissingPage title="找不到这个 Agent" description="它可能已被删除。" onBack={back} backLabel="返回" />
  }

  const canGoUp = listing?.canGoUp === true

  return (
    <div className="m-page">
      <PageHeader
        title={currentPath === null ? '文件系统根目录' : fileNameFromPath(currentPath)}
        subtitle={currentPath === null ? undefined : <PathText path={currentPath} />}
        onBack={back}
        backLabel="返回对话"
        actions={
          <>
            <TouchIconButton
              label="上级目录"
              disabled={!canGoUp || loading}
              onClick={() => {
                if (listing?.canGoUp) {
                  navigate(filesHref(agentId, listing.parentPath))
                }
              }}
            >
              <ArrowUp aria-hidden="true" />
            </TouchIconButton>
            <TouchIconButton label="刷新当前目录" disabled={loading} onClick={reload}>
              <RefreshCw aria-hidden="true" />
            </TouchIconButton>
            <FullscreenButton />
          </>
        }
      />

      <div className="m-page__body" ref={bodyRef}>
        <DirectoryList listing={listing} loading={loading} error={error} onRetry={reload} onOpenDirectory={(next) => navigate(filesHref(agentId, next))} onOpenFile={(file) => navigate(editorHref(agentId, file))} />
      </div>
    </div>
  )
}
