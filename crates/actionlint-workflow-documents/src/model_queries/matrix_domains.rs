use std::collections::HashSet;

use crate::model::{
    Job, MappingKey, Matrix, MatrixCombination, RawValue, RawValueKind, ScalarValue, Strategy,
    Templated, TemplatedMappingEntry,
};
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
    include: Vec<Combination<'project>>,
    exclude: Vec<Combination<'project>>,
}

fn literal_matrix(matrix: &Matrix) -> Option<LiteralMatrix<'_>> {
    let mut axes: Vec<Axis<'_>> = Vec::new();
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
        axes.push(Axis { name, values });
    }
    let include = literal_combinations(matrix.include.as_ref())?;
    let exclude = literal_combinations(matrix.exclude.as_ref())?;
    let exclusion_problem = exclude.iter().any(|exclusion| {
        exclusion.is_empty()
            || axes.is_empty()
            || exclusion
                .iter()
                .any(|(name, _)| !axes.iter().any(|axis| axis.name == *name))
    });
    if exclusion_problem {
        return None;
    }
    Some(LiteralMatrix {
        axes,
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
    let LiteralMatrix {
        axes,
        include,
        exclude,
    } = literal_matrix_of(job)?;
    let originals = surviving_original_combinations(&axes, &exclude)?;
    Some(combinations_after_includes(originals, &include, &axes))
}

fn combinations_after_includes<'project>(
    originals: Vec<Combination<'project>>,
    include: &[Combination<'project>],
    axes: &[Axis<'project>],
) -> Vec<Combination<'project>> {
    let original_count = originals.len();
    let mut combinations = originals;
    for inclusion in include {
        let mut joined_an_original = false;
        for combination in &mut combinations[..original_count] {
            if !include_matches_original(inclusion, combination, axes) {
                continue;
            }
            for (name, value) in inclusion {
                if names_an_axis(name, axes) {
                    continue;
                }
                match combination.iter_mut().find(|(key, _)| key == name) {
                    Some(entry) => entry.1 = value,
                    None => combination.push((name.clone(), value)),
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
    let LiteralMatrix {
        axes,
        include,
        exclude,
    } = literal_matrix(matrix)?;
    let combinations = surviving_original_combinations(&axes, &exclude)
        .map(|originals| combinations_after_includes(originals, &include, &axes));
    let mut names: Vec<String> = axes.iter().map(|axis| axis.name.clone()).collect();
    for inclusion in &include {
        for (name, _) in inclusion {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
    }
    names.sort();
    let keys = names
        .into_iter()
        .map(|name| key_domain(name, &axes, combinations.as_deref(), &include))
        .collect();
    Some(MatrixDomains::Keys(keys))
}

fn key_domain<'project>(
    name: String,
    axes: &[Axis<'project>],
    combinations: Option<&[Combination<'project>]>,
    include: &[Combination<'project>],
) -> MatrixKeyDomain<'project> {
    let axis = axes.iter().find(|axis| axis.name == name);
    let held_values: Option<Vec<&RawValue>> =
        combinations.map(|combinations| values_of_key(&name, combinations).collect());
    let mut included_values: Vec<&RawValue> = values_of_key(&name, include).collect();
    let mut values = match axis {
        Some(axis) => axis.values.clone(),
        None => MatrixKeyValues::Enumerated(Vec::new()),
    };
    if let Some(held_values) = held_values {
        let held_places: HashSet<*const RawValue> = held_values
            .iter()
            .copied()
            .map(std::ptr::from_ref)
            .collect();
        included_values.retain(|value| held_places.contains(&std::ptr::from_ref(*value)));
        if let MatrixKeyValues::Enumerated(known) = &mut values {
            known.retain(|value| held_values.iter().any(|held| raw_values_equal(held, value)));
        }
    }
    if let MatrixKeyValues::Enumerated(known) = &mut values {
        for value in included_values {
            if !known
                .iter()
                .any(|existing| raw_values_equal(existing, value))
            {
                known.push(value);
            }
        }
    }
    let supplies = |combination: &Combination<'_>| combination.iter().any(|(key, _)| *key == name);
    let may_be_missing = match axis {
        Some(_) => combinations
            .unwrap_or(include)
            .iter()
            .any(|combination| !supplies(combination)),
        None => {
            let every_include_supplies = !include.is_empty() && include.iter().all(supplies);
            let some_include_selects_an_axis = include
                .iter()
                .flatten()
                .any(|(key, _)| names_an_axis(key, axes));
            !every_include_supplies || some_include_selects_an_axis
        }
    };
    MatrixKeyDomain {
        name,
        values,
        presence: if may_be_missing {
            MatrixKeyPresence::MayBeMissing
        } else {
            MatrixKeyPresence::InEveryCombination
        },
    }
}

fn values_of_key<'project>(
    name: &str,
    combinations: &[Combination<'project>],
) -> impl Iterator<Item = &'project RawValue> {
    combinations
        .iter()
        .flatten()
        .filter(move |(key, _)| key == name)
        .map(|(_, value)| *value)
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
    axes: &[Axis<'project>],
    exclude: &[Combination<'project>],
) -> Option<Vec<Combination<'project>>> {
    if axes.is_empty() {
        return Some(Vec::new());
    }
    let mut combinations: Vec<Combination<'project>> = vec![Vec::new()];
    for axis in axes {
        let MatrixKeyValues::Enumerated(values) = &axis.values else {
            return None;
        };
        if values
            .iter()
            .any(|value| !value.holds_only_literal_values())
        {
            return None;
        }
        let mut next = Vec::new();
        for combination in &combinations {
            for value in values {
                if next.len() == COMBINATION_LIMIT {
                    return None;
                }
                let mut extended = combination.clone();
                extended.push((axis.name.clone(), *value));
                next.push(extended);
            }
        }
        combinations = next;
    }
    if exclude
        .iter()
        .flatten()
        .any(|(_, filter)| !filter.holds_only_literal_values())
    {
        return None;
    }
    combinations.retain(|combination| {
        !exclude
            .iter()
            .any(|exclusion| exclusion_matches(combination, exclusion))
    });
    Some(combinations)
}

fn names_an_axis(name: &str, axes: &[Axis<'_>]) -> bool {
    axes.iter().any(|axis| axis.name == name)
}

fn include_matches_original(
    inclusion: &Combination<'_>,
    original: &Combination<'_>,
    axes: &[Axis<'_>],
) -> bool {
    inclusion
        .iter()
        .filter(|(name, _)| names_an_axis(name, axes))
        .all(|(name, filter)| combination_matches_filter(original, name, filter))
}

fn exclusion_matches(combination: &Combination<'_>, exclusion: &Combination<'_>) -> bool {
    exclusion
        .iter()
        .all(|(name, filter)| combination_matches_filter(combination, name, filter))
}

fn combination_matches_filter(
    combination: &Combination<'_>,
    name: &str,
    filter: &RawValue,
) -> bool {
    combination.iter().any(|(key, value)| {
        key == name
            && compare_matrix_value_with_filter(value, filter) == MatrixFilterResult::Matches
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
