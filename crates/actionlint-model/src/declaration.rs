use crate::*;
use std::collections::BTreeMap;
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Runtime,
    Boolean(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
    Expression(Expression),
    Template(Vec<Part>),
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::String(text.into())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    Expression(Expression),
}

/// Source order matters when an insert and an explicit key can supply the same name.
pub type Mapping = Vec<Located<Entry>>;

/// A single mapping contribution. Repeated insertions and computed keys keep separate
/// identities even when their names are unavailable.
#[derive(Debug, PartialEq)]
pub enum Entry {
    Set { name: String, value: Value },
    Computed { key: Expression, value: Value },
    Insert(Expression),
    InsertMapping(Mapping),
}

impl Entry {
    pub fn set(name: impl Into<String>, value: impl Into<Value>) -> Self {
        Self::Set {
            name: name.into(),
            value: value.into(),
        }
    }
}

/// An authored workflow snapshot. Use [Workflow::instance] for an expansion or
/// [Workflow::execution] to inspect a step job in one scenario.
#[derive(Debug)]
pub struct Workflow {
    key: WorkflowId,
    pub source: Source,
    pub description: Option<Located<String>>,
    pub rejected: Vec<Fragment>,
    pub name: Option<Located<String>>,
    pub run_name: Option<Located<Text>>,
    pub triggers: Vec<Located<Trigger>>,
    pub env: Option<Setting<Mapping>>,
    pub defaults: Option<Located<Setting<Defaults>>>,
    pub permissions: Option<Located<Permissions>>,
    pub concurrency: Option<Located<Concurrency>>,
    pub cache_mode: Option<Located<Setting<CacheMode>>>,
    pub jobs: Vec<Job>,
}

impl Workflow {
    pub fn key(&self) -> WorkflowId {
        self.key
    }
    pub fn new(source: Source) -> Self {
        Self {
            key: Id::fresh(),
            source,
            description: None,
            rejected: vec![],
            name: None,
            run_name: None,
            triggers: vec![],
            env: None,
            defaults: None,
            permissions: None,
            concurrency: None,
            cache_mode: None,
            jobs: vec![],
        }
    }

    pub fn job(&self, id: &str) -> Option<&Job> {
        self.jobs
            .iter()
            .find(|job| job.id.value.eq_ignore_ascii_case(id))
    }
}

#[derive(Debug)]
pub enum InputType {
    Boolean(Option<Located<Setting<bool>>>),
    Number(Option<Located<Setting<f64>>>),
    String(Option<Located<Text>>),
}

#[derive(Debug)]
pub enum DispatchType {
    Scalar(InputType),
    Choice {
        options: Vec<String>,
        default: Option<Located<String>>,
    },
    Environment(Option<Located<String>>),
}

#[derive(Debug)]
pub struct Input<T> {
    pub id: Located<String>,
    pub kind: T,
    pub description: Option<Located<String>>,
    pub required: Option<Located<bool>>,
}

#[derive(Debug)]
pub struct Secret {
    pub id: Located<String>,
    pub description: Option<Located<String>>,
    pub required: Option<Located<bool>>,
}

