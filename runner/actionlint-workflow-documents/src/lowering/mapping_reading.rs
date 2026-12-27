use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::MappingKeyOrigin;
use actionlint_yaml_syntax::ScalarStyle;

use crate::file_dialects::DialectViolation;
use crate::lowering::embedded_values::delimited_expression;
use crate::lowering::embedded_values::interpolated_text;
use crate::lowering::embedded_values::literal_text;
use crate::lowering::loose_mapping_definitions::LooseMappingDefinition;
use crate::lowering::loose_mappings::InsertedCollectionAcceptance;
use crate::lowering::loose_mappings::loose_mapping_value;
use crate::lowering::lowerer::Emptiness;
use crate::lowering::lowerer::Expressions;
use crate::lowering::lowerer::Fields;
use crate::lowering::lowerer::Lowerer;
use crate::lowering::problems::ExpectedShape;
use crate::lowering::problems::ExpressionUsage;
use crate::lowering::problems::GithubAcceptance;
use crate::lowering::problems::InsertedCollection;
use crate::lowering::problems::LoweringProblemKind;
use crate::model::ComputedKey;
use crate::model::ComputedKeyEntry;
use crate::model::MappingKey;
use crate::model::MappingPosition;
use crate::model::RawMappingEntry;
use crate::model::ResemblanceToAnAbsentDocumentedKey;
use crate::model::Spanned;
use crate::model::TemplatedMapping;
use crate::model::TemplatedMappingEntry;
use crate::model::UnknownKey;
use crate::model::recognised_keys;
use crate::model::required_keys;
use crate::template_tree::ExpressionMappingKey;
use crate::template_tree::KeyComparison;
use crate::template_tree::MappingKey as TemplateMappingKey;
use crate::template_tree::TemplateMapping;
use crate::template_tree::TemplateMappingEntry;
use crate::template_tree::TemplateNode;

pub(crate) struct LiteralEntry<'tree, 'yaml> {
    order: usize,
    pub(crate) key: Spanned<String>,
    key_origin: MappingKeyOrigin,
    pub(crate) value: &'tree TemplateNode<'yaml>,
}

enum ComputedEntryKey {
    InsertDirective { delimited_span: Span },
    Expression(ComputedKey),
}

impl ComputedEntryKey {
    fn into_mapping_key(self) -> MappingKey {
        match self {
            Self::InsertDirective { delimited_span } => {
                MappingKey::InsertDirective { delimited_span }
            }
            Self::Expression(key) => MappingKey::Computed(key),
        }
    }
}

struct ComputedEntry<'tree, 'yaml> {
    order: usize,
    key: ComputedEntryKey,
    value: &'tree TemplateNode<'yaml>,
}

pub(crate) struct ClassifiedMapping<'tree, 'yaml> {
    pub(crate) span: Span,
    pub(crate) literal_entries: Vec<LiteralEntry<'tree, 'yaml>>,
    computed_entries: Vec<ComputedEntry<'tree, 'yaml>>,
}

pub(crate) enum OrderedEntry<'tree, 'yaml> {
    Literal(Spanned<String>, &'tree TemplateNode<'yaml>),
    InsertDirective(Span, &'tree TemplateNode<'yaml>),
    Computed(ComputedKey, &'tree TemplateNode<'yaml>),
}

enum KeyClass {
    MergeKey,
    Literal(Spanned<String>),
    Computed(ExpressionUsage, ComputedEntryKey),
    NotScalar,
}

impl<'tree, 'yaml> ClassifiedMapping<'tree, 'yaml> {
    pub(crate) fn literal_keys(&self) -> impl Iterator<Item = &str> {
        self.literal_entries
            .iter()
            .map(|entry| entry.key.value.as_str())
    }

    pub(crate) fn literal_value(&self, key: &str) -> Option<&'tree TemplateNode<'yaml>> {
        self.literal_entries
            .iter()
            .find(|entry| entry.key.value == key)
            .map(|entry| entry.value)
    }

