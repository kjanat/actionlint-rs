use std::collections::HashSet;

use actionlint_github_actions_expressions::runner_values::{
    ConditionComparison, RunnerExpressionValue, coerce_to_number, compare_condition_values,
    equals_ordinal_ignore_case, ordinal_ignore_case_key, parse_runner_number,
};
use actionlint_github_actions_expressions::syntax::ComparisonOperator;

use crate::model::{RawValue, RawValueKind, ScalarValue};

/// Whether a matrix value passes the filter that an `include` or `exclude` entry gives for its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatrixFilterResult {
    Matches,
    Differs,
    /// An expression in the value or in the filter decides it when the workflow runs.
    Undecidable,
}

impl MatrixFilterResult {
    fn of_all_parts(results: impl Iterator<Item = Self>) -> Self {
        results.fold(Self::Matches, |combined, result| match (combined, result) {
            (Self::Differs, _) | (_, Self::Differs) => Self::Differs,
            (Self::Undecidable, _) | (_, Self::Undecidable) => Self::Undecidable,
            (Self::Matches, Self::Matches) => Self::Matches,
        })
    }
}

#[derive(Clone, Copy)]
enum FilterTarget<'value> {
    Value(&'value RawValue),
    Missing,
    Undecidable,
}

/// Compares `value` of a matrix key with the `filter` that an `include` or `exclude` entry gives
/// for that key.
///
/// `MatrixFilter` in the runner compares each leaf of the filter with `matrix[path] == literal`.
/// GitHub takes a combination out when an `exclude` entry matches it, and gives it the extra keys
/// of an `include` entry that matches it.
///
/// ```yaml
/// value: [One, two]
/// exclude: [{ value: one }]                 # run 51783770274 started only "two"
/// include: [{ value: one, extra: added }]   # run 51800636628 gave `extra` to "One"
///
/// value: [1, 2]
/// exclude: [{ value: '1' }]                 # run 51783770379 started only 2
/// include: [{ value: '1', extra: added }]   # run 51800636743 gave `extra` to 1
///
/// value: [{ Name: one }, two]
/// exclude: [{ value: { name: one } }]       # run 51783770237 started only "two"
/// include:                                  # run 51800636616 gave `extra` to { Name: one }
///   - { value: { name: one }, extra: added }
///
/// value: [[one, two], [three, four]]
/// exclude: [{ value: [one] }]               # run 51783770300 started only [three, four]
/// include: [{ value: [one], extra: added }] # run 51800636491 gave `extra` to [one, two]
/// ```
///
/// - `MatrixFilter`: [`MatrixBuilder.cs`, line 513][matrix-filter]
/// - the comparison: [`MatrixBuilder.cs`, line 609][matrix-filter-comparison]
///
/// [matrix-filter]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs#L513
/// [matrix-filter-comparison]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs#L609
pub fn compare_matrix_value_with_filter(value: &RawValue, filter: &RawValue) -> MatrixFilterResult {
    compare_with_filter(FilterTarget::Value(value), filter)
}

/// The values of a matrix key, arranged for the comparison of many filters with all of them.
#[derive(Debug)]
pub struct ValuesOfAMatrixKey<'project> {
    values: &'project [RawValue],
    /// The string values without their case, as two strings are compared.
    strings: HashSet<String>,
    /// The number of each scalar value, as values of two types are compared.
    numbers_of_strings: HashSet<u64>,
    numbers_of_other_scalars: HashSet<u64>,
    holds_an_expression: bool,
}

/// Equal numbers have equal bits, and a number that equals none, not even itself, has no bits.
fn bits_of_number(number: f64) -> Option<u64> {
    (!number.is_nan()).then(|| (number + 0.0).to_bits())
}

impl<'project> ValuesOfAMatrixKey<'project> {
    pub fn new(values: &'project [RawValue]) -> Self {
        let mut of_the_key = Self {
            values,
            strings: HashSet::new(),
            numbers_of_strings: HashSet::new(),
            numbers_of_other_scalars: HashSet::new(),
            holds_an_expression: false,
        };
        for value in values {
            match &value.kind {
                RawValueKind::Scalar(scalar) => {
                    let number = bits_of_number(coerce_to_number(&loose_json_scalar(scalar)));
                    if let ScalarValue::String(text) = scalar {
                        of_the_key.strings.insert(ordinal_ignore_case_key(text));
                        of_the_key.numbers_of_strings.extend(number);
                    } else {
                        of_the_key.numbers_of_other_scalars.extend(number);
                    }
                }
                RawValueKind::Sequence(_) | RawValueKind::Mapping(_) => {}
                RawValueKind::SingleExpression(_)
                | RawValueKind::Interpolated(_)
                | RawValueKind::Unavailable => of_the_key.holds_an_expression = true,
            }
        }
        of_the_key
    }

