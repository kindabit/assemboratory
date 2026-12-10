export interface CreateAgentForm {
  name: string
  preset: string
  cwd: string | null
}

/** 提交前的本地校验；返回 null 表示可以创建。 */
export function validateCreateAgent(form: CreateAgentForm): string | null {
  if (form.name.trim() === '') return '请填写 Agent 名称。'
  if (form.preset === '') return '请选择一个 Agent 预设。'
  if (form.cwd === null) return '必须选择一个工作目录。'
  return null
}

/** 把创建请求的抛出值转成可展示的错误文本。 */
export function formatCreateAgentError(cause: unknown): string {
  if (cause instanceof Error && cause.message.trim() !== '') return cause.message
  if (typeof cause === 'string' && cause.trim() !== '') return cause
  return '创建 Agent 失败，请重试。'
}
