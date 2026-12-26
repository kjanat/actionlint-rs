use actionlint_glob_matching::FilterPattern;
use actionlint_glob_matching::FilterPatternProblemKind;
use actionlint_source_text::Span;

use crate::model::source_values::Condition;
use crate::model::source_values::RawValue;
use crate::model::source_values::Spanned;
use crate::model::source_values::Templated;
use crate::model::source_values::TemplatedMapping;
use crate::model::source_values::TemplatedMappingEntry;

pub type EnvironmentVariables = TemplatedMapping<Templated<String>>;

pub type EnvironmentVariableEntry = TemplatedMappingEntry<Templated<String>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permissions {
    pub span: Span,
    pub grant: PermissionGrant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionGrant {
    ReadAll,
    WriteAll,
    PerScope(Vec<ScopePermission>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopePermission {
    pub scope: Spanned<PermissionScope>,
    pub level: Spanned<PermissionLevel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PermissionScope {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PermissionLevel {
    Read,
    Write,
    NoAccess,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Concurrency {
    Group(Templated<String>),
    Configured(ConcurrencyConfiguration),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConcurrencyConfiguration {
    pub span: Span,
    pub group: Option<Templated<String>>,
    pub cancel_in_progress: Option<Templated<bool>>,
    pub queue: Option<Templated<ConcurrencyQueue>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConcurrencyQueue {
    Single,
    Maximum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheMode {
    NoAccess,
    Read,
    ReadAndWrite,
    WriteOnly,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Defaults {
    pub span: Span,
    pub run: Option<Templated<RunDefaults>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunDefaults {
    pub shell: Option<Templated<String>>,
    pub working_directory: Option<Templated<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Strategy {
    pub fail_fast: Option<Templated<bool>>,
    pub max_parallel: Option<Templated<f64>>,
    pub matrix_key: Option<Span>,
    pub matrix: Option<Templated<Matrix>>,
    /// The values of `${{ insert }}` keys in the strategy mapping.
    pub inserted_values: Vec<RawValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Matrix {
    pub axes: Vec<TemplatedMappingEntry<Templated<Vec<RawValue>>>>,
    pub include: Option<Templated<Vec<Templated<MatrixCombination>>>>,
    pub exclude: Option<Templated<Vec<Templated<MatrixCombination>>>>,
}

pub type MatrixCombination = Vec<TemplatedMappingEntry<RawValue>>;

#[derive(Debug, Clone, PartialEq)]
pub enum RunsOn {
    Labels(Vec<Templated<String>>),
    Group {
        group: Option<Templated<String>>,
        labels: Option<Templated<Vec<Templated<String>>>>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Container {
    Image(String),
    Configured(Box<ContainerConfiguration>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContainerConfiguration {
    pub image: Option<Templated<String>>,
    pub options: Option<Templated<String>>,
    pub environment_variables: Option<Templated<EnvironmentVariables>>,
    pub ports: Option<Templated<Vec<Templated<String>>>>,
    pub volumes: Option<Templated<Vec<Templated<String>>>>,
    pub credentials: Option<Templated<ContainerCredentials>>,
    pub entrypoint: Option<Templated<String>>,
    pub command: Option<Templated<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContainerCredentials {
    pub username: Option<Templated<String>>,
    pub password: Option<Templated<String>>,
}

pub type Services = TemplatedMapping<Templated<Container>>;

#[derive(Debug, Clone, PartialEq)]
pub enum DeploymentEnvironment {
    Name(String),
    Configured {
        name: Option<Templated<String>>,
        url: Option<Templated<String>>,
        deployment: Option<Templated<bool>>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Snapshot {
    ImageName(Spanned<String>),
    Configured {
        span: Span,
        image_name: Option<Templated<String>>,
        condition: Option<Condition>,
        version: Option<SnapshotVersion>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotVersion {
    pub text: Spanned<String>,
    pub pattern: Result<FilterPattern, Vec<Spanned<FilterPatternProblemKind>>>,
}
