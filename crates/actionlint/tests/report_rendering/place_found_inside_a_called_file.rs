use actionlint::report_rendering::ReportFormat;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::SourceFileInAProject;
use crate::rendered_findings;
use crate::sample_error;

const FORMATS_FOR_A_PERSON: [ReportFormat; 5] = [
    ReportFormat::Pretty,
    ReportFormat::Text,
    ReportFormat::OneLine,
    ReportFormat::Gcc,
    ReportFormat::GitHubAnnotations,
];

fn wording() -> DiagnosticWording {
    DiagnosticWording::stating("the action fails")
        .with_cause(concat!("a key\n", "is missing"))
        .with_help("use another version")
}

fn finding_with_places(
    wording: DiagnosticWording,
    names_of_the_places: &[&str],
) -> (Project, Diagnostic) {
    let mut builder = ProjectBuilder::new();
    let workflow = SourceFileInAProject::added_to(&mut builder, "ci.yml", "uses: octo/a@v1\n");
    let manifest = SourceFileInAProject::added_to(
        &mut builder,
        "github.com/octo/a/action.yml@v1",
        indoc! {r#"
            name: A
            runs: B
            steps: C
        "#},
    );
    let finding = names_of_the_places.iter().fold(
        sample_error(workflow.location_of("uses: ", "octo/a@v1"), wording),
        |finding, name| finding.with_place_found_inside(manifest.location_of("", name)),
    );
    (builder.build(), finding)
}

fn rendered(format: ReportFormat, names_of_the_places: &[&str]) -> String {
    let (project, finding) = finding_with_places(wording(), names_of_the_places);
    rendered_findings(format, &project, vec![finding])
}

#[test]
fn each_report_for_a_person_names_the_place_in_the_called_file_with_the_cause_before_the_help() {
    similar_asserts::assert_eq!(
        actual: FORMATS_FOR_A_PERSON.map(|format| rendered(format, &["runs"])),
        expected: [
            indoc! {r#"
                ci.yml:1:7: error: the action fails [sample-rule/sample-error]
                  |
                1 | uses: octo/a@v1
                  |       ^^^^^^^^^
                  = found at github.com/octo/a/action.yml@v1:2:1: a key is missing
                  = help: use another version

            "#},
            indoc! {r#"
                ci.yml:1:7: error: the action fails [sample-rule/sample-error]
                    found at github.com/octo/a/action.yml@v1:2:1: a key is missing
                    help: use another version
            "#},
            indoc! {r#"
                ci.yml:1:7: error: the action fails, found at github.com/octo/a/action.yml@v1:2:1: a key is missing [sample-rule/sample-error]
            "#},
            indoc! {r#"
                ci.yml:1:7: error: the action fails [sample-rule/sample-error]
                github.com/octo/a/action.yml@v1:2:1: note: a key is missing
                ci.yml:1:7: note: use another version
            "#},
            indoc! {r#"
                ::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line=1,endLine=1,col=7,endColumn=16::the action fails%0Afound at github.com/octo/a/action.yml@v1:2:1: a key is missing%0A%0Ahelp: use another version
            "#},
        ]
        .map(str::to_owned)
    );
}

#[test]
fn a_place_in_the_called_file_without_a_cause_stands_alone() {
    let place_line = |format| {
        let (project, finding) =
            finding_with_places(DiagnosticWording::stating("the action fails"), &["runs"]);
        rendered_findings(format, &project, vec![finding])
            .lines()
            .nth(1)
            .unwrap()
            .to_owned()
    };
    similar_asserts::assert_eq!(
        actual: [ReportFormat::Text, ReportFormat::Gcc].map(place_line),
        expected: [
            "    found at github.com/octo/a/action.yml@v1:2:1",
            "github.com/octo/a/action.yml@v1:2:1: note: the problem stands here",
        ]
    );
}

/// GitHub shows ten errors of a step. The others stand in one list.
#[test]
fn the_list_of_findings_without_an_annotation_names_the_cause() {
    let mut builder = ProjectBuilder::new();
    let names: Vec<String> = (10..22).map(|number| format!("name{number}")).collect();
    let workflow = SourceFileInAProject::added_to(&mut builder, "ci.yml", &names.join("\n"));
    let project = builder.build();
    let findings = names
        .iter()
        .map(|name| sample_error(workflow.location_of("", name), wording()))
        .collect();
    let report = rendered_findings(ReportFormat::GitHubAnnotations, &project, findings);
    similar_asserts::assert_eq!(
        actual: report.lines().last().unwrap(),
        expected: concat!(
            "::error title=actionlint (3 more errors that GitHub shows no annotation for)::",
            "ci.yml:10:1: sample-rule: sample error: the action fails: a key is missing%0A",
            "ci.yml:11:1: sample-rule: sample error: the action fails: a key is missing%0A",
            "ci.yml:12:1: sample-rule: sample error: the action fails: a key is missing",
        )
    );
}

#[test]
fn the_other_places_in_the_called_file_are_counted() {
    let place_lines = |names: &[&str]| -> String {
        rendered(ReportFormat::Text, names)
            .lines()
            .nth(1)
            .unwrap()
            .trim()
            .to_owned()
    };
    similar_asserts::assert_eq!(
        actual: [
            place_lines(&["runs", "steps"]),
            place_lines(&["runs", "steps", "name"]),
        ],
        expected: [
            "found at github.com/octo/a/action.yml@v1:2:1 (and 1 more place): a key is missing",
            "found at github.com/octo/a/action.yml@v1:2:1 (and 2 more places): a key is missing",
        ]
    );
}

#[test]
fn the_structured_reports_hold_every_place_in_the_called_file() {
    let report =
        |format| -> Value { serde_json::from_str(&rendered(format, &["runs", "steps"])).unwrap() };
    let json_report = report(ReportFormat::Json);
    let sarif = report(ReportFormat::Sarif);
    let start_lines = |places: &Value, line: &str| -> Vec<Value> {
        places
            .as_array()
            .unwrap()
            .iter()
            .map(|place| place.pointer(line).unwrap().clone())
            .collect()
    };
    let result = &sarif["runs"][0]["results"][0];
    similar_asserts::assert_eq!(
        actual: (
            start_lines(&json_report["diagnostics"][0]["found_inside"], "/start/line"),
            start_lines(
                &result["relatedLocations"],
                "/physicalLocation/region/startLine"
            ),
            &result["message"]["text"],
        ),
        expected: (
            vec![json!(2), json!(3)],
            vec![json!(2), json!(3)],
            &json!(concat!(
                "the action fails\n",
                "found at github.com/octo/a/action.yml@v1:2:1 (and 1 more place): a key is missing\n",
                "\n",
                "help: use another version"
            )),
        )
    );
}
