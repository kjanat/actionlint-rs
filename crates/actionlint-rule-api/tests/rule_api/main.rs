use actionlint_diagnostic::{
    DiagnosticCode, FixApplicability, IncompleteRuleAnalysis, InvalidFix, Location, RuleId,
    Severity,
};
use actionlint_project_model::{
    Action, ActionDeclaration, ActionIdentity, DocumentKind, DocumentRole, ProjectBuilder,
    ProjectDocument, ReferenceUnavailability, UnavailableReference, UsesLocation, UsesResolution,
    UsesSiteId,
};
use actionlint_rule_api::{
    DeclaredCode, DocumentFile, GithubProbeMeasurement, GithubProbeOutcome, GithubProbePush,
    GithubRunEffect, InvalidRuleDeclaration, NotACallSite, NothingInherited, NothingPrecedes,
    PinnedSourceLine, ProposedEdit, ProposedFix, Reporter, Resolution, Rule, RuleCode, RuleContext,
    RuleDeclaration, RuleDefect, RuleMetadata, RuleSet, RunEffectEvidence, SUBJECTS, ScopeOwner,
    Step, UsesStep, UsesStepView, subject_description,
};
use actionlint_semantic_facts::SemanticFacts;
use indoc::indoc;

const FIRST: RuleCode = RuleCode {
    name: "first-code",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::ActionsRunnerSource(PinnedSourceLine {
            repository: "actions/runner",
            commit: "34c96b712197f3952e87e3c45135824c8d3b96ab",
            file: "src/Runner.Worker/ActionManager.cs",
            line: 912,
        }),
    ),
};

const UNDECLARED: RuleCode = RuleCode {
    name: "undeclared-code",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

struct ReportsEveryFile;

impl Rule for ReportsEveryFile {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reports-every-file",
        description: "test rule",
        codes: &[&FIRST],
    };

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        assert_eq!(context.scope().owner, ScopeOwner::DocumentFile);
        assert_eq!(context.scope().document.id(), subject.id());
        assert_eq!(*context.inherited(), NothingInherited);
        assert_eq!(context.preceding(), NothingPrecedes);
        assert_eq!(context.callee(), NotACallSite);
        assert_eq!(context.project().documents().len(), 2);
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

            const METADATA: RuleMetadata = RuleMetadata {
                id: $id,
                description: "test rule",
                codes: $codes,
            };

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

const BAD_CODE: RuleCode = RuleCode {
    name: "-bad",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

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
    assert_eq!(declarations.len(), 1);
    let declaration = &declarations[0];
    assert_eq!(declaration.id().as_str(), "reports-every-file");
    assert_eq!(declaration.description(), "test rule");
    assert_eq!(declaration.subject(), "DocumentFile");
    assert_eq!(
        declaration.codes(),
        [DeclaredCode {
            code: DiagnosticCode::new("first-code").unwrap(),
            default_severity: Severity::Warning,
            effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
                RunEffectEvidence::ActionsRunnerSource(PinnedSourceLine {
                    repository: "actions/runner",
                    commit: "34c96b712197f3952e87e3c45135824c8d3b96ab",
                    file: "src/Runner.Worker/ActionManager.cs",
                    line: 912,
                }),
            ),
        }]
    );
    assert_eq!(
        declaration.declared_code("first-code"),
        declaration.codes().first()
    );
    assert_eq!(declaration.declared_code("undeclared-code"), None);
    let run = rules.run(&SemanticFacts::new(&project));
    let messages: Vec<&str> = run
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message())
        .collect();
    assert_eq!(messages, ["workflow.yml", "action.yml"]);
    assert!(run.diagnostics.iter().all(|diagnostic| {
        diagnostic.rule().as_str() == "reports-every-file"
            && diagnostic.code().as_str() == "first-code"
            && diagnostic.severity() == Severity::Warning
    }));
    assert_eq!(
        run.diagnostics[1].origin().source,
        project.documents()[1].id().source()
    );
    let undeclared = RuleDefect::UndeclaredCode {
        rule: RuleId::new("reports-every-file").unwrap(),
        code: "undeclared-code",
    };
    assert_eq!(run.defects, [undeclared.clone(), undeclared]);
}

