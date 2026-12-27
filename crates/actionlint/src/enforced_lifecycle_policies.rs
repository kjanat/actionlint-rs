use std::cell::RefCell;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::path::PathBuf;

use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_project_loading::host_ports::FileSystem;
use actionlint_project_loading::host_ports::FileSystemError;
use actionlint_project_loading::host_ports::HttpClient;
use actionlint_project_loading::host_ports::HttpGetRequest;
use actionlint_project_loading::host_ports::HttpResponseBody;
use actionlint_project_loading::host_ports::lexically_normalized_path;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicy;
use url::Url;

use crate::configuration::ConfigurationFormat;
use crate::configuration::ConfigurationProblemKind;
use crate::configuration::DeclaredLifecyclePolicies;
use crate::configuration::configuration_problem_wording;
use crate::configuration::parse_enforced_lifecycle_policy_layer;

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
    NotCachedWhileOffline(String),
    CachedTooLarge,
    CacheUnreadable(String),
    NotText,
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
            EnforcedLifecyclePolicyProblem::NotCachedWhileOffline(resource) => write!(
                formatter,
                "{resource} is not cached: network access is disabled"
            ),
            EnforcedLifecyclePolicyProblem::CachedTooLarge => write!(
                formatter,
                "{address}: cached config exceeds {} bytes",
                4 << 20
            ),
            EnforcedLifecyclePolicyProblem::CacheUnreadable(detail) => write!(
                formatter,
                "{address}: the cached enforced lifecycle policy cannot be read: {detail}"
            ),
            EnforcedLifecyclePolicyProblem::NotText => write!(
                formatter,
                "{address}: the downloaded enforced lifecycle policy is not UTF-8 text"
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

/// An HTTPS address and its text. The Go implementation requests and caches an address by its
/// text as written, or as `ResolveReference` writes a relative base, so the text is the key.
///
/// - [`load.go`, lines 86 to 113][read-path]
///
/// [read-path]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/document/load.go#L86-L113
#[derive(Debug, Clone, PartialEq, Eq)]
struct HttpsAddress {
    url: Url,
    text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PolicyAddress {
    LocalFile(PathBuf),
    Https(HttpsAddress),
}

impl PolicyAddress {
    fn display(&self) -> String {
        match self {
            Self::LocalFile(path) => path.display().to_string(),
            Self::Https(address) => address.text.clone(),
        }
    }

    /// The extension of the address text before its query names the syntax, and every other
    /// extension reads as YAML, as `syntaxOf` of the Go implementation reads it.
    ///
    /// - [`parse.go`, lines 22 to 31][syntax-of]
    ///
    /// [syntax-of]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/document/parse.go#L22-L31
    fn format(&self) -> ConfigurationFormat {
        let text = self.display();
        let before_query = text.split('?').next().unwrap_or_default();
        let last_element = before_query
            .rsplit(['/', std::path::MAIN_SEPARATOR])
            .next()
            .unwrap_or_default();
        ConfigurationFormat::of_file_name(last_element).unwrap_or(ConfigurationFormat::Yaml)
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
fn https_address(text: &str) -> Option<HttpsAddress> {
    let url = Url::parse(text).ok()?;
    (url.scheme() == "https"
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && !text.contains(['#', '\\', '\r', '\n']))
    .then(|| HttpsAddress {
        url,
        text: text.to_owned(),
    })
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
            if has_scheme(reference) {
                return policy_address_of(reference);
            }
            let joined = origin
                .url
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

    fn read_https(&self, address: &HttpsAddress) -> Result<String, EnforcedLifecyclePolicyProblem>;
}

struct DownloadedPolicySource<'host> {
    file_system: &'host dyn FileSystem,
    downloaded: &'host DownloadedPolicyDocuments,
}

impl PolicyDocumentSource for DownloadedPolicySource<'_> {
    fn file_system(&self) -> &dyn FileSystem {
        self.file_system
    }

    fn read_https(&self, address: &HttpsAddress) -> Result<String, EnforcedLifecyclePolicyProblem> {
        self.downloaded
            .0
            .get(&address.text)
            .cloned()
            .ok_or(EnforcedLifecyclePolicyProblem::NotDownloaded)
    }
}

/// Each enforced policy address and its `extends` chain contribute their policies in order.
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
        PolicyAddress::Https(address) => address.text.clone(),
    };
    if active.contains(&identity) {
        return Err(failure(EnforcedLifecyclePolicyProblem::CyclicExtends));
    }
    if active.len() > DEEPEST_EXTENDS_LEVEL {
        return Err(failure(EnforcedLifecyclePolicyProblem::ExtendsTooDeep));
    }
    let format = address.format();
    let text = match address {
        PolicyAddress::LocalFile(path) => source
            .file_system()
            .read_text_file(path)
            .map_err(EnforcedLifecyclePolicyProblem::Unreadable),
        PolicyAddress::Https(address) => source.read_https(address),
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

/// The network access of the policy acquisition: online through an HTTP client, or offline
/// from the cache only.
pub enum PolicyNetworkAccess<'host> {
    Online(&'host dyn HttpClient),
    Offline,
}

/// The policy texts that the check reads, and a warning for each download the cache could not
/// keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcquiredPolicyDocuments {
    pub documents: DownloadedPolicyDocuments,
    pub cache_warnings: Vec<String>,
}

/// Keeps the bytes of each downloaded HTTPS policy under the text of its address, so a later
/// check reads them offline.
pub trait DownloadedDocumentCache {
    fn read(
        &self,
        address: &str,
        limit_in_bytes: u64,
    ) -> Result<CachedDocument, DownloadedDocumentCacheFailure>;

    fn write(&self, address: &str, text: &str) -> Result<(), DownloadedDocumentCacheFailure>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CachedDocument {
    Found(Vec<u8>),
    ExceedsLimit,
    NotCached,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedDocumentCacheFailure {
    pub detail: String,
}

/// An address as Go names it in a cache message: without its query or fragment. A policy
/// address holds no credentials.
///
/// - [`session.go`, lines 75 to 81][missing]
///
/// [missing]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/integrations/network/session.go#L75-L81
fn displayed_address(address: &HttpsAddress) -> String {
    let text = address.text.as_str();
    let end = text.find(['?', '#']).unwrap_or(text.len());
    text[..end].to_owned()
}

/// An offline read takes the cached copy and fails without one, as `readCachedConfig` of the
/// Go implementation does.
///
/// - [`disk_cache.go`, lines 24 to 45][read-cached]
///
/// [read-cached]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/configsource/disk_cache.go#L24-L45
fn read_cache(
    cache: Option<&dyn DownloadedDocumentCache>,
    address: &HttpsAddress,
) -> Result<String, EnforcedLifecyclePolicyProblem> {
    let not_cached =
        || EnforcedLifecyclePolicyProblem::NotCachedWhileOffline(displayed_address(address));
    let Some(cache) = cache else {
        return Err(not_cached());
    };
    let document = cache
        .read(&address.text, DOWNLOADED_POLICY_BYTE_LIMIT)
        .map_err(|failure| EnforcedLifecyclePolicyProblem::CacheUnreadable(failure.detail))?;
    match document {
        CachedDocument::Found(bytes) => {
            String::from_utf8(bytes).map_err(|_| EnforcedLifecyclePolicyProblem::NotText)
        }
        CachedDocument::ExceedsLimit => Err(EnforcedLifecyclePolicyProblem::CachedTooLarge),
        CachedDocument::NotCached => Err(not_cached()),
    }
}

struct AcquiringPolicySource<'host> {
    file_system: &'host dyn FileSystem,
    network_access: PolicyNetworkAccess<'host>,
    cache: Option<&'host dyn DownloadedDocumentCache>,
    acquired: RefCell<BTreeMap<String, String>>,
    cache_warnings: RefCell<Vec<String>>,
}

impl AcquiringPolicySource<'_> {
    fn download(
        &self,
        http_client: &dyn HttpClient,
        address: &HttpsAddress,
    ) -> Result<String, EnforcedLifecyclePolicyProblem> {
        let response = http_client
            .get(&HttpGetRequest {
                url: address.text.clone(),
                accepted_media_type: None,
                authorization: None,
                body_limit_in_bytes: DOWNLOADED_POLICY_BYTE_LIMIT,
            })
            .map_err(|failure| EnforcedLifecyclePolicyProblem::DownloadFailed(failure.detail))?;
        if response.status != 200 {
            return Err(EnforcedLifecyclePolicyProblem::DownloadStatus(
                response.status,
            ));
        }
        let HttpResponseBody::Received(bytes) = response.body else {
            return Err(EnforcedLifecyclePolicyProblem::DownloadTooLarge);
        };
        let text = String::from_utf8(bytes).map_err(|_| EnforcedLifecyclePolicyProblem::NotText)?;
        if let Some(cache) = self.cache
            && let Err(failure) = cache.write(&address.text, &text)
        {
            self.cache_warnings.borrow_mut().push(format!(
                "Could not cache configuration {}: {}",
                displayed_address(address),
                failure.detail
            ));
        }
        Ok(text)
    }
}

impl PolicyDocumentSource for AcquiringPolicySource<'_> {
    fn file_system(&self) -> &dyn FileSystem {
        self.file_system
    }

    fn read_https(&self, address: &HttpsAddress) -> Result<String, EnforcedLifecyclePolicyProblem> {
        if let Some(text) = self.acquired.borrow().get(&address.text) {
            return Ok(text.clone());
        }
        let text = match self.network_access {
            PolicyNetworkAccess::Online(http_client) => self.download(http_client, address)?,
            PolicyNetworkAccess::Offline => read_cache(self.cache, address)?,
        };
        self.acquired
            .borrow_mut()
            .insert(address.text.clone(), text.clone());
        Ok(text)
    }
}

