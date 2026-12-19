//! Glue from the front door to `aiqa-core`: hand the whole argv to `aiqa_core::port::main`, which
//! parses it the way the original's argparse does (see ADR-007), prints what the original prints
//! and returns its exit code.

use std::process::ExitCode;

use clap::ArgMatches;

pub fn run(_command: &str, _matches: &ArgMatches) -> ExitCode {
    // Python decodes argv with the filesystem encoding; invalid UTF-8 becomes U+FFFD here.
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let code = aiqa_core::port::main(&argv);
    // INFALLIBLE: exit codes are 0, 1 or 2
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
