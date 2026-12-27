use std::collections::HashMap;

use actionlint_actions_expressions::runner_values::ConditionComparison;
use actionlint_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_actions_expressions::runner_values::coerce_to_number;
use actionlint_actions_expressions::runner_values::compare_condition_values;
use actionlint_actions_expressions::runner_values::equals_ordinal_ignore_case;
use actionlint_actions_expressions::runner_values::ordinal_ignore_case_key;
use actionlint_actions_expressions::runner_values::parse_runner_number;
use actionlint_actions_expressions::syntax::ComparisonOperator;

use crate::model::RawValue;
use crate::model::RawValueKind;
use crate::model::ScalarValue;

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
    scalars_at_leaves: HashMap<Vec<StepToALeaf>, ScalarsAtALeaf>,
}

/// One step of the way from a filter to one of its literal scalars.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum StepToALeaf {
    Key(String),
    Position(usize),
}

/// The positions of the values that hold each scalar at the leaf of a filter.
#[derive(Debug, Default)]
struct ScalarsAtALeaf {
    /// The strings without their case, as two strings are compared.
    strings_by_text: HashMap<String, Vec<usize>>,
    /// The number of each scalar, as values of two types are compared.
    strings_by_number: HashMap<u64, Vec<usize>>,
    others_by_number: HashMap<u64, Vec<usize>>,
    decided_by_an_expression: Vec<usize>,
}

/// Equal numbers have equal bits, and a number that equals none, not even itself, has no bits.
fn bits_of_number(number: f64) -> Option<u64> {
    (!number.is_nan()).then(|| (number + 0.0).to_bits())
}

fn number_of(scalar: &ScalarValue) -> Option<u64> {
    bits_of_number(coerce_to_number(&loose_json_scalar(scalar)))
}

fn positions_with_number(
    positions: &HashMap<u64, Vec<usize>>,
    number: Option<u64>,
) -> Option<&[usize]> {
    positions.get(&number?).map(Vec::as_slice)
}

impl ScalarsAtALeaf {
    fn of(values: &[RawValue], leaf: &[StepToALeaf]) -> Self {
        let mut scalars = Self::default();
        for (position, value) in values.iter().enumerate() {
            let target = leaf
                .iter()
                .fold(FilterTarget::Value(value), |target, step| match step {
                    StepToALeaf::Key(key) => member_by_key(target, key),
                    StepToALeaf::Position(position) => member_by_position(target, *position),
                });
            let scalar = match target {
                FilterTarget::Missing => &ScalarValue::Null,
                FilterTarget::Undecidable => {
                    scalars.decided_by_an_expression.push(position);
                    continue;
                }
                FilterTarget::Value(value) => match &value.kind {
                    RawValueKind::Scalar(scalar) => scalar,
                    RawValueKind::Sequence(_) | RawValueKind::Mapping(_) => continue,
                    RawValueKind::SingleExpression(_)
                    | RawValueKind::Interpolated(_)
                    | RawValueKind::Unavailable => {
                        scalars.decided_by_an_expression.push(position);
                        continue;
                    }
                },
            };
            let by_number = if let ScalarValue::String(text) = scalar {
                scalars
                    .strings_by_text
                    .entry(ordinal_ignore_case_key(text))
                    .or_default()
                    .push(position);
                &mut scalars.strings_by_number
            } else {
                &mut scalars.others_by_number
            };
            if let Some(number) = number_of(scalar) {
                by_number.entry(number).or_default().push(position);
            }
        }
        scalars
    }

    /// The positions of the values where the leaf equals `literal` or an expression decides it.
    fn that_may_equal(&self, literal: &ScalarValue) -> [&[usize]; 3] {
        let number = number_of(literal);
        let equal_strings = match literal {
            ScalarValue::String(text) => self
                .strings_by_text
                .get(&ordinal_ignore_case_key(text))
                .map(Vec::as_slice),
            ScalarValue::Null | ScalarValue::Boolean(_) | ScalarValue::Number(_) => {
                positions_with_number(&self.strings_by_number, number)
            }
        };
        [
            &self.decided_by_an_expression,
            equal_strings.unwrap_or_default(),
            positions_with_number(&self.others_by_number, number).unwrap_or_default(),
        ]
    }
}

