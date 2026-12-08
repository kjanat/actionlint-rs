mod check_command;
mod first_slice_command;
mod operational_failure;

use std::process::ExitCode;

use fujo::{Builtins, Cli};

fn application() -> Cli {
    Cli::new("actionlint")
        .version(env!("CARGO_PKG_VERSION"))
        .describe("Lint GitHub Actions workflows and action manifests")
        .builtins(Builtins {
            help: true,
            json: false,
            quiet: false,
            explain: false,
        })
        .default(check_command::check_command())
        .command(check_command::check_command())
        .command(first_slice_command::first_slice_command())
}

fn main() -> ExitCode {
    application().run()
}