    pub(crate) fn into_ordered(self) -> Vec<OrderedEntry<'tree, 'yaml>> {
        let mut ordered: Vec<(usize, OrderedEntry<'tree, 'yaml>)> = self
            .literal_entries
            .into_iter()
            .map(|entry| (entry.order, OrderedEntry::Literal(entry.key, entry.value)))
            .chain(self.computed_entries.into_iter().map(|entry| {
                (
                    entry.order,
                    match entry.key {
                        ComputedEntryKey::InsertDirective { delimited_span } => {
                            OrderedEntry::InsertDirective(delimited_span, entry.value)
                        }
                        ComputedEntryKey::Expression(key) => {
                            OrderedEntry::Computed(key, entry.value)
                        }
                    },
                )
            }))
            .collect();
        ordered.sort_by_key(|(order, _)| *order);
        ordered.into_iter().map(|(_, entry)| entry).collect()
    }
}

/// Decides whether two keys of one mapping match.
trait KeyMatching {
    /// Two keys share it exactly when they match.
    type SharedText: Eq + Hash;

    fn matches(&self, written: &str, wanted: &str) -> bool;

    fn text_shared_by_matching_keys(&self, key: &str) -> Self::SharedText;
}

impl KeyMatching for KeyComparison {
    type SharedText = String;

    fn matches(&self, written: &str, wanted: &str) -> bool {
        KeyComparison::matches(*self, written, wanted)
    }

    fn text_shared_by_matching_keys(&self, key: &str) -> String {
        KeyComparison::text_shared_by_matching_keys(*self, key)
    }
}

const MOST_KEYS_COMPARED_ONE_BY_ONE: usize = 16;

/// Finds the literal entry of one mapping with a key that matches another key.
struct LiteralKeyLookup<Matching: KeyMatching> {
    matching: Matching,
    /// Holds every literal key once there are too many to compare one by one.
    spans_by_shared_text: HashMap<Matching::SharedText, Span>,
}

impl<Matching: KeyMatching> LiteralKeyLookup<Matching> {
    fn new(matching: Matching) -> Self {
        Self {
            matching,
            spans_by_shared_text: HashMap::new(),
        }
    }

    /// The span of the key that matches. No two of the literal entries have matching keys, and each
    /// call gets those of the call before, with later ones after them.
    fn span_of_the_matching_key(
        &mut self,
        literal_entries: &[LiteralEntry<'_, '_>],
        key: &str,
    ) -> Option<Span> {
        if literal_entries.len() <= MOST_KEYS_COMPARED_ONE_BY_ONE {
            return literal_entries
                .iter()
                .find(|entry| self.matching.matches(&entry.key.value, key))
                .map(|entry| entry.key.span);
        }
        for entry in &literal_entries[self.spans_by_shared_text.len()..] {
            self.spans_by_shared_text.insert(
                self.matching.text_shared_by_matching_keys(&entry.key.value),
                entry.key.span,
            );
        }
        self.spans_by_shared_text
            .get(&self.matching.text_shared_by_matching_keys(key))
            .copied()
    }
}

fn classify_key(entry: &TemplateMappingEntry<'_>) -> KeyClass {
    let span = entry.key.span;
    match entry.key_kind() {
        TemplateMappingKey::Literal(literal)
            if literal.style == ScalarStyle::Plain && literal.value == "<<" =>
        {
            KeyClass::MergeKey
        }
        TemplateMappingKey::Literal(literal) => KeyClass::Literal(Spanned {
            value: literal_text(literal),
            span,
            text_span: entry.key.text_span(),
        }),
        TemplateMappingKey::ExpressionStringLiteral(literal) => KeyClass::Literal(Spanned {
            value: literal.value.clone(),
            span,
            text_span: None,
        }),
        TemplateMappingKey::InsertDirective(directive) => KeyClass::Computed(
            ExpressionUsage::InsertDirective,
            ComputedEntryKey::InsertDirective {
                delimited_span: directive.delimited_span,
            },
        ),
        TemplateMappingKey::Expression(ExpressionMappingKey::SingleExpression(expression)) => {
            KeyClass::Computed(
                ExpressionUsage::MappingKey,
                ComputedEntryKey::Expression(ComputedKey::SingleExpression(Box::new(
                    delimited_expression(expression),
                ))),
            )
        }
        TemplateMappingKey::Expression(ExpressionMappingKey::Interpolated(interpolated)) => {
            KeyClass::Computed(
                ExpressionUsage::MappingKey,
                ComputedEntryKey::Expression(ComputedKey::Interpolated(interpolated_text(
                    &entry.key,
                    interpolated,
                ))),
            )
        }
        TemplateMappingKey::NonScalar(_) | TemplateMappingKey::Unavailable(..) => {
            KeyClass::NotScalar
        }
    }
}

