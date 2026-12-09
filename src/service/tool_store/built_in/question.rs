use std::sync::Arc;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::tool_store::{
        Interaction, InteractionError, InteractionResult, PreflightError, Question, QuestionAnswer,
        QuestionOption, RawToolResult, ToolDefinition, ToolExecOutcome, text_error,
    },
};

pub fn question() -> ToolDefinition {
    ToolDefinition {
        name: "question".to_owned(),
        description: include_str!("./question.md").to_owned(),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "questions": {
                    "type": "array",
                    "minItems": 1,
                    "description": "问题清单，至少一个问题",
                    "items": {
                        "type": "object",
                        "properties": {
                            "brief": {
                                "type": "string",
                                "minLength": 1,
                                "description": "问题简述"
                            },
                            "detail": {
                                "type": "string",
                                "minLength": 1,
                                "description": "问题详情"
                            },
                            "options": {
                                "type": "array",
                                "description": "候选选项",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "brief": {
                                            "type": "string",
                                            "minLength": 1,
                                            "description": "候选简述"
                                        },
                                        "detail": {
                                            "type": "string",
                                            "minLength": 1,
                                            "description": "候选详情"
                                        }
                                    },
                                    "required": ["brief"],
                                    "additionalProperties": false
                                }
                            },
                            "multiple": {
                                "type": "boolean",
                                "description": "是否允许多选；options 不为空时必填"
                            }
                        },
                        "required": ["brief"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["questions"],
            "additionalProperties": false
        }),
        exec: Arc::new(exec),
        interact,
        approval_path: None,
        preflight,
    }
}

/// question 工具自身没有任何副作用：经 Agent Actor 调用时 interact 与 preflight 一定先产出结果或错误，
/// 只有直接调用 execute 时才会执行到这里
fn exec(
    _system: System,
    _agent_id: String,
    parameters: Value,
    _cancel: CancellationToken,
) -> ToolExecOutcome {
    let result = match parse_questions(&parameters) {
        Err(error) => text_error(error),
        Ok(_) => text_error("question 工具只能通过用户交互产生结果"),
    };
    ToolExecOutcome::Sync(Box::pin(async move { result }))
}

/// 合法参数总是向用户提问，参数非法时不发起提问，直接报错
fn interact(
    _system: System,
    _agent_id: String,
    parameters: &Value,
) -> Result<Interaction, InteractionError> {
    let questions =
        parse_questions(parameters).map_err(|error| InteractionError::InvalidParameter {
            name: "question".to_owned(),
            error,
        })?;
    Ok(Interaction::Question { questions })
}

/// 用户的回答直接构成工具结果，工具不需要再执行
fn preflight(
    _system: System,
    _agent_id: String,
    parameters: &Value,
    interaction_result: InteractionResult,
) -> Result<Option<RawToolResult>, PreflightError> {
    let InteractionResult::Question { answers } = interaction_result else {
        // 合法参数只会发起提问交互，提问结果以外的交互结果说明交互与工具不匹配
        return Err(PreflightError::ResultVariantMismatch {
            name: "question".to_owned(),
        });
    };
    let questions =
        parse_questions(parameters).map_err(|error| PreflightError::InvalidParameter {
            name: "question".to_owned(),
            error,
        })?;
    validate_answers(&questions, &answers).map_err(|error| PreflightError::Tool {
        name: "question".to_owned(),
        error,
    })?;
    Ok(Some(RawToolResult {
        text: render_answers(&questions, &answers),
        media_list: Vec::new(),
    }))
}

/// 校验用户回答是否与交互中声明的问题一致，不合法时返回原因
fn validate_answers(questions: &[Question], answers: &[QuestionAnswer]) -> Result<(), String> {
    if questions.len() != answers.len() {
        return Err(format!(
            "回答数量 {} 与问题数量 {} 不一致",
            answers.len(),
            questions.len()
        ));
    }
    for (index, (question, answer)) in questions.iter().zip(answers).enumerate() {
        let position = index + 1;
        let mut selected = answer.selected_options.clone();
        selected.sort_unstable();
        selected.dedup();
        if selected.len() != answer.selected_options.len() {
            return Err(format!("第 {position} 个问题的选中项下标重复"));
        }
        if let Some(out_of_range) = selected
            .iter()
            .find(|option| **option >= question.options.len())
        {
            return Err(format!(
                "第 {position} 个问题的选中项下标 {out_of_range} 超出候选范围"
            ));
        }
        if question.multiple != Some(true) && selected.len() > 1 {
            return Err(format!("第 {position} 个问题不允许多选"));
        }
    }
    Ok(())
}

