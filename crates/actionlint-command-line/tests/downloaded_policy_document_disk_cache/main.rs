use std::cell::RefCell;
use std::path::{Path, PathBuf};

use actionlint::{
    DownloadedDocumentCache, DownloadedPolicyDocuments, EnforcedLifecyclePolicyProblem,
    InMemoryFileSystem, PolicyNetworkAccess, acquire_enforced_lifecycle_policies,
};
use actionlint_command_line::downloaded_policy_document_disk_cache::DownloadedPolicyDocumentDiskCache;
use actionlint_project_model::host_ports::{
    HttpClient, HttpFailure, HttpGetRequest, HttpResponse, HttpResponseBody,
};
use indoc::indoc;

const POLICY: &str = indoc! {r#"
    lint:
      lifecycle:
        policies:
          - id: remote
            description: remote
            match: { subjects: [runners], events: [support-ends] }
            notifications: [{ starts: { before: 90d }, severity: warning }]
"#};

/// Answers every address with [`POLICY`].
#[derive(Default)]
struct PolicyServer {
    requested_addresses: RefCell<Vec<String>>,
}

impl HttpClient for PolicyServer {
    fn get(&self, request: &HttpGetRequest) -> Result<HttpResponse, HttpFailure> {
        self.requested_addresses
            .borrow_mut()
            .push(request.url.clone());
        Ok(HttpResponse {
            status: 200,
            media_type: Some("text/yaml".to_owned()),
            body: HttpResponseBody::Received(POLICY.as_bytes().to_vec()),
        })
    }
}

fn empty_cache_directory(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    match std::fs::remove_dir_all(&directory) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("{}: {error}", directory.display()),
    }
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

/// A download is kept under `configs` of the cache directory, named by the SHA-256 digest of its
/// address, and an offline check reads it from there. Without a cached copy, the offline check
/// fails with the message of the Go implementation.
///
/// - [`disk_cache.go`, lines 16 to 70][go-cache]
/// - [`session.go`, lines 75 to 81][go-missing]
///
/// [go-cache]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/configsource/disk_cache.go#L16-L70
/// [go-missing]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/integrations/network/session.go#L75-L81
#[test]
fn an_offline_check_reads_a_downloaded_policy_from_the_cache_and_fails_without_it() {
    let cache_directory = empty_cache_directory("enforced-policy-cache");
    let file_system = InMemoryFileSystem::new();
    let address = "https://example.com/policy.yml";
    let server = PolicyServer::default();
    let acquired = |network_access, addresses: &[&str]| {
        acquire_enforced_lifecycle_policies(
            &file_system,
            network_access,
            Some(&DownloadedPolicyDocumentDiskCache::in_cache_directory(
                &cache_directory,
            )),
            &addresses.iter().map(PathBuf::from).collect::<Vec<_>>(),
        )
    };
    let online = acquired(PolicyNetworkAccess::Online(&server), &[address]).unwrap();
    let cached_name = "8ee334320640affe55ebab2f193cb3a9329e304e175bd7f6ee170f6958983653";
    let offline = acquired(PolicyNetworkAccess::Offline, &[address]).unwrap();
    let missing = acquired(
        PolicyNetworkAccess::Offline,
        &["https://example.org/missing.yml?ref=main"],
    )
    .map(|acquired| acquired.documents)
    .map_err(|error| error.to_string());
    similar_asserts::assert_eq!(
        actual: (
            online.cache_warnings.clone(),
            std::fs::read_dir(cache_directory.join("configs"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            offline == online,
            server.requested_addresses.borrow().len(),
            missing,
        ),
        expected: (
            Vec::<String>::new(),
            vec![cached_name.to_owned()],
            true,
            1,
            Err(
                "https://example.org/missing.yml is not cached: network access is disabled by --offline"
                    .to_owned()
            ),
        ),
    );
}

#[test]
fn a_download_the_cache_cannot_keep_is_a_warning_and_the_check_reads_the_download() {
    let blocked = empty_cache_directory("enforced-policy-cache-blocked");
    std::fs::write(blocked.join("configs"), "").unwrap();
    let address = "https://example.com/policy.yml";
    let server = PolicyServer::default();
    let acquired = acquire_enforced_lifecycle_policies(
        &InMemoryFileSystem::new(),
        PolicyNetworkAccess::Online(&server),
        Some(&DownloadedPolicyDocumentDiskCache::in_cache_directory(
            &blocked,
        )),
        &[PathBuf::from(address)],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: (
            acquired.documents == DownloadedPolicyDocuments::default(),
            acquired
                .cache_warnings
                .iter()
                .map(|warning| warning.starts_with(
                    "Could not cache configuration https://example.com/policy.yml: "
                ))
                .collect::<Vec<_>>(),
        ),
        expected: (false, vec![true]),
    );
}

#[test]
fn an_offline_cached_copy_that_cannot_be_read_or_is_too_large_stops_the_check() {
    let cache_directory = empty_cache_directory("enforced-policy-cache-defects");
    let configs = cache_directory.join("configs");
    std::fs::create_dir_all(
        configs.join("0838a674129bb09f81253fb5810abb23d64fdcec6e6a608819d28974280d797d"),
    )
    .unwrap();
    std::fs::write(
        configs.join("59368649eb924ff02287af9432dd6040f520128df45c31a6a05a5526542ba400"),
        vec![b' '; (4 << 20) + 1],
    )
    .unwrap();
    let problem = |cache_directory: Option<&Path>, address: &str| {
        let cache = cache_directory.map(DownloadedPolicyDocumentDiskCache::in_cache_directory);
        acquire_enforced_lifecycle_policies(
            &InMemoryFileSystem::new(),
            PolicyNetworkAccess::Offline,
            cache
                .as_ref()
                .map(|cache| -> &dyn DownloadedDocumentCache { cache }),
            &[PathBuf::from(address)],
        )
        .map(|acquired| acquired.documents)
        .map_err(|error| error.problem)
    };
    let unreadable = match problem(Some(&cache_directory), "https://example.com/folder.yml") {
        Err(EnforcedLifecyclePolicyProblem::CacheUnreadable(_)) => true,
        Ok(_) | Err(_) => false,
    };
    similar_asserts::assert_eq!(
        actual: (
            problem(None, "https://example.com/policy.yml"),
            problem(Some(&cache_directory), "https://example.com/large.yml"),
            unreadable,
        ),
        expected: (
            Err(EnforcedLifecyclePolicyProblem::NotCachedWhileOffline(
                "https://example.com/policy.yml".to_owned()
            )),
            Err(EnforcedLifecyclePolicyProblem::CachedTooLarge),
            true,
        ),
    );
}

/// The Go implementation names a cached copy by the SHA-256 digest of the address text as
/// written, so an address without a path and one with a query keep their text.
///
/// - [`disk_cache.go`, lines 16 to 22][cache-path]
/// - [`load.go`, lines 86 to 113][read-path]
///
/// [cache-path]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/configsource/disk_cache.go#L16-L22
/// [read-path]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/document/load.go#L86-L113
#[test]
fn a_cached_copy_is_named_by_the_digest_of_the_address_text_as_written() {
    let cache_directory = empty_cache_directory("enforced-policy-cache-names");
    let without_path = "https://example.com";
    let with_query = "https://example.com/policy.yml?ref=main";
    let server = PolicyServer::default();
    acquire_enforced_lifecycle_policies(
        &InMemoryFileSystem::new(),
        PolicyNetworkAccess::Online(&server),
        Some(&DownloadedPolicyDocumentDiskCache::in_cache_directory(
            &cache_directory,
        )),
        &[PathBuf::from(without_path), PathBuf::from(with_query)],
    )
    .unwrap();
    let mut names: Vec<String> = std::fs::read_dir(cache_directory.join("configs"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut expected = vec![
        "100680ad546ce6a577f42f52df33b4cfdca756859e664b8d7de329b150d09ce9".to_owned(),
        "48529b737c1c1f9c2a8f8e6d2fcad25d25a253c9d6e7d57cfc58b8e1b07c0b1c".to_owned(),
    ];
    expected.sort();
    similar_asserts::assert_eq!(
        actual: (
            names,
            server.requested_addresses.into_inner(),
        ),
        expected: (
            expected,
            vec![without_path.to_owned(), with_query.to_owned()],
        ),
    );
}

#[cfg(unix)]
#[test]
fn only_the_owner_can_open_the_directories_the_cache_creates() {
    use std::os::unix::fs::PermissionsExt as _;

    let directory = empty_cache_directory("enforced-policy-cache-directory-mode");
    let cache_directory = directory.join("actionlint");
    DownloadedPolicyDocumentDiskCache::in_cache_directory(&cache_directory)
        .write("https://example.com/policy.yml", POLICY)
        .unwrap();
    let mode_of = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    similar_asserts::assert_eq!(
        actual: [mode_of(&cache_directory), mode_of(&cache_directory.join("configs"))],
        expected: [0o700, 0o700],
    );
}
