use crate::github_probe_runs;
use crate::pinned_sources;
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_github_runner_compatibility::{
    ComparisonOperator, ConditionComparison, LooseJsonValue, compare_condition_values,
    equals_ordinal_ignore_case, parse_runner_number,
};
use actionlint_rule_api::{
    GithubRunEffect, MatrixStrategy, MatrixStrategyView, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata, RunEffectEvidence,
};
use actionlint_workflow_model::{
    MappingKey, Matrix as MatrixDeclaration, MatrixCombination, RawMappingEntry, RawValue,
    RawValueKind, ScalarValue, Spanned, Templated, TemplatedMappingEntry,
};

pub struct Matrix;

pub const EMPTY_MATRIX_VECTOR: RuleCode = RuleCode {
    name: "empty-matrix-vector",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::MATRIX_VECTOR_WITHOUT_VALUES_PROBE],
        },
    ),
};

pub const MATRIX_WITHOUT_VECTOR: RuleCode = RuleCode {
    name: "matrix-without-vector",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::MATRIX_WITH_EMPTY_INCLUDE_ONLY_PROBE],
        },
    ),
};

pub const EMPTY_MATRIX_INCLUDE_ENTRY: RuleCode = RuleCode {
    name: "empty-matrix-include-entry",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line(
            "src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs",
            265,
        ),
    ),
};

pub const EMPTY_MATRIX_EXCLUDE_ENTRY: RuleCode = RuleCode {
    name: "empty-matrix-exclude-entry",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line(
            "src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs",
            437,
        ),
    ),
};

pub const UNKNOWN_MATRIX_EXCLUDE_KEY: RuleCode = RuleCode {
    name: "unknown-matrix-exclude-key",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line(
            "src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs",
            447,
        ),
    ),
};

pub const DUPLICATE_MATRIX_VALUE: RuleCode = RuleCode {
    name: "duplicate-matrix-value",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const EXCLUDE_MATCHES_NO_COMBINATION: RuleCode = RuleCode {
    name: "exclude-matches-no-combination",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

struct Vector<'project> {
    name: &'project Spanned<String>,
    values: Option<&'project [RawValue]>,
}

impl Rule for Matrix {
    type Subject = MatrixStrategy;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "matrix",
        description: "Validate matrix vectors and the include and exclude entries that filter their combinations",
        codes: &[
            &EMPTY_MATRIX_VECTOR,
            &MATRIX_WITHOUT_VECTOR,
            &EMPTY_MATRIX_INCLUDE_ENTRY,
            &EMPTY_MATRIX_EXCLUDE_ENTRY,
            &UNKNOWN_MATRIX_EXCLUDE_KEY,
            &DUPLICATE_MATRIX_VALUE,
            &EXCLUDE_MATCHES_NO_COMBINATION,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &MatrixStrategyView<'project>,
        _context: &RuleContext<'project, MatrixStrategy>,
        report: &mut Reporter,
    ) {
        let Some(strategy) = subject.strategy.literal() else {
            return;
        };
        let Some(matrix_value) = &strategy.matrix else {
            return;
        };
        let Templated::Literal(matrix) = matrix_value else {
            return;
        };
        check_matrix(&matrix.value, matrix.span, report);
    }
}

/// The checks follow the matrix branch of `ConvertToStrategy` in the runner and the include and
/// exclude checks of `MatrixBuilder`.
///
/// - the matrix branch: [`WorkflowTemplateConverter.cs`, line 912][convert-to-strategy-matrix]
/// - an empty include mapping: [`MatrixBuilder.cs`, line 265][matrix-include-empty]
/// - an empty exclude filter: [`MatrixBuilder.cs`, line 437][matrix-exclude-empty]
///
/// [convert-to-strategy-matrix]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L912
/// [matrix-include-empty]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs#L265
/// [matrix-exclude-empty]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs#L437
fn check_matrix(
    matrix: &MatrixDeclaration,
    matrix_span: actionlint_source_text::Span,
    report: &mut Reporter,
) {
    let mut vectors: Vec<Vector<'_>> = Vec::new();
    let mut has_computed_vector = false;
    for axis in &matrix.axes {
        match axis {
            TemplatedMappingEntry::Named { name, value } => {
                let values = match value {
                    Templated::Literal(values) => Some(values.value.as_slice()),
                    Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
                };
                if let Some([]) = values {
                    report.report(
                        &EMPTY_MATRIX_VECTOR,
                        value.span(),
                        format!(
                            "matrix vector \"{}\" has no values, and GitHub Actions rejects an empty vector",
                            name.value
                        ),
                    );
                }
                vectors.push(Vector { name, values });
            }
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                has_computed_vector = true;
            }
        }
    }
    let include_has_entries = match &matrix.include {
        Some(Templated::Literal(include)) => !include.value.is_empty(),
        Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => true,
        None => false,
    };
    if vectors.is_empty() && !has_computed_vector && !include_has_entries {
        report.report(
            &MATRIX_WITHOUT_VECTOR,
            matrix_span,
            "matrix defines no vector and no include entry and has no combination",
        );
    }
    for entry in literal_entries(matrix.include.as_ref()) {
        if entry.value.is_empty() {
            report.report(
                &EMPTY_MATRIX_INCLUDE_ENTRY,
                entry.span,
                DiagnosticWording::stating("matrix include entry is empty")
                    .with_help("give it at least one key"),
            );
        }
    }
    for entry in literal_entries(matrix.exclude.as_ref()) {
        if entry.value.is_empty() {
            report.report(
                &EMPTY_MATRIX_EXCLUDE_ENTRY,
                entry.span,
                "matrix exclude entry is empty, and GitHub Actions rejects it",
            );
            continue;
        }
        check_exclude_entry(&entry.value, &vectors, has_computed_vector, report);
    }
    for vector in &vectors {
        report_duplicate_values(vector, report);
    }
}

