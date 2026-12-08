use actionlint_diagnostic::{DiagnosticCode, RuleId, Severity};
use actionlint_project_model::{DocumentKind, DocumentRole, ProjectBuilder, ProjectDocument};
use actionlint_rule_api::{
    DeclaredCode, DocumentFile, InvalidRuleDeclaration, NotACallSite, NothingInherited,
    NothingPrecedes, Reporter, Rule, RuleCode, RuleContext, RuleDeclaration, RuleDefect,
    RuleMetadata, RuleSet, ScopeOwner,
};
use actionlint_semantic_facts::SemanticFacts;

const FIRST: RuleCode = RuleCode {
    name: "first-code",
    default_severity: Severity::Warning,
};

const UNDECLARED: RuleCode = RuleCode {
    name: "undeclared-code",
    default_severity: Severity::Error,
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

#[test]
fn a_rule_declaration_built_at_run_time_rejects_a_code_declared_twice() {
    let id = RuleId::new("built-at-run-time").unwrap();
    let code = DeclaredCode {
        code: DiagnosticCode::new("only-code").unwrap(),
        default_severity: Severity::Error,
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