/// 把用户回答渲染成 question.md 描述的 Markdown 文本，用户完全没有回答时返回空文本
fn render_answers(questions: &[Question], answers: &[QuestionAnswer]) -> String {
    questions
        .iter()
        .zip(answers)
        .filter_map(|(question, answer)| render_answer(question, answer))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// 渲染一个问题的回答，用户既没有选中候选项也没有自由回答时返回 [`None`]
fn render_answer(question: &Question, answer: &QuestionAnswer) -> Option<String> {
    let mut selected = answer.selected_options.clone();
    selected.sort_unstable();
    let options = selected
        .iter()
        .filter_map(|index| question.options.get(*index))
        .map(|option| format!("- {}", option.brief))
        .collect::<Vec<_>>()
        .join("\n");
    let free_answer = answer.free_answer.trim();

    let mut sections = Vec::new();
    if !options.is_empty() {
        sections.push(format!("## 选中项\n\n{options}"));
    }
    if !free_answer.is_empty() {
        sections.push(format!("## 自由回答\n\n{free_answer}"));
    }
    if sections.is_empty() {
        return None;
    }
    Some(format!("# {}\n\n{}", question.brief, sections.join("\n\n")))
}

fn parse_questions(parameters: &Value) -> Result<Vec<Question>, String> {
    let Some(parameters) = parameters.as_object() else {
        return Err("参数非法，工具参数必须是 JSON 对象".to_owned());
    };
    if let Some(name) = parameters
        .keys()
        .find(|name| !matches!(name.as_str(), "questions"))
    {
        return Err(format!("参数 {name} 非法，不支持该参数"));
    }
    let Some(Value::Array(questions)) = parameters.get("questions") else {
        return Err("参数 questions 非法，questions 必须是非空数组".to_owned());
    };
    if questions.is_empty() {
        return Err("参数 questions 非法，questions 至少包含一个问题".to_owned());
    }
    questions.iter().enumerate().map(parse_question).collect()
}

fn parse_question((index, question): (usize, &Value)) -> Result<Question, String> {
    let Some(question) = question.as_object() else {
        return Err(format!(
            "参数 questions[{index}] 非法，问题必须是 JSON 对象"
        ));
    };
    if let Some(name) = question
        .keys()
        .find(|name| !matches!(name.as_str(), "brief" | "detail" | "options" | "multiple"))
    {
        return Err(format!("参数 questions[{index}].{name} 非法，不支持该参数"));
    }
    let brief = parse_brief(question.get("brief"), &format!("questions[{index}].brief"))?;
    let detail = parse_detail(
        question.get("detail"),
        &format!("questions[{index}].detail"),
    )?;
    let options = match question.get("options") {
        None => Vec::new(),
        Some(Value::Array(options)) => options
            .iter()
            .enumerate()
            .map(|(option_index, option)| parse_option(index, option_index, option))
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => {
            return Err(format!(
                "参数 questions[{index}].options 非法，options 必须是数组"
            ));
        }
    };
    let multiple = match question.get("multiple") {
        Some(Value::Bool(multiple)) => Some(*multiple),
        None if options.is_empty() => None,
        None => {
            return Err(format!(
                "参数 questions[{index}].multiple 非法，options 不为空时必须提供 multiple"
            ));
        }
        Some(_) => {
            return Err(format!(
                "参数 questions[{index}].multiple 非法，multiple 必须是布尔值"
            ));
        }
    };
    Ok(Question {
        brief,
        detail,
        options,
        multiple,
    })
}

fn parse_option(
    question_index: usize,
    option_index: usize,
    option: &Value,
) -> Result<QuestionOption, String> {
    let Some(option) = option.as_object() else {
        return Err(format!(
            "参数 questions[{question_index}].options[{option_index}] 非法，候选必须是 JSON 对象"
        ));
    };
    if let Some(name) = option
        .keys()
        .find(|name| !matches!(name.as_str(), "brief" | "detail"))
    {
        return Err(format!(
            "参数 questions[{question_index}].options[{option_index}].{name} 非法，不支持该参数"
        ));
    }
    Ok(QuestionOption {
        brief: parse_brief(
            option.get("brief"),
            &format!("questions[{question_index}].options[{option_index}].brief"),
        )?,
        detail: parse_detail(
            option.get("detail"),
            &format!("questions[{question_index}].options[{option_index}].detail"),
        )?,
    })
}

/// 读取必填的单行简述
fn parse_brief(value: Option<&Value>, name: &str) -> Result<String, String> {
    match value {
        Some(Value::String(brief)) if !brief.trim().is_empty() && !brief.contains(['\r', '\n']) => {
            Ok(brief.trim().to_owned())
        }
        _ => Err(format!(
            "参数 {name} 非法，{name} 必须是不含换行的非空字符串"
        )),
    }
}

/// 读取可选的详情
fn parse_detail(value: Option<&Value>, name: &str) -> Result<Option<String>, String> {
    match value {
        None => Ok(None),
        Some(Value::String(detail)) if !detail.trim().is_empty() => {
            Ok(Some(detail.trim().to_owned()))
        }
        Some(_) => Err(format!(
            "参数 {name} 非法，如果传入 {name} ，则 {name} 必须是非空字符串"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn system() -> System {
        System::new("sqlite::memory:").await.unwrap()
    }

    fn parameters() -> Value {
        json!({
            "questions": [
                {
                    "brief": "使用哪个语言？",
                    "detail": "后端服务",
                    "options": [
                        { "brief": "Rust（推荐）", "detail": "现有技术栈" },
                        { "brief": "Go" }
                    ],
                    "multiple": false
                },
                { "brief": "还有什么补充？" }
            ]
        })
    }

    fn answer(selected_options: &[usize], free_answer: &str) -> QuestionAnswer {
        QuestionAnswer {
            selected_options: selected_options.to_vec(),
            free_answer: free_answer.to_owned(),
        }
    }

    async fn exec_error(parameters: Value) -> String {
        let ToolExecOutcome::Sync(task) = exec(
            system().await,
            "agent".to_owned(),
            parameters,
            CancellationToken::new(),
        ) else {
            panic!("question must always execute synchronously");
        };
        match task.await.unwrap() {
            Ok(_) => panic!("question must not produce a tool result"),
            Err(error) => error,
        }
    }

    #[tokio::test]
    async fn interaction_asks_the_user_only_for_valid_parameters() {
        let system = system().await;
        let Interaction::Question { questions } =
            interact(system.clone(), "agent".to_owned(), &parameters()).unwrap()
        else {
            panic!("valid parameters must ask the user");
        };
        assert_eq!(questions.len(), 2);
        assert_eq!(questions[0].brief, "使用哪个语言？");
        assert_eq!(questions[0].detail.as_deref(), Some("后端服务"));
        assert_eq!(questions[0].options.len(), 2);
        assert_eq!(questions[0].options[0].brief, "Rust（推荐）");
        assert_eq!(
            questions[0].options[0].detail.as_deref(),
            Some("现有技术栈")
        );
        assert_eq!(questions[0].options[1].brief, "Go");
        assert_eq!(questions[0].options[1].detail, None);
        assert_eq!(questions[0].multiple, Some(false));
        assert_eq!(questions[1].brief, "还有什么补充？");
        assert!(questions[1].options.is_empty());
        assert_eq!(questions[1].multiple, None);

        // 没有候选时 multiple 可以省略，也可以照常提供
        for (multiple, expected) in [
            (None, None),
            (Some(false), Some(false)),
            (Some(true), Some(true)),
        ] {
            let mut question = json!({ "brief": "问题", "options": [] });
            if let Some(multiple) = multiple {
                question["multiple"] = json!(multiple);
            }
            let Interaction::Question { questions } = interact(
                system.clone(),
                "agent".to_owned(),
                &json!({ "questions": [question] }),
            )
            .unwrap() else {
                panic!("valid parameters must ask the user");
            };
            assert_eq!(questions[0].multiple, expected);
        }

        // 参数非法时工具不会产生任何副作用，交互阶段直接报错
        for invalid in [
            json!(null),
            json!({}),
            json!({ "questions": [] }),
            json!({ "questions": "ask" }),
            json!({ "questions": [{ "brief": "问题" }], "title": "ask" }),
            json!({ "questions": ["问题"] }),
            json!({ "questions": [{ "detail": "只有详情" }] }),
            json!({ "questions": [{ "brief": "  " }] }),
            json!({ "questions": [{ "brief": "问题\n换行" }] }),
            json!({ "questions": [{ "brief": "问题", "detail": "" }] }),
            json!({ "questions": [{ "brief": "问题", "unknown": true }] }),
            json!({ "questions": [{ "brief": "问题", "options": {} }] }),
            json!({ "questions": [{ "brief": "问题", "options": [{}] }] }),
            json!({ "questions": [{ "brief": "问题", "options": [{ "brief": "候选" }] }] }),
            json!({
                "questions": [{
                    "brief": "问题",
                    "options": [{ "brief": "候选" }],
                    "multiple": "yes"
                }]
            }),
        ] {
            assert!(
                matches!(
                    interact(system.clone(), "agent".to_owned(), &invalid),
                    Err(InteractionError::InvalidParameter { name, .. }) if name == "question"
                ),
                "{invalid}"
            );
        }
    }

    #[tokio::test]
    async fn preflight_renders_the_answers_as_markdown() {
        let result = preflight(
            system().await,
            "agent".to_owned(),
            &parameters(),
            InteractionResult::Question {
                answers: vec![answer(&[1], "  "), answer(&[], " 用 Go 吧 ")],
            },
        )
        .expect("a question result must be accepted")
        .expect("a question result must produce the tool result");
        assert_eq!(
            result.text,
            "# 使用哪个语言？\n\n## 选中项\n\n- Go\n\n# 还有什么补充？\n\n## 自由回答\n\n用 Go 吧"
        );
        assert!(result.media_list.is_empty());
    }

    #[tokio::test]
    async fn preflight_lists_selected_options_in_candidate_order() {
        let parameters = json!({
            "questions": [{
                "brief": "选择",
                "options": [{ "brief": "A" }, { "brief": "B" }, { "brief": "C" }],
                "multiple": true
            }]
        });
        let result = preflight(
            system().await,
            "agent".to_owned(),
            &parameters,
            InteractionResult::Question {
                answers: vec![answer(&[2, 0], "")],
            },
        )
        .expect("a question result must be accepted")
        .expect("a question result must produce the tool result");
        assert_eq!(result.text, "# 选择\n\n## 选中项\n\n- A\n- C");
    }

    #[tokio::test]
    async fn preflight_returns_empty_text_when_the_user_does_not_answer() {
        let result = preflight(
            system().await,
            "agent".to_owned(),
            &parameters(),
            InteractionResult::Question {
                answers: vec![answer(&[], ""), answer(&[], "   ")],
            },
        )
        .expect("a question result must be accepted")
        .expect("a question result must produce the tool result");
        assert_eq!(result.text, "");
    }

    #[tokio::test]
    async fn preflight_reports_mismatched_variants_and_invalid_answers() {
        let system = system().await;
        // 合法参数只会发起提问交互，提问结果以外的交互结果说明交互与工具不匹配
        assert!(matches!(
            preflight(
                system.clone(),
                "agent".to_owned(),
                &parameters(),
                InteractionResult::None
            ),
            Err(PreflightError::ResultVariantMismatch { name }) if name == "question"
        ));
        assert!(matches!(
            preflight(
                system.clone(),
                "agent".to_owned(),
                &json!({}),
                InteractionResult::Question { answers: vec![] }
            ),
            Err(PreflightError::InvalidParameter { name, .. }) if name == "question"
        ));
        // 回答与问题不一致属于工具自己定义的错误
        for invalid in [
            vec![answer(&[0], "")],
            vec![answer(&[9], ""), answer(&[], "")],
        ] {
            assert!(matches!(
                preflight(
                    system.clone(),
                    "agent".to_owned(),
                    &parameters(),
                    InteractionResult::Question { answers: invalid }
                ),
                Err(PreflightError::Tool { name, .. }) if name == "question"
            ));
        }
    }

    #[tokio::test]
    async fn exec_only_reports_errors_for_direct_calls() {
        assert_eq!(
            exec_error(json!({ "questions": [] })).await,
            "参数 questions 非法，questions 至少包含一个问题"
        );
        assert_eq!(
            exec_error(parameters()).await,
            "question 工具只能通过用户交互产生结果"
        );
    }

    #[test]
    fn validate_answers_rejects_results_that_do_not_match_the_questions() {
        let questions = parse_questions(&parameters()).unwrap();
        assert!(validate_answers(&questions, &[answer(&[1], "用 Go"), answer(&[], "")]).is_ok());
        for invalid in [
            vec![],
            vec![answer(&[0], ""), answer(&[], ""), answer(&[], "")],
            vec![answer(&[2], ""), answer(&[], "")],
            vec![answer(&[0, 0], ""), answer(&[], "")],
            vec![answer(&[0, 1], ""), answer(&[], "")],
        ] {
            assert!(
                validate_answers(&questions, &invalid).is_err(),
                "{invalid:?}"
            );
        }
    }
}
