use anyhow::{Context, Result};
use clap::{Arg, ArgMatches, Command};
use ovft_core::{Config, Tracer};
use std::env;
use std::path::{Path, PathBuf};

mod lsp;

fn main() -> Result<()> {
    env_logger::init();

    let app = Command::new("cargo-ovft")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Open Very Fast Trace - Requirements traceability for Rust projects")
        .subcommand_required(true)
        .arg_required_else_help(true)
        .subcommand(
            Command::new("ovft")
                .about("Run requirements traceability analysis")
                .arg(
                    Arg::new("input")
                        .short('i')
                        .long("input")
                        .value_name("DIR")
                        .help("Input directory containing requirements files")
                        .default_value("."),
                )
                .arg(
                    Arg::new("output")
                        .short('o')
                        .long("output")
                        .value_name("FILE")
                        .help("Output report file ('-' or omit for stdout with --format text)"),
                )
                .arg(
                    Arg::new("format")
                        .short('f')
                        .long("format")
                        .value_name("FORMAT")
                        .help("Output format")
                        .value_parser(["html", "json", "text"])
                        .default_value("html"),
                )
                .arg(
                    Arg::new("verbose")
                        .short('v')
                        .long("verbose")
                        .help("Increase report verbosity: -v summary, -vv failures, -vvv all items (text format); verbose log output otherwise")
                        .action(clap::ArgAction::Count),
                )
                .arg(
                    Arg::new("wanted-types")
                        .long("wanted-types")
                        .value_name("TYPES")
                        .help("Comma-separated artifact types to include in the report (e.g. \"req,dsn\")"),
                )
                .arg(
                    Arg::new("status")
                        .long("status")
                        .value_name("STATUS")
                        .help("Only include items with this status (draft, proposed, approved, rejected)"),
                )
                .arg(
                    Arg::new("mermaid")
                        .long("mermaid")
                        .value_name("FILE")
                        .num_args(0..=1)
                        .help("Additionally emit a Mermaid traceability flowchart (to FILE, or stdout if no file is given)"),
                )
                .arg(
                    Arg::new("config")
                        .long("config")
                        .value_name("FILE")
                        .help("Path to configuration file (.ovft.toml)")
                        .required(false),
                )
                .arg(
                    Arg::new("lsp")
                        .long("lsp")
                        .help("Run as a Language Server (LSP) over stdio")
                        .action(clap::ArgAction::SetTrue),
                )
                .arg(
                    Arg::new("check")
                        .short('c')
                        .long("check")
                        .help("Check for issues and return non-zero exit code if found")
                        .action(clap::ArgAction::SetTrue),
                )
                .subcommand(
                    Command::new("release-notes")
                        .about("Generate release notes from requirements newly covered since a git ref")
                        .arg(
                            Arg::new("from")
                                .long("from")
                                .value_name("GIT_REF")
                                .help("Baseline git ref (default: most recent git tag)"),
                        )
                        .arg(
                            Arg::new("output")
                                .short('o')
                                .long("output")
                                .value_name("FILE")
                                .help("Write release notes to a file instead of stdout"),
                        )
                        .arg(
                            Arg::new("config")
                                .long("config")
                                .value_name("FILE")
                                .help("Path to configuration file (.ovft.toml)")
                                .required(false),
                        )
                        .arg(
                            Arg::new("verbose")
                                .short('v')
                                .long("verbose")
                                .help("Enable verbose output")
                                .action(clap::ArgAction::SetTrue),
                        ),
                )
                .subcommand(
                    Command::new("reqif")
                        .about("Import and export ReqIF (Requirements Interchange Format) documents")
                        .subcommand_required(true)
                        .arg_required_else_help(true)
                        .subcommand(
                            Command::new("import")
                                .about("Import a ReqIF file and generate a markdown specification")
                                .arg(
                                    Arg::new("file")
                                        .value_name("FILE")
                                        .help("ReqIF/RIF file to import (.reqif, .reqifz, .rif, .rifz)")
                                        .required(true),
                                )
                                .arg(
                                    Arg::new("out")
                                        .long("out")
                                        .value_name("FILE.md")
                                        .help("Output markdown file (default: <input-stem>.md next to the input)"),
                                )
                                .arg(
                                    Arg::new("map")
                                        .long("map")
                                        .value_name("MAP")
                                        .help("Artifact type mapping, e.g. \"Customer Requirement=creq,Requirement=req\""),
                                )
                                .arg(
                                    Arg::new("map-relation")
                                        .long("map-relation")
                                        .value_name("MAP")
                                        .help("Relation direction mapping, e.g. \"satisfies=covers,satisfied-by=covered-by,conflicts=ignore\""),
                                ),
                        )
                        .subcommand(
                            Command::new("export")
                                .about("Export the current project's specification items as ReqIF XML")
                                .arg(
                                    Arg::new("out")
                                        .long("out")
                                        .value_name("FILE.reqif")
                                        .help("Write ReqIF XML to a file instead of stdout"),
                                )
                                .arg(
                                    Arg::new("config")
                                        .long("config")
                                        .value_name("FILE")
                                        .help("Path to configuration file (.ovft.toml)")
                                        .required(false),
                                ),
                        ),
                ),
        );

    let matches = app.try_get_matches()?;

    match matches.subcommand() {
        Some(("ovft", sub_matches)) => run_ovft(sub_matches),
        _ => unreachable!(),
    }
}

