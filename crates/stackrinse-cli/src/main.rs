//! Terminal entry points for the shared storage engine.
use clap::{ArgAction, Args, Parser, Subcommand};
use serde::Serialize;
use stackrinse_core::cleanup::{clean, Method, Outcome, Request};
use stackrinse_core::storage::{measure_developer_storage, verified_developer_locations};
use stackrinse_core::{dry_run_selected, scan, Classification, Cost, Report, ScanOptions};
use std::{
    io::{self, BufWriter, IsTerminal, Write},
    path::PathBuf,
    process::ExitCode,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

#[derive(Parser)]
#[command(
    name = "stackrinse",
    version,
    about = "Clean builds. Keep code.",
    long_about = "Discover generated developer storage and clean it locally. Choose one or more directories to scan. Only clean changes files: it moves items to the Recycle Bin or Trash unless you ask for permanent deletion.",
    after_help = "Examples:\n  stackrinse scan ./projects --min-size 100MB\n  stackrinse inspect ./projects --json\n  stackrinse clean ./projects --dry-run\n  stackrinse clean ./projects --yes\n\nExit codes:\n  0 complete   1 operational error   2 invalid arguments\n  3 scan warnings or incomplete check   4 threshold exceeded\n  5 some items were not cleaned   130 interrupted"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Emit machine-readable JSON on stdout.
    #[arg(long, global = true, conflicts_with = "quiet")]
    json: bool,
    /// Suppress normal output; diagnostics and exit status remain available.
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    quiet: bool,
    /// Show scan progress and warnings on stderr.
    #[arg(short, long, global = true, action = ArgAction::SetTrue)]
    verbose: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Inventory projects and their candidate logical sizes.
    Scan {
        #[command(flatten)]
        scope: Scope,
        /// Minimum candidate size per project (bytes or KB/MB/GB/TB/KiB/MiB/GiB/TiB).
        #[arg(long, value_parser = parse_size, default_value = "0")]
        min_size: u64,
        /// Include a versioned, derived insights section in JSON output.
        #[arg(long, requires = "json")]
        insights: bool,
    },
    /// Check complete project logical observations against a byte limit.
    Check {
        #[command(flatten)]
        scope: Scope,
        #[arg(long, value_parser = parse_size, value_name = "SIZE")]
        above: u64,
    },
    /// Show candidate paths, classification, evidence, and rebuild consequences.
    Inspect(Scope),
    /// List recognized developer caches and toolchains. Measure only selected IDs.
    Storage {
        /// Measure a location from the catalog. May be repeated.
        #[arg(long, value_name = "ID")]
        measure: Vec<String>,
        /// Include derived insights for an explicit location measurement.
        #[arg(long, requires_all = ["json", "measure"])]
        insights: bool,
        /// Directory subtree to leave outside measurement.
        #[arg(long, value_name = "DIRECTORY")]
        exclude: Vec<PathBuf>,
    },
    /// Measure the supported local Docker Engine via its read-only storage API.
    Containers,
    /// Move Safe items to the Recycle Bin or Trash after a confirmation.
    ///
    /// Without a terminal to confirm in, and without --yes, it only previews.
    Clean {
        #[command(flatten)]
        scope: Scope,
        /// Preview the plan and change nothing.
        #[arg(long, conflicts_with = "yes")]
        dry_run: bool,
        /// Clean without asking for confirmation.
        #[arg(short, long)]
        yes: bool,
        /// Also clean Check items (moved to the Recycle Bin or Trash only).
        #[arg(long, conflicts_with = "permanent")]
        include_check: bool,
        /// Delete Safe items permanently instead of using the Recycle Bin or Trash.
        #[arg(long)]
        permanent: bool,
        /// Append a record of each item to this file instead of the default log.
        #[arg(long, value_name = "FILE")]
        log: Option<PathBuf>,
    },
}

#[derive(Args)]
struct Scope {
    /// Explicit directory roots to inspect.
    #[arg(required = true, value_name = "ROOT", num_args = 1..)]
    roots: Vec<PathBuf>,
    /// Directory subtree to skip. May be repeated.
    #[arg(long, value_name = "DIRECTORY")]
    exclude: Vec<PathBuf>,
    /// Project to protect from planning. May be repeated.
    #[arg(long, value_name = "PROJECT")]
    protect: Vec<PathBuf>,
}

