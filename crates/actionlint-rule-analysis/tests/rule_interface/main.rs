use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use actionlint_diagnostic::DiagnosticCode;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::IncompleteRuleAnalysis;
use actionlint_diagnostic::InvalidFix;
use actionlint_diagnostic::InvalidIdentifier;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::ReportedText;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::Severity;
use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::ReferenceUnavailability;
use actionlint_project_model::UnavailableReference;
use actionlint_project_model::UsesLocation;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSiteId;
use actionlint_project_model::cancellation::AnalysisCancellationRequester;
use actionlint_project_model::cancellation::AnalysisCancelled;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_rule_analysis::rule_declarations::CodeDeclaration;
use actionlint_rule_analysis::rule_declarations::DeclaredCode;
use actionlint_rule_analysis::rule_declarations::DeclaredCodeFamily;
use actionlint_rule_analysis::rule_declarations::InvalidRuleDeclaration;
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_rule_analysis::rule_defects::RuleDefect;
use actionlint_rule_analysis::rule_interface::GithubReading;
use actionlint_rule_analysis::rule_interface::NotACallSite;
use actionlint_rule_analysis::rule_interface::NothingInherited;
use actionlint_rule_analysis::rule_interface::NothingPrecedes;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Resolution;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleCodeFamily;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_interface::ScopeOwner;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subject_descriptions::SUBJECTS;
use actionlint_rule_analysis::subject_descriptions::subject_description;
use actionlint_rule_analysis::subjects::DocumentFile;
use actionlint_rule_analysis::subjects::Step;
use actionlint_rule_analysis::subjects::UsesStep;
use actionlint_rule_analysis::subjects::UsesStepView;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

const FIRST: RuleCode = RuleCode::new("first-code", Severity::Warning)
    .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

const UNDECLARED: RuleCode = RuleCode::new("undeclared-code", Severity::Error);

struct ReportsEveryFile;

impl Rule for ReportsEveryFile {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata::new("reports-every-file", "test rule", &[&FIRST]);

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        similar_asserts::assert_eq!(actual: context.scope().owner, expected: ScopeOwner::DocumentFile);
        similar_asserts::assert_eq!(actual: context.scope().document.id(), expected: subject.id());
        similar_asserts::assert_eq!(actual: *context.inherited(), expected: NothingInherited);
        similar_asserts::assert_eq!(actual: context.preceding(), expected: NothingPrecedes);
        similar_asserts::assert_eq!(actual: context.callee(), expected: NotACallSite);
        similar_asserts::assert_eq!(actual: context.project().documents().len(), expected: 2);
        report.report(
            &FIRST,
            subject.source().full_span(),
            subject.source().name(),
        );
        report.report(&UNDECLARED, subject.source().full_span(), "never reported");
    }
}

macro_rules! declared_rule {
    ($name:ident, $id:expr, $codes:expr) => {
        struct $name;

        impl Rule for $name {
            type Subject = DocumentFile;

            const METADATA: RuleMetadata = RuleMetadata::new($id, "test rule", $codes);

            fn check<'project>(
                &self,
                _subject: &&'project ProjectDocument,
                _context: &RuleContext<'project, DocumentFile>,
                _report: &mut Reporter,
            ) {
            }
        }
    };
}

const BAD_CODE: RuleCode = RuleCode::new("-bad", Severity::Error);

declared_rule!(InvalidId, "Invalid", &[]);
declared_rule!(InvalidCode, "invalid-code", &[&BAD_CODE]);
declared_rule!(DuplicateCode, "duplicate-code", &[&FIRST, &FIRST]);
declared_rule!(SameIdAsReportsEveryFile, "reports-every-file", &[]);

#[test]
fn a_rule_runs_on_every_occurrence_of_its_subject() {
    let mut builder = ProjectBuilder::new();
    for (name, kind) in [
        ("workflow.yml", DocumentKind::Workflow),
        ("action.yml", DocumentKind::ActionManifest),
    ] {
        builder
            .add_document(name, "{}\n", kind, DocumentRole::DeclaredByCaller(kind))
            .unwrap();
    }
    let project = builder.build();
    let rules = RuleSet::new().with_rule(ReportsEveryFile).unwrap();
    let declarations = rules.declarations();
    similar_asserts::assert_eq!(actual: declarations.len(), expected: 1);
    let declaration = &declarations[0];
    similar_asserts::assert_eq!(actual: declaration.id().as_str(), expected: "reports-every-file");
    similar_asserts::assert_eq!(actual: declaration.description(), expected: "test rule");
    similar_asserts::assert_eq!(actual: declaration.subject(), expected: "DocumentFile");
    let mut first_code = DeclaredCode::new(
        DiagnosticCode::new("first-code").unwrap(),
        Severity::Warning,
    );
    first_code.github_rejection = Some(GithubRejection::WhereGithubEvaluatesThePlace);
    similar_asserts::assert_eq!(actual: declaration.codes(), expected: [first_code]);
    similar_asserts::assert_eq!(
        actual: declaration.code_declaration("first-code"),
        expected: declaration.codes().first().map(CodeDeclaration::Fixed)
    );
    similar_asserts::assert_eq!(actual: declaration.code_declaration("undeclared-code"), expected: None);
    let run = rules.run(&CallGraphAndTypedExpressions::new(&project));
    let messages: Vec<&str> = run
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message())
        .collect();
    similar_asserts::assert_eq!(actual: messages, expected: ["workflow.yml", "action.yml"]);
    let declared: Vec<(&str, &str, Severity)> = run
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.rule().as_str(),
                diagnostic.code().as_str(),
                diagnostic.severity(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: declared,
        expected: [
            ("reports-every-file", "first-code", Severity::Warning),
            ("reports-every-file", "first-code", Severity::Warning),
        ]
    );
    similar_asserts::assert_eq!(
        actual: run.diagnostics[1].origin().source,
        expected: project.documents()[1].id().source()
    );
    let undeclared = RuleDefect::UndeclaredCode {
        rule: RuleId::new("reports-every-file").unwrap(),
        code: "undeclared-code".to_owned(),
    };
    similar_asserts::assert_eq!(actual: run.defects, expected: [undeclared.clone(), undeclared]);
}

