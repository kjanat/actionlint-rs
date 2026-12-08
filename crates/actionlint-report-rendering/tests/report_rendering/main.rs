use actionlint_analysis_engine::AnalysisReport;
use actionlint_diagnostic::{Completeness, Diagnostic, DiagnosticCode, Location, RuleId, Severity};
use actionlint_project_model::{Project, ProjectBuilder};
use actionlint_report_rendering::{
    ProjectAnalysis, TerminalColors, json_report, render_json_report, render_pretty_report,
    render_summary_line,
};
use actionlint_rule_api::RuleDefect;
use actionlint_source_text::{ByteOffset, SourceId, Span};

const NOTES: &str = "first line\n\t漢字 = value\r\nlast";

fn location(source: SourceId, start: u32, end: u32) -> Location {
    Location {
        source,
        span: Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap(),
    }
}

fn diagnostic(severity: Severity, code: &str, at: Location, message: &str) -> Diagnostic {
    Diagnostic::new(
        RuleId::new("sample-rule").unwrap(),
        DiagnosticCode::new(code).unwrap(),
        severity,
        at,
        message,
    )
}

struct Fixture {
    notes_project: Project,
    notes_report: AnalysisReport,
    ten_lines_project: Project,
    ten_lines_report: AnalysisReport,
}

fn fixture() -> Fixture {
    let mut builder = ProjectBuilder::new();
    let notes = builder.add_source("notes.txt", NOTES).unwrap();
    let notes_project = builder.build();
    let value = location(notes, 21, 26);
    let notes_report = AnalysisReport {
        diagnostics: vec![
            diagnostic(Severity::Error, "sample-error", value, "value is wrong"),
            diagnostic(
                Severity::Warning,
                "sample-warning",
                location(notes, 3, 30),
                "spans lines",
            ),
            diagnostic(
                Severity::Information,
                "sample-information",
                location(notes, 32, 32),
                "at the end",
            ),
            diagnostic(
                Severity::Error,
                "sample-error",
                location(notes, 13, 14),
                "inside a character",
            )
            .with_reported_through(value),
            diagnostic(
                Severity::Error,
                "sample-error",
                location(SourceId::new(99), 0, 1),
                "unknown source",
            ),
        ],
        completeness: Completeness::incomplete("the plugin timed out"),
        rule_defects: vec![RuleDefect::UndeclaredCode {
            rule: RuleId::new("sample-rule").unwrap(),
            code: "missing-code",
        }],
    };
    let mut builder = ProjectBuilder::new();
    let ten_lines_text: String = (1..=10).map(|line| format!("line {line}\n")).collect();
    let ten_lines = builder.add_source("ten.txt", ten_lines_text).unwrap();
    let ten_lines_project = builder.build();
    let ten_lines_report = AnalysisReport {
        diagnostics: vec![diagnostic(
            Severity::Error,
            "sample-error",
            location(ten_lines, 63, 67),
            "tenth line",
        )],
        completeness: Completeness::complete(),
        rule_defects: Vec::new(),
    };
    Fixture {
        notes_project,
        notes_report,
        ten_lines_project,
        ten_lines_report,
    }
}

impl Fixture {
    fn analyses(&self) -> [ProjectAnalysis<'_>; 2] {
        [
            ProjectAnalysis {
                project: &self.notes_project,
                analysis: &self.notes_report,
            },
            ProjectAnalysis {
                project: &self.ten_lines_project,
                analysis: &self.ten_lines_report,
            },
        ]
    }
}

#[test]
fn pretty_report_shows_each_location_with_a_caret_range() {
    let fixture = fixture();
    let expected = concat!(
        "notes.txt:2:7: error: value is wrong [sample-rule/sample-error]\n",
        "  |\n",
        "2 | \t漢字 = value\n",
        "  | \t       ^^^^^\n",
        "\n",
        "notes.txt:1:4: warning: spans lines [sample-rule/sample-warning]\n",
        "  |\n",
        "1 | first line\n",
        "  |    ^^^^^^^\n",
        "\n",
        "notes.txt:3:5: information: at the end [sample-rule/sample-information]\n",
        "  |\n",
        "3 | last\n",
        "  |     ^\n",
        "\n",
        "notes.txt: error: inside a character [sample-rule/sample-error]\n",
        " = reported through notes.txt:2:7\n",
        "\n",
        "<source 99>: error: unknown source [sample-rule/sample-error]\n",
        "\n",
        "ten.txt:10:1: error: tenth line [sample-rule/sample-error]\n",
        "   |\n",
        "10 | line 10\n",
        "   | ^^^^\n",
        "\n",
        "rule defect: rule sample-rule reported code missing-code, which it does not declare\n",
        "note: the analysis is incomplete: the plugin timed out\n",
    );
    assert_eq!(
        render_pretty_report(&fixture.analyses(), TerminalColors::Disabled),
        expected
    );
}

