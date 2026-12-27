use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::model::ActionExecution;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::ContainerImageSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepositoryFileMode {
    NonExecutableFile,
    ExecutableFile,
    SymbolicLink,
    Submodule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RepositoryFileScope {
    #[default]
    WholeRepository,
    SuppliedFilesOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RepositoryFileModes {
    #[default]
    NotRecorded,
    RecordedByGit,
    Unavailable(UnavailableRepositoryFileModes),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnavailableRepositoryFileModes {
    OutsideGitWorkingTree,
    GitUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RepositoryPathPresence {
    Present,
    Absent,
    AbsentAndMatchedByGitIgnoreFile,
    Unknown(UnknownRepositoryPathPresence),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UnknownRepositoryPathPresence {
    NotInspected,
    OutsideSuppliedFiles,
    EntryUnreadable { detail: String },
    GitIgnoreCheckFailed { detail: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionExecutionFileKey {
    Main,
    Pre,
    Post,
    Image,
}

impl ActionExecutionFileKey {
    pub fn key_name(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Pre => "pre",
            Self::Post => "post",
            Self::Image => "image",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionExecutionFile<'manifest> {
    pub key: ActionExecutionFileKey,
    pub path: &'manifest str,
    pub span: Span,
}

pub fn action_execution_files(manifest: &ActionManifest) -> Vec<ActionExecutionFile<'_>> {
    let Some(runs) = &manifest.runs else {
        return Vec::new();
    };
    let files: Vec<ActionExecutionFile<'_>> = match &runs.execution {
        ActionExecution::JavaScript(javascript) => [
            (ActionExecutionFileKey::Main, &javascript.main),
            (ActionExecutionFileKey::Pre, &javascript.pre),
            (ActionExecutionFileKey::Post, &javascript.post),
        ]
        .into_iter()
        .filter_map(|(key, value)| {
            value.as_ref().map(|value| ActionExecutionFile {
                key,
                path: &value.value,
                span: value.span,
            })
        })
        .collect(),
        ActionExecution::Container(container) => container
            .image
            .iter()
            .filter_map(|image| match &image.value {
                ContainerImageSource::DockerfileInActionDirectory { path } => {
                    Some(ActionExecutionFile {
                        key: ActionExecutionFileKey::Image,
                        path,
                        span: image.span,
                    })
                }
                ContainerImageSource::RegistryImage { .. }
                | ContainerImageSource::Unrecognized { .. } => None,
            })
            .collect(),
        ActionExecution::Composite(_)
        | ActionExecution::Plugin(_)
        | ActionExecution::Undetermined => Vec::new(),
    };
    files
        .into_iter()
        .filter(|file| !file.path.is_empty())
        .collect()
}

pub fn repository_path_in_action_directory(
    manifest_repository_path: &str,
    file: &str,
) -> Option<String> {
    let mut segments: Vec<&str> = manifest_repository_path.split('/').collect();
    segments.pop();
    for segment in file.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    segments.retain(|segment| !segment.is_empty());
    Some(segments.join("/"))
}
