use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use actionlint_compiled_plugin_components_for_tests::rshellcheck_plugin_component;
use actionlint_conformance_testing::go_comparison::ComparisonInputIdentifier;
use actionlint_conformance_testing::go_comparison::ComparisonPlugins;
use actionlint_conformance_testing::go_comparison::PluginComponentFile;
use actionlint_conformance_testing::go_comparison::RECORDED_GO_FINDINGS_FILE;
use actionlint_conformance_testing::go_comparison::RecordedGoFinding;
use actionlint_conformance_testing::go_comparison::RecordedGoFindings;
use actionlint_conformance_testing::go_comparison::conformance_crate_directory;
use actionlint_conformance_testing::go_comparison::observe_go_comparison_input;
use actionlint_conformance_testing::go_comparison::pinned_upstream_actionlint_commit;
use actionlint_conformance_testing::go_comparison::read_recorded_go_findings;
use actionlint_conformance_testing::go_comparison::repository_root;
use actionlint_conformance_testing::go_diagnostic_inventory::GoDiagnosticClassification;
use actionlint_conformance_testing::go_diagnostic_inventory::GoDiagnosticRow;
use actionlint_conformance_testing::go_diagnostic_inventory::GoSourceDiagnostics;
use actionlint_conformance_testing::go_diagnostic_inventory::RECORDED_GO_DIAGNOSTIC_INVENTORY_FILE;
use actionlint_conformance_testing::go_diagnostic_inventory::RecordedGoDiagnosticInventory;
use actionlint_conformance_testing::go_diagnostic_inventory::message_matches_go_format;
use actionlint_conformance_testing::go_diagnostic_inventory::read_recorded_go_diagnostic_inventory;
use actionlint_conformance_testing::go_diagnostic_inventory::scan_go_source_diagnostics;
use actionlint_conformance_testing::upstream_checkouts;

const FIXTURE_DIRECTORY: &str = "tests/fixtures/";
const GO_CODE_FIXTURE_DIRECTORY: &str = "tests/fixtures/go-codes";
const FIXTURE_CONFIGURATION_SUFFIX: &str = ".config.yml";
const COMPARISON_INPUT_PREFIX: &str = "bounded/";
const PROJECT_WORKFLOW_DIRECTORY: &str = "/.github/workflows/";
const FIXTURE_FILE_ARGUMENT_PREFIX: &str = "fixture:";
const GO_MODULE_VERSION_SEPARATOR: char = '@';
const GO_YAML_MESSAGE_PREFIX: &str = "could not parse as YAML: ";

static GO_SOURCE: LazyLock<Result<GoSourceDiagnostics, String>> = LazyLock::new(|| {
    scan_go_source_diagnostics(&upstream_checkouts::actionlint()).map_err(|error| {
        format!(
            "{error:?}. {}",
            upstream_checkouts::PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION
        )
    })
});

static INVENTORY: LazyLock<Result<RecordedGoDiagnosticInventory, String>> = LazyLock::new(|| {
    read_recorded_go_diagnostic_inventory(
        &conformance_crate_directory().join(RECORDED_GO_DIAGNOSTIC_INVENTORY_FILE),
    )
    .map_err(|error| format!("{RECORDED_GO_DIAGNOSTIC_INVENTORY_FILE}: {error:?}"))
});

static RECORDED_GO_FINDINGS: LazyLock<Result<RecordedGoFindings, String>> = LazyLock::new(|| {
    read_recorded_go_findings(&conformance_crate_directory().join(RECORDED_GO_FINDINGS_FILE))
        .map_err(|error| format!("{RECORDED_GO_FINDINGS_FILE}: {error:?}"))
});

fn loaded<T>(load: &'static LazyLock<Result<T, String>>) -> &'static T {
    load.as_ref().unwrap_or_else(|reason| panic!("{reason}"))
}

fn go_source() -> &'static GoSourceDiagnostics {
    loaded(&GO_SOURCE)
}

