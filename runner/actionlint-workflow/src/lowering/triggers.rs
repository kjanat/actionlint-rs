use crate::glob::FilterPattern;
use crate::glob::FilterPatternKind;
use crate::glob::FilterPatternProblemKind;
use crate::glob::parse_filter_pattern;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_diagnostics::source_text::ValuesByKey;
use actionlint_expressions::runner_values::equals_ordinal_ignore_case;
use actionlint_yaml::CoreSchemaScalarKind;

use crate::lowering::embedded_values::literal_scalar_value;
use crate::lowering::embedded_values::text_source_map_of_scalar;
use crate::lowering::lowerer::Emptiness;
use crate::lowering::lowerer::Expressions;
use crate::lowering::lowerer::Lowerer;
use crate::lowering::problems::ExpectedShape;
use crate::lowering::problems::LoweringProblemKind;
use crate::lowering::problems::ValueDomain;
use crate::model::ACTIVITY_TYPE_NAMES;
use crate::model::ActivityTypeEntry;
use crate::model::ActivityTypes;
use crate::model::DeclarationSection;
use crate::model::MappingPosition;
use crate::model::ParsedFilterPattern;
use crate::model::RepositoryDispatchConfiguration;
use crate::model::ScalarValue;
use crate::model::ScheduleEntries;
use crate::model::ScheduleEntry;
use crate::model::Spanned;
use crate::model::TRIGGER_EVENT_NAMES;
use crate::model::Trigger;
use crate::model::TriggerConfiguration;
use crate::model::TriggerEvent;
use crate::model::TriggerEventName;
use crate::model::TriggerFilter;
use crate::model::TriggerFilterKind;
use crate::model::TriggerFilterPattern;
use crate::model::TriggerForm;
use crate::model::Triggers;
use crate::model::WebhookTriggerConfiguration;
use crate::model::WorkflowCallConfiguration;
use crate::model::WorkflowCallInput;
use crate::model::WorkflowCallInputType;
use crate::model::WorkflowCallOutput;
use crate::model::WorkflowCallSecret;
use crate::model::WorkflowDispatchConfiguration;
use crate::model::WorkflowDispatchInput;
use crate::model::WorkflowDispatchInputDefinition;
use crate::model::WorkflowDispatchInputProperties;
use crate::model::WorkflowDispatchInputType;
use crate::model::WorkflowDispatchInputs;
use crate::model::WorkflowDispatchInputsEntry;
use crate::template_tree::TemplateNode;
use crate::template_tree::TemplateNodeKind;
use crate::template_tree::TemplateScalar;

const FILTER_KINDS: [(TriggerFilterKind, &str); 9] = [
    (TriggerFilterKind::Branches, "branches"),
    (TriggerFilterKind::BranchesIgnore, "branches-ignore"),
    (TriggerFilterKind::Tags, "tags"),
    (TriggerFilterKind::TagsIgnore, "tags-ignore"),
    (TriggerFilterKind::Paths, "paths"),
    (TriggerFilterKind::PathsIgnore, "paths-ignore"),
    (TriggerFilterKind::Names, "names"),
    (TriggerFilterKind::Versions, "versions"),
    (TriggerFilterKind::Workflows, "workflows"),
];

pub(crate) fn filter_pattern_kind(filter: TriggerFilterKind) -> Option<FilterPatternKind> {
    match filter {
        TriggerFilterKind::Branches
        | TriggerFilterKind::BranchesIgnore
        | TriggerFilterKind::Tags
        | TriggerFilterKind::TagsIgnore => Some(FilterPatternKind::GitReferenceName),
        TriggerFilterKind::Paths | TriggerFilterKind::PathsIgnore => {
            Some(FilterPatternKind::RepositoryFilePath)
        }
        TriggerFilterKind::Workflows => Some(FilterPatternKind::WorkflowName),
        TriggerFilterKind::Names | TriggerFilterKind::Versions => None,
    }
}

pub(crate) fn filter_pattern_with_source_spans(
    node: &TemplateNode<'_>,
    text: &str,
    kind: FilterPatternKind,
) -> Result<FilterPattern, Vec<Spanned<FilterPatternProblemKind>>> {
    parse_filter_pattern(text, kind).map_err(|problems| {
        let source_map = node
            .yaml
            .as_scalar()
            .filter(|scalar| scalar.value == text)
            .map(text_source_map_of_scalar);
        problems
            .into_iter()
            .map(|problem| Spanned {
                value: problem.kind,
                span: source_map
                    .as_ref()
                    .and_then(|map| map.source_span_of(problem.span))
                    .unwrap_or(node.problem_span()),
                text_span: None,
            })
            .collect()
    })
}

