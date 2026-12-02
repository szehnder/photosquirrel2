//! Project automation: `cargo xtask <command>`. See AGENTS.md.

mod bench;
mod doctor;
mod layering;
mod macos_signing;
mod package;
mod release_stats;
mod rollout;
mod screenshot;
mod spec_coverage;
mod telemetry_report;
mod timing;
mod tokens;
mod update_manifest;

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "xtask", about = "PhotoSquirrel project automation")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(clap::Args)]
struct UpdateManifestArgs {
    #[command(subcommand)]
    sub: Option<ManifestCmd>,
    /// The folder holding the eight packages; the manifest is written there.
    #[arg(long, required = true)]
    packages: Option<PathBuf>,
    /// The release tag, `v<workspace version>`.
    #[arg(long, required = true)]
    tag: Option<String>,
    /// Write the manifest's exact text to this file, to be signed by `packaging/sign-update-manifest.sh`.
    #[arg(long, value_name = "FILE")]
    unsigned_out: Option<PathBuf>,
    /// Local trials: write an envelope signed with a throwaway key, and its public key to this file.
    #[arg(long, value_name = "FILE")]
    throwaway_key: Option<PathBuf>,
    /// Check the manifest against these public key files (repeatable).
    #[arg(long = "check", value_name = "PUBKEY")]
    check: Vec<PathBuf>,
}

#[derive(Subcommand)]
enum ManifestCmd {
    /// Re-sign a published manifest with a changed rollout: verify it first, change only `rollout`, `revision` and
    /// `withdrawn`, and write the new manifest text for `packaging/sign-update-manifest.sh` (ADR-0131).
    Resign {
        /// The published `update-manifest.json` envelope.
        #[arg(long, value_name = "FILE")]
        input: PathBuf,
        #[arg(long, value_enum)]
        action: rollout::Action,
        /// Where to write the new manifest text.
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
        /// For `withdraw`: the version to withdraw (the input is the fallback's manifest).
        #[arg(long, value_name = "VERSION")]
        withdraw: Option<String>,
        /// For `promote` and `resume`: the schedule, `<hours>:<percent>,...` (default: the manifest's own).
        #[arg(long, value_name = "STEPS")]
        steps: Option<String>,
        /// When the re-signing happens, RFC 3339 `...Z` (default: now).
        #[arg(long, value_name = "TIME")]
        now: Option<String>,
    },
}