impl Lowerer {
    pub(crate) fn classified<'tree, 'yaml>(
        &mut self,
        node: &'tree TemplateNode<'yaml>,
        expressions: Expressions,
    ) -> Option<ClassifiedMapping<'tree, 'yaml>> {
        let Some(mapping) = node.as_mapping() else {
            self.wrong_shape(node, &[ExpectedShape::Mapping]);
            return None;
        };
        Some(self.classify_mapping(node.span, mapping, expressions))
    }

    pub(crate) fn classify_mapping<'tree, 'yaml>(
        &mut self,
        span: Span,
        mapping: &'tree TemplateMapping<'yaml>,
        expressions: Expressions,
    ) -> ClassifiedMapping<'tree, 'yaml> {
        self.classify_mapping_with_keys_read_as(span, mapping, expressions, |key| key)
    }

    pub(crate) fn classify_mapping_with_keys_read_as<'tree, 'yaml>(
        &mut self,
        span: Span,
        mapping: &'tree TemplateMapping<'yaml>,
        expressions: Expressions,
        read_key: impl Fn(Spanned<String>) -> Spanned<String>,
    ) -> ClassifiedMapping<'tree, 'yaml> {
        let comparison = self.dialect.key_case.value.duplicate_detection;
        self.classify_mapping_with_matching_keys(span, mapping, expressions, read_key, comparison)
    }

    fn classify_mapping_with_matching_keys<'tree, 'yaml>(
        &mut self,
        span: Span,
        mapping: &'tree TemplateMapping<'yaml>,
        expressions: Expressions,
        read_key: impl Fn(Spanned<String>) -> Spanned<String>,
        matching: impl KeyMatching,
    ) -> ClassifiedMapping<'tree, 'yaml> {
        let mut classified = ClassifiedMapping {
            span,
            literal_entries: Vec::new(),
            computed_entries: Vec::new(),
        };
        let mut literal_keys = LiteralKeyLookup::new(matching);
        for (order, entry) in mapping.entries.iter().enumerate() {
            match classify_key(entry) {
                // The Go implementation rejects a merge key: [`parse.go`, line 448][go-merge-key].
                //
                // [go-merge-key]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/workflows/parser/parse.go#L448
                KeyClass::MergeKey => self.report(
                    entry.key.problem_span(),
                    LoweringProblemKind::DialectViolation {
                        violation: DialectViolation::MergeKeyNotSupported,
                        document: self.dialect.document,
                    },
                ),
                KeyClass::Literal(key) => {
                    let key = read_key(key);
                    match literal_keys
                        .span_of_the_matching_key(&classified.literal_entries, &key.value)
                    {
                        Some(first_occurrence) => self.report(
                            entry.key.problem_span(),
                            LoweringProblemKind::DuplicateKey {
                                key: key.value,
                                first_occurrence,
                            },
                        ),
                        None => classified.literal_entries.push(LiteralEntry {
                            order,
                            key,
                            key_origin: entry.key_origin,
                            value: &entry.value,
                        }),
                    }
                }
                KeyClass::Computed(usage, key) => match expressions {
                    Expressions::Allowed => classified.computed_entries.push(ComputedEntry {
                        order,
                        key,
                        value: &entry.value,
                    }),
                    Expressions::Forbidden => self.report(
                        entry.key.problem_span(),
                        LoweringProblemKind::ExpressionNotAllowed { usage },
                    ),
                },
                KeyClass::NotScalar => {}
            }
        }
        self.report_inserted_keys_that_repeat_a_literal_key(&classified, &mut literal_keys);
        classified
    }

    /// The runner expands an inserted mapping into the keys of its parent mapping, and rejects a
    /// key that is already defined: [`TemplateEvaluator.cs`, line 191][evaluator].
    ///
    /// [evaluator]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L191
    fn report_inserted_keys_that_repeat_a_literal_key(
        &mut self,
        classified: &ClassifiedMapping<'_, '_>,
        literal_keys: &mut LiteralKeyLookup<impl KeyMatching>,
    ) {
        for computed in &classified.computed_entries {
            let ComputedEntryKey::InsertDirective { .. } = computed.key else {
                continue;
            };
            let Some(inserted) = computed.value.as_mapping() else {
                continue;
            };
            for entry in &inserted.entries {
                let key = match classify_key(entry) {
                    KeyClass::Literal(key) => key,
                    KeyClass::MergeKey | KeyClass::Computed(..) | KeyClass::NotScalar => continue,
                };
                if let Some(first_occurrence) =
                    literal_keys.span_of_the_matching_key(&classified.literal_entries, &key.value)
                {
                    self.report(
                        entry.key.problem_span(),
                        LoweringProblemKind::InsertedKeyRepeatsAKey {
                            key: key.value,
                            first_occurrence,
                        },
                    );
                }
            }
        }
    }

