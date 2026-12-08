use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_project_model::{DocumentKind, DocumentRole, ProjectBuilder};
use actionlint_source_text::ColumnUnit;

const FIXTURE_DIRECTORY: &str = "tests/builtin_rules/testdata/go_expression_fixtures";

const EXPRESSION_RULES: [&str; 6] = [
    "expression-syntax",
    "expression-reference",
    "context-availability",
    "expression-call",
    "expression-type",
    "if-cond",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Direction {
    OnlyGoReports,
    OnlyRustReports,
}

struct RecordedDifference {
    fixture: &'static str,
    line: u32,
    rule: &'static str,
    direction: Direction,
    reason: &'static str,
}

const fn difference(
    fixture: &'static str,
    line: u32,
    rule: &'static str,
    direction: Direction,
    reason: &'static str,
) -> RecordedDifference {
    RecordedDifference {
        fixture,
        line,
        rule,
        direction,
        reason,
    }
}

const RECORDED_DIFFERENCES: [RecordedDifference; 10] = [
    difference(
        "err/shell_key_context_availability.yaml",
        6,
        "context-availability",
        Direction::OnlyGoReports,
        "The schema allows no expression in a step id, a step shell or workflow defaults, and syntax-check reports expression-not-allowed there.",
    ),
    difference(
        "err/shell_key_context_availability.yaml",
        18,
        "context-availability",
        Direction::OnlyGoReports,
        "The schema allows no expression in a step id, a step shell or workflow defaults, and syntax-check reports expression-not-allowed there.",
    ),
    difference(
        "err/context_availability.yaml",
        221,
        "context-availability",
        Direction::OnlyGoReports,
        "The schema allows no expression in a step id, a step shell or workflow defaults, and syntax-check reports expression-not-allowed there.",
    ),
    difference(
        "err/expr_in_default_input.yaml",
        7,
        "expression-reference",
        Direction::OnlyGoReports,
        "Go reports a default that reads a later input or itself under expression-reference, and workflow-call-interface reports it with default-reads-unset-input.",
    ),
    difference(
        "err/expr_in_default_input.yaml",
        15,
        "expression-reference",
        Direction::OnlyGoReports,
        "Go reports a default that reads a later input or itself under expression-reference, and workflow-call-interface reports it with default-reads-unset-input.",
    ),
    difference(
        "err/expr_in_default_input.yaml",
        19,
        "expression-type",
        Direction::OnlyRustReports,
        "Go reports a string default of a boolean or number input under expression, and expression-type reports it with result-type.",
    ),
    difference(
        "err/expr_in_default_input.yaml",
        23,
        "expression-type",
        Direction::OnlyRustReports,
        "Go reports a string default of a boolean or number input under expression, and expression-type reports it with result-type.",
    ),
    difference(
        "err/invalid_json_in_fromjson.yaml",
        24,
        "expression-reference",
        Direction::OnlyRustReports,
        "The runner spells a null mapping key as the empty string at upstream/actions-runner src/Sdk/DTObjectTemplating/ObjectTemplating/Tokens/NullToken.cs:29.",
    ),
    difference(
        "err/invalid_json_in_fromjson.yaml",
        28,
        "expression-type",
        Direction::OnlyRustReports,
        "contains returns false for an object argument at upstream/actions-runner src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/Contains.cs:41.",
    ),
    difference(
        "examples/contexts_and_builtin_funcs.yaml",
        15,
        "expression-type",
        Direction::OnlyRustReports,
        "startsWith returns false for an object argument at upstream/actions-runner src/Sdk/Expressions/Sdk/Functions/StartsWith.cs:17.",
    ),
];

fn fixture_paths() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE_DIRECTORY);
    let mut paths = Vec::new();
    for group in ["err", "examples", "ok"] {
        for entry in fs::read_dir(root.join(group)).unwrap() {
            let path = entry.unwrap().path();
            if path
                .extension()
                .is_some_and(|extension| extension == "yaml")
            {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths
}

fn go_findings(expected_output: &str) -> BTreeSet<(u32, String)> {
    let mut found = BTreeSet::new();
    for line in expected_output.lines() {
        let Some(rest) = line
            .strip_prefix("/test\\.yaml:")
            .or_else(|| line.strip_prefix("test.yaml:"))
        else {
            continue;
        };
        let Some((line_number, _)) = rest.split_once(':') else {
            continue;
        };
        let rule = line
            .rsplit_once('[')
            .map(|(_, rule)| rule.trim_end_matches(['/', ']', '\\']))
            .unwrap_or_default();
        if EXPRESSION_RULES.contains(&rule) {
            found.insert((line_number.parse().unwrap(), rule.to_owned()));
        }
    }
    found
}

fn rust_findings(workflow: &str) -> BTreeSet<(u32, String)> {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "test.yaml",
            workflow,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let report = analyze(&project, &builtin_rule_set().unwrap());
    report
        .diagnostics
        .iter()
        .filter(|diagnostic| EXPRESSION_RULES.contains(&diagnostic.rule().as_str()))
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            let position = source
                .line_column(
                    diagnostic.origin().span.start(),
                    ColumnUnit::UnicodeScalarValues,
                )
                .unwrap();
            (position.one_based_line, diagnostic.rule().to_string())
        })
        .collect()
}

#[test]
fn go_expression_fixtures_report_on_the_same_lines_and_rules() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE_DIRECTORY);
    let paths = fixture_paths();
    assert_eq!(paths.len(), 35);
    let mut differences = Vec::new();
    let mut compared_findings = 0;
    for path in paths {
        let fixture = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let expected_output = path.with_extension("out");
        let go = fs::read_to_string(&expected_output)
            .map(|text| go_findings(&text))
            .unwrap_or_default();
        let rust = rust_findings(&fs::read_to_string(&path).unwrap());
        compared_findings += go.len();
        for (line, rule) in go.difference(&rust) {
            differences.push((
                fixture.clone(),
                *line,
                rule.clone(),
                Direction::OnlyGoReports,
            ));
        }
        for (line, rule) in rust.difference(&go) {
            differences.push((
                fixture.clone(),
                *line,
                rule.clone(),
                Direction::OnlyRustReports,
            ));
        }
    }
    let recorded: Vec<(String, u32, String, Direction)> = RECORDED_DIFFERENCES
        .iter()
        .map(|recorded| {
            (
                recorded.fixture.to_owned(),
                recorded.line,
                recorded.rule.to_owned(),
                recorded.direction,
            )
        })
        .collect();
    assert!(
        RECORDED_DIFFERENCES
            .iter()
            .all(|recorded| recorded.reason.ends_with('.'))
    );
    differences.sort();
    let mut expected = recorded;
    expected.sort();
    assert_eq!(differences, expected);
    assert_eq!(compared_findings, 104);
}
