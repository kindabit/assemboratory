import { useState } from 'react'
import { MessageCircleQuestion, ShieldQuestion } from 'lucide-react'

import { Button, Checkbox, Textarea } from '@/components/ui'
import { resolveToolInteraction } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import type { InteractionResult, PendingInteraction, QuestionAnswer } from '@/types/contract'
import './interactions.css'

interface InteractionListProps {
  agentId: string
  interactions: readonly PendingInteraction[]
  onError?(message: string): void
}

/** Agent 正在等待用户处理的工具交互：审批或回答问题。 */
export function InteractionList({ agentId, interactions, onError }: InteractionListProps) {
  if (interactions.length === 0) return null

  return (
    <div className="interaction-list">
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
      // The resolved event removes this card. Keep controls disabled until then.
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
      <section className="interaction-card">
        <div className="interaction-heading">
          <ShieldQuestion aria-hidden="true" />
          <strong>需要审批</strong>
          <span>Agent 正在等待你的决定</span>
        </div>
        <pre className="interaction-message">{pending.interaction.Approval.message}</pre>
        <Textarea aria-label="拒绝理由" placeholder="拒绝理由（可选）" rows={2} className="min-h-14" value={rejectReason} disabled={submitting} onChange={(event) => setRejectReason(event.target.value)} />
        <div className="interaction-actions">
          <Button size="sm" variant="outline" disabled={submitting} onClick={() => void resolve({ Approval: { isApproved: false, rejectReason: rejectReason.trim() } })}>
            拒绝
          </Button>
          <Button size="sm" disabled={submitting} onClick={() => void resolve({ Approval: { isApproved: true, rejectReason: '' } })}>
            批准
          </Button>
        </div>
      </section>
    )
  }

  const questions = pending.interaction.Question.questions
  const hasAnswer = answers.some((answer) => answer.selectedOptions.length > 0 || answer.freeAnswer.trim() !== '')

  return (
    <section className="interaction-card">
      <div className="interaction-heading">
        <MessageCircleQuestion aria-hidden="true" />
        <strong>需要回答</strong>
        <span>Agent 正在等待你的回答</span>
      </div>
      {questions.map((question, questionIndex) => (
        <div className="interaction-question" key={`${questionIndex}-${question.brief}`}>
          <div className="interaction-heading">
            <strong>{question.brief}</strong>
            {question.options.length > 0 ? <span>{question.multiple ? '可多选' : '单选'}</span> : null}
          </div>
          {question.detail ? <p className="interaction-detail">{question.detail}</p> : null}
          {question.options.map((option, optionIndex) => {
            const checked = answers[questionIndex]?.selectedOptions.includes(optionIndex) ?? false
            return (
              <label className="interaction-option" key={`${optionIndex}-${option.brief}`}>
                <Checkbox
                  checked={checked}
                  disabled={submitting}
                  onCheckedChange={(value) =>
                    updateAnswer(questionIndex, (answer) => {
                      const selected = question.multiple
                        ? value === true
                          ? [...answer.selectedOptions, optionIndex]
                          : answer.selectedOptions.filter((item) => item !== optionIndex)
                        : value === true
                          ? [optionIndex]
                          : []
                      return { ...answer, selectedOptions: [...new Set(selected)].sort((left, right) => left - right) }
                    })
                  }
                />
                <span>
                  <span>{option.brief}</span>
                  {option.detail ? <small>{option.detail}</small> : null}
                </span>
              </label>
            )
          })}
          <Textarea
            aria-label={`${question.brief}的自由回答`}
            placeholder="自由回答（可选）"
            rows={2}
            className="min-h-14"
            value={answers[questionIndex]?.freeAnswer ?? ''}
            disabled={submitting}
            onChange={(event) => {
              const freeAnswer = event.target.value
              updateAnswer(questionIndex, (answer) => ({ ...answer, freeAnswer }))
            }}
          />
        </div>
      ))}
      <div className="interaction-actions">
        <Button size="sm" variant="outline" disabled={submitting} onClick={() => void resolve({ Question: { answers: questions.map(() => ({ selectedOptions: [], freeAnswer: '' })) } })}>
          不回答
        </Button>
        <Button
          size="sm"
          disabled={submitting || !hasAnswer}
          onClick={() => void resolve({ Question: { answers: answers.map((answer) => ({ ...answer, freeAnswer: answer.freeAnswer.trim() })) } })}
        >
          提交回答
        </Button>
      </div>
    </section>
  )
}
