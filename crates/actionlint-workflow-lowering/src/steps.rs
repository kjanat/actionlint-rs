use actionlint_template_tree::{TemplateNode, TemplateNodeKind, TemplateScalar};

use crate::alias_use_sites::alias_uses_of;
use crate::loose_mapping_definitions::LooseMappingDefinition;
use actionlint_workflow_model::{
    CancelBackgroundStep, MappingPosition, ParallelSteps, RunScriptStep, Step, StepExecution,
    StepExecutionCandidate, StepList, StepSequenceItem, TextWithSourceMap, UsesActionStep,
    WaitAllValue, WaitForAllBackgroundSteps, WaitForBackgroundSteps,
};
use actionlint_yaml_syntax::CoreSchemaScalarKind;

use crate::embedded_values::text_source_map_of_scalar;
use crate::key_table::{COMPOSITE_STEP_KIND_KEYS, STEP_KIND_KEYS};
use crate::lowerer::{Emptiness, Expressions, Fields, Lowerer};
use crate::mapping_reading::ClassifiedMapping;
use crate::problems::{ExpectedShape, LoweringProblemKind};
use crate::uses_references::UsesOwner;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepOwner {
    Job,
    CompositeAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepKindKey {
    Run,
    Uses,
    Wait,
    WaitAll,
    Cancel,
    Parallel,
}

const JOB_STEP_KIND_KEYS: &[StepKindKey] = &[
    StepKindKey::Run,
    StepKindKey::Uses,
    StepKindKey::Wait,
    StepKindKey::WaitAll,
    StepKindKey::Cancel,
    StepKindKey::Parallel,
];

const COMPOSITE_ACTION_STEP_KIND_KEYS: &[StepKindKey] = &[StepKindKey::Run, StepKindKey::Uses];

impl StepKindKey {
    fn key_text(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Uses => "uses",
            Self::Wait => "wait",
            Self::WaitAll => "wait-all",
            Self::Cancel => "cancel",
            Self::Parallel => "parallel",
        }
    }
}

impl StepOwner {
    fn kind_key_texts(self) -> &'static [&'static str] {
        match self {
            Self::Job => STEP_KIND_KEYS,
            Self::CompositeAction => COMPOSITE_STEP_KIND_KEYS,
        }
    }

    fn kind_keys(self) -> &'static [StepKindKey] {
        match self {
            Self::Job => JOB_STEP_KIND_KEYS,
            Self::CompositeAction => COMPOSITE_ACTION_STEP_KIND_KEYS,
        }
    }

    fn position(self, kind: Option<StepKindKey>) -> MappingPosition {
        match (self, kind) {
            (Self::Job, Some(StepKindKey::Run)) => MappingPosition::RunScriptStep,
            (Self::Job, Some(StepKindKey::Uses)) => MappingPosition::UsesActionStep,
            (Self::Job, Some(StepKindKey::Wait)) => MappingPosition::WaitStep,
            (Self::Job, Some(StepKindKey::WaitAll)) => MappingPosition::WaitAllStep,
            (Self::Job, Some(StepKindKey::Cancel)) => MappingPosition::CancelStep,
            (Self::Job, Some(StepKindKey::Parallel)) => MappingPosition::ParallelSteps,
            (Self::Job, None) => MappingPosition::UndeterminedStep,
            (Self::CompositeAction, Some(StepKindKey::Run)) => {
                MappingPosition::CompositeRunScriptStep
            }
            (Self::CompositeAction, Some(StepKindKey::Uses)) => {
                MappingPosition::CompositeUsesActionStep
            }
            (Self::CompositeAction, _) => MappingPosition::UndeterminedCompositeStep,
        }
    }

    fn shell_expressions(self) -> Expressions {
        match self {
            Self::Job => Expressions::Forbidden,
            Self::CompositeAction => Expressions::Allowed,
        }
    }
}

fn wait_all_value(lowerer: &mut Lowerer, node: &TemplateNode<'_>) -> Option<WaitAllValue> {
    match &node.kind {
        TemplateNodeKind::Scalar(TemplateScalar::Literal(literal))
            if literal.core_schema_kind == CoreSchemaScalarKind::Null =>
        {
            Some(WaitAllValue::Null)
        }
        TemplateNodeKind::Scalar(TemplateScalar::Literal(literal))
            if literal.core_schema_kind == CoreSchemaScalarKind::Boolean =>
        {
            Some(WaitAllValue::Boolean(
                literal.value.eq_ignore_ascii_case("true"),
            ))
        }
        TemplateNodeKind::Scalar(_)
        | TemplateNodeKind::Sequence(_)
        | TemplateNodeKind::Mapping(_)
        | TemplateNodeKind::Unavailable(_) => {
            lowerer.wrong_shape(node, &[ExpectedShape::Null, ExpectedShape::Boolean]);
            None
        }
    }
}