#[test]
fn rule_sets_reject_invalid_declarations() {
    similar_asserts::assert_eq!(
        actual: RuleSet::new().with_rule(InvalidId).err(),
        expected: Some(InvalidRuleDeclaration::InvalidRuleId(InvalidIdentifier {
            kind: "rule id",
            text: "Invalid".to_owned(),
        }))
    );
    similar_asserts::assert_eq!(
        actual: RuleSet::new().with_rule(InvalidCode).err(),
        expected: Some(InvalidRuleDeclaration::InvalidCode(InvalidIdentifier {
            kind: "diagnostic code",
            text: "-bad".to_owned(),
        }))
    );
    similar_asserts::assert_eq!(
        actual: RuleSet::new()
            .with_rule(DuplicateCode)
            .err()
            .map(|error| error.to_string()),
        expected: Some("rule duplicate-code declares code first-code twice".to_owned())
    );
    let same_id_twice = RuleSet::new()
        .with_rule(ReportsEveryFile)
        .unwrap()
        .with_rule(SameIdAsReportsEveryFile)
        .err();
    similar_asserts::assert_eq!(
        actual: same_id_twice.clone(),
        expected: Some(InvalidRuleDeclaration::DuplicateRuleId(
            RuleId::new("reports-every-file").unwrap()
        ))
    );
    similar_asserts::assert_eq!(
        actual: same_id_twice.map(|error| error.to_string()),
        expected: Some("rule reports-every-file is declared twice".to_owned())
    );
}

#[test]
fn a_rule_declaration_built_at_run_time_rejects_a_code_declared_twice() {
    let id = RuleId::new("built-at-run-time").unwrap();
    let code = DeclaredCode::new(DiagnosticCode::new("only-code").unwrap(), Severity::Error);
    let declaration = RuleDeclaration::new(
        id.clone(),
        "described",
        "Step",
        vec![code.clone()],
        Vec::new(),
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: declaration.subject(), expected: "Step");
    let error = RuleDeclaration::new(
        id.clone(),
        "described",
        "Step",
        vec![code.clone(), code],
        Vec::new(),
    )
    .unwrap_err();
    similar_asserts::assert_eq!(
        actual: error,
        expected: InvalidRuleDeclaration::DuplicateCode {
            rule: id,
            code: DiagnosticCode::new("only-code").unwrap(),
        }
    );
}

const SHELLCHECK_LIKE_CODES: RuleCodeFamily = RuleCodeFamily { prefix: "SC" };

const UNPREFIXED_CODES: RuleCodeFamily = RuleCodeFamily { prefix: "" };

#[test]
fn a_code_belongs_to_a_family_when_it_is_the_prefix_then_capital_letters_then_digits() {
    let cases = [
        (SHELLCHECK_LIKE_CODES, "SC2045", true),
        (SHELLCHECK_LIKE_CODES, "SC1", true),
        (SHELLCHECK_LIKE_CODES, "SCX2045", true),
        (SHELLCHECK_LIKE_CODES, "SC", false),
        (SHELLCHECK_LIKE_CODES, "SC20x5", false),
        (SHELLCHECK_LIKE_CODES, "sc2045", false),
        (SHELLCHECK_LIKE_CODES, "SC2045A", false),
        (SHELLCHECK_LIKE_CODES, "SC-2045", false),
        (SHELLCHECK_LIKE_CODES, "E501", false),
        (SHELLCHECK_LIKE_CODES, "shellcheck-error", false),
        (UNPREFIXED_CODES, "PYI044", true),
        (UNPREFIXED_CODES, "E501", true),
        (UNPREFIXED_CODES, "2045", true),
        (UNPREFIXED_CODES, "PYI", false),
        (UNPREFIXED_CODES, "", false),
        (UNPREFIXED_CODES, "first-code", false),
    ];
    let wrong: Vec<(&str, &str, bool)> = cases
        .iter()
        .filter(|(family, code, belongs)| family.contains(code) != *belongs)
        .map(|(family, code, belongs)| (family.prefix, *code, *belongs))
        .collect();
    similar_asserts::assert_eq!(actual: wrong, expected: []);
}

fn declared_family(prefix: &str) -> DeclaredCodeFamily {
    DeclaredCodeFamily {
        prefix: prefix.to_owned(),
    }
}

#[test]
fn a_rule_declaration_finds_a_code_of_its_family() {
    let family = DeclaredCodeFamily {
        prefix: "SC".to_owned(),
    };
    let declaration = RuleDeclaration::new(
        RuleId::new("wraps-a-tool").unwrap(),
        "described",
        "RunStep",
        Vec::new(),
        vec![family.clone()],
    )
    .unwrap();
    let found = declaration.code_declaration("SC2086");
    similar_asserts::assert_eq!(
        actual: found.clone(),
        expected: Some(CodeDeclaration::InFamily {
            family: &family,
            code: DiagnosticCode::new("SC2086").unwrap(),
        })
    );
    similar_asserts::assert_eq!(actual: declaration.code_declaration("SC20x5"), expected: None);
    similar_asserts::assert_eq!(actual: declaration.code_families(), expected: [family]);
    similar_asserts::assert_eq!(actual: family_pattern(&declaration), expected: ["SC<letters><digits>"]);
}

