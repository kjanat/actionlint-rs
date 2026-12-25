use std::collections::{HashMap, HashSet};

use crate::model::{
    Job, MappingKey, Matrix, MatrixCombination, RawValue, RawValueKind, ScalarValue, Strategy,
    Templated, TemplatedMappingEntry,
};
use crate::model_queries::distinct_raw_values::DistinctRawValues;
use crate::model_queries::matrix_filter::{MatrixFilterResult, compare_matrix_value_with_filter};

const COMBINATION_LIMIT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MatrixKeyPresence {
    InEveryCombination,
    MayBeMissing,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatrixKeyValues<'project> {
    Enumerated(Vec<&'project RawValue>),
    Undetermined,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatrixKeyDomain<'project> {
    pub name: String,
    pub values: MatrixKeyValues<'project>,
    pub presence: MatrixKeyPresence,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatrixDomains<'project> {
    NoMatrix,
    Keys(Vec<MatrixKeyDomain<'project>>),
    Undetermined,
}

struct Axis<'project> {
    name: String,
    values: MatrixKeyValues<'project>,
}

type Combination<'project> = Vec<(String, &'project RawValue)>;

/// Every key of the matrix with the values that it has in the jobs of the matrix.
///
/// ```yaml
/// value: [one, two]
/// include: [{ value: one, extra: first, kept: first }, { value: one, extra: second }]
/// # run 51800636565: `extra` is `second`, and no job holds `first` for it
/// ```
///
/// The domain of a key holds every value that the matrix lists for it when an expression decides
/// the original combinations or when there are more than 256 of them. The presence of a key
/// follows `Resolution.Reachable` in the Go implementation.
///
/// - [`resolution.go`, line 462][reachable]
///
/// [reachable]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/workflows/matrix/resolution.go#L462
pub fn matrix_domains_of(job: &Job) -> MatrixDomains<'_> {
    let Some(strategy) = &job.strategy else {
        return MatrixDomains::NoMatrix;
    };
    let Templated::Literal(strategy) = strategy else {
        return MatrixDomains::Undetermined;
    };
    let Strategy {
        matrix: Some(matrix),
        ..
    } = &strategy.value
    else {
        return MatrixDomains::NoMatrix;
    };
    let Templated::Literal(matrix) = matrix else {
        return MatrixDomains::Undetermined;
    };
    literal_matrix_domains(&matrix.value).unwrap_or(MatrixDomains::Undetermined)
}

struct LiteralMatrix<'project> {
    axes: Vec<Axis<'project>>,
    /// The positions in `axes` of the axes with each name. An original combination holds the value
    /// of each axis at the same position.
    positions_of_axes: HashMap<String, Vec<usize>>,
    include: Vec<Combination<'project>>,
    exclude: Vec<Combination<'project>>,
}

impl<'project> LiteralMatrix<'project> {
    fn first_axis(&self, name: &str) -> Option<&Axis<'project>> {
        self.axes.get(*self.positions_of_axes.get(name)?.first()?)
    }

    fn has_axis(&self, name: &str) -> bool {
        self.positions_of_axes.contains_key(name)
    }

    /// The values of an original combination for each axis with this name.
    fn values_of_axis<'combination>(
        &self,
        combination: &'combination Combination<'project>,
        name: &str,
    ) -> impl Iterator<Item = &'project RawValue> + use<'_, 'combination, 'project> {
        self.positions_of_axes
            .get(name)
            .into_iter()
            .flatten()
            .filter_map(|position| combination.get(*position))
            .map(|(_, value)| *value)
    }
}

fn literal_matrix(matrix: &Matrix) -> Option<LiteralMatrix<'_>> {
    let mut axes: Vec<Axis<'_>> = Vec::new();
    let mut positions_of_axes: HashMap<String, Vec<usize>> = HashMap::new();
    for entry in &matrix.axes {
        let TemplatedMappingEntry::Named { name, value } = entry else {
            return None;
        };
        let name = name.value.to_ascii_lowercase();
        let values = match value {
            Templated::Literal(values) => {
                MatrixKeyValues::Enumerated(values.value.iter().collect())
            }
            Templated::SingleExpression(_) | Templated::Interpolated(_) => {
                MatrixKeyValues::Undetermined
            }
        };
        positions_of_axes
            .entry(name.clone())
            .or_default()
            .push(axes.len());
        axes.push(Axis { name, values });
    }
    let include = literal_combinations(matrix.include.as_ref())?;
    let exclude = literal_combinations(matrix.exclude.as_ref())?;
    let exclusion_problem = exclude.iter().any(|exclusion| {
        exclusion.is_empty()
            || axes.is_empty()
            || exclusion
                .iter()
                .any(|(name, _)| !positions_of_axes.contains_key(name))
    });
    if exclusion_problem {
        return None;
    }
    Some(LiteralMatrix {
        axes,
        positions_of_axes,
        include,
        exclude,
    })
}