fn literal_leaves<'filter>(
    filter: &'filter RawValue,
    way: &mut Vec<StepToALeaf>,
    leaves: &mut Vec<(Vec<StepToALeaf>, &'filter ScalarValue)>,
) {
    match &filter.kind {
        RawValueKind::Scalar(literal) => leaves.push((way.clone(), literal)),
        RawValueKind::Mapping(entries) => {
            for entry in entries {
                if let Some(key) = entry.literal_key() {
                    way.push(StepToALeaf::Key(key.to_owned()));
                    literal_leaves(&entry.value, way, leaves);
                    way.pop();
                }
            }
        }
        RawValueKind::Sequence(items) => {
            for (position, item) in items.iter().enumerate() {
                way.push(StepToALeaf::Position(position));
                literal_leaves(item, way, leaves);
                way.pop();
            }
        }
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => {}
    }
}

impl<'project> ValuesOfAMatrixKey<'project> {
    pub fn new(values: &'project [RawValue]) -> Self {
        Self {
            values,
            scalars_at_leaves: HashMap::new(),
        }
    }

    /// Whether [`compare_matrix_value_with_filter`] finds a value that matches the filter, or one
    /// where an expression decides it.
    pub fn one_may_match(&mut self, filter: &RawValue) -> bool {
        let mut comparisons = 0;
        self.one_may_match_counting_comparisons(filter, &mut comparisons)
    }

    /// Only the values that may equal one leaf of the filter are compared with all of it. The leaf
    /// that the fewest values may equal is the one.
    fn one_may_match_counting_comparisons(
        &mut self,
        filter: &RawValue,
        comparisons: &mut usize,
    ) -> bool {
        let mut may_match = |value: &RawValue| {
            *comparisons += 1;
            compare_matrix_value_with_filter(value, filter) != MatrixFilterResult::Differs
        };
        let mut leaves = Vec::new();
        literal_leaves(filter, &mut Vec::new(), &mut leaves);
        for (leaf, _) in &leaves {
            if !self.scalars_at_leaves.contains_key(leaf) {
                self.scalars_at_leaves
                    .insert(leaf.clone(), ScalarsAtALeaf::of(self.values, leaf));
            }
        }
        let fewest = leaves
            .iter()
            .filter_map(|(leaf, literal)| {
                Some(self.scalars_at_leaves.get(leaf)?.that_may_equal(literal))
            })
            .min_by_key(|positions| positions.iter().map(|part| part.len()).sum::<usize>());
        match fewest {
            Some(positions) => positions
                .into_iter()
                .flatten()
                .filter_map(|position| self.values.get(*position))
                .any(may_match),
            None => self.values.iter().any(&mut may_match),
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MappingKey;
    use crate::model::RawMappingEntry;
    use crate::model::Spanned;
    use actionlint_diagnostics::source_text::ByteOffset;
    use actionlint_diagnostics::source_text::Span;

    fn raw(kind: RawValueKind) -> RawValue {
        RawValue {
            kind,
            span: Span::empty_at(ByteOffset::new(0)),
        }
    }

    fn text(text: String) -> RawValue {
        raw(RawValueKind::Scalar(ScalarValue::String(text)))
    }

    fn named_system(name: String) -> RawValue {
        let entry = |key: &str, value| RawMappingEntry {
            key: MappingKey::Literal(Spanned {
                value: key.to_owned(),
                span: Span::empty_at(ByteOffset::new(0)),
                text_span: None,
            }),
            value,
        };
        raw(RawValueKind::Mapping(vec![
            entry("system", text("linux".to_owned())),
            entry("name", text(name)),
        ]))
    }

    #[test]
    fn a_filter_is_compared_with_as_many_of_many_values_as_of_few() {
        let comparisons = [10, 1000].map(|count| {
            let texts: Vec<RawValue> = (0..count)
                .map(|number| text(format!("v{number}")))
                .collect();
            let mappings: Vec<RawValue> = (0..count)
                .map(|number| named_system(format!("v{number}")))
                .collect();
            let count_comparisons = |values: &[RawValue], filter: RawValue| {
                let mut comparisons = 0;
                let may_match = ValuesOfAMatrixKey::new(values)
                    .one_may_match_counting_comparisons(&filter, &mut comparisons);
                (may_match, comparisons)
            };
            [
                count_comparisons(&texts, text("V9".to_owned())),
                count_comparisons(&texts, text("w9".to_owned())),
                count_comparisons(&mappings, named_system("V9".to_owned())),
                count_comparisons(&mappings, named_system("w9".to_owned())),
            ]
        });
        similar_asserts::assert_eq!(
            actual: comparisons,
            expected: [[(true, 1), (false, 0), (true, 1), (false, 0)]; 2]
        );
    }
}