fn inventory() -> &'static RecordedGoDiagnosticInventory {
    loaded(&INVENTORY)
}

fn recorded_go_findings() -> &'static RecordedGoFindings {
    loaded(&RECORDED_GO_FINDINGS)
}

fn commits_of_the_recording_and_the_inventory() -> String {
    let recorded = &recorded_go_findings().upstream_actionlint_commit;
    let scanned = &inventory().upstream_actionlint_commit;
    if recorded == scanned {
        String::new()
    } else {
        format!(
            "Go recorded {RECORDED_GO_FINDINGS_FILE} at commit {recorded}, and {RECORDED_GO_DIAGNOSTIC_INVENTORY_FILE} describes the checkout at commit {scanned}. A row can lag behind the newer Go commit.\n"
        )
    }
}

fn differences_between(
    in_go_source: &BTreeSet<String>,
    in_inventory: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    (
        in_go_source.difference(in_inventory).cloned().collect(),
        in_inventory.difference(in_go_source).cloned().collect(),
    )
}

fn comparison_input(fixture: &str) -> ComparisonInputIdentifier {
    ComparisonInputIdentifier::new(format!(
        "{COMPARISON_INPUT_PREFIX}{}",
        fixture.strip_prefix(FIXTURE_DIRECTORY).unwrap_or(fixture)
    ))
}

