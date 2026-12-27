use actionlint_diagnostics::source_text::Span;

use crate::lowering::alias_use_sites::alias_uses_of;
use crate::lowering::loose_mapping_definitions::LooseMappingDefinition;
use crate::model::COMPOSITE_STEP_KIND_KEYS;
use crate::model::CancelBackgroundStep;
use crate::model::MappingPosition;
use crate::model::ParallelSteps;
use crate::model::RunScriptStep;
use crate::model::STEP_KIND_KEYS;
use crate::model::Step;
use crate::model::StepExecution;
use crate::model::StepExecutionCandidate;
use crate::model::StepList;
use crate::model::StepSequenceItem;
use crate::model::TextWithSourceMap;
use crate::model::UsesActionStep;
use crate::model::WaitAllValue;
use crate::model::WaitForAllBackgroundSteps;
use crate::model::WaitForBackgroundSteps;
use crate::template_tree::TemplateNode;
use crate::template_tree::TemplateNodeKind;
use crate::template_tree::TemplateScalar;
use actionlint_yaml_syntax::CoreSchemaScalarKind;

use crate::lowering::embedded_values::text_source_map_of_scalar;
use crate::lowering::lowerer::ConditionPlace;
use crate::lowering::lowerer::Emptiness;
use crate::lowering::lowerer::Expressions;
use crate::lowering::lowerer::Fields;
use crate::lowering::lowerer::Lowerer;
use crate::lowering::mapping_reading::ClassifiedMapping;
use crate::lowering::problems::ExpectedShape;
use crate::lowering::problems::LoweringProblemKind;
use crate::lowering::uses_references::UsesOwner;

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

    /// GitHub loads an action with `shell: ''` on a run step and runs the step.
    ///
    /// - [run 51735184906][empty-literal]
    ///
    /// [empty-literal]: https://github.com/kjanat/action-ref-lab/actions/runs/51735184906
    fn shell_emptiness(self) -> Emptiness {
        match self {
            Self::Job => Emptiness::Forbidden,
            Self::CompositeAction => Emptiness::Allowed,
        }
    }
}

/// GitHub rejects a step with `wait` and `wait-all` at the `wait-all` key: "Unexpected value
/// 'wait-all'".
fn ambiguous_step_kind_span(classified: &ClassifiedMapping<'_, '_>, kinds: &[StepKindKey]) -> Span {
    if kinds != [StepKindKey::Wait, StepKindKey::WaitAll] {
        return classified.span;
    }
    classified
        .literal_entries
        .iter()
        .find(|entry| entry.key.value == StepKindKey::WaitAll.key_text())
        .map_or(classified.span, |entry| entry.key.span)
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
                ambiguous_step_kind_span(&classified, several),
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
                .and_then(|value| lowerer.condition(value, ConditionPlace::JobOrStep))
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
                    self.templated_text(value, owner.shell_expressions(), owner.shell_emptiness())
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
                            |lowerer, value| lowerer.templated_action_input(value, allowed),
                        )
                    })
                }),
                background: background(self),
            }),
            // GitHub loads and runs a workflow with an expression in `wait` or in `cancel`.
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
