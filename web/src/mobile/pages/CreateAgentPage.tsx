import { useState, type FormEvent } from 'react'
import { ChevronRight } from 'lucide-react'

import { useWorkspace } from '@/app/workspace/workspaceContext'
import { Notice } from '@/components/ui'
import { canSelectLocation, getLocationLabel, validateCreateAgent } from '@/features/agents'
import { fileNameFromPath } from '@/features/files/paths'
import { createAgent } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import { PageHeader, PathText } from '@/mobile/components/PageHeader'
import { PickerField } from '@/mobile/components/PickerField'
import { TouchButton } from '@/mobile/components/TouchButton'
import { DirectoryList } from '@/mobile/files/DirectoryList'
import { useDirectoryListing } from '@/mobile/files/useDirectoryListing'
import { agentsHref, chatHref, mobileHistory, useMobileNavigate } from '@/mobile/router'
import './pages.css'

/**
 * 新建 Agent：名称、预设与工作目录。
 *
 * 桌面端用对话框承载，移动端是独立页面：表单很短，工作目录选择器直接整页展开，
 * 不用在狭小的弹窗里再套一层滚动区域。
 */
export function CreateAgentPage() {
  const { workspace, presets } = useWorkspace()
  const navigate = useMobileNavigate()
  const [name, setName] = useState('')
  const [preset, setPreset] = useState('')
  const [cwd, setCwd] = useState<string | null>(null)
  const [picking, setPicking] = useState(false)
  const [submitting, setSubmitting] = useState(false)
  const [error, setError] = useState<string | null>(null)

  // 预设列表刷新后，已选项可能已不存在；渲染期回退到第一个可用预设。
  const selectedPreset = presets.some((item) => item.name === preset) ? preset : (presets[0]?.name ?? '')
  const validationError = validateCreateAgent({ name, preset: selectedPreset, cwd })

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (submitting || validationError !== null) {
      return
    }
    setSubmitting(true)
    setError(null)
    try {
      const agent = await createAgent({ name: name.trim(), preset: selectedPreset, cwd: cwd ?? '' })
      workspace.upsertAgent(agent)
      navigate(chatHref(agent.id), { replace: true })
    } catch (cause) {
      setError(errorMessage(cause, '创建 Agent 失败，请重试。'))
      setSubmitting(false)
    }
  }

  if (picking) {
    return (
      <DirectoryPicker
        initialPath={cwd}
        onCancel={() => setPicking(false)}
        onSelect={(path) => {
          setCwd(path)
          setPicking(false)
        }}
      />
    )
  }

  return (
    <form className="m-page" onSubmit={handleSubmit} noValidate>
      <PageHeader title="新建 Agent" onBack={() => mobileHistory.back(agentsHref())} backLabel="返回 Agent 列表" />

      <div className="m-page__body m-page__body--padded">
        <label className="m-field">
          <span className="m-field__label">名称</span>
          <input
            className="m-input"
            value={name}
            onChange={(event) => setName(event.currentTarget.value)}
            placeholder="例如：代码审查"
            autoComplete="off"
            disabled={submitting}
          />
        </label>

        <PickerField
          label="Agent 预设"
          value={selectedPreset}
          options={presets.map((item) => ({ value: item.name, label: item.name, description: item.description || undefined }))}
          onChange={setPreset}
          hint="从预设继承模型与网络配置"
          emptyText="没有可用的预设"
          emptyHint="请先在桌面端创建一个 Agent 预设。"
          disabled={submitting}
        />

        <div className="m-field">
          <span className="m-field__label">
            工作目录
            <small>必选，创建后不可修改</small>
          </span>
          <button type="button" className="m-pick" disabled={submitting} onClick={() => setPicking(true)}>
            <span className="m-pick__copy">
              <strong className="m-pick__path">{cwd ?? '选择工作目录'}</strong>
              <small>{cwd ? '点击重新选择' : '浏览服务器上的文件夹'}</small>
            </span>
            <ChevronRight aria-hidden="true" />
          </button>
        </div>

        {error !== null ? <Notice>{error}</Notice> : null}
      </div>

      <div className="m-bottom-bar">
        <TouchButton type="submit" variant="primary" block loading={submitting} disabled={validationError !== null}>
          创建并打开
        </TouchButton>
      </div>
    </form>
  )
}

interface DirectoryPickerProps {
  /** 初始目录；`null` 表示从文件系统根开始。 */
  initialPath: string | null
  onCancel(): void
  onSelect(path: string): void
}

/** 整页的目录选择器：只列出文件夹，点“选择此目录”确定。 */
function DirectoryPicker({ initialPath, onCancel, onSelect }: DirectoryPickerProps) {
  const [path, setPath] = useState<string | null>(initialPath)
  const { listing, loading, error, reload } = useDirectoryListing(path)
  const location = error !== null && listing === null ? '读取失败' : getLocationLabel(listing)
  const currentPath = listing?.currentPath ?? null

  return (
    <div className="m-page">
      <PageHeader title={currentPath === null ? '选择工作目录' : fileNameFromPath(currentPath)} subtitle={<PathText path={location} />} onBack={onCancel} backLabel="返回表单" />

      <div className="m-page__body">
        <DirectoryList listing={listing} loading={loading} error={error} onRetry={reload} onOpenDirectory={setPath} />
      </div>

      <div className="m-bottom-bar">
        <TouchButton variant="ghost" onClick={onCancel}>
          取消
        </TouchButton>
        <TouchButton
          variant="primary"
          disabled={loading || !canSelectLocation(listing)}
          onClick={() => {
            if (currentPath !== null) {
              onSelect(currentPath)
            }
          }}
        >
          选择此目录
        </TouchButton>
      </div>
    </div>
  )
}