#[derive(Subcommand)]
enum Cmd {
    /// Everything CI runs: fmt, clippy, layering, tokens, tests, the timing pass, openspec validate.
    Ci {
        /// Skip `cargo test` (useful for quick pre-commit checks).
        #[arg(long)]
        no_test: bool,
    },
    /// Check this machine has what building and running PhotoSquirrel needs, and how to fix what is missing.
    Doctor,
    /// Build release installers for this OS into target/packages (ADR-0030; needs cargo-packager).
    Package {
        /// Build the Linux packages inside packaging/linux/Dockerfile (portable to glibc 2.35+).
        #[arg(long)]
        docker: bool,
        /// macOS: one universal (arm64 + x86_64) build.
        #[arg(long)]
        universal: bool,
        /// Refuse to build unless this release tag equals `v<workspace version>`.
        #[arg(long)]
        tag: Option<String>,
    },
    /// The timing pass: the UI tests that assert wall-clock budgets, alone and one at a time (ADR-0075).
    Timing {
        /// Run the pass this many times (stops at the first failure).
        #[arg(long, default_value_t = 1)]
        runs: u32,
    },
    /// Check the signed, notarized and stapled macOS app and DMG, and rebuild the macOS archive from the signed app
    /// (ADR-0128; the release workflow's `verify-macos` job).
    MacosSigned {
        /// The folder `packaging/macos/sign.sh` wrote (PhotoSquirrel.app.zip and the DMG).
        #[arg(long)]
        signed: PathBuf,
        /// The unsigned app (`ditto` zip) the package job built.
        #[arg(long)]
        unsigned_app: PathBuf,
        /// The Team ID the signature must carry (the repository variable APPLE_TEAM_ID).
        #[arg(long)]
        team_id: String,
        /// The folder to write the signed macOS packages and their checksums to.
        #[arg(long)]
        out: PathBuf,
    },
    /// Write a release's update manifest text (signed by `packaging/sign-update-manifest.sh`), and/or check a signed
    /// one against public keys (ADR-0125, ADR-0132); `resign` changes the rollout of a published one (ADR-0131).
    #[command(args_conflicts_with_subcommands = true)]
    UpdateManifest(UpdateManifestArgs),
    /// Print a release's rollout: revision, schedule, percentage in force and GitHub's public download counts
    /// (ADR-0131). Uses nothing from installations.
    RolloutStatus {
        /// The release tag (`v0.6.1`); the latest release when left out.
        #[arg(long)]
        tag: Option<String>,
        /// Read this recorded `gh api` release description instead of asking GitHub (tests, offline).
        #[arg(long, value_name = "FILE", requires = "manifest")]
        release_json: Option<PathBuf>,
        /// Read this manifest envelope instead of downloading it.
        #[arg(long, value_name = "FILE")]
        manifest: Option<PathBuf>,
        /// The time to evaluate the schedule at, RFC 3339 `...Z` (default: now).
        #[arg(long, value_name = "TIME")]
        now: Option<String>,
    },
    /// Adoption from GitHub's public release data: append one dated row per asset to a CSV (`--out`), or print
    /// totals from it (`--summary`). Needs nothing from any installation (spec `telemetry`, stage 0).
    ReleaseStats {
        /// The report file (created with its limits header when new; written atomically).
        #[arg(long, value_name = "CSV")]
        out: PathBuf,
        /// Print per-release totals from the file instead of reading GitHub.
        #[arg(long)]
        summary: bool,
        /// Read this recorded GitHub `releases` answer instead of asking GitHub (tests, offline).
        #[arg(long, value_name = "FILE")]
        releases_json: Option<PathBuf>,
        /// The date to record, `YYYY-MM-DD` (default: today, UTC).
        #[arg(long)]
        date: Option<String>,
    },
    /// The telemetry collector's daily counts as a CSV, through Cloudflare's API (token from the environment).
    TelemetryReport {
        #[arg(long, value_name = "CSV")]
        out: PathBuf,
        /// Read this recorded API answer instead of asking Cloudflare (tests, offline).
        #[arg(long, value_name = "FILE")]
        answer_json: Option<PathBuf>,
    },
    /// Build the `dist-symbols` profile and keep the debug information per version and platform (ADR-0138).
    Symbols {
        #[arg(long, default_value = "target/symbols")]
        out: PathBuf,
    },
    /// Resolve a crash report's stack offsets with the symbol file of the same build (ADR-0138).
    Symbolicate {
        report: PathBuf,
        #[arg(long)]
        symbols: PathBuf,
    },
    /// Fetch and check the AppImage runtime's pinned source archives into a folder (the release attaches them).
    RuntimeSources {
        /// The folder to write them to.
        #[arg(long)]
        out: PathBuf,
    },
    /// Check crate layering rules (ADR-0003).
    Layering,
    /// Check UI code uses design tokens instead of raw colours/sizes (ADR-0028).
    Tokens,
    /// Report OpenSpec scenarios without a matching `scenario_<capability>_<slug>` test (ADR-0025).
    SpecCoverage {
        /// Fail if any scenario in an archived (main) spec is unmapped.
        #[arg(long)]
        enforce: bool,
    },
    /// Performance budgets (ADR-0026).
    Bench {
        /// List the budgets defined in perf-budgets.toml.
        #[arg(long)]
        list: bool,
        /// Measure and compare with perf-budgets.toml (absolute) and perf-baseline.json (relative).
        #[arg(long)]
        check: bool,
        /// CI mode: relative regressions only, no app (window) measurements.
        #[arg(long)]
        ci: bool,
        /// Merge the measurements into the baseline (after a passing check, when combined with --check).
        #[arg(long)]
        update_baseline: bool,
        /// Baseline file to compare with and update (default: perf-baseline.json).
        #[arg(long, value_name = "FILE")]
        baseline: Option<PathBuf>,
        /// Only these budgets (repeatable).
        #[arg(long = "only", value_name = "BUDGET")]
        only: Vec<String>,
        /// Measure every selected budget N times and keep the best run.
        #[arg(long, value_name = "N", default_value_t = 1)]
        best_of: usize,
    },
    /// Launch the release app on a fresh data dir and capture its window to a PNG.
    Screenshot {
        /// Seconds to wait before capturing.
        #[arg(long, default_value_t = 3.0)]
        delay: f32,
        /// Output file (default: <target dir>/screenshots/photosquirrel-<time>.png).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Use the normal data directory instead of a fresh one.
        #[arg(long)]
        keep_data: bool,
        /// Capture every surface in both themes into <target dir>/screenshots/gallery/index.html.
        #[arg(long)]
        all_surfaces: bool,
        /// Arguments for the app, after `--`.
        #[arg(last = true)]
        args: Vec<String>,
    },
}