#[derive(Debug)]
pub enum Concurrency {
    Group(Located<Text>),
    Configured {
        group: Located<Text>,
        cancel_in_progress: Option<Located<Setting<bool>>>,
        queue: Option<Located<Setting<Queue>>>,
    },
    Expression(Expression),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Queue {
    Single,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheMode {
    None,
    Read,
    ReadWrite,
    WriteOnly,
}

#[derive(Debug, Default)]
pub struct Defaults {
    pub shell: Option<Located<Text>>,
    pub working_directory: Option<Located<Text>>,
}

#[derive(Debug)]
pub enum Permissions {
    ReadAll,
    WriteAll,
    /// Omitted scopes receive no access.
    Scopes(Grants),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    None,
    Read,
    Write,
}

impl Permissions {
    /// Comparison rank used by the runner for reusable calls. A read rank for
    /// id-token under read-all does not authorize token issuance.
    pub fn access(&self, scope: Scope) -> Access {
        match self {
            Self::ReadAll if scope == Scope::CopilotRequests => Access::None,
            Self::ReadAll => Access::Read,
            Self::WriteAll if matches!(scope, Scope::Models | Scope::VulnerabilityAlerts) => {
                Access::Read
            }
            Self::WriteAll => Access::Write,
            Self::Scopes(scopes) => scopes.0.get(&scope).copied().unwrap_or(Access::None),
        }
    }
}

/// One declaration, shared by every row and retry. The body determines whether this job
/// selects a worker or calls another workflow.
#[derive(Debug)]
pub struct Job {
    key: JobId,
    pub id: Located<String>,
    pub rejected: Vec<Fragment>,
    pub name: Option<Located<Text>>,
    pub needs: Vec<Located<Need>>,
    pub condition: Option<Expression>,
    pub strategy: Option<Setting<Strategy>>,
    pub permissions: Option<Located<Permissions>>,
    pub concurrency: Option<Located<Concurrency>>,
    pub cache_mode: Option<Located<Setting<CacheMode>>>,
    pub kind: JobKind,
}

impl Job {
    pub fn key(&self) -> JobId {
        self.key
    }
    pub fn new(id: Located<String>, kind: JobKind) -> Self {
        Self {
            key: Id::fresh(),
            id,
            rejected: vec![],
            kind,
            name: None,
            needs: vec![],
            condition: None,
            strategy: None,
            permissions: None,
            concurrency: None,
            cache_mode: None,
        }
    }
}

#[derive(Debug)]
pub struct Strategy {
    /// Includes insertions at their authored positions, even between
    /// fail-fast and matrix. Literal insertions retain typed children.
    pub fields: Vec<Located<StrategyField>>,
}

#[derive(Debug)]
pub enum StrategyField {
    Matrix(Matrix),
    FailFast(Setting<bool>),
    MaxParallel(Setting<f64>),
    Insert(Setting<Strategy>),
}

pub type Combinations = Setting<Vec<Setting<Mapping>>>;

#[derive(Debug)]
pub enum Matrix {
    Expression(Expression),
    Axes {
        axes: Mapping,
        include: Option<Located<Combinations>>,
        exclude: Option<Located<Combinations>>,
    },
}

#[derive(Debug)]
pub enum JobKind {
    Steps(Box<StepJob>),
    Call {
        workflow: Call<Workflow>,
        secrets: Secrets,
    },
}

#[derive(Debug)]
pub enum Secrets {
    Inherit(Span),
    Pass(Mapping),
}

#[derive(Debug)]
pub struct StepJob {
    pub runs_on: Located<RunsOn>,
    pub env: Option<Setting<Mapping>>,
    pub defaults: Option<Located<Setting<Defaults>>>,
    pub deployment: Option<Setting<Deployment>>,
    pub container: Option<Setting<Container>>,
    pub services: Option<Setting<Services>>,
    pub snapshot: Option<Located<Snapshot>>,
    pub cancel_timeout_minutes: Option<Located<Setting<f64>>>,
    pub outputs: Mapping,
    pub steps: Vec<Step>,
    pub timeout_minutes: Option<Located<Setting<f64>>>,
    pub continue_on_error: Option<Located<Setting<bool>>>,
}

impl StepJob {
    pub fn new(runs_on: Located<RunsOn>, steps: Vec<Step>) -> Self {
        Self {
            runs_on,
            steps,
            env: None,
            defaults: None,
            deployment: None,
            container: None,
            services: None,
            snapshot: None,
            cancel_timeout_minutes: None,
            outputs: vec![],
            timeout_minutes: None,
            continue_on_error: None,
        }
    }
}

#[derive(Debug)]
pub enum RunsOn {
    /// An incomplete job. The span marks where the selector belongs.
    Missing,
    Labels(Vec<Text>),
    /// The mapping spelling without a group. The labels value can be
    /// computed independently of the surrounding mapping.
    LabelMapping(Located<Setting<Vec<Located<Text>>>>),
    Group {
        name: Located<Text>,
        labels: Option<Setting<Vec<Located<Text>>>>,
    },
    Expression(Expression),
}

#[derive(Debug)]
pub struct Deployment {
    pub name: Located<Text>,
    pub url: Option<Located<Text>>,
    pub deployment: Option<Located<Setting<bool>>>,
}

#[derive(Debug)]
pub enum Snapshot {
    ImageName(Located<String>),
    Configured {
        image_name: Located<Text>,
        condition: Option<Expression>,
        version: Option<Located<Text>>,
    },
}

#[derive(Debug)]
pub enum ServiceEntry {
    Named {
        name: Located<Text>,
        definition: Setting<Box<Service>>,
    },
    Insert(Setting<Services>),
}
pub type Services = Vec<Located<ServiceEntry>>;

#[derive(Debug)]
pub struct Service {
    pub container: Container,
    pub entrypoint: Option<Located<Text>>,
    pub command: Option<Located<Text>>,
}

/// A blank scalar disables the container. A mapping requires an image.
#[derive(Debug)]
pub enum ContainerImage {
    Scalar(Located<Text>),
    Configured(Option<Located<Text>>),
}
impl ContainerImage {
    pub fn value(&self) -> Option<&Located<Text>> {
        match self {
            Self::Scalar(image) | Self::Configured(Some(image)) => Some(image),
            Self::Configured(None) => None,
        }
    }
}

#[derive(Debug)]
pub struct Container {
    pub image: ContainerImage,
    pub env: Option<Setting<Mapping>>,
    pub ports: Option<Setting<Vec<Located<Text>>>>,
    pub volumes: Option<Setting<Vec<Located<Text>>>>,
    pub credentials: Option<Setting<RegistryCredentials>>,
    pub options: Option<Located<Text>>,
}

impl Container {
    pub fn new(image: Located<Text>) -> Self {
        Self::from_image(ContainerImage::Scalar(image))
    }
    pub fn configured(image: Option<Located<Text>>) -> Self {
        Self::from_image(ContainerImage::Configured(image))
    }
    fn from_image(image: ContainerImage) -> Self {
        Self {
            image,
            env: None,
            ports: None,
            volumes: None,
            credentials: None,
            options: None,
        }
    }
}

/// A registry password is referenced at the use site. A literal source
/// can be identified without duplicating sensitive contents.
#[derive(Debug)]
pub struct RegistryCredentials {
    pub username: Located<Text>,
    pub password: CredentialRef,
}
#[derive(Debug)]
pub enum CredentialRef {
    Expression(Expression),
    Literal(Span),
}

/// The manifest and interface shared by invocations. Each implementation carries its own
/// output form.
#[derive(Debug)]
pub struct Action {
    key: ActionId,
    pub source: Source,
    pub description: Option<Located<String>>,
    pub rejected: Vec<Fragment>,
    pub name: Option<Located<String>>,
    pub author: Option<Located<String>>,
    pub branding: Option<Branding>,
    pub inputs: Vec<Input<ActionInput>>,
    pub runs: ActionKind,
}

impl Action {
    pub fn new(source: Source, runs: ActionKind) -> Self {
        Self {
            key: Id::fresh(),
            source,
            name: None,
            description: None,
            author: None,
            branding: None,
            inputs: vec![],
            runs,
            rejected: vec![],
        }
    }
    pub fn key(&self) -> ActionId {
        self.key
    }
}

#[derive(Debug)]
pub struct Branding {
    pub icon: Option<Located<String>>,
    pub color: Option<Located<String>>,
}

#[derive(Debug, Default)]
pub struct ActionInput {
    pub default: Option<Located<Text>>,
    pub deprecation: Option<Located<String>>,
}

#[derive(Debug)]
pub struct ActionOutput {
    pub name: Located<String>,
    pub description: Option<Located<String>>,
}

#[derive(Debug)]
pub struct Hook {
    pub entrypoint: Located<String>,
    pub condition: Option<Expression>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeRuntime {
    Node12,
    Node16,
    Node20,
    Node24,
}

#[derive(Debug)]
pub enum DockerImage {
    Dockerfile(String),
    Registry(String),
}

#[derive(Debug)]
pub enum ActionKind {
    Composite {
        steps: CompositeSteps,
        outputs: Vec<OutputBinding>,
    },
    JavaScript {
        runtime: Located<NodeRuntime>,
        main: Located<String>,
        pre: Option<Hook>,
        post: Option<Hook>,
        outputs: Vec<ActionOutput>,
    },
    Docker {
        image: Located<DockerImage>,
        entrypoint: Option<Located<String>>,
        args: Vec<Located<Text>>,
        env: Mapping,
        pre: Option<Hook>,
        post: Option<Hook>,
        outputs: Vec<ActionOutput>,
    },
    Plugin {
        plugin: Located<String>,
        outputs: Vec<ActionOutput>,
    },
    Invalid(Fragment),
}

/// A composite cannot create a second scheduling scope. Invalid children
/// remain available as rejected source without becoming runnable steps.
#[derive(Debug)]
pub struct CompositeSteps(Vec<Step>);

impl CompositeSteps {
    pub fn new(steps: Vec<Step>) -> Result<Self, InvalidChild> {
        for (index, step) in steps.iter().enumerate() {
            if matches!(step.kind, StepKind::Invalid(_)) {
                continue;
            }
            let Some(options) = step.options() else {
                return Err(InvalidChild { steps, index });
            };
            if options.background.is_some()
                || options.timeout_minutes.is_some()
                || matches!(&step.kind, StepKind::Run { settings, .. } if settings.shell.is_none())
            {
                return Err(InvalidChild { steps, index });
            }
        }
        Ok(Self(steps))
    }
    pub fn steps(&self) -> &[Step] {
        &self.0
    }
}

/// A failed conversion gives the editor the entire source sequence back.
#[derive(Debug)]
pub struct InvalidChild {
    pub index: usize,
    pub steps: Vec<Step>,
}

/// Parallel groups contain operations and malformed source fragments. GitHub has accepted a redundant
/// background flag on a member even though a schema can reject that spelling.
#[derive(Debug)]
pub struct ParallelGroup(Vec<Step>);
impl ParallelGroup {
    pub fn new(steps: Vec<Step>) -> Result<Self, InvalidChild> {
        if let Some(index) = steps
            .iter()
            .position(|step| step.options().is_none() && !matches!(step.kind, StepKind::Invalid(_)))
        {
            return Err(InvalidChild { steps, index });
        }
        Ok(Self(steps))
    }
    pub fn steps(&self) -> &[Step] {
        &self.0
    }
}

/// A declaration within a job, group or composite. [Timeline::instances] finds each occurrence
/// in a particular job attempt.
#[derive(Debug)]
pub struct Step {
    key: StepId,
    pub span: Span,
    pub rejected: Vec<Fragment>,
    pub id: Option<Located<String>>,
    pub name: Option<Located<Text>>,
    pub continue_on_error: Option<Located<Setting<bool>>>,
    pub kind: StepKind,
}

impl Step {
    pub fn key(&self) -> StepId {
        self.key
    }
    pub fn new(span: Span, kind: StepKind) -> Self {
        Self {
            key: Id::fresh(),
            span,
            rejected: vec![],
            kind,
            id: None,
            name: None,
            continue_on_error: None,
        }
    }

    pub fn run(script: Located<Text>) -> Self {
        Self::new(
            script.span.clone(),
            StepKind::Run {
                script,
                settings: Defaults::default(),
                options: StepOptions::default(),
            },
        )
    }

    pub fn uses(action: Call<Action>) -> Self {
        Self::new(
            action.uses.span.clone(),
            StepKind::Uses {
                action,
                options: StepOptions::default(),
            },
        )
    }

    pub fn condition(&self) -> Option<&Expression> {
        self.options()?.condition.as_ref()
    }

    pub fn options_mut(&mut self) -> Option<&mut StepOptions> {
        match &mut self.kind {
            StepKind::Run { options, .. }
            | StepKind::Uses { options, .. }
            | StepKind::Docker { options, .. } => Some(options),
            StepKind::Parallel(_)
            | StepKind::Wait(_)
            | StepKind::WaitAll(_)
            | StepKind::Cancel(_)
            | StepKind::Invalid(_) => None,
        }
    }

    pub fn options(&self) -> Option<&StepOptions> {
        match &self.kind {
            StepKind::Run { options, .. }
            | StepKind::Uses { options, .. }
            | StepKind::Docker { options, .. } => Some(options),
            StepKind::Parallel(_)
            | StepKind::Wait(_)
            | StepKind::WaitAll(_)
            | StepKind::Cancel(_)
            | StepKind::Invalid(_) => None,
        }
    }

    pub fn composite(&self) -> Option<(&Action, &[Step])> {
        let StepKind::Uses { action, .. } = &self.kind else {
            return None;
        };
        let target = action.target()?;
        let ActionKind::Composite { steps, .. } = &target.runs else {
            return None;
        };
        Some((target, steps.steps()))
    }
}

#[derive(Debug, Default)]
pub struct StepOptions {
    pub env: Option<Setting<Mapping>>,
    pub timeout_minutes: Option<Located<Setting<f64>>>,
    pub condition: Option<Expression>,
    pub background: Option<Located<bool>>,
}

#[derive(Debug)]
pub enum StepKind {
    Run {
        script: Located<Text>,
        settings: Defaults,
        options: StepOptions,
    },
    Uses {
        action: Call<Action>,
        options: StepOptions,
    },
    Docker {
        image: Located<String>,
        args: Option<Located<Text>>,
        entrypoint: Option<Located<Text>>,
        inputs: Setting<Mapping>,
        options: StepOptions,
    },
    Parallel(ParallelGroup),
    Wait(WaitTargets),
    WaitAll(WaitAll),
    Cancel(Located<Text>),
    Invalid(Fragment),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitAll {
    Bare,
    True,
}

impl Value {
    pub fn reads(&self) -> impl Iterator<Item = &Located<Read>> {
        let mut reads = Vec::new();
        self.collect_reads(&mut reads);
        reads.into_iter()
    }

    fn collect_reads<'a>(&'a self, reads: &mut Vec<&'a Located<Read>>) {
        match self {
            Self::Expression(expression) => reads.extend(expression.reads()),
            Self::Template(parts) => {
                for part in parts {
                    if let Part::Expression(expression) = part {
                        reads.extend(expression.reads());
                    }
                }
            }
            Self::Array(values) => values.iter().for_each(|v| v.collect_reads(reads)),
            Self::Object(values) => values.values().for_each(|v| v.collect_reads(reads)),
            Self::Runtime | Self::Null | Self::Boolean(_) | Self::Number(_) | Self::String(_) => {}
        }
    }
}

/// Visits the entries contributed by literal insertions in place. The outer
/// insertion itself remains accessible through the original mapping.
pub fn entries(mapping: &Mapping) -> impl Iterator<Item = &Located<Entry>> {
    let mut stack = vec![mapping.iter()];
    std::iter::from_fn(move || {
        loop {
            match stack.last_mut()?.next() {
                Some(entry) => {
                    if let Entry::InsertMapping(children) = &entry.value {
                        stack.push(children.iter());
                    } else {
                        return Some(entry);
                    }
                }
                None => {
                    stack.pop();
                }
            }
        }
    })
}

pub fn binding<'a>(mapping: &'a Mapping, name: &str) -> Option<&'a Located<Entry>> {
    entries(mapping).filter(|entry| matches!(&entry.value, Entry::Set { name: key, .. } if key.eq_ignore_ascii_case(name))).last()
}

/// Explicit and computed arguments in declaration order. An empty list
/// establishes absence from this mapping, independent of input defaults.
pub fn candidates<'a>(mapping: &'a Mapping, name: &str) -> Vec<&'a Located<Entry>> {
    entries(mapping)
        .filter(|entry| match &entry.value {
            Entry::Set { name: key, .. } => key.eq_ignore_ascii_case(name),
            Entry::Computed { .. } | Entry::Insert(_) => true,
            Entry::InsertMapping(_) => false,
        })
        .collect()
}