/// GitHub loads `on: [push, PULL_REQUEST]` as `pull_request` and runs the workflow.
fn trigger_event_from_name(name: String) -> TriggerEventName {
    TRIGGER_EVENT_NAMES
        .iter()
        .find(|(_, event_name)| equals_ordinal_ignore_case(event_name, &name))
        .map_or(TriggerEventName::Unrecognized(name), |(event, _)| {
            TriggerEventName::Known(*event)
        })
}

/// The workflow service reads a plain key of a flow mapping that a `:` and a flow indicator
/// follow as a name that ends in `:`. GitHub run 49687104971 rejected
/// `on: {push: {}, pull_request:}` at `pull_request:` as an unknown event.
fn workflow_service_reading_of_event_key(
    colons_inside_flow_plain_scalars: &ValuesByKey<ByteOffset, ()>,
    key: Spanned<String>,
) -> Spanned<String> {
    let colon = key.span.end();
    match Span::new(key.span.start(), ByteOffset::new(colon.to_u32() + 1)) {
        Some(span) if colons_inside_flow_plain_scalars.holds(&colon) => Spanned {
            value: format!("{}:", key.value),
            span,
            text_span: None,
        },
        Some(_) | None => key,
    }
}

fn is_null(node: &TemplateNode<'_>) -> bool {
    matches!(
        &node.kind,
        TemplateNodeKind::Scalar(TemplateScalar::Literal(literal))
            if literal.core_schema_kind == CoreSchemaScalarKind::Null
    )
}

impl Lowerer {
    /// GitHub rejects a workflow file with the unknown event `pullreq` next to `push` at load.
    fn trigger_event(&mut self, name: String, span: Span) -> TriggerEventName {
        let event = trigger_event_from_name(name);
        if let TriggerEventName::Unrecognized(name) = &event {
            self.report(
                span,
                LoweringProblemKind::UnknownEvent { name: name.clone() },
            );
        }
        event
    }

    pub(crate) fn triggers(&mut self, node: &TemplateNode<'_>) -> Option<Triggers> {
        if let Some(mapping) = node.as_mapping() {
            let colons_inside_flow_plain_scalars = self.colons_inside_flow_plain_scalars.clone();
            let classified = self.classify_mapping_with_key_reader(
                node.span,
                mapping,
                Expressions::Forbidden,
                |key| workflow_service_reading_of_event_key(&colons_inside_flow_plain_scalars, key),
            );
            let triggers = classified
                .literal_entries
                .into_iter()
                .map(|entry| {
                    let key = entry.key;
                    let event = self.trigger_event(key.value.clone(), key.span);
                    Trigger {
                        span: key.span.cover(entry.value.span),
                        configuration: self.trigger_configuration(&event, &key.value, entry.value),
                        event: Spanned {
                            value: event,
                            span: key.span,
                            text_span: key.text_span,
                        },
                    }
                })
                .collect();
            return Some(Triggers {
                span: node.span,
                form: TriggerForm::EventMapping,
                triggers,
            });
        }
        let (form, names) = match node.as_sequence() {
            Some(sequence) => (
                TriggerForm::EventSequence,
                sequence
                    .items
                    .iter()
                    .filter_map(|item| self.plain_text(item, Emptiness::Forbidden))
                    .filter(|name| !name.value.is_empty())
                    .collect(),
            ),
            None => {
                let name = self.plain_text(node, Emptiness::Forbidden)?;
                if name.value.is_empty() {
                    return None;
                }
                (TriggerForm::SingleEvent, vec![name])
            }
        };
        let triggers = names
            .into_iter()
            .map(|name| Trigger {
                span: name.span,
                event: Spanned {
                    value: self.trigger_event(name.value, name.span),
                    span: name.span,
                    text_span: name.text_span,
                },
                configuration: TriggerConfiguration::Unconfigured,
            })
            .collect();
        Some(Triggers {
            span: node.span,
            form,
            triggers,
        })
    }