impl Lowerer {
    pub(crate) fn step_list(&mut self, node: &TemplateNode<'_>) -> Option<StepList> {
        let items = self.plain(node, |lowerer, node| {
            lowerer.sequence(node, Self::step_sequence_item)
        })?;
        Some(StepList {
            span: items.span,
            items: items.value,
        })
    }

    fn step_sequence_item(&mut self, node: &TemplateNode<'_>) -> Option<StepSequenceItem> {
        let classified = self.classified(node, Expressions::Forbidden)?;
        let (kinds, fields) = self.step_fields(classified, StepOwner::Job);
        Some(match self.step_execution(&fields, &kinds, StepOwner::Job) {
            Ok(execution) => StepSequenceItem::Step(Box::new(self.step(&fields, execution))),
            Err(parallel) => StepSequenceItem::Parallel(parallel),
        })
    }

    pub(crate) fn composite_step(&mut self, node: &TemplateNode<'_>) -> Option<Step> {
        let classified = self.classified(node, Expressions::Forbidden)?;
        let (kinds, fields) = self.step_fields(classified, StepOwner::CompositeAction);
        let execution = self
            .step_execution(&fields, &kinds, StepOwner::CompositeAction)
            .unwrap_or(StepExecution::Undetermined);
        Some(self.step(&fields, execution))
    }

    fn parallel_steps(&mut self, fields: &Fields<'_, '_>) -> ParallelSteps {
        let steps = fields.value("parallel").and_then(|value| {
            self.plain(value, |lowerer, value| {
                lowerer.sequence(value, Self::step_sequence_item)
            })
        });
        ParallelSteps {
            span: fields.span,
            steps: steps.map(|steps| steps.value).unwrap_or_default(),
        }
    }

    fn step_fields<'tree, 'yaml>(
        &mut self,
        classified: ClassifiedMapping<'tree, 'yaml>,
        owner: StepOwner,
    ) -> (Vec<StepKindKey>, Fields<'tree, 'yaml>) {
        let present: Vec<StepKindKey> = owner
            .kind_keys()
            .iter()
            .copied()
            .filter(|kind| classified.literal_keys().any(|key| key == kind.key_text()))
            .collect();
        let position = match present.as_slice() {
            [kind] => owner.position(Some(*kind)),
            _ => owner.position(None),
        };
        match present.as_slice() {
            [] => self.report(
                classified.span,
                LoweringProblemKind::MissingOneOfKeys {
                    keys: owner.kind_key_texts(),
                    position,
                },
            ),
            [_] => {}
            several => self.report(
                classified.span,
                LoweringProblemKind::AmbiguousStepKind {
                    keys: several.iter().map(|kind| kind.key_text()).collect(),
                    position,
                },
            ),
        }
        let fields = self.recognise(classified, position, Expressions::Forbidden);
        (present, fields)
    }

    fn step_execution(
        &mut self,
        fields: &Fields<'_, '_>,
        kinds: &[StepKindKey],
        owner: StepOwner,
    ) -> Result<StepExecution, ParallelSteps> {
        match kinds {
            [] => Ok(StepExecution::Undetermined),
            [kind] => self
                .step_execution_candidate(fields, *kind, owner)
                .into_step_execution(),
            several => Ok(StepExecution::Ambiguous(
                several
                    .iter()
                    .map(|kind| self.step_execution_candidate(fields, *kind, owner))
                    .collect(),
            )),
        }
    }

    fn step(&mut self, fields: &Fields<'_, '_>, execution: StepExecution) -> Step {
        let allowed = Expressions::Allowed;
        Step {
            span: fields.span,
            id: fields
                .value("id")
                .and_then(|value| self.plain_text(value, Emptiness::Forbidden)),
            name: fields
                .value("name")
                .and_then(|value| self.templated_text(value, allowed, Emptiness::Allowed)),
            continue_on_error: fields
                .value("continue-on-error")
                .and_then(|value| self.templated_boolean(value, allowed)),
            execution,
            alias_uses: alias_uses_of(fields),
        }
    }