fn family_pattern(declaration: &RuleDeclaration) -> Vec<String> {
    declaration
        .code_families()
        .iter()
        .map(DeclaredCodeFamily::pattern)
        .collect()
}

#[test]
fn a_rule_declaration_rejects_an_invalid_prefix_overlapping_families_and_a_fixed_code_in_a_family()
{
    let id = RuleId::new("wraps-a-tool").unwrap();
    let declare = |codes: &[&str], prefixes: &[&str]| {
        RuleDeclaration::new(
            id.clone(),
            "described",
            "RunStep",
            codes
                .iter()
                .map(|code| DeclaredCode::new(DiagnosticCode::new(code).unwrap(), Severity::Error))
                .collect(),
            prefixes
                .iter()
                .map(|prefix| declared_family(prefix))
                .collect(),
        )
        .map(|_| ())
        .map_err(|error| (error.clone(), error.to_string()))
    };
    similar_asserts::assert_eq!(
        actual: declare(&[], &["Sc"]),
        expected: Err((
            InvalidRuleDeclaration::InvalidCodeFamilyPrefix {
                rule: id.clone(),
                prefix: "Sc".to_owned(),
            },
            "rule wraps-a-tool declares the code family prefix \"Sc\", which holds a character other than A to Z"
                .to_owned(),
        ))
    );
    similar_asserts::assert_eq!(
        actual: declare(&[], &["SC", ""]),
        expected: Err((
            InvalidRuleDeclaration::OverlappingCodeFamilies {
                rule: id.clone(),
                shorter_prefix: String::new(),
                longer_prefix: "SC".to_owned(),
            },
            "rule wraps-a-tool declares the code families <letters><digits> and SC<letters><digits>, and a code can belong to both"
                .to_owned(),
        ))
    );
    similar_asserts::assert_eq!(
        actual: declare(&[], &["SC", "SC"]).map_err(|(error, _)| error),
        expected: Err(InvalidRuleDeclaration::OverlappingCodeFamilies {
            rule: id.clone(),
            shorter_prefix: "SC".to_owned(),
            longer_prefix: "SC".to_owned(),
        })
    );
    similar_asserts::assert_eq!(
        actual: declare(&["SC1"], &["SC"]),
        expected: Err((
            InvalidRuleDeclaration::FixedCodeInCodeFamily {
                rule: id.clone(),
                code: DiagnosticCode::new("SC1").unwrap(),
                prefix: "SC".to_owned(),
            },
            "rule wraps-a-tool declares code SC1, which also belongs to its code family SC<letters><digits>"
                .to_owned(),
        ))
    );
    similar_asserts::assert_eq!(actual: declare(&["sc-style"], &["SC", "PYI", "E"]), expected: Ok(()));
}

struct ReportsWrappedToolFindings;

impl Rule for ReportsWrappedToolFindings {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-wrapped-tool-findings", "test rule", &[])
            .with_code_families(&[&SHELLCHECK_LIKE_CODES]);

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let span = subject.source().full_span();
        report.report_family_code(
            &SHELLCHECK_LIKE_CODES,
            "SC2086",
            Severity::Warning,
            span,
            "plain",
        );
        report.report_family_code_with_fix(
            &SHELLCHECK_LIKE_CODES,
            "SC2046",
            Severity::Error,
            span,
            "with a fix",
            ProposedFix {
                title: "Quote".to_owned(),
                applicability: FixApplicability::Safe,
                edits: vec![ProposedEdit {
                    span,
                    replacement: "[]\n".to_owned(),
                }],
            },
        );
        report.report_family_code_with_fix(
            &SHELLCHECK_LIKE_CODES,
            "SC2046",
            Severity::Error,
            span,
            "with an invalid fix",
            ProposedFix {
                title: "Nothing".to_owned(),
                applicability: FixApplicability::Safe,
                edits: Vec::new(),
            },
        );
        report.report_family_code_through(
            &SHELLCHECK_LIKE_CODES,
            "SC1073",
            Severity::Information,
            span,
            vec![span],
            "through a use site",
        );
        report.report_family_code(
            &SHELLCHECK_LIKE_CODES,
            "SC20x5",
            Severity::Warning,
            span,
            "not a member",
        );
        report.report_family_code(
            &UNPREFIXED_CODES,
            "E501",
            Severity::Warning,
            span,
            "undeclared",
        );
    }
}

#[test]
fn a_rule_reports_a_code_of_its_family_with_the_given_severity_and_a_non_member_is_a_defect() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "workflow.yml",
            "{}\n",
            DocumentKind::Workflow,
            DocumentRole::DeclaredByCaller(DocumentKind::Workflow),
        )
        .unwrap();
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(ReportsWrappedToolFindings)
        .unwrap();
    let run = rules.run(&CallGraphAndTypedExpressions::new(&project));
    let reported: Vec<(&str, Severity, &str, Vec<&str>, usize)> = run
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.code().as_str(),
                diagnostic.severity(),
                diagnostic.message(),
                diagnostic.fixes().iter().map(|fix| fix.title()).collect(),
                diagnostic.reported_through().len(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: reported,
        expected: [
            ("SC2086", Severity::Warning, "plain", Vec::new(), 0),
            ("SC2046", Severity::Error, "with a fix", vec!["Quote"], 0),
            ("SC1073", Severity::Information, "through a use site", Vec::new(), 1),
        ]
    );
    let rule = || RuleId::new("reports-wrapped-tool-findings").unwrap();
    similar_asserts::assert_eq!(
        actual: run.defects,
        expected: [
            RuleDefect::InvalidFix {
                rule: rule(),
                defect: InvalidFix::NoEdits,
            },
            RuleDefect::UndeclaredCode {
                rule: rule(),
                code: "SC20x5".to_owned(),
            },
            RuleDefect::UndeclaredCode {
                rule: rule(),
                code: "E501".to_owned(),
            },
        ]
    );
}

