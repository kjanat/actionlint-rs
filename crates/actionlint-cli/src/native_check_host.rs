use std::env;
use std::path::Path;

use actionlint::CheckEnvironment;
use actionlint_native_host_implementations::git_command_line::GitCommandLine;
use actionlint_native_host_implementations::github_remote_files_with_disk_cache::github_remote_files_with_policy;
use actionlint_native_host_implementations::native_file_system::NativeFileSystem;
use actionlint_native_host_implementations::user_cache_directory::user_cache_directory_of;
use actionlint_plugin_host::PluginLimits;
use actionlint_plugin_host::WasmtimeRuleProviderLoader;
use actionlint_project_loading::host_ports::RemoteFileCachePolicy;
use actionlint_project_loading::host_ports::RemoteRepositoryFiles;
use actionlint_project_model::RepositoryFileScope;

const GIT_PROGRAM: &str = "git";

pub const HTTP_USER_AGENT: &str = concat!("actionlint/", env!("CARGO_PKG_VERSION"));

pub const CACHE_APPLICATION_DIRECTORY: &str = "actionlint";

fn native_remote_files(
    policy: RemoteFileCachePolicy,
    cache_directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(github_remote_files_with_policy(
        HTTP_USER_AGENT,
        policy,
        cache_directory,
        |name| env::var(name).ok(),
    ))
}

pub struct NativeCheckHost {
    file_system: NativeFileSystem,
    git: GitCommandLine,
    external_rule_provider_loader: WasmtimeRuleProviderLoader,
}

impl NativeCheckHost {
    pub fn new() -> Self {
        Self {
            file_system: NativeFileSystem,
            git: GitCommandLine::new(GIT_PROGRAM),
            external_rule_provider_loader: WasmtimeRuleProviderLoader::in_user_cache_directory(
                PluginLimits::default(),
                user_cache_directory_of(CACHE_APPLICATION_DIRECTORY),
            ),
        }
    }

    pub fn environment(&self) -> CheckEnvironment<'_> {
        CheckEnvironment {
            file_system: &self.file_system,
            git: &self.git,
            platform_cache_directory: user_cache_directory_of(CACHE_APPLICATION_DIRECTORY),
            remote_files: &native_remote_files,
            external_rule_provider_loader: &self.external_rule_provider_loader,
            repository_file_scope: RepositoryFileScope::WholeRepository,
        }
    }
}
