// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: 2026 tech-specs
//
// Headless commands and, with no arguments, the GUI.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use snarl_core::decode::{self, Protocol};
use snarl_core::document::GraphDocument;
use snarl_core::eval::EvalError;
use snarl_core::export::FrameFormat;
use snarl_core::io::{read_file, MAX_DATA_FILE_BYTES};
use snarl_core::node::Value;
use snarl_core::readers;
use snarl_core::storage;

const EXIT_OK: u8 = 0;
const EXIT_USAGE: u8 = 1;
const EXIT_INPUT: u8 = 2;
const EXIT_EVAL: u8 = 3;
const EXIT_LIMIT: u8 = 4;

#[derive(Parser)]
#[command(
    name = "snarl",
    version,
    about = "Snarl: a typed node-graph editor for logs, captures and transforms."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Evaluate a saved graph and write node outputs.
    Run {
        graph: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value = "csv")]
        format: String,
    },
    /// Detect a file's format and print a summary.
    Inspect { file: PathBuf },
    /// Decode a capture with a built-in protocol.
    Decode {
        capture: PathBuf,
        #[arg(long)]
        protocol: String,
        #[arg(long)]
        bitrate: Option<u32>,
        #[arg(long)]
        report: Option<PathBuf>,
    },
    /// Load a graph and type-check it without evaluating large files.
    Validate { graph: PathBuf },
    /// Print third-party notices.
    Licenses,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 1 {
        return match snarl_gui::run() {
            Ok(()) => ExitCode::from(EXIT_OK),
            Err(error) => {
                eprintln!("snarl: {error}");
                ExitCode::from(EXIT_EVAL)
            }
        };
    }
    match Cli::try_parse() {
        Ok(cli) => ExitCode::from(dispatch(cli.command)),
        Err(error) => {
            let _ = error.print();
            let code = if error.use_stderr() {
                EXIT_USAGE
            } else {
                EXIT_OK
            };
            ExitCode::from(code)
        }
    }
}

fn dispatch(command: Option<Command>) -> u8 {
    match command {
        None => EXIT_USAGE,
        Some(Command::Run { graph, out, format }) => run(&graph, out.as_deref(), &format),
        Some(Command::Inspect { file }) => inspect(&file),
        Some(Command::Decode {
            capture,
            protocol,
            bitrate,
            report,
        }) => decode_cmd(&capture, &protocol, bitrate, report.as_deref()),
        Some(Command::Validate { graph }) => validate(&graph),
        Some(Command::Licenses) => {
            print!("{}", include_str!("../../../NOTICE"));
            print!("\n\n{}", include_str!("../../../ATTRIBUTION.md"));
            EXIT_OK
        }
    }
}

fn classify(error: &str) -> u8 {
    let lower = error.to_ascii_lowercase();
    if lower.contains("larger than") || lower.contains("over the") || lower.contains("too many") {
        EXIT_LIMIT
    } else {
        EXIT_INPUT
    }
}

fn run(graph: &Path, out: Option<&Path>, format: &str) -> u8 {
    let format = match FrameFormat::parse(format) {
        Some(format) => format,
        None => {
            eprintln!("snarl: unknown format {format} (csv, candump, asc, json)");
            return EXIT_USAGE;
        }
    };
    let mut document = match storage::load(graph) {
        Ok(document) => document,
        Err(error) => {
            eprintln!("snarl: {error}");
            return classify(&error.to_string());
        }
    };
    document.evaluate();
    if let Some(code) = eval_status(&document) {
        return code;
    }
    let Some(dir) = out else {
        return EXIT_OK;
    };
    if let Err(error) = std::fs::create_dir_all(dir) {
        eprintln!("snarl: {error}");
        return EXIT_INPUT;
    }
    for node in document.nodes() {
        let Some(value) = document.value(node.key) else {
            continue;
        };
        let name = format!("{}-{}", node.key.0, slug(node.kind.title()));
        let written = write_value(dir, &name, value, format);
        if let Err(error) = written {
            eprintln!("snarl: {error}");
            return classify(&error);
        }
    }
    EXIT_OK
}

fn eval_status(document: &GraphDocument) -> Option<u8> {
    for node in document.nodes() {
        if let Some(Err(error)) = document.eval_result(node.key) {
            eprintln!("{}: {error}", node.kind.title());
            return Some(match error {
                EvalError::Failed(message) => classify(message),
                EvalError::Cycle
                | EvalError::MissingInput(_)
                | EvalError::MissingSetting(_)
                | EvalError::Upstream => EXIT_EVAL,
            });
        }
    }
    None
}

