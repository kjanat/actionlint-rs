//! Resources of a job and runner commands. External publications and local
//! filesystem changes are separate, even when both concern the same cache.
use crate::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerFile {
    Environment,
    Output,
    Path,
    State,
    StepSummary,
    Artifacts,
    ArtifactsList,
}
#[derive(Debug)]
pub enum WorkflowCommand {
    Mask(Value),
    Annotation {
        level: AnnotationLevel,
        message: Text,
        title: Option<Text>,
        location: Option<AnnotationLocation>,
    },
    Debug(Text),
    Group(Text),
    EndGroup,
    Echo(bool),
    StopCommands(Text),
    ResumeCommands(Text),
    AddMatcher(FilePath),
    RemoveMatcher(MatcherSelector),
    RepositoryPath(FilePath),
}
/// The annotated file can be external to the workflow source.
#[derive(Debug)]
pub enum AnnotationLocation {
    Source(Span),
    File {
        path: FilePath,
        line: Option<u32>,
        end_line: Option<u32>,
        column: Option<u32>,
        end_column: Option<u32>,
    },
}
#[derive(Debug)]
pub enum MatcherSelector {
    Owner(String),
    File(FilePath),
}

/// Legacy commands use stdout. The unsupported-command opt-in affects
/// set-env and add-path, independently of set-output and save-state.
#[derive(Debug)]
pub enum LegacyCommand {
    SetOutput(Entry),
    SaveState(Entry),
    SetEnv { entry: Entry, permitted: Match },
    AddPath { path: Text, permitted: Match },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotationLevel {
    Notice,
    Warning,
    Error,
}

#[derive(Debug)]
pub enum CheckoutRevision {
    Trigger,
    Requested {
        repository: Arc<Repository>,
        revision: RevisionRequest,
    },
    Resolved(Arc<Revision>),
}
#[derive(Debug)]
pub struct Checkout {
    pub revision: CheckoutRevision,
    pub directory: FilePath,
    /// Resolved paths observed in this checkout, possibly a sparse subset.
    pub files: BTreeMap<FilePath, FileKind>,
}
#[derive(Debug)]
pub struct Cache {
    pub key: Text,
    pub paths: Vec<FilePath>,
}
#[derive(Debug)]
pub enum ArtifactContent {
    Files(Vec<FilePath>),
    Image {
        reference: ImageReference,
        digest: String,
    },
}
#[derive(Debug)]
pub struct Artifact {
    pub name: Text,
    pub content: ArtifactContent,
}
#[derive(Debug)]
pub enum ExternalResource {
    Url(Text),
    Registry(ImageReference),
    Api(Text),
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ProcessEvent {
    Start,
    Stop(Termination),
}

/// A path's earlier state stays inspectable even when a later possible
/// mutation makes the current state uncertain.
#[derive(Debug)]
pub struct FileHistory<'a> {
    pub initial: Option<Presence>,
    pub changes: Vec<(Presence, Applied<'a>)>,
    observer: AtStep<'a>,
}
impl FileHistory<'_> {
    /// Definite later changes shadow earlier facts. A pair of racing
    /// changes remains visible, even after both producers have finished.
    pub fn current(&self) -> Option<Presence> {
        self.observer.resource_state(
            self.initial,
            self.changes.iter().map(|(value, e)| (*value, e)),
        )
    }
}
impl<'a> FileSystem<'a> {
    /// Supplied path resolutions distinguish equal relative spellings from
    /// separate working directories and identify aliases of mounted paths.
    pub fn resolve<'p>(&'p self, path: &'p FilePath) -> &'p FilePath {
        self.observer.resolve_path(path)
    }

    pub fn file(&self, path: &FilePath) -> FileHistory<'a> {
        let same = |p: &FilePath| self.observer.same_path(p, &self.observer, Some(path));
        let initial = self
            .namespace
            .and_then(|n| n.files.iter().find(|(p, _)| same(p)).map(|(_, v)| *v));
        let changes = self
            .changes
            .iter()
            .filter_map(|effect| {
                let producer = self.observer.timeline.operation(&effect.producer.id())?;
                let same = |p: &FilePath| producer.same_path(p, &self.observer, Some(path));
                let present = match &effect.change.operation.value {
                    Effect::WriteFile { path: p, .. } if same(p) => {
                        Some(Presence::Present(FileKind::Regular))
                    }
                    Effect::RemoveFile(p) if same(p) => Some(Presence::Absent),
                    Effect::Checkout(c) if same(&c.directory) => {
                        Some(Presence::Present(FileKind::Directory))
                    }
                    Effect::Checkout(c) => c
                        .files
                        .iter()
                        .find(|(p, _)| same(p))
                        .map(|(_, k)| Presence::Present(*k)),
                    Effect::Install(tool) if same(&tool.path) => {
                        Some(Presence::Present(FileKind::Regular))
                    }
                    Effect::Restore { files, .. } | Effect::Download { files, .. } => files
                        .iter()
                        .find(|(p, _)| same(p))
                        .map(|(_, k)| Presence::Present(*k)),
                    Effect::Legacy(_)
                    | Effect::Environment(_)
                    | Effect::Output(_)
                    | Effect::SaveState(_)
                    | Effect::AddPath(_)
                    | Effect::Summary(_)
                    | Effect::WriteFile { .. }
                    | Effect::RemoveFile(_)
                    | Effect::Install(_)
                    | Effect::SaveCache(_)
                    | Effect::Upload(_)
                    | Effect::CreateArtifact(_)
                    | Effect::External(_)
                    | Effect::Command(_)
                    | Effect::Process { .. }
                    | Effect::Service { .. }
                    | Effect::UnknownEnvironment
                    | Effect::UnknownOutputs => None,
                }?;
                Some((present, effect.clone()))
            })
            .collect();
        FileHistory {
            initial,
            changes,
            observer: self.observer.clone(),
        }
    }