fn run_ovft(matches: &ArgMatches) -> Result<()> {
    if matches.get_flag("lsp") {
        return lsp::run(matches.get_one::<String>("config").cloned());
    }
    if let Some(("release-notes", sub_matches)) = matches.subcommand() {
        return run_release_notes(sub_matches);
    }
    if let Some(("reqif", sub_matches)) = matches.subcommand() {
        return run_reqif(sub_matches);
    }

    let input_dir = matches.get_one::<String>("input").unwrap();
    let format = matches.get_one::<String>("format").unwrap();
    let verbose_count = matches.get_count("verbose");
    let verbose = verbose_count > 0;
    let check_mode = matches.get_flag("check");
    let config_file = matches.get_one::<String>("config");
    let mermaid = matches
        .get_many::<String>("mermaid")
        .map(|mut v| v.next().cloned());

    let output_file = matches
        .get_one::<String>("output")
        .cloned()
        .unwrap_or_else(|| {
            if format == "text" {
                "-".to_string()
            } else {
                "requirements_report.html".to_string()
            }
        });
    let to_stdout = output_file == "-";

    // Report filters (display level): artifact types and item status.
    let filter = {
        let wanted_types = matches.get_one::<String>("wanted-types").map(|s| {
            s.split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
        });
        let item_status = matches
            .get_one::<String>("status")
            .map(|s| s.parse::<ovft_core::ItemStatus>())
            .transpose()
            .context("Invalid --status value (expected draft, proposed, approved or rejected)")?;
        ovft_core::reporters::ReportFilter {
            wanted_types,
            item_status,
        }
    };

    if verbose {
        eprintln!("🔍 Running OVFT requirements traceability analysis");
        eprintln!("📁 Input directory: {}", input_dir);
        eprintln!("📄 Output file: {}", output_file);
        eprintln!("📋 Format: {}", format);
    }

    // Find Cargo.toml to determine project root
    let current_dir = env::current_dir().context("Failed to get current directory")?;
    let project_root =
        find_cargo_project_root(&current_dir).context("Not in a Cargo project directory")?;

    if verbose {
        eprintln!("🏠 Project root: {}", project_root.display());
    }

    // Load configuration - either from specified file, auto-discover .ovft.toml, or use defaults
    let mut config = if let Some(config_path) = config_file {
        if verbose {
            eprintln!("📋 Loading configuration from: {}", config_path);
        }
        Config::from_file(config_path)
            .with_context(|| format!("Failed to load configuration from {}", config_path))?
    } else {
        if verbose {
            eprintln!("📋 Looking for .ovft.toml configuration file...");
        }
        let loaded_config = Config::load_or_default();
        if Config::find_and_load_config(&current_dir).is_some() && verbose {
            eprintln!("✅ Found and loaded .ovft.toml configuration");
        } else if verbose {
            eprintln!("ℹ️  No .ovft.toml found, using default configuration");
        }
        loaded_config
    };

    // Override configuration with command line arguments
    if input_dir != "." {
        config.spec_dirs = vec![PathBuf::from(input_dir)];
    }

    if !to_stdout {
        if let Some(output_parent) = PathBuf::from(&output_file).parent() {
            config.output_dir = Some(output_parent.to_path_buf());
        }
    }

    config.verbose = verbose;

    // Run the tracer
    let tracer = Tracer::new(config);
    let trace_result = tracer
        .trace()
        .context("Failed to run requirements traceability analysis")?;

    if verbose {
        eprintln!("✅ Analysis complete!");
        eprintln!("📊 Requirements found: {}", trace_result.items.len());
        eprintln!("🔗 Total items: {}", trace_result.total_items);

        if trace_result.defect_count > 0 {
            eprintln!("❌ Defects found: {}", trace_result.defect_count);
            for defect in &trace_result.defects {
                eprintln!("   - {:?}: {}", defect.defect_type, defect.description);
            }
        }

        // Print coverage summary
        for (artifact_type, summary) in &trace_result.coverage_summary {
            eprintln!(
                "📊 {}: {}/{} ({:.1}% coverage)",
                artifact_type, summary.covered, summary.total, summary.percentage
            );
        }
    }

    // Generate report
    if format == "html" {
        let output_path = PathBuf::from(&output_file);
        tracer
            .generate_html_report(&trace_result, &output_path)
            .context("Failed to generate HTML report")?;
        println!("📄 HTML report generated: {}", output_file);
    } else if format == "text" {
        let report = ovft_core::reporters::PlainTextReporter::new(
            ovft_core::reporters::Verbosity::from_count(verbose_count),
            filter.clone(),
        )
        .render(&trace_result);
        if to_stdout {
            print!("{}", report);
        } else {
            std::fs::write(&output_file, &report).context("Failed to write text report")?;
            println!("📄 Text report generated: {}", output_file);
        }
    } else {
        // For JSON format, output the trace result data
        let json_data = serde_json::json!({
            "total_items": trace_result.total_items,
            "defect_count": trace_result.defect_count,
            "defects": trace_result.defects,
            "coverage_summary": trace_result.coverage_summary,
            "is_success": trace_result.is_success,
            "coverage_percentage": trace_result.coverage_percentage()
        });

        let json = serde_json::to_string_pretty(&json_data)
            .context("Failed to serialize result to JSON")?;
        std::fs::write(&output_file, json).context("Failed to write JSON output")?;
        println!("📄 JSON report generated: {}", output_file);
    }

    // Optional Mermaid flowchart of the traceability graph
    if let Some(target) = mermaid {
        let chart = ovft_core::reporters::visuals::mermaid_flowchart(&trace_result, 500);
        match target {
            Some(file) => {
                std::fs::write(&file, &chart).context("Failed to write Mermaid flowchart")?;
                println!("🧜 Mermaid flowchart written to: {}", file);
            }
            None => {
                println!("{}", chart);
            }
        }
    }

    // Check mode: exit with error if issues found. Defects of statuses
    // configured as "ignore" in .ovft.toml ([status.check]) are reported but
    // never fail the check.
    // [impl->dsn~status-check-policy-config~1]
    if check_mode {
        if trace_result.check_defect_count > 0 {
            eprintln!(
                "❌ Found {} defects in requirements traceability ({} fail the configured status check policy)",
                trace_result.defect_count, trace_result.check_defect_count
            );
            std::process::exit(1);
        } else {
            if trace_result.defect_count > 0 {
                println!(
                    "✅ No requirements traceability issues found ({} defect(s) excluded by the status check policy)",
                    trace_result.defect_count
                );
            } else {
                println!("✅ No requirements traceability issues found");
            }
        }
    }

    Ok(())
}