    /// The workflow schema types the configuration of an event only under its exact key, and
    /// takes null or a mapping under any other spelling. Under the key `SCHEDULE` a null value
    /// loads, and a sequence of cron entries fails the file at load. Under `Workflow_Call` an
    /// input of `type: notatype` loads and runs.
    fn trigger_configuration(
        &mut self,
        event: &TriggerEventName,
        key: &str,
        node: &TemplateNode<'_>,
    ) -> TriggerConfiguration {
        let exact_key = matches!(event, TriggerEventName::Known(known) if known.name() == key);
        let configuration = match event {
            TriggerEventName::Known(TriggerEvent::Schedule) if exact_key => {
                self.sequence(node, Self::schedule_entry).map(|entries| {
                    TriggerConfiguration::Schedule(ScheduleEntries {
                        span: node.span,
                        entries,
                    })
                })
            }
            TriggerEventName::Known(_) | TriggerEventName::Unrecognized(_) if is_null(node) => {
                return TriggerConfiguration::Unconfigured;
            }
            TriggerEventName::Known(TriggerEvent::WorkflowCall) if exact_key => self
                .workflow_call(node)
                .map(TriggerConfiguration::WorkflowCall),
            TriggerEventName::Known(TriggerEvent::WorkflowDispatch) if exact_key => self
                .workflow_dispatch(node)
                .map(TriggerConfiguration::WorkflowDispatch),
            TriggerEventName::Known(TriggerEvent::RepositoryDispatch) if exact_key => self
                .repository_dispatch(node)
                .map(TriggerConfiguration::RepositoryDispatch),
            TriggerEventName::Known(_) | TriggerEventName::Unrecognized(_) => self.webhook(node),
        };
        configuration.unwrap_or(TriggerConfiguration::Unreadable)
    }

    fn webhook(&mut self, node: &TemplateNode<'_>) -> Option<TriggerConfiguration> {
        let fields = self.fields(
            node,
            MappingPosition::EventConfiguration,
            Expressions::Forbidden,
        )?;
        let activity_types = fields
            .value("types")
            .and_then(|value| self.activity_types(value));
        let mut filters: Vec<TriggerFilter> = FILTER_KINDS
            .iter()
            .filter_map(|(filter, name)| {
                let (key_span, value) = fields.entry(name)?;
                Some(self.trigger_filter(*filter, key_span, value))
            })
            .collect();
        filters.sort_by_key(|filter| filter.span.start());
        Some(TriggerConfiguration::Webhook(WebhookTriggerConfiguration {
            span: fields.span,
            activity_types,
            filters,
        }))
    }

    fn activity_type_text(&mut self, node: &TemplateNode<'_>) -> Option<Spanned<String>> {
        let mut text = self.plain_text(node, Emptiness::Forbidden)?;
        // A repeated type belongs to this list item, even if an anchor supplies its value.
        if node.problem_span() != text.span {
            text.span = node.problem_span();
            text.text_span = None;
        }
        Some(text)
    }

    fn activity_types(&mut self, node: &TemplateNode<'_>) -> Option<ActivityTypes> {
        let entries = if node.as_sequence().is_some() {
            self.sequence(node, Self::activity_type_text)?
        } else {
            self.texts_or_text(node)?
        };
        let types = entries
            .into_iter()
            .map(|text| ActivityTypeEntry {
                activity_type: ACTIVITY_TYPE_NAMES
                    .iter()
                    .find(|(_, name)| *name == text.value)
                    .map(|(activity_type, _)| *activity_type),
                text,
            })
            .collect();
        Some(ActivityTypes {
            span: node.span,
            types,
        })
    }

