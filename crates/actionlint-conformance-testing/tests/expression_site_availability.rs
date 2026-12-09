use std::collections::BTreeSet;

use actionlint_conformance_testing::{
    ACTION_MANIFEST_ROOT_DEFINITION_NAME, AllowedContext, DefinitionName, GithubTemplateSchema,
    MaximumArgumentCount as SchemaMaximumArgumentCount, SchemaPath, WORKFLOW_ROOT_DEFINITION_NAME,
};
use actionlint_expression_semantics::{ExpressionSite, MaximumArgumentCount, SiteAvailability};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SchemaDocument {
    Workflow,
    ActionManifest,
}

fn schema_location(site: ExpressionSite) -> (SchemaDocument, &'static str) {
    use SchemaDocument::{ActionManifest, Workflow};
    match site {
        ExpressionSite::WorkflowRunName => (Workflow, "run-name"),
        ExpressionSite::WorkflowEnvironmentVariables => (Workflow, "env.*"),
        ExpressionSite::WorkflowConcurrency => (Workflow, "concurrency"),
        ExpressionSite::WorkflowCallInputDefault => (Workflow, "on.workflow_call.inputs.*.default"),
        ExpressionSite::WorkflowCallOutputValue => (Workflow, "on.workflow_call.outputs.*.value"),
        ExpressionSite::JobName => (Workflow, "jobs.*.name"),
        ExpressionSite::JobCondition => (Workflow, "jobs.*.if"),
        ExpressionSite::JobStrategy => (Workflow, "jobs.*.strategy"),
        ExpressionSite::JobRunsOn => (Workflow, "jobs.*.runs-on"),
        ExpressionSite::JobTimeoutMinutes => (Workflow, "jobs.*.timeout-minutes"),
        ExpressionSite::JobCancelTimeoutMinutes => (Workflow, "jobs.*.cancel-timeout-minutes"),
        ExpressionSite::JobContinueOnError => (Workflow, "jobs.*.continue-on-error"),
        ExpressionSite::JobContainer => (Workflow, "jobs.*.container"),
        ExpressionSite::JobContainerEnvironmentVariables => (Workflow, "jobs.*.container.env.*"),
        ExpressionSite::JobContainerCredentials => (Workflow, "jobs.*.container.credentials"),
        ExpressionSite::JobServices => (Workflow, "jobs.*.services.*"),
        ExpressionSite::JobServiceEnvironmentVariables => (Workflow, "jobs.*.services.*.env.*"),
        ExpressionSite::JobServiceCredentials => (Workflow, "jobs.*.services.*.credentials"),
        ExpressionSite::JobEnvironmentVariables => (Workflow, "jobs.*.env.*"),
        ExpressionSite::JobDeploymentEnvironment => (Workflow, "jobs.*.environment"),
        ExpressionSite::JobDeploymentEnvironmentName => (Workflow, "jobs.*.environment.name"),
        ExpressionSite::JobDeploymentEnvironmentUrl => (Workflow, "jobs.*.environment.url"),
        ExpressionSite::JobConcurrency => (Workflow, "jobs.*.concurrency"),
        ExpressionSite::JobOutputValue => (Workflow, "jobs.*.outputs.*"),
        ExpressionSite::JobDefaultsRun => (Workflow, "jobs.*.defaults.run"),
        ExpressionSite::JobSnapshotCondition => (Workflow, "jobs.*.snapshot.if"),
        ExpressionSite::ReusableWorkflowCallInput => (Workflow, "jobs.*.with.*"),
        ExpressionSite::ReusableWorkflowCallSecret => (Workflow, "jobs.*.secrets.*"),
        ExpressionSite::JobStepName => (Workflow, "jobs.*.steps.*.name"),
        ExpressionSite::JobStepCondition => (Workflow, "jobs.*.steps.*.if"),
        ExpressionSite::JobStepContinueOnError => (Workflow, "jobs.*.steps.*.continue-on-error"),
        ExpressionSite::JobStepTimeoutMinutes => (Workflow, "jobs.*.steps.*.timeout-minutes"),
        ExpressionSite::JobStepRunScript => (Workflow, "jobs.*.steps.*.run"),
        ExpressionSite::JobStepWorkingDirectory => (Workflow, "jobs.*.steps.*.working-directory"),
        ExpressionSite::JobStepEnvironmentVariables => (Workflow, "jobs.*.steps.*.env.*"),
        ExpressionSite::JobStepInputs => (Workflow, "jobs.*.steps.*.with.*"),
        ExpressionSite::JobStepWaitTargets => (Workflow, "jobs.*.steps.*.wait"),
        ExpressionSite::JobStepCancelTarget => (Workflow, "jobs.*.steps.*.cancel"),
        ExpressionSite::ActionInputDefault => (ActionManifest, "inputs.*.default"),
        ExpressionSite::ActionOutputValue => (ActionManifest, "outputs.*.value"),
        ExpressionSite::ContainerActionArgument => (ActionManifest, "runs.args.*"),
        ExpressionSite::ContainerActionEnvironmentVariables => (ActionManifest, "runs.env.*"),
        // The runner runs `pre-if` and `post-if` as the condition of an action step.
        //
        // - `pre-if`: [`ActionManager.cs`, line 387][pre-if]
        // - `post-if`: [`ActionRunner.cs`, line 133][post-if]
        //
        // [pre-if]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L387
        // [post-if]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionRunner.cs#L133
        ExpressionSite::ActionLifecycleCondition => (ActionManifest, "runs.steps.*.if"),
        ExpressionSite::CompositeStepName => (ActionManifest, "runs.steps.*.name"),
        ExpressionSite::CompositeStepCondition => (ActionManifest, "runs.steps.*.if"),
        ExpressionSite::CompositeStepContinueOnError => {
            (ActionManifest, "runs.steps.*.continue-on-error")
        }
        ExpressionSite::CompositeStepRunScript => (ActionManifest, "runs.steps.*.run"),
        ExpressionSite::CompositeStepWorkingDirectory => {
            (ActionManifest, "runs.steps.*.working-directory")
        }
        ExpressionSite::CompositeStepShell => (ActionManifest, "runs.steps.*.shell"),
        ExpressionSite::CompositeStepEnvironmentVariables => (ActionManifest, "runs.steps.*.env.*"),
        ExpressionSite::CompositeStepInputs => (ActionManifest, "runs.steps.*.with.*"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum AvailableName {
    Context(String),
    Function {
        name: String,
        minimum: u32,
        maximum: Option<u32>,
    },
}

fn table_names(availability: SiteAvailability) -> BTreeSet<AvailableName> {
    let contexts = availability
        .contexts
        .iter()
        .map(|context| AvailableName::Context(context.name().to_owned()));
    let functions = availability
        .special_functions
        .iter()
        .map(|special| AvailableName::Function {
            name: special.function.canonical_name().to_ascii_lowercase(),
            minimum: u32::try_from(special.arguments.minimum).unwrap(),
            maximum: match special.arguments.maximum {
                MaximumArgumentCount::Bounded(maximum) => Some(u32::try_from(maximum).unwrap()),
                MaximumArgumentCount::Unbounded => None,
            },
        });
    contexts.chain(functions).collect()
}

fn schema_names(contexts: &BTreeSet<AllowedContext>) -> BTreeSet<AvailableName> {
    contexts
        .iter()
        .map(|context| match context {
            AllowedContext::NamedContext { name } => {
                AvailableName::Context(name.as_str().to_owned())
            }
            AllowedContext::Function {
                name,
                minimum_argument_count,
                maximum_argument_count,
            } => AvailableName::Function {
                name: name.as_str().to_ascii_lowercase(),
                minimum: *minimum_argument_count,
                maximum: match maximum_argument_count {
                    SchemaMaximumArgumentCount::Bounded(maximum) => Some(*maximum),
                    SchemaMaximumArgumentCount::Unbounded => None,
                },
            },
        })
        .collect()
}

/// The schema gives these positions no context, and GitHub loaded an expression there.
///
/// - `wait: ${{ github.run_id }}`: the workflow ran
///   ([probe file][wait-with-expression], [run][wait-with-expression-run])
/// - `cancel: ${{ github.run_id }}`: the workflow ran
///   ([probe file][expression-in-cancel], [run][expression-in-cancel-run])
///
/// [wait-with-expression]: https://github.com/kjanat/actionlint-rs/blob/2a070a00d9f72aa65865364c451cd61f2761bbf2/.github/workflows/probe-wait-with-expression.yml
/// [wait-with-expression-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48074542905
/// [expression-in-cancel]: https://github.com/kjanat/actionlint-rs/blob/84cdb1bc0eac4c2c31a6bd154bfd6fda2cc127fd/.github/workflows/probe-expression-in-cancel.yml
/// [expression-in-cancel-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48080443480
const SITES_WHERE_GITHUB_LOADED_AN_EXPRESSION_THE_SCHEMA_FORBIDS: [ExpressionSite; 2] = [
    ExpressionSite::JobStepWaitTargets,
    ExpressionSite::JobStepCancelTarget,
];

fn schema_availability(
    workflow: &GithubTemplateSchema,
    action_manifest: &GithubTemplateSchema,
    site: ExpressionSite,
) -> BTreeSet<AvailableName> {
    let (document, path) = schema_location(site);
    let (schema, root) = match document {
        SchemaDocument::Workflow => (workflow, WORKFLOW_ROOT_DEFINITION_NAME),
        SchemaDocument::ActionManifest => (action_manifest, ACTION_MANIFEST_ROOT_DEFINITION_NAME),
    };
    let reached = schema
        .reach_definitions(
            &DefinitionName::new(root),
            &SchemaPath::parse(path).unwrap(),
        )
        .unwrap();
    let distinct: BTreeSet<BTreeSet<AvailableName>> = reached
        .iter()
        .map(|definition| schema_names(&definition.inherited_allowed_contexts))
        .collect();
    let distinct: Vec<BTreeSet<AvailableName>> = distinct.into_iter().collect();
    let [schema_availability] = distinct.as_slice() else {
        panic!("{site:?} at {path} reaches definitions that disagree or none: {reached:?}");
    };
    schema_availability.clone()
}

#[test]
#[ignore = "mise run test:compatibility reads the workflow and action manifest schemas from upstream/"]
fn every_expression_site_has_the_contexts_and_functions_of_its_schema_position() {
    let workflow = GithubTemplateSchema::workflow().unwrap();
    let action_manifest = GithubTemplateSchema::action_manifest().unwrap();
    let mut mismatches = Vec::new();
    for site in ExpressionSite::ALL {
        let schema_availability = schema_availability(&workflow, &action_manifest, site);
        let expected_schema_availability =
            if SITES_WHERE_GITHUB_LOADED_AN_EXPRESSION_THE_SCHEMA_FORBIDS.contains(&site) {
                BTreeSet::new()
            } else {
                table_names(site.availability())
            };
        if schema_availability != expected_schema_availability {
            mismatches.push((site, schema_availability, expected_schema_availability));
        }
    }
    similar_asserts::assert_eq!(actual: mismatches, expected: Vec::new());
}

#[test]
fn wait_and_cancel_targets_take_the_step_contexts_where_github_loaded_an_expression_the_schema_forbids()
 {
    similar_asserts::assert_eq!(
        actual: SITES_WHERE_GITHUB_LOADED_AN_EXPRESSION_THE_SCHEMA_FORBIDS
            .map(|site| (site, site.availability())),
        expected: SITES_WHERE_GITHUB_LOADED_AN_EXPRESSION_THE_SCHEMA_FORBIDS
            .map(|site| (site, ExpressionSite::JobStepContinueOnError.availability())),
    );
}
