use actionlint_template_tree::{TemplateNode, TemplateNodeKind, TemplateScalar};
use actionlint_workflow_model::{
    CancelBackgroundStep, MappingPosition, ParallelSteps, RunScriptStep, Step, StepExecution,
    StepList, StepSequenceItem, UsesActionStep, WaitAllValue, WaitForAllBackgroundSteps,
    WaitForBackgroundSteps,
};
use actionlint_yaml_syntax::CoreSchemaScalarKind;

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

impl StepOwner {
    fn kind_keys(self) -> &'static [&'static str] {
        match self {
            Self::Job => STEP_KIND_KEYS,
            Self::CompositeAction => COMPOSITE_STEP_KIND_KEYS,
        }
    }

    fn position(self, kind: Option<&str>) -> MappingPosition {
        match (self, kind) {
            (Self::Job, Some("run")) => MappingPosition::RunScriptStep,
            (Self::Job, Some("uses")) => MappingPosition::UsesActionStep,
            (Self::Job, Some("wait")) => MappingPosition::WaitStep,
            (Self::Job, Some("wait-all")) => MappingPosition::WaitAllStep,
            (Self::Job, Some("cancel")) => MappingPosition::CancelStep,
            (Self::Job, Some("parallel")) => MappingPosition::ParallelSteps,
            (Self::Job, _) => MappingPosition::UndeterminedStep,
            (Self::CompositeAction, Some("run")) => MappingPosition::CompositeRunScriptStep,
            (Self::CompositeAction, Some("uses")) => MappingPosition::CompositeUsesActionStep,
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
        _ => {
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
        if kinds == ["parallel"] {
            let steps = fields.value("parallel").and_then(|value| {
                self.plain(value, |lowerer, value| {
                    lowerer.sequence(value, Self::step_sequence_item)
                })
            });
            return Some(StepSequenceItem::Parallel(ParallelSteps {
                span: fields.span,
                steps: steps.map(|steps| steps.value).unwrap_or_default(),
            }));
        }
        let step = self.step(&fields, &kinds, StepOwner::Job);
        Some(StepSequenceItem::Step(Box::new(step)))
    }

    pub(crate) fn composite_step(&mut self, node: &TemplateNode<'_>) -> Option<Step> {
        let classified = self.classified(node, Expressions::Forbidden)?;
        let (kinds, fields) = self.step_fields(classified, StepOwner::CompositeAction);
        Some(self.step(&fields, &kinds, StepOwner::CompositeAction))
    }

    fn step_fields<'tree, 'yaml>(
        &mut self,
        classified: ClassifiedMapping<'tree, 'yaml>,
        owner: StepOwner,
    ) -> (Vec<&'static str>, Fields<'tree, 'yaml>) {
        let present: Vec<&'static str> = owner
            .kind_keys()
            .iter()
            .copied()
            .filter(|kind| classified.literal_keys().any(|key| key == *kind))
            .collect();
        let position = match present.as_slice() {
            [kind] => owner.position(Some(kind)),
            _ => owner.position(None),
        };
        match present.as_slice() {
            [] => self.report(
                classified.span,
                LoweringProblemKind::MissingOneOfKeys {
                    keys: owner.kind_keys(),
                    position,
                },
            ),
            [_] => {}
            several => self.report(
                classified.span,
                LoweringProblemKind::AmbiguousStepKind {
                    keys: several.to_vec(),
                    position,
                },
            ),
        }
        let fields = self.recognise(classified, position, Expressions::Forbidden);
        (present, fields)
    }

    fn step(&mut self, fields: &Fields<'_, '_>, kinds: &[&str], owner: StepOwner) -> Step {
        let allowed = Expressions::Allowed;
        let execution = match kinds {
            [] => StepExecution::Undetermined,
            [kind] => self
                .execution(fields, kind, owner)
                .unwrap_or(StepExecution::Undetermined),
            several => StepExecution::Ambiguous(
                several
                    .iter()
                    .filter_map(|kind| self.execution(fields, kind, owner))
                    .collect(),
            ),
        };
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
        }
    }

    fn execution(
        &mut self,
        fields: &Fields<'_, '_>,
        kind: &str,
        owner: StepOwner,
    ) -> Option<StepExecution> {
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
            fields
                .value("env")
                .and_then(|value| lowerer.environment_variables(value, allowed))
        };
        let background = |lowerer: &mut Self| {
            fields
                .value("background")
                .and_then(|value| lowerer.plain(value, Self::boolean))
        };
        Some(match kind {
            "run" => StepExecution::RunScript(RunScriptStep {
                condition: condition(self),
                timeout_minutes: timeout_minutes(self),
                environment_variables: environment_variables(self),
                script: fields
                    .value("run")
                    .and_then(|value| self.templated_text(value, allowed, Emptiness::Allowed)),
                working_directory: fields
                    .value("working-directory")
                    .and_then(|value| self.templated_text(value, allowed, Emptiness::Forbidden)),
                shell: fields.value("shell").and_then(|value| {
                    self.templated_text(value, owner.shell_expressions(), Emptiness::Forbidden)
                }),
                background: background(self),
            }),
            "uses" => StepExecution::UsesAction(UsesActionStep {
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
                            |lowerer, value| {
                                lowerer.templated_text(value, allowed, Emptiness::Allowed)
                            },
                        )
                    })
                }),
                background: background(self),
            }),
            "wait" => StepExecution::WaitForBackgroundSteps(WaitForBackgroundSteps {
                step_ids: fields
                    .value("wait")
                    .and_then(|value| self.texts_or_text(value))
                    .unwrap_or_default(),
            }),
            "wait-all" => StepExecution::WaitForAllBackgroundSteps(WaitForAllBackgroundSteps {
                value: fields
                    .value("wait-all")
                    .and_then(|value| self.plain(value, wait_all_value)),
            }),
            "cancel" => StepExecution::CancelBackgroundStep(CancelBackgroundStep {
                step_id: fields
                    .value("cancel")
                    .and_then(|value| self.plain_text(value, Emptiness::Forbidden)),
            }),
            _ => return None,
        })
    }
}