/// Acquires every HTTPS address of the enforced policy addresses and their `extends`
/// chains before the check. Online, a download that answers 200 is kept in the cache. Offline,
/// the cached copy stands in for the download. This follows `readHTTPS` and `cacheConfig` of the
/// Go implementation.
///
/// - [`reader.go`, lines 125 to 156][read-https]
/// - [`disk_cache.go`, lines 47 to 70][cache-config]
///
/// [read-https]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/configsource/reader.go#L125-L156
/// [cache-config]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/configsource/disk_cache.go#L47-L70
pub fn acquire_enforced_lifecycle_policies(
    file_system: &dyn FileSystem,
    network_access: PolicyNetworkAccess<'_>,
    cache: Option<&dyn DownloadedDocumentCache>,
    addresses: &[PathBuf],
) -> Result<AcquiredPolicyDocuments, EnforcedLifecyclePolicyError> {
    let source = AcquiringPolicySource {
        file_system,
        network_access,
        cache,
        acquired: RefCell::new(BTreeMap::new()),
        cache_warnings: RefCell::new(Vec::new()),
    };
    read_from(&source, addresses)?;
    Ok(AcquiredPolicyDocuments {
        documents: DownloadedPolicyDocuments(source.acquired.into_inner()),
        cache_warnings: source.cache_warnings.into_inner(),
    })
}
