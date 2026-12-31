//! Execution infrastructure. Host paths obey the runner's conventions even
//! when the Rust consumer runs on a different operating system.
use crate::*;
use std::collections::BTreeMap;
use std::num::NonZeroU16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Architecture {
    X86,
    X64,
    Arm,
    Arm64,
}
impl Architecture {
    pub fn runner_name(self) -> &'static str {
        match self {
            Self::X86 => "X86",
            Self::X64 => "X64",
            Self::Arm => "ARM",
            Self::Arm64 => "ARM64",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathStyle {
    Posix,
    Windows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseSensitivity {
    Sensitive,
    Insensitive,
}

/// Relative path anchors matter even when the path text is identical.
/// Consumers can attach the resolved path without erasing its source spelling.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum FilePath {
    Workspace(String),
    WorkingDirectory(String),
    Absolute(String),
    Computed(ExpressionId),
}

impl From<&str> for FilePath {
    fn from(value: &str) -> Self {
        Self::WorkingDirectory(value.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub executable: String,
    pub path: FilePath,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Regular,
    Directory,
    SymbolicLink,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Present(FileKind),
    Absent,
}

/// Paths, files, tools and inherited variables visible to one host or container. A missing
/// entry leaves availability open.
#[derive(Debug, Default)]
pub struct Namespace {
    /// Supplied contributions from this process namespace, including image defaults.
    pub environment: Vec<RuntimeVariable>,
    pub paths: Option<PathStyle>,
    pub resolutions: BTreeMap<FilePath, FilePath>,
    pub case: Option<CaseSensitivity>,
    pub files: BTreeMap<FilePath, Presence>,
    pub tools: Vec<Tool>,
    pub shells: BTreeMap<Interpreter, AvailabilityOnPath>,
    pub search_path: Vec<FilePath>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvailabilityOnPath {
    Available,
    Missing,
}

#[derive(Debug)]
pub struct RunnerImage {
    pub name: String,
    pub revision: Option<String>,
    pub manifest: Option<Source>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerSupport {
    Docker,
    Hooks,
    Unavailable,
}

/// Observed capabilities, separate from the requested runs-on labels.
/// A missing image manifest says nothing about which tools are installed.
#[derive(Debug, Default)]
pub struct RunnerProfile {
    pub group: Option<String>,
    pub labels: Vec<String>,
    pub distribution: Option<String>,
    pub image: Option<RunnerImage>,
    pub runner_version: Option<String>,
    pub temp: Option<String>,
    pub tool_cache: Option<String>,
    pub containers: Option<ContainerSupport>,
    pub namespace: Namespace,
    pub artifact_files: Option<ArtifactFiles>,
}

/// The server and self-hosted runner can independently enable these two
/// file commands. None on a profile means the flag has not been observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactFiles {
    Server,
    RunnerOptIn,
    Disabled,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct HostPath(pub String);
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct ContainerPath(pub String);

#[derive(Debug)]
pub enum Volume {
    Bind(HostPath),
    Named(String),
    Anonymous,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum MountAccess {
    ReadOnly,
    ReadWrite,
}

#[derive(Debug)]
pub struct Mount {
    pub source: Volume,
    pub destination: ContainerPath,
    pub access: MountAccess,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Tcp,
    Udp,
}

#[derive(Debug)]
pub struct PublishedPort {
    pub protocol: Protocol,
    pub container: NonZeroU16,
    pub host: Option<NonZeroU16>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Network(pub String);

#[derive(Debug, Default)]
pub struct ContainerRuntime {
    pub image: Option<ImageReference>,
    pub entrypoint: Vec<String>,
    pub arguments: Vec<String>,
    pub mounts: Vec<Mount>,
    pub workspace: Option<ContainerPath>,
    pub working_directory: Option<ContainerPath>,
    pub network: Option<Network>,
    pub ports: Vec<PublishedPort>,
    pub namespace: Namespace,
}

#[derive(Debug)]
pub struct ImageReference {
    pub repository: String,
    pub tag: Option<String>,
    pub digest: Option<String>,
}

/// One computed mapping can introduce several distinct services.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ServiceId {
    Named(Id<Located<ServiceEntry>>),
    Computed {
        mapping: ExpressionId,
        instance: Id<ServiceRuntime>,
    },
}
impl ServiceId {
    pub fn computed(mapping: &Expression) -> Self {
        Self::Computed {
            mapping: mapping.key(),
            instance: Id::fresh(),
        }
    }
}
#[derive(Debug)]
pub enum ServiceOrigin<'a> {
    Named(&'a Located<ServiceEntry>),
    Mapping(&'a Expression),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Disabled,
    Starting,
    Running,
    Healthy,
    Unhealthy,
    Failed,
    Stopped,
}

#[derive(Debug)]
pub struct ServiceRuntime {
    pub alias: String,
    pub container: ContainerRuntime,
    pub state: ServiceState,
    pub when: Option<Predicate>,
}

/// Supplied per execution. Docker action containers and the job container
/// can have different images, mounts and executables.
#[derive(Debug, Default)]
pub struct Containers {
    pub job: Option<ContainerRuntime>,
    pub actions: BTreeMap<OperationId, ContainerRuntime>,
    pub services: BTreeMap<ServiceId, ServiceRuntime>,
}

#[derive(Debug, Clone, Copy)]
pub enum ProcessHost<'a> {
    /// An unresolved action or image leaves the process namespace open.
    Undetermined,
    Runner,
    JobContainer(&'a Setting<Container>),
    DockerAction(&'a Step),
}

#[derive(Debug)]
pub struct Process<'a> {
    pub runner: Runner<'a>,
    pub host: ProcessHost<'a>,
    pub container: Option<&'a ContainerRuntime>,
}

impl<'a> Process<'a> {
    pub fn namespace(&self) -> Option<&'a Namespace> {
        match self.host {
            ProcessHost::Undetermined => None,
            ProcessHost::Runner => self.runner.profile.map(|r| &r.namespace),
            ProcessHost::JobContainer(_) | ProcessHost::DockerAction(_) => {
                self.container.map(|c| &c.namespace)
            }
        }
    }

    pub fn workspace(&self) -> Option<&'a str> {
        match self.host {
            ProcessHost::Undetermined => None,
            ProcessHost::Runner => self.runner.workspace,
            ProcessHost::JobContainer(_) | ProcessHost::DockerAction(_) => {
                self.container?.workspace.as_ref().map(|p| p.0.as_str())
            }
        }
    }
}

#[derive(Debug)]
pub struct ServiceView<'a> {
    pub id: ServiceId,
    pub origin: ServiceOrigin<'a>,
    pub runtime: Option<&'a ServiceRuntime>,
    pub applies: Match,
    pub state: Option<ServiceState>,
    pub transitions: Vec<Applied<'a>>,
}

/// A host process connects through a published port. Peer containers use
/// service DNS and the container port on a shared network.
#[derive(Debug, PartialEq, Eq)]
pub enum Endpoint<'a> {
    Localhost(NonZeroU16),
    Peer(&'a str, NonZeroU16),
}

impl<'a> AtStep<'a> {
    fn evaluated_image(&self, expression: &Expression) -> Option<&'a str> {
        let view = self
            .execution()
            .instance()
            .evaluation(expression.key(), EvaluationSite::Container)?;
        let [(alternative, Match::Yes)] = view.alternatives.as_slice() else {
            return None;
        };
        let ExpressionResult::Known(KnownValue::Literal(Literal::String(image))) =
            &alternative.result
        else {
            return None;
        };
        Some(image)
    }

    pub(crate) fn job_host(&self) -> ProcessHost<'a> {
        let Some(declaration) = &self.execution().body().container else {
            return ProcessHost::Runner;
        };
        if self
            .execution()
            .instance()
            .attempt()
            .containers
            .job
            .is_some()
        {
            return ProcessHost::JobContainer(declaration);
        }
        let (image, scalar) = match declaration {
            Setting::Expression(expr) => (self.evaluated_image(expr), true),
            Setting::Literal(container) => {
                let image = container
                    .image
                    .value()
                    .and_then(|image| match &image.value {
                        Text::Literal(s) => Some(s.as_str()),
                        Text::Expression(e) => self.evaluated_image(e),
                        Text::Template(_) => None,
                    });
                (image, matches!(container.image, ContainerImage::Scalar(_)))
            }
        };
        match image {
            Some(s) if !s.trim().is_empty() => ProcessHost::JobContainer(declaration),
            Some(_) if scalar => ProcessHost::Runner,
            _ => ProcessHost::Undetermined,
        }
    }

    pub(crate) fn job_process(&self) -> Process<'a> {
        let host = self.job_host();
        let container = if matches!(host, ProcessHost::JobContainer(_)) {
            self.execution()
                .instance()
                .attempt()
                .containers
                .job
                .as_ref()
        } else {
            None
        };
        Process {
            host,
            runner: self.execution().scenario().runner,
            container,
        }
    }

    pub fn process(&self) -> Process<'a> {
        let containers = &self.execution().instance().attempt().containers;
        let action = self.site().action();
        if !matches!(
            self.step().kind,
            StepKind::Docker { .. } | StepKind::Uses { .. }
        ) {
            return self.job_process();
        }
        let observed = containers.actions.get(&self.id());
        let host = if observed.is_some()
            || matches!(self.step().kind, StepKind::Docker { .. })
            || matches!(action.map(|a| &a.runs), Some(ActionKind::Docker { .. }))
        {
            ProcessHost::DockerAction(self.step())
        } else if action.is_none() {
            ProcessHost::Undetermined
        } else {
            return self.job_process();
        };
        Process {
            runner: self.execution().scenario().runner,
            host,
            container: observed,
        }
    }

    /// Includes services contributed by a runtime mapping or insertion.
    pub fn service_instances(&self) -> impl Iterator<Item = ServiceView<'a>> + '_ {
        self.execution()
            .instance()
            .attempt()
            .containers
            .services
            .keys()
            .filter_map(|&id| self.service(id))
    }

    pub fn service(&self, id: ServiceId) -> Option<ServiceView<'a>> {
        fn find(entries: &Setting<Services>, id: ServiceId) -> Option<ServiceOrigin<'_>> {
            match entries {
                Setting::Literal(entries) => entries.iter().find_map(|e| match &e.value {
                    ServiceEntry::Named { .. } => {
                        (id == ServiceId::Named(e.key())).then_some(ServiceOrigin::Named(e))
                    }
                    ServiceEntry::Insert(setting) => find(setting, id),
                }),
                Setting::Expression(expr) => {
                    matches!(id, ServiceId::Computed { mapping, .. } if mapping == expr.key())
                        .then_some(ServiceOrigin::Mapping(expr))
                }
            }
        }
        let origin = find(self.execution().body().services.as_ref()?, id)?;
        let scenario = self.execution().scenario();
        let runtime = self
            .execution()
            .instance()
            .attempt()
            .containers
            .services
            .get(&id);
        if runtime.is_none() && matches!(id, ServiceId::Computed { .. }) {
            return None;
        }
        let applies = runtime.and_then(|s| s.when.as_ref()).map_or(
            if runtime.is_some() {
                Match::Yes
            } else {
                Match::Maybe
            },
            |p| scenario.matches_job(p, self.execution().job().key()),
        );

