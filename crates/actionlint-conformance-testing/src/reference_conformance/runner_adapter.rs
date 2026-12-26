use std::collections::BTreeMap;
use std::path::Path;

use super::adapter_errors::AdapterError;
use super::adapter_errors::FixtureStructureProblem;
use super::fixture_files::read_fixture_text;
use super::reference_cases::CaseIdentifier;
use super::reference_cases::ComparisonCriterion;
use super::reference_cases::InputKind;
use super::reference_cases::ReferenceCase;
use super::reference_cases::ReferenceExpectation;

const MANIFEST_MANAGER_TESTS: &str = "src/Test/L0/Worker/ActionManifestManagerL0.cs";
const TEST_DATA_DIRECTORY: &str = "src/Test/TestData";

pub(crate) fn runner_cases(checkout: &Path) -> Result<Vec<ReferenceCase>, AdapterError> {
    let tests = read_fixture_text(&checkout.join(MANIFEST_MANAGER_TESTS))?;
    let mut cases = Vec::new();
    for (fixture_name, reference_expectation) in manifest_load_expectations(&tests)? {
        let fixture = format!("{TEST_DATA_DIRECTORY}/{fixture_name}");
        cases.push(ReferenceCase {
            identifier: CaseIdentifier::new(fixture.as_str()),
            input: read_fixture_text(&checkout.join(&fixture))?,
            input_kind: InputKind::ActionManifest,
            reference_expectation,
            criterion: ComparisonCriterion::Acceptance,
        });
    }
    Ok(cases)
}

fn load_test_bodies(tests: &str) -> Vec<&str> {
    const OPENING: &str = "public void Load_";
    let starts: Vec<usize> = tests
        .match_indices(OPENING)
        .map(|(start, _)| start)
        .collect();
    starts
        .iter()
        .enumerate()
        .map(|(index, start)| {
            let end = starts.get(index + 1).copied().unwrap_or(tests.len());
            &tests[*start..end]
        })
        .collect()
}

fn test_data_fixture_name(body: &str) -> Option<&str> {
    const OPENING: &str = "GetTestDataPath(), \"";
    let name_start = body.find(OPENING)? + OPENING.len();
    let name_length = body[name_start..].find('"')?;
    let name = &body[name_start..name_start + name_length];
    let is_plain_yaml_file_name = name.strip_suffix(".yml").is_some_and(|stem| {
        !stem.is_empty()
            && stem.chars().all(|character| {
                character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
            })
    });
    is_plain_yaml_file_name.then_some(name)
}

pub fn manifest_load_expectations(
    tests: &str,
) -> Result<BTreeMap<String, ReferenceExpectation>, AdapterError> {
    let mut expectations: BTreeMap<String, ReferenceExpectation> = BTreeMap::new();
    for body in load_test_bodies(tests) {
        let Some(fixture_name) = test_data_fixture_name(body) else {
            continue;
        };
        let expectation = if body.contains("Assert.Throws<ArgumentException>") {
            ReferenceExpectation::Rejected
        } else {
            ReferenceExpectation::Accepted
        };
        let previous = expectations.insert(fixture_name.to_owned(), expectation);
        if previous.is_some_and(|previous| previous != expectation) {
            return Err(AdapterError::FixtureStructureChanged {
                fixture: format!("{MANIFEST_MANAGER_TESTS}/{fixture_name}"),
                problem: FixtureStructureProblem::ContradictoryExpectations,
            });
        }
    }
    if expectations.is_empty() {
        return Err(AdapterError::NoFixtureFiles {
            directory: Path::new(TEST_DATA_DIRECTORY).to_path_buf(),
        });
    }
    Ok(expectations)
}