fn fixture_files(directory: &Path, files: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            fixture_files(&path, files);
        } else if let Ok(relative) = path.strip_prefix(repository_root()) {
            files.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn finding_of_row(finding: &RecordedGoFinding, row: &GoDiagnosticRow) -> bool {
    finding.rule == row.rule
        && finding.code == row.code
        && row
            .message
            .as_ref()
            .is_none_or(|message| message_matches_go_format(&finding.message, message))
}

fn row_name(row: &GoDiagnosticRow) -> String {
    format!(
        "{}/{} {:?}",
        row.rule,
        row.code.as_deref().unwrap_or("-"),
        row.message.as_deref().unwrap_or("-")
    )
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn the_inventory_describes_the_pinned_go_commit() {
    let mise_configuration = std::fs::read_to_string(repository_root().join("mise.toml")).unwrap();
    similar_asserts::assert_eq!(
        actual: inventory().upstream_actionlint_commit,
        expected: pinned_upstream_actionlint_commit(&mise_configuration).unwrap()
    );
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn the_scan_reads_the_origin_of_every_code_value_in_the_go_source() {
    assert!(
        go_source().unrecognized_code_values.is_empty(),
        "these code values come from a source the scan does not read. Teach the scan in src/go_diagnostic_inventory where the value comes from:\n{:#?}",
        go_source().unrecognized_code_values
    );
    assert!(
        go_source().read_at_origin_entries_without_a_site.is_empty(),
        "these entries of the scan name a code value the Go source no longer holds. Remove them:\n{:#?}",
        go_source().read_at_origin_entries_without_a_site
    );
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn every_code_the_go_source_emits_has_a_row_and_every_row_code_occurs_in_the_go_source() {
    let in_go_source: BTreeSet<String> = go_source().emitted_codes.keys().cloned().collect();
    let in_inventory: BTreeSet<String> = inventory()
        .rows
        .iter()
        .filter_map(|row| row.code.clone())
        .collect();
    let (without_row, without_source) = differences_between(&in_go_source, &in_inventory);
    let locations: BTreeMap<&String, _> = without_row
        .iter()
        .map(|code| (code, &go_source().emitted_codes[code]))
        .collect();
    assert!(
        without_row.is_empty() && without_source.is_empty(),
        "codes in the Go source without a row in {RECORDED_GO_DIAGNOSTIC_INVENTORY_FILE}: {locations:#?}\nrow codes the Go source lacks: {without_source:?}"
    );
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn every_rule_the_go_source_declares_has_a_row_and_every_row_rule_is_declared() {
    let in_inventory: BTreeSet<String> = inventory()
        .rows
        .iter()
        .filter(|row| row.source.is_some())
        .map(|row| row.rule.clone())
        .collect();
    similar_asserts::assert_eq!(
        actual: differences_between(&go_source().rule_names, &in_inventory),
        expected: (Vec::new(), Vec::new())
    );
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn every_rule_and_code_pair_of_the_go_source_has_a_row() {
    let missing: Vec<String> = go_source()
        .rule_and_code_pairs
        .iter()
        .filter(|pair| {
            !inventory()
                .rows
                .iter()
                .any(|row| row.rule == pair.rule && row.code.as_deref() == Some(pair.code.as_str()))
        })
        .map(|pair| format!("{}/{}", pair.rule, pair.code))
        .collect();
    similar_asserts::assert_eq!(actual: missing, expected: Vec::<String>::new());
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn every_row_message_occurs_in_its_go_source_file() {
    let absent: Vec<String> = inventory()
        .rows
        .iter()
        .filter_map(|row| {
            let (Some(message), Some(source)) = (&row.message, &row.source) else {
                return None;
            };
            if source.contains(GO_MODULE_VERSION_SEPARATOR) {
                return None;
            }
            let file = source
                .split_once(':')
                .map_or(source.as_str(), |(file, _)| file);
            let literals = go_source().string_literals_by_file.get(file);
            let found = literals.is_some_and(|literals| {
                literals
                    .iter()
                    .any(|literal| literal.contains(message.as_str()))
            });
            (!found).then(|| format!("{file}: {}", row_name(row)))
        })
        .collect();
    similar_asserts::assert_eq!(actual: absent, expected: Vec::<String>::new());
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn every_row_has_a_fixture_exactly_when_its_classification_needs_one() {
    let wrong: Vec<String> = inventory()
        .rows
        .iter()
        .filter(|row| {
            let needs_fixture = row.classification == GoDiagnosticClassification::Covered;
            let allows_fixture = matches!(
                row.classification,
                GoDiagnosticClassification::Covered
                    | GoDiagnosticClassification::Missing
                    | GoDiagnosticClassification::DeliberatelyDifferent
                    | GoDiagnosticClassification::Unresolved
            );
            match &row.fixture {
                Some(_) => !allows_fixture,
                None => needs_fixture,
            }
        })
        .map(|row| format!("{}: {}", row.classification.name(), row_name(row)))
        .collect();
    similar_asserts::assert_eq!(actual: wrong, expected: Vec::<String>::new());
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn every_fixture_makes_go_report_its_row_and_only_findings_that_have_rows() {
    let recorded: BTreeMap<&ComparisonInputIdentifier, _> = recorded_go_findings()
        .inputs
        .iter()
        .map(|input| (&input.id, &input.findings))
        .collect();
    let mut wrong = Vec::new();
    for row in &inventory().rows {
        let Some(fixture) = &row.fixture else {
            continue;
        };
        let Some(findings) = recorded.get(&comparison_input(fixture)) else {
            wrong.push(format!("{fixture} is not a recorded input"));
            continue;
        };
        let reports_the_row = findings.iter().any(|finding| finding_of_row(finding, row));
        let others: Vec<&RecordedGoFinding> = findings
            .iter()
            .filter(|finding| !finding_of_row(finding, row))
            .collect();
        let others_have_rows = others.iter().all(|finding| {
            inventory()
                .rows
                .iter()
                .any(|other| finding_of_row(finding, other))
        });
        if reports_the_row && others_have_rows && !others.is_empty() {
            println!(
                "{fixture} also makes Go report {:?}",
                others
                    .iter()
                    .map(|finding| finding.message.as_str())
                    .collect::<Vec<_>>()
            );
        }
        let exact = reports_the_row && others_have_rows;
        if !exact {
            let reported: Vec<String> = findings
                .iter()
                .map(|finding| {
                    format!(
                        "{}/{} {}:{} {}",
                        finding.rule,
                        finding.code.as_deref().unwrap_or("-"),
                        finding.line,
                        finding.column,
                        finding.message
                    )
                })
                .collect();
            wrong.push(format!(
                "{fixture} for {}: Go reports {reported:#?}",
                row_name(row)
            ));
        }
    }
    let named: BTreeSet<&str> = inventory()
        .rows
        .iter()
        .filter_map(|row| row.fixture.as_deref())
        .collect();
    let named_by_arguments: BTreeSet<String> = recorded_go_findings()
        .inputs
        .iter()
        .flat_map(|input| &input.fixture_go_arguments)
        .filter_map(|argument| argument.strip_prefix(FIXTURE_FILE_ARGUMENT_PREFIX))
        .map(|file| format!("{FIXTURE_DIRECTORY}{file}"))
        .collect();
    let mut files = Vec::new();
    fixture_files(
        &repository_root().join(GO_CODE_FIXTURE_DIRECTORY),
        &mut files,
    );
    let projects: BTreeSet<&str> = named
        .iter()
        .filter_map(|fixture| fixture.split_once(PROJECT_WORKFLOW_DIRECTORY))
        .map(|(project, _)| project)
        .collect();
    for file in files {
        let in_project = projects
            .iter()
            .any(|project| file.starts_with(&format!("{project}/")));
        if !file.ends_with(FIXTURE_CONFIGURATION_SUFFIX)
            && !named.contains(file.as_str())
            && !named_by_arguments.contains(&file)
            && !in_project
        {
            wrong.push(format!("{file} belongs to no row"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{}{wrong:#?}",
        commits_of_the_recording_and_the_inventory()
    );
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn every_missing_row_with_a_fixture_is_a_finding_only_go_reports_on_that_fixture() {
    let reported_by_both: Vec<String> = inventory()
        .rows
        .iter()
        .filter(|row| row.classification == GoDiagnosticClassification::Missing)
        .filter_map(|row| {
            let fixture = row.fixture.as_ref()?;
            let input = comparison_input(fixture);
            let recorded = recorded_go_findings()
                .inputs
                .iter()
                .find(|recorded| recorded.id == input)?;
            let observed = observe_go_comparison_input(
                &repository_root(),
                &recorded_go_findings().assessment_date,
                recorded,
                &ComparisonPlugins::rshellcheck(PluginComponentFile {
                    path: rshellcheck_plugin_component().path(),
                    bytes: rshellcheck_plugin_component().bytes(),
                }),
            )
            .unwrap_or_else(|error| panic!("{fixture}: {error:?}"));
            (!observed
                .differences
                .only_go
                .iter()
                .any(|position| position.rule == row.rule))
            .then(|| format!("{fixture}: {}", row_name(row)))
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: reported_by_both,
        expected: Vec::<String>::new(),
        "{}",
        commits_of_the_recording_and_the_inventory()
    );
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn rows_per_classification_and_missing_rows_per_rule() {
    println!("rows per classification");
    for classification in GoDiagnosticClassification::ALL {
        let count = inventory()
            .rows
            .iter()
            .filter(|row| row.classification == classification)
            .count();
        println!("{:<40} {count:>5}", classification.name());
    }
    let mut missing_per_rule: BTreeMap<&str, usize> = BTreeMap::new();
    for row in &inventory().rows {
        if row.classification == GoDiagnosticClassification::Missing {
            *missing_per_rule.entry(row.rule.as_str()).or_default() += 1;
        }
    }
    println!("missing rows per Go rule");
    for (rule, count) in &missing_per_rule {
        println!("{rule:<40} {count:>5}");
    }
    let go_yaml_messages: BTreeSet<&str> = recorded_go_findings()
        .inputs
        .iter()
        .flat_map(|input| &input.findings)
        .filter_map(|finding| finding.message.strip_prefix(GO_YAML_MESSAGE_PREFIX))
        .collect();
    println!(
        "distinct go-yaml messages after {GO_YAML_MESSAGE_PREFIX:?} in the recording: {}",
        go_yaml_messages.len()
    );
    for message in &go_yaml_messages {
        println!("  {message}");
    }
    assert!(!inventory().rows.is_empty());
}