fn write_value(dir: &Path, name: &str, value: &Value, format: FrameFormat) -> Result<(), String> {
    match value {
        Value::Frames(log) => {
            let text = snarl_core::export::frames(log, format);
            let path = dir.join(format!("{name}.{}", format.extension()));
            storage::write_atomic(&path, text.as_bytes()).map_err(|e| e.to_string())
        }
        Value::Table(table) => {
            let path = dir.join(format!("{name}.csv"));
            storage::write_atomic(&path, table.to_csv().as_bytes()).map_err(|e| e.to_string())
        }
        Value::Signal(_) => {
            let path = dir.join(format!("{name}.csv"));
            let csv = value.to_csv().unwrap_or_default();
            storage::write_atomic(&path, csv.as_bytes()).map_err(|e| e.to_string())
        }
        Value::Text(text) | Value::Hash(text) => {
            let path = dir.join(format!("{name}.txt"));
            storage::write_atomic(&path, text.as_bytes()).map_err(|e| e.to_string())
        }
        _ => Ok(()),
    }
}

fn slug(title: &str) -> String {
    title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

fn inspect(path: &Path) -> u8 {
    let bytes = match read_file(path, MAX_DATA_FILE_BYTES) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("snarl: {error}");
            return classify(&error);
        }
    };
    let name = path.display().to_string();
    match readers::inspect(&name, &bytes) {
        Ok(text) => {
            println!("{text}");
            EXIT_OK
        }
        Err(error) => {
            eprintln!("snarl: {error}");
            classify(&error)
        }
    }
}

fn decode_cmd(path: &Path, protocol: &str, bitrate: Option<u32>, report: Option<&Path>) -> u8 {
    let Some(protocol) = Protocol::parse(protocol) else {
        eprintln!("snarl: unknown protocol {protocol} (can, uart)");
        return EXIT_USAGE;
    };
    match decode::capture_file(path, protocol, bitrate, FrameFormat::Csv) {
        Ok(text) => {
            if let Some(report) = report {
                if let Err(error) = storage::write_atomic(report, text.as_bytes()) {
                    eprintln!("snarl: {error}");
                    return EXIT_INPUT;
                }
            } else {
                print!("{text}");
            }
            EXIT_OK
        }
        Err(error) => {
            eprintln!("snarl: {error}");
            classify(&error)
        }
    }
}

fn validate(path: &Path) -> u8 {
    match storage::load(path) {
        Ok(document) => {
            println!(
                "{} nodes, {} wires",
                document.nodes().len(),
                document.wires().len()
            );
            EXIT_OK
        }
        Err(error) => {
            eprintln!("snarl: {error}");
            classify(&error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn demos_run_without_eval_errors() {
        for rel in [
            "examples/can-demo/demo.ron",
            "examples/waveform-demo/demo.ron",
        ] {
            let path = root().join(rel);
            let mut document = storage::load(&path).unwrap();
            document.evaluate();
            assert_eq!(eval_status(&document), None, "{rel}");
            for node in document.nodes() {
                assert!(document.value(node.key).is_some(), "{rel} {:?}", node.kind);
            }
        }
    }

    #[test]
    fn third_party_licenses_file_is_present() {
        let text = std::fs::read_to_string(root().join("THIRD-PARTY-LICENSES")).unwrap();
        assert!(text.contains("Third-party licenses for Snarl"));
        assert!(text.contains("zip "));
        assert!(text.contains("MIT License"));
        assert!(
            text.contains("Emil Ernerfeldt"),
            "egui author from crate metadata"
        );
        assert!(text.contains("Named notices from NOTICE"));
        assert!(text.contains("egui-snarl"));
    }

    #[test]
    fn every_example_ron_opens_through_the_cli() {
        let mut graphs = Vec::new();
        fn collect(dir: &Path, graphs: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    collect(&path, graphs);
                } else if path.extension().and_then(|ext| ext.to_str()) == Some("ron") {
                    graphs.push(path);
                }
            }
        }
        collect(&root().join("examples"), &mut graphs);
        graphs.sort();
        assert!(
            !graphs.is_empty(),
            "expected bundled example graphs under examples/"
        );
        for path in graphs {
            assert_eq!(validate(&path), EXIT_OK, "{}", path.display());
        }
    }

    #[test]
    fn missing_input_is_an_eval_failure() {
        let dir = std::env::temp_dir().join(format!("snarl-eval-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("incomplete.ron");
        std::fs::write(
            &path,
            "(version: 5, nodes: [(key: (0), kind: Uppercase, pos: (0.0, 0.0), open: true)], wires: [])\n",
        )
        .unwrap();
        let mut document = storage::load(&path).unwrap();
        document.evaluate();
        assert_eq!(eval_status(&document), Some(EXIT_EVAL));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
