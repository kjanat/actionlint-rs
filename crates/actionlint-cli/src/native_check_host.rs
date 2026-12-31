use std::env;
use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckEnvironment;
use actionlint::host::RemoteFileCachePolicy;
use actionlint::host::RemoteRepositoryFiles;
use actionlint::native::cache_dir::user_cache_directory_of;
use actionlint::native::files::NativeFileSystem;
use actionlint::native::git::GitCommandLine;
use actionlint::native::github::github_remote_files_with_policy;
use actionlint_plugin::PluginLimits;
use actionlint_plugin::WasmtimeRuleProviderLoader;
use actionlint_semantic::RepositoryFileScope;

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

    pub fn inherit_plugin_stdout(&mut self, components: &[PathBuf]) {
        self.external_rule_provider_loader
            .inherit_stdout_for(components);
    }

    pub fn plugin_wrote_stdout(&self) -> bool {
        self.external_rule_provider_loader.plugin_wrote_stdout()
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