const REJECTED_AT_LOAD_OR_IGNORED: RuleCode = RuleCode::new("rejected-or-ignored", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

const FADED_WARNING: RuleCode =
    RuleCode::new("faded-warning", Severity::Warning).reporting_text_without_effect();

struct ReportsEachGithubReading;

impl Rule for ReportsEachGithubReading {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "reports-each-github-reading",
        "test rule",
        &[&REJECTED_AT_LOAD_OR_IGNORED, &FADED_WARNING],
    );

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let span = subject.source().full_span();
        report.report(&REJECTED_AT_LOAD_OR_IGNORED, span, "declared");
        report.report_github_reading(
            &REJECTED_AT_LOAD_OR_IGNORED,
            span,
            GithubReading::Rejected(GithubRejection::WhereGithubEvaluatesThePlace),
            "rejected where evaluated",
        );
        report.report_github_reading(
            &REJECTED_AT_LOAD_OR_IGNORED,
            span,
            GithubReading::AcceptedAndIgnored,
            "ignored",
        );
        report.report(&FADED_WARNING, span, "faded");
        report.report_github_reading(
            &FADED_WARNING,
            span,
            GithubReading::Rejected(GithubRejection::WhenGithubLoadsTheFile),
            "rejected at load",
        );
    }
}

#[test]
fn a_finding_takes_the_verdict_of_its_code_unless_its_github_reading_overrides_it() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "workflow.yml",
            "{}\n",
            DocumentKind::Workflow,
            DocumentRole::DeclaredByCaller(DocumentKind::Workflow),
        )
        .unwrap();
    let project = builder.build();
    let rules = RuleSet::new().with_rule(ReportsEachGithubReading).unwrap();
    let run = rules.run(&CallGraphAndTypedExpressions::new(&project));
    let verdicts: Vec<(
        &str,
        Severity,
        Option<GithubRejection>,
        Option<ReportedText>,
    )> = run
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.message(),
                diagnostic.severity(),
                diagnostic.github_rejection(),
                diagnostic.reported_text(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: verdicts,
        expected: [
            (
                "declared",
                Severity::Error,
                Some(GithubRejection::WhenGithubLoadsTheFile),
                None,
            ),
            (
                "rejected where evaluated",
                Severity::Error,
                Some(GithubRejection::WhereGithubEvaluatesThePlace),
                None,
            ),
            (
                "ignored",
                Severity::Warning,
                None,
                Some(ReportedText::WithoutEffect),
            ),
            (
                "faded",
                Severity::Warning,
                None,
                Some(ReportedText::WithoutEffect),
            ),
            (
                "rejected at load",
                Severity::Error,
                Some(GithubRejection::WhenGithubLoadsTheFile),
                None,
            ),
        ]
    );
}

struct ReportsWithItsOwnSeverity;

impl Rule for ReportsWithItsOwnSeverity {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "reports-with-its-own-severity",
        "test rule",
        &[&REJECTED_AT_LOAD_OR_IGNORED, &FADED_WARNING],
    );

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let span = subject.source().full_span();
        report.report_with_severity(
            &REJECTED_AT_LOAD_OR_IGNORED,
            span,
            Severity::Warning,
            "warning without a fix",
            None,
        );
        report.report_with_severity(
            &FADED_WARNING,
            span,
            Severity::Information,
            "information with a fix",
            Some(ProposedFix {
                title: "Replace".to_owned(),
                applicability: FixApplicability::Safe,
                edits: vec![ProposedEdit {
                    span,
                    replacement: "[]\n".to_owned(),
                }],
            }),
        );
    }
}

#[test]
fn a_finding_with_its_own_severity_keeps_the_verdict_and_the_fix_of_its_code() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "workflow.yml",
            "{}\n",
            DocumentKind::Workflow,
            DocumentRole::DeclaredByCaller(DocumentKind::Workflow),
        )
        .unwrap();
    let project = builder.build();
    let rules = RuleSet::new().with_rule(ReportsWithItsOwnSeverity).unwrap();
    let run = rules.run(&CallGraphAndTypedExpressions::new(&project));
    let verdicts: Vec<(
        &str,
        Severity,
        Option<GithubRejection>,
        Option<ReportedText>,
    )> = run
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.message(),
                diagnostic.severity(),
                diagnostic.github_rejection(),
                diagnostic.reported_text(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: verdicts,
        expected: [
            (
                "warning without a fix",
                Severity::Warning,
                Some(GithubRejection::WhenGithubLoadsTheFile),
                None,
            ),
            (
                "information with a fix",
                Severity::Information,
                None,
                Some(ReportedText::WithoutEffect),
            ),
        ]
    );
    let fix_titles: Vec<Vec<&str>> = run
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.fixes().iter().map(|fix| fix.title()).collect())
        .collect();
    similar_asserts::assert_eq!(
        actual: fix_titles,
        expected: [Vec::new(), vec!["Replace"]]
    );
}