fn literal_entries(
    entries: Option<&Templated<Vec<Templated<MatrixCombination>>>>,
) -> Vec<&Spanned<MatrixCombination>> {
    let Some(Templated::Literal(entries)) = entries else {
        return Vec::new();
    };
    entries
        .value
        .iter()
        .filter_map(|entry| match entry {
            Templated::Literal(entry) => Some(entry),
            Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
        })
        .collect()
}

fn check_exclude_entry(
    entry: &MatrixCombination,
    vectors: &[Vector<'_>],
    has_computed_vector: bool,
    report: &mut Reporter,
) {
    for pair in entry {
        let TemplatedMappingEntry::Named { name, value } = pair else {
            continue;
        };
        let vector = vectors
            .iter()
            .find(|vector| equals_ordinal_ignore_case(&vector.name.value, &name.value));
        let Some(vector) = vector else {
            if !has_computed_vector {
                report.report(
                    &UNKNOWN_MATRIX_EXCLUDE_KEY,
                    name.span,
                    DiagnosticWording::stating(format!(
                        "matrix exclude key \"{}\" names no matrix vector",
                        name.value
                    ))
                    .with_help(vector_list(vectors)),
                );
            }
            continue;
        };
        let Some(values) = vector.values else {
            continue;
        };
        if values.is_empty() {
            continue;
        }
        if !values
            .iter()
            .any(|candidate| matches_filter(FilterTarget::Value(candidate), value))
        {
            report.report(
                &EXCLUDE_MATCHES_NO_COMBINATION,
                value.span,
                format!(
                    "matrix exclude value {} matches no value of vector \"{}\" and excludes nothing",
                    display(value),
                    vector.name.value
                ),
            );
        }
    }
}

fn report_duplicate_values(vector: &Vector<'_>, report: &mut Reporter) {
    let Some(values) = vector.values else {
        return;
    };
    for (index, value) in values.iter().enumerate() {
        if !is_known(value) {
            continue;
        }
        let repeated = values[..index]
            .iter()
            .any(|earlier| is_known(earlier) && values_equal(earlier, value));
        if repeated {
            report.report(
                &DUPLICATE_MATRIX_VALUE,
                value.span,
                format!(
                    "matrix vector \"{}\" lists the value {} more than once, and the same combination runs again",
                    vector.name.value,
                    display(value)
                ),
            );
        }
    }
}

fn vector_list(vectors: &[Vector<'_>]) -> String {
    if vectors.is_empty() {
        return "the matrix has no vectors".to_owned();
    }
    format!(
        "the vectors are {}",
        vectors
            .iter()
            .map(|vector| format!("\"{}\"", vector.name.value))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn is_known(value: &RawValue) -> bool {
    match &value.kind {
        RawValueKind::Scalar(_) => true,
        RawValueKind::Sequence(items) => items.iter().all(is_known),
        RawValueKind::Mapping(entries) => entries
            .iter()
            .all(|entry| matches!(entry.key, MappingKey::Literal(_)) && is_known(&entry.value)),
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => false,
    }
}

fn values_equal(left: &RawValue, right: &RawValue) -> bool {
    match (&left.kind, &right.kind) {
        (RawValueKind::Scalar(left), RawValueKind::Scalar(right)) => left == right,
        (RawValueKind::Sequence(left), RawValueKind::Sequence(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| values_equal(left, right))
        }
        (RawValueKind::Mapping(left), RawValueKind::Mapping(right)) => {
            left.len() == right.len()
                && left.iter().all(|entry| {
                    right.iter().any(|other| {
                        literal_key(entry) == literal_key(other)
                            && values_equal(&entry.value, &other.value)
                    })
                })
        }
        _ => false,
    }
}

#[derive(Clone, Copy)]
enum FilterTarget<'value> {
    Value(&'value RawValue),
    Missing,
    Undecidable,
}

/// `MatrixFilter` in the runner compares each leaf of the filter with `matrix[path] == literal`.
///
/// - `MatrixFilter`: [`MatrixBuilder.cs`, line 513][matrix-filter]
/// - the comparison: [`MatrixBuilder.cs`, line 609][matrix-filter-comparison]
///
/// [matrix-filter]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs#L513
/// [matrix-filter-comparison]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs#L609
fn matches_filter(target: FilterTarget<'_>, filter: &RawValue) -> bool {
    match &filter.kind {
        RawValueKind::Mapping(entries) => entries.iter().all(|entry| match literal_key(entry) {
            Some(key) => matches_filter(member_by_key(target, key), &entry.value),
            None => true,
        }),
        RawValueKind::Sequence(items) => items
            .iter()
            .enumerate()
            .all(|(position, item)| matches_filter(member_by_position(target, position), item)),
        RawValueKind::Scalar(literal) => leaf_equals(target, literal),
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => true,
    }
}

/// The index operator in the runner looks a key up without case and converts an array index to a
/// number.
///
/// - the key lookup: [`Index.cs`, lines 205 to 206][index-key-lookup]
/// - without case: [`DictionaryExpressionData.cs`, line 75][index-key-without-case]
/// - the array index: [`Index.cs`, line 282][index-array-number]
///
/// [index-key-lookup]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/Index.cs#L205-L206
/// [index-key-without-case]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Data/DictionaryExpressionData.cs#L75
/// [index-array-number]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/Index.cs#L282
fn member_by_key<'value>(target: FilterTarget<'value>, key: &str) -> FilterTarget<'value> {
    let FilterTarget::Value(container) = target else {
        return target;
    };
    match &container.kind {
        RawValueKind::Mapping(entries) => {
            let found = entries.iter().find(|entry| {
                literal_key(entry).is_some_and(|name| equals_ordinal_ignore_case(name, key))
            });
            match found {
                Some(entry) => FilterTarget::Value(&entry.value),
                None if entries.iter().all(|entry| literal_key(entry).is_some()) => {
                    FilterTarget::Missing
                }
                None => FilterTarget::Undecidable,
            }
        }
        RawValueKind::Sequence(items) => {
            let index = parse_runner_number(key).floor();
            items
                .iter()
                .enumerate()
                .find(|(position, _)| {
                    u32::try_from(*position).is_ok_and(|position| f64::from(position) == index)
                })
                .map_or(FilterTarget::Missing, |(_, item)| FilterTarget::Value(item))
        }
        RawValueKind::Scalar(_) => FilterTarget::Missing,
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => FilterTarget::Undecidable,
    }
}

fn member_by_position(target: FilterTarget<'_>, position: usize) -> FilterTarget<'_> {
    match target {
        FilterTarget::Value(RawValue {
            kind: RawValueKind::Sequence(items),
            ..
        }) => items
            .get(position)
            .map_or(FilterTarget::Missing, FilterTarget::Value),
        FilterTarget::Value(_) | FilterTarget::Missing | FilterTarget::Undecidable => {
            member_by_key(target, &position.to_string())
        }
    }
}

fn leaf_equals(target: FilterTarget<'_>, literal: &ScalarValue) -> bool {
    let candidate = match target {
        FilterTarget::Missing => LooseJsonValue::Null,
        FilterTarget::Value(RawValue {
            kind: RawValueKind::Scalar(scalar),
            ..
        }) => loose_json_scalar(scalar),
        FilterTarget::Value(RawValue {
            kind: RawValueKind::Mapping(_) | RawValueKind::Sequence(_),
            ..
        }) => return false,
        FilterTarget::Value(RawValue {
            kind:
                RawValueKind::SingleExpression(_)
                | RawValueKind::Interpolated(_)
                | RawValueKind::Unavailable,
            ..
        })
        | FilterTarget::Undecidable => return true,
    };
    matches!(
        compare_condition_values(
            ComparisonOperator::Equal,
            &candidate,
            &loose_json_scalar(literal)
        ),
        ConditionComparison::Decided(true)
    )
}

fn loose_json_scalar(scalar: &ScalarValue) -> LooseJsonValue {
    match scalar {
        ScalarValue::Null => LooseJsonValue::Null,
        ScalarValue::Boolean(boolean) => LooseJsonValue::Boolean(*boolean),
        ScalarValue::Number(number) => LooseJsonValue::Number(*number),
        ScalarValue::String(text) => LooseJsonValue::String(text.clone()),
    }
}

fn literal_key(entry: &RawMappingEntry) -> Option<&str> {
    match &entry.key {
        MappingKey::Literal(key) => Some(&key.value),
        MappingKey::InsertDirective { .. } | MappingKey::Computed(_) => None,
    }
}

fn display(value: &RawValue) -> String {
    match &value.kind {
        RawValueKind::Scalar(ScalarValue::String(text)) => format!("\"{text}\""),
        RawValueKind::Scalar(ScalarValue::Number(number)) => number.to_string(),
        RawValueKind::Scalar(ScalarValue::Boolean(boolean)) => boolean.to_string(),
        RawValueKind::Scalar(ScalarValue::Null) => "null".to_owned(),
        RawValueKind::Sequence(items) => format!(
            "[{}]",
            items.iter().map(display).collect::<Vec<_>>().join(", ")
        ),
        RawValueKind::Mapping(entries) => format!(
            "{{{}}}",
            entries
                .iter()
                .map(|entry| format!(
                    "\"{}\": {}",
                    literal_key(entry).unwrap_or("expression"),
                    display(&entry.value)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => "expression".to_owned(),
    }
}