/// Generate release notes from requirements newly covered since a git ref.
/// [impl->req~release-notes-from-requirements~1]
fn run_release_notes(matches: &ArgMatches) -> Result<()> {
    let verbose = matches.get_flag("verbose");

    let current_dir = env::current_dir().context("Failed to get current directory")?;
    let project_root =
        find_cargo_project_root(&current_dir).context("Not in a Cargo project directory")?;

    let config = if let Some(config_path) = matches.get_one::<String>("config") {
        Config::from_file(config_path)
            .with_context(|| format!("Failed to load configuration from {}", config_path))?
    } else {
        Config::find_and_load_config(&current_dir).unwrap_or_default()
    };

    let from_ref = match matches.get_one::<String>("from") {
        Some(git_ref) => git_ref.clone(),
        None => ovft_core::release_notes::latest_tag(&project_root)
            .context("Failed to determine latest git tag; pass --from <ref> explicitly")?,
    };

    if verbose {
        println!("📁 Project root: {}", project_root.display());
        println!("🏷️  Baseline ref: {}", from_ref);
    }

    let baseline = ovft_core::release_notes::trace_at_ref(&config, &project_root, &from_ref)
        .with_context(|| format!("Failed to trace baseline at ref '{}'", from_ref))?;
    let current = Tracer::new(config.clone())
        .trace()
        .context("Failed to run requirements traceability analysis")?;

    let entries = ovft_core::release_notes::newly_covered_items(
        &baseline,
        &current,
        &config.release_note_types,
    );

    if verbose {
        println!("✨ Newly covered requirements: {}", entries.len());
    }

    let markdown = ovft_core::release_notes::render_markdown(&from_ref, &entries);

    if let Some(output_file) = matches.get_one::<String>("output") {
        std::fs::write(output_file, &markdown)
            .with_context(|| format!("Failed to write release notes to {}", output_file))?;
        println!("📄 Release notes written to: {}", output_file);
    } else {
        print!("{}", markdown);
    }

    Ok(())
}

