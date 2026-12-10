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
