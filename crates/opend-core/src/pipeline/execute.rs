use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use opend_engine::agent::{run_execution, ExecutionConfig};
use opend_engine::hooks::NoopHooks;

use crate::memory;
use crate::skill::prompt::{build_activated_skills_instructions, build_available_skills_xml};
use crate::skill::resolver::collect_skill_metadata_refs;
use crate::types::TaskState;

use super::context::PipelineContext;
use super::stage::Stage;

pub struct ExecuteStage;

#[async_trait]
impl Stage for ExecuteStage {
    fn id(&self) -> &str {
        "execute"
    }

    async fn execute(&self, ctx: &mut PipelineContext) -> anyhow::Result<()> {
        ctx.set_state(TaskState::Executing);

        let provider = ctx
            .provider
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No provider set in context"))?;

        let mut tools = ctx.tools.take().unwrap_or_default();

        let agent_config = ctx
            .agent
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No agent profile in context"))?;

        let (clean_inputs, processed_memory) =
            memory::process_memory(&ctx.request.inputs, &agent_config.memory);
        ctx.processed_memory = processed_memory.clone();

        let hooks = ctx
            .hooks
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(NoopHooks));

        let cancellation_token = CancellationToken::new();
        if let Some(ref task_ctx) = ctx.task_context {
            let remaining = task_ctx.remaining();
            let token = cancellation_token.clone();
            tokio::spawn(async move {
                tokio::time::sleep(remaining).await;
                token.cancel();
            });
        }

        let temperature = ctx.request.temperature.unwrap_or(0.7);
        let user_prompt = ctx.request.system_prompt.clone();

        let mut system_prompt_parts: Vec<String> = Vec::new();

        let node_meta_refs: Vec<&crate::skill::SkillMetadata> =
            ctx.node_skill_metadata.iter().collect();
        let all_meta_refs = collect_skill_metadata_refs(&node_meta_refs, &ctx.activated_skills);
        let xml = build_available_skills_xml(&all_meta_refs);
        if !xml.is_empty() {
            system_prompt_parts.push(xml);
        }

        if !ctx.activated_skills.is_empty() {
            let allowed: std::collections::HashSet<&str> = ctx
                .activated_skills
                .iter()
                .flat_map(|s| s.metadata.allowed_tools.iter().map(|t| t.as_str()))
                .collect();

            if !allowed.is_empty() {
                let before_count = tools.len();
                tools.retain(|t| allowed.contains(t.name()));
                let filtered = before_count - tools.len();
                if filtered > 0 {
                    tracing::info!(
                        filtered_count = filtered,
                        "Tools filtered by skill allowed_tools"
                    );
                }
            }

            let instructions_tuples: Vec<(crate::skill::SkillMetadata, String)> = ctx
                .activated_skills
                .iter()
                .map(|s| (s.metadata.clone(), s.instructions.clone()))
                .collect();
            let instr = build_activated_skills_instructions(&instructions_tuples);
            if !instr.is_empty() {
                system_prompt_parts.push(instr);
            }
        }

        if let Some(up) = user_prompt {
            system_prompt_parts.push(up);
        }

        let system_prompt = if system_prompt_parts.is_empty() {
            None
        } else {
            Some(system_prompt_parts.join("\n\n"))
        };

        let exec_config = ExecutionConfig {
            provider_name: ctx.request.provider.provider_type.clone(),
            model: ctx.request.provider.model.clone(),
            temperature,
            max_iterations: agent_config.policy.max_llm_calls as usize,
            cancellation_token: Some(cancellation_token),
            hooks: Some(hooks),
            system_prompt,
        };

        let output = run_execution(
            provider.as_ref(),
            &tools,
            &ctx.request.intent,
            &clean_inputs,
            exec_config,
        )
        .await?;

        let scrubbed_text = ctx.secret_scrubber.scrub(&output.result_text);

        let result_json = serde_json::json!({
            "text": scrubbed_text,
            "iterations": output.iterations,
            "total_llm_calls": output.total_llm_calls,
            "total_tool_calls": output.total_tool_calls,
        });

        ctx.result = Some(memory::attach_memory(&result_json, ctx.processed_memory.take()));

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::skill::prompt::{build_activated_skills_instructions, build_available_skills_xml};
    use crate::skill::resolver::collect_skill_metadata_refs;
    use crate::skill::{LoadedSkill, SkillMetadata};

    fn test_meta(name: &str, desc: &str) -> SkillMetadata {
        SkillMetadata {
            name: name.into(),
            description: desc.into(),
            license: None,
            compatibility: None,
            metadata: HashMap::new(),
            allowed_tools: vec![],
        }
    }

    #[test]
    fn system_prompt_with_skills_and_user_prompt() {
        let meta_a = test_meta("skill-a", "Does A things");
        let meta_b = test_meta("skill-b", "Does B things");

        let node_refs: Vec<&SkillMetadata> = vec![&meta_a, &meta_b];
        let loaded_a = LoadedSkill {
            metadata: meta_a.clone(),
            instructions: "Run step 1 for A".into(),
        };
        let loaded_skills = vec![loaded_a];

        let all_meta_refs = collect_skill_metadata_refs(&node_refs, &loaded_skills);
        let xml = build_available_skills_xml(&all_meta_refs);

        let instructions_tuples = vec![
            (meta_a.clone(), "Run step 1 for A".to_string()),
        ];
        let instr = build_activated_skills_instructions(&instructions_tuples);

        let user_prompt = "You are a helpful assistant.".to_string();

        let mut system_prompt_parts: Vec<String> = Vec::new();
        if !xml.is_empty() {
            system_prompt_parts.push(xml.clone());
        }
        if !instr.is_empty() {
            system_prompt_parts.push(instr.clone());
        }
        system_prompt_parts.push(user_prompt.clone());

        let system_prompt = system_prompt_parts.join("\n\n");

        assert!(system_prompt.starts_with("<available_skills>"));

        let xml_end = system_prompt.find("</available_skills>").unwrap();
        let instr_start = system_prompt.find("## Active Skills").unwrap();
        let user_start = system_prompt.find("You are a helpful assistant.").unwrap();
        assert!(xml_end < instr_start, "skills XML must come before instructions");
        assert!(instr_start < user_start, "instructions must come before user prompt");

        assert!(system_prompt.contains(&xml));
        assert!(system_prompt.contains(&instr));
        assert!(system_prompt.contains(&user_prompt));

        let xml_pos = system_prompt.find(&xml).unwrap();
        let instr_pos = system_prompt.find(&instr).unwrap();
        let user_pos = system_prompt.find(&user_prompt).unwrap();
        assert_eq!(xml_pos, 0, "skills XML should be the first section");
        assert!(instr_pos > xml_pos + xml.len());
        assert!(user_pos > instr_pos + instr.len());
    }
}