struct ReportsWithFixes;

impl Rule for ReportsWithFixes {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata::new("reports-with-fixes", "test rule", &[&FIRST]);

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let span = subject.source().full_span();
        report.report_with_fix(
            &FIRST,
            span,
            "fixable",
            ProposedFix {
                title: "Replace".to_owned(),
                applicability: FixApplicability::Safe,
                edits: vec![ProposedEdit {
                    span,
                    replacement: "[]\n".to_owned(),
                }],
            },
        );
        report.report_with_fix(
            &FIRST,
            span,
            "invalid fix",
            ProposedFix {
                title: "Nothing".to_owned(),
                applicability: FixApplicability::Safe,
                edits: Vec::new(),
            },
        );
        report.report_with_fix(
            &UNDECLARED,
            span,
            "undeclared",
            ProposedFix {
                title: "Replace".to_owned(),
                applicability: FixApplicability::NeedsReview,
                edits: vec![ProposedEdit {
                    span,
                    replacement: String::new(),
                }],
            },
        );
    }
}

#[test]
fn reported_fixes_attach_to_their_diagnostic_and_invalid_fixes_are_rule_defects() {
    let mut builder = ProjectBuilder::new();
    let document = builder
        .add_document(
            "workflow.yml",
            "{}\n",
            DocumentKind::Workflow,
            DocumentRole::DeclaredByCaller(DocumentKind::Workflow),
        )
        .unwrap();
    let project = builder.build();
    let rules = RuleSet::new().with_rule(ReportsWithFixes).unwrap();
    let run = rules.run(&CallGraphAndTypedExpressions::new(&project));
    similar_asserts::assert_eq!(actual: run.diagnostics.len(), expected: 1);
    let fix = &run.diagnostics[0].fixes()[0];
    similar_asserts::assert_eq!(actual: fix.title(), expected: "Replace");
    similar_asserts::assert_eq!(actual: fix.edits()[0].location.source, expected: document.source());
    similar_asserts::assert_eq!(actual: fix.edits()[0].replacement, expected: "[]\n");
    similar_asserts::assert_eq!(
        actual: run.defects,
        expected: [
            RuleDefect::InvalidFix {
                rule: RuleId::new("reports-with-fixes").unwrap(),
                defect: InvalidFix::NoEdits,
            },
            RuleDefect::UndeclaredCode {
                rule: RuleId::new("reports-with-fixes").unwrap(),
                code: "undeclared-code".to_owned(),
            },
        ]
    );
}

#[test]
fn every_subject_names_where_it_occurs() {
    let without_a_place: Vec<&str> = SUBJECTS
        .iter()
        .filter(|subject| subject.occurs_in.is_empty())
        .map(|subject| subject.name)
        .collect();
    similar_asserts::assert_eq!(actual: without_a_place, expected: [] as [&str; 0]);
    let not_found_by_name: Vec<&str> = SUBJECTS
        .iter()
        .filter(|subject| subject_description(subject.name) != Some(**subject))
        .map(|subject| subject.name)
        .collect();
    similar_asserts::assert_eq!(actual: not_found_by_name, expected: [] as [&str; 0]);
    similar_asserts::assert_eq!(
        actual: subject_description("RunScript").map(|subject| subject.occurs_in),
        expected: Some("the script of each run: step of a job and of a composite action")
    );
    similar_asserts::assert_eq!(actual: subject_description("Unknown"), expected: None);
}

struct ReadsTheCallee;

impl Rule for ReadsTheCallee {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new("reads-the-callee", "test rule", &[]);

    fn check<'project>(
        &self,
        _subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        _report: &mut Reporter,
    ) {
        assert!(matches!(
            context.callee(),
            Resolution::Unavailable(UnavailableReference {
                reason: ReferenceUnavailability::NotCachedWhileOffline,
                ..
            })
        ));
    }
}

struct IgnoresTheCallee;

impl Rule for IgnoresTheCallee {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new("ignores-the-callee", "test rule", &[]);

    fn check<'project>(
        &self,
        _subject: &UsesStepView<'project>,
        _context: &RuleContext<'project, UsesStep>,
        _report: &mut Reporter,
    ) {
    }
}

#[test]
fn a_rule_that_reads_an_unavailable_callee_records_an_incomplete_analysis_at_the_call_site() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "workflow.yml",
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v4
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let call = builder.uses_sites()[0];
    let (site, location) = (call.id, call.location);
    builder
        .record_unavailable_reference(UnavailableReference {
            site,
            reference: "actions/checkout@v4".to_owned(),
            reason: ReferenceUnavailability::NotCachedWhileOffline,
        })
        .unwrap();
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(ReadsTheCallee)
        .unwrap()
        .with_rule(IgnoresTheCallee)
        .unwrap();
    let run = rules.run(&CallGraphAndTypedExpressions::new(&project));
    similar_asserts::assert_eq!(
        actual: run.incomplete_rule_analyses,
        expected: [IncompleteRuleAnalysis {
            rule: RuleId::new("reads-the-callee").unwrap(),
            unchecked_location: Location {
                source: workflow.source(),
                span: location.span,
            },
        }]
    );
    let source = project.source(workflow.source()).unwrap();
    similar_asserts::assert_eq!(actual: source.slice(location.span), expected: Some("actions/checkout@v4"));
}

const AT_EVERY_STEP: RuleCode = RuleCode::new("at-every-step", Severity::Warning);

struct ReportsEveryStepAfterReadingItsRunner;

