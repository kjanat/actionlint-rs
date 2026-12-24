use crate::model::{
    Job, MappingKey, Matrix, MatrixCombination, RawValue, RawValueKind, ScalarValue, Strategy,
    Templated, TemplatedMappingEntry,
};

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

/// The combinations follow `Resolution.combinations` in the Go implementation: an `include` entry
/// joins every original combination whose original values it keeps, and becomes a combination of
/// its own when it joins none.
///
/// - [`resolution.go`, line 370][combinations]
///
/// [combinations]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/workflows/matrix/resolution.go#L370
pub fn matrix_combinations_of(job: &Job) -> Option<Vec<Vec<(String, &RawValue)>>> {
    let LiteralMatrix {
        axes,
        include,
        exclude,
    } = literal_matrix_of(job)?;
    let mut combinations = surviving_original_combinations(&axes, &exclude)?;
    let original_count = combinations.len();
    for inclusion in include {
        let mut joined_an_original = false;
        for combination in &mut combinations[..original_count] {
            let changes_an_original_value = inclusion.iter().any(|(name, value)| {
                axes.iter().any(|axis| axis.name == *name)
                    && combination
                        .iter()
                        .any(|(key, held)| key == name && !raw_values_equal(held, value))
            });
            if changes_an_original_value {
                continue;
            }
            for (name, value) in &inclusion {
                match combination.iter_mut().find(|(key, _)| key == name) {
                    Some(entry) => entry.1 = value,
                    None => combination.push((name.clone(), value)),
                }
            }
            joined_an_original = true;
        }
        if !joined_an_original {
            combinations.push(inclusion);
        }
    }
    Some(combinations)
}

fn literal_matrix_domains(matrix: &Matrix) -> Option<MatrixDomains<'_>> {
    let LiteralMatrix {
        axes,
        include,
        exclude,
    } = literal_matrix(matrix)?;
    let originals = surviving_original_combinations(&axes, &exclude);
    let merges: Vec<IncludeMerge> = include
        .iter()
        .map(|inclusion| include_merge(inclusion, &axes, originals.as_deref()))
        .collect();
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
        .map(|name| key_domain(name, &axes, originals.as_deref(), &include, &merges))
        .collect();
    Some(MatrixDomains::Keys(keys))
}

fn key_domain<'project>(
    name: String,
    axes: &[Axis<'project>],
    originals: Option<&[Combination<'project>]>,
    include: &[Combination<'project>],
    merges: &[IncludeMerge],
) -> MatrixKeyDomain<'project> {
    let axis = axes.iter().find(|axis| axis.name == name);
    let mut values = match axis {
        Some(axis) => axis.values.clone(),
        None => MatrixKeyValues::Enumerated(Vec::new()),
    };
    if let (Some(originals), MatrixKeyValues::Enumerated(known)) = (originals, &mut values) {
        known.retain(|value| {
            originals
                .iter()
                .flatten()
                .chain(include.iter().flatten())
                .any(|(key, held)| *key == name && raw_values_equal(held, value))
        });
    }
    if let MatrixKeyValues::Enumerated(known) = &mut values {
        for (_, value) in include.iter().flatten().filter(|(key, _)| *key == name) {
            if !known
                .iter()
                .any(|existing| raw_values_equal(existing, value))
            {
                known.push(value);
            }
        }
    }
    let supplies = |inclusion: &Combination<'_>| inclusion.iter().any(|(key, _)| *key == name);
    let may_be_missing = match axis {
        Some(_) => include.iter().zip(merges).any(|(inclusion, merge)| {
            *merge == IncludeMerge::AsAnAddedCombination && !supplies(inclusion)
        }),
        None => {
            let every_include_supplies = !include.is_empty() && include.iter().all(supplies);
            let some_include_selects_an_axis = include
                .iter()
                .flatten()
                .any(|(key, _)| axes.iter().any(|axis| axis.name == *key));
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
        if values.iter().any(|value| !is_known(value)) {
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
        .any(|(_, filter)| !is_known(filter))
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

fn include_merge(
    inclusion: &Combination<'_>,
    axes: &[Axis<'_>],
    originals: Option<&[Combination<'_>]>,
) -> IncludeMerge {
    let Some(originals) = originals else {
        return IncludeMerge::AsAnAddedCombination;
    };
    let matches_original = originals.iter().any(|original| {
        inclusion
            .iter()
            .filter(|(name, _)| axes.iter().any(|axis| axis.name == *name))
            .all(|(name, wanted)| {
                original
                    .iter()
                    .any(|(key, value)| key == name && raw_values_equal(value, wanted))
            })
    });
    if matches_original {
        IncludeMerge::IntoAnOriginalCombination
    } else {
        IncludeMerge::AsAnAddedCombination
    }
}

fn exclusion_matches(combination: &Combination<'_>, exclusion: &Combination<'_>) -> bool {
    exclusion.iter().all(|(name, filter)| {
        combination
            .iter()
            .any(|(key, value)| key == name && value_matches_filter(value, filter))
    })
}

fn value_matches_filter(value: &RawValue, filter: &RawValue) -> bool {
    match (&value.kind, &filter.kind) {
        (RawValueKind::Mapping(entries), RawValueKind::Mapping(filters)) => {
            filters.iter().all(|wanted| {
                let MappingKey::Literal(wanted_key) = &wanted.key else {
                    return false;
                };
                entries.iter().any(|entry| {
                    matches!(&entry.key, MappingKey::Literal(key) if key.value == wanted_key.value)
                        && value_matches_filter(&entry.value, &wanted.value)
                })
            })
        }
        _ => raw_values_equal(value, filter),
    }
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