/// Import or export ReqIF documents (dispatch for the nested subcommands).
fn run_reqif(matches: &ArgMatches) -> Result<()> {
    match matches.subcommand() {
        Some(("import", sub_matches)) => run_reqif_import(sub_matches),
        Some(("export", sub_matches)) => run_reqif_export(sub_matches),
        _ => unreachable!(),
    }
}

/// Import a ReqIF XML file and write a markdown specification.
///
/// Accepts plain `.reqif`/`.rif` files as well as `.reqifz`/`.rifz` archives
/// (a ZIP container holding the ReqIF document plus optional attachments).
fn run_reqif_import(matches: &ArgMatches) -> Result<()> {
    let input = matches.get_one::<String>("file").unwrap();
    let input_path = PathBuf::from(input);
    let xml = read_reqif_xml(&input_path)
        .with_context(|| format!("Failed to read ReqIF file {}", input))?;

    let parse_map = |flag: &str, what: &str| -> Result<Vec<(String, String)>> {
        match matches.get_one::<String>(flag) {
            Some(map) => map
                .split(',')
                .map(|pair| {
                    let (from, to) = pair.split_once('=').with_context(|| {
                        format!("Invalid --{} entry '{}', expected format '{}'", flag, pair, what)
                    })?;
                    Ok((from.trim().to_string(), to.trim().to_string()))
                })
                .collect::<Result<_>>(),
            None => Ok(Vec::new()),
        }
    };
    let type_map = parse_map("map", "ReqIF Type=artifact-type")?;
    let relation_map = parse_map("map-relation", "Relation Type=covers|covered-by|ignore")?;

    let items = ovft_core::reqif::import_reqif(&xml, &type_map, &relation_map)
        .with_context(|| format!("Failed to parse ReqIF file {}", input))?;

    let markdown = ovft_core::reqif::render_imported_markdown(input, &items);

    let output_path = match matches.get_one::<String>("out") {
        Some(out) => PathBuf::from(out),
        None => input_path.with_extension("md"),
    };
    std::fs::write(&output_path, &markdown)
        .with_context(|| format!("Failed to write {}", output_path.display()))?;
    println!(
        "📄 Imported {} items from {} to {}",
        items.len(),
        input,
        output_path.display()
    );
    Ok(())
}