#[test]
fn rule_sets_reject_invalid_declarations() {
    let error = RuleSet::new().with_rule(InvalidId).err().unwrap();
    assert!(matches!(error, InvalidRuleDeclaration::InvalidRuleId(_)));
    assert_eq!(error.to_string(), "\"Invalid\" is an invalid rule id");
    let error = RuleSet::new().with_rule(InvalidCode).err().unwrap();
    assert!(matches!(error, InvalidRuleDeclaration::InvalidCode(_)));
    assert_eq!(error.to_string(), "\"-bad\" is an invalid diagnostic code");
    let error = RuleSet::new().with_rule(DuplicateCode).err().unwrap();
    assert_eq!(
        error.to_string(),
        "rule duplicate-code declares code first-code twice"
    );
    let error = RuleSet::new()
        .with_rule(ReportsEveryFile)
        .unwrap()
        .with_rule(SameIdAsReportsEveryFile)
        .err()
        .unwrap();
    assert_eq!(
        error.to_string(),
        "rule reports-every-file is declared twice"
    );
}

const UNKNOWN_KEY_AT_WORKFLOW_ROOT: GithubProbeMeasurement = GithubProbeMeasurement {
    push: GithubProbePush {
        repository: "kjanat/actionlint-rs",
        commit: "2c1224374f02a962afccc78042d8d9202dcb4f56",
    },
    workflow_file: ".github/workflows/probe-unknown-key-at-workflow-root.yml",
    run: 48019666809,
    outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    github_message: None,
};

#[test]
fn a_rule_declaration_built_at_run_time_rejects_a_code_declared_twice() {
    let id = RuleId::new("built-at-run-time").unwrap();
    let code = DeclaredCode {
        code: DiagnosticCode::new("only-code").unwrap(),
        default_severity: Severity::Error,
        effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
            RunEffectEvidence::MeasuredOnGithub {
                measurements: &[UNKNOWN_KEY_AT_WORKFLOW_ROOT],
            },
        ),
    };
    let declaration =
        RuleDeclaration::new(id.clone(), "described", "Step", vec![code.clone()]).unwrap();
    assert_eq!(declaration.subject(), "Step");
    let error = RuleDeclaration::new(id.clone(), "described", "Step", vec![code.clone(), code])
        .unwrap_err();
    assert_eq!(
        error,
        InvalidRuleDeclaration::DuplicateCode {
            rule: id,
            code: DiagnosticCode::new("only-code").unwrap(),
        }
    );
}

#[test]
fn only_a_failing_effect_measured_on_github_counts_as_measured() {
    let measured = RunEffectEvidence::MeasuredOnGithub {
        measurements: &[UNKNOWN_KEY_AT_WORKFLOW_ROOT],
    };
    let unmeasured = [
        RunEffectEvidence::ActionsRunnerSource(PinnedSourceLine {
            repository: "actions/runner",
            commit: "34c96b712197f3952e87e3c45135824c8d3b96ab",
            file: "src/Runner.Worker/ActionManager.cs",
            line: 912,
        }),
        RunEffectEvidence::Schema(PinnedSourceLine {
            repository: "actions/languageservices",
            commit: "8e5973b4c9a14ebd526a44799823ac168dbcd291",
            file: "workflow-parser/src/model/converter/job/inputs.ts",
            line: 28,
        }),
        RunEffectEvidence::GoImplementation(PinnedSourceLine {
            repository: "kjanat/actionlint",
            commit: "603c16478d8ab8e98119a4743af5b6a55dbcae88",
            file: "docs/rules.md",
            line: 260,
        }),
        RunEffectEvidence::DeclaredByPlugin,
    ];
    for effect in [
        GithubRunEffect::RunFailsAtLoadOrStartup(measured),
        GithubRunEffect::StepOrJobFailsWhenReached(measured),
    ] {
        assert!(effect.fails_the_run());
        assert_eq!(effect.evidence(), Some(measured));
        assert!(effect.fails_the_run_as_measured_on_github());
    }
    for evidence in unmeasured {
        let effect = GithubRunEffect::RunFailsAtLoadOrStartup(evidence);
        assert!(effect.fails_the_run());
        assert_eq!(effect.evidence(), Some(evidence));
        assert!(!effect.fails_the_run_as_measured_on_github());
    }
    assert!(!GithubRunEffect::NoEffectOnTheRun.fails_the_run());
    assert_eq!(GithubRunEffect::NoEffectOnTheRun.evidence(), None);
    assert!(!GithubRunEffect::NoEffectOnTheRun.fails_the_run_as_measured_on_github());
    let does_nothing = GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing(measured);
    assert!(!does_nothing.fails_the_run());
    assert_eq!(does_nothing.evidence(), Some(measured));
    assert!(!does_nothing.fails_the_run_as_measured_on_github());
}

