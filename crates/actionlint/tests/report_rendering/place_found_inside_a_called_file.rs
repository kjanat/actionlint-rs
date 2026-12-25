use actionlint::report_rendering::ReportFormat;
use actionlint_diagnostic::{Diagnostic, DiagnosticWording};
use actionlint_project_model::{Project, ProjectBuilder};
use indoc::indoc;
use serde_json::{Value, json};

use crate::{SourceFileInAProject, rendered_findings, sample_error};

const FORMATS_FOR_A_PERSON: [ReportFormat; 5] = [
    ReportFormat::Pretty,
    ReportFormat::Text,
    ReportFormat::OneLine,
    ReportFormat::Gcc,
    ReportFormat::GitHubAnnotations,
];

fn finding_with_places(names_of_the_places: &[&str]) -> (Project, Diagnostic) {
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
        sample_error(
            workflow.location_of("uses: ", "octo/a@v1"),
            DiagnosticWording::stating("the action fails").with_help("use another version"),
        ),
        |finding, name| finding.with_place_found_inside(manifest.location_of("", name)),
    );
    (builder.build(), finding)
}

fn rendered(format: ReportFormat, names_of_the_places: &[&str]) -> String {
    let (project, finding) = finding_with_places(names_of_the_places);
    rendered_findings(format, &project, vec![finding])
}

#[test]
fn each_report_for_a_person_names_the_place_in_the_called_file_before_the_help_text() {
    similar_asserts::assert_eq!(
        actual: FORMATS_FOR_A_PERSON.map(|format| rendered(format, &["runs"])),
        expected: [
            indoc! {r#"
                ci.yml:1:7: error: the action fails [sample-rule/sample-error]
                  |
                1 | uses: octo/a@v1
                  |       ^^^^^^^^^
                  = found at github.com/octo/a/action.yml@v1:2:1
                  = help: use another version

            "#},
            indoc! {r#"
                ci.yml:1:7: error: the action fails [sample-rule/sample-error]
                    found at github.com/octo/a/action.yml@v1:2:1
                    help: use another version
            "#},
            indoc! {r#"
                ci.yml:1:7: error: the action fails, found at github.com/octo/a/action.yml@v1:2:1 [sample-rule/sample-error]
            "#},
            indoc! {r#"
                ci.yml:1:7: error: the action fails [sample-rule/sample-error]
                github.com/octo/a/action.yml@v1:2:1: note: the problem stands here
                ci.yml:1:7: note: use another version
            "#},
            indoc! {r#"
                ::error title=actionlint (sample-rule%3A sample error),file=ci.yml,line=1,endLine=1,col=7,endColumn=16::the action fails%0Afound at github.com/octo/a/action.yml@v1:2:1%0A%0Ahelp: use another version
            "#},
        ]
        .map(str::to_owned)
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
            "found at github.com/octo/a/action.yml@v1:2:1 (and 1 more place)",
            "found at github.com/octo/a/action.yml@v1:2:1 (and 2 more places)",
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
                "found at github.com/octo/a/action.yml@v1:2:1 (and 1 more place)\n",
                "\n",
                "help: use another version"
            )),
        )
    );
}
