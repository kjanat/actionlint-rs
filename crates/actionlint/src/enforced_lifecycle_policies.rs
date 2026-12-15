use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use actionlint_configuration::{
    ConfigurationFormat, ConfigurationProblemKind, DeclaredLifecyclePolicies,
    parse_enforced_lifecycle_policy_layer,
};
use actionlint_github_runner_compatibility::LifecyclePolicy;
use actionlint_host_interfaces::{FileSystem, FileSystemError};
use actionlint_project_discovery::lexically_normalized_path;
use actionlint_source_text::{ColumnUnit, SourceId, SourceText};
use url::Url;

use crate::configuration_messages::configuration_problem_wording;

/// The Go implementation stops at an `extends` chain deeper than 32 files.
///
/// - [`load.go`, lines 101 to 103][depth]
///
/// [depth]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/document/load.go#L101-L103
const DEEPEST_EXTENDS_LEVEL: usize = 32;

/// The Go implementation reads at most 4 MiB of an HTTPS configuration.
///
/// - [`reader.go`, line 20][limit]
///
/// [limit]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/configsource/reader.go#L20
#[cfg(not(target_arch = "wasm32"))]
const DOWNLOADED_POLICY_BYTE_LIMIT: u64 = 4 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnforcedLifecyclePolicyError {
    pub address: String,
    pub problem: EnforcedLifecyclePolicyProblem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnforcedLifecyclePolicyProblem {
    InvalidAddress,
    NotDownloaded,
    DownloadFailed(String),
    DownloadStatus(u16),
    DownloadTooLarge,
    NotText,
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
        let address = &self.address;
        match &self.problem {
            EnforcedLifecyclePolicyProblem::InvalidAddress => write!(
                formatter,
                "{address}: an enforced lifecycle policy is a local file or an absolute HTTPS address without credentials or a fragment"
            ),
            EnforcedLifecyclePolicyProblem::NotDownloaded => write!(
                formatter,
                "{address}: the enforced lifecycle policy was not downloaded before the check"
            ),
            EnforcedLifecyclePolicyProblem::DownloadFailed(detail) => write!(
                formatter,
                "{address}: the enforced lifecycle policy cannot be downloaded: {detail}"
            ),
            EnforcedLifecyclePolicyProblem::DownloadStatus(status) => write!(
                formatter,
                "{address}: the enforced lifecycle policy download returned HTTP {status}"
            ),
            EnforcedLifecyclePolicyProblem::DownloadTooLarge => write!(
                formatter,
                "{address}: the downloaded enforced lifecycle policy is larger than 4 MiB"
            ),
            EnforcedLifecyclePolicyProblem::NotText => write!(
                formatter,
                "{address}: the downloaded enforced lifecycle policy is not UTF-8 text"
            ),
            EnforcedLifecyclePolicyProblem::UnknownFormat => write!(
                formatter,
                "{address}: the enforced lifecycle policy file name ends in none of .yaml, .yml, .json, .jsonc and .toml"
            ),
            EnforcedLifecyclePolicyProblem::Unreadable(error) => write!(
                formatter,
                "the enforced lifecycle policy file cannot be read: {error}"
            ),
            EnforcedLifecyclePolicyProblem::TooLarge => write!(
                formatter,
                "{address}: the enforced lifecycle policy file is larger than 4 GiB"
            ),
            EnforcedLifecyclePolicyProblem::InvalidSetting { line, column, kind } => write!(
                formatter,
                "{address}:{line}:{column}: {}",
                configuration_problem_wording(kind).statement()
            ),
            EnforcedLifecyclePolicyProblem::CyclicExtends => write!(
                formatter,
                "{address}: the enforced lifecycle policy file extends itself through its extends chain"
            ),
            EnforcedLifecyclePolicyProblem::ExtendsTooDeep => write!(
                formatter,
                "{address}: the extends chain of the enforced lifecycle policy is deeper than {DEEPEST_EXTENDS_LEVEL} files"
            ),
            EnforcedLifecyclePolicyProblem::NoPolicies => write!(
                formatter,
                "{address}: the enforced lifecycle policy file declares no policies"
            ),
        }
    }
}

impl Error for EnforcedLifecyclePolicyError {}

/// The texts of the enforced lifecycle policies that the host downloaded before the check, by
/// HTTPS address.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DownloadedPolicyDocuments(BTreeMap<String, String>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum PolicyAddress {
    LocalFile(PathBuf),
    Https(Url),
}

impl PolicyAddress {
    fn display(&self) -> String {
        match self {
            Self::LocalFile(path) => path.display().to_string(),
            Self::Https(url) => url.to_string(),
        }
    }

    fn file_name(&self) -> Option<&str> {
        match self {
            Self::LocalFile(path) => path.file_name().and_then(|name| name.to_str()),
            Self::Https(url) => url
                .path_segments()
                .and_then(|mut segments| segments.next_back()),
        }
    }
}

fn has_scheme(text: &str) -> bool {
    text.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || "+-.".contains(character))
    })
}