impl Rule for ReportsEveryStepAfterReadingItsRunner {
    type Subject = Step;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reads-the-runner", "test rule", &[&AT_EVERY_STEP]);

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_documents::model::Step,
        context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        let _ = context.inherited().runner;
        report.report(&AT_EVERY_STEP, subject.span, "step");
    }
}

struct ReportsEveryStepWithoutReadingInheritedSettings;

impl Rule for ReportsEveryStepWithoutReadingInheritedSettings {
    type Subject = Step;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reads-nothing-inherited", "test rule", &[&AT_EVERY_STEP]);

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_documents::model::Step,
        _context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        report.report(&AT_EVERY_STEP, subject.span, "step");
    }
}

#[test]
fn a_finding_in_a_shared_composite_action_lists_the_calls_only_when_the_rule_read_caller_settings()
{
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "workflow.yml",
            indoc! {r#"
                on: push
                jobs:
                  linux:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./local
                  windows:
                    runs-on: windows-latest
                    steps:
                      - uses: ./local
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_document(
            "local/action.yml",
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - run: echo
                      shell: bash
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let action = builder
        .add_action(Action {
            identity: ActionIdentity::DirectoryInProject {
                path: "local".to_owned(),
            },
            declaration: ActionDeclaration::ManifestFile { manifest },
        })
        .unwrap();
    let calls: Vec<(UsesSiteId, UsesLocation)> = builder
        .uses_sites()
        .iter()
        .map(|site| (site.id, site.location))
        .collect();
    for (call, _) in &calls {
        builder
            .resolve_uses(*call, UsesResolution::Action(action))
            .unwrap();
    }
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(ReportsEveryStepAfterReadingItsRunner)
        .unwrap()
        .with_rule(ReportsEveryStepWithoutReadingInheritedSettings)
        .unwrap();
    let run = rules.run(&CallGraphAndTypedExpressions::new(&project));
    let in_manifest: Vec<(&str, Vec<Location>)> = run
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.origin().source == manifest.source())
        .map(|diagnostic| {
            (
                diagnostic.rule().as_str(),
                diagnostic.reported_through().to_vec(),
            )
        })
        .collect();
    let call_locations: Vec<Location> = calls
        .iter()
        .map(|(_, location)| Location {
            source: workflow.source(),
            span: location.span,
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: in_manifest,
        expected: [
            ("reads-the-runner", call_locations),
            ("reads-nothing-inherited", Vec::new()),
        ]
    );
    let in_workflow: Vec<Vec<Location>> = run
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.origin().source == workflow.source())
        .map(|diagnostic| diagnostic.reported_through().to_vec())
        .collect();
    similar_asserts::assert_eq!(
        actual: in_workflow,
        expected: [Vec::new(), Vec::new(), Vec::new(), Vec::new()]
    );
}

const CHECKED: RuleCode = RuleCode::new("checked", Severity::Information);

struct CountsCheckedDocuments {
    checked_documents: Arc<AtomicUsize>,
    cancel_at_document: Option<(&'static str, Arc<AnalysisCancellationRequester>)>,
}

impl Rule for CountsCheckedDocuments {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("counts-checked-documents", "test rule", &[&CHECKED]);

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        self.checked_documents.fetch_add(1, Ordering::SeqCst);
        report.report(&CHECKED, subject.source().full_span(), "checked");
        if let Some((name, requester)) = &self.cancel_at_document
            && subject.source().name() == *name
        {
            requester.request_cancellation();
        }
    }
}

struct CountsCheckedDocumentsAfterTheFirstRule {
    checked_documents: Arc<AtomicUsize>,
}

impl Rule for CountsCheckedDocumentsAfterTheFirstRule {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("counts-after-the-first-rule", "test rule", &[&CHECKED]);

    fn check<'project>(
        &self,
        _subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        _report: &mut Reporter,
    ) {
        self.checked_documents.fetch_add(1, Ordering::SeqCst);
    }
}