/// Export the current project's specification items as ReqIF XML.
fn run_reqif_export(matches: &ArgMatches) -> Result<()> {
    let current_dir = env::current_dir().context("Failed to get current directory")?;

    let config = if let Some(config_path) = matches.get_one::<String>("config") {
        Config::from_file(config_path)
            .with_context(|| format!("Failed to load configuration from {}", config_path))?
    } else {
        Config::find_and_load_config(&current_dir).unwrap_or_default()
    };

    let trace_result = Tracer::new(config)
        .trace()
        .context("Failed to run requirements traceability analysis")?;

    let items: Vec<ovft_core::SpecificationItem> = trace_result
        .items
        .iter()
        .map(|linked| linked.item.clone())
        .collect();

    let xml =
        ovft_core::reqif::export_reqif(&items).context("Failed to export items as ReqIF")?;

    if let Some(output_file) = matches.get_one::<String>("out") {
        std::fs::write(output_file, &xml)
            .with_context(|| format!("Failed to write ReqIF export to {}", output_file))?;
        println!("📄 ReqIF export written to: {}", output_file);
    } else {
        print!("{}", xml);
    }
    Ok(())
}

fn find_cargo_project_root(start_dir: &Path) -> Option<PathBuf> {
    let mut current = start_dir.to_path_buf();

    loop {
        if current.join("Cargo.toml").exists() {
            return Some(current);
        }

        if !current.pop() {
            break;
        }
    }

    None
}

/// Read a ReqIF document from a plain `.reqif`/`.rif` file or a
/// `.reqifz`/`.rifz` ZIP archive. For archives, the first entry ending in
/// `.reqif` or `.rif` is used.
/// [impl->req~reqif-import~2]
fn read_reqif_xml(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)?;
    let is_zip = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("reqifz") || ext.eq_ignore_ascii_case("rifz"))
        || bytes.starts_with(b"PK\x03\x04");
    if !is_zip {
        return String::from_utf8(bytes).context("ReqIF file is not valid UTF-8");
    }
    extract_reqif_from_zip(&bytes).with_context(|| {
        format!(
            "Failed to extract ReqIF document from archive {}",
            path.display()
        )
    })
}

fn extract_reqif_from_zip(bytes: &[u8]) -> Result<String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .context("Not a valid ReqIFz ZIP archive")?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let name = entry.name()?.to_lowercase();
        if entry.is_file() && (name.ends_with(".reqif") || name.ends_with(".rif")) {
            let mut xml = String::new();
            std::io::Read::read_to_string(&mut entry, &mut xml)
                .context("Failed to read ReqIF entry from archive")?;
            return Ok(xml);
        }
    }
    anyhow::bail!("Archive contains no .reqif or .rif document")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn build_reqifz(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default();
            for (name, content) in entries {
                writer.start_file(*name, options).unwrap();
                writer.write_all(content.as_bytes()).unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn extracts_reqif_entry_from_archive() {
        let bytes = build_reqifz(&[
            ("attachments/image.png", "not really png"),
            ("spec.reqif", "<REQ-IF></REQ-IF>"),
        ]);
        assert_eq!(extract_reqif_from_zip(&bytes).unwrap(), "<REQ-IF></REQ-IF>");
    }

    #[test]
    fn rejects_archive_without_reqif_entry() {
        let bytes = build_reqifz(&[("readme.txt", "hello")]);
        let err = extract_reqif_from_zip(&bytes).unwrap_err();
        assert!(err.to_string().contains("no .reqif or .rif document"));
    }
}