    pub(crate) fn fields<'tree, 'yaml>(
        &mut self,
        node: &'tree TemplateNode<'yaml>,
        position: MappingPosition,
        expressions: Expressions,
    ) -> Option<Fields<'tree, 'yaml>> {
        let classified = self.classified(node, expressions)?;
        Some(self.recognise(classified, position, expressions))
    }

    pub(crate) fn fields_of_mapping<'tree, 'yaml>(
        &mut self,
        node: &'tree TemplateNode<'yaml>,
        mapping: &'tree TemplateMapping<'yaml>,
        position: MappingPosition,
        expressions: Expressions,
    ) -> Fields<'tree, 'yaml> {
        let classified = self.classify_mapping(node.span, mapping, expressions);
        self.recognise(classified, position, expressions)
    }

    pub(crate) fn recognise<'tree, 'yaml>(
        &mut self,
        classified: ClassifiedMapping<'tree, 'yaml>,
        position: MappingPosition,
        expressions: Expressions,
    ) -> Fields<'tree, 'yaml> {
        let valid_keys = recognised_keys(position);
        let comparison = match position {
            MappingPosition::ActionInput => self.dialect.key_case.value.action_input_metadata,
            MappingPosition::WorkflowRoot
            | MappingPosition::Triggers
            | MappingPosition::EventConfiguration
            | MappingPosition::ScheduleEntry
            | MappingPosition::WorkflowCallTrigger
            | MappingPosition::WorkflowCallInput
            | MappingPosition::WorkflowCallSecret
            | MappingPosition::WorkflowCallOutput
            | MappingPosition::WorkflowDispatchTrigger
            | MappingPosition::WorkflowDispatchInput
            | MappingPosition::RepositoryDispatchTrigger
            | MappingPosition::Permissions
            | MappingPosition::Defaults
            | MappingPosition::RunDefaults
            | MappingPosition::Concurrency
            | MappingPosition::StepRunningJob
            | MappingPosition::ReusableWorkflowCallJob
            | MappingPosition::Strategy
            | MappingPosition::Matrix
            | MappingPosition::RunsOn
            | MappingPosition::DeploymentEnvironment
            | MappingPosition::JobContainer
            | MappingPosition::ServiceContainer
            | MappingPosition::ContainerCredentials
            | MappingPosition::Snapshot
            | MappingPosition::RunScriptStep
            | MappingPosition::UsesActionStep
            | MappingPosition::WaitStep
            | MappingPosition::WaitAllStep
            | MappingPosition::CancelStep
            | MappingPosition::ParallelSteps
            | MappingPosition::UndeterminedStep
            | MappingPosition::ActionManifestRoot
            | MappingPosition::ActionOutput
            | MappingPosition::ContainerActionRuns
            | MappingPosition::JavaScriptActionRuns
            | MappingPosition::CompositeActionRuns
            | MappingPosition::PluginActionRuns
            | MappingPosition::UndeterminedActionRuns
            | MappingPosition::Branding
            | MappingPosition::CompositeRunScriptStep
            | MappingPosition::CompositeUsesActionStep
            | MappingPosition::UndeterminedCompositeStep => {
                self.dialect.key_case.value.property_names
            }
        };
        let acceptance = match position {
            MappingPosition::ActionManifestRoot
            | MappingPosition::ActionInput
            | MappingPosition::Branding => GithubAcceptance::AcceptedAsAnExtraKey,
            MappingPosition::EventConfiguration
            | MappingPosition::ScheduleEntry
            | MappingPosition::WorkflowDispatchTrigger
            | MappingPosition::WorkflowDispatchInput
            | MappingPosition::RepositoryDispatchTrigger => GithubAcceptance::Ignored,
            MappingPosition::WorkflowRoot
            | MappingPosition::Triggers
            | MappingPosition::WorkflowCallTrigger
            | MappingPosition::WorkflowCallInput
            | MappingPosition::WorkflowCallSecret
            | MappingPosition::WorkflowCallOutput
            | MappingPosition::Permissions
            | MappingPosition::Defaults
            | MappingPosition::RunDefaults
            | MappingPosition::Concurrency
            | MappingPosition::StepRunningJob
            | MappingPosition::ReusableWorkflowCallJob
            | MappingPosition::Strategy
            | MappingPosition::Matrix
            | MappingPosition::RunsOn
            | MappingPosition::DeploymentEnvironment
            | MappingPosition::JobContainer
            | MappingPosition::ServiceContainer
            | MappingPosition::ContainerCredentials
            | MappingPosition::Snapshot
            | MappingPosition::RunScriptStep
            | MappingPosition::UsesActionStep
            | MappingPosition::WaitStep
            | MappingPosition::WaitAllStep
            | MappingPosition::CancelStep
            | MappingPosition::ParallelSteps
            | MappingPosition::UndeterminedStep
            | MappingPosition::ActionOutput
            | MappingPosition::ContainerActionRuns
            | MappingPosition::JavaScriptActionRuns
            | MappingPosition::CompositeActionRuns
            | MappingPosition::PluginActionRuns
            | MappingPosition::UndeterminedActionRuns
            | MappingPosition::CompositeRunScriptStep
            | MappingPosition::CompositeUsesActionStep
            | MappingPosition::UndeterminedCompositeStep => GithubAcceptance::Rejected,
        };
        let mut fields = Fields {
            span: classified.span,
            values: Vec::new(),
            inserted_values: Vec::new(),
        };
        let valid_keys_in_the_mapping: Vec<&'static str> = classified
            .literal_entries
            .iter()
            .filter_map(|entry| {
                valid_keys
                    .iter()
                    .find(|valid| comparison.matches(&entry.key.value, valid))
                    .copied()
            })
            .collect();
        let unknown_keys_in_the_mapping: Arc<[String]> = classified
            .literal_entries
            .iter()
            .filter(|entry| {
                entry.key_origin != MappingKeyOrigin::SuppliedByErrorRecovery
                    && !valid_keys
                        .iter()
                        .any(|valid| comparison.matches(&entry.key.value, valid))
            })
            .map(|entry| entry.key.value.clone())
            .collect();
        for entry in classified.literal_entries {
            match valid_keys
                .iter()
                .find(|valid| comparison.matches(&entry.key.value, valid))
            {
                Some(valid) => fields.values.push((*valid, entry.key.span, entry.value)),
                None if entry.key_origin == MappingKeyOrigin::SuppliedByErrorRecovery => {}
                None => {
                    let resemblance = resemblance_to_an_absent_documented_key(
                        position,
                        &entry.key.value,
                        valid_keys,
                        &valid_keys_in_the_mapping,
                    );
                    if resemblance
                        == ResemblanceToAnAbsentDocumentedKey::NoAbsentDocumentedKeyWithinOneEdit
                    {
                        self.report(
                            entry.key.span,
                            LoweringProblemKind::UnknownKey {
                                key: entry.key.value.clone(),
                                position,
                                valid_keys,
                                valid_keys_in_the_mapping: valid_keys_in_the_mapping.clone(),
                                unknown_keys_in_the_mapping: Arc::clone(
                                    &unknown_keys_in_the_mapping,
                                ),
                                acceptance,
                            },
                        );
                    }
                    self.unrecognized.unknown_keys.push(UnknownKey {
                        position,
                        key: entry.key,
                        value_span: entry.value.span,
                        resemblance_to_an_absent_documented_key: resemblance,
                    });
                }
            }
        }
        let has_computed_keys = !classified.computed_entries.is_empty();
        for entry in classified.computed_entries {
            let value = self.raw_value(entry.value, expressions);
            if let ComputedEntryKey::InsertDirective { .. } = entry.key {
                fields.inserted_values.push(value.clone());
            }
            self.unrecognized.computed_keys.push(ComputedKeyEntry {
                position,
                key: entry.key.into_mapping_key(),
                value,
            });
        }
        let missing = required_keys(position)
            .iter()
            .filter(|required| !has_computed_keys && fields.value(required).is_none());
        for required in missing {
            self.report(
                fields.span,
                LoweringProblemKind::MissingRequiredKey {
                    key: required,
                    position,
                },
            );
        }
        fields
    }

