use std::ops::Range;

use crate::scripts::RunnerFile;
use crate::scripts::ScriptReaderLanguage;
use crate::scripts::WrittenRecords;
use crate::scripts::WrittenRecordsCompleteness;
use crate::scripts::read_script;
use crate::scripts::records_written_to;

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

const PROBE_SUFFIX: &str = "__actionlint_probe";

fn names_of(records: &WrittenRecords) -> Vec<&str> {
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

fn established_name_range(
    script: &str,
    language: ScriptReaderLanguage,
    file: RunnerFile,
    records: &WrittenRecords,
    index: usize,
    window: Range<usize>,
) -> Option<Range<usize>> {
    let name = &records.records.get(index)?.name;
    if name.is_empty() {
        return None;
    }
    let probe = format!("{name}{PROBE_SUFFIX}");
    let mut expected = names_of(records);
    expected[index] = &probe;
    let established: Vec<Range<usize>> = candidate_places(script, window, name)
        .into_iter()
        .filter(|range| {
            let probed = format!("{}{probe}{}", &script[..range.start], &script[range.end..]);
            let reread =
                records_written_to(file, &read_script(&probed, language).runner_file_writes);
            reread.completeness == records.completeness && names_of(&reread) == expected
        })
        .collect();
    match established.as_slice() {
        [range] => Some(range.clone()),
        _ => None,
    }
}

pub(crate) fn script_records(
    script: &str,
    language: ScriptReaderLanguage,
    file: RunnerFile,
) -> ScriptRecords {
    let writes = read_script(script, language).runner_file_writes;
    let records = records_written_to(file, &writes);
    let every_write_is_known =
        records.completeness == WrittenRecordsCompleteness::EveryWriteIsKnown;
    let found = records
        .records
        .iter()
        .enumerate()
        .filter_map(|(index, record)| {
            let write = writes.get(record.starting_write)?;
            let window_start = record
                .starting_write
                .checked_sub(1)
                .and_then(|earlier| writes.get(earlier))
                .map_or(0, |earlier| earlier.destination_byte_range.end);
            let window_end = writes
                .get(record.starting_write + 1)
                .map_or(script.len(), |later| later.destination_byte_range.start);
            Some(ScriptRecord {
                name: record.name.clone(),
                destination: write.destination_byte_range.clone(),
                name_range: established_name_range(
                    script,
                    language,
                    file,
                    &records,
                    index,
                    window_start..window_end.max(window_start),
                ),
            })
        })
        .collect();
    ScriptRecords {
        records: found,
        every_write_is_known,
    }
}
