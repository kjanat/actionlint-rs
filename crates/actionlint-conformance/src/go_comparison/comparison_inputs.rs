use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;

use super::recorded_go_findings::ComparisonInputIdentifier;
use super::recorded_go_findings::RecordedGoFindingsError;

pub const BOUNDED_FIXTURE_MANIFEST: &str = "tests/fixtures/manifest.json";
pub const REFERENCE_CHECKOUT_DIRECTORY: &str = "upstream/actionlint";
pub const REFERENCE_CORPUS_DIRECTORY: &str =
    "internal/development/tests/integration/workflow/testdata";
const BOUNDED_INPUT_PREFIX: &str = "bounded/";
const SINGLE_FILE_DIRECTORIES: [&str; 5] = ["ok", "err", "examples", "bench", "repositories"];
const PROJECTS_DIRECTORY: &str = "projects";
const GITHUB_DIRECTORY: &str = ".github";
const WORKFLOW_DIRECTORIES: [&str; 2] = ["workflows", "reusable"];
const WORKFLOW_EXTENSIONS: [&str; 2] = [".yaml", ".yml"];

#[derive(Deserialize)]
struct BoundedFixtureManifest {
    fixtures: Vec<BoundedFixture>,
}

#[derive(Deserialize)]
struct BoundedFixture {
    #[serde(default)]
    id: Option<String>,
    file: String,
}

fn named_one_of(segment: &str, names: &[&str]) -> bool {
    names.iter().any(|name| segment.eq_ignore_ascii_case(name))
}

/// `discoverCorpus` in `scripts/compare.mjs` selects the same files.
pub fn is_reference_corpus_workflow(path_in_corpus_directory: &str) -> bool {
    let segments: Vec<&str> = path_in_corpus_directory.split('/').collect();
    let Some(file) = segments.last() else {
        return false;
    };
    let lower_case_file = file.to_ascii_lowercase();
    if !WORKFLOW_EXTENSIONS
        .iter()
        .any(|extension| lower_case_file.ends_with(extension) && lower_case_file != *extension)
    {
        return false;
    }
    let directories = &segments[..segments.len() - 1];
    let single_file_workflow =
        directories.len() == 1 && named_one_of(directories[0], &SINGLE_FILE_DIRECTORIES);
    let project_workflow = directories
        .first()
        .is_some_and(|first| first.eq_ignore_ascii_case(PROJECTS_DIRECTORY))
        && directories
            .iter()
            .skip(2)
            .any(|directory| named_one_of(directory, &WORKFLOW_DIRECTORIES));
    let github_workflow = directories.windows(2).any(|pair| {
        pair[0].eq_ignore_ascii_case(GITHUB_DIRECTORY)
            && named_one_of(pair[1], &WORKFLOW_DIRECTORIES)
    });
    single_file_workflow || project_workflow || github_workflow
}

fn files_below(
    directory: &Path,
    prefix: &str,
    files: &mut Vec<String>,
) -> Result<(), RecordedGoFindingsError> {
    let unreadable = |error: std::io::Error| RecordedGoFindingsError::UnreadableFile {
        path: directory.to_path_buf(),
        error_kind: error.kind(),
    };
    for entry in std::fs::read_dir(directory).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        let file_type = entry.file_type().map_err(unreadable)?;
        if file_type.is_dir() {
            files_below(&entry.path(), &format!("{name}/"), files)?;
        } else if file_type.is_file() {
            files.push(name);
        }
    }
    Ok(())
}

/// `comparisonInputs` in `scripts/compare.mjs` selects the same inputs.
pub fn comparison_input_identifiers(
    repository_root: &Path,
) -> Result<BTreeSet<ComparisonInputIdentifier>, RecordedGoFindingsError> {
    let manifest_path = repository_root.join(BOUNDED_FIXTURE_MANIFEST);
    let manifest_text = std::fs::read_to_string(&manifest_path).map_err(|error| {
        RecordedGoFindingsError::UnreadableFile {
            path: manifest_path,
            error_kind: error.kind(),
        }
    })?;
    let manifest: BoundedFixtureManifest =
        serde_json::from_str(&manifest_text).map_err(|error| {
            RecordedGoFindingsError::MalformedJson {
                line: error.line(),
                column: error.column(),
            }
        })?;
    let mut identifiers: BTreeSet<ComparisonInputIdentifier> = manifest
        .fixtures
        .into_iter()
        .map(|fixture| {
            ComparisonInputIdentifier::new(format!(
                "{BOUNDED_INPUT_PREFIX}{}",
                fixture.id.unwrap_or(fixture.file)
            ))
        })
        .collect();
    let corpus = repository_root
        .join(REFERENCE_CHECKOUT_DIRECTORY)
        .join(REFERENCE_CORPUS_DIRECTORY);
    let mut corpus_files = Vec::new();
    files_below(&corpus, "", &mut corpus_files)?;
    identifiers.extend(
        corpus_files
            .into_iter()
            .filter(|file| is_reference_corpus_workflow(file))
            .map(|file| {
                ComparisonInputIdentifier::new(format!("{REFERENCE_CORPUS_DIRECTORY}/{file}"))
            }),
    );
    Ok(identifiers)
}
