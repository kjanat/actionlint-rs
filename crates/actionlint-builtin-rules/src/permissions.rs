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
use actionlint_workflow_model::{MappingPosition, Permissions as PermissionsDeclaration};

pub struct Permissions;

pub const UNKNOWN_PERMISSION_SCOPE: RuleCode = RuleCode {
    name: "unknown-permission-scope",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::UNKNOWN_PERMISSION_SCOPE_PROBE],
        },
    ),
};

pub const INVALID_PERMISSION_LEVEL: RuleCode = RuleCode {
    name: "invalid-permission-level",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::MODELS_PERMISSION_WRITE_PROBE,
                github_probe_runs::PERMISSION_LEVEL_ADMIN_PROBE,
            ],
        },
    ),
};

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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "permissions",
        description: "Validate GITHUB_TOKEN permission scopes and the access level each scope accepts",
        codes: &[&UNKNOWN_PERMISSION_SCOPE, &INVALID_PERMISSION_LEVEL],
        code_families: &[],
    };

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
        for problem in within_block {
            match &problem.kind {
                LoweringProblemKind::UnknownKey { key, .. } => report.report(
                    &UNKNOWN_PERMISSION_SCOPE,
                    problem.span,
                    DiagnosticWording::stating(format!("\"{key}\" is not a permission scope"))
                        .with_help(format!(
                            "the scopes are {}",
                            quoted_list(PERMISSION_SCOPES.iter().map(|(_, name)| *name))
                        )),
                ),
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::PermissionLevel { scope },
                    found,
                    ..
                } => report.report(
                    &INVALID_PERMISSION_LEVEL,
                    problem.span,
                    DiagnosticWording::stating(format!(
                        "\"{found}\" is not an access level of {}",
                        permission_scope_name(*scope)
                    ))
                    .with_help(format!(
                        "it accepts {}",
                        quoted_list(permission_levels_of(*scope).iter().copied())
                    )),
                ),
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
