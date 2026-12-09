use actionlint_analysis_engine::AnalysisReport;
use actionlint_diagnostic::{Completeness, Diagnostic, DiagnosticCode, Location, RuleId, Severity};
use actionlint_project_model::{Project, ProjectBuilder};
use actionlint_report_rendering::{
    ProjectAnalysis, TerminalColors, json_report, render_check_summary, render_json_report,
    render_pretty_report,
};
use actionlint_rule_api::RuleDefect;
use actionlint_source_text::{ByteOffset, SourceId, Span};

const NOTES: &str = concat!("first line\n", "\t漢字 = value\r\n", "last",);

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
        r#""reasons_for_incompleteness":[{"kind":"reason","reason":"the plugin timed out","locations":[]}],"diagnostics":["#,
        r#"{"rule":"sample-rule","code":"sample-error","severity":"error","message":"value is wrong","#,
        r#""location":{"file":"notes.txt","byte_span":{"start":21,"end":26},"start":{"line":2,"column":7},"end":{"line":2,"column":12}},"reported_through":[],"fixes":[]},"#,
        r#"{"rule":"sample-rule","code":"sample-warning","severity":"warning","message":"spans lines","#,
        r#""location":{"file":"notes.txt","byte_span":{"start":3,"end":30},"start":{"line":1,"column":4},"end":{"line":3,"column":3}},"reported_through":[],"fixes":[]},"#,
        r#"{"rule":"sample-rule","code":"sample-information","severity":"information","message":"at the end","#,
        r#""location":{"file":"notes.txt","byte_span":{"start":32,"end":32},"start":{"line":3,"column":5},"end":{"line":3,"column":5}},"reported_through":[],"fixes":[]},"#,
        r#"{"rule":"sample-rule","code":"sample-error","severity":"error","message":"inside a character","#,
        r#""location":{"file":"notes.txt","byte_span":{"start":13,"end":14},"start":null,"end":null},"#,
        r#""reported_through":[{"file":"notes.txt","byte_span":{"start":21,"end":26},"start":{"line":2,"column":7},"end":{"line":2,"column":12}}],"fixes":[]},"#,
        r#"{"rule":"sample-rule","code":"sample-error","severity":"error","message":"unknown source","#,
        r#""location":{"file":null,"byte_span":{"start":0,"end":1},"start":null,"end":null},"reported_through":[],"fixes":[]},"#,
        r#"{"rule":"sample-rule","code":"sample-error","severity":"error","message":"tenth line","#,
        r#""location":{"file":"ten.txt","byte_span":{"start":63,"end":67},"start":{"line":10,"column":1},"end":{"line":10,"column":5}},"reported_through":[],"fixes":[]}],"#,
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
fn the_check_summary_counts_files_and_diagnostics_by_severity() {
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
        render_check_summary(&analysis, 0),
        "Checked 1 file: 1 error, 1 warning, 0 information\n"
    );
    assert_eq!(
        render_check_summary(&analysis, 1),
        concat!(
            "Checked 1 file: 1 error, 1 warning, 0 information\n",
            "1 finding in remote files hidden\n",
            "    help: show them with --remote-findings all\n",
        )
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
        render_check_summary(&analysis, 36),
        concat!(
            "Checked 2 files: 7 errors, 2 warnings, 2 information\n",
            "36 findings in remote files hidden\n",
            "    help: show them with --remote-findings all\n",
        )
    );
}

mod report_formats {
    use actionlint_analysis_engine::AnalysisReport;
    use actionlint_diagnostic::{
        Completeness, Diagnostic, DiagnosticCode, DiagnosticWording, Fix, FixApplicability,
        Location, RuleId, Severity, SkippedRuleNote, TextEdit,
    };
    use actionlint_project_model::{Project, ProjectBuilder};
    use actionlint_report_rendering::{
        ProjectAnalysis, REPORT_FORMATS, ReportFormat, ReportOptions, TerminalColors,
        UnknownReportFormat, render_report,
    };
    use actionlint_rule_api::RuleDefect;
    use actionlint_source_text::{ByteOffset, SourceId, Span};
    use indoc::indoc;
    use serde_json::{Value, json};

    fn location(source: SourceId, start: u32, end: u32) -> Location {
        Location {
            source,
            span: Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap(),
        }
    }

