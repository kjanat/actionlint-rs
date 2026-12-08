use actionlint_analysis_engine::analyze;
use actionlint_diagnostic::Severity;
use actionlint_project_model::{DocumentKind, DocumentRole, ProjectBuilder, ProjectDocument};
use actionlint_rule_api::{
    DocumentFile, Reporter, Rule, RuleCode, RuleContext, RuleDefect, RuleMetadata, RuleSet,
};

const FILE_CODE: RuleCode = RuleCode {
    name: "file",
    default_severity: Severity::Information,
};

const UNDECLARED: RuleCode = RuleCode {
    name: "undeclared",
    default_severity: Severity::Error,
};

struct ReportsFilesBackwards;

impl Rule for ReportsFilesBackwards {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reports-files",
        description: "test rule",
        codes: &[&FILE_CODE],
    };

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let span = subject.source().full_span();
        report.report(&FILE_CODE, span, "second");
        report.report(&FILE_CODE, span, "first");
        if subject.source().name() == "broken.yml" {
            report.report(&UNDECLARED, span, "never reported");
        }
    }
}

#[test]
fn the_report_merges_syntax_and_rule_diagnostics_in_source_order() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "clean.yml",
            "on: push\n",
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder
        .add_document(
            "broken.yml",
            "on: [push\n",
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder
        .add_document(
            "empty.yml",
            "",
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let project = builder.build();
    let rules = RuleSet::new().with_rule(ReportsFilesBackwards).unwrap();
    let report = analyze(&project, &rules);
    let described: Vec<(u32, &str, &str)> = report
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.origin().source.index(),
                diagnostic.rule().as_str(),
                diagnostic.message(),
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            (0, "reports-files", "first"),
            (0, "reports-files", "second"),
            (1, "reports-files", "first"),
            (1, "reports-files", "second"),
            (1, "syntax-check", "flow collection is never closed"),
            (2, "reports-files", "first"),
            (2, "reports-files", "second"),
        ]
    );
    assert_eq!(
        report.completeness.reasons_for_incompleteness(),
        ["the source holds no YAML document"]
    );
    assert_eq!(
        report.rule_defects,
        [RuleDefect::UndeclaredCode {
            rule: actionlint_diagnostic::RuleId::new("reports-files").unwrap(),
            code: "undeclared",
        }]
    );
}
