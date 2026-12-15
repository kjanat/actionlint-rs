use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use actionlint_configuration::{
    ConfigurationFormat, ConfigurationProblemKind, DeclaredLifecyclePolicies,
    parse_enforced_lifecycle_policy_layer,
};
use actionlint_github_runner_compatibility::LifecyclePolicy;
use actionlint_host_interfaces::{FileSystem, FileSystemError};
use actionlint_source_text::{ColumnUnit, SourceId, SourceText};

use crate::configuration_messages::configuration_problem_wording;

/// The Go implementation stops at an `extends` chain deeper than 32 files.
///
/// - [`load.go`, lines 101 to 103][depth]
///
/// [depth]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/document/load.go#L101-L103
const DEEPEST_EXTENDS_LEVEL: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnforcedLifecyclePolicyError {
    pub path: PathBuf,
    pub problem: EnforcedLifecyclePolicyProblem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnforcedLifecyclePolicyProblem {
    RemoteAddress,
    UnknownFormat,
    Unreadable(FileSystemError),
    TooLarge,
    InvalidSetting {
        line: u32,
        column: u32,
        kind: Box<ConfigurationProblemKind>,
    },
    CyclicExtends,
    ExtendsTooDeep,
    NoPolicies,
}

impl fmt::Display for EnforcedLifecyclePolicyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.display();
        match &self.problem {
            EnforcedLifecyclePolicyProblem::RemoteAddress => write!(
                formatter,
                "{path}: an enforced lifecycle policy is read from a local file, and this build reads no HTTPS address"
            ),
            EnforcedLifecyclePolicyProblem::UnknownFormat => write!(
                formatter,
                "{path}: the enforced lifecycle policy file name ends in none of .yaml, .yml, .json, .jsonc and .toml"
            ),
            EnforcedLifecyclePolicyProblem::Unreadable(error) => write!(
                formatter,
                "the enforced lifecycle policy file cannot be read: {error}"
            ),
            EnforcedLifecyclePolicyProblem::TooLarge => write!(
                formatter,
                "{path}: the enforced lifecycle policy file is larger than 4 GiB"
            ),
            EnforcedLifecyclePolicyProblem::InvalidSetting { line, column, kind } => write!(
                formatter,
                "{path}:{line}:{column}: {}",
                configuration_problem_wording(kind).statement()
            ),
            EnforcedLifecyclePolicyProblem::CyclicExtends => write!(
                formatter,
                "{path}: the enforced lifecycle policy file extends itself through its extends chain"
            ),
            EnforcedLifecyclePolicyProblem::ExtendsTooDeep => write!(
                formatter,
                "{path}: the extends chain of the enforced lifecycle policy is deeper than {DEEPEST_EXTENDS_LEVEL} files"
            ),
            EnforcedLifecyclePolicyProblem::NoPolicies => write!(
                formatter,
                "{path}: the enforced lifecycle policy file declares no policies"
            ),
        }
    }
}

impl Error for EnforcedLifecyclePolicyError {}

fn is_remote_address(path: &Path) -> bool {
    path.to_str().is_some_and(|text| {
        let lowered = text.to_ascii_lowercase();
        lowered.starts_with("https://") || lowered.starts_with("http://")
    })
}

/// Each `--enforce-policy` file and its `extends` chain contribute their policies in order. A
/// base path in `extends` is relative to the file that names it. This follows
/// `ReadEnforcedLifecyclePolicies` of the Go implementation.
///
/// - [`enforced_lifecycle.go`, lines 41 to 80][read-enforced]
/// - [`load.go`, lines 79 to 166][load-document]
///
/// [read-enforced]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/enforced_lifecycle.go#L41-L80
/// [load-document]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/document/load.go#L79-L166
pub fn read_enforced_lifecycle_policies(
    file_system: &dyn FileSystem,
    paths: &[PathBuf],
) -> Result<Vec<LifecyclePolicy>, EnforcedLifecyclePolicyError> {
    let mut policies = Vec::new();
    for path in paths {
        let read = match read_layer_chain(file_system, path, &mut Vec::new())? {
            DeclaredLifecyclePolicies::Undeclared => Vec::new(),
            DeclaredLifecyclePolicies::Declared(policies) => policies,
        };
        if read.is_empty() {
            return Err(EnforcedLifecyclePolicyError {
                path: path.clone(),
                problem: EnforcedLifecyclePolicyProblem::NoPolicies,
            });
        }
        policies.extend(read);
    }
    Ok(policies)
}

fn read_layer_chain(
    file_system: &dyn FileSystem,
    path: &Path,
    active: &mut Vec<PathBuf>,
) -> Result<DeclaredLifecyclePolicies, EnforcedLifecyclePolicyError> {
    let failure = |problem| EnforcedLifecyclePolicyError {
        path: path.to_path_buf(),
        problem,
    };
    if is_remote_address(path) {
        return Err(failure(EnforcedLifecyclePolicyProblem::RemoteAddress));
    }
    let identity = file_system
        .path_with_symbolic_links_resolved(path)
        .unwrap_or_else(|_| path.to_path_buf());
    if active.contains(&identity) {
        return Err(failure(EnforcedLifecyclePolicyProblem::CyclicExtends));
    }
    if active.len() > DEEPEST_EXTENDS_LEVEL {
        return Err(failure(EnforcedLifecyclePolicyProblem::ExtendsTooDeep));
    }
    let format = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(ConfigurationFormat::of_file_name)
        .ok_or_else(|| failure(EnforcedLifecyclePolicyProblem::UnknownFormat))?;
    let text = file_system
        .read_text_file(path)
        .map_err(|error| failure(EnforcedLifecyclePolicyProblem::Unreadable(error)))?;
    let source = SourceText::new(SourceId::new(0), path.to_string_lossy(), text)
        .map_err(|_| failure(EnforcedLifecyclePolicyProblem::TooLarge))?;
    let parsed = parse_enforced_lifecycle_policy_layer(&source, format);
    if let Some(problem) = parsed.problems.first() {
        let (line, column) = source
            .line_column(problem.span.start(), ColumnUnit::UnicodeScalarValues)
            .map_or((1, 1), |position| {
                (position.one_based_line, position.one_based_column)
            });
        return Err(failure(EnforcedLifecyclePolicyProblem::InvalidSetting {
            line,
            column,
            kind: Box::new(problem.kind.clone()),
        }));
    }
    active.push(identity);
    let directory = path.parent().unwrap_or_else(|| Path::new(""));
    let mut inherited = DeclaredLifecyclePolicies::Undeclared;
    for base in &parsed.layer.extends {
        let base_path = if is_remote_address(Path::new(&base.value)) {
            PathBuf::from(&base.value)
        } else {
            directory.join(&base.value)
        };
        let base_policies = read_layer_chain(file_system, &base_path, active)?;
        inherited = layered(inherited, &base_policies);
    }
    active.pop();
    Ok(layered(inherited, &parsed.layer.policies))
}

fn layered(
    inherited: DeclaredLifecyclePolicies,
    layer: &DeclaredLifecyclePolicies,
) -> DeclaredLifecyclePolicies {
    match (layer, inherited) {
        (DeclaredLifecyclePolicies::Undeclared, inherited) => inherited,
        (DeclaredLifecyclePolicies::Declared(_), DeclaredLifecyclePolicies::Undeclared) => {
            DeclaredLifecyclePolicies::Declared(layer.merged_over(Vec::new()))
        }
        (
            DeclaredLifecyclePolicies::Declared(_),
            DeclaredLifecyclePolicies::Declared(inherited),
        ) => DeclaredLifecyclePolicies::Declared(layer.merged_over(inherited)),
    }
}