    fn fixture() -> (Project, AnalysisReport) {
        let mut builder = ProjectBuilder::new();
        let source = builder
            .add_source(
                "ci,1.yml",
                indoc! {r#"
                on: push
                name: 'a:b'
            "#},
            )
            .unwrap();
        let project = builder.build();
        let fix = Fix::new(
            "Write \"b\"",
            FixApplicability::Safe,
            vec![TextEdit {
                location: location(source, 16, 19),
                replacement: "b".to_owned(),
            }],
        )
        .unwrap();
        let report = AnalysisReport {
            diagnostics: vec![
                Diagnostic::new(
                    RuleId::new("sample-rule").unwrap(),
                    DiagnosticCode::new("sample-error").unwrap(),
                    Severity::Error,
                    location(source, 15, 20),
                    indoc! {r#"
                        value 50% wrong:
                        second line"#},
                )
                .with_reported_through(location(source, 0, 2))
                .with_fix(fix),
                Diagnostic::new(
                    RuleId::new("other-rule").unwrap(),
                    DiagnosticCode::new("other-warning").unwrap(),
                    Severity::Warning,
                    location(source, 4, 8),
                    "push",
                ),
                Diagnostic::new(
                    RuleId::new("sample-rule").unwrap(),
                    DiagnosticCode::new("sample-information").unwrap(),
                    Severity::Information,
                    location(SourceId::new(7), 0, 1),
                    "unknown source",
                ),
            ],
            completeness: Completeness::incomplete("the plugin timed out"),
            rule_defects: vec![RuleDefect::UndeclaredCode {
                rule: RuleId::new("sample-rule").unwrap(),
                code: "missing-code",
            }],
        };
        (project, report)
    }

    fn rendered(format: ReportFormat) -> String {
        let (project, report) = fixture();
        render_report(
            format,
            &[ProjectAnalysis {
                project: &project,
                analysis: &report,
            }],
            ReportOptions {
                colors: TerminalColors::Disabled,
                tool_version: "9.8.7",
            },
        )
        .unwrap()
    }

    #[test]
    fn one_skipped_reason_of_two_rules_is_one_note_with_both_places_in_every_format() {
        let mut builder = ProjectBuilder::new();
        let source = builder
            .add_source(
                "ci.yml",
                indoc! {r#"
                    steps:
                      - run: a
                      - run: b
                "#},
            )
            .unwrap();
        let project = builder.build();
        let first_step = location(source, 11, 17);
        let second_step = location(source, 22, 28);
        let reason = "cannot check the run scripts under shell \"pwsh\" in ci.yml";
        let note = |rule: &str, place: Location| SkippedRuleNote {
            rule: RuleId::new(rule).unwrap(),
            reason: reason.to_owned(),
            location: place,
        };
        let report = AnalysisReport {
            diagnostics: Vec::new(),
            completeness: Completeness::complete()
                .with_skipped_rule_note(note("shellcheck", first_step))
                .with_skipped_rule_note(note("invalid-output-file", first_step))
                .with_skipped_rule_note(note("shellcheck", second_step)),
            rule_defects: Vec::new(),
        };
        let render = |format: ReportFormat| {
            render_report(
                format,
                &[ProjectAnalysis {
                    project: &project,
                    analysis: &report,
                }],
                ReportOptions {
                    colors: TerminalColors::Disabled,
                    tool_version: "9.8.7",
                },
            )
            .unwrap()
        };
        let json: Value = serde_json::from_str(&render(ReportFormat::Json)).unwrap();
        assert_eq!(
            json["reasons_for_incompleteness"],
            json!([{
                "kind": "rules-skipped",
                "rules": ["invalid-output-file", "shellcheck"],
                "reason": reason,
                "locations": [
                    {
                        "file": "ci.yml",
                        "byte_span": { "start": 11, "end": 17 },
                        "start": { "line": 2, "column": 5 },
                        "end": { "line": 2, "column": 11 },
                    },
                    {
                        "file": "ci.yml",
                        "byte_span": { "start": 22, "end": 28 },
                        "start": { "line": 3, "column": 5 },
                        "end": { "line": 3, "column": 11 },
                    },
                ],
            }])
        );
        let sarif: Value = serde_json::from_str(&render(ReportFormat::Sarif)).unwrap();
        assert_eq!(
            sarif["runs"][0]["invocations"][0]["toolExecutionNotifications"],
            json!([{
                "level": "note",
                "message": {
                    "text": "rules invalid-output-file and shellcheck cannot check the run scripts under shell \"pwsh\" in ci.yml",
                },
                "locations": [
                    {
                        "physicalLocation": {
                            "artifactLocation": { "uri": "ci.yml" },
                            "region": { "startLine": 2, "startColumn": 5, "endLine": 2, "endColumn": 11 },
                        },
                    },
                    {
                        "physicalLocation": {
                            "artifactLocation": { "uri": "ci.yml" },
                            "region": { "startLine": 3, "startColumn": 5, "endLine": 3, "endColumn": 11 },
                        },
                    },
                ],
                "properties": { "rules": ["invalid-output-file", "shellcheck"] },
            }])
        );
        assert_eq!(
            render(ReportFormat::Pretty),
            "note: the analysis is incomplete: rules invalid-output-file and shellcheck cannot check the run scripts under shell \"pwsh\" in ci.yml\n"
        );
    }

    #[test]
    fn formats_parse_from_their_names() {
        for format in REPORT_FORMATS {
            assert_eq!(format.name().parse::<ReportFormat>(), Ok(format));
            assert_eq!(format.to_string(), format.name());
        }
        assert_eq!(
            "xml".parse::<ReportFormat>(),
            Err(UnknownReportFormat("xml".to_owned()))
        );
        let structured: Vec<ReportFormat> = REPORT_FORMATS
            .into_iter()
            .filter(|format| format.is_structured())
            .collect();
        assert_eq!(
            structured,
            [
                ReportFormat::Json,
                ReportFormat::JsonLines,
                ReportFormat::Sarif
            ]
        );
    }

    #[test]
    fn line_formats_print_one_line_per_diagnostic() {
        let expected = concat!(
            "ci,1.yml:2:7: error: value 50% wrong:\n",
            "second line [sample-rule/sample-error]\n",
            "ci,1.yml:1:5: warning: push [other-rule/other-warning]\n",
            "<source 7>: information: unknown source [sample-rule/sample-information]\n",
        );
        assert_eq!(rendered(ReportFormat::Text), expected);
        assert_eq!(
            rendered(ReportFormat::OneLine),
            concat!(
                "ci,1.yml:2:7: error: value 50% wrong: second line [sample-rule/sample-error]\n",
                "ci,1.yml:1:5: warning: push [other-rule/other-warning]\n",
                "<source 7>: information: unknown source [sample-rule/sample-information]\n",
            )
        );
        assert_eq!(
            rendered(ReportFormat::Gcc),
            expected.replace(": information:", ": note:")
        );
    }

    #[test]
    fn github_annotations_escape_data_and_properties() {
        assert_eq!(
            rendered(ReportFormat::GitHubAnnotations),
            concat!(
                "::error title=sample-rule%3A sample error,file=ci%2C1.yml,line=2,endLine=2,col=7,endColumn=12::",
                "value 50%25 wrong:%0A",
                "second line%0A",
                "%0A",
                "fix: Write \"b\"%0A",
                "  b%0A",
                "%0A",
                "reported through:%0A",
                "  ci,1.yml:1:1\n",
                "::warning title=other-rule%3A other warning,file=ci%2C1.yml,line=1,endLine=1,col=5,endColumn=9::push\n",
                "::notice title=sample-rule%3A sample information::unknown source\n",
            )
        );
    }

    struct SampleFinding<'text> {
        severity: Severity,
        start: u32,
        end: u32,
        wording: DiagnosticWording,
        code: &'text str,
    }

    fn sample_error(start: u32, end: u32, statement: &str) -> SampleFinding<'static> {
        SampleFinding {
            severity: Severity::Error,
            start,
            end,
            wording: DiagnosticWording::stating(statement),
            code: "sample-error",
        }
    }

    fn rendered_sample_findings(
        format: ReportFormat,
        workflow: &str,
        findings: Vec<SampleFinding<'_>>,
    ) -> String {
        let mut builder = ProjectBuilder::new();
        let source = builder.add_source("ci.yml", workflow).unwrap();
        let project = builder.build();
        let report = AnalysisReport {
            diagnostics: findings
                .into_iter()
                .map(|finding| {
                    Diagnostic::new(
                        RuleId::new("sample-rule").unwrap(),
                        DiagnosticCode::new(finding.code).unwrap(),
                        finding.severity,
                        location(source, finding.start, finding.end),
                        finding.wording,
                    )
                })
                .collect(),
            completeness: Completeness::complete(),
            rule_defects: Vec::new(),
        };
        render_report(
            format,
            &[ProjectAnalysis {
                project: &project,
                analysis: &report,
            }],
            ReportOptions {
                colors: TerminalColors::Disabled,
                tool_version: "9.8.7",
            },
        )
        .unwrap()
    }

    fn rendered_github_annotations(workflow: &str, findings: Vec<SampleFinding<'_>>) -> String {
        rendered_sample_findings(ReportFormat::GitHubAnnotations, workflow, findings)
    }

    fn rendered_finding_with_a_help_text(format: ReportFormat) -> String {
        let finding = SampleFinding {
            wording: DiagnosticWording::stating("the condition is always true")
                .with_help("remove it"),
            ..sample_error(4, 8, "")
        };
        rendered_sample_findings(format, "on: push\n", vec![finding])
    }

    #[test]
    fn the_text_report_prints_the_help_text_on_its_own_line() {
        assert_eq!(
            rendered_finding_with_a_help_text(ReportFormat::Text),
            concat!(
                "ci.yml:1:5: error: the condition is always true [sample-rule/sample-error]\n",
                "    help: remove it\n",
            )
        );
    }

    #[test]
    fn the_oneline_report_prints_one_line_for_a_finding_and_leaves_the_help_text_out() {
        assert_eq!(
            rendered_finding_with_a_help_text(ReportFormat::OneLine),
            "ci.yml:1:5: error: the condition is always true [sample-rule/sample-error]\n"
        );
    }

    #[test]
    fn the_gcc_report_prints_the_help_text_as_a_note_at_the_same_position() {
        assert_eq!(
            rendered_finding_with_a_help_text(ReportFormat::Gcc),
            concat!(
                "ci.yml:1:5: error: the condition is always true [sample-rule/sample-error]\n",
                "ci.yml:1:5: note: remove it\n",
            )
        );
    }

    #[test]
    fn the_pretty_report_prints_the_help_text_under_the_excerpt() {
        assert_eq!(
            rendered_finding_with_a_help_text(ReportFormat::Pretty),
            concat!(
                "ci.yml:1:5: error: the condition is always true [sample-rule/sample-error]\n",
                "  |\n",
                "1 | on: push\n",
                "  |     ^^^^\n",
                "  = help: remove it\n",
                "\n",
            )
        );
    }

    #[test]
    fn the_json_report_has_a_help_field_and_the_sarif_report_adds_the_help_as_a_paragraph() {
        let json: serde_json::Value =
            serde_json::from_str(&rendered_finding_with_a_help_text(ReportFormat::Json)).unwrap();
        let diagnostic = &json["diagnostics"][0];
        assert_eq!(diagnostic["message"], "the condition is always true");
        assert_eq!(diagnostic["help"], "remove it");
        let sarif: serde_json::Value =
            serde_json::from_str(&rendered_finding_with_a_help_text(ReportFormat::Sarif)).unwrap();
        let result = &sarif["runs"][0]["results"][0];
        assert_eq!(
            result["message"]["text"],
            concat!("the condition is always true\n", "\n", "help: remove it")
        );
        assert_eq!(result["properties"]["help"], "remove it");
    }

    fn rendered_github_annotations_of_one_finding(
        workflow: &str,
        start: u32,
        end: u32,
        message: &str,
    ) -> String {
        rendered_github_annotations(workflow, vec![sample_error(start, end, message)])
    }

    #[test]
    fn a_github_annotation_shows_the_help_text_in_its_own_block() {
        let finding = SampleFinding {
            wording: DiagnosticWording::stating("the condition is always true")
                .with_help("remove it"),
            ..sample_error(4, 8, "")
        };
        assert_eq!(
            rendered_github_annotations("on: push\n", vec![finding]),
            concat!(
                "::error title=sample-rule%3A sample error,file=ci.yml,line=1,endLine=1,col=5,endColumn=9::",
                "the condition is always true%0A",
                "%0A",
                "help: remove it\n",
            )
        );
    }

    #[test]
    fn findings_that_github_shows_under_one_line_share_one_annotation() {
        let workflow = indoc! {r#"
            on: push
            name: ci
        "#};
        let findings = vec![
            sample_error(0, 2, "first on line 1"),
            sample_error(9, 13, "on line 2"),
            sample_error(4, 8, "second on line 1"),
            SampleFinding {
                severity: Severity::Warning,
                code: "sample-warning",
                ..sample_error(4, 8, "a warning on line 1")
            },
        ];
        assert_eq!(
            rendered_github_annotations(workflow, findings),
            concat!(
                "::error title=2 findings,file=ci.yml,line=1,endLine=1,col=1,endColumn=9::",
                "sample-rule: sample error%0A",
                "first on line 1%0A",
                "%0A",
                "sample-rule: sample error%0A",
                "second on line 1\n",
                "::error title=sample-rule%3A sample error,file=ci.yml,line=2,endLine=2,col=1,endColumn=5::on line 2\n",
                "::warning title=sample-rule%3A sample warning,file=ci.yml,line=1,endLine=1,col=5,endColumn=9::a warning on line 1\n",
            )
        );
    }

    #[test]
    fn the_tenth_error_annotation_lists_the_errors_past_the_nine_that_github_shows() {
        let workflow = "line\n".repeat(12);
        let findings = (0..12)
            .map(|line: u32| SampleFinding {
                wording: DiagnosticWording::stating(format!("error {}", line + 1))
                    .with_help("fix it"),
                ..sample_error(line * 5, line * 5 + 4, "")
            })
            .collect();
        let rendered = rendered_github_annotations(&workflow, findings);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), 10);
        assert_eq!(
            lines[8],
            "::error title=sample-rule%3A sample error,file=ci.yml,line=9,endLine=9,col=1,endColumn=5::error 9%0A%0Ahelp: fix it"
        );
        assert_eq!(
            lines[9],
            concat!(
                "::error title=3 more errors that GitHub shows no annotation for::",
                "ci.yml:10:1: sample-rule: sample error: error 10%0A",
                "ci.yml:11:1: sample-rule: sample error: error 11%0A",
                "ci.yml:12:1: sample-rule: sample error: error 12",
            )
        );
    }

