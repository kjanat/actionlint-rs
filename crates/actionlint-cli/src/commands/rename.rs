use std::path::Path;
use std::path::PathBuf;

use actionlint::editor_features::document_snapshot::DocumentSnapshot;
use actionlint::editor_features::document_snapshot::TextChangedAfterTheSnapshot;
use actionlint::editor_features::rename::Rename;
use actionlint::editor_features::rename::rename_at;
use actionlint_diagnostics::serialized_findings::SerializedFix;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::LineColumn;
use actionlint_project_loading::host_ports::FileSystem;
use actionlint_project_loading::native::native_file_system::NativeFileSystem;
use fujo::Arg;
use fujo::CliError;
use fujo::Command;
use fujo::Required;
use fujo::arg;

use crate::fixed_file_replacement::FixedFile;
use crate::fixed_file_replacement::commit_replacements;
use crate::fixed_file_replacement::stage_replacements;
use crate::operational_failure::operational_failure;
use crate::operational_failure::with_help;

const RENAME_COLUMN_UNIT: ColumnUnit = ColumnUnit::UnicodeScalarValues;

fujo::inputs! {
    pub struct RenameInputs => RenameValues {
        place: Arg<String, Required>,
        new_name: Arg<String, Required>,
    }
}

#[derive(Debug, PartialEq, Eq)]
struct PlaceInAFile {
    path: PathBuf,
    position: LineColumn,
}

impl PlaceInAFile {
    fn parse(text: &str) -> Option<Self> {
        let (rest, column) = text.rsplit_once(':')?;
        let (path, line) = rest.rsplit_once(':')?;
        (!path.is_empty()).then_some(Self {
            path: PathBuf::from(path),
            position: LineColumn {
                one_based_line: line.parse().ok()?,
                one_based_column: column.parse().ok()?,
            },
        })
    }
}

fn snapshot_of(path: &Path) -> Result<DocumentSnapshot, CliError> {
    let failure = |error: String| operational_failure("RENAME_FAILED", error);
    let name = path.to_string_lossy();
    if path.is_dir() {
        return Err(failure(format!("{name} is a directory")));
    }
    let text = NativeFileSystem
        .read_text_file(path)
        .map_err(|error| failure(error.to_string()))?;
    let absolute =
        std::path::absolute(path).map_err(|error| failure(format!("{name}: {error}")))?;
    DocumentSnapshot::new(&name, &absolute, &text)
        .map_err(|error| failure(format!("{name}: {error}")))
}

fn rename_in(
    snapshot: &DocumentSnapshot,
    position: LineColumn,
    new_name: &str,
) -> Result<Rename, CliError> {
    let nothing_there = || {
        operational_failure(
            "NOTHING_TO_RENAME",
            format!(
                "nothing to rename in {}, line {}, column {}",
                snapshot.source().name(),
                position.one_based_line,
                position.one_based_column
            ),
        )
        .suggest("give the line and column of an environment variable or a job ID")
    };
    let cursor = snapshot
        .source()
        .offset_at(position, RENAME_COLUMN_UNIT)
        .ok_or_else(nothing_there)?;
    rename_at(snapshot, cursor, new_name)
        .map_err(|refusal| {
            with_help(
                operational_failure("RENAME_REFUSED", refusal.statement()),
                refusal.help(),
            )
        })?
        .ok_or_else(nothing_there)
}

fn write_renamed_text(file: FixedFile) -> Result<(), CliError> {
    let files = [file];
    let replacements = stage_replacements(&files)
        .and_then(commit_replacements)
        .map_err(|failure| operational_failure("RENAME_WRITE_FAILED", failure))?;
    match replacements.changed_after_the_check.into_iter().next() {
        Some(name) => Err(operational_failure(
            "FILE_CHANGED",
            TextChangedAfterTheSnapshot { name },
        )
        .suggest("run actionlint rename again")),
        None => Ok(()),
    }
}

pub fn rename_command() -> Command {
    Command::new("rename")
        .describe("Rename an environment variable or job ID and its references in one file")
        .inputs(RenameInputs {
            place: arg::string("file:line:column")
                .describe("File and one-based line and column of the declaration or a reference"),
            new_name: arg::string("new-name").describe("New name"),
        })
        .action(|context, values: RenameValues<'_>, ()| {
            let place = PlaceInAFile::parse(values.place).ok_or_else(|| {
                CliError::new(
                    "INVALID_PLACE",
                    format!("\"{}\" must include a file, line and column", values.place),
                )
                .exit_code(2)
                .suggest("write it as .github/workflows/ci.yml:7:5")
            })?;
            let snapshot = snapshot_of(&place.path)?;
            let rename = rename_in(&snapshot, place.position, values.new_name)?;
            write_renamed_text(FixedFile {
                path: snapshot.source().name().to_owned(),
                text_read_by_the_check: snapshot.source().text().to_owned(),
                fixed_text: rename.renamed_text,
            })?;
            if context.out.options().json {
                context.out.json(&SerializedFix::new(
                    &rename.fix,
                    RENAME_COLUMN_UNIT,
                    |source| snapshot.project().source(source),
                ))?;
            } else {
                context.out.raw_stderr(&format!(
                    "Renamed {} to {} in {}\n",
                    rename.target.name,
                    values.new_name,
                    snapshot.source().name()
                ));
            }
            Ok(())
        })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_place_ends_in_a_line_and_a_column() {
        let place = |path: &str, one_based_line, one_based_column| {
            Some(PlaceInAFile {
                path: PathBuf::from(path),
                position: LineColumn {
                    one_based_line,
                    one_based_column,
                },
            })
        };
        similar_asserts::assert_eq!(
            actual: [
                "ci.yml:7:5",
                "C:\\repository\\ci.yml:7:5",
                "ci.yml:7",
                "ci.yml:x:5",
                "ci.yml:7:-1",
                ":7:5",
            ]
            .map(PlaceInAFile::parse),
            expected: [
                place("ci.yml", 7, 5),
                place("C:\\repository\\ci.yml", 7, 5),
                None,
                None,
                None,
                None,
            ]
        );
    }

    #[test]
    fn a_file_that_changed_after_it_was_read_keeps_its_text() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp")
            .join(format!("rename-of-a-changed-file-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("ci.yml");
        fs::write(&path, "edited later\n").unwrap();
        let name = path.to_string_lossy().into_owned();
        let failure = write_renamed_text(FixedFile {
            path: name.clone(),
            text_read_by_the_check: "before\n".to_owned(),
            fixed_text: "after\n".to_owned(),
        })
        .unwrap_err();
        let kept = fs::read_to_string(&path).unwrap();
        fs::remove_dir_all(&directory).unwrap();
        similar_asserts::assert_eq!(
            actual: (failure.to_string(), kept.as_str()),
            expected: (
                format!("\"{name}\" changed after it was read"),
                "edited later\n"
            )
        );
    }
}
