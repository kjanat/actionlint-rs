//! Built-in expression fields. Property identity is independent of the case,
//! access syntax and source range of an individual use.
use crate::ContextName;
use crate::Expr;
use crate::Expression;
use crate::Literal;
use crate::Read;
use crate::ValueType;

/// Selects a property without discarding the spelling or operand of its key.
#[derive(Clone, Copy, Debug)]
pub enum Selector<'a> {
    Property(&'a crate::Located<String>),
    Index(&'a Expression),
}

impl<'a> Selector<'a> {
    /// Returns only keys written as names or string literals.
    pub fn literal(self) -> Option<&'a str> {
        match self {
            Self::Property(name) => Some(&name.value),
            Self::Index(index) => {
                let Expr::Literal(Literal::String(key)) = index.node() else {
                    return None;
                };
                Some(key)
            }
        }
    }
}

impl Expression {
    /// The base and key of either `a.b` or `a[b]`.
    pub fn selection(&self) -> Option<(&Expression, Selector<'_>)> {
        match self.node() {
            Expr::Property { base, name } => Some((base, Selector::Property(name))),
            Expr::Index { base, index } => Some((base, Selector::Index(index))),
            Expr::Literal(_)
            | Expr::Read(_)
            | Expr::Filter(_)
            | Expr::Not(_)
            | Expr::Binary { .. }
            | Expr::Call { .. }
            | Expr::UnresolvedCall { .. }
            | Expr::Invalid(_) => None,
        }
    }
}

// One table supplies canonical names, spelling lookup, and result types.
// The context-specific enums keep fields of different objects distinct.
macro_rules! properties {
    ($name:ident { $($variant:ident : $key:literal => $kind:ident),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $key),+ }
            }
            pub const fn value_type(self) -> ValueType {
                match self { $(Self::$variant => ValueType::$kind),+ }
            }
            pub fn named(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|field| field.name().eq_ignore_ascii_case(name))
            }
        }
    }
}

properties! { GithubProperty {
    Action: "action" => String,
    ActionPath: "action_path" => String,
    ActionRef: "action_ref" => String,
    ActionRepository: "action_repository" => String,
    ActionStatus: "action_status" => String,
    Actor: "actor" => String,
    ActorId: "actor_id" => String,
    ApiUrl: "api_url" => String,
    ArtifactCacheSizeLimit: "artifact_cache_size_limit" => Number,
    Artifacts: "artifacts" => String,
    ArtifactsList: "artifacts_list" => String,
    BaseRef: "base_ref" => String,
    Env: "env" => String,
    Event: "event" => Object,
    EventName: "event_name" => String,
    EventPath: "event_path" => String,
    GraphqlUrl: "graphql_url" => String,
    HeadRef: "head_ref" => String,
    Job: "job" => String,
    Output: "output" => String,
    Path: "path" => String,
    Ref: "ref" => String,
    RefName: "ref_name" => String,
    RefProtected: "ref_protected" => Boolean,
    RefType: "ref_type" => String,
    Repository: "repository" => String,
    RepositoryId: "repository_id" => String,
    RepositoryOwner: "repository_owner" => String,
    RepositoryOwnerId: "repository_owner_id" => String,
    RepositoryVisibility: "repository_visibility" => String,
    RepositoryUrl: "repositoryUrl" => String,
    RetentionDays: "retention_days" => String,
    RunAttempt: "run_attempt" => String,
    RunId: "run_id" => String,
    RunNumber: "run_number" => String,
    SecretSource: "secret_source" => String,
    ServerUrl: "server_url" => String,
    Sha: "sha" => String,
    State: "state" => String,
    StepSummary: "step_summary" => String,
    Token: "token" => String,
    TriggeringActor: "triggering_actor" => String,
    Workflow: "workflow" => String,
    WorkflowRef: "workflow_ref" => String,
    WorkflowSha: "workflow_sha" => String,
    Workspace: "workspace" => String,
}}
properties! { RunnerProperty {
    Name: "name" => String,
    Os: "os" => String,
    Arch: "arch" => String,
    Temp: "temp" => String,
    ToolCache: "tool_cache" => String,
    Debug: "debug" => String,
    Environment: "environment" => String,
    Workspace: "workspace" => String,
}}
properties! { StrategyProperty {
    FailFast: "fail-fast" => Boolean,
    JobIndex: "job-index" => Number,
    JobTotal: "job-total" => Number,
    MaxParallel: "max-parallel" => Number,
}}
properties! { JobProperty {
    Status: "status" => String,
    CheckRunId: "check_run_id" => Number,
    WorkflowFilePath: "workflow_file_path" => String,
    WorkflowRef: "workflow_ref" => String,
    WorkflowRepository: "workflow_repository" => String,
    WorkflowSha: "workflow_sha" => String,
    Container: "container" => Object,
    Services: "services" => Object,
}}
properties! { ContainerProperty { Id: "id" => String, Network: "network" => String }}
properties! { ServiceProperty { Id: "id" => String, Network: "network" => String, Ports: "ports" => Object }}
properties! { StepProperty { Outputs: "outputs" => Object, Outcome: "outcome" => String, Conclusion: "conclusion" => String }}
properties! { ResultProperty { Outputs: "outputs" => Object, Result: "result" => String }}
properties! { SecretProperty {
    GithubToken: "GITHUB_TOKEN" => String,
    StepDebug: "ACTIONS_STEP_DEBUG" => String,
    RunnerDebug: "ACTIONS_RUNNER_DEBUG" => String,
}}

