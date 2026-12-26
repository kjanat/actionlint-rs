use crate::lowering::alias_use_sites::alias_uses_of;
use crate::lowering::loose_mapping_definitions::LooseMappingDefinition;
use crate::lowering::lowerer::ConditionPlace;
use crate::lowering::lowerer::Emptiness;
use crate::lowering::lowerer::Expressions;
use crate::lowering::lowerer::Fields;
use crate::lowering::lowerer::Lowerer;
use crate::lowering::problems::ExpectedShape;
use crate::lowering::problems::LoweringProblemKind;
use crate::lowering::problems::ValueDomain;
use crate::lowering::uses_references::UsesOwner;
use crate::model::CalledWorkflowSecrets;
use crate::model::Job;
use crate::model::JobKind;
use crate::model::JobNeeds;
use crate::model::Jobs;
use crate::model::MappingPosition;
use crate::model::ReusableWorkflowCallJob;
use crate::model::ScalarValue;
use crate::model::Spanned;
use crate::model::StepRunningJob;
use crate::model::Templated;
use crate::template_tree::TemplateNode;

impl Lowerer {
    pub(crate) fn jobs(&mut self, node: &TemplateNode<'_>) -> Option<Jobs> {
        let classified = self.classified(node, Expressions::Forbidden)?;
        let span = classified.span;
        let mut jobs = Vec::new();
        for entry in classified.literal_entries {
            if entry.key.value.is_empty() {
                self.report(entry.key.span, LoweringProblemKind::EmptyString);
            }
            jobs.extend(self.job(entry.key, entry.value));
        }
        Some(Jobs { span, jobs })
    }

    fn job(&mut self, id: Spanned<String>, node: &TemplateNode<'_>) -> Option<Job> {
        let allowed = Expressions::Allowed;
        let classified = self.classified(node, Expressions::Forbidden)?;
        let calls_reusable_workflow = classified.literal_keys().any(|key| key == "uses");
        let position = if calls_reusable_workflow {
            MappingPosition::ReusableWorkflowCallJob
        } else {
            MappingPosition::StepRunningJob
        };
        let fields = self.recognise(classified, position, Expressions::Forbidden);
        let kind = if calls_reusable_workflow {
            JobKind::ReusableWorkflowCall(Box::new(self.reusable_workflow_call(&fields)))
        } else {
            JobKind::StepRunning(Box::new(self.step_running_job(&fields)))
        };
        Some(Job {
            span: fields.span,
            alias_uses: alias_uses_of(&fields),
            id,
            name: fields
                .value("name")
                .and_then(|value| self.templated_text(value, allowed, Emptiness::Allowed)),
            needs: fields.value("needs").and_then(|value| {
                self.texts_or_text(value).map(|job_ids| JobNeeds {
                    span: value.span,
                    job_ids,
                })
            }),
            condition: fields
                .value("if")
                .and_then(|value| self.condition(value, ConditionPlace::JobOrStep)),
            permissions: fields
                .value("permissions")
                .and_then(|value| self.permissions(value)),
            concurrency: fields
                .value("concurrency")
                .and_then(|value| self.concurrency(value)),
            strategy: fields
                .value("strategy")
                .and_then(|value| self.strategy(value)),
            cache_mode: fields
                .value("cache-mode")
                .and_then(|value| self.cache_mode(value)),
            kind,
        })
    }

    fn step_running_job(&mut self, fields: &Fields<'_, '_>) -> StepRunningJob {
        let allowed = Expressions::Allowed;
        StepRunningJob {
            runs_on: fields
                .value("runs-on")
                .and_then(|value| self.runs_on(value)),
            timeout_minutes: fields
                .value("timeout-minutes")
                .and_then(|value| self.templated_number(value, allowed)),
            cancel_timeout_minutes: fields
                .value("cancel-timeout-minutes")
                .and_then(|value| self.templated_number(value, allowed)),
            continue_on_error: fields
                .value("continue-on-error")
                .and_then(|value| self.templated_boolean(value, allowed)),
            container: fields.value("container").and_then(|value| {
                self.container(value, MappingPosition::JobContainer, Emptiness::Forbidden)
            }),
            services: fields
                .value("services")
                .and_then(|value| self.services(value)),
            environment_variables: fields.value("env").and_then(|value| {
                self.environment_variables(value, allowed, LooseMappingDefinition::JobEnv)
            }),
            deployment_environment: fields
                .value("environment")
                .and_then(|value| self.deployment_environment(value)),
            outputs: fields.value("outputs").and_then(|value| {
                self.templated_mapping(
                    value,
                    Expressions::Forbidden,
                    Emptiness::Forbidden,
                    LooseMappingDefinition::JobOutputs,
                    |lowerer, value| lowerer.templated_text(value, allowed, Emptiness::Allowed),
                )
            }),
            defaults: fields
                .value("defaults")
                .and_then(|value| self.defaults(value, allowed)),
            steps: fields
                .value("steps")
                .and_then(|value| self.step_list(value)),
            snapshot: fields
                .value("snapshot")
                .and_then(|value| self.snapshot(value)),
        }
    }

    fn reusable_workflow_call(&mut self, fields: &Fields<'_, '_>) -> ReusableWorkflowCallJob {
        ReusableWorkflowCallJob {
            uses: fields
                .value("uses")
                .and_then(|value| self.uses_specification(value, UsesOwner::Job)),
            inputs: fields.value("with").and_then(|value| {
                self.templated_mapping(
                    value,
                    Expressions::Forbidden,
                    Emptiness::Forbidden,
                    LooseMappingDefinition::WorkflowJobWith,
                    Self::templated_scalar_keeping_null,
                )
            }),
            secrets: fields
                .value("secrets")
                .and_then(|value| self.called_workflow_secrets(value)),
        }
    }

    fn templated_scalar(&mut self, node: &TemplateNode<'_>) -> Option<Templated<ScalarValue>> {
        self.templated(node, Expressions::Allowed, Self::scalar_value)
    }

    fn templated_scalar_keeping_null(
        &mut self,
        node: &TemplateNode<'_>,
    ) -> Option<Templated<ScalarValue>> {
        self.templated(node, Expressions::Allowed, Self::scalar_value_keeping_null)
    }

    fn called_workflow_secrets(
        &mut self,
        node: &TemplateNode<'_>,
    ) -> Option<CalledWorkflowSecrets> {
        if node.as_mapping().is_some() {
            return self
                .templated_mapping(
                    node,
                    Expressions::Forbidden,
                    Emptiness::Forbidden,
                    LooseMappingDefinition::WorkflowJobSecretsMapping,
                    Self::templated_scalar,
                )
                .map(CalledWorkflowSecrets::Passed);
        }
        let text = self.plain(node, |lowerer, node| {
            lowerer.text_expecting(
                node,
                Emptiness::Allowed,
                &[ExpectedShape::String, ExpectedShape::Mapping],
            )
        })?;
        if text.value == "inherit" {
            return Some(CalledWorkflowSecrets::Inherit { span: text.span });
        }
        self.report(
            text.span,
            LoweringProblemKind::DisallowedValue {
                domain: ValueDomain::CalledWorkflowSecrets,
                found: text.value,
                allowed: &["inherit"],
            },
        );
        None
    }
}