struct ReportsWithFixes;

impl Rule for ReportsWithFixes {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reports-with-fixes",
        description: "test rule",
        codes: &[&FIRST],
    };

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
    let run = rules.run(&SemanticFacts::new(&project));
    assert_eq!(run.diagnostics.len(), 1);
    let fix = &run.diagnostics[0].fixes()[0];
    assert_eq!(fix.title(), "Replace");
    assert_eq!(fix.edits()[0].location.source, document.source());
    assert_eq!(fix.edits()[0].replacement, "[]\n");
    assert_eq!(
        run.defects,
        [
            RuleDefect::InvalidFix {
                rule: RuleId::new("reports-with-fixes").unwrap(),
                defect: InvalidFix::NoEdits,
            },
            RuleDefect::UndeclaredCode {
                rule: RuleId::new("reports-with-fixes").unwrap(),
                code: "undeclared-code",
            },
        ]
    );
}

#[test]
fn every_subject_names_where_it_occurs() {
    assert_eq!(SUBJECTS.len(), 32);
    for subject in SUBJECTS {
        assert!(!subject.occurs_in.is_empty(), "{}", subject.name);
        assert_eq!(subject_description(subject.name), Some(subject));
    }
    assert_eq!(
        subject_description("RunScript").map(|subject| subject.occurs_in),
        Some("the script of each run: step of a job and of a composite action")
    );
    assert_eq!(subject_description("Unknown"), None);
}

struct ReadsTheCallee;

impl Rule for ReadsTheCallee {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reads-the-callee",
        description: "test rule",
        codes: &[],
    };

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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "ignores-the-callee",
        description: "test rule",
        codes: &[],
    };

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
    let run = rules.run(&SemanticFacts::new(&project));
    assert_eq!(
        run.incomplete_rule_analyses,
        [IncompleteRuleAnalysis {
            rule: RuleId::new("reads-the-callee").unwrap(),
            location_lacking_facts: Location {
                source: workflow.source(),
                span: location.span,
            },
        }]
    );
    let source = project.source(workflow.source()).unwrap();
    assert_eq!(source.slice(location.span), Some("actions/checkout@v4"));
}

const AT_EVERY_STEP: RuleCode = RuleCode {
    name: "at-every-step",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

struct ReportsEveryStepAfterReadingItsRunner;

impl Rule for ReportsEveryStepAfterReadingItsRunner {
    type Subject = Step;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reads-the-runner",
        description: "test rule",
        codes: &[&AT_EVERY_STEP],
    };

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_model::Step,
        context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        let _ = context.inherited().runner;
        report.report(&AT_EVERY_STEP, subject.span, "step");
    }
}

struct ReportsEveryStepWithoutReadingInheritedFacts;

impl Rule for ReportsEveryStepWithoutReadingInheritedFacts {
    type Subject = Step;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reads-nothing-inherited",
        description: "test rule",
        codes: &[&AT_EVERY_STEP],
    };

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_model::Step,
        _context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        report.report(&AT_EVERY_STEP, subject.span, "step");
    }
}

#[test]
fn a_finding_in_a_shared_composite_action_lists_the_calls_only_when_the_rule_read_caller_facts() {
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
        .with_rule(ReportsEveryStepWithoutReadingInheritedFacts)
        .unwrap();
    let run = rules.run(&SemanticFacts::new(&project));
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
    assert_eq!(
        in_manifest,
        [
            ("reads-the-runner", call_locations),
            ("reads-nothing-inherited", Vec::new()),
        ]
    );
    let in_workflow = run
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.origin().source == workflow.source())
        .all(|diagnostic| diagnostic.reported_through().is_empty());
    assert!(in_workflow);
}