/// An address with a scheme is an absolute HTTPS address with a host and without credentials or a
/// fragment. Another text is a local path, as `NormalizeAddress` of the Go implementation reads
/// it.
///
/// - [`address.go`, lines 15 to 43][normalize]
///
/// [normalize]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/configsource/address.go#L15-L43
fn https_address(text: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    (url.scheme() == "https"
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && !text.contains(['#', '\\', '\r', '\n']))
    .then_some(url)
}

fn policy_address_of(text: &str) -> Result<PolicyAddress, EnforcedLifecyclePolicyProblem> {
    if text.trim().is_empty() || text.contains('\0') {
        return Err(EnforcedLifecyclePolicyProblem::InvalidAddress);
    }
    if has_scheme(text) {
        return https_address(text)
            .map(PolicyAddress::Https)
            .ok_or(EnforcedLifecyclePolicyProblem::InvalidAddress);
    }
    Ok(PolicyAddress::LocalFile(PathBuf::from(text)))
}

/// A base in `extends` resolves against the address that names it. A remote policy never reaches
/// a local file, as `ResolveAddress` of the Go implementation keeps it.
///
/// - [`address.go`, lines 45 to 80][resolve]
///
/// [resolve]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/configsource/address.go#L45-L80
fn base_address(
    origin: &PolicyAddress,
    reference: &str,
) -> Result<PolicyAddress, EnforcedLifecyclePolicyProblem> {
    if reference.trim().is_empty() || reference.contains('\0') {
        return Err(EnforcedLifecyclePolicyProblem::InvalidAddress);
    }
    match origin {
        PolicyAddress::Https(origin) => {
            if reference.contains('#') {
                return Err(EnforcedLifecyclePolicyProblem::InvalidAddress);
            }
            let joined = origin
                .join(reference)
                .map_err(|_| EnforcedLifecyclePolicyProblem::InvalidAddress)?;
            https_address(joined.as_str())
                .map(PolicyAddress::Https)
                .ok_or(EnforcedLifecyclePolicyProblem::InvalidAddress)
        }
        PolicyAddress::LocalFile(origin) => {
            if has_scheme(reference) {
                return policy_address_of(reference);
            }
            let directory = origin.parent().unwrap_or_else(|| Path::new(""));
            Ok(PolicyAddress::LocalFile(lexically_normalized_path(
                &directory.join(reference),
            )))
        }
    }
}

trait PolicyDocumentSource {
    fn file_system(&self) -> &dyn FileSystem;

    fn read_https(&self, url: &Url) -> Result<String, EnforcedLifecyclePolicyProblem>;
}

struct DownloadedPolicySource<'host> {
    file_system: &'host dyn FileSystem,
    downloaded: &'host DownloadedPolicyDocuments,
}

impl PolicyDocumentSource for DownloadedPolicySource<'_> {
    fn file_system(&self) -> &dyn FileSystem {
        self.file_system
    }

    fn read_https(&self, url: &Url) -> Result<String, EnforcedLifecyclePolicyProblem> {
        self.downloaded
            .0
            .get(url.as_str())
            .cloned()
            .ok_or(EnforcedLifecyclePolicyProblem::NotDownloaded)
    }
}

/// Each `--enforce-policy` address and its `extends` chain contribute their policies in order.
/// The host downloads an HTTPS address before the check. This follows
/// `ReadEnforcedLifecyclePolicies` of the Go implementation.
///
/// - [`enforced_lifecycle.go`, lines 41 to 80][read-enforced]
/// - [`load.go`, lines 79 to 166][load-document]
///
/// [read-enforced]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/enforced_lifecycle.go#L41-L80
/// [load-document]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/document/load.go#L79-L166
pub fn read_enforced_lifecycle_policies(
    file_system: &dyn FileSystem,
    downloaded: &DownloadedPolicyDocuments,
    addresses: &[PathBuf],
) -> Result<Vec<LifecyclePolicy>, EnforcedLifecyclePolicyError> {
    read_from(
        &DownloadedPolicySource {
            file_system,
            downloaded,
        },
        addresses,
    )
}

fn read_from(
    source: &dyn PolicyDocumentSource,
    addresses: &[PathBuf],
) -> Result<Vec<LifecyclePolicy>, EnforcedLifecyclePolicyError> {
    let mut policies = Vec::new();
    for address in addresses {
        let text = address.to_string_lossy();
        let address = policy_address_of(&text).map_err(|problem| EnforcedLifecyclePolicyError {
            address: text.clone().into_owned(),
            problem,
        })?;
        let read = match read_layer_chain(source, &address, &mut Vec::new())? {
            DeclaredLifecyclePolicies::Undeclared => Vec::new(),
            DeclaredLifecyclePolicies::Declared(policies) => policies,
        };
        if read.is_empty() {
            return Err(EnforcedLifecyclePolicyError {
                address: address.display(),
                problem: EnforcedLifecyclePolicyProblem::NoPolicies,
            });
        }
        policies.extend(read);
    }
    Ok(policies)
}

