//! `cargo xtask telemetry-report`: the collector's daily counts as a CSV, read through Cloudflare's API with an
//! owner token from the environment (never from a file in the repository). Spec `telemetry` "Collector keeps counts
//! only"; design D7. Also `symbols` and `symbolicate` for crash reports (ADR-0138).

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// The columns of the collector's `counts` table, in the report's order.
pub const COLUMNS: [&str; 12] = [
    "day",
    "name",
    "app",
    "os_family",
    "os_distribution",
    "os_version",
    "arch",
    "kind",
    "a",
    "b",
    "c",
    "n",
];

/// The CSV text of a D1 query answer (`{"result":[{"results":[{...}]}],"success":true}`).
pub fn csv_from(answer: &Value) -> Result<String> {
    if answer["success"] == Value::Bool(false) {
        bail!("Cloudflare answered with an error: {}", answer["errors"]);
    }
    let rows = answer["result"][0]["results"]
        .as_array()
        .context("the answer has no result rows")?;
    let mut out = COLUMNS.join(",");
    out.push('\n');
    for row in rows {
        let cells: Vec<String> = COLUMNS
            .iter()
            .map(|c| match &row[*c] {
                Value::String(s) => escape(s),
                Value::Null => String::new(),
                other => other.to_string(),
            })
            .collect();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    Ok(out)
}

fn escape(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

fn env(name: &str) -> Result<String> {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .with_context(|| {
            format!("{name} is not set (the owner's Cloudflare token comes from the environment)")
        })
}

/// `cargo xtask telemetry-report --out <csv>`.
pub fn run(out: &Path, answer_json: Option<&Path>) -> Result<()> {
    let answer: Value = match answer_json {
        Some(p) => serde_json::from_str(&std::fs::read_to_string(p)?)?,
        None => {
            let (token, account, db) = (
                env("CLOUDFLARE_API_TOKEN")?,
                env("CLOUDFLARE_ACCOUNT_ID")?,
                env("CLOUDFLARE_D1_DATABASE_ID")?,
            );
            let url = format!(
                "https://api.cloudflare.com/client/v4/accounts/{account}/d1/database/{db}/query"
            );
            let sql = format!(
                "select {} from counts order by day, name",
                COLUMNS.join(", ")
            );
            let mut resp = ureq::post(&url)
                .header("Authorization", format!("Bearer {token}"))
                .send_json(serde_json::json!({ "sql": sql }))
                .context("asking Cloudflare for the counts")?;
            serde_json::from_str(&resp.body_mut().read_to_string()?)?
        }
    };
    let csv = csv_from(&answer)?;
    std::fs::write(out, &csv).with_context(|| format!("writing {}", out.display()))?;
    println!(
        "telemetry-report: {} rows written to {}",
        csv.lines().count() - 1,
        out.display()
    );
    Ok(())
}

/// `cargo xtask symbolicate <report.json> --symbols <file>`: resolve a crash report's offsets on this machine.
pub fn symbolicate(report: &Path, symbols: &Path) -> Result<()> {
    let text =
        std::fs::read_to_string(report).with_context(|| format!("reading {}", report.display()))?;
    let parsed = ps_telemetry::schema::parse_crash(&text).map_err(|e| anyhow::anyhow!("{e}"))?;
    println!(
        "PhotoSquirrel {} on {} ({}), thread {}, at {}",
        parsed.app.as_str(),
        parsed.os.family.id(),
        parsed.arch.id(),
        parsed.thread.id(),
        parsed
            .location
            .as_ref()
            .map_or("an unknown place", |l| l.as_str())
    );
    for line in ps_telemetry::symbolicate::symbolicate(&parsed, symbols)
        .map_err(|e| anyhow::anyhow!("{e}"))?
    {
        println!("{line}");
    }
    Ok(())
}

/// `cargo xtask symbols --out <dir>`: build the `dist-symbols` profile (the `dist` settings with line tables, not
/// stripped) and keep the debug information of the desktop app per version and platform. Packages are built as
/// before and stay stripped; this build is only for resolving crash reports.
pub fn symbols(root: &Path, out: &Path) -> Result<()> {
    let status = std::process::Command::new("cargo")
        .args([
            "build",
            "--profile",
            "dist-symbols",
            "-p",
            "photosquirrel",
            "--locked",
        ])
        .env("PHOTOSQUIRREL_RELEASE_BUILD", "1")
        .current_dir(root)
        .status()
        .context("running cargo")?;
    if !status.success() {
        bail!("the dist-symbols build failed");
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| root.join("target"), std::path::PathBuf::from);
    let exe = if cfg!(windows) {
        "photosquirrel.exe"
    } else {
        "photosquirrel"
    };
    let built = target.join("dist-symbols").join(exe);
    let version = env!("CARGO_PKG_VERSION");
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let dir = out.join(version).join(&platform);
    std::fs::create_dir_all(&dir)?;
    let kept = dir.join(if cfg!(windows) {
        "photosquirrel.symbols.exe"
    } else {
        "photosquirrel.symbols"
    });
    if cfg!(target_os = "linux") {
        // Only the debug information and the symbol table stay; the code does not.
        let ok = std::process::Command::new("objcopy")
            .arg("--only-keep-debug")
            .arg(&built)
            .arg(&kept)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            bail!("objcopy --only-keep-debug failed (install binutils)");
        }
    } else {
        std::fs::copy(&built, &kept)?;
    }
    println!(
        "symbols kept in {} (keep them with the release records; they are never packaged)",
        kept.display()
    );
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_recorded_answer_becomes_a_csv() {
        let answer: Value = serde_json::from_str(
            r#"{"success":true,"result":[{"results":[
              {"day":"2027-03-02","name":"active_day","app":"0.5.1","os_family":"linux","os_distribution":"ubuntu",
               "os_version":"24.04","arch":"x86_64","kind":"appimage","a":"automatic","b":"","c":"","n":3},
              {"day":"2027-03-02","name":"update_install","app":"0.5.2","os_family":"macos","os_distribution":"",
               "os_version":"15.1","arch":"aarch64","kind":"mac_app","a":"ok","b":"","c":"0.5.1>0.5.2","n":1}]}]}"#,
        )
        .unwrap();
        let csv = csv_from(&answer).unwrap();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines[0], COLUMNS.join(","));
        assert_eq!(
            lines[1],
            "2027-03-02,active_day,0.5.1,linux,ubuntu,24.04,x86_64,appimage,automatic,,,3"
        );
        assert!(lines[2].ends_with("ok,,0.5.1>0.5.2,1"));
        let failed: Value =
            serde_json::from_str(r#"{"success":false,"errors":[{"code":1}]}"#).unwrap();
        assert!(csv_from(&failed).is_err());
    }
}
