mod check_error_help;
mod commands;
pub mod downloaded_policy_document_disk_cache;
mod fixed_file_replacement;
mod native_check_host;
mod operational_failure;
mod project_input_flags;
mod report_detail_flags;
mod report_targets;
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
        .default(commands::check::check_command())
        .command(commands::check::check_command())
        .command(commands::fix::fix_command())
        .command(commands::rename::rename_command())
        .command(commands::config::config_command())
        .command(commands::rules::rules_command())
        .command(commands::plugin::plugin_command())
        .command(commands::lsp::language_server_command())
}
