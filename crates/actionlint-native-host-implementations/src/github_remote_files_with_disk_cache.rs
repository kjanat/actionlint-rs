use std::path::Path;

use actionlint_project_loading::github_remote_files::GitHubRawFiles;
use actionlint_project_loading::host_ports::BearerToken;
use actionlint_project_loading::host_ports::RemoteFileCachePolicy;

use crate::clock::SystemClock;
use crate::native_http_client::NativeHttpClient;
use crate::remote_file_disk_cache::CachedRemoteRepositoryFiles;

const TOKEN_VARIABLES: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

pub fn github_token_from_environment(
    read_variable: impl Fn(&str) -> Option<String>,
) -> Option<BearerToken> {
    TOKEN_VARIABLES
        .iter()
        .find_map(|name| read_variable(name).and_then(BearerToken::new))
}

pub type GitHubRemoteFiles =
    CachedRemoteRepositoryFiles<GitHubRawFiles<NativeHttpClient>, SystemClock>;

pub fn github_remote_files_with_policy(
    user_agent: &str,
    policy: RemoteFileCachePolicy,
    cache_directory: &Path,
    read_environment_variable: impl Fn(&str) -> Option<String>,
) -> GitHubRemoteFiles {
    CachedRemoteRepositoryFiles::new(
        GitHubRawFiles::new(
            NativeHttpClient::new(user_agent),
            github_token_from_environment(read_environment_variable),
        ),
        SystemClock,
        cache_directory,
        policy,
    )
}