fn three_workflows() -> Project {
    let mut builder = ProjectBuilder::new();
    for name in ["a.yml", "b.yml", "c.yml"] {
        builder
            .add_document(
                name,
                "on: push\n",
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
    }
    builder.build()
}

#[test]
fn a_request_before_the_run_starts_stops_it_before_any_rule_runs() {
    let project = three_workflows();
    let checked_documents = Arc::new(AtomicUsize::new(0));
    let rules = RuleSet::new()
        .with_rule(CountsCheckedDocuments {
            checked_documents: Arc::clone(&checked_documents),
            cancel_at_document: None,
        })
        .unwrap();
    let requester = AnalysisCancellationRequester::new();
    requester.request_cancellation();
    similar_asserts::assert_eq!(
        actual: rules.run_until_cancelled(&CallGraphAndTypedExpressions::new(&project), &requester.cancellation()),
        expected: Err(AnalysisCancelled)
    );
    similar_asserts::assert_eq!(actual: checked_documents.load(Ordering::SeqCst), expected: 0);
}

#[test]
fn a_request_during_the_rule_loop_stops_it_before_the_next_subject() {
    let project = three_workflows();
    let checked_documents = Arc::new(AtomicUsize::new(0));
    let requester = Arc::new(AnalysisCancellationRequester::new());
    let rules = RuleSet::new()
        .with_rule(CountsCheckedDocuments {
            checked_documents: Arc::clone(&checked_documents),
            cancel_at_document: Some(("a.yml", Arc::clone(&requester))),
        })
        .unwrap();
    similar_asserts::assert_eq!(
        actual: rules.run_until_cancelled(&CallGraphAndTypedExpressions::new(&project), &requester.cancellation()),
        expected: Err(AnalysisCancelled)
    );
    similar_asserts::assert_eq!(actual: checked_documents.load(Ordering::SeqCst), expected: 1);
}

#[test]
fn a_request_in_the_last_subject_of_a_rule_stops_the_run_before_the_next_rule() {
    let project = three_workflows();
    let checked_by_the_first_rule = Arc::new(AtomicUsize::new(0));
    let checked_by_the_second_rule = Arc::new(AtomicUsize::new(0));
    let requester = Arc::new(AnalysisCancellationRequester::new());
    let rules = RuleSet::new()
        .with_rule(CountsCheckedDocuments {
            checked_documents: Arc::clone(&checked_by_the_first_rule),
            cancel_at_document: Some(("c.yml", Arc::clone(&requester))),
        })
        .unwrap()
        .with_rule(CountsCheckedDocumentsAfterTheFirstRule {
            checked_documents: Arc::clone(&checked_by_the_second_rule),
        })
        .unwrap();
    similar_asserts::assert_eq!(
        actual: rules.run_until_cancelled(&CallGraphAndTypedExpressions::new(&project), &requester.cancellation()),
        expected: Err(AnalysisCancelled)
    );
    similar_asserts::assert_eq!(
        actual: [
            checked_by_the_first_rule.load(Ordering::SeqCst),
            checked_by_the_second_rule.load(Ordering::SeqCst),
        ],
        expected: [3, 0]
    );
}

const MARKED_TEXT: RuleCode = RuleCode::new("marked-text", Severity::Warning);

macro_rules! rule_that_reports_marked_texts_from_every_occurrence_of {
    ($rule:ident, $subject:ty, $id:expr) => {
        struct $rule {
            marked_texts: &'static [&'static str],
        }

        impl Rule for $rule {
            type Subject = $subject;

            const METADATA: RuleMetadata = RuleMetadata::new($id, "test rule", &[&MARKED_TEXT]);

            fn check<'project>(
                &self,
                _subject: &actionlint_rule_analysis::rule_interface::SubjectView<
                    'project,
                    $subject,
                >,
                context: &RuleContext<'project, $subject>,
                report: &mut Reporter,
            ) {
                let text = context.scope().document.source().text();
                for marked_text in self.marked_texts {
                    for (start, _) in text.match_indices(marked_text) {
                        let span = actionlint_source_text::Span::new(
                            actionlint_source_text::ByteOffset::from_usize(start).unwrap(),
                            actionlint_source_text::ByteOffset::from_usize(
                                start + marked_text.len(),
                            )
                            .unwrap(),
                        )
                        .unwrap();
                        report.report(&MARKED_TEXT, span, *marked_text);
                    }
                }
            }
        }
    };
}

rule_that_reports_marked_texts_from_every_occurrence_of!(
    MarkedTextsOfEveryStep,
    Step,
    "marked-texts-of-every-step"
);
rule_that_reports_marked_texts_from_every_occurrence_of!(
    MarkedTextsOfEveryJob,
    actionlint_rule_analysis::subjects::Job,
    "marked-texts-of-every-job"
);
rule_that_reports_marked_texts_from_every_occurrence_of!(
    MarkedTextsOfEveryContainer,
    actionlint_rule_analysis::subjects::ContainerOrService,
    "marked-texts-of-every-container"
);
rule_that_reports_marked_texts_from_every_occurrence_of!(
    MarkedTextsOfEveryStrategy,
    actionlint_rule_analysis::subjects::MatrixStrategy,
    "marked-texts-of-every-strategy"
);
rule_that_reports_marked_texts_from_every_occurrence_of!(
    MarkedTextsOfEveryEnvironmentBlock,
    actionlint_rule_analysis::subjects::EnvironmentBlock,
    "marked-texts-of-every-environment-block"
);
rule_that_reports_marked_texts_from_every_occurrence_of!(
    MarkedTextsOfEveryStepWith,
    actionlint_rule_analysis::subjects::StepWith,
    "marked-texts-of-every-step-with"
);
rule_that_reports_marked_texts_from_every_occurrence_of!(
    MarkedTextsOfEveryDocumentFile,
    DocumentFile,
    "marked-texts-of-every-document-file"
);