    fn step_execution_candidate(
        &mut self,
        fields: &Fields<'_, '_>,
        kind: StepKindKey,
        owner: StepOwner,
    ) -> StepExecutionCandidate {
        let allowed = Expressions::Allowed;
        let condition = |lowerer: &mut Self| {
            fields
                .value("if")
                .and_then(|value| lowerer.condition(value, allowed))
        };
        let timeout_minutes = |lowerer: &mut Self| {
            fields
                .value("timeout-minutes")
                .and_then(|value| lowerer.templated_number(value, allowed))
        };
        let environment_variables = |lowerer: &mut Self| {
            fields.value("env").and_then(|value| {
                lowerer.environment_variables(value, allowed, LooseMappingDefinition::StepEnv)
            })
        };
        let background = |lowerer: &mut Self| {
            fields
                .value("background")
                .and_then(|value| lowerer.plain(value, Self::boolean))
        };
        match kind {
            StepKindKey::Run => StepExecutionCandidate::RunScript(RunScriptStep {
                condition: condition(self),
                timeout_minutes: timeout_minutes(self),
                environment_variables: environment_variables(self),
                script: fields
                    .value("run")
                    .and_then(|value| self.templated_text(value, allowed, Emptiness::Allowed)),
                script_text: fields
                    .value("run")
                    .and_then(|value| value.yaml.as_scalar())
                    .map(|scalar| TextWithSourceMap {
                        text: scalar.value.clone(),
                        source_map: text_source_map_of_scalar(scalar),
                    }),
                working_directory: fields
                    .value("working-directory")
                    .and_then(|value| self.templated_text(value, allowed, Emptiness::Forbidden)),
                shell: fields.value("shell").and_then(|value| {
                    self.templated_text(value, owner.shell_expressions(), Emptiness::Forbidden)
                }),
                background: background(self),
            }),
            StepKindKey::Uses => StepExecutionCandidate::UsesAction(UsesActionStep {
                condition: condition(self),
                timeout_minutes: timeout_minutes(self),
                environment_variables: environment_variables(self),
                uses: fields
                    .value("uses")
                    .and_then(|value| self.uses_specification(value, UsesOwner::Step)),
                inputs: fields.value("with").and_then(|value| {
                    self.templated(value, allowed, |lowerer, value| {
                        lowerer.templated_mapping(
                            value,
                            allowed,
                            Emptiness::Forbidden,
                            LooseMappingDefinition::StepWith,
                            |lowerer, value| {
                                lowerer.templated_text(value, allowed, Emptiness::Allowed)
                            },
                        )
                    })
                }),
                background: background(self),
            }),
            // GitHub loaded an expression in `wait` and in `cancel`.
            //
            // - an expression in `wait`: the workflow ran
            //   ([probe file][wait-with-expression], [run][wait-with-expression-run])
            // - an expression in `cancel`: the workflow ran
            //   ([probe file][expression-in-cancel], [run][expression-in-cancel-run])
            //
            // [wait-with-expression]: https://github.com/kjanat/actionlint-rs/blob/2a070a00d9f72aa65865364c451cd61f2761bbf2/.github/workflows/probe-wait-with-expression.yml
            // [wait-with-expression-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48074542905
            // [expression-in-cancel]: https://github.com/kjanat/actionlint-rs/blob/84cdb1bc0eac4c2c31a6bd154bfd6fda2cc127fd/.github/workflows/probe-expression-in-cancel.yml
            // [expression-in-cancel-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48080443480
            StepKindKey::Wait => {
                StepExecutionCandidate::WaitForBackgroundSteps(WaitForBackgroundSteps {
                    step_ids: fields.value("wait").and_then(|value| {
                        self.templated(value, allowed, |lowerer, value| {
                            lowerer.texts_or_text(value)
                        })
                    }),
                })
            }
            StepKindKey::WaitAll => {
                StepExecutionCandidate::WaitForAllBackgroundSteps(WaitForAllBackgroundSteps {
                    value: fields
                        .value("wait-all")
                        .and_then(|value| self.plain(value, wait_all_value)),
                })
            }
            StepKindKey::Cancel => {
                StepExecutionCandidate::CancelBackgroundStep(CancelBackgroundStep {
                    step_id: fields.value("cancel").and_then(|value| {
                        self.templated_text(value, allowed, Emptiness::Forbidden)
                    }),
                })
            }
            StepKindKey::Parallel => StepExecutionCandidate::Parallel(self.parallel_steps(fields)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StepOwner;

    #[test]
    fn step_kind_keys_spell_the_key_table_entries_in_order() {
        for owner in [StepOwner::Job, StepOwner::CompositeAction] {
            let spelled: Vec<&str> = owner
                .kind_keys()
                .iter()
                .map(|kind| kind.key_text())
                .collect();
            similar_asserts::assert_eq!(actual: owner.kind_key_texts(), expected: spelled);
        }
    }
}