impl Entry {
    pub fn value(&self) -> Option<&Value> {
        match self {
            Self::Set { value, .. } | Self::Computed { value, .. } => Some(value),
            Self::Insert(_) | Self::InsertMapping(_) => None,
        }
    }
}

#[derive(Debug)]
pub struct Argument<'a, T> {
    pub declaration: &'a Input<T>,
    pub source: ArgumentSource<'a>,
}

#[derive(Debug)]
pub enum ArgumentSource<'a> {
    Entries(Vec<&'a Located<Entry>>),
    /// A single expression supplied in place of the entire action input map.
    Expression(&'a Expression),
}

impl<'a, T> Argument<'a, T> {
    pub fn is_absent(&self) -> bool {
        matches!(&self.source, ArgumentSource::Entries(entries) if entries.is_empty())
    }

    pub fn supplied_value(&self) -> Option<&'a Value> {
        let ArgumentSource::Entries(entries) = &self.source else {
            return None;
        };
        let [entry] = entries.as_slice() else {
            return None;
        };
        if let Entry::Set { value, .. } = &entry.value {
            Some(value)
        } else {
            None
        }
    }
}

pub(crate) fn argument<'a, T>(
    inputs: &'a [Input<T>],
    supplied: &'a Mapping,
    id: &str,
) -> Option<Argument<'a, T>> {
    Some(Argument {
        declaration: inputs
            .iter()
            .find(|i| i.id.value.eq_ignore_ascii_case(id))?,
        source: ArgumentSource::Entries(candidates(supplied, id)),
    })
}

