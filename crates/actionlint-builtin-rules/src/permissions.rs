use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::BlockView;
use actionlint_rule_analysis::subjects::PermissionsBlock;
use actionlint_workflow_documents::lowering::LoweringProblem;
use actionlint_workflow_documents::lowering::LoweringProblemKind;
use actionlint_workflow_documents::lowering::ValueDomain;
use actionlint_workflow_documents::model::MappingPosition;
use actionlint_workflow_documents::model::PERMISSION_SCOPES;
use actionlint_workflow_documents::model::PermissionGrant;
use actionlint_workflow_documents::model::Permissions as PermissionsDeclaration;
use actionlint_workflow_documents::model::permission_levels_of;
use actionlint_workflow_documents::model::permission_scope_name;

use crate::source_text_edits::UnknownKeysOfOneMapping;
use crate::source_text_edits::close_spelling_rename;
use crate::source_text_edits::misspelled_name_wording;
use crate::source_text_edits::misspelled_or_else;
use crate::source_text_edits::report_with_fix_when_available;

pub struct Permissions;

pub const UNKNOWN_PERMISSION_SCOPE: RuleCode =
    RuleCode::new("unknown-permission-scope", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const INVALID_PERMISSION_LEVEL: RuleCode =
    RuleCode::new("invalid-permission-level", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub(crate) fn is_permissions_problem(problem: &LoweringProblem) -> bool {
    matches!(
        &problem.kind,
        LoweringProblemKind::UnknownKey {
            position: MappingPosition::Permissions,
            ..
        } | LoweringProblemKind::DisallowedValue {
            domain: ValueDomain::PermissionLevel { .. },
            ..
        }
    )
}

impl Rule for Permissions {
    type Subject = PermissionsBlock;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "permissions",
        "Validate GITHUB_TOKEN permission scopes and the access level each scope accepts",
        &[&UNKNOWN_PERMISSION_SCOPE, &INVALID_PERMISSION_LEVEL],
    );

    fn check<'project>(
        &self,
        subject: &BlockView<'project, PermissionsDeclaration>,
        context: &RuleContext<'project, PermissionsBlock>,
        report: &mut Reporter,
    ) {
        let within_block: Vec<&LoweringProblem> = context
            .scope()
            .document
            .lowering_problems_inside(subject.block.span)
            .filter(|problem| is_permissions_problem(problem))
            .collect();
        let granted_scopes: Vec<&str> = match &subject.block.grant {
            PermissionGrant::PerScope(scopes) => scopes
                .iter()
                .map(|granted| permission_scope_name(granted.scope.value))
                .collect(),
            PermissionGrant::ReadAll | PermissionGrant::WriteAll => Vec::new(),
        };
        let unknown_scopes = UnknownKeysOfOneMapping::new(
            within_block.iter().filter_map(|problem| {
                let LoweringProblemKind::UnknownKey { key, .. } = &problem.kind else {
                    return None;
                };
                Some(key.as_str())
            }),
            PERMISSION_SCOPES
                .iter()
                .map(|(_, name)| *name)
                .filter(|name| !granted_scopes.contains(name)),
        );
        for problem in within_block {
            match &problem.kind {
                LoweringProblemKind::UnknownKey { key, .. } => {
                    let wording = unknown_scopes.close_spelling(key).map_or_else(
                        || {
                            DiagnosticWording::stating(format!("there is no permission \"{key}\""))
                                .with_help(format!(
                                    "the permissions are {}",
                                    quoted_list(PERMISSION_SCOPES.iter().map(|(_, name)| *name))
                                ))
                        },
                        |intended| misspelled_name_wording(key, intended),
                    );
                    report_with_fix_when_available(
                        report,
                        &UNKNOWN_PERMISSION_SCOPE,
                        problem.span,
                        wording,
                        unknown_scopes.close_spelling_rename(context, problem.span, key),
                    );
                }
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::PermissionLevel { scope },
                    found,
                    ..
                } => {
                    let levels = permission_levels_of(*scope);
                    let wording = misspelled_or_else(found, levels.iter().copied(), || {
                        DiagnosticWording::stating(format!(
                            "{} can't be \"{found}\"",
                            permission_scope_name(*scope)
                        ))
                        .with_help(format!("it can be {}", quoted_list(levels.iter().copied())))
                    });
                    report_with_fix_when_available(
                        report,
                        &INVALID_PERMISSION_LEVEL,
                        problem.span,
                        wording,
                        close_spelling_rename(context, problem.span, found, levels.iter().copied()),
                    );
                }
                LoweringProblemKind::DisallowedValue { .. }
                | LoweringProblemKind::MissingRequiredKey { .. }
                | LoweringProblemKind::MissingOneOfKeys { .. }
                | LoweringProblemKind::AmbiguousStepKind { .. }
                | LoweringProblemKind::WrongValueShape { .. }
                | LoweringProblemKind::WrongShapeOfAValueTheRunnerNeverReads { .. }
                | LoweringProblemKind::EmptyString
                | LoweringProblemKind::ExpressionNotAllowed { .. }
                | LoweringProblemKind::DuplicateKey { .. }
                | LoweringProblemKind::InsertedKeyRepeatsAKey { .. }
                | LoweringProblemKind::InvalidUsesReference { .. }
                | LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry
                | LoweringProblemKind::NoYamlDocument
                | LoweringProblemKind::AdditionalYamlDocument { .. }
                | LoweringProblemKind::UnknownEvent { .. }
                | LoweringProblemKind::DialectViolation { .. }
                | LoweringProblemKind::InsertedCollectionNotExpected { .. } => {}
            }
        }
    }
}

fn quoted_list<'name>(names: impl Iterator<Item = &'name str>) -> String {
    names
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ")
}
