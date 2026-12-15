mod check_command;
mod config_command;
mod fix_command;
mod fixed_file_replacement;
mod language_server_command;
mod operational_failure;
mod plugin_command;
mod project_input_flags;
mod report_targets;
mod rules_command;
mod runner_input_flags;

use std::process::ExitCode;

use fujo::{Builtins, Cli};

fn application() -> Cli {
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

fn main() -> ExitCode {
    application().run()
}