pub(crate) fn action_argument<'a>(
    inputs: &'a [Input<ActionInput>],
    supplied: &'a Setting<Mapping>,
    id: &str,
) -> Option<Argument<'a, ActionInput>> {
    match supplied {
        Setting::Literal(map) => argument(inputs, map, id),
        Setting::Expression(expr) => Some(Argument {
            declaration: inputs
                .iter()
                .find(|i| i.id.value.eq_ignore_ascii_case(id))?,
            source: ArgumentSource::Expression(expr),
        }),
    }
}

impl Call<Action> {
    pub fn input(&self, id: &str) -> Option<Argument<'_, ActionInput>> {
        action_argument(&self.target()?.inputs, &self.inputs, id)
    }
}

impl Workflow {
    pub fn contract(&self) -> Option<&Contract> {
        self.triggers.iter().find_map(|t| {
            if let Trigger::Call(c) = &t.value {
                Some(c)
            } else {
                None
            }
        })
    }
}

#[derive(Debug)]
pub struct OutputBinding {
    pub description: Option<Located<String>>,
    pub binding: Located<Entry>,
}

impl OutputBinding {
    pub fn new(name: impl Into<String>, value: Located<Value>) -> Self {
        Self {
            description: None,
            binding: value.span.bind(Entry::set(name, value.value)),
        }
    }
}

