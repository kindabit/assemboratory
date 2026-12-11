import { useState } from 'react'
import { MessageCircleQuestion, ShieldQuestion } from 'lucide-react'

import { resolveToolInteraction } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import { TouchButton } from '@/mobile/components/TouchButton'
import type { InteractionResult, PendingInteraction, QuestionAnswer } from '@/types/contract'

interface InteractionCardsProps {
  agentId: string
  interactions: readonly PendingInteraction[]
  onError?(message: string): void
}

/** Agent 正在等待用户处理的工具交互：审批或回答问题。放在输入框上方，拇指够得到。 */
export function InteractionCards({ agentId, interactions, onError }: InteractionCardsProps) {
  if (interactions.length === 0) return null

  return (
    <div className="m-interactions">
      {interactions.map((pending) => (
        <InteractionCard key={pending.interactionId} agentId={agentId} pending={pending} onError={onError} />
      ))}
    </div>
  )
}

interface InteractionCardProps {
  agentId: string
  pending: PendingInteraction
  onError?(message: string): void
}

function InteractionCard({ agentId, pending, onError }: InteractionCardProps) {
  const [submitting, setSubmitting] = useState(false)
  const [rejectReason, setRejectReason] = useState('')
  const [answers, setAnswers] = useState<QuestionAnswer[]>(() =>
    pending.interaction !== 'None' && 'Question' in pending.interaction ? pending.interaction.Question.questions.map(() => ({ selectedOptions: [], freeAnswer: '' })) : [],
  )

  async function resolve(result: InteractionResult) {
    if (submitting) return
    setSubmitting(true)
    try {
      await resolveToolInteraction(agentId, pending.interactionId, result)
      // 结算事件会把卡片移除，在此之前保持禁用。
    } catch (error) {
      onError?.(`结算交互失败：${errorMessage(error)}`)
      setSubmitting(false)
    }
  }

  function updateAnswer(questionIndex: number, update: (answer: QuestionAnswer) => QuestionAnswer) {
    setAnswers((current) => current.map((answer, index) => (index === questionIndex ? update(answer) : answer)))
  }

  if (pending.interaction === 'None') return null

  if ('Approval' in pending.interaction) {
    return (
      <section className="m-interaction">
        <div className="m-interaction__head">
          <ShieldQuestion aria-hidden="true" />
          <strong>需要审批</strong>
          <span>Agent 正在等待你的决定</span>
        </div>
        <pre className="m-interaction__message">{pending.interaction.Approval.message}</pre>
        <textarea className="m-textarea" aria-label="拒绝理由" placeholder="拒绝理由（可选）" rows={2} value={rejectReason} disabled={submitting} onChange={(event) => setRejectReason(event.currentTarget.value)} />
        <div className="m-interaction__actions">
          <TouchButton variant="secondary" disabled={submitting} onClick={() => void resolve({ Approval: { isApproved: false, rejectReason: rejectReason.trim() } })}>
            拒绝
          </TouchButton>
          <TouchButton variant="primary" disabled={submitting} onClick={() => void resolve({ Approval: { isApproved: true, rejectReason: '' } })}>
            批准
          </TouchButton>
        </div>
      </section>
    )
  }

  const questions = pending.interaction.Question.questions
  const hasAnswer = answers.some((answer) => answer.selectedOptions.length > 0 || answer.freeAnswer.trim() !== '')

  return (
    <section className="m-interaction">
      <div className="m-interaction__head">
        <MessageCircleQuestion aria-hidden="true" />
        <strong>需要回答</strong>
        <span>Agent 正在等待你的回答</span>
      </div>
      {questions.map((question, questionIndex) => (
        <div className="m-interaction__question" key={`${questionIndex}-${question.brief}`}>
          <div className="m-interaction__head">
            <strong>{question.brief}</strong>
            {question.options.length > 0 ? <span>{question.multiple ? '可多选' : '单选'}</span> : null}
          </div>
          {question.detail ? <p className="m-interaction__detail">{question.detail}</p> : null}
          {question.options.map((option, optionIndex) => {
            const checked = answers[questionIndex]?.selectedOptions.includes(optionIndex) ?? false
            return (
              <label className="m-check" key={`${optionIndex}-${option.brief}`}>
                <input
                  type="checkbox"
                  checked={checked}
                  disabled={submitting}
                  onChange={(event) => {
                    const value = event.currentTarget.checked
                    updateAnswer(questionIndex, (answer) => {
                      const selected = question.multiple
                        ? value
                          ? [...answer.selectedOptions, optionIndex]
                          : answer.selectedOptions.filter((item) => item !== optionIndex)
                        : value
                          ? [optionIndex]
                          : []
                      return { ...answer, selectedOptions: [...new Set(selected)].sort((left, right) => left - right) }
                    })
                  }}
                />
                <span>
                  <span>{option.brief}</span>
                  {option.detail ? <small>{option.detail}</small> : null}
                </span>
              </label>
            )
          })}
          <textarea
            className="m-textarea"
            aria-label={`${question.brief}的自由回答`}
            placeholder="自由回答（可选）"
            rows={2}
            value={answers[questionIndex]?.freeAnswer ?? ''}
            disabled={submitting}
            onChange={(event) => {
              const freeAnswer = event.currentTarget.value
              updateAnswer(questionIndex, (answer) => ({ ...answer, freeAnswer }))
            }}
          />
        </div>
      ))}
      <div className="m-interaction__actions">
        <TouchButton variant="secondary" disabled={submitting} onClick={() => void resolve({ Question: { answers: questions.map(() => ({ selectedOptions: [], freeAnswer: '' })) } })}>
          不回答
        </TouchButton>
        <TouchButton variant="primary" disabled={submitting || !hasAnswer} onClick={() => void resolve({ Question: { answers: answers.map((answer) => ({ ...answer, freeAnswer: answer.freeAnswer.trim() })) } })}>
          提交回答
        </TouchButton>
      </div>
    </section>
  )
}
