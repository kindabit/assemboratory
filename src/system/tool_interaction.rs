use crate::{
    service::tool_store::{InteractionResult, PendingInteraction, ResolveInteractionError},
    system::System,
};

impl System {
    /// 结算指定 Agent 的指定工具交互
    ///
    /// 交互结果必须与交互本身的变体一一对应；结算成功后等待该交互的 Agent Actor 才会继续执行工具。
    /// 交互只存在于内存，结算之前进程退出不会留下任何需要清理的东西。
    pub async fn resolve_tool_interaction(
        &self,
        agent_id: &str,
        interaction_id: i64,
        interaction_result: InteractionResult,
    ) -> Result<(), ResolveInteractionError> {
        self.tool_store()
            .resolve_interaction(self.clone(), agent_id, interaction_id, interaction_result)
            .await
    }

    /// 列出指定 Agent 尚未结算的工具交互，按 interaction_id 升序
    pub async fn list_tool_interactions(&self, agent_id: &str) -> Vec<PendingInteraction> {
        self.tool_store().interactions(agent_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::tool_store::Interaction;

    fn approval() -> Interaction {
        Interaction::Approval {
            message: "run shell".to_owned(),
        }
    }

    fn approved() -> InteractionResult {
        InteractionResult::Approval {
            is_approved: true,
            reject_reason: String::new(),
        }
    }

    async fn system_with_topic(agent_id: &str) -> System {
        let system = System::new("sqlite::memory:").await.unwrap();
        system
            .agent_event_hub()
            .create_topic(agent_id)
            .await
            .unwrap();
        system
    }

    #[tokio::test]
    async fn resolving_a_pending_interaction_releases_its_waiter() {
        let system = system_with_topic("agent").await;
        let (interaction_id, response) = system
            .tool_store()
            .register_interaction_for_test(&system, "agent", approval())
            .await;
        let pending = system.list_tool_interactions("agent").await;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].interaction_id, interaction_id);
        assert!(system.list_tool_interactions("other").await.is_empty());

        system
            .resolve_tool_interaction(
                "agent",
                interaction_id,
                InteractionResult::Approval {
                    is_approved: false,
                    reject_reason: "no".to_owned(),
                },
            )
            .await
            .unwrap();
        assert!(matches!(
            response.await.unwrap(),
            InteractionResult::Approval {
                is_approved: false,
                ..
            }
        ));
        assert!(system.list_tool_interactions("agent").await.is_empty());
    }

    #[tokio::test]
    async fn resolving_rejects_unknown_interactions_and_mismatched_results() {
        let system = system_with_topic("agent").await;
        assert!(matches!(
            system
                .resolve_tool_interaction("agent", 42, approved())
                .await,
            Err(ResolveInteractionError::InteractionNotFound { .. })
        ));

        let (interaction_id, response) = system
            .tool_store()
            .register_interaction_for_test(&system, "agent", approval())
            .await;
        assert!(matches!(
            system
                .resolve_tool_interaction("agent", interaction_id, InteractionResult::None)
                .await,
            Err(ResolveInteractionError::ResultVariantMismatch { .. })
        ));
        assert_eq!(system.list_tool_interactions("agent").await.len(), 1);

        system
            .resolve_tool_interaction("agent", interaction_id, approved())
            .await
            .unwrap();
        assert!(matches!(
            response.await.unwrap(),
            InteractionResult::Approval {
                is_approved: true,
                ..
            }
        ));
    }
}
