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
        ExpressionSite::ActionInputDefault => (ActionManifest, "inputs.*.default"),
        ExpressionSite::ActionOutputValue => (ActionManifest, "outputs.*.value"),
        ExpressionSite::ContainerActionArgument => (ActionManifest, "runs.args.*"),
        ExpressionSite::ContainerActionEnvironmentVariables => (ActionManifest, "runs.env.*"),
        // The runner runs pre-if and post-if as the condition of an action step at upstream/actions-runner src/Runner.Worker/ActionManager.cs:387.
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

#[test]
fn every_expression_site_has_the_contexts_and_functions_of_its_schema_position() {
    let workflow = GithubTemplateSchema::workflow().unwrap();
    let action_manifest = GithubTemplateSchema::action_manifest().unwrap();
    let mut mismatches = Vec::new();
    for site in ExpressionSite::ALL {
        let (document, path) = schema_location(site);
        let (schema, root) = match document {
            SchemaDocument::Workflow => (&workflow, WORKFLOW_ROOT_DEFINITION_NAME),
            SchemaDocument::ActionManifest => {
                (&action_manifest, ACTION_MANIFEST_ROOT_DEFINITION_NAME)
            }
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
        let table_availability = table_names(site.availability());
        if *schema_availability != table_availability {
            mismatches.push((site, path, schema_availability.clone(), table_availability));
        }
    }
    assert!(
        mismatches.is_empty(),
        "sites whose availability differs from the schema:\n{mismatches:#?}"
    );
}

#[test]
fn every_site_is_listed_once() {
    let distinct: BTreeSet<ExpressionSite> = ExpressionSite::ALL.into_iter().collect();
    assert_eq!(distinct.len(), ExpressionSite::ALL.len());
}
