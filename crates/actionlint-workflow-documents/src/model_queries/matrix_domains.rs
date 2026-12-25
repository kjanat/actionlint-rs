use std::collections::{HashMap, HashSet};

use crate::model::{
    Job, MappingKey, Matrix, MatrixCombination, RawValue, RawValueKind, ScalarValue, Strategy,
    Templated, TemplatedMappingEntry,
};
use crate::model_queries::distinct_raw_values::DistinctRawValues;
use crate::model_queries::matrix_exclude_filter::matrix_value_matches_exclude_filter;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IncludeMerge {
    IntoAnOriginalCombination,
    AsAnAddedCombination,
}

/// The domains follow `Resolution.Reachable` in the Go implementation.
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

impl LiteralMatrix<'_> {
    fn has_axis(&self, name: &str) -> bool {
        self.positions_of_axes.contains_key(name)
    }

    /// The values of an original combination for each axis with this name.
    fn values_of_axis<'combination, 'project>(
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

/// The combinations follow `Resolution.combinations` in the Go implementation: an `include` entry
/// joins every original combination whose original values it keeps, and becomes a combination of
/// its own when it joins none.
///
/// - [`resolution.go`, line 370][combinations]
///
/// [combinations]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/workflows/matrix/resolution.go#L370
pub fn matrix_combinations_of(job: &Job) -> Option<Vec<Vec<(String, &RawValue)>>> {
    let matrix = literal_matrix_of(job)?;
    let mut combinations = surviving_original_combinations(&matrix)?;
    let original_count = combinations.len();
    let mut positions_of_added_keys: Vec<HashMap<&str, usize>> =
        vec![HashMap::new(); original_count];
    for inclusion in &matrix.include {
        let mut joined_an_original = false;
        for (combination, added_keys) in combinations.iter_mut().zip(&mut positions_of_added_keys) {
            let changes_an_original_value = inclusion.iter().any(|(name, value)| {
                matrix
                    .values_of_axis(combination, name)
                    .any(|held| !raw_values_equal(held, value))
            });
            if changes_an_original_value {
                continue;
            }
            for (name, value) in inclusion {
                let known = matrix
                    .positions_of_axes
                    .get(name)
                    .and_then(|positions| positions.first())
                    .or_else(|| added_keys.get(name.as_str()));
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
    Some(combinations)
}

fn literal_matrix_domains(matrix: &Matrix) -> Option<MatrixDomains<'_>> {
    let matrix = literal_matrix(matrix)?;
    let originals = surviving_original_combinations(&matrix);
    let include = IncludedKeys::of(&matrix, originals.as_deref());
    let mut names: Vec<&str> = matrix.axes.iter().map(|axis| axis.name.as_str()).collect();
    let mut known_names: HashSet<&str> = names.iter().copied().collect();
    for (name, _) in matrix.include.iter().flatten() {
        if known_names.insert(name) {
            names.push(name);
        }
    }
    names.sort_unstable();
    let keys = names
        .into_iter()
        .map(|name| key_domain(name, &matrix, originals.as_deref(), &include))
        .collect();
    Some(MatrixDomains::Keys(keys))
}

/// What the `include` entries of a matrix give to each key.
struct IncludedKeys<'matrix, 'project> {
    by_name: HashMap<&'matrix str, IncludedKey<'project>>,
    entry_count: usize,
    /// The entries that become a combination of their own.
    added_entry_count: usize,
    some_entry_selects_an_axis: bool,
}

#[derive(Default)]
struct IncludedKey<'project> {
    values: Vec<&'project RawValue>,
    supplying_entry_count: usize,
    supplying_added_entry_count: usize,
}

impl<'matrix, 'project> IncludedKeys<'matrix, 'project> {
    fn of(
        matrix: &'matrix LiteralMatrix<'project>,
        originals: Option<&[Combination<'project>]>,
    ) -> Self {
        let mut keys = Self {
            by_name: HashMap::new(),
            entry_count: matrix.include.len(),
            added_entry_count: 0,
            some_entry_selects_an_axis: false,
        };
        for inclusion in &matrix.include {
            let is_added =
                include_merge(inclusion, matrix, originals) == IncludeMerge::AsAnAddedCombination;
            keys.added_entry_count += usize::from(is_added);
            let mut names_of_the_entry = HashSet::new();
            for (name, value) in inclusion {
                keys.some_entry_selects_an_axis |= matrix.has_axis(name);
                let key = keys.by_name.entry(name).or_default();
                key.values.push(value);
                if names_of_the_entry.insert(name) {
                    key.supplying_entry_count += 1;
                    key.supplying_added_entry_count += usize::from(is_added);
                }
            }
        }
        keys
    }
}

fn key_domain<'project>(
    name: &str,
    matrix: &LiteralMatrix<'project>,
    originals: Option<&[Combination<'project>]>,
    include: &IncludedKeys<'_, 'project>,
) -> MatrixKeyDomain<'project> {
    let axis = matrix
        .positions_of_axes
        .get(name)
        .and_then(|positions| matrix.axes.get(*positions.first()?));
    let included = include.by_name.get(name);
    let included_values = || {
        included
            .into_iter()
            .flat_map(|key| key.values.iter().copied())
    };
    let mut values = match axis {
        Some(axis) => axis.values.clone(),
        None => MatrixKeyValues::Enumerated(Vec::new()),
    };
    if let (Some(originals), MatrixKeyValues::Enumerated(known)) = (originals, &mut values) {
        let mut in_some_combination = DistinctRawValues::default();
        for value in originals
            .iter()
            .flat_map(|original| matrix.values_of_axis(original, name))
            .chain(included_values())
        {
            in_some_combination.add(value);
        }
        known.retain(|value| in_some_combination.contains(value));
    }
    if let MatrixKeyValues::Enumerated(known) = &mut values {
        let mut distinct = DistinctRawValues::default();
        for value in known.iter().copied() {
            distinct.add(value);
        }
        known.extend(included_values().filter(|value| distinct.add(value)));
    }
    let may_be_missing = match axis {
        Some(_) => {
            let supplying = included.map_or(0, |key| key.supplying_added_entry_count);
            include.added_entry_count > supplying
        }
        None => {
            let supplying = included.map_or(0, |key| key.supplying_entry_count);
            let every_include_supplies =
                include.entry_count > 0 && supplying == include.entry_count;
            !every_include_supplies || include.some_entry_selects_an_axis
        }
    };
    MatrixKeyDomain {
        name: name.to_owned(),
        values,
        presence: if may_be_missing {
            MatrixKeyPresence::MayBeMissing
        } else {
            MatrixKeyPresence::InEveryCombination
        },
    }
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

fn include_merge(
    inclusion: &Combination<'_>,
    matrix: &LiteralMatrix<'_>,
    originals: Option<&[Combination<'_>]>,
) -> IncludeMerge {
    let Some(originals) = originals else {
        return IncludeMerge::AsAnAddedCombination;
    };
    let matches_original = originals.iter().any(|original| {
        inclusion
            .iter()
            .filter(|(name, _)| matrix.has_axis(name))
            .all(|(name, wanted)| {
                matrix
                    .values_of_axis(original, name)
                    .any(|value| raw_values_equal(value, wanted))
            })
    });
    if matches_original {
        IncludeMerge::IntoAnOriginalCombination
    } else {
        IncludeMerge::AsAnAddedCombination
    }
}

fn exclusion_matches(
    matrix: &LiteralMatrix<'_>,
    combination: &Combination<'_>,
    exclusion: &Combination<'_>,
) -> bool {
    exclusion.iter().all(|(name, filter)| {
        matrix
            .values_of_axis(combination, name)
            .any(|value| matrix_value_matches_exclude_filter(value, filter))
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
