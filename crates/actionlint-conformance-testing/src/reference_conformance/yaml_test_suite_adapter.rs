use std::path::Path;
use std::path::PathBuf;

use super::adapter_errors::AdapterError;
use super::fixture_files::read_fixture_text;
use super::fixture_files::relative_slash_path;
use super::reference_cases::CaseIdentifier;
use super::reference_cases::ComparisonCriterion;
use super::reference_cases::InputKind;
use super::reference_cases::ReferenceCase;
use super::reference_cases::ReferenceExpectation;

const STREAM_FILE_NAME: &str = "in.yaml";
const ERROR_MARKER_FILE_NAME: &str = "error";

fn collect_stream_files(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), AdapterError> {
    let unreadable = |error: std::io::Error| AdapterError::UnreadablePath {
        path: directory.to_path_buf(),
        error_kind: error.kind(),
    };
    for entry in std::fs::read_dir(directory).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let file_type = entry.file_type().map_err(unreadable)?;
        let path = entry.path();
        let is_git_directory = path.file_name().is_some_and(|name| name == ".git");
        if file_type.is_dir() && !is_git_directory {
            collect_stream_files(&path, files)?;
        } else if file_type.is_file()
            && path
                .file_name()
                .is_some_and(|name| name == STREAM_FILE_NAME)
        {
            files.push(path);
        }
    }
    Ok(())
}

pub(crate) fn yaml_test_suite_cases(checkout: &Path) -> Result<Vec<ReferenceCase>, AdapterError> {
    let mut files = Vec::new();
    collect_stream_files(checkout, &mut files)?;
    files.sort();
    if files.is_empty() {
        return Err(AdapterError::NoFixtureFiles {
            directory: checkout.to_path_buf(),
        });
    }
    let mut cases = Vec::new();
    for path in files {
        let marks_an_error = path
            .parent()
            .is_some_and(|directory| directory.join(ERROR_MARKER_FILE_NAME).exists());
        cases.push(ReferenceCase {
            identifier: CaseIdentifier::new(relative_slash_path(checkout, &path)),
            input: read_fixture_text(&path)?,
            input_kind: InputKind::YamlStream,
            reference_expectation: if marks_an_error {
                ReferenceExpectation::Rejected
            } else {
                ReferenceExpectation::Accepted
            },
            criterion: ComparisonCriterion::Acceptance,
        });
    }
    Ok(cases)
}