fn parse_size(s: &str) -> Result<u64, String> {
    let s = s.trim();
    let i = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let n: u64 = s[..i]
        .parse()
        .map_err(|_| "expected a whole number of bytes or a size such as 100MB")?;
    let unit = s[i..].trim().to_ascii_lowercase();
    let multiplier = match unit.as_str() {
        "" | "b" => 1,
        "kb" => 1000,
        "mb" => 1_000_000,
        "gb" => 1_000_000_000,
        "tb" => 1_000_000_000_000,
        "kib" => 1 << 10,
        "mib" => 1 << 20,
        "gib" => 1 << 30,
        "tib" => 1 << 40,
        _ => return Err("unknown size unit; try MB or MiB".into()),
    };
    n.checked_mul(multiplier)
        .ok_or_else(|| "size exceeds u64".into())
}

fn size(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"] {
        if value < 1024.0 {
            return if unit == "B" {
                format!("{n} B")
            } else {
                format!("{value:.1} {unit}")
            };
        }
        value /= 1024.0;
    }
    unreachable!()
}

// Filesystem-controlled names can contain terminal commands and embedded newlines.
fn terminal_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            output.extend(c.escape_default());
        } else {
            output.push(c);
        }
    }
    output
}

fn json(out: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer_pretty(&mut *out, value)?;
    writeln!(out)
}

fn inventory(out: &mut impl Write, report: &Report, details: bool) -> io::Result<()> {
    writeln!(
        out,
        "Projects: {}   ·   Directories inspected: {}",
        report.projects.len(),
        report.directories
    )?;
    writeln!(
        out,
        "Sizes below are logical candidate bytes. Physical disk use can differ.\n"
    )?;
    let totals = report.totals();
    writeln!(
        out,
        "Inventory: {} logical · {} reviewable · {} protected",
        size(totals.logical_bytes),
        size(totals.reviewable_bytes),
        size(totals.protected_bytes)
    )?;
    for project in &report.projects {
        let path = terminal_text(&project.path.to_string_lossy());
        writeln!(
            out,
            "{:>11}   {}   [{}]{}{}",
            size(project.logical_bytes),
            path,
            project.ecosystems.join(", "),
            if project.candidates.iter().any(|c| !c.size_complete) {
                "   partial size"
            } else {
                ""
            },
            if project.protected {
                "   protected"
            } else {
                ""
            }
        )?;
        if details {
            for c in &project.candidates {
                let classification = tier(c.classification);
                let cost = match c.cost {
                    Cost::Low => "low",
                    Cost::Medium => "medium",
                    Cost::High => "high",
                    Cost::Unknown => "unknown",
                };
                writeln!(
                    out,
                    "    {} · {} · {} · {} · {}",
                    terminal_text(&c.path.to_string_lossy()),
                    if c.size_complete {
                        size(c.logical_bytes)
                    } else {
                        format!("{} observed (partial)", size(c.logical_bytes))
                    },
                    classification,
                    c.ecosystem,
                    c.category
                )?;
                writeln!(out, "      Evidence: {}", terminal_text(&c.reason))?;
                if let Some(evidence) = c
                    .evidence
                    .as_deref()
                    .filter(|_| c.classification == Classification::Protected)
                {
                    writeln!(out, "      Observed markers: {}", terminal_text(evidence))?;
                }
                writeln!(
                    out,
                    "      Rebuild ({} cost): {}",
                    cost,
                    terminal_text(&c.rebuild)
                )?;
            }
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct Preview<P> {
    mode: &'static str,
    cancelled: bool,
    warnings: Vec<String>,
    plan: P,
}

fn resolve_directories(paths: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    paths
        .iter()
        .map(|path| {
            let canonical = path.canonicalize().map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", path.display()))
            })?;
            if !canonical.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{} must be a directory", path.display()),
                ));
            }
            Ok(canonical)
        })
        .collect()
}

fn cancellation_flag() -> io::Result<Arc<AtomicBool>> {
    let cancel = Arc::new(AtomicBool::new(false));
    let interrupt = Arc::clone(&cancel);
    ctrlc::set_handler(move || interrupt.store(true, std::sync::atomic::Ordering::Relaxed))
        .map_err(io::Error::other)?;
    Ok(cancel)
}