    pub(crate) fn templated_mapping<'tree, 'yaml, V>(
        &mut self,
        node: &'tree TemplateNode<'yaml>,
        expressions: Expressions,
        key_emptiness: Emptiness,
        definition: LooseMappingDefinition,
        mut value: impl FnMut(&mut Self, &'tree TemplateNode<'yaml>) -> Option<V>,
    ) -> Option<TemplatedMapping<V>> {
        let classified = self.classified(node, expressions)?;
        let span = classified.span;
        let mut entries = Vec::new();
        for entry in classified.into_ordered() {
            let lowered = match entry {
                OrderedEntry::Literal(name, node) => {
                    if key_emptiness == Emptiness::Forbidden && name.value.is_empty() {
                        self.report(name.span, LoweringProblemKind::EmptyString);
                    }
                    value(self, node).map(|value| TemplatedMappingEntry::Named { name, value })
                }
                OrderedEntry::Computed(name, node) => value(self, node)
                    .map(|value| TemplatedMappingEntry::ComputedName { name, value }),
                OrderedEntry::InsertDirective(directive_span, node) => {
                    self.report_inserted_collection(node, definition);
                    Some(TemplatedMappingEntry::Inserted {
                        directive_span,
                        value: self.raw_value(node, expressions),
                    })
                }
            };
            entries.extend(lowered);
        }
        Some(TemplatedMapping { span, entries })
    }

