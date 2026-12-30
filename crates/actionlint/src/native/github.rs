use std::path::Path;

use crate::host::BearerToken;
use crate::host::RemoteFileCachePolicy;
use crate::remote::GitHubRawFiles;

use crate::native::clock::SystemClock;
use crate::native::disk_cache::CachedRemoteRepositoryFiles;
use crate::native::http::NativeHttpClient;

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
    let token = github_token_from_environment(read_environment_variable);
    CachedRemoteRepositoryFiles::for_token(
        GitHubRawFiles::new(NativeHttpClient::new(user_agent), token.clone()),
        SystemClock,
        cache_directory,
        policy,
        token.as_ref(),
    )
}
