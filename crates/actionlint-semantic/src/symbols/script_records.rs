use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use crate::scripts::RunnerFile;
use crate::scripts::RunnerFileLineEnds;
use crate::scripts::RunnerFileRecords;
use crate::scripts::RunnerFileRecordsCompleteness;
use crate::scripts::ScriptReaderLanguage;
use crate::scripts::read_runner_file_records;
use crate::scripts::read_script;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScriptRecord {
    pub(crate) name: String,
    pub(crate) destination: Range<usize>,
    pub(crate) name_range: Option<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScriptRecords {
    pub(crate) records: Vec<ScriptRecord>,
    pub(crate) every_write_is_known: bool,
}

type CandidateCache<'records> = BTreeMap<(usize, usize, &'records str), Rc<Vec<Range<usize>>>>;

const PROBE_SUFFIX: &str = "__actionlint_probe";

fn names_of(records: &RunnerFileRecords) -> Vec<&str> {
    records
        .records
        .iter()
        .map(|record| record.name.as_str())
        .collect()
}

fn is_name_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_' || character == '-'
}

fn candidate_places(script: &str, window: Range<usize>, name: &str) -> Vec<Range<usize>> {
    let Some(text) = script.get(window.clone()) else {
        return Vec::new();
    };
    text.match_indices(name)
        .map(|(start, _)| window.start + start..window.start + start + name.len())
        .filter(|range| {
            let before = script[..range.start].chars().next_back();
            let after = &script[range.end..];
            !before.is_some_and(is_name_character)
                && (after.starts_with('=') || after.starts_with("<<"))
        })
        .collect()
}

fn probe_candidate(
    script: &str,
    language: ScriptReaderLanguage,
    file: RunnerFile,
    line_ends: RunnerFileLineEnds,
    records: &RunnerFileRecords,
    candidate: &Range<usize>,
) -> Option<usize> {
    let name = &script[candidate.clone()];
    let probe = format!("{name}{PROBE_SUFFIX}");
    let probed = format!(
        "{}{probe}{}",
        &script[..candidate.start],
        &script[candidate.end..]
    );
    let reread = read_runner_file_records(
        file,
        &read_script(&probed, language).runner_file_writes,
        line_ends,
    );
    if reread.completeness != records.completeness {
        return None;
    }
    let original = names_of(records);
    let probed_names = names_of(&reread);
    if original.len() != probed_names.len() {
        return None;
    }
    let changed: Vec<usize> = original
        .iter()
        .zip(&probed_names)
        .enumerate()
        .filter(|(_, (before, after))| before != after)
        .map(|(index, _)| index)
        .collect();
    match changed.as_slice() {
        [index] if original[*index] == name && probed_names[*index] == probe => Some(*index),
        _ => None,
    }
}

fn probe_all_candidates(
    script: &str,
    language: ScriptReaderLanguage,
    file: RunnerFile,
    line_ends: RunnerFileLineEnds,
    records: &RunnerFileRecords,
    candidates: &[Range<usize>],
) -> Option<BTreeMap<(usize, usize), Option<usize>>> {
    let mut probed = String::new();
    let mut copied = 0;
    for (number, candidate) in candidates.iter().enumerate() {
        probed.push_str(script.get(copied..candidate.start)?);
        probed.push_str(&format!(
            "{}{PROBE_SUFFIX}{number}_",
            &script[candidate.clone()]
        ));
        copied = candidate.end;
    }
    probed.push_str(script.get(copied..)?);
    let reread = read_runner_file_records(
        file,
        &read_script(&probed, language).runner_file_writes,
        line_ends,
    );
    if reread.completeness != records.completeness || reread.records.len() != records.records.len()
    {
        return None;
    }
    let mut found: BTreeMap<(usize, usize), Option<usize>> = candidates
        .iter()
        .map(|candidate| ((candidate.start, candidate.end), None))
        .collect();
    let mut taken: BTreeMap<usize, usize> = BTreeMap::new();
    for (index, (before, after)) in records.records.iter().zip(&reread.records).enumerate() {
        if before.name == after.name {
            continue;
        }
        let number: usize = after
            .name
            .strip_prefix(before.name.as_str())?
            .strip_prefix(PROBE_SUFFIX)?
            .strip_suffix('_')?
            .parse()
            .ok()?;
        let candidate = candidates.get(number)?;
        if script.get(candidate.clone())? != before.name {
            return None;
        }
        *taken.entry(number).or_default() += 1;
        found.insert((candidate.start, candidate.end), Some(index));
    }
    for (number, count) in taken {
        if count > 1 {
            let candidate = &candidates[number];
            found.insert((candidate.start, candidate.end), None);
        }
    }
    Some(found)
}

pub(crate) fn script_records(
    script: &str,
    language: ScriptReaderLanguage,
    file: RunnerFile,
    line_ends: RunnerFileLineEnds,
) -> ScriptRecords {
    let writes = read_script(script, language).runner_file_writes;
    let records = read_runner_file_records(file, &writes, line_ends);
    let every_write_is_known =
        records.completeness == RunnerFileRecordsCompleteness::EveryWriteIsKnown;
    let mut candidate_cache: CandidateCache<'_> = BTreeMap::new();
    let candidates_of_records: Vec<Rc<Vec<Range<usize>>>> = records
        .records
        .iter()
        .map(|record| {
            if record.name.is_empty() {
                return Rc::default();
            }
            let window_start = record
                .starting_write
                .checked_sub(1)
                .and_then(|earlier| writes.get(earlier))
                .map_or(0, |earlier| earlier.destination_byte_range.end);
            let window_end = writes
                .get(record.starting_write + 1)
                .map_or(script.len(), |later| later.destination_byte_range.start);
            let window = window_start..window_end.max(window_start);
            Rc::clone(
                candidate_cache
                    .entry((window.start, window.end, record.name.as_str()))
                    .or_insert_with(|| Rc::new(candidate_places(script, window, &record.name))),
            )
        })
        .collect();
    let mut candidates: Vec<Range<usize>> = candidate_cache
        .values()
        .flat_map(|candidates| candidates.iter().cloned())
        .collect();
    candidates.sort_by_key(|candidate| (candidate.start, candidate.end));
    candidates.dedup();
    let probed = probe_all_candidates(script, language, file, line_ends, &records, &candidates)
        .unwrap_or_else(|| {
            candidates
                .iter()
                .map(|candidate| {
                    (
                        (candidate.start, candidate.end),
                        probe_candidate(script, language, file, line_ends, &records, candidate),
                    )
                })
                .collect()
        });
    let found = records
        .records
        .iter()
        .zip(&candidates_of_records)
        .enumerate()
        .filter_map(|(index, (record, candidates))| {
            let write = writes.get(record.starting_write)?;
            let established: Vec<&Range<usize>> = candidates
                .iter()
                .filter(|candidate| {
                    probed.get(&(candidate.start, candidate.end)) == Some(&Some(index))
                })
                .collect();
            Some(ScriptRecord {
                name: record.name.clone(),
                destination: write.destination_byte_range.clone(),
                name_range: match established.as_slice() {
                    [range] => Some((*range).clone()),
                    _ => None,
                },
            })
        })
        .collect();
    ScriptRecords {
        records: found,
        every_write_is_known,
    }
}