fn storage_inventory(
    cli: &Cli,
    ids: &[String],
    exclude: &[PathBuf],
    insights: bool,
) -> io::Result<u8> {
    let locations = verified_developer_locations()?;
    let mut out = BufWriter::new(io::stdout().lock());
    if ids.is_empty() {
        if cli.json {
            json(&mut out, &locations)?;
        } else if !cli.quiet {
            for location in locations {
                writeln!(
                    out,
                    "{} · {} · {} · {}",
                    location.key.id,
                    location.label,
                    location.class.label(),
                    terminal_text(&location.key.path.to_string_lossy())
                )?;
            }
            writeln!(
                out,
                "Select locations with storage --measure ID. Catalog only."
            )?;
        }
        out.flush()?;
        return Ok(0);
    }
    let selected = ids
        .iter()
        .map(|id| {
            locations
                .iter()
                .find(|location| &location.key.id == id)
                .map(|location| location.key.clone())
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Storage ID unavailable. List the catalog first.",
                    )
                })
        })
        .collect::<io::Result<Vec<_>>>()?;
    let options = ScanOptions {
        exclusions: resolve_directories(exclude)?,
        ..ScanOptions::default()
    };
    let cancel = cancellation_flag()?;
    let report = measure_developer_storage(&selected, &options, &cancel, |status| {
        if cli.verbose && io::stderr().is_terminal() {
            eprint!(
                "\rMeasuring · {} directories · {} logical",
                status.directories,
                size(status.logical_bytes)
            );
        }
    })
    .map_err(io::Error::other)?;
    if cli.verbose && io::stderr().is_terminal() {
        eprintln!();
    }
    if cli.json && insights {
        json(
            &mut out,
            &WithInsights {
                report: &report,
                insights: stackrinse_core::insights::shared(&report),
            },
        )?;
    } else if cli.json {
        json(&mut out, &report)?;
    } else if !cli.quiet {
        writeln!(
            out,
            "Developer storage: {} observed logical after link deduplication",
            size(report.unique_logical_bytes)
        )?;
        for row in &report.observations {
            let suffix = if row.covered_by.is_some() {
                " · covered by another selection"
            } else if row.incomplete > 0 {
                " · incomplete"
            } else {
                ""
            };
            writeln!(
                out,
                "{} · {} path logical · {} · {}{}",
                row.location.key.id,
                size(row.logical_bytes),
                row.location.class.label(),
                terminal_text(&row.location.key.path.to_string_lossy()),
                suffix
            )?;
        }
    }
    out.flush()?;
    Ok(if report.cancelled {
        130
    } else if !report.complete {
        3
    } else {
        0
    })
}

#[derive(Serialize)]
struct WithInsights<'a, R, I> {
    #[serde(flatten)]
    report: &'a R,
    insights: I,
}