    /// The order is initial tools followed by installations. Several
    /// candidates can coexist in separate PATH directories.
    pub fn tools(&self) -> impl Iterator<Item = (&'a Tool, Option<&Applied<'a>>)> {
        self.namespace
            .into_iter()
            .flat_map(|n| &n.tools)
            .map(|t| (t, None))
            .chain(self.changes.iter().filter_map(|c| {
                if let Effect::Install(t) = &c.change.operation.value {
                    let producer = self.observer.timeline.operation(&c.producer.id())?;
                    producer
                        .same_path(&t.path, &self.observer, None)
                        .then_some((t, Some(c)))
                } else {
                    None
                }
            }))
    }
    pub fn path_additions(&self) -> impl Iterator<Item = (&'a Text, &Applied<'a>)> {
        self.changes.iter().rev().filter_map(|e| {
            if let Effect::AddPath(p) | Effect::Legacy(LegacyCommand::AddPath { path: p, .. }) =
                &e.change.operation.value
            {
                Some((p, e))
            } else {
                None
            }
        })
    }
}
impl ScriptFacts {
    // Only sequential edges establish completion. Reachability in both directions
    // describes repeated commands whose final iteration is unknown.
    fn ordered_before(&self, first: CommandId, second: CommandId) -> bool {
        let reaches = |from, to| {
            let mut pending = vec![from];
            let mut visited = BTreeSet::new();
            while let Some(id) = pending.pop() {
                if id == to {
                    return true;
                }
                if visited.insert(id) {
                    for edge in &self.flow {
                        if edge.from == id
                            && !matches!(edge.transfer, Transfer::Pipe | Transfer::Fork)
                        {
                            pending.push(edge.to);
                        }
                    }
                }
            }
            false
        };
        reaches(first, second) && !reaches(second, first)
    }
}

fn mount_suffix<'p>(root: &str, path: &'p str) -> Option<&'p str> {
    let suffix = path.strip_prefix(root.trim_end_matches('/'))?;
    // Unresolved parent components can leave the mount, and aliases can
    // bypass a deeper mount. Require a canonical suffix for sharing.
    if suffix.is_empty() {
        return Some(suffix);
    }
    suffix
        .strip_prefix('/')?
        .split('/')
        .all(|part| !matches!(part, "" | "." | ".."))
        .then_some(suffix)
}

impl ContainerRuntime {
    fn exposes(&self, mount: &Mount, suffix: &str) -> bool {
        // A deeper mount hides the corresponding part of the parent volume.
        !self.mounts.iter().any(|nested| {
            mount_suffix(
                &mount.destination.0,
                nested.destination.0.trim_end_matches('/'),
            )
            .is_some_and(|relative| {
                !relative.is_empty() && mount_suffix(relative, suffix).is_some()
            })
        })
    }

    fn named_path<'p>(&self, path: &'p str) -> Option<(&str, &'p str)> {
        self.mounts.iter().find_map(|mount| {
            let Volume::Named(name) = &mount.source else {
                return None;
            };
            let suffix = mount_suffix(&mount.destination.0, path)?;
            self.exposes(mount, suffix)
                .then_some((name.as_str(), suffix))
        })
    }
}

impl Process<'_> {
    fn exposes_host_path(&self, local: Option<&FilePath>, host: &str) -> bool {
        if matches!(self.host, ProcessHost::Runner) {
            return true;
        }
        let Some(container) = self.container else {
            return false;
        };
        container.mounts.iter().any(|mount| {
            let Volume::Bind(source) = &mount.source else {
                return false;
            };
            let Some(suffix) = mount_suffix(&source.0, host) else {
                return false;
            };
            if let Some(FilePath::Absolute(path)) = local
                && mount_suffix(&mount.destination.0, path) != Some(suffix)
            {
                return false;
            }
            container.exposes(mount, suffix)
        })
    }
}

