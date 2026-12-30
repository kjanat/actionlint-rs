use std::collections::BTreeMap;

use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::FixSelection;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::SourceEditability;
use actionlint_diagnostics::TextEdit;
use actionlint_diagnostics::apply_text_edits;
use actionlint_diagnostics::plan_fixes;
use actionlint_diagnostics::serialized_findings::SerializedColumnUnit;
use actionlint_diagnostics::serialized_findings::SerializedDiagnostic;
use actionlint_diagnostics::serialized_findings::SerializedFix;
use actionlint_diagnostics::serialized_findings::SerializedLocation;
use actionlint_diagnostics::serialized_findings::SerializedSeverity;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use indoc::indoc;
use serde::Deserialize;
use serde_json::Value;

const REPORT: &str = include_str!("fixtures/report_of_two_files_with_fixes.json");

const WORKFLOW: &str = indoc! {"
    on: push
    permissions: {}
    jobs:
      test:
        name: Größe 🦀
        runs-on: ubuntu-latest
        steps:
          - run: echo deploy
            if: startsWith('refs/tags/', github.ref)
"};

const ACTION: &str = indoc! {"
    name: Greet
    description: Greets 🦀
    runs:
      using: node16
      main: index.js
"};

#[derive(Deserialize)]
struct Report {
    column_unit: SerializedColumnUnit,
    diagnostics: Vec<SerializedDiagnostic>,
}

struct ReportFiles(Vec<SourceText>);

impl ReportFiles {
    fn new() -> Self {
        let file = |index, name, text| SourceText::new(SourceId::new(index), name, text).unwrap();
        Self(vec![
            file(0, ".github/workflows/ci.yml", WORKFLOW),
            file(1, "greet/action.yml", ACTION),
        ])
    }

    fn location(&self, serialized: &SerializedLocation) -> Location {
        let source = self
            .0
            .iter()
            .find(|source| Some(source.name()) == serialized.file.as_deref())
            .unwrap();
        Location {
            source: source.id(),
            span: Span::new(
                ByteOffset::new(serialized.byte_span.start),
                ByteOffset::new(serialized.byte_span.end),
            )
            .unwrap(),
        }
    }

    fn fix(&self, serialized: &SerializedFix) -> Fix {
        let edits = serialized
            .edits
            .iter()
            .map(|edit| TextEdit {
                location: self.location(&edit.location),
                replacement: edit.replacement.clone(),
            })
            .collect();
        Fix::new(&serialized.title, serialized.applicability, edits).unwrap()
    }

    fn diagnostic(&self, serialized: &SerializedDiagnostic) -> Diagnostic {
        let severity = match serialized.severity {
            SerializedSeverity::Information => Severity::Information,
            SerializedSeverity::Warning => Severity::Warning,
            SerializedSeverity::Error => Severity::Error,
        };
        let statement = DiagnosticWording::stating(&serialized.message);
        let wording = match &serialized.help {
            Some(help) => statement.with_help(help),
            None => statement,
        };
        let diagnostic = Diagnostic::new(
            RuleId::from_text_with_optional_namespace(&serialized.rule).unwrap(),
            DiagnosticCode::new(&serialized.code).unwrap(),
            severity,
            self.location(&serialized.location),
            wording,
        );
        serialized
            .fixes
            .iter()
            .map(|fix| self.fix(fix))
            .fold(diagnostic, Diagnostic::with_fix)
    }

    fn changed_texts(
        &self,
        diagnostics: &[Diagnostic],
        selection: FixSelection,
    ) -> BTreeMap<&str, String> {
        plan_fixes(diagnostics, selection, |_| SourceEditability::Editable)
            .edited_sources()
            .map(|(id, edits)| {
                let source = self.0.iter().find(|source| source.id() == id).unwrap();
                (
                    source.name(),
                    apply_text_edits(source.text(), edits).unwrap(),
                )
            })
            .collect()
    }
}

#[test]
fn json_report_fixes_apply_to_report_files() {
    let report: Report = serde_json::from_str(REPORT).unwrap();
    similar_asserts::assert_eq!(
        actual: report.column_unit,
        expected: SerializedColumnUnit::UnicodeScalarValues
    );
    let files = ReportFiles::new();
    let diagnostics: Vec<Diagnostic> = report
        .diagnostics
        .iter()
        .map(|serialized| files.diagnostic(serialized))
        .collect();

    let fixed_action = ACTION.replace("node16", "node24");
    let workflow_with_safe_fixes = WORKFLOW.replace("ubuntu-latest", "ubuntu-24.04");
    let workflow_with_every_fix =
        workflow_with_safe_fixes.replace("'refs/tags/', github.ref", "github.ref, 'refs/tags/'");
    similar_asserts::assert_eq!(
        actual: files.changed_texts(&diagnostics, FixSelection::SafeFixes),
        expected: BTreeMap::from([
            (".github/workflows/ci.yml", workflow_with_safe_fixes),
            ("greet/action.yml", fixed_action.clone()),
        ])
    );
    similar_asserts::assert_eq!(
        actual: files.changed_texts(
            &diagnostics,
            FixSelection::SafeFixesAndFixesThatNeedReview
        ),
        expected: BTreeMap::from([
            (".github/workflows/ci.yml", workflow_with_every_fix),
            ("greet/action.yml", fixed_action),
        ])
    );
}

#[test]
fn json_report_diagnostics_serialize_back_to_report_json() {
    let report: Report = serde_json::from_str(REPORT).unwrap();
    let stated: Value = serde_json::from_str(REPORT).unwrap();
    let files = ReportFiles::new();
    let rebuilt: Vec<SerializedDiagnostic> = report
        .diagnostics
        .iter()
        .map(|serialized| {
            SerializedDiagnostic::new(
                &files.diagnostic(serialized),
                ColumnUnit::UnicodeScalarValues,
                |id| files.0.iter().find(|source| source.id() == id),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: serde_json::to_value(&rebuilt).unwrap(),
        expected: stated["diagnostics"].clone()
    );
}

#[test]
fn explicit_choices_round_trip_without_entering_batch_edits() {
    let report: Report =
        serde_json::from_str(&REPORT.replace("needs-review", "requires-choice")).unwrap();
    let files = ReportFiles::new();
    let diagnostic = files.diagnostic(&report.diagnostics[1]);
    let choice = &diagnostic.fixes()[0];
    similar_asserts::assert_eq!(actual: choice.applicability(), expected: FixApplicability::RequiresChoice);
    let serialized = SerializedFix::new(choice, ColumnUnit::UnicodeScalarValues, |id| {
        files.0.iter().find(|source| source.id() == id)
    });
    similar_asserts::assert_eq!(actual: serde_json::to_value(serialized).unwrap()["applicability"], expected: "requires-choice");
    for selection in [
        FixSelection::SafeFixes,
        FixSelection::SafeFixesAndFixesThatNeedReview,
    ] {
        assert!(
            files
                .changed_texts(std::slice::from_ref(&diagnostic), selection)
                .is_empty()
        );
    }
}

#[cfg(feature = "typescript")]
#[test]
fn serialized_fix_uses_the_exported_applicability_type() {
    use tsify::Tsify;
    assert!(SerializedFix::DECL.contains("applicability: FixApplicability;"));
    assert!(
        FixApplicability::DECL
            .contains(r#"type FixApplicability = "safe" | "needs-review" | "requires-choice";"#)
    );
}
