use std::collections::HashMap;

use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::runner_values::ValuesByName;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::MatrixStrategy;
use actionlint_rule_analysis::subjects::MatrixStrategyView;
use actionlint_workflow_documents::model::Matrix as MatrixDeclaration;
use actionlint_workflow_documents::model::MatrixCombination;
use actionlint_workflow_documents::model::RawValue;
use actionlint_workflow_documents::model::RawValueKind;
use actionlint_workflow_documents::model::ScalarValue;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model_queries::DistinctRawValues;
use actionlint_workflow_documents::model_queries::ValuesOfAMatrixKey;

pub struct Matrix;

pub const EMPTY_MATRIX_VECTOR: RuleCode = RuleCode::new("empty-matrix-vector", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const MATRIX_WITHOUT_VECTOR: RuleCode = RuleCode::new("matrix-without-vector", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const EMPTY_MATRIX_INCLUDE_ENTRY: RuleCode =
    RuleCode::new("empty-matrix-include-entry", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const EMPTY_MATRIX_EXCLUDE_ENTRY: RuleCode =
    RuleCode::new("empty-matrix-exclude-entry", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const UNKNOWN_MATRIX_EXCLUDE_KEY: RuleCode =
    RuleCode::new("unknown-matrix-exclude-key", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const DUPLICATE_MATRIX_VALUE: RuleCode =
    RuleCode::new("duplicate-matrix-value", Severity::Warning);

pub const EXCLUDE_MATCHES_NO_COMBINATION: RuleCode =
    RuleCode::new("exclude-matches-no-combination", Severity::Warning);

struct Vector<'project> {
    name: &'project Spanned<String>,
    values: Option<&'project [RawValue]>,
}

/// The vectors that an `exclude` entry can name. The first of two with the same name counts.
struct VectorsByName<'vectors, 'project> {
    vectors: &'vectors [Vector<'project>],
    positions: ValuesByName<usize>,
    values: HashMap<usize, ValuesOfAMatrixKey<'project>>,
}

impl<'vectors, 'project> VectorsByName<'vectors, 'project> {
    fn new(vectors: &'vectors [Vector<'project>]) -> Self {
        Self {
            vectors,
            positions: vectors
                .iter()
                .enumerate()
                .map(|(position, vector)| (vector.name.value.as_str(), position))
                .collect(),
            values: HashMap::new(),
        }
    }

    fn position_of(&self, name: &str) -> Option<usize> {
        self.positions.first(name).copied()
    }

    fn one_value_may_match(
        &mut self,
        position: usize,
        values: &'project [RawValue],
        filter: &RawValue,
    ) -> bool {
        self.values
            .entry(position)
            .or_insert_with(|| ValuesOfAMatrixKey::new(values))
            .one_may_match(filter)
    }
}

impl Rule for Matrix {
    type Subject = MatrixStrategy;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "matrix",
        "Validate matrix vectors and the include and exclude entries that filter their combinations",
        &[
            &EMPTY_MATRIX_VECTOR,
            &MATRIX_WITHOUT_VECTOR,
            &EMPTY_MATRIX_INCLUDE_ENTRY,
            &EMPTY_MATRIX_EXCLUDE_ENTRY,
            &UNKNOWN_MATRIX_EXCLUDE_KEY,
            &DUPLICATE_MATRIX_VALUE,
            &EXCLUDE_MATCHES_NO_COMBINATION,
        ],
    );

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
                        format!("matrix \"{}\" has no values", name.value),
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
        report.report(&MATRIX_WITHOUT_VECTOR, matrix_span, "matrix is empty");
    }
    for entry in literal_entries(matrix.include.as_ref()) {
        if entry.value.is_empty() {
            report.report(
                &EMPTY_MATRIX_INCLUDE_ENTRY,
                entry.span,
                DiagnosticWording::stating("matrix include entry is empty"),
            );
        }
    }
    let mut vectors_by_name = VectorsByName::new(&vectors);
    for entry in literal_entries(matrix.exclude.as_ref()) {
        if entry.value.is_empty() {
            report.report(
                &EMPTY_MATRIX_EXCLUDE_ENTRY,
                entry.span,
                "matrix exclude entry is empty",
            );
            continue;
        }
        check_exclude_entry(
            &entry.value,
            &mut vectors_by_name,
            has_computed_vector,
            report,
        );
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
    vectors: &mut VectorsByName<'_, '_>,
    has_computed_vector: bool,
    report: &mut Reporter,
) {
    for pair in entry {
        let TemplatedMappingEntry::Named { name, value } = pair else {
            continue;
        };
        let found = vectors
            .position_of(&name.value)
            .and_then(|position| Some((position, vectors.vectors.get(position)?)));
        let Some((position, vector)) = found else {
            if !has_computed_vector {
                report.report(
                    &UNKNOWN_MATRIX_EXCLUDE_KEY,
                    name.span,
                    DiagnosticWording::stating(format!(
                        "exclude key \"{}\" isn't in the matrix",
                        name.value
                    ))
                    .with_help(vector_list(vectors.vectors)),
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
        if !vectors.one_value_may_match(position, values, value) {
            report.report(
                &EXCLUDE_MATCHES_NO_COMBINATION,
                value.span,
                format!(
                    "exclude value {} isn't in matrix \"{}\", so it excludes nothing",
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
    let mut earlier_values = DistinctRawValues::default();
    for value in values {
        if !earlier_values.add(value) {
            report.report(
                &DUPLICATE_MATRIX_VALUE,
                value.span,
                format!(
                    "matrix \"{}\" lists {} more than once",
                    vector.name.value,
                    display(value)
                ),
            );
        }
    }
}

fn vector_list(vectors: &[Vector<'_>]) -> String {
    if vectors.is_empty() {
        return "the matrix has no keys".to_owned();
    }
    format!(
        "the keys are {}",
        vectors
            .iter()
            .map(|vector| format!("\"{}\"", vector.name.value))
            .collect::<Vec<_>>()
            .join(", ")
    )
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
                    entry.literal_key().unwrap_or("expression"),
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