fn literal_matrix_of(job: &Job) -> Option<LiteralMatrix<'_>> {
    let Templated::Literal(strategy) = job.strategy.as_ref()? else {
        return None;
    };
    let Templated::Literal(matrix) = strategy.value.matrix.as_ref()? else {
        return None;
    };
    literal_matrix(&matrix.value)
}

/// The combinations that GitHub starts a job for.
///
/// An `include` entry gives its extra keys to every original combination that it matches, and the
/// combination keeps its original values. An entry that matches no original combination becomes a
/// combination of its own, which a later entry leaves alone. An entry whose match depends on an
/// expression stays a combination of its own.
///
/// ```yaml
/// value: [One, two]
/// include: [{ value: one, extra: added }]
/// # run 51800636628: { value: One, extra: added }, { value: two }
///
/// value: [one, two]
/// include: [{ value: one, extra: first, kept: first }, { value: one, extra: second }]
/// # run 51800636565: { value: one, extra: second, kept: first }, { value: two }
///
/// value: [one, two]
/// include: [{ value: three, extra: first }, { value: three, other: second }]
/// # run 51800636607: { value: one }, { value: two }, { value: three, extra: first },
/// #                  { value: three, other: second }
/// ```
///
/// - the extra keys of an entry: [`MatrixBuilder.cs`, lines 312 to 337][include-match]
/// - an entry that matches nothing: [`MatrixBuilder.cs`, lines 353 to 377][include-without-match]
///
/// [include-match]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs#L312-L337
/// [include-without-match]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs#L353-L377
pub fn matrix_combinations_of(job: &Job) -> Option<Vec<Vec<(String, &RawValue)>>> {
    let matrix = literal_matrix_of(job)?;
    let originals = surviving_original_combinations(&matrix)?;
    Some(combinations_after_includes(originals, &matrix))
}

fn combinations_after_includes<'project>(
    originals: Vec<Combination<'project>>,
    matrix: &LiteralMatrix<'project>,
) -> Vec<Combination<'project>> {
    let mut positions_of_added_keys: Vec<HashMap<&str, usize>> =
        vec![HashMap::new(); originals.len()];
    let mut combinations = originals;
    for inclusion in &matrix.include {
        let mut joined_an_original = false;
        for (combination, added_keys) in combinations.iter_mut().zip(&mut positions_of_added_keys) {
            if !include_matches_original(matrix, inclusion, combination) {
                continue;
            }
            for (name, value) in inclusion {
                if matrix.has_axis(name) {
                    continue;
                }
                let known = added_keys.get(name.as_str());
                match known.and_then(|position| combination.get_mut(*position)) {
                    Some(entry) => entry.1 = value,
                    None => {
                        added_keys.insert(name, combination.len());
                        combination.push((name.clone(), value));
                    }
                }
            }
            joined_an_original = true;
        }
        if !joined_an_original {
            combinations.push(inclusion.clone());
        }
    }
    combinations
}

fn literal_matrix_domains(matrix: &Matrix) -> Option<MatrixDomains<'_>> {
    let matrix = literal_matrix(matrix)?;
    let combinations = surviving_original_combinations(&matrix)
        .map(|originals| combinations_after_includes(originals, &matrix));
    let held = combinations.as_deref().map(ValuesByKey::of);
    let included = ValuesByKey::of(&matrix.include);
    let some_include_selects_an_axis = included.by_name.keys().any(|name| matrix.has_axis(name));
    let mut names: Vec<&str> = matrix.axes.iter().map(|axis| axis.name.as_str()).collect();
    names.extend(
        included
            .by_name
            .keys()
            .copied()
            .filter(|name| !matrix.has_axis(name)),
    );
    names.sort_unstable();
    let keys = names
        .into_iter()
        .map(|name| match matrix.first_axis(name) {
            Some(axis) => domain_of_an_axis(axis, held.as_ref(), &included),
            None => {
                domain_of_an_added_key(name, held.as_ref(), &included, some_include_selects_an_axis)
            }
        })
        .collect();
    Some(MatrixDomains::Keys(keys))
}

