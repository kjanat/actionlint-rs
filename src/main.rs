use std::{
    env, fs,
    io::{self, Read, Write},
    process::ExitCode,
};

const USAGE: &str = "Usage: actionlint-rs [--format json] [--stdin-filename PATH] <FILE | ->\n\nExperimental text-only slice. Inspect coverage in the JSON result.\nExit codes: 0 no findings in this slice; 1 findings; 2 usage/I/O failure.\nConfiguration and external linters are not implemented.";

fn run() -> Result<u8, String> {
    let mut args = env::args().skip(1);
    let mut input = None;
    let mut filename = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(0);
            }
            "--version" | "-V" => {
                println!("actionlint-rs {} (experimental)", env!("CARGO_PKG_VERSION"));
                return Ok(0);
            }
            "--format" => {
                if args.next().as_deref() != Some("json") {
                    return Err("--format requires json".into());
                }
            }
            "--stdin-filename" => {
                filename = Some(
                    args.next()
                        .filter(|s| !s.is_empty())
                        .ok_or("--stdin-filename requires a path")?,
                );
            }
            "-" => {
                if input.replace(arg).is_some() {
                    return Err("expected one input".into());
                }
            }
            flag if flag.starts_with('-') => return Err(format!("unsupported option: {flag}")),
            _ => {
                if input.replace(arg).is_some() {
                    return Err("expected one input".into());
                }
            }
        }
    }
    let input = input.ok_or(USAGE)?;
    if input != "-" && filename.is_some() {
        return Err("--stdin-filename only applies to stdin (-)".into());
    }
    let source = if input == "-" {
        let mut source = String::new();
        io::stdin()
            .read_to_string(&mut source)
            .map_err(|e| e.to_string())?;
        source
    } else {
        fs::read_to_string(&input).map_err(|e| format!("{input}: {e}"))?
    };
    let label = filename.as_deref().unwrap_or(if input == "-" {
        "workflow.yaml"
    } else {
        &input
    });
    let result = actionlint_core::lint_text(&source, label);
    let status = u8::from(!result.diagnostics.is_empty());
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, &result).map_err(|e| e.to_string())?;
    writeln!(stdout).map_err(|e| e.to_string())?;
    Ok(status)
}

fn main() -> ExitCode {
    match run() {
        Ok(status) => ExitCode::from(status),
        Err(error) => {
            eprintln!("actionlint-rs: {error}");
            ExitCode::from(2)
        }
    }
}
