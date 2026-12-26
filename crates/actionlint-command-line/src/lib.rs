mod check_command;
mod check_error_help;
mod config_command;
pub mod downloaded_policy_document_disk_cache;
mod fix_command;
mod fixed_file_replacement;
mod language_server_command;
pub mod language_server_over_standard_streams;
mod native_check_host;
mod operational_failure;
mod plugin_command;
mod project_input_flags;
mod remote_document_files_in_directory;
mod report_detail_flags;
mod report_targets;
mod rules_command;
mod runner_input_flags;
pub mod terminal_output;

use std::process::ExitCode;

use fujo::Builtins;
use fujo::Cli;

pub fn run_the_actionlint_command() -> ExitCode {
    command_tree().run()
}

fn command_tree() -> Cli {
    Cli::new("actionlint")
        .version(env!("CARGO_PKG_VERSION"))
        .describe("Lint GitHub Actions workflows and action manifests")
        .builtins(Builtins {
            help: true,
            json: true,
            quiet: false,
            explain: false,
        })
        .default(check_command::check_command())
        .command(check_command::check_command())
        .command(fix_command::fix_command())
        .command(config_command::config_command())
        .command(rules_command::rules_command())
        .command(plugin_command::plugin_command())
        .command(language_server_command::language_server_command())
}