#[test]
fn pretty_report_colors_severities_gutters_and_locations() {
    let fixture = fixture();
    let mut notes_report = fixture.notes_report.clone();
    notes_report.diagnostics.truncate(3);
    let analysis = [ProjectAnalysis {
        project: &fixture.notes_project,
        analysis: &notes_report,
    }];
    let expected = concat!(
        "\x1b[1mnotes.txt:2:7\x1b[0m: \x1b[1;31merror\x1b[0m: value is wrong \x1b[2m[sample-rule/sample-error]\x1b[0m\n",
        "\x1b[1;34m  |\x1b[0m\n",
        "\x1b[1;34m2 |\x1b[0m \t漢字 = value\n",
        "\x1b[1;34m  |\x1b[0m \t       \x1b[1;31m^^^^^\x1b[0m\n",
        "\n",
        "\x1b[1mnotes.txt:1:4\x1b[0m: \x1b[1;33mwarning\x1b[0m: spans lines \x1b[2m[sample-rule/sample-warning]\x1b[0m\n",
        "\x1b[1;34m  |\x1b[0m\n",
        "\x1b[1;34m1 |\x1b[0m first line\n",
        "\x1b[1;34m  |\x1b[0m    \x1b[1;33m^^^^^^^\x1b[0m\n",
        "\n",
        "\x1b[1mnotes.txt:3:5\x1b[0m: \x1b[1;36minformation\x1b[0m: at the end \x1b[2m[sample-rule/sample-information]\x1b[0m\n",
        "\x1b[1;34m  |\x1b[0m\n",
        "\x1b[1;34m3 |\x1b[0m last\n",
        "\x1b[1;34m  |\x1b[0m     \x1b[1;36m^\x1b[0m\n",
        "\n",
        "\x1b[1;31mrule defect\x1b[0m: rule sample-rule reported code missing-code, which it does not declare\n",
        "\x1b[1;36mnote\x1b[0m: the analysis is incomplete: the plugin timed out\n",
    );
    assert_eq!(
        render_pretty_report(&analysis, TerminalColors::Enabled),
        expected
    );
}

#[test]
fn json_report_states_spans_positions_and_the_column_unit() {
    let fixture = fixture();
    let expected = concat!(
        r#"{"column_unit":"unicode-scalar-values","complete":false,"#,
        r#""reasons_for_incompleteness":["the plugin timed out"],"diagnostics":["#,
        r#"{"rule":"sample-rule","code":"sample-error","severity":"error","message":"value is wrong","#,
        r#""location":{"file":"notes.txt","byte_span":{"start":21,"end":26},"start":{"line":2,"column":7},"end":{"line":2,"column":12}},"reported_through":[]},"#,
        r#"{"rule":"sample-rule","code":"sample-warning","severity":"warning","message":"spans lines","#,
        r#""location":{"file":"notes.txt","byte_span":{"start":3,"end":30},"start":{"line":1,"column":4},"end":{"line":3,"column":3}},"reported_through":[]},"#,
        r#"{"rule":"sample-rule","code":"sample-information","severity":"information","message":"at the end","#,
        r#""location":{"file":"notes.txt","byte_span":{"start":32,"end":32},"start":{"line":3,"column":5},"end":{"line":3,"column":5}},"reported_through":[]},"#,
        r#"{"rule":"sample-rule","code":"sample-error","severity":"error","message":"inside a character","#,
        r#""location":{"file":"notes.txt","byte_span":{"start":13,"end":14},"start":null,"end":null},"#,
        r#""reported_through":[{"file":"notes.txt","byte_span":{"start":21,"end":26},"start":{"line":2,"column":7},"end":{"line":2,"column":12}}]},"#,
        r#"{"rule":"sample-rule","code":"sample-error","severity":"error","message":"unknown source","#,
        r#""location":{"file":null,"byte_span":{"start":0,"end":1},"start":null,"end":null},"reported_through":[]},"#,
        r#"{"rule":"sample-rule","code":"sample-error","severity":"error","message":"tenth line","#,
        r#""location":{"file":"ten.txt","byte_span":{"start":63,"end":67},"start":{"line":10,"column":1},"end":{"line":10,"column":5}},"reported_through":[]}],"#,
        r#""rule_defects":[{"kind":"undeclared-code","rule":"sample-rule","code":"missing-code"}]}"#,
        "\n",
    );
    assert_eq!(render_json_report(&fixture.analyses()).unwrap(), expected);
}

#[test]
fn a_clean_complete_analysis_renders_an_empty_pretty_report_and_a_complete_json_report() {
    let project = ProjectBuilder::new().build();
    let report = AnalysisReport {
        diagnostics: Vec::new(),
        completeness: Completeness::complete(),
        rule_defects: Vec::new(),
    };
    let analysis = [ProjectAnalysis {
        project: &project,
        analysis: &report,
    }];
    assert_eq!(
        render_pretty_report(&analysis, TerminalColors::Disabled),
        ""
    );
    assert_eq!(
        render_json_report(&analysis).unwrap(),
        "{\"column_unit\":\"unicode-scalar-values\",\"complete\":true,\"reasons_for_incompleteness\":[],\"diagnostics\":[],\"rule_defects\":[]}\n"
    );
    assert!(json_report(&[]).complete);
}

#[test]
fn the_summary_line_counts_files_and_diagnostics_by_severity() {
    let fixture = fixture();
    let mut workflow = ProjectBuilder::new();
    workflow
        .add_document(
            "ci.yml",
            "on: push\n",
            actionlint_project_model::DocumentKind::Workflow,
            actionlint_project_model::DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let workflow_project = workflow.build();
    let mut single_error = fixture.ten_lines_report.clone();
    single_error.diagnostics.push(diagnostic(
        Severity::Warning,
        "sample-warning",
        location(SourceId::new(0), 0, 1),
        "one warning",
    ));
    let analysis = [ProjectAnalysis {
        project: &workflow_project,
        analysis: &single_error,
    }];
    assert_eq!(
        render_summary_line(&analysis),
        "Checked 1 file: 1 error, 1 warning, 0 information\n"
    );
    let mut many = fixture.notes_report.clone();
    many.diagnostics
        .extend(fixture.notes_report.diagnostics.clone());
    let analysis = [
        ProjectAnalysis {
            project: &workflow_project,
            analysis: &many,
        },
        ProjectAnalysis {
            project: &workflow_project,
            analysis: &fixture.ten_lines_report,
        },
    ];
    assert_eq!(
        render_summary_line(&analysis),
        "Checked 2 files: 7 errors, 2 warnings, 2 information\n"
    );
}
