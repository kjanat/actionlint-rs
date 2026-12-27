use std::process::ExitCode;

use actionlint_conformance_testing::reference_conformance::reference_case_inputs;

fn main() -> ExitCode {
    let exported = reference_case_inputs()
        .map_err(|error| format!("{error:?}"))
        .and_then(|inputs| serde_json::to_string(&inputs).map_err(|error| error.to_string()));
    match exported {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