    fn report_inserted_collection(
        &mut self,
        node: &TemplateNode<'_>,
        definition: LooseMappingDefinition,
    ) {
        let document = self.dialect.document;
        let Some(accepted) = loose_mapping_value(document, definition) else {
            return;
        };
        let (collection, acceptance) = if node.as_mapping().is_some() {
            (InsertedCollection::Mapping, accepted.mapping)
        } else if node.as_sequence().is_some() {
            (InsertedCollection::Sequence, accepted.sequence)
        } else {
            return;
        };
        if acceptance == InsertedCollectionAcceptance::NotExpected {
            self.report(
                node.problem_span(),
                LoweringProblemKind::InsertedCollectionNotExpected {
                    collection,
                    definition,
                    document,
                },
            );
        }
    }

    pub(crate) fn raw_mapping_entries(
        &mut self,
        span: Span,
        mapping: &TemplateMapping<'_>,
        expressions: Expressions,
    ) -> Vec<RawMappingEntry> {
        let classified = self.classify_mapping(span, mapping, expressions);
        classified
            .into_ordered()
            .into_iter()
            .map(|entry| {
                let (key, node) = match entry {
                    OrderedEntry::Literal(key, node) => (MappingKey::Literal(key), node),
                    OrderedEntry::InsertDirective(delimited_span, node) => {
                        (MappingKey::InsertDirective { delimited_span }, node)
                    }
                    OrderedEntry::Computed(key, node) => (MappingKey::Computed(key), node),
                };
                RawMappingEntry {
                    key,
                    value: self.raw_value(node, expressions),
                }
            })
            .collect()
    }
}