    #[test]
    fn a_github_annotation_breaks_a_long_message_line_between_words_at_120_columns() {
        let message = concat!(
            "the runner pastes this value into the script text, where its characters may change ",
            "the script's syntax, also inside quotes, since the runner substitutes it before the ",
            "shell reads the quotes",
        );
        assert_eq!(
            rendered_github_annotations_of_one_finding("on: push\n", 4, 8, message),
            concat!(
                "::error title=sample-rule%3A sample error,file=ci.yml,line=1,endLine=1,col=5,endColumn=9::",
                "the runner pastes this value into the script text, where its characters may change the script's syntax, also inside%0A",
                "quotes, since the runner substitutes it before the shell reads the quotes\n",
            )
        );
    }

    #[test]
    fn a_github_annotation_over_several_lines_names_both_lines_and_no_column() {
        let workflow = indoc! {r#"
            on: push
            name: ci
        "#};
        assert_eq!(
            rendered_github_annotations_of_one_finding(workflow, 4, 13, "two lines"),
            "::error title=sample-rule%3A sample error,file=ci.yml,line=1,endLine=2::two lines\n"
        );
    }

    #[test]
    fn json_lines_print_each_diagnostic_and_a_summary() {
        assert_eq!(
            rendered(ReportFormat::JsonLines),
            indoc! {r#"
                {"type":"diagnostic","rule":"sample-rule","code":"sample-error","severity":"error","message":"value 50% wrong:\nsecond line","location":{"file":"ci,1.yml","byte_span":{"start":15,"end":20},"start":{"line":2,"column":7},"end":{"line":2,"column":12}},"reported_through":[{"file":"ci,1.yml","byte_span":{"start":0,"end":2},"start":{"line":1,"column":1},"end":{"line":1,"column":3}}],"fixes":[{"title":"Write \"b\"","applicability":"safe","edits":[{"location":{"file":"ci,1.yml","byte_span":{"start":16,"end":19},"start":{"line":2,"column":8},"end":{"line":2,"column":11}},"replacement":"b"}]}]}
                {"type":"diagnostic","rule":"other-rule","code":"other-warning","severity":"warning","message":"push","location":{"file":"ci,1.yml","byte_span":{"start":4,"end":8},"start":{"line":1,"column":5},"end":{"line":1,"column":9}},"reported_through":[],"fixes":[]}
                {"type":"diagnostic","rule":"sample-rule","code":"sample-information","severity":"information","message":"unknown source","location":{"file":null,"byte_span":{"start":0,"end":1},"start":null,"end":null},"reported_through":[],"fixes":[]}
                {"type":"summary","column_unit":"unicode-scalar-values","complete":false,"reasons_for_incompleteness":[{"kind":"reason","reason":"the plugin timed out","locations":[]}],"rule_defects":[{"kind":"undeclared-code","rule":"sample-rule","code":"missing-code"}]}
            "#}
        );
    }

    #[test]
    fn sarif_follows_version_2_1_0() {
        assert_eq!(
            rendered(ReportFormat::Sarif),
            "{\"$schema\":\"https://json.schemastore.org/sarif-2.1.0.json\",\"runs\":[{\"columnKind\":\"unicodeCodePoints\",\"invocations\":[{\"executionSuccessful\":true,\"toolExecutionNotifications\":[{\"level\":\"note\",\"message\":{\"text\":\"the plugin timed out\"}}]}],\"results\":[{\"fixes\":[{\"artifactChanges\":[{\"artifactLocation\":{\"uri\":\"ci,1.yml\"},\"replacements\":[{\"deletedRegion\":{\"endColumn\":11,\"endLine\":2,\"startColumn\":8,\"startLine\":2},\"insertedContent\":{\"text\":\"b\"}}]}],\"description\":{\"text\":\"Write \\\"b\\\"\"}}],\"level\":\"error\",\"locations\":[{\"physicalLocation\":{\"artifactLocation\":{\"uri\":\"ci,1.yml\"},\"region\":{\"endColumn\":12,\"endLine\":2,\"startColumn\":7,\"startLine\":2}}}],\"message\":{\"text\":\"value 50% wrong:\\nsecond line\"},\"properties\":{\"code\":\"sample-error\"},\"relatedLocations\":[{\"physicalLocation\":{\"artifactLocation\":{\"uri\":\"ci,1.yml\"},\"region\":{\"endColumn\":3,\"endLine\":1,\"startColumn\":1,\"startLine\":1}}}],\"ruleId\":\"sample-rule\",\"ruleIndex\":1},{\"level\":\"warning\",\"locations\":[{\"physicalLocation\":{\"artifactLocation\":{\"uri\":\"ci,1.yml\"},\"region\":{\"endColumn\":9,\"endLine\":1,\"startColumn\":5,\"startLine\":1}}}],\"message\":{\"text\":\"push\"},\"properties\":{\"code\":\"other-warning\"},\"ruleId\":\"other-rule\",\"ruleIndex\":0},{\"level\":\"note\",\"locations\":[],\"message\":{\"text\":\"unknown source\"},\"properties\":{\"code\":\"sample-information\"},\"ruleId\":\"sample-rule\",\"ruleIndex\":1}],\"tool\":{\"driver\":{\"name\":\"actionlint\",\"rules\":[{\"id\":\"other-rule\"},{\"id\":\"sample-rule\"}],\"version\":\"9.8.7\"}}}],\"version\":\"2.1.0\"}\n"
        );
    }

    #[test]
    fn json_reports_carry_fixes() {
        assert_eq!(
            rendered(ReportFormat::Json),
            "{\"column_unit\":\"unicode-scalar-values\",\"complete\":false,\"reasons_for_incompleteness\":[{\"kind\":\"reason\",\"reason\":\"the plugin timed out\",\"locations\":[]}],\"diagnostics\":[{\"rule\":\"sample-rule\",\"code\":\"sample-error\",\"severity\":\"error\",\"message\":\"value 50% wrong:\\nsecond line\",\"location\":{\"file\":\"ci,1.yml\",\"byte_span\":{\"start\":15,\"end\":20},\"start\":{\"line\":2,\"column\":7},\"end\":{\"line\":2,\"column\":12}},\"reported_through\":[{\"file\":\"ci,1.yml\",\"byte_span\":{\"start\":0,\"end\":2},\"start\":{\"line\":1,\"column\":1},\"end\":{\"line\":1,\"column\":3}}],\"fixes\":[{\"title\":\"Write \\\"b\\\"\",\"applicability\":\"safe\",\"edits\":[{\"location\":{\"file\":\"ci,1.yml\",\"byte_span\":{\"start\":16,\"end\":19},\"start\":{\"line\":2,\"column\":8},\"end\":{\"line\":2,\"column\":11}},\"replacement\":\"b\"}]}]},{\"rule\":\"other-rule\",\"code\":\"other-warning\",\"severity\":\"warning\",\"message\":\"push\",\"location\":{\"file\":\"ci,1.yml\",\"byte_span\":{\"start\":4,\"end\":8},\"start\":{\"line\":1,\"column\":5},\"end\":{\"line\":1,\"column\":9}},\"reported_through\":[],\"fixes\":[]},{\"rule\":\"sample-rule\",\"code\":\"sample-information\",\"severity\":\"information\",\"message\":\"unknown source\",\"location\":{\"file\":null,\"byte_span\":{\"start\":0,\"end\":1},\"start\":null,\"end\":null},\"reported_through\":[],\"fixes\":[]}],\"rule_defects\":[{\"kind\":\"undeclared-code\",\"rule\":\"sample-rule\",\"code\":\"missing-code\"}]}\n"
        );
    }

    #[test]
    fn invalid_fix_defects_name_the_rule_and_the_defect() {
        let project = ProjectBuilder::new().build();
        let report = AnalysisReport {
            diagnostics: Vec::new(),
            completeness: Completeness::complete(),
            rule_defects: vec![RuleDefect::InvalidFix {
                rule: RuleId::new("sample-rule").unwrap(),
                defect: actionlint_diagnostic::InvalidFix::NoEdits,
            }],
        };
        let analyses = [ProjectAnalysis {
            project: &project,
            analysis: &report,
        }];
        let options = ReportOptions {
            colors: TerminalColors::Disabled,
            tool_version: "9.8.7",
        };
        assert_eq!(
            render_report(ReportFormat::Pretty, &analyses, options).unwrap(),
            "rule defect: rule sample-rule proposed an invalid fix: a fix needs at least one edit\n"
        );
        assert_eq!(
            render_report(ReportFormat::Json, &analyses, options).unwrap(),
            "{\"column_unit\":\"unicode-scalar-values\",\"complete\":true,\"reasons_for_incompleteness\":[],\"diagnostics\":[],\"rule_defects\":[{\"kind\":\"invalid-fix\",\"rule\":\"sample-rule\",\"defect\":\"a fix needs at least one edit\"}]}\n"
        );
    }
}

mod findings_reported_without_blocking {
    use actionlint_analysis_engine::AnalysisReport;
    use actionlint_diagnostic::{
        Blocking, Completeness, Diagnostic, DiagnosticCode, Location, RuleId, Severity,
    };
    use actionlint_project_model::{DocumentKind, DocumentRole, Project, ProjectBuilder};
    use actionlint_report_rendering::{
        ProjectAnalysis, ReportFormat, ReportOptions, TerminalColors, render_check_summary,
        render_report,
    };
    use actionlint_source_text::{ByteOffset, SourceId, Span};

    fn location(source: SourceId, start: u32, end: u32) -> Location {
        Location {
            source,
            span: Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap(),
        }
    }

    fn finding(severity: Severity, code: &str, at: Location, blocking: Blocking) -> Diagnostic {
        Diagnostic::new(
            RuleId::new("sample-rule").unwrap(),
            DiagnosticCode::new(code).unwrap(),
            severity,
            at,
            code,
        )
        .with_blocking(blocking)
    }

    fn fixture() -> (Project, AnalysisReport) {
        let mut builder = ProjectBuilder::new();
        let source = builder
            .add_document(
                "ci.yml",
                "on: push\n",
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap()
            .source();
        let project = builder.build();
        let report = AnalysisReport {
            diagnostics: vec![
                finding(
                    Severity::Error,
                    "blocking-error",
                    location(source, 0, 2),
                    Blocking::BlocksTheCheck,
                ),
                finding(
                    Severity::Error,
                    "dependency-error",
                    location(source, 4, 8),
                    Blocking::ReportedWithoutBlocking,
                ),
                finding(
                    Severity::Warning,
                    "dependency-warning",
                    location(source, 4, 8),
                    Blocking::ReportedWithoutBlocking,
                ),
                finding(
                    Severity::Information,
                    "dependency-information",
                    location(source, 4, 8),
                    Blocking::ReportedWithoutBlocking,
                ),
            ],
            completeness: Completeness::complete(),
            rule_defects: Vec::new(),
        };
        (project, report)
    }

    fn rendered(format: ReportFormat, colors: TerminalColors) -> String {
        let (project, report) = fixture();
        render_report(
            format,
            &[ProjectAnalysis {
                project: &project,
                analysis: &report,
            }],
            ReportOptions {
                colors,
                tool_version: "9.8.7",
            },
        )
        .unwrap()
    }

    #[test]
    fn the_pretty_report_marks_each_finding_reported_without_blocking() {
        assert_eq!(
            rendered(ReportFormat::Pretty, TerminalColors::Disabled),
            concat!(
                "ci.yml:1:1: error: blocking-error [sample-rule/blocking-error]\n",
                "  |\n",
                "1 | on: push\n",
                "  | ^^\n",
                "\n",
                "ci.yml:1:5: error (non-blocking): dependency-error [sample-rule/dependency-error]\n",
                "  |\n",
                "1 | on: push\n",
                "  |     ^^^^\n",
                "\n",
                "ci.yml:1:5: warning (non-blocking): dependency-warning [sample-rule/dependency-warning]\n",
                "  |\n",
                "1 | on: push\n",
                "  |     ^^^^\n",
                "\n",
                "ci.yml:1:5: information (non-blocking): dependency-information [sample-rule/dependency-information]\n",
                "  |\n",
                "1 | on: push\n",
                "  |     ^^^^\n",
                "\n",
            )
        );
        let colored = rendered(ReportFormat::Pretty, TerminalColors::Enabled);
        assert!(
            colored.starts_with(
                "\x1b[1mci.yml:1:1\x1b[0m: \x1b[1;31merror\x1b[0m: blocking-error \x1b[2m[sample-rule/blocking-error]\x1b[0m\n"
            ),
            "{colored}"
        );
        assert!(
            colored.contains(
                "\x1b[1mci.yml:1:5\x1b[0m: \x1b[1;31merror\x1b[0m \x1b[2m(non-blocking)\x1b[0m: dependency-error \x1b[2m[sample-rule/dependency-error]\x1b[0m\n"
            ),
            "{colored}"
        );
    }

    #[test]
    fn text_and_oneline_reports_mark_each_finding_reported_without_blocking() {
        let expected = concat!(
            "ci.yml:1:1: error: blocking-error [sample-rule/blocking-error]\n",
            "ci.yml:1:5: error (non-blocking): dependency-error [sample-rule/dependency-error]\n",
            "ci.yml:1:5: warning (non-blocking): dependency-warning [sample-rule/dependency-warning]\n",
            "ci.yml:1:5: information (non-blocking): dependency-information [sample-rule/dependency-information]\n",
        );
        assert_eq!(
            rendered(ReportFormat::Text, TerminalColors::Disabled),
            expected
        );
        assert_eq!(
            rendered(ReportFormat::OneLine, TerminalColors::Disabled),
            expected
        );
    }

    #[test]
    fn the_gcc_report_writes_an_error_reported_without_blocking_as_a_warning() {
        assert_eq!(
            rendered(ReportFormat::Gcc, TerminalColors::Disabled),
            concat!(
                "ci.yml:1:1: error: blocking-error [sample-rule/blocking-error]\n",
                "ci.yml:1:5: warning: dependency-error [sample-rule/dependency-error, non-blocking]\n",
                "ci.yml:1:5: warning: dependency-warning [sample-rule/dependency-warning, non-blocking]\n",
                "ci.yml:1:5: note: dependency-information [sample-rule/dependency-information, non-blocking]\n",
            )
        );
    }

    #[test]
    fn github_annotations_write_an_error_reported_without_blocking_as_a_warning() {
        assert_eq!(
            rendered(ReportFormat::GitHubAnnotations, TerminalColors::Disabled),
            concat!(
                "::error title=sample-rule%3A blocking error,file=ci.yml,line=1,endLine=1,col=1,endColumn=3::blocking-error\n",
                "::warning title=2 findings,file=ci.yml,line=1,endLine=1,col=5,endColumn=9::",
                "sample-rule: dependency error (non-blocking)%0A",
                "dependency-error%0A",
                "%0A",
                "sample-rule: dependency warning (non-blocking)%0A",
                "dependency-warning\n",
                "::notice title=sample-rule%3A dependency information (non-blocking),file=ci.yml,line=1,endLine=1,col=5,endColumn=9::dependency-information\n",
            )
        );
    }

    #[test]
    fn sarif_keeps_the_level_and_marks_blocking_in_the_property_bag() {
        let report: serde_json::Value =
            serde_json::from_str(&rendered(ReportFormat::Sarif, TerminalColors::Disabled)).unwrap();
        let results: Vec<(String, String)> = report["runs"][0]["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|result| {
                (
                    result["level"].as_str().unwrap().to_owned(),
                    result["properties"].to_string(),
                )
            })
            .collect();
        assert_eq!(
            results,
            [
                ("error", r#"{"code":"blocking-error"}"#),
                (
                    "error",
                    r#"{"blocking":"reported-without-blocking","code":"dependency-error"}"#
                ),
                (
                    "warning",
                    r#"{"blocking":"reported-without-blocking","code":"dependency-warning"}"#
                ),
                (
                    "note",
                    r#"{"blocking":"reported-without-blocking","code":"dependency-information"}"#
                ),
            ]
            .map(|(level, properties)| (level.to_owned(), properties.to_owned()))
        );
    }

    #[test]
    fn json_and_json_lines_reports_mark_each_finding_reported_without_blocking() {
        for format in [ReportFormat::Json, ReportFormat::JsonLines] {
            let text = rendered(format, TerminalColors::Disabled);
            let diagnostics: Vec<serde_json::Value> = match format {
                ReportFormat::Json => {
                    serde_json::from_str::<serde_json::Value>(&text).unwrap()["diagnostics"]
                        .as_array()
                        .unwrap()
                        .clone()
                }
                ReportFormat::Pretty
                | ReportFormat::Text
                | ReportFormat::OneLine
                | ReportFormat::Gcc
                | ReportFormat::JsonLines
                | ReportFormat::Sarif
                | ReportFormat::GitHubAnnotations => text
                    .lines()
                    .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                    .filter(|record| record["type"] == "diagnostic")
                    .collect(),
            };
            let blocking: Vec<Option<&str>> = diagnostics
                .iter()
                .map(|diagnostic| diagnostic["blocking"].as_str())
                .collect();
            assert_eq!(
                blocking,
                [
                    None,
                    Some("reported-without-blocking"),
                    Some("reported-without-blocking"),
                    Some("reported-without-blocking"),
                ],
                "{format}"
            );
        }
    }

    #[test]
    fn the_check_summary_counts_findings_reported_without_blocking_separately() {
        let (project, report) = fixture();
        assert_eq!(
            render_check_summary(
                &[ProjectAnalysis {
                    project: &project,
                    analysis: &report,
                }],
                0
            ),
            concat!(
                "Checked 1 file: 1 error, 0 warnings, 0 information\n",
                "non-blocking: 1 error, 1 warning, 1 information\n",
            )
        );
    }
}