/// What a list of combinations or `include` entries holds for each key.
struct ValuesByKey<'names, 'project> {
    by_name: HashMap<&'names str, ValuesOfOneKey<'project>>,
    combination_count: usize,
}

#[derive(Default)]
struct ValuesOfOneKey<'project> {
    values: Vec<&'project RawValue>,
    last_combination: Option<usize>,
    count_of_combinations_with_the_key: usize,
}

impl<'names, 'project> ValuesByKey<'names, 'project> {
    fn of(combinations: &'names [Combination<'project>]) -> Self {
        let mut by_name: HashMap<&str, ValuesOfOneKey<'_>> = HashMap::new();
        for (position, combination) in combinations.iter().enumerate() {
            for (name, value) in combination {
                let key = by_name.entry(name).or_default();
                key.values.push(value);
                if key.last_combination.replace(position) != Some(position) {
                    key.count_of_combinations_with_the_key += 1;
                }
            }
        }
        Self {
            by_name,
            combination_count: combinations.len(),
        }
    }

    fn values_of(&self, name: &str) -> &[&'project RawValue] {
        self.by_name
            .get(name)
            .map_or(&[], |key| key.values.as_slice())
    }

    fn every_combination_has(&self, name: &str) -> bool {
        self.by_name
            .get(name)
            .map_or(0, |key| key.count_of_combinations_with_the_key)
            == self.combination_count
    }
}

fn domain_of_an_axis<'project>(
    axis: &Axis<'project>,
    held: Option<&ValuesByKey<'_, 'project>>,
    included: &ValuesByKey<'_, 'project>,
) -> MatrixKeyDomain<'project> {
    let values = match &axis.values {
        MatrixKeyValues::Undetermined => MatrixKeyValues::Undetermined,
        MatrixKeyValues::Enumerated(listed) => {
            let mut distinct_held = DistinctRawValues::default();
            for value in held.iter().flat_map(|held| held.values_of(&axis.name)) {
                distinct_held.add(value);
            }
            let known = listed
                .iter()
                .copied()
                .filter(|value| held.is_none() || distinct_held.contains(value))
                .collect();
            MatrixKeyValues::Enumerated(with_included_values(known, &axis.name, held, included))
        }
    };
    MatrixKeyDomain {
        name: axis.name.clone(),
        values,
        presence: presence(held.unwrap_or(included).every_combination_has(&axis.name)),
    }
}

fn domain_of_an_added_key<'project>(
    name: &str,
    held: Option<&ValuesByKey<'_, 'project>>,
    included: &ValuesByKey<'_, 'project>,
    some_include_selects_an_axis: bool,
) -> MatrixKeyDomain<'project> {
    MatrixKeyDomain {
        name: name.to_owned(),
        values: MatrixKeyValues::Enumerated(with_included_values(Vec::new(), name, held, included)),
        presence: presence(included.every_combination_has(name) && !some_include_selects_an_axis),
    }
}

fn presence(is_in_every_combination: bool) -> MatrixKeyPresence {
    if is_in_every_combination {
        MatrixKeyPresence::InEveryCombination
    } else {
        MatrixKeyPresence::MayBeMissing
    }
}

/// The known values, and after them each other value of an `include` entry that a combination holds.
fn with_included_values<'project>(
    mut known: Vec<&'project RawValue>,
    name: &str,
    held: Option<&ValuesByKey<'_, 'project>>,
    included: &ValuesByKey<'_, 'project>,
) -> Vec<&'project RawValue> {
    let held_places: Option<HashSet<*const RawValue>> = held.map(|held| {
        held.values_of(name)
            .iter()
            .copied()
            .map(std::ptr::from_ref)
            .collect()
    });
    let mut distinct = DistinctRawValues::default();
    for value in &known {
        distinct.add(value);
    }
    known.extend(included.values_of(name).iter().copied().filter(|value| {
        held_places
            .as_ref()
            .is_none_or(|places| places.contains(&std::ptr::from_ref(*value)))
            && distinct.add(value)
    }));
    known
}

