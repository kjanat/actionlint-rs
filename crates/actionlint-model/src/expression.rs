use crate::*;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextName {
    Github,
    Env,
    Vars,
    Job,
    Jobs,
    Steps,
    Runner,
    Secrets,
    Strategy,
    Matrix,
    Needs,
    Inputs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Function {
    Case,
    Contains,
    EndsWith,
    Format,
    Join,
    StartsWith,
    ToJson,
    FromJson,
    HashFiles,
    Success,
    Always,
    Cancelled,
    Failure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binary {
    And,
    Or,
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

/// Literal syntax is narrower than the types a function can return.
#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Null,
    Boolean(bool),
    Number(f64),
    String(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueType {
    Null,
    Boolean,
    Number,
    String,
    Array,
    Object,
}

/// Resolved shortcuts preserve the declaration identity even after a rename.
/// Dynamic selections retain their operand and index expressions instead.
#[derive(Debug, Clone, PartialEq)]
pub enum Read {
    Context(ContextName),
    Env(String),
    Input(String),
    Variable(String),
    Secret(String),
    Matrix(String),
    StepOutput(StepOutputRef),
    /// An output read through needs in a downstream job.
    JobOutput(JobOutputRef),
    /// A jobs context read in a reusable workflow export.
    WorkflowJobOutput(JobOutputRef),
    WorkflowJobResult(JobId),
    StepOutcome(StepId),
    StepConclusion(StepId),
    JobResult(JobId),
    Unresolved {
        context: ContextName,
        path: Vec<String>,
    },
}

/// One expression node. [Expression::walk] visits the tree and [Expression::builtin_property]
/// identifies fixed context fields without parsing source text.
#[derive(Debug, PartialEq)]
pub enum Expr {
    Literal(Literal),
    Read(Located<Read>),
    Property {
        base: Expression,
        name: Located<String>,
    },
    Index {
        base: Expression,
        index: Expression,
    },
    Filter(Expression),
    Not(Expression),
    Binary {
        left: Expression,
        operator: Binary,
        right: Expression,
    },
    Call {
        function: Function,
        arguments: Vec<Expression>,
    },
    /// Recognizable call syntax with a missing or unsupported function. The
    /// argument expressions keep their source identities for editor queries.
    UnresolvedCall {
        name: Located<String>,
        arguments: Vec<Expression>,
    },
    Invalid(Fragment),
}

/// A shared, immutable expression tree. A clone keeps the same occurrence.
#[derive(Debug, Clone, PartialEq)]
pub struct Expression(Arc<Located<Expr>>);

impl Expression {
    pub fn new(source: Span, node: Expr) -> Self {
        Self(Arc::new(source.bind(node)))
    }
    pub fn read(source: Span, read: Read) -> Self {
        Self::new(source.clone(), Expr::Read(source.bind(read)))
    }
    pub fn source(&self) -> &Span {
        &self.0.span
    }
    pub fn key(&self) -> ExpressionId {
        self.0.key()
    }
    pub fn node(&self) -> &Expr {
        &self.0.value
    }

    /// The actual tree in source order, including nested function arguments.
    pub fn walk(&self) -> impl Iterator<Item = &Expression> {
        let mut stack = vec![self];
        std::iter::from_fn(move || {
            let item = stack.pop()?;
            match item.node() {
                Expr::Literal(_) | Expr::Read(_) | Expr::Invalid(_) => {}
                Expr::Property { base, .. } | Expr::Filter(base) | Expr::Not(base) => {
                    stack.push(base)
                }
                Expr::Binary { left, right, .. }
                | Expr::Index {
                    base: left,
                    index: right,
                } => stack.extend([right, left]),
                Expr::Call { arguments, .. } | Expr::UnresolvedCall { arguments, .. } => {
                    stack.extend(arguments.iter().rev())
                }
            }
            Some(item)
        })
    }

    pub fn reads(&self) -> impl Iterator<Item = &Located<Read>> {
        self.walk().filter_map(|expr| {
            if let Expr::Read(r) = expr.node() {
                Some(r)
            } else {
                None
            }
        })
    }
}

/// The language site and the agent that evaluates it are separate facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EvaluationSite {
    RunName,
    WorkflowEnv,
    WorkflowConcurrency,
    WorkflowInputDefault,
    WorkflowOutput,
    JobName,
    JobCondition,
    Strategy,
    RunsOn,
    Timeout,
    CancelTimeout,
    ContinueOnError,
    Container,
    ContainerEnv,
    ContainerCredentials,
    Services,
    ServiceEnv,
    ServiceCredentials,
    JobEnv,
    Deployment,
    DeploymentName,
    DeploymentUrl,
    JobConcurrency,
    JobOutput,
    RunDefaults,
    SnapshotImage,
    SnapshotCondition,
    WorkflowArgument,
    WorkflowSecret,
    StepName,
    StepCondition,
    StepContinueOnError,
    StepTimeout,
    Script,
    WorkingDirectory,
    StepEnv,
    ActionArgument,
    Wait,
    Cancel,
    ActionInputDefault,
    ActionOutput,
    DockerArgument,
    DockerEnv,
    LifecycleCondition,
    CompositeName,
    CompositeCondition,
    CompositeContinueOnError,
    CompositeScript,
    CompositeWorkingDirectory,
    CompositeShell,
    CompositeEnv,
    CompositeArgument,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evaluator {
    Service,
    Runner,
    Action,
    Shell,
}

/// The context and function set accepted by a language site. Availability of
/// individual properties and their values still depends on the execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Availability {
    pub contexts: &'static [ContextName],
    pub special_functions: &'static [Function],
}

impl Availability {
    pub fn allows(&self, function: Function) -> bool {
        match function {
            Function::Always
            | Function::Failure
            | Function::Success
            | Function::Cancelled
            | Function::HashFiles => self.special_functions.contains(&function),
            Function::Case
            | Function::Contains
            | Function::EndsWith
            | Function::Format
            | Function::Join
            | Function::StartsWith
            | Function::ToJson
            | Function::FromJson => true,
        }
    }
}

impl EvaluationSite {
    /// Baseline for the language profile documented in the crate inventory.
    pub fn availability(self) -> Availability {
        use ContextName::Env;
        use ContextName::Github;
        use ContextName::Inputs;
        use ContextName::Job;
        use ContextName::Jobs;
        use ContextName::Matrix;
        use ContextName::Needs;
        use ContextName::Runner;
        use ContextName::Secrets;
        use ContextName::Steps;
        use ContextName::Strategy;
        use ContextName::Vars;
        use Function::Always;
        use Function::Cancelled;
        use Function::Failure;
        use Function::HashFiles;
        use Function::Success;
        const JOB: &[ContextName] = &[Github, Inputs, Vars, Needs, Strategy, Matrix];
        const STEP: &[ContextName] = &[
            Github, Inputs, Vars, Needs, Strategy, Matrix, Secrets, Steps, Job, Runner, Env,
        ];
        const CONDITION: &[ContextName] = &[
            Github, Inputs, Vars, Needs, Strategy, Matrix, Steps, Job, Runner, Env,
        ];
        const ACTION: &[ContextName] = &[Github, Inputs, Strategy, Matrix, Steps, Job, Runner, Env];
        const STATUS: &[Function] = &[Always, Failure, Success, Cancelled];
        const PREDICATE: &[Function] = &[Always, Failure, Success, Cancelled, HashFiles];
        const HASH: &[Function] = &[HashFiles];
        const NONE: &[Function] = &[];
        let (contexts, special_functions): (&'static [ContextName], &'static [Function]) =
            match self {
                Self::RunName | Self::WorkflowConcurrency | Self::WorkflowInputDefault => {
                    (&[Github, Inputs, Vars], NONE)
                }
                Self::WorkflowEnv => (&[Github, Inputs, Vars, Secrets], NONE),
                Self::WorkflowOutput => (&[Github, Inputs, Vars, Jobs], NONE),
                Self::JobCondition => (&[Github, Inputs, Vars, Needs], STATUS),
                Self::Strategy => (&[Github, Inputs, Vars, Needs], NONE),
                Self::JobName
                | Self::RunsOn
                | Self::Timeout
                | Self::CancelTimeout
                | Self::ContinueOnError
                | Self::Container
                | Self::Services
                | Self::Deployment
                | Self::DeploymentName
                | Self::JobConcurrency
                | Self::SnapshotImage
                | Self::WorkflowArgument => (JOB, NONE),
                Self::JobEnv | Self::WorkflowSecret => (
                    &[Github, Inputs, Vars, Needs, Strategy, Matrix, Secrets],
                    NONE,
                ),
                Self::ContainerCredentials | Self::ServiceCredentials => (
                    &[Github, Inputs, Vars, Needs, Strategy, Matrix, Secrets, Env],
                    NONE,
                ),
                Self::ContainerEnv | Self::ServiceEnv | Self::JobOutput => (STEP, NONE),
                Self::DeploymentUrl => (CONDITION, NONE),
                Self::RunDefaults => (&[Github, Inputs, Vars, Strategy, Matrix, Needs, Env], NONE),
                Self::StepName
                | Self::StepContinueOnError
                | Self::StepTimeout
                | Self::Script
                | Self::WorkingDirectory
                | Self::StepEnv
                | Self::ActionArgument
                | Self::Wait
                | Self::Cancel => (STEP, HASH),
                Self::StepCondition | Self::SnapshotCondition => (CONDITION, PREDICATE),
                Self::ActionInputDefault => (&[Github, Strategy, Matrix, Job, Runner], HASH),
                Self::ActionOutput => (ACTION, NONE),
                Self::DockerArgument | Self::DockerEnv => (&[Inputs], NONE),
                Self::LifecycleCondition | Self::CompositeCondition => (ACTION, PREDICATE),
                Self::CompositeName
                | Self::CompositeContinueOnError
                | Self::CompositeScript
                | Self::CompositeWorkingDirectory
                | Self::CompositeShell
                | Self::CompositeEnv
                | Self::CompositeArgument => (ACTION, HASH),
            };
        Availability {
            contexts,
            special_functions,
        }
    }
}

/// Analysis can supply alternatives without executing the expression.
#[derive(Debug)]
pub struct Evaluation {
    pub expression: Expression,
    pub site: EvaluationSite,
    pub evaluator: Evaluator,
    pub alternatives: Vec<Alternative>,
}

#[derive(Debug)]
pub struct Alternative {
    pub when: Option<Predicate>,
    pub result: ExpressionResult,
    pub sources: Vec<ValueSource>,
}

#[derive(Debug)]
pub enum ValueSource {
    Expression(ExpressionId),
    Binding(BindingId),
    Read(ReferenceId),
    Command(CommandId),
    Coercion {
        operand: ExpressionId,
        from: ValueType,
        to: ValueType,
    },
}

#[derive(Debug)]
pub enum ExpressionResult {
    Known(KnownValue),
    Runtime {
        kind: ValueType,
        cause: RuntimeCause,
    },
    Absent(ReferenceId),
    Unavailable(ContextName),
    Invalid(Fragment),
}

impl EvaluationSite {
    /// Function arity depends on the evaluation site. A job condition may
    /// inspect several named dependencies with success() or failure().
    pub fn accepts_call(self, function: Function, count: usize) -> bool {
        if !self.availability().allows(function) {
            return false;
        }
        match function {
            Function::Case => (3..=255).contains(&count) && count % 2 == 1,
            Function::Contains | Function::EndsWith | Function::StartsWith => count == 2,
            Function::Format | Function::HashFiles => (1..=255).contains(&count),
            Function::Join => (1..=2).contains(&count),
            Function::ToJson | Function::FromJson => count == 1,
            Function::Always | Function::Cancelled => count == 0,
            Function::Success | Function::Failure => self == Self::JobCondition || count == 0,
        }
    }
}

/// Concrete expression results can include arrays and objects, but never
/// unevaluated expressions or placeholders.
#[derive(Debug, Clone, PartialEq)]
pub enum KnownValue {
    Literal(Literal),
    Array(Vec<KnownValue>),
    Object(std::collections::BTreeMap<String, KnownValue>),
}
#[derive(Debug)]
pub enum RuntimeCause {
    Reference(ReferenceId),
    Filesystem(ExpressionId),
    Operation(OperationId),
    Function(Function),
}

/// Observations for one attempt. Repeated uses of the same expression retain
/// independent results in different operation paths and evaluation sites.
#[derive(Debug, Default)]
pub struct Evaluations(
    std::collections::BTreeMap<(Option<OperationId>, ExpressionId, EvaluationSite), Evaluation>,
);
impl Evaluations {
    pub fn record_job(&mut self, evaluation: Evaluation) -> Option<Evaluation> {
        self.0.insert(
            (None, evaluation.expression.key(), evaluation.site),
            evaluation,
        )
    }
    pub fn record_operation(
        &mut self,
        operation: OperationId,
        evaluation: Evaluation,
    ) -> Option<Evaluation> {
        self.0.insert(
            (
                Some(operation),
                evaluation.expression.key(),
                evaluation.site,
            ),
            evaluation,
        )
    }
}
/// The supplied evaluation and the alternatives applicable at this occurrence.
#[derive(Debug)]
pub struct EvaluationView<'a> {
    pub evaluation: &'a Evaluation,
    pub alternatives: Vec<(&'a Alternative, Match)>,
}
impl Evaluation {
    fn select(&self, matches: impl Fn(&Predicate) -> Match) -> EvaluationView<'_> {
        EvaluationView {
            evaluation: self,
            alternatives: self
                .alternatives
                .iter()
                .filter_map(|a| {
                    let applies = a.when.as_ref().map_or(Match::Yes, &matches);
                    (applies != Match::No).then_some((a, applies))
                })
                .collect(),
        }
    }
}
impl<'a> AtStep<'a> {
    pub fn evaluation(
        &self,
        expression: ExpressionId,
        site: EvaluationSite,
    ) -> Option<EvaluationView<'a>> {
        let run = self.execution().instance();
        Some(
            run.attempt()
                .evaluations
                .0
                .get(&(Some(self.id()), expression, site))?
                .select(|p| {
                    run.matches_expression(
                        Some(self),
                        matches!(
                            site,
                            EvaluationSite::ActionOutput
                                | EvaluationSite::ActionInputDefault
                                | EvaluationSite::LifecycleCondition
                                | EvaluationSite::DockerArgument
                                | EvaluationSite::DockerEnv
                        ),
                        p,
                    )
                }),
        )
    }
}
impl<'a> JobInstance<'a> {
    pub fn evaluation(
        self,
        expression: ExpressionId,
        site: EvaluationSite,
    ) -> Option<EvaluationView<'a>> {
        Some(
            self.attempt()
                .evaluations
                .0
                .get(&(None, expression, site))?
                .select(|p| {
                    self.matches_expression(None, site == EvaluationSite::WorkflowOutput, p)
                }),
        )
    }
}
