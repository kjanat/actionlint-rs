use actionlint_github_actions_expressions::runner_values::{
    ConditionComparison, RunnerExpressionValue, compare_condition_values,
    equals_ordinal_ignore_case, parse_runner_number,
};
use actionlint_github_actions_expressions::syntax::ComparisonOperator;

use crate::model::{RawValue, RawValueKind, ScalarValue};

#[derive(Clone, Copy)]
enum FilterTarget<'value> {
    Value(&'value RawValue),
    Missing,
    Undecidable,
}

/// Whether an `exclude` entry that gives `filter` for a matrix key takes `value` of that key out.
/// A part of the value or of the filter that holds an expression counts as a match.
///
/// `MatrixFilter` in the runner compares each leaf of the filter with `matrix[path] == literal`,
/// and GitHub started the jobs that this comparison keeps.
///
/// ```yaml
/// value: [One, two]                       # run 51783770274 started only "two"
/// exclude: [{ value: one }]
///
/// value: [1, 2]                           # run 51783770379 started only 2
/// exclude: [{ value: '1' }]
///
/// value: [{ Name: one }, two]             # run 51783770237 started only "two"
/// exclude: [{ value: { name: one } }]
///
/// value: [[one, two], [three, four]]      # run 51783770300 started only [three, four]
/// exclude: [{ value: [one] }]
/// ```
///
/// - `MatrixFilter`: [`MatrixBuilder.cs`, line 513][matrix-filter]
/// - the comparison: [`MatrixBuilder.cs`, line 609][matrix-filter-comparison]
///
/// [matrix-filter]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs#L513
/// [matrix-filter-comparison]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs#L609
pub fn matrix_value_matches_exclude_filter(value: &RawValue, filter: &RawValue) -> bool {
    matches_filter(FilterTarget::Value(value), filter)
}

fn matches_filter(target: FilterTarget<'_>, filter: &RawValue) -> bool {
    match &filter.kind {
        RawValueKind::Mapping(entries) => entries.iter().all(|entry| match entry.literal_key() {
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

fn leaf_equals(target: FilterTarget<'_>, literal: &ScalarValue) -> bool {
    let candidate = match target {
        FilterTarget::Missing => RunnerExpressionValue::Null,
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

fn loose_json_scalar(scalar: &ScalarValue) -> RunnerExpressionValue {
    match scalar {
        ScalarValue::Null => RunnerExpressionValue::Null,
        ScalarValue::Boolean(boolean) => RunnerExpressionValue::Boolean(*boolean),
        ScalarValue::Number(number) => RunnerExpressionValue::Number(*number),
        ScalarValue::String(text) => RunnerExpressionValue::String(text.clone()),
    }
}