fn run(cli: Cli) -> io::Result<u8> {
    let scope = match &cli.command {
        Command::Containers => {
            let cancel = cancellation_flag()?;
            let report = match stackrinse_core::containers::measure(&cancel) {
                Ok(report) => report,
                Err(stackrinse_core::containers::ContainerError::Cancelled) => return Ok(130),
                Err(error) => return Err(io::Error::other(error)),
            };
            let mut output = BufWriter::new(io::stdout().lock());
            if cli.json {
                json(&mut output, &report)?;
            } else if !cli.quiet {
                writeln!(output, "Docker · {}", terminal_text(&report.endpoint))?;
                writeln!(
                    output,
                    "Images: {} · Layer storage: {}",
                    report.image_count,
                    report
                        .image_layers_bytes
                        .map_or_else(|| "unreported".into(), size)
                )?;
                writeln!(
                    output,
                    "Containers: {} active, {} stopped, {} other",
                    report.running_count, report.stopped_count, report.other_count
                )?;
                writeln!(
                    output,
                    "Persistent volumes: {} · Build cache records: {}",
                    report.volume_count, report.build_cache_count
                )?;
                writeln!(output, "Use --json for the largest records. The daemon's metrics describe separate categories.")?;
            }
            output.flush()?;
            return Ok(0);
        }
        Command::Storage {
            measure,
            exclude,
            insights,
        } => return storage_inventory(&cli, measure, exclude, *insights),
        Command::Scan { scope, .. }
        | Command::Check { scope, .. }
        | Command::Clean { scope, .. }
        | Command::Inspect(scope) => scope,
    };
    let cancel = cancellation_flag()?;
    let options = ScanOptions {
        exclusions: resolve_directories(&scope.exclude)?,
        protected_projects: resolve_directories(&scope.protect)?,
    };
    let show_progress = cli.verbose && io::stderr().is_terminal();
    let progress_timer = std::sync::Mutex::new(None);
    let mut report = scan(&scope.roots, &options, &cancel, |p| {
        if show_progress {
            let mut timer = progress_timer.lock().expect("progress timer");
            let now = std::time::Instant::now();
            if timer.is_none_or(|prev| now.duration_since(prev) >= Duration::from_millis(200)) {
                eprint!(
                    "\rScanning · {} directories · {} projects",
                    p.directories, p.projects
                );
                *timer = Some(now);
            }
        }
    })
    .map_err(io::Error::other)?;
    if show_progress {
        eprintln!();
    }
    if report.cancelled {
        eprintln!("Scan cancelled. Results are partial.");
    }
    if !report.warnings.is_empty() {
        eprintln!(
            "Scan reported {} warning(s). See --verbose or --json for details.",
            report.warnings.len()
        );
        if cli.verbose {
            for warning in &report.warnings {
                eprintln!("  {}", terminal_text(warning));
            }
        }
    }
    if let Command::Check { above, .. } = cli.command {
        use stackrinse_core::monitoring::{threshold, ThresholdStatus::*};
        let observed = report.totals().logical_bytes;
        let status = threshold(
            report.inventory_complete(),
            report.cancelled,
            observed,
            above,
        );
        let mut output = BufWriter::new(io::stdout().lock());
        if cli.json {
            json(
                &mut output,
                &serde_json::json!({
                    "format_version": 1,
                    "status": status,
                    "observed_logical_bytes": observed,
                    "limit_logical_bytes": above,
                    "warnings": report.warnings.len(),
                }),
            )?;
        } else if !cli.quiet {
            let conclusion = match status {
                WithinLimit => "within limit",
                Exceeded => "threshold exceeded",
                Incomplete => "incomplete observation",
                Cancelled => "cancelled",
            };
            writeln!(
                output,
                "{} logical · limit {} · {conclusion}",
                size(observed),
                size(above)
            )?;
        }
        output.flush()?;
        return Ok(match status {
            WithinLimit => 0,
            Exceeded => 4,
            Incomplete => 3,
            Cancelled => 130,
        });
    }
    let status = if report.cancelled {
        130
    } else if !report.warnings.is_empty() {
        3
    } else {
        0
    };
    if let Command::Clean {
        dry_run: preview,
        yes,
        include_check,
        permanent,
        log,
        ..
    } = &cli.command
    {
        let selected = |_: &_, c: &stackrinse_core::Candidate| match c.classification {
            Classification::Rebuildable => true,
            Classification::ReviewRequired => *include_check,
            Classification::Protected => false,
        };
        let plan = dry_run_selected(&report, selected);
        let method = if *permanent {
            Method::Permanent
        } else {
            Method::Trash
        };
        let apply = !*preview
            && !report.cancelled
            && !plan.candidates().is_empty()
            && (*yes || confirm(&cli, plan.candidates().len(), plan.logical_bytes(), method)?);
        if apply {
            let log = log.clone().or_else(default_log);
            let outcomes = clean(
                &Request {
                    candidates: plan.candidates(),
                    method,
                    include_check: *include_check,
                    options: &options,
                    log: log.as_deref(),
                },
                &cancel,
                |outcome| {
                    if cli.verbose {
                        eprintln!("{}", outcome_line(outcome));
                    }
                },
            );
            let failed = outcomes.iter().filter(|o| !o.done()).count();
            if !cli.quiet {
                let mut out = BufWriter::new(io::stdout().lock());
                summary(&mut out, &cli, &outcomes, method, log.as_deref())?;
                out.flush()?;
            }
            return Ok(if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                130
            } else if failed > 0 {
                5
            } else {
                status
            });
        }
        if cli.quiet {
            return Ok(status);
        }
        let mut out = BufWriter::new(io::stdout().lock());
        if cli.json {
            json(
                &mut out,
                &Preview {
                    mode: "dry_run",
                    cancelled: report.cancelled,
                    warnings: report.warnings,
                    plan,
                },
            )?;
        } else {
            writeln!(
                out,
                "Dry run · {} items · {} logical\nNo files changed.{}",
                plan.candidates().len(),
                size(plan.logical_bytes()),
                if *preview || plan.candidates().is_empty() {
                    ""
                } else {
                    " Add --yes to clean."
                }
            )?;
            for c in plan.candidates() {
                writeln!(
                    out,
                    "{:>11}   {:<5}   {}",
                    size(c.logical_bytes),
                    tier(c.classification),
                    terminal_text(&c.path.to_string_lossy())
                )?;
            }
        }
        out.flush()?;
        return Ok(status);
    }
    if cli.quiet {
        return Ok(status);
    }
    let mut out = BufWriter::new(io::stdout().lock());
    if let Command::Scan { min_size, .. } = cli.command {
        report.projects.retain(|p| p.logical_bytes >= min_size);
    }
    report.projects.sort_by(|a, b| {
        b.logical_bytes
            .cmp(&a.logical_bytes)
            .then_with(|| a.path.cmp(&b.path))
    });
    if matches!(cli.command, Command::Scan { insights: true, .. }) {
        json(
            &mut out,
            &WithInsights {
                report: &report,
                insights: stackrinse_core::insights::projects(&report),
            },
        )?;
    } else if cli.json {
        json(&mut out, &report)?;
    } else {
        inventory(
            &mut out,
            &report,
            matches!(cli.command, Command::Inspect(_)),
        )?;
    }
    out.flush()?;
    Ok(status)
}