    /// Whether [`compare_matrix_value_with_filter`] finds a value that matches the filter, or one
    /// where an expression decides it.
    pub fn one_may_match(&self, filter: &RawValue) -> bool {
        let RawValueKind::Scalar(literal) = &filter.kind else {
            return self.values.iter().any(|value| {
                compare_matrix_value_with_filter(value, filter) != MatrixFilterResult::Differs
            });
        };
        let has = |numbers: &HashSet<u64>| {
            bits_of_number(coerce_to_number(&loose_json_scalar(literal)))
                .is_some_and(|number| numbers.contains(&number))
        };
        let equals_a_string = match literal {
            ScalarValue::String(text) => self.strings.contains(&ordinal_ignore_case_key(text)),
            ScalarValue::Null | ScalarValue::Boolean(_) | ScalarValue::Number(_) => {
                has(&self.numbers_of_strings)
            }
        };
        self.holds_an_expression || equals_a_string || has(&self.numbers_of_other_scalars)
    }
}

fn compare_with_filter(target: FilterTarget<'_>, filter: &RawValue) -> MatrixFilterResult {
    match &filter.kind {
        RawValueKind::Mapping(entries) => MatrixFilterResult::of_all_parts(entries.iter().map(
            |entry| match entry.literal_key() {
                Some(key) => compare_with_filter(member_by_key(target, key), &entry.value),
                None => MatrixFilterResult::Undecidable,
            },
        )),
        RawValueKind::Sequence(items) => {
            MatrixFilterResult::of_all_parts(items.iter().enumerate().map(|(position, item)| {
                compare_with_filter(member_by_position(target, position), item)
            }))
        }
        RawValueKind::Scalar(literal) => compare_leaf(target, literal),
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => MatrixFilterResult::Undecidable,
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
                entry
                    .literal_key()
                    .is_some_and(|name| equals_ordinal_ignore_case(name, key))
            });
            match found {
                Some(entry) => FilterTarget::Value(&entry.value),
                None if entries.iter().all(|entry| entry.literal_key().is_some()) => {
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

fn compare_leaf(target: FilterTarget<'_>, literal: &ScalarValue) -> MatrixFilterResult {
    let candidate = match target {
        FilterTarget::Missing => RunnerExpressionValue::Null,
        FilterTarget::Value(RawValue {
            kind: RawValueKind::Scalar(scalar),
            ..
        }) => loose_json_scalar(scalar),
        FilterTarget::Value(RawValue {
            kind: RawValueKind::Mapping(_) | RawValueKind::Sequence(_),
            ..
        }) => return MatrixFilterResult::Differs,
        FilterTarget::Value(RawValue {
            kind:
                RawValueKind::SingleExpression(_)
                | RawValueKind::Interpolated(_)
                | RawValueKind::Unavailable,
            ..
        })
        | FilterTarget::Undecidable => return MatrixFilterResult::Undecidable,
    };
    match compare_condition_values(
        ComparisonOperator::Equal,
        &candidate,
        &loose_json_scalar(literal),
    ) {
        ConditionComparison::Decided(true) => MatrixFilterResult::Matches,
        ConditionComparison::Decided(false) | ConditionComparison::IdentityTrackingRequired => {
            MatrixFilterResult::Differs
        }
    }
}

fn loose_json_scalar(scalar: &ScalarValue) -> RunnerExpressionValue {
    match scalar {
        ScalarValue::Null => RunnerExpressionValue::Null,
        ScalarValue::Boolean(boolean) => RunnerExpressionValue::Boolean(*boolean),
        ScalarValue::Number(number) => RunnerExpressionValue::Number(*number),
        ScalarValue::String(text) => RunnerExpressionValue::String(text.clone()),
    }
}
