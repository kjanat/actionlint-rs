use crate::scripts::RunnerFile;
use crate::scripts::RunnerFileLineEnds;
use crate::scripts::ScriptReading;
use crate::scripts::parse_runner_file_writes;
use crate::scripts::variables::ParsedShellScript;
use crate::scripts::variables::byte_range;
use std::collections::HashMap;
use std::collections::HashSet;

/// An explicit exit still leaves the runner a file to process. A name is guaranteed only
/// if every path to either kind of exit visits a command that writes it.
pub(super) fn analyze(script: &ParsedShellScript, reading: &mut ScriptReading, errexit: bool) {
    let flow = super::errexit::analyze(script, errexit);
    reading.successful_status_reads = Some(flow.reads);
    if !reading
        .runner_file_writes
        .iter()
        .any(|write| write.file == RunnerFile::Environment)
    {
        return;
    }
    let flow_exits = flow.failure_exits;
    let analysis = script.model.analysis();
    let graph = analysis.cfg();
    let mut exits: HashSet<_> = graph
        .natural_exits()
        .iter()
        .chain(graph.script_terminators())
        .copied()
        .collect();
    let mut commands = Vec::new();
    for block in graph.blocks() {
        for span in &block.commands {
            let range = byte_range(*span);
            let flow = script
                .model
                .flow_context_at(span)
                .copied()
                .unwrap_or_default();
            if flow.in_function {
                continue;
            }
            if flow_exits.range(range.clone()).next().is_some()
                && !flow.exit_status_checked
                && let Some(command) = script
                    .commands
                    .iter()
                    .find(|c| range.contains(&c.byte_range.start))
                && let Some(word) = command.words.first()
                && !matches!(
                    word.static_text.as_deref(),
                    Some("echo" | "printf" | "true" | ":" | "set" | "export")
                )
            {
                exits.insert(block.id);
            }
            commands.push((range, block.id));
        }
    }
    let mut by_name = HashMap::<String, HashSet<_>>::new();
    let records = parse_runner_file_writes(
        RunnerFile::Environment,
        &reading.runner_file_writes,
        RunnerFileLineEnds::EitherRunner,
    );
    for record in records.records {
        let write = &reading.runner_file_writes[record.starting_write];
        let offset = record
            .name_in_script
            .as_ref()
            .map_or(write.destination_byte_range.start, |range| range.start);
        if let Some((_, block)) = commands
            .iter()
            .filter(|(range, _)| range.contains(&offset))
            .min_by_key(|(range, _)| range.len())
        {
            by_name.entry(record.name).or_default().insert(*block);
        } else if !write.conditional {
            reading.definite_environment_names.insert(record.name);
        }
    }
    for (name, blocks) in by_name {
        let mut todo = vec![graph.entry()];
        let mut visited = HashSet::new();
        let mut definite = true;
        while let Some(id) = todo.pop() {
            if blocks.contains(&id) || !visited.insert(id) {
                continue;
            }
            if exits.contains(&id) {
                definite = false;
                break;
            }
            todo.extend(
                graph
                    .successors(id)
                    .iter()
                    .filter(|(_, edge)| !matches!(edge, shuck_semantic::EdgeKind::NestedRegion))
                    .map(|(next, _)| *next),
            );
        }
        if definite {
            reading.definite_environment_names.insert(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::scripts::ScriptReaderLanguage;
    use crate::shells::ShellDialect;
    #[test]
    fn environment_on_all_shell_paths() {
        for (text, errexit, always) in [
            (
                "if check; then echo VERSION=one >> $GITHUB_ENV; fi",
                true,
                false,
            ),
            (
                "if check; then echo VERSION=one >> $GITHUB_ENV; else echo VERSION=two >> $GITHUB_ENV; fi",
                true,
                true,
            ),
            (
                "check || exit 1; echo VERSION=one >> $GITHUB_ENV",
                false,
                false,
            ),
            ("check; echo VERSION=one >> $GITHUB_ENV", true, false),
            ("check; echo VERSION=one >> $GITHUB_ENV", false, true),
            ("set +e; check; echo VERSION=one >> $GITHUB_ENV", true, true),
            (
                "set -e; check; echo VERSION=one >> $GITHUB_ENV",
                false,
                false,
            ),
            ("echo VERSION=one >> $GITHUB_ENV; exit 1", true, true),
            (
                "file=\"$GITHUB_ENV\"; echo VERSION=one >> \"$file\"",
                false,
                true,
            ),
        ] {
            let reading = super::super::read_with_shell_options(
                text,
                ScriptReaderLanguage::PosixShell(ShellDialect::Bash),
                errexit,
            );
            assert!(!reading.runner_file_writes.is_empty(), "{text}");
            similar_asserts::assert_eq!(
                actual: reading.definite_environment_names.contains("VERSION"),
                expected: always,
                "{text} {reading:?}"
            );
        }
    }
}