/// A field in the Actions context schema. Service, step and job keys belong
/// to an expression occurrence. Inspect them through [Expression::selection].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinProperty {
    Github(GithubProperty),
    Runner(RunnerProperty),
    Job(JobProperty),
    Strategy(StrategyProperty),
    Container(ContainerProperty),
    Service(ServiceProperty),
    ServicePort,
    Step(StepProperty),
    Need(ResultProperty),
    WorkflowJob(ResultProperty),
    Secret(SecretProperty),
}

impl BuiltinProperty {
    pub const fn context(self) -> ContextName {
        match self {
            Self::Github(_) => ContextName::Github,
            Self::Runner(_) => ContextName::Runner,
            Self::Job(_) | Self::Container(_) | Self::Service(_) | Self::ServicePort => {
                ContextName::Job
            }
            Self::Strategy(_) => ContextName::Strategy,
            Self::Step(_) => ContextName::Steps,
            Self::Need(_) => ContextName::Needs,
            Self::WorkflowJob(_) => ContextName::Jobs,
            Self::Secret(_) => ContextName::Secrets,
        }
    }
    /// Expected type when present. A schema entry alone never establishes
    /// that a context is available or its value exists in a particular run.
    pub const fn value_type(self) -> ValueType {
        match self {
            Self::Github(field) => field.value_type(),
            Self::Runner(field) => field.value_type(),
            Self::Strategy(field) => field.value_type(),
            Self::Job(field) => field.value_type(),
            Self::Container(field) => field.value_type(),
            Self::Service(field) => field.value_type(),
            Self::ServicePort => ValueType::String,
            Self::Step(field) => field.value_type(),
            Self::Need(field) | Self::WorkflowJob(field) => field.value_type(),
            Self::Secret(field) => field.value_type(),
        }
    }
}

impl Expression {
    fn root_context(&self) -> Option<ContextName> {
        let Expr::Read(r) = self.node() else {
            return None;
        };
        let Read::Context(name) = r.value else {
            return None;
        };
        Some(name)
    }

    /// Identifies fixed fields even under a dynamic service, step or job key.
    /// A computed choice of the field itself stays unresolved.
    ///
    /// ```
    /// use actionlint_model::*;
    /// let source = Source::new("ci.yml", "runner.OS");
    /// let expr = Expression::new(source.whole(), Expr::Property {
    ///     base: Expression::read(source.span(0..6).unwrap(), Read::Context(ContextName::Runner)),
    ///     name: source.span(7..9).unwrap().bind("OS".into()),
    /// });
    /// assert_eq!(expr.builtin_property(), Some(BuiltinProperty::Runner(RunnerProperty::Os)));
    /// assert_eq!(expr.selection().unwrap().1.literal(), Some("OS"));
    /// ```
    pub fn builtin_property(&self) -> Option<BuiltinProperty> {
        use BuiltinProperty as P;
        if let Expr::Read(r) = self.node() {
            return match &r.value {
                Read::StepOutcome(_) => Some(P::Step(StepProperty::Outcome)),
                Read::StepConclusion(_) => Some(P::Step(StepProperty::Conclusion)),
                Read::WorkflowJobResult(_) => Some(P::WorkflowJob(ResultProperty::Result)),
                Read::JobResult(_) => Some(P::Need(ResultProperty::Result)),
                Read::Secret(key) => SecretProperty::named(key).map(P::Secret),
                Read::Context(_)
                | Read::Env(_)
                | Read::Input(_)
                | Read::Variable(_)
                | Read::Matrix(_)
                | Read::StepOutput(_)
                | Read::JobOutput(_)
                | Read::WorkflowJobOutput(_)
                | Read::Unresolved { .. } => None,
            };
        }
        let (base, key) = self.selection()?;
        if let Some(context) = base.root_context() {
            let name = key.literal()?;
            return match context {
                ContextName::Github => GithubProperty::named(name).map(P::Github),
                ContextName::Runner => RunnerProperty::named(name).map(P::Runner),
                ContextName::Job => JobProperty::named(name).map(P::Job),
                ContextName::Strategy => StrategyProperty::named(name).map(P::Strategy),
                ContextName::Secrets => SecretProperty::named(name).map(P::Secret),
                ContextName::Env
                | ContextName::Vars
                | ContextName::Jobs
                | ContextName::Steps
                | ContextName::Matrix
                | ContextName::Needs
                | ContextName::Inputs => None,
            };
        }
        let (parent, parent_key) = base.selection()?;
        match parent.root_context() {
            Some(ContextName::Steps) => StepProperty::named(key.literal()?).map(P::Step),
            Some(ContextName::Jobs) => ResultProperty::named(key.literal()?).map(P::WorkflowJob),
            Some(ContextName::Needs) => ResultProperty::named(key.literal()?).map(P::Need),
            Some(ContextName::Job)
                if JobProperty::named(parent_key.literal()?) == Some(JobProperty::Container) =>
            {
                ContainerProperty::named(key.literal()?).map(P::Container)
            }
            _ if parent.is_services_map() => ServiceProperty::named(key.literal()?).map(P::Service),
            _ if parent
                .selection()
                .is_some_and(|(services, _)| services.is_services_map())
                && ServiceProperty::named(parent_key.literal()?)
                    == Some(ServiceProperty::Ports) =>
            {
                Some(P::ServicePort)
            }
            _ => None,
        }
    }
    fn is_services_map(&self) -> bool {
        self.selection().is_some_and(|(base, key)| {
            base.root_context() == Some(ContextName::Job)
                && key.literal().and_then(JobProperty::named) == Some(JobProperty::Services)
        })
    }
}