/// The Go implementation reports an extra key of the action manifest root or of an action input
/// that is one edit away from a documented key the mapping lacks.
///
/// - [`misspelled-action-metadata-key.go`, line 13][go-rule]
///
/// [go-rule]: https://github.com/kjanat/actionlint/blob/a2c9aa76801ea2eba6d7f47996d6555ceffa3ece/internal/checking/rules/suspicious/misspelled-action-metadata-key.go#L13
fn resemblance_to_an_absent_documented_key(
    position: MappingPosition,
    key: &str,
    documented_keys: &'static [&'static str],
    documented_keys_in_the_mapping: &[&'static str],
) -> ResemblanceToAnAbsentDocumentedKey {
    let checked = match position {
        MappingPosition::ActionManifestRoot | MappingPosition::ActionInput => true,
        MappingPosition::WorkflowRoot
        | MappingPosition::Triggers
        | MappingPosition::EventConfiguration
        | MappingPosition::ScheduleEntry
        | MappingPosition::WorkflowCallTrigger
        | MappingPosition::WorkflowCallInput
        | MappingPosition::WorkflowCallSecret
        | MappingPosition::WorkflowCallOutput
        | MappingPosition::WorkflowDispatchTrigger
        | MappingPosition::WorkflowDispatchInput
        | MappingPosition::RepositoryDispatchTrigger
        | MappingPosition::Permissions
        | MappingPosition::Defaults
        | MappingPosition::RunDefaults
        | MappingPosition::Concurrency
        | MappingPosition::StepRunningJob
        | MappingPosition::ReusableWorkflowCallJob
        | MappingPosition::Strategy
        | MappingPosition::Matrix
        | MappingPosition::RunsOn
        | MappingPosition::DeploymentEnvironment
        | MappingPosition::JobContainer
        | MappingPosition::ServiceContainer
        | MappingPosition::ContainerCredentials
        | MappingPosition::Snapshot
        | MappingPosition::RunScriptStep
        | MappingPosition::UsesActionStep
        | MappingPosition::WaitStep
        | MappingPosition::WaitAllStep
        | MappingPosition::CancelStep
        | MappingPosition::ParallelSteps
        | MappingPosition::UndeterminedStep
        | MappingPosition::ActionOutput
        | MappingPosition::ContainerActionRuns
        | MappingPosition::JavaScriptActionRuns
        | MappingPosition::CompositeActionRuns
        | MappingPosition::PluginActionRuns
        | MappingPosition::UndeterminedActionRuns
        | MappingPosition::Branding
        | MappingPosition::CompositeRunScriptStep
        | MappingPosition::CompositeUsesActionStep
        | MappingPosition::UndeterminedCompositeStep => false,
    };
    let absent_documented_key_within_one_edit =
        documented_keys.iter().copied().find(|documented| {
            checked
                && !documented_keys_in_the_mapping.contains(documented)
                && within_one_edit(key, documented)
        });
    match absent_documented_key_within_one_edit {
        Some(documented_key) => {
            ResemblanceToAnAbsentDocumentedKey::OneEditFromAnAbsentDocumentedKey { documented_key }
        }
        None => ResemblanceToAnAbsentDocumentedKey::NoAbsentDocumentedKeyWithinOneEdit,
    }
}