impl<'a> AtStep<'a> {
    pub(crate) fn resource_state<'s, T: Copy + Eq>(
        &self,
        initial: Option<T>,
        events: impl Iterator<Item = (T, &'s Applied<'a>)>,
    ) -> Option<T>
    where
        'a: 's,
    {
        let changes = events.collect::<Vec<_>>();
        let mut current = if changes.iter().any(|(_, e)| e.applies == Match::Yes) {
            None
        } else {
            Some(initial)
        };
        for (i, (value, event)) in changes.iter().enumerate() {
            let shadowed = changes.iter().enumerate().any(|(j, (_, other))| {
                other.applies == Match::Yes
                    && if event.producer.id() == other.producer.id() {
                        match (event.change.command, other.change.command) {
                            (Some(a), Some(b)) if a != b => self
                                .execution()
                                .facts()
                                .script(event.producer.step, event.producer.stage)
                                .is_some_and(|script| script.ordered_before(a, b)),
                            _ => i < j,
                        }
                    } else {
                        self.completed_before(&event.producer.id(), &other.producer.id())
                    }
            });
            if shadowed {
                continue;
            }
            if current.is_some_and(|prior| prior != Some(*value)) {
                return None;
            }
            current = Some(Some(*value));
        }
        current.flatten()
    }
    fn resolve_path<'p>(&'p self, path: &'p FilePath) -> &'p FilePath {
        self.execution()
            .scenario()
            .resolved_paths
            .get(&self.id())
            .and_then(|r| r.get(path))
            .or_else(|| self.process().namespace()?.resolutions.get(path))
            .unwrap_or(path)
    }

    // A tool inventory has no requested observer spelling. A file lookup does.
    fn same_path(&self, original: &FilePath, other: &Self, requested: Option<&FilePath>) -> bool {
        let path = self.resolve_path(original);
        let target = requested.map_or(path, |p| other.resolve_path(p));
        let equal = |a: &str, b: &str| {
            a == b
                || other.process().namespace().and_then(|n| n.case)
                    == Some(CaseSensitivity::Insensitive)
                    && a.eq_ignore_ascii_case(b)
        };
        if let (FilePath::Absolute(from), FilePath::Absolute(to)) = (path, target)
            && let Some((name, suffix)) = self.process().container.and_then(|c| c.named_path(from))
        {
            let Some(observer) = other.process().container else {
                return false;
            };
            if requested.is_some() {
                return observer
                    .named_path(to)
                    .is_some_and(|(volume, relative)| volume == name && equal(suffix, relative));
            }
            return observer.mounts.iter().any(|mount| {
                matches!(&mount.source, Volume::Named(volume) if volume == name)
                    && observer.exposes(mount, suffix)
            });
        }
        if path != target
            && !matches!(
                (path, target),
                (FilePath::Workspace(a), FilePath::Workspace(b))
                | (FilePath::Absolute(a), FilePath::Absolute(b))
                | (FilePath::WorkingDirectory(a), FilePath::WorkingDirectory(b))
                    if equal(a, b)
            )
        {
            return false;
        }
        match path {
            FilePath::Workspace(_) => true,
            FilePath::Computed(_) => self.id() == other.id(),
            FilePath::Absolute(_) | FilePath::WorkingDirectory(_) => {
                let shared = match (self.process().host, other.process().host) {
                    (ProcessHost::Runner, ProcessHost::Runner)
                    | (ProcessHost::JobContainer(_), ProcessHost::JobContainer(_)) => true,
                    _ => self.id() == other.id(),
                };
                if let FilePath::Absolute(host) = path {
                    return shared
                        || (self.process().exposes_host_path(Some(original), host)
                            && other.process().exposes_host_path(requested, host));
                }
                let here = self
                    .setting(|s| s.working_directory.as_ref())
                    .map(|(_, d)| &d.value);
                let there = other
                    .setting(|s| s.working_directory.as_ref())
                    .map(|(_, d)| &d.value);
                shared
                    && (here == there
                        || matches!(
                            (here, there),
                            (Some(Text::Literal(a)), Some(Text::Literal(b))) if equal(a, b)
                        ))
            }
        }
    }

    /// Pair each command read with the history at step entry. Intra-script
    /// ordering is expressed by the command graph.
    pub fn file_reads(
        &self,
    ) -> impl Iterator<Item = (CommandRunId, &'a FilePath, FileHistory<'a>)> + '_ {
        let fs = self.filesystem();
        self.commands()
            .filter(|c| c.applies != Match::No)
            .flat_map(move |c| {
                let fs = &fs;
                c.declaration
                    .reads
                    .iter()
                    .filter_map(move |r| {
                        if let Accessed::File(p) = r {
                            Some((c.id.clone(), p, fs.file(p)))
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
            })
    }

    /// Runner file commands for artifact creation are feature gated.
    pub fn artifact_files(&self) -> Match {
        match self
            .execution()
            .scenario()
            .runner
            .profile
            .and_then(|p| p.artifact_files)
        {
            Some(ArtifactFiles::Server | ArtifactFiles::RunnerOptIn) => Match::Yes,
            Some(ArtifactFiles::Disabled) => Match::No,
            None => Match::Maybe,
        }
    }

    /// Contributions to the read-only artifacts-list snapshot of this step.
    pub fn artifact_list(&self) -> impl Iterator<Item = (&'a Artifact, Applied<'a>)> + '_ {
        self.previous_effects().filter_map(|e| {
            if let Effect::CreateArtifact(a) = &e.change.operation.value {
                Some((a, e))
            } else {
                None
            }
        })
    }
}
