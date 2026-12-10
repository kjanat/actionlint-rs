use crate::github_probe_runs;
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    BlockView, GithubRunEffect, PermissionsBlock, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata, RunEffectEvidence,
};
use actionlint_workflow_lowering::{
    LoweringProblem, LoweringProblemKind, PERMISSION_SCOPES, ValueDomain, permission_levels_of,
    permission_scope_name,
};
use actionlint_workflow_model::{
    MappingPosition, PermissionGrant, Permissions as PermissionsDeclaration,
};

use crate::source_text_edits::{
    close_spelling_rename, close_spelling_rename_of_unknown_key, report_with_fix_when_available,
};

pub struct Permissions;

pub const UNKNOWN_PERMISSION_SCOPE: RuleCode = RuleCode::new(
    "unknown-permission-scope",
    Severity::Error,
    GithubRunEffect::RunFailsAtLoadOrStartup(RunEffectEvidence::MeasuredOnGithub {
        measurements: &[github_probe_runs::UNKNOWN_PERMISSION_SCOPE_PROBE],
    }),
);

pub const INVALID_PERMISSION_LEVEL: RuleCode = RuleCode::new(
    "invalid-permission-level",
    Severity::Error,
    GithubRunEffect::RunFailsAtLoadOrStartup(RunEffectEvidence::MeasuredOnGithub {
        measurements: &[
            github_probe_runs::MODELS_PERMISSION_WRITE_PROBE,
            github_probe_runs::PERMISSION_LEVEL_ADMIN_PROBE,
        ],
    }),
);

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
        let problems = &context.scope().document.problems().lowering_problems;
        let within_block = problems.iter().filter(|problem| {
            subject.block.span.contains_span(problem.span) && is_permissions_problem(problem)
        });
        let granted_scopes: Vec<&str> = match &subject.block.grant {
            PermissionGrant::PerScope(scopes) => scopes
                .iter()
                .map(|granted| permission_scope_name(granted.scope.value))
                .collect(),
            PermissionGrant::ReadAll | PermissionGrant::WriteAll => Vec::new(),
        };
        let unknown_scopes: Vec<&str> = within_block
            .clone()
            .filter_map(|problem| {
                let LoweringProblemKind::UnknownKey { key, .. } = &problem.kind else {
                    return None;
                };
                Some(key.as_str())
            })
            .collect();
        for problem in within_block {
            match &problem.kind {
                LoweringProblemKind::UnknownKey { key, .. } => {
                    let wording =
                        DiagnosticWording::stating(format!("\"{key}\" is not a permission scope"))
                            .with_help(format!(
                                "the scopes are {}",
                                quoted_list(PERMISSION_SCOPES.iter().map(|(_, name)| *name))
                            ));
                    let ungranted_scopes: Vec<&str> = PERMISSION_SCOPES
                        .iter()
                        .map(|(_, name)| *name)
                        .filter(|name| !granted_scopes.contains(name))
                        .collect();
                    report_with_fix_when_available(
                        report,
                        &UNKNOWN_PERMISSION_SCOPE,
                        problem.span,
                        wording,
                        close_spelling_rename_of_unknown_key(
                            context,
                            problem.span,
                            key,
                            &unknown_scopes,
                            &ungranted_scopes,
                        ),
                    );
                }
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::PermissionLevel { scope },
                    found,
                    ..
                } => {
                    let levels = permission_levels_of(*scope);
                    let wording = DiagnosticWording::stating(format!(
                        "\"{found}\" is not an access level of {}",
                        permission_scope_name(*scope)
                    ))
                    .with_help(format!(
                        "it accepts {}",
                        quoted_list(levels.iter().copied())
                    ));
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