fn within_one_edit(left: &str, right: &str) -> bool {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let (shorter, longer) = if left.len() <= right.len() {
        (&left, &right)
    } else {
        (&right, &left)
    };
    if longer.len() - shorter.len() > 1 {
        return false;
    }
    let prefix = shorter
        .iter()
        .zip(longer.iter())
        .take_while(|(left, right)| left == right)
        .count();
    if shorter.len() == longer.len() {
        shorter[prefix..]
            .iter()
            .skip(1)
            .eq(longer[prefix..].iter().skip(1))
    } else {
        shorter[prefix..].iter().eq(longer[prefix..].iter().skip(1))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::hash::Hasher;

    use actionlint_diagnostics::source_text::SourceId;
    use actionlint_diagnostics::source_text::SourceText;
    use actionlint_yaml_syntax::parse_yaml;

    use super::*;
    use crate::file_dialects::WORKFLOW_DIALECT;
    use crate::template_tree::read_template_tree;

    struct CountedKey<'count> {
        text: String,
        comparisons: &'count Cell<usize>,
    }

    impl PartialEq for CountedKey<'_> {
        fn eq(&self, other: &Self) -> bool {
            self.comparisons.set(self.comparisons.get() + 1);
            self.text == other.text
        }
    }

    impl Eq for CountedKey<'_> {}

    impl Hash for CountedKey<'_> {
        fn hash<H: Hasher>(&self, state: &mut H) {
            self.text.hash(state);
        }
    }

    struct KeysWithoutTheirPrefix<'count> {
        comparisons: &'count Cell<usize>,
        shared_texts: &'count Cell<usize>,
    }

    fn without_its_prefix(key: &str) -> &str {
        key.trim_start_matches("another-")
    }

    impl<'count> KeyMatching for KeysWithoutTheirPrefix<'count> {
        type SharedText = CountedKey<'count>;

        fn matches(&self, written: &str, wanted: &str) -> bool {
            self.comparisons.set(self.comparisons.get() + 1);
            without_its_prefix(written) == without_its_prefix(wanted)
        }

        fn text_shared_by_matching_keys(&self, key: &str) -> CountedKey<'count> {
            self.shared_texts.set(self.shared_texts.get() + 1);
            CountedKey {
                text: without_its_prefix(key).to_owned(),
                comparisons: self.comparisons,
            }
        }
    }

    struct ClassifiedWithCounts {
        literal_key_count: usize,
        /// The text of each key that repeats another one, and the text of that other key.
        repeated: Vec<[String; 2]>,
        comparisons: usize,
        shared_texts: usize,
    }

    fn classified_with_counts(text: String) -> ClassifiedWithCounts {
        let source = SourceText::new(SourceId::new(0), "mapping.yml", text).unwrap();
        let stream = parse_yaml(&source);
        let template = read_template_tree(
            &stream.documents[0],
            WORKFLOW_DIALECT.template_nesting_depth_limit.value,
        );
        let mut lowerer = Lowerer::new(&WORKFLOW_DIALECT);
        let [comparisons, shared_texts] = [Cell::new(0), Cell::new(0)];
        let classified = lowerer.classify_mapping_with_matching_keys(
            template.root.span,
            template.root.as_mapping().unwrap(),
            Expressions::Allowed,
            |key| key,
            KeysWithoutTheirPrefix {
                comparisons: &comparisons,
                shared_texts: &shared_texts,
            },
        );
        let repeated = lowerer
            .problems
            .iter()
            .filter_map(|problem| {
                let (LoweringProblemKind::DuplicateKey {
                    first_occurrence, ..
                }
                | LoweringProblemKind::InsertedKeyRepeatsAKey {
                    first_occurrence, ..
                }) = &problem.kind
                else {
                    return None;
                };
                Some(
                    [problem.span, *first_occurrence]
                        .map(|span| source.slice(span).unwrap().to_owned()),
                )
            })
            .collect();
        ClassifiedWithCounts {
            literal_key_count: classified.literal_entries.len(),
            repeated,
            comparisons: comparisons.get(),
            shared_texts: shared_texts.get(),
        }
    }

    #[test]
    fn a_key_finds_the_key_that_it_repeats_among_few_and_among_many() {
        for key_count in [
            1,
            MOST_KEYS_COMPARED_ONE_BY_ONE - 1,
            MOST_KEYS_COMPARED_ONE_BY_ONE,
            MOST_KEYS_COMPARED_ONE_BY_ONE + 1,
            3 * MOST_KEYS_COMPARED_ONE_BY_ONE,
        ] {
            let last = key_count - 1;
            let text = (0..key_count)
                .map(|number| format!("key{number}: {number}\n"))
                .chain([
                    "another-key0: again\n".to_owned(),
                    format!("another-key{last}: again\n"),
                    "${{ insert }}: { key0: inserted, new: inserted }\n".to_owned(),
                    "added: later\n".to_owned(),
                    "another-added: again\n".to_owned(),
                ])
                .collect();
            let classified = classified_with_counts(text);
            similar_asserts::assert_eq!(
                actual: (classified.literal_key_count, classified.repeated),
                expected: (
                    key_count + 1,
                    vec![
                        ["another-key0".to_owned(), "key0".to_owned()],
                        [format!("another-key{last}"), format!("key{last}")],
                        ["another-added".to_owned(), "added".to_owned()],
                        ["key0".to_owned(), "key0".to_owned()],
                    ]
                ),
                "{key_count} keys"
            );
        }
    }

    #[test]
    fn each_key_of_a_mapping_is_compared_with_few_of_the_other_keys() {
        const KEY_COUNT: usize = 1000;
        let text = (0..KEY_COUNT)
            .map(|number| format!("key{number}: {number}\n"))
            .chain(["another-key7: again\n".to_owned()])
            .collect();
        let classified = classified_with_counts(text);
        similar_asserts::assert_eq!(
            actual: (classified.literal_key_count, classified.repeated),
            expected: (KEY_COUNT, vec![["another-key7", "key7"].map(str::to_owned)])
        );
        assert!(
            (1..10 * KEY_COUNT).contains(&classified.comparisons),
            "{} comparisons",
            classified.comparisons
        );
    }

    #[test]
    fn the_keys_of_a_small_mapping_are_compared_as_they_are_written() {
        let shared_texts = [0, 1].map(|keys_too_many| {
            let text = (0..=MOST_KEYS_COMPARED_ONE_BY_ONE + keys_too_many)
                .map(|number| format!("key{number}: {number}\n"))
                .collect();
            classified_with_counts(text).shared_texts
        });
        similar_asserts::assert_eq!(
            actual: shared_texts,
            expected: [0, MOST_KEYS_COMPARED_ONE_BY_ONE + 2]
        );
    }
}