fn read_layer_chain(
    source: &dyn PolicyDocumentSource,
    address: &PolicyAddress,
    active: &mut Vec<String>,
) -> Result<DeclaredLifecyclePolicies, EnforcedLifecyclePolicyError> {
    let failure = |problem| EnforcedLifecyclePolicyError {
        address: address.display(),
        problem,
    };
    let identity = match address {
        PolicyAddress::LocalFile(path) => source
            .file_system()
            .path_with_symbolic_links_resolved(path)
            .unwrap_or_else(|_| path.clone())
            .display()
            .to_string(),
        PolicyAddress::Https(url) => url.to_string(),
    };
    if active.contains(&identity) {
        return Err(failure(EnforcedLifecyclePolicyProblem::CyclicExtends));
    }
    if active.len() > DEEPEST_EXTENDS_LEVEL {
        return Err(failure(EnforcedLifecyclePolicyProblem::ExtendsTooDeep));
    }
    let format = address
        .file_name()
        .and_then(ConfigurationFormat::of_file_name)
        .ok_or_else(|| failure(EnforcedLifecyclePolicyProblem::UnknownFormat))?;
    let text = match address {
        PolicyAddress::LocalFile(path) => source
            .file_system()
            .read_text_file(path)
            .map_err(EnforcedLifecyclePolicyProblem::Unreadable),
        PolicyAddress::Https(url) => source.read_https(url),
    }
    .map_err(failure)?;
    let document = SourceText::new(SourceId::new(0), address.display(), text)
        .map_err(|_| failure(EnforcedLifecyclePolicyProblem::TooLarge))?;
    let parsed = parse_enforced_lifecycle_policy_layer(&document, format);
    if let Some(problem) = parsed.problems.first() {
        let (line, column) = document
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
    let mut inherited = DeclaredLifecyclePolicies::Undeclared;
    for base in &parsed.layer.extends {
        let base =
            base_address(address, &base.value).map_err(|problem| EnforcedLifecyclePolicyError {
                address: base.value.clone(),
                problem,
            })?;
        let base_policies = read_layer_chain(source, &base, active)?;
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

#[cfg(not(target_arch = "wasm32"))]
mod download {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use actionlint_host_interfaces::{FileSystem, HttpClient, HttpGetRequest, HttpResponseBody};
    use url::Url;

    use super::{
        DOWNLOADED_POLICY_BYTE_LIMIT, DownloadedPolicyDocuments, EnforcedLifecyclePolicyError,
        EnforcedLifecyclePolicyProblem, PolicyDocumentSource, read_from,
    };

    struct DownloadingPolicySource<'host> {
        file_system: &'host dyn FileSystem,
        http_client: &'host dyn HttpClient,
        downloaded: RefCell<BTreeMap<String, String>>,
    }

    impl PolicyDocumentSource for DownloadingPolicySource<'_> {
        fn file_system(&self) -> &dyn FileSystem {
            self.file_system
        }

        fn read_https(&self, url: &Url) -> Result<String, EnforcedLifecyclePolicyProblem> {
            if let Some(text) = self.downloaded.borrow().get(url.as_str()) {
                return Ok(text.clone());
            }
            let response = self
                .http_client
                .get(&HttpGetRequest {
                    url: url.to_string(),
                    accepted_media_type: None,
                    authorization: None,
                    body_limit_in_bytes: DOWNLOADED_POLICY_BYTE_LIMIT,
                })
                .map_err(|failure| {
                    EnforcedLifecyclePolicyProblem::DownloadFailed(failure.detail)
                })?;
            if response.status != 200 {
                return Err(EnforcedLifecyclePolicyProblem::DownloadStatus(
                    response.status,
                ));
            }
            let HttpResponseBody::Received(bytes) = response.body else {
                return Err(EnforcedLifecyclePolicyProblem::DownloadTooLarge);
            };
            let text =
                String::from_utf8(bytes).map_err(|_| EnforcedLifecyclePolicyProblem::NotText)?;
            self.downloaded
                .borrow_mut()
                .insert(url.to_string(), text.clone());
            Ok(text)
        }
    }

    /// Downloads every HTTPS address of the `--enforce-policy` addresses and their `extends`
    /// chains, so that the check reads them without network access. A status other than 200
    /// fails, as `readHTTPS` of the Go implementation fails.
    ///
    /// - [`reader.go`, lines 125 to 156][read-https]
    ///
    /// [read-https]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/configsource/reader.go#L125-L156
    pub fn download_enforced_lifecycle_policies(
        file_system: &dyn FileSystem,
        http_client: &dyn HttpClient,
        addresses: &[PathBuf],
    ) -> Result<DownloadedPolicyDocuments, EnforcedLifecyclePolicyError> {
        let source = DownloadingPolicySource {
            file_system,
            http_client,
            downloaded: RefCell::new(BTreeMap::new()),
        };
        read_from(&source, addresses)?;
        Ok(DownloadedPolicyDocuments(source.downloaded.into_inner()))
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use download::download_enforced_lifecycle_policies;