fn tier(classification: Classification) -> &'static str {
    match classification {
        Classification::Rebuildable => "Safe",
        Classification::ReviewRequired => "Check",
        Classification::Protected => "Kept",
    }
}

fn confirm(cli: &Cli, items: usize, bytes: u64, method: Method) -> io::Result<bool> {
    if cli.json || !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Ok(false);
    }
    let action = match method {
        Method::Trash if cfg!(windows) => "Move to the Recycle Bin",
        Method::Trash => "Move to the Trash",
        Method::Permanent => "Permanently delete",
    };
    eprint!("{action}: {items} items, {}? [y/N] ", size(bytes));
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes" | "Yes"))
}

/// Where each cleanup attempt is recorded unless --log names a file.
fn default_log() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
            })
    };
    let dir = if cfg!(any(windows, target_os = "macos")) {
        "StackRinse"
    } else {
        "stackrinse"
    };
    base.map(|base| base.join(dir).join("cleanup-log.jsonl"))
}

fn outcome_line(outcome: &Outcome) -> String {
    let path = terminal_text(&outcome.path.to_string_lossy());
    match &outcome.error {
        None => format!("{:>11}   cleaned   {path}", size(outcome.logical_bytes)),
        Some(error) => format!(
            "{:>11}   kept      {path}: {}",
            size(outcome.logical_bytes),
            terminal_text(error)
        ),
    }
}

fn summary(
    out: &mut impl Write,
    cli: &Cli,
    outcomes: &[Outcome],
    method: Method,
    log: Option<&std::path::Path>,
) -> io::Result<()> {
    let cleaned: u64 = outcomes
        .iter()
        .filter(|o| o.done())
        .map(|o| o.logical_bytes)
        .sum();
    let done = outcomes.iter().filter(|o| o.done()).count();
    if cli.json {
        #[derive(Serialize)]
        struct Cleaned<'a> {
            mode: &'static str,
            method: Method,
            cleaned_items: usize,
            cleaned_logical_bytes: u64,
            log: Option<&'a std::path::Path>,
            outcomes: &'a [Outcome],
        }
        return json(
            out,
            &Cleaned {
                mode: "clean",
                method,
                cleaned_items: done,
                cleaned_logical_bytes: cleaned,
                log,
                outcomes,
            },
        );
    }
    let place = match method {
        Method::Trash if cfg!(windows) => "moved to the Recycle Bin",
        Method::Trash => "moved to the Trash",
        Method::Permanent => "deleted permanently",
    };
    writeln!(
        out,
        "{done} of {} items {place} · {}",
        outcomes.len(),
        size(cleaned)
    )?;
    for outcome in outcomes.iter().filter(|o| !o.done()) {
        writeln!(out, "{}", outcome_line(outcome))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => ExitCode::from(code),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("stackrinse: {}", terminal_text(&e.to_string()));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_support_decimal_and_binary_units_without_overflow() {
        assert_eq!(parse_size("100MB").unwrap(), 100_000_000);
        assert_eq!(parse_size("2 MiB").unwrap(), 2_097_152);
        assert_eq!(size(2048), "2.0 KiB");
        for invalid in ["-1", "", "1.5GB", "1PB", "18446744073709551615TiB"] {
            assert!(parse_size(invalid).is_err());
        }
    }

    #[test]
    fn terminal_paths_cannot_inject_escape_sequences() {
        assert!(!terminal_text("before\x1b[2J\nafter").contains(['\n', '\x1b']));
        assert_eq!(terminal_text("/tmp/日本語"), "/tmp/日本語");
    }
}