pub fn output_binding<'a>(outputs: &'a [OutputBinding], name: &str) -> Option<&'a Located<Entry>> {
    outputs.iter().rev().map(|output| &output.binding).find(|entry| {
        matches!(&entry.value, Entry::Set { name: actual, .. } if actual.eq_ignore_ascii_case(name))
    })
}

#[derive(Debug)]
pub struct Contract {
    pub inputs: Vec<Input<InputType>>,
    pub secrets: Vec<Secret>,
    pub outputs: Vec<OutputBinding>,
}

impl Call<Workflow> {
    pub fn input(&self, id: &str) -> Option<Argument<'_, InputType>> {
        argument(&self.target()?.contract()?.inputs, &self.inputs, id)
    }

    pub fn output(&self, id: &str) -> Option<&Located<Entry>> {
        output_binding(&self.target()?.contract()?.outputs, id)
    }
}

#[derive(Debug)]
pub enum SecretSource<'a> {
    Inherited(&'a Span),
    Passed(Vec<&'a Located<Entry>>),
    Absent,
}

#[derive(Debug)]
pub struct SecretBinding<'a> {
    pub declaration: Option<&'a Secret>,
    pub source: SecretSource<'a>,
}

impl Job {
    /// Inheritance can provide an undeclared name. Whether the secret exists
    /// remains an execution fact even when the binding is explicit.
    pub fn secret(&self, id: &str) -> Option<SecretBinding<'_>> {
        let JobKind::Call { workflow, secrets } = &self.kind else {
            return None;
        };
        let declaration = workflow
            .target()
            .and_then(Workflow::contract)
            .and_then(|contract| {
                contract
                    .secrets
                    .iter()
                    .find(|s| s.id.value.eq_ignore_ascii_case(id))
            });
        let source = match secrets {
            Secrets::Inherit(site) => SecretSource::Inherited(site),
            Secrets::Pass(mapping) => {
                let candidates = candidates(mapping, id);
                if candidates.is_empty() {
                    SecretSource::Absent
                } else {
                    SecretSource::Passed(candidates)
                }
            }
        };
        Some(SecretBinding {
            declaration,
            source,
        })
    }

    pub fn output(&self, id: &str) -> Option<&Located<Entry>> {
        match &self.kind {
            JobKind::Steps(steps) => binding(&steps.outputs, id),
            JobKind::Call { workflow, .. } => workflow.output(id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    Actions,
    ArtifactMetadata,
    Attestations,
    Checks,
    CodeQuality,
    Contents,
    CopilotRequests,
    Deployments,
    Discussions,
    Drives,
    IdToken,
    Issues,
    Models,
    Packages,
    Pages,
    PullRequests,
    RepositoryProjects,
    SecurityEvents,
    Statuses,
    VulnerabilityAlerts,
}

/// An explicitly supplied literal or an expression whose result can vary by evaluation site.
#[derive(Debug, Clone, PartialEq)]
pub enum Setting<T> {
    Literal(T),
    Expression(Expression),
}

impl<T> Setting<T> {
    pub fn literal(&self) -> Option<&T> {
        match self {
            Self::Literal(value) => Some(value),
            Self::Expression(_) => None,
        }
    }
}

impl Default for Setting<Mapping> {
    fn default() -> Self {
        Self::Literal(vec![])
    }
}

/// An authored scalar. A template retains the order of its literal segments and expression
/// occurrences.
#[derive(Debug, Clone, PartialEq)]
pub enum Text {
    Literal(String),
    Expression(Expression),
    Template(Vec<Part>),
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self::Literal(text.to_owned())
    }
}

#[derive(Debug, Default)]
pub struct Grants(BTreeMap<Scope, Access>);

impl Grants {
    pub fn set(&mut self, scope: Scope, level: Access) -> Result<(), InvalidGrant> {
        if (level == Access::Read && matches!(scope, Scope::IdToken | Scope::CopilotRequests))
            || level > Permissions::WriteAll.access(scope)
        {
            return Err(InvalidGrant { scope, level });
        }
        self.0.insert(scope, level);
        Ok(())
    }

    pub fn declared(&self, scope: Scope) -> Option<Access> {
        self.0.get(&scope).copied()
    }
}

#[derive(Debug)]
pub struct InvalidGrant {
    pub scope: Scope,
    pub level: Access,
}

/// A scalar target may expand to a sequence. Each sequence member can
/// itself be a literal step id or an interpolation.
#[derive(Debug)]
pub enum WaitTargets {
    One(Located<Text>),
    Many(Vec<Located<Text>>),
}
impl WaitTargets {
    pub fn entries(&self) -> &[Located<Text>] {
        match self {
            Self::One(target) => std::slice::from_ref(target),
            Self::Many(targets) => targets,
        }
    }
}