fn literal_combinations(
    combinations: Option<&Templated<Vec<Templated<MatrixCombination>>>>,
) -> Option<Vec<Combination<'_>>> {
    let Some(combinations) = combinations else {
        return Some(Vec::new());
    };
    let Templated::Literal(combinations) = combinations else {
        return None;
    };
    combinations
        .value
        .iter()
        .map(|combination| {
            let Templated::Literal(combination) = combination else {
                return None;
            };
            combination
                .value
                .iter()
                .map(|entry| match entry {
                    TemplatedMappingEntry::Named { name, value } => {
                        Some((name.value.to_ascii_lowercase(), value))
                    }
                    TemplatedMappingEntry::ComputedName { .. }
                    | TemplatedMappingEntry::Inserted { .. } => None,
                })
                .collect()
        })
        .collect()
}

fn surviving_original_combinations<'project>(
    matrix: &LiteralMatrix<'project>,
) -> Option<Vec<Combination<'project>>> {
    if matrix.axes.is_empty() {
        return Some(Vec::new());
    }
    let mut combinations: Vec<Combination<'project>> = vec![Vec::new()];
    for axis in &matrix.axes {
        let MatrixKeyValues::Enumerated(values) = &axis.values else {
            return None;
        };
        if values
            .iter()
            .any(|value| !value.holds_only_literal_values())
        {
            return None;
        }
        if combinations.len() * values.len() > COMBINATION_LIMIT {
            return None;
        }
        if let [value] = values.as_slice() {
            for combination in &mut combinations {
                combination.push((axis.name.clone(), *value));
            }
            continue;
        }
        combinations = combinations
            .iter()
            .flat_map(|combination| {
                values.iter().map(|value| {
                    let mut extended = combination.clone();
                    extended.push((axis.name.clone(), *value));
                    extended
                })
            })
            .collect();
    }
    if matrix
        .exclude
        .iter()
        .flatten()
        .any(|(_, filter)| !filter.holds_only_literal_values())
    {
        return None;
    }
    combinations.retain(|combination| {
        !matrix
            .exclude
            .iter()
            .any(|exclusion| exclusion_matches(matrix, combination, exclusion))
    });
    Some(combinations)
}

fn include_matches_original(
    matrix: &LiteralMatrix<'_>,
    inclusion: &Combination<'_>,
    original: &Combination<'_>,
) -> bool {
    inclusion
        .iter()
        .filter(|(name, _)| matrix.has_axis(name))
        .all(|(name, filter)| combination_matches_filter(matrix, original, name, filter))
}

fn exclusion_matches(
    matrix: &LiteralMatrix<'_>,
    combination: &Combination<'_>,
    exclusion: &Combination<'_>,
) -> bool {
    exclusion
        .iter()
        .all(|(name, filter)| combination_matches_filter(matrix, combination, name, filter))
}

fn combination_matches_filter(
    matrix: &LiteralMatrix<'_>,
    combination: &Combination<'_>,
    name: &str,
    filter: &RawValue,
) -> bool {
    matrix.values_of_axis(combination, name).any(|value| {
        compare_matrix_value_with_filter(value, filter) == MatrixFilterResult::Matches
    })
}

pub fn raw_values_equal(left: &RawValue, right: &RawValue) -> bool {
    match (&left.kind, &right.kind) {
        (RawValueKind::Scalar(left), RawValueKind::Scalar(right)) => match (left, right) {
            (ScalarValue::Null, ScalarValue::Null) => true,
            (ScalarValue::Boolean(left), ScalarValue::Boolean(right)) => left == right,
            (ScalarValue::Number(left), ScalarValue::Number(right)) => left == right,
            (ScalarValue::String(left), ScalarValue::String(right)) => left == right,
            _ => false,
        },
        (RawValueKind::Sequence(left), RawValueKind::Sequence(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| raw_values_equal(left, right))
        }
        (RawValueKind::Mapping(left), RawValueKind::Mapping(right)) => {
            left.len() == right.len()
                && left.iter().all(|entry| {
                    let MappingKey::Literal(key) = &entry.key else {
                        return false;
                    };
                    right.iter().any(|other| {
                        matches!(&other.key, MappingKey::Literal(other_key) if other_key.value == key.value)
                            && raw_values_equal(&entry.value, &other.value)
                    })
                })
        }
        _ => false,
    }
}