        let mut transitions = vec![];
        let mut states = vec![];
        for effect in self.previous_effects() {
            if let Effect::Service { service, state } = effect.change.operation.value
                && service == id
            {
                states.push(state);
                transitions.push(effect);
            }
        }
        let state = self.resource_state(
            runtime.map(|s| s.state),
            states.into_iter().zip(&transitions),
        );
        Some(ServiceView {
            id,
            origin,
            runtime,
            applies,
            state,
            transitions,
        })
    }

    pub fn endpoint(
        &self,
        id: ServiceId,
        port: NonZeroU16,
        protocol: Protocol,
    ) -> Option<Endpoint<'a>> {
        let service = self.service(id)?;
        if service.applies != Match::Yes
            || !matches!(
                service.state,
                Some(ServiceState::Healthy | ServiceState::Running)
            )
        {
            return None;
        }
        let runtime = service.runtime?;
        let process = self.process();
        match process.host {
            ProcessHost::Undetermined => None,
            ProcessHost::Runner => runtime
                .container
                .ports
                .iter()
                .find(|p| p.container == port && p.protocol == protocol)?
                .host
                .map(Endpoint::Localhost),
            ProcessHost::JobContainer(_) | ProcessHost::DockerAction(_) => {
                let network = process.container?.network.as_ref()?;
                (runtime.container.network.as_ref() == Some(network))
                    .then_some(Endpoint::Peer(&runtime.alias, port))
            }
        }
    }
}