fn marked_texts_and_the_aliases_they_are_reported_through<R: Rule + 'static>(
    rule: R,
    workflow: &str,
) -> Vec<(String, Vec<String>)> {
    let mut builder = ProjectBuilder::new();
    let document = builder
        .add_document(
            "workflow.yml",
            workflow,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let run = RuleSet::new()
        .with_rule(rule)
        .unwrap()
        .run(&CallGraphAndTypedExpressions::new(&project));
    similar_asserts::assert_eq!(actual: run.defects, expected: []);
    let source = project.source(document.source()).unwrap();
    run.diagnostics
        .iter()
        .map(|diagnostic| {
            (
                source.slice(diagnostic.origin().span).unwrap().to_owned(),
                diagnostic
                    .reported_through()
                    .iter()
                    .map(|location| source.slice(location.span).unwrap().to_owned())
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn a_finding_inside_an_anchored_node_is_reported_once_through_each_alias_in_the_subject_scope() {
    let reported = |origin: &str, aliases: &[&str]| {
        (
            origin.to_owned(),
            aliases
                .iter()
                .map(|alias| (*alias).to_owned())
                .collect::<Vec<_>>(),
        )
    };
    similar_asserts::assert_eq!(
        actual: vec![
            (
                "a step value that a later step aliases",
                marked_texts_and_the_aliases_they_are_reported_through(
                    MarkedTextsOfEveryStep { marked_texts: &["marked"] },
                    indoc! {r#"
                        on: push
                        jobs:
                          test:
                            runs-on: ubuntu-latest
                            steps:
                              - run: &script echo marked
                              - run: *script
                    "#},
                ),
            ),
            (
                "a whole step that two jobs alias",
                marked_texts_and_the_aliases_they_are_reported_through(
                    MarkedTextsOfEveryStep { marked_texts: &["marked"] },
                    indoc! {r#"
                        on: push
                        jobs:
                          first:
                            runs-on: ubuntu-latest
                            steps:
                              - &step
                                id: marked
                                run: echo
                          second:
                            runs-on: ubuntu-latest
                            steps:
                              - *step
                          third:
                            runs-on: ubuntu-latest
                            steps:
                              - *step
                    "#},
                ),
            ),
            (
                "texts outside the aliased value",
                marked_texts_and_the_aliases_they_are_reported_through(
                    MarkedTextsOfEveryStep { marked_texts: &["first-marked", "second-marked"] },
                    indoc! {r#"
                        on: push
                        jobs:
                          test:
                            runs-on: ubuntu-latest
                            steps:
                              - run: &script echo
                                id: first-marked
                              - run: *script
                                id: second-marked
                    "#},
                ),
            ),
            (
                "a whole job that another job aliases",
                marked_texts_and_the_aliases_they_are_reported_through(
                    MarkedTextsOfEveryJob { marked_texts: &["marked"] },
                    indoc! {r#"
                        on: push
                        jobs:
                          first: &job
                            runs-on: marked
                            steps:
                              - run: echo
                          second: *job
                    "#},
                ),
            ),
            (
                "a job container that another job aliases",
                marked_texts_and_the_aliases_they_are_reported_through(
                    MarkedTextsOfEveryContainer { marked_texts: &["marked"] },
                    indoc! {r#"
                        on: push
                        jobs:
                          first:
                            runs-on: ubuntu-latest
                            container: &container
                              image: marked
                            steps:
                              - run: echo
                          second:
                            runs-on: ubuntu-latest
                            container: *container
                            steps:
                              - run: echo
                    "#},
                ),
            ),
            (
                "a strategy that another job aliases",
                marked_texts_and_the_aliases_they_are_reported_through(
                    MarkedTextsOfEveryStrategy { marked_texts: &["marked"] },
                    indoc! {r#"
                        on: push
                        jobs:
                          first:
                            runs-on: ubuntu-latest
                            strategy: &strategy
                              matrix:
                                os: [marked]
                            steps:
                              - run: echo
                          second:
                            runs-on: ubuntu-latest
                            strategy: *strategy
                            steps:
                              - run: echo
                    "#},
                ),
            ),
            (
                "a job env that another job aliases",
                marked_texts_and_the_aliases_they_are_reported_through(
                    MarkedTextsOfEveryEnvironmentBlock { marked_texts: &["marked"] },
                    indoc! {r#"
                        on: push
                        jobs:
                          first:
                            runs-on: ubuntu-latest
                            env: &env
                              A: marked
                            steps:
                              - run: echo
                          second:
                            runs-on: ubuntu-latest
                            env: *env
                            steps:
                              - run: echo
                    "#},
                ),
            ),
            (
                "a workflow env value that another variable aliases",
                marked_texts_and_the_aliases_they_are_reported_through(
                    MarkedTextsOfEveryEnvironmentBlock { marked_texts: &["marked"] },
                    indoc! {r#"
                        on: push
                        env:
                          A: &value marked
                          B: *value
                        jobs:
                          test:
                            runs-on: ubuntu-latest
                            steps:
                              - run: echo
                    "#},
                ),
            ),
            (
                "a step with value that a later step aliases",
                marked_texts_and_the_aliases_they_are_reported_through(
                    MarkedTextsOfEveryStepWith { marked_texts: &["marked"] },
                    indoc! {r#"
                        on: push
                        jobs:
                          test:
                            runs-on: ubuntu-latest
                            steps:
                              - uses: actions/checkout@v4
                                with:
                                  ref: &ref marked
                              - uses: actions/checkout@v4
                                with:
                                  ref: *ref
                    "#},
                ),
            ),
            (
                "a document value that a later step aliases",
                marked_texts_and_the_aliases_they_are_reported_through(
                    MarkedTextsOfEveryDocumentFile { marked_texts: &["marked"] },
                    indoc! {r#"
                        on: push
                        jobs:
                          test:
                            runs-on: ubuntu-latest
                            steps:
                              - &step { uses: marked }
                              - *step
                    "#},
                ),
            ),
        ],
        expected: vec![
            ("a step value that a later step aliases", vec![reported("marked", &["*script"])]),
            ("a whole step that two jobs alias", vec![reported("marked", &["*step", "*step"])]),
            (
                "texts outside the aliased value",
                vec![reported("first-marked", &[]), reported("second-marked", &[])],
            ),
            ("a whole job that another job aliases", vec![reported("marked", &["*job"])]),
            ("a job container that another job aliases", vec![reported("marked", &["*container"])]),
            ("a strategy that another job aliases", vec![reported("marked", &["*strategy"])]),
            ("a job env that another job aliases", vec![reported("marked", &["*env"])]),
            (
                "a workflow env value that another variable aliases",
                vec![reported("marked", &["*value"])],
            ),
            ("a step with value that a later step aliases", vec![reported("marked", &["*ref"])]),
            ("a document value that a later step aliases", vec![reported("marked", &["*step"])]),
        ]
    );
}