    fn trigger_filter(
        &mut self,
        filter: TriggerFilterKind,
        key_span: Span,
        node: &TemplateNode<'_>,
    ) -> TriggerFilter {
        let items: Vec<&TemplateNode<'_>> = match node.as_sequence() {
            Some(sequence) => sequence.items.iter().collect(),
            None => vec![node],
        };
        let mut patterns = Vec::with_capacity(items.len());
        for item in items {
            let Some(text) = self.plain(item, |lowerer, item| {
                lowerer.text_with_expected_shapes(
                    item,
                    Emptiness::Forbidden,
                    &[ExpectedShape::String, ExpectedShape::Sequence],
                )
            }) else {
                continue;
            };
            let pattern = match filter_pattern_kind(filter) {
                None => ParsedFilterPattern::NotParsed,
                Some(kind) => match filter_pattern_with_source_spans(item, &text.value, kind) {
                    Ok(pattern) => ParsedFilterPattern::Parsed(pattern),
                    Err(problems) => ParsedFilterPattern::Invalid { problems },
                },
            };
            patterns.push(TriggerFilterPattern { text, pattern });
        }
        TriggerFilter {
            span: key_span.cover(node.span),
            kind: Spanned {
                value: filter,
                span: key_span,
                text_span: None,
            },
            patterns_span: node.span,
            patterns,
        }
    }

    fn schedule_entry(&mut self, node: &TemplateNode<'_>) -> Option<ScheduleEntry> {
        let fields = self.fields(node, MappingPosition::ScheduleEntry, Expressions::Forbidden)?;
        Some(ScheduleEntry {
            span: fields.span,
            cron: fields
                .value("cron")
                .and_then(|value| self.plain_text(value, Emptiness::Forbidden)),
            timezone: fields
                .value("timezone")
                .and_then(|value| self.plain_text(value, Emptiness::Forbidden)),
        })
    }

    pub(crate) fn declaration_section<'tree, 'yaml, T>(
        &mut self,
        node: &'tree TemplateNode<'yaml>,
        mut declaration: impl FnMut(&mut Self, Spanned<String>, &'tree TemplateNode<'yaml>) -> Option<T>,
    ) -> Option<DeclarationSection<T>> {
        let classified = self.classified(node, Expressions::Forbidden)?;
        let span = classified.span;
        let mut declarations = Vec::new();
        for entry in classified.literal_entries {
            if entry.key.value.is_empty() {
                self.report(entry.key.span, LoweringProblemKind::EmptyString);
            }
            declarations.extend(declaration(self, entry.key, entry.value));
        }
        Some(DeclarationSection { span, declarations })
    }

    pub(crate) fn scalar_value(&mut self, node: &TemplateNode<'_>) -> Option<ScalarValue> {
        self.scalar_value_or_null(node).map(|value| match value {
            ScalarValue::Null => ScalarValue::String(String::new()),
            value @ ScalarValue::Boolean(_)
            | value @ ScalarValue::Number(_)
            | value @ ScalarValue::String(_) => value,
        })
    }

    pub(crate) fn scalar_value_or_null(&mut self, node: &TemplateNode<'_>) -> Option<ScalarValue> {
        match &node.kind {
            TemplateNodeKind::Scalar(TemplateScalar::Literal(literal)) => {
                Some(literal_scalar_value(literal))
            }
            TemplateNodeKind::Scalar(TemplateScalar::ExpressionStringLiteral(literal)) => {
                Some(ScalarValue::String(literal.value.clone()))
            }
            TemplateNodeKind::Scalar(_)
            | TemplateNodeKind::Sequence(_)
            | TemplateNodeKind::Mapping(_)
            | TemplateNodeKind::Unavailable(_) => {
                self.wrong_shape(
                    node,
                    &[
                        ExpectedShape::String,
                        ExpectedShape::Boolean,
                        ExpectedShape::Number,
                    ],
                );
                None
            }
        }
    }

    fn workflow_call(&mut self, node: &TemplateNode<'_>) -> Option<WorkflowCallConfiguration> {
        let forbidden = Expressions::Forbidden;
        let fields = self.fields(node, MappingPosition::WorkflowCallTrigger, forbidden)?;
        Some(WorkflowCallConfiguration {
            span: fields.span,
            inputs: fields.value("inputs").and_then(|value| {
                self.declaration_section(value, |lowerer, name, node| {
                    if is_null(node) {
                        lowerer.wrong_shape(node, &[ExpectedShape::Mapping]);
                        return Some(WorkflowCallInput {
                            span: node.span,
                            name,
                            description: None,
                            input_type: None,
                            required: None,
                            default: None,
                        });
                    }
                    let fields =
                        lowerer.fields(node, MappingPosition::WorkflowCallInput, forbidden)?;
                    Some(WorkflowCallInput {
                        span: fields.span,
                        name,
                        description: fields
                            .value("description")
                            .and_then(|value| lowerer.plain_text(value, Emptiness::Allowed)),
                        input_type: fields.value("type").and_then(|value| {
                            lowerer.plain_choice(
                                value,
                                ValueDomain::WorkflowCallInputType,
                                &[
                                    ("string", WorkflowCallInputType::String),
                                    ("boolean", WorkflowCallInputType::Boolean),
                                    ("number", WorkflowCallInputType::Number),
                                ],
                                &["string", "boolean", "number"],
                            )
                        }),
                        required: fields
                            .value("required")
                            .and_then(|value| lowerer.plain(value, Self::boolean)),
                        default: fields.value("default").and_then(|value| {
                            lowerer.templated(value, Expressions::Allowed, Self::scalar_value)
                        }),
                    })
                })
            }),
            secrets: fields.value("secrets").and_then(|value| {
                self.declaration_section(value, |lowerer, name, node| {
                    if is_null(node) {
                        return Some(WorkflowCallSecret {
                            span: node.span,
                            name,
                            description: None,
                            required: None,
                        });
                    }
                    let fields =
                        lowerer.fields(node, MappingPosition::WorkflowCallSecret, forbidden)?;
                    Some(WorkflowCallSecret {
                        span: fields.span,
                        name,
                        description: fields
                            .value("description")
                            .and_then(|value| lowerer.plain_text(value, Emptiness::Allowed)),
                        required: fields
                            .value("required")
                            .and_then(|value| lowerer.plain(value, Self::boolean)),
                    })
                })
            }),
            outputs: fields.value("outputs").and_then(|value| {
                self.declaration_section(value, |lowerer, name, node| {
                    let fields =
                        lowerer.fields(node, MappingPosition::WorkflowCallOutput, forbidden)?;
                    Some(WorkflowCallOutput {
                        span: fields.span,
                        name,
                        description: fields
                            .value("description")
                            .and_then(|value| lowerer.plain_text(value, Emptiness::Allowed)),
                        value: fields.value("value").and_then(|value| {
                            lowerer.templated_text(value, Expressions::Allowed, Emptiness::Allowed)
                        }),
                    })
                })
            }),
        })
    }

    fn workflow_dispatch(
        &mut self,
        node: &TemplateNode<'_>,
    ) -> Option<WorkflowDispatchConfiguration> {
        let forbidden = Expressions::Forbidden;
        let fields = self.fields(node, MappingPosition::WorkflowDispatchTrigger, forbidden)?;
        Some(WorkflowDispatchConfiguration {
            span: fields.span,
            inputs: fields.entry("inputs").and_then(|(key_span, value)| {
                if is_null(value) {
                    return Some(WorkflowDispatchInputsEntry {
                        key_span,
                        inputs: WorkflowDispatchInputs::Null { span: value.span },
                    });
                }
                self.declaration_section(value, |lowerer, name, node| {
                    if is_null(node) {
                        return Some(WorkflowDispatchInput {
                            span: node.span,
                            name,
                            definition: WorkflowDispatchInputDefinition::Null,
                        });
                    }
                    let fields =
                        lowerer.fields(node, MappingPosition::WorkflowDispatchInput, forbidden)?;
                    let properties = WorkflowDispatchInputProperties {
                        description: fields
                            .value("description")
                            .and_then(|value| lowerer.plain_text(value, Emptiness::Allowed)),
                        input_type: fields.value("type").and_then(|value| {
                            lowerer.plain_choice(
                                value,
                                ValueDomain::WorkflowDispatchInputType,
                                &[
                                    ("string", WorkflowDispatchInputType::String),
                                    ("boolean", WorkflowDispatchInputType::Boolean),
                                    ("number", WorkflowDispatchInputType::Number),
                                    ("environment", WorkflowDispatchInputType::Environment),
                                    ("choice", WorkflowDispatchInputType::Choice),
                                ],
                                &["string", "boolean", "number", "environment", "choice"],
                            )
                        }),
                        required: fields
                            .value("required")
                            .and_then(|value| lowerer.plain(value, Self::boolean)),
                        default: fields
                            .value("default")
                            .and_then(|value| lowerer.plain(value, Self::scalar_value)),
                        options: fields.value("options").and_then(|value| {
                            lowerer.plain(value, |lowerer, value| {
                                lowerer.sequence(value, |lowerer, item| {
                                    lowerer.plain_text(item, Emptiness::Allowed)
                                })
                            })
                        }),
                    };
                    Some(WorkflowDispatchInput {
                        span: fields.span,
                        name,
                        definition: WorkflowDispatchInputDefinition::Mapping(properties),
                    })
                })
                .map(|section| WorkflowDispatchInputsEntry {
                    key_span,
                    inputs: WorkflowDispatchInputs::Declared(section),
                })
            }),
        })
    }

    fn repository_dispatch(
        &mut self,
        node: &TemplateNode<'_>,
    ) -> Option<RepositoryDispatchConfiguration> {
        let fields = self.fields(
            node,
            MappingPosition::RepositoryDispatchTrigger,
            Expressions::Forbidden,
        )?;
        Some(RepositoryDispatchConfiguration {
            span: fields.span,
            types: fields.value("types").and_then(|value| {
                self.plain(value, |lowerer, value| {
                    lowerer.sequence(value, Self::activity_type_text)
                })
            }),
        })
    }

    pub(crate) fn plain_choice<T: Copy>(
        &mut self,
        node: &TemplateNode<'_>,
        domain: ValueDomain,
        choices: &[(&str, T)],
        allowed: &'static [&'static str],
    ) -> Option<Spanned<T>> {
        let text = self.plain_text(node, Emptiness::Allowed)?;
        match choices.iter().find(|(name, _)| *name == text.value) {
            Some((_, value)) => Some(Spanned {
                value: *value,
                span: text.span,
                text_span: text.text_span,
            }),
            None => {
                self.report(
                    text.span,
                    LoweringProblemKind::DisallowedValue {
                        domain,
                        found: text.value,
                        allowed,
                    },
                );
                None
            }
        }
    }
}