fn main() -> Result<()> {
    let root = workspace_root();
    std::env::set_current_dir(&root)?;
    match Cli::parse().command {
        Cmd::Ci { no_test } => ci(&root, no_test),
        Cmd::Doctor => doctor::run(),
        Cmd::Package {
            docker,
            universal,
            tag,
        } => package::run(
            &root,
            package::Options {
                docker,
                universal,
                tag,
            },
        ),
        Cmd::Timing { runs } => timing::run(&root, runs),
        Cmd::RuntimeSources { out } => package::runtime_sources(&root, &out),
        Cmd::UpdateManifest(UpdateManifestArgs {
            sub:
                Some(ManifestCmd::Resign {
                    input,
                    action,
                    out,
                    withdraw,
                    steps,
                    now,
                }),
            ..
        }) => update_manifest::resign(
            &root,
            &input,
            &out,
            &rollout::ResignOptions {
                action,
                now: now.unwrap_or_else(update_manifest::now_rfc3339),
                steps: steps.as_deref().map(rollout::parse_steps).transpose()?,
                tag_steps: None,
                withdraw,
            },
        ),
        Cmd::UpdateManifest(UpdateManifestArgs {
            sub: None,
            packages,
            tag,
            unsigned_out,
            throwaway_key,
            check,
        }) => update_manifest::run(
            &root,
            &packages.context("--packages is required")?,
            &tag.context("--tag is required")?,
            unsigned_out.as_deref(),
            throwaway_key.as_deref(),
            &check,
        ),
        Cmd::RolloutStatus {
            tag,
            release_json,
            manifest,
            now,
        } => rollout::status(
            &root,
            tag.as_deref(),
            release_json.as_deref(),
            manifest.as_deref(),
            now.as_deref(),
        ),
        Cmd::MacosSigned {
            signed,
            unsigned_app,
            team_id,
            out,
        } => macos_signing::run(&root, &signed, &unsigned_app, &team_id, &out),
        Cmd::ReleaseStats {
            out,
            summary,
            releases_json,
            date,
        } => release_stats::run(&out, summary, releases_json.as_deref(), date.as_deref()),
        Cmd::TelemetryReport { out, answer_json } => {
            telemetry_report::run(&out, answer_json.as_deref())
        }
        Cmd::Symbols { out } => telemetry_report::symbols(&root, &out),
        Cmd::Symbolicate { report, symbols } => telemetry_report::symbolicate(&report, &symbols),
        Cmd::Layering => layering::check(&root),
        Cmd::Tokens => tokens::check(&root),
        Cmd::SpecCoverage { enforce } => spec_coverage::run(&root, enforce),
        Cmd::Bench {
            list,
            check,
            ci,
            update_baseline,
            baseline,
            only,
            best_of,
        } => bench::run(
            &root,
            bench::Options {
                list,
                check,
                ci,
                update_baseline,
                only,
                baseline,
                best_of,
            },
        ),
        Cmd::Screenshot {
            delay,
            out,
            keep_data,
            all_surfaces,
            args,
        } => screenshot::run(
            &root,
            screenshot::Options {
                delay,
                out,
                keep_data,
                all_surfaces,
                app_args: args,
            },
        ),
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace root")
        .to_path_buf()
}

/// Where cargo puts build output: `CARGO_TARGET_DIR` when set (relative to the workspace root), else `target/`.
pub(crate) fn target_dir(root: &Path) -> PathBuf {
    resolve_target_dir(root, std::env::var_os("CARGO_TARGET_DIR"))
}

fn resolve_target_dir(root: &Path, env: Option<std::ffi::OsString>) -> PathBuf {
    env.filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .map(|p| if p.is_absolute() { p } else { root.join(p) })
        .unwrap_or_else(|| root.join("target"))
}

/// `<target dir>/tmp`, created if missing. Tests and tools run by xtask put temp data there instead of `/tmp`,
/// which is a small RAM-backed tmpfs on the reference machine (AGENTS.md "Machine resources").
pub(crate) fn temp_dir(root: &Path) -> Result<PathBuf> {
    let dir = target_dir(root).join("tmp");
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

/// A `cargo` command whose children write temp data under [`temp_dir`] (TMPDIR, TMP and TEMP).
pub(crate) fn cargo(root: &Path) -> Result<Command> {
    let tmp = temp_dir(root)?;
    let mut cmd = Command::new("cargo");
    cmd.env("TMPDIR", &tmp).env("TMP", &tmp).env("TEMP", &tmp);
    Ok(cmd)
}

pub(crate) fn run(step: &str, cmd: &mut Command) -> Result<()> {
    eprintln!("\n==> {step}");
    let status = cmd
        .status()
        .with_context(|| format!("failed to spawn: {step}"))?;
    if !status.success() {
        bail!("step failed: {step}");
    }
    Ok(())
}

fn ci(root: &Path, no_test: bool) -> Result<()> {
    run(
        "cargo fmt --check",
        Command::new("cargo").args(["fmt", "--all", "--check"]),
    )?;
    run(
        "cargo clippy",
        cargo(root)?.args([
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]),
    )?;
    eprintln!("\n==> layering");
    layering::check(root)?;
    eprintln!("\n==> design tokens");
    tokens::check(root)?;
    if !no_test {
        run(
            "cargo test",
            cargo(root)?.args(["test", "--workspace", "--no-fail-fast"]),
        )?;
        // The wall-clock budget tests, skipped above (`#[ignore = "timing"]`), alone and one at a time.
        timing::run(root, 1)?;
    }
    if which("openspec") {
        run(
            "openspec validate",
            Command::new("openspec").args(["validate", "--all", "--strict", "--no-interactive"]),
        )?;
    } else {
        eprintln!(
            "\n==> openspec validate: skipped (openspec CLI not on PATH; `npm i -g @fission-ai/openspec`)"
        );
    }
    // Archived specs must be fully covered; in-flight changes are reported only.
    eprintln!("\n==> spec coverage (enforced for archived specs)");
    spec_coverage::run(root, true)?;
    eprintln!("\nCI passed.");
    Ok(())
}

fn which(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p.join(bin).is_file()))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_dir_follows_cargo_target_dir() {
        let root = Path::new("/ws");
        assert_eq!(resolve_target_dir(root, None), Path::new("/ws/target"));
        assert_eq!(
            resolve_target_dir(root, Some("".into())),
            Path::new("/ws/target")
        );
        assert_eq!(
            resolve_target_dir(root, Some("t2".into())),
            Path::new("/ws/t2")
        );
        assert_eq!(
            resolve_target_dir(root, Some("/abs/t".into())),
            Path::new("/abs/t")
        );
    }
}
