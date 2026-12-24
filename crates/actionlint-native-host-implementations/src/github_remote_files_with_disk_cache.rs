use std::path::Path;

use actionlint_host_interfaces::{
    DEFAULT_NAMED_REFERENCE_FRESHNESS, GitHubRawFiles, NetworkAccess, RemoteFileCachePolicy,
    github_token_from_environment,
};

use crate::clock::SystemClock;
use crate::native_http_client::NativeHttpClient;
use crate::remote_file_disk_cache::CachedRemoteRepositoryFiles;

pub type GitHubRemoteFiles =
    CachedRemoteRepositoryFiles<GitHubRawFiles<NativeHttpClient>, SystemClock>;

pub fn github_remote_files(
    network_access: NetworkAccess,
    cache_directory: &Path,
    read_environment_variable: impl Fn(&str) -> Option<String>,
) -> GitHubRemoteFiles {
    github_remote_files_with_policy(
        RemoteFileCachePolicy {
            network_access,
            named_reference_freshness: DEFAULT_NAMED_REFERENCE_FRESHNESS,
        },
        cache_directory,
        read_environment_variable,
    )
}

pub fn github_remote_files_with_policy(
    policy: RemoteFileCachePolicy,
    cache_directory: &Path,
    read_environment_variable: impl Fn(&str) -> Option<String>,
) -> GitHubRemoteFiles {
    CachedRemoteRepositoryFiles::new(
        GitHubRawFiles::new(
            NativeHttpClient::new(),
            github_token_from_environment(read_environment_variable),
        ),
        SystemClock,
        cache_directory,
        policy,
    )
}
