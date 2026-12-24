//! `cli` scenarios (change `headless-cli`) plus the CLI scenarios of `export`, `completion-report` and
//! `ai-queue`: every test drives the built binary.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::Value;

fn cli(data: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_photosquirrel-cli"));
    c.env("PHOTOSQUIRREL_DATA_DIR", data)
        .env_remove("PHOTOSQUIRREL_CONFIG_DIR")
        .stdin(Stdio::null());
    c
}

fn run(data: &Path, args: &[&str]) -> Output {
    cli(data).args(args).output().expect("run cli")
}

fn ok(data: &Path, args: &[&str]) -> Output {
    let o = run(data, args);
    assert!(
        o.status.success(),
        "{args:?} exited {:?}\nstdout: {}\nstderr: {}",
        o.status.code(),
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    o
}

fn json(o: &Output) -> Value {
    let s = String::from_utf8_lossy(&o.stdout);
    let v: Value = serde_json::from_str(s.trim()).unwrap_or_else(|e| panic!("{e}: {s}"));
    assert_eq!(v["schema_version"], 1, "{s}");
    v
}

/// The small corpus (seed 42), generated once per test binary.
fn corpus() -> &'static Path {
    static C: OnceLock<PathBuf> = OnceLock::new();
    C.get_or_init(|| {
        ps_fixtures::shared_corpus(
            Path::new(env!("CARGO_TARGET_TMPDIR")),
            "cli-corpus-small-42",
            42,
            ps_fixtures::Preset::Small,
        )
        .canonicalize()
        .unwrap()
    })
}

/// A data folder with the small corpus's three drives added and scanned.
fn scanned() -> tempfile::TempDir {
    let data = tempfile::tempdir().unwrap();
    for d in ["drive-a", "drive-b", "drive-c"] {
        ok(
            data.path(),
            &["sources", "add", corpus().join(d).to_str().unwrap()],
        );
    }
    ok(data.path(), &["scan"]);
    data
}

#[test]
fn scenario_cli_usage_error_exits_2() {
    let data = tempfile::tempdir().unwrap();
    let o = run(data.path(), &["sources", "list", "--no-such-flag"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("--no-such-flag"));
    assert!(o.stdout.is_empty());
}

#[test]
fn scenario_cli_failure_exits_1() {
    let data = tempfile::tempdir().unwrap();
    let o = run(data.path(), &["scan", "--source", "999"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("unknown source 999"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn scenario_cli_data_dir_override() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let o = cli(data.path())
        .env("HOME", home.path())
        .env("XDG_DATA_HOME", home.path().join("share"))
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .args([
            "--json",
            "sources",
            "add",
            corpus().join("drive-a").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(data.path().join("catalog.db").is_file());
    let leftovers: Vec<_> = std::fs::read_dir(home.path()).unwrap().collect();
    assert!(
        leftovers.is_empty(),
        "default folders untouched: {leftovers:?}"
    );
    // The flag wins over the environment.
    let other = tempfile::tempdir().unwrap();
    let o = ok(
        data.path(),
        &[
            "--data-dir",
            other.path().to_str().unwrap(),
            "--json",
            "sources",
            "list",
        ],
    );
    assert_eq!(json(&o)["data"].as_array().unwrap().len(), 0);
}

/// `sources list --json` shows whether the source's filesystem keeps file ids (ADR-0112): recorded when the source is
/// added, read back from its device hint.
/// ADR-0139: the label and the last-seen time are in the list, and another drive at the root is said.
#[test]
fn sources_list_json_reports_label_and_last_seen() {
    let data = tempfile::tempdir().unwrap();
    ok(
        data.path(),
        &["sources", "add", corpus().join("drive-a").to_str().unwrap()],
    );
    let list = json(&ok(data.path(), &["--json", "sources", "list"]));
    let s = &list["data"][0];
    assert!(s["last_seen_ms"].as_i64().is_some_and(|t| t > 0), "{list}");
    assert!(
        s["volume_label"].is_string() || s["volume_label"].is_null(),
        "{list}"
    );
    assert_eq!(s["other_volume"], Value::Bool(false), "{list}");
    let had_uuid = s["volume_uuid"].is_string();
    // A drive with a label that needs encoding, last seen long ago, and another volume recorded.
    let c = rusqlite::Connection::open(data.path().join("catalog.db")).unwrap();
    c.execute(
        "UPDATE source SET volume_uuid = 'another-drive',
                device_hint = 'class=rotational;fs=exfat;dev=/dev/disk4s1;label=A%3BB;ids=unstable;seen=1234'",
        [],
    )
    .unwrap();
    drop(c);
    let list = json(&ok(data.path(), &["--json", "sources", "list"]));
    let s = &list["data"][0];
    assert_eq!(s["volume_label"], "A;B", "{list}");
    assert_eq!(
        s["last_seen_ms"], 1234,
        "an observer's look records nothing: {list}"
    );
    assert_eq!(s["stable_file_ids"], Value::Bool(false), "{list}");
    // Where the platform identifies the volume, the folder at the root is on another one.
    if had_uuid {
        assert_eq!(s["status"], "offline", "{list}");
        assert_eq!(s["other_volume"], Value::Bool(true), "{list}");
        let text = String::from_utf8(ok(data.path(), &["sources", "list"]).stdout).unwrap();
        assert!(text.contains("another drive is mounted at"), "{text}");
        assert!(text.contains("sources relink 1"), "{text}");
    }
}

/// ADR-0143: `sources summary` answers per source from the catalog, as text and as JSON, also while the drives are
/// not connected; folders of one drive are not "elsewhere" for each other.
#[test]
fn scenario_cli_sources_summary_answers_from_the_catalog() {
    let data = scanned();
    let all = json(&ok(data.path(), &["--json", "sources", "summary"]));
    assert_eq!(all["command"], "sources summary", "{all}");
    assert!(
        all["data"]["library"].is_null(),
        "nothing exported yet: {all}"
    );
    let drives = all["data"]["drives"].as_array().unwrap().clone();
    assert_eq!(drives.len(), 3, "{all}");
    let n = |v: &Value| v["count"].as_u64().unwrap();
    let had_uuid = json(&ok(data.path(), &["--json", "sources", "list"]))["data"][0]["volume_uuid"]
        .is_string();
    for d in &drives {
        assert!(n(&d["photos"]) > 0, "{d}");
        assert_eq!(
            n(&d["photos"]),
            n(&d["in_library"])
                + n(&d["best_copy_in_library"])
                + n(&d["only_here"])
                + n(&d["on_other_sources_only"]),
            "every photo is counted once: {d}"
        );
        assert_eq!(n(&d["in_library"]), 0, "{d}");
        assert!(
            d["headline"]
                .as_str()
                .is_some_and(|h| !h.contains("Safe to wipe")),
            "{d}"
        );
        assert!(d["drive"]["root"].is_string(), "{d}");
        if had_uuid {
            // The corpus folders are on one volume: copies in each other are not copies elsewhere.
            assert_eq!(n(&d["on_other_sources_only"]), 0, "{d}");
            assert_eq!(d["verdict"]["kind"], "not_safe", "{d}");
            assert!(
                d["also_on"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|a| a["same_drive"] == true),
                "{d}"
            );
        }
    }
    assert!(
        drives
            .iter()
            .any(|d| !d["also_on"].as_array().unwrap().is_empty()),
        "the corpus has copies across its folders: {all}"
    );
    // Three drives, none of them connected: the same question is answered, and copies on other drives count.
    let c = rusqlite::Connection::open(data.path().join("catalog.db")).unwrap();
    c.execute(
        "UPDATE source SET volume_uuid = 'drive-' || id, status = 'offline'",
        [],
    )
    .unwrap();
    drop(c);
    let all = json(&ok(data.path(), &["--json", "sources", "summary"]));
    let drives = all["data"]["drives"].as_array().unwrap();
    assert!(
        drives.iter().any(|d| n(&d["on_other_sources_only"]) > 0),
        "{all}"
    );
    assert!(
        drives.iter().all(|d| d["also_on"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["same_drive"] == false)),
        "{all}"
    );
    for d in drives {
        assert_eq!(
            n(&d["photos"]),
            n(&d["only_here"]) + n(&d["on_other_sources_only"]),
            "{d}"
        );
    }
    // One source, as text.
    let one = json(&ok(data.path(), &["--json", "sources", "summary", "2"]));
    assert_eq!(one["data"]["drives"].as_array().unwrap().len(), 1, "{one}");
    assert_eq!(one["data"]["drives"][0]["drive"]["id"], 2, "{one}");
    let text = String::from_utf8(ok(data.path(), &["sources", "summary", "2"]).stdout).unwrap();
    assert!(text.starts_with("source 2 "), "{text}");
    assert!(text.contains("Only on this drive: "), "{text}");
    assert!(
        text.contains("Nothing was read from a drive for this"),
        "{text}"
    );
    assert!(!text.contains("source 1 "), "{text}");
    let unknown = run(data.path(), &["sources", "summary", "99"]);
    assert_eq!(unknown.status.code(), Some(1));
}

#[test]
fn sources_list_shows_stable_file_ids() {
    let data = tempfile::tempdir().unwrap();
    ok(
        data.path(),
        &["sources", "add", corpus().join("drive-a").to_str().unwrap()],
    );
    let list = json(&ok(data.path(), &["--json", "sources", "list"]));
    let want = if cfg!(unix) {
        Value::Bool(true)
    } else {
        Value::Null
    };
    assert_eq!(list["data"][0]["stable_file_ids"], want, "{list}");
    // A card's hint, as the probe records it on exFAT.
    let c = rusqlite::Connection::open(data.path().join("catalog.db")).unwrap();
    c.execute(
        "UPDATE source SET device_hint = 'class=solid_state;fs=exfat;dev=/dev/mmcblk0p1;ids=unstable'",
        [],
    )
    .unwrap();
    drop(c);
    let list = json(&ok(data.path(), &["--json", "sources", "list"]));
    assert_eq!(
        list["data"][0]["stable_file_ids"],
        Value::Bool(false),
        "{list}"
    );
}

#[test]
fn scenario_cli_non_interactive_needs_yes() {
    let data = tempfile::tempdir().unwrap();
    ok(
        data.path(),
        &["sources", "add", corpus().join("drive-a").to_str().unwrap()],
    );
    let o = run(data.path(), &["sources", "remove", "1"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("--yes"));
    let list = json(&ok(data.path(), &["--json", "sources", "list"]));
    assert_eq!(list["data"].as_array().unwrap().len(), 1, "nothing removed");
    ok(data.path(), &["sources", "remove", "1", "--yes"]);
    let list = json(&ok(data.path(), &["--json", "sources", "list"]));
    assert!(list["data"].as_array().unwrap().is_empty());
    assert!(corpus().join("drive-a").is_dir(), "nothing on disk touched");
}

#[test]
fn scenario_cli_scan_streams_json_snapshots() {
    let data = tempfile::tempdir().unwrap();
    for d in ["drive-a", "drive-b", "drive-c"] {
        ok(
            data.path(),
            &["sources", "add", corpus().join(d).to_str().unwrap()],
        );
    }
    let mut child = cli(data.path())
        .args(["--json", "scan"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = Vec::new();
    for l in BufReader::new(child.stdout.take().unwrap()).lines() {
        lines.push((Instant::now(), l.unwrap()));
    }
    assert!(child.wait().unwrap().success());
    assert!(lines.len() >= 2, "{lines:?}");
    let parsed: Vec<Value> = lines
        .iter()
        .map(|(_, l)| serde_json::from_str(l).unwrap())
        .collect();
    for w in lines.windows(2).take(lines.len().saturating_sub(2)) {
        assert!(w[1].0 - w[0].0 >= Duration::from_millis(100) - Duration::from_millis(15));
    }
    for v in &parsed[..parsed.len() - 1] {
        assert_eq!(v["type"], "snapshot");
        assert_eq!(v["schema_version"], 1);
    }
    let last = parsed.last().unwrap();
    assert_eq!(last["type"], "summary");
    assert_eq!(last["data"]["status"], "completed");
}

#[test]
fn status_json_snapshot_of_the_small_corpus() {
    let data = scanned();
    let v = json(&ok(data.path(), &["--json", "status"]));
    assert_eq!(v["data"]["sources"], 3);
    assert!(v["data"]["groups"]["groups"].as_u64().unwrap() > 50);
    assert_eq!(v["data"]["runs"][0]["status"], "completed");
    insta::assert_json_snapshot!("status_json_shape", shape(&v));
}

/// The JSON's structure (keys and value types; arrays by their first element), stable across runs. Keys are
/// sorted so the snapshot does not depend on serde_json's `preserve_order` feature (enabled workspace-wide by
/// other crates' dependencies).
fn shape(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut entries: Vec<(&String, &Value)> = m.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(k, v)| (k.clone(), shape(v)))
                    .collect(),
            )
        }
        Value::Array(a) => Value::Array(a.first().map(shape).into_iter().collect()),
        Value::String(_) => "string".into(),
        Value::Number(_) => "number".into(),
        Value::Bool(_) => "bool".into(),
        Value::Null => "null".into(),
    }
}

fn first_group_with_choice(data: &Path) -> (i64, Value) {
    let list = json(&ok(data, &["--json", "groups", "list", "--limit", "200"]));
    for g in list["data"]["groups"].as_array().unwrap() {
        let id = g["id"].as_i64().unwrap();
        let d = json(&ok(data, &["--json", "groups", "show", &id.to_string()]));
        let members = d["data"]["members"].as_array().unwrap();
        if let Some(m) = members
            .iter()
            .find(|m| m["edge"] == "derivative" && !m["in_keeper_set"].as_bool().unwrap())
        {
            return (id, m.clone());
        }
    }
    panic!("no group with a derivative member");
}

#[test]
fn scenario_cli_groups_explain_keeper() {
    let data = scanned();
    let (id, _) = first_group_with_choice(data.path());
    let d = json(&ok(
        data.path(),
        &["--json", "groups", "show", &id.to_string()],
    ));
    for m in d["data"]["members"].as_array().unwrap() {
        assert!(
            m["path"]
                .as_str()
                .unwrap()
                .starts_with(corpus().to_str().unwrap())
        );
        assert!(m["edge"].is_string());
        if m["edge"] == "derivative" {
            assert!(m["phash_distance"].is_number() && m["dhash_distance"].is_number());
        }
    }
    assert!(!d["data"]["keeper_reasons"].as_array().unwrap().is_empty());
    let human =
        String::from_utf8_lossy(&ok(data.path(), &["groups", "show", &id.to_string()]).stdout)
            .into_owned();
    assert!(
        human.contains("why this copy:") && human.contains("pHash distance"),
        "{human}"
    );
}

#[test]
fn scenario_cli_set_keeper_from_cli() {
    let data = scanned();
    let (id, member) = first_group_with_choice(data.path());
    let f = member["file"].as_i64().unwrap();
    ok(
        data.path(),
        &["groups", "set-keeper", &id.to_string(), &f.to_string()],
    );
    let d = json(&ok(
        data.path(),
        &["--json", "groups", "show", &id.to_string()],
    ));
    assert_eq!(d["data"]["keeper"].as_i64().unwrap(), f);
    assert_eq!(d["data"]["keeper_reasons"][0], "chosen by you");
}

fn help_paths() -> Vec<Vec<&'static str>> {
    let mut v: Vec<Vec<&str>> = vec![vec![]];
    for top in [
        "sources",
        "scan",
        "status",
        "report",
        "groups",
        "export",
        "cleanup",
        "ai",
        "doctor",
        "update",
        "fixtures",
        "eval-corpus",
        "demo",
    ] {
        v.push(vec![top]);
    }
    for (top, subs) in [
        ("sources", &["add", "list", "relink", "remove"][..]),
        (
            "scan",
            &["start", "resume", "pause", "cancel", "status"][..],
        ),
        (
            "groups",
            &[
                "list",
                "show",
                "set-keeper",
                "clear-keeper",
                "separate",
                "merge",
                "suggestions",
                "explain",
                "regroup",
            ][..],
        ),
        ("export", &["dry-run", "run", "check"][..]),
        ("update", &["status", "check", "install", "rollback"][..]),
        ("report", &["excluded"][..]),
        ("cleanup", &["plan", "run", "list", "show", "undo"][..]),
        (
            "ai",
            &["providers", "test", "start", "pause", "status", "results"][..],
        ),
        ("fixtures", &["generate", "evaluate"][..]),
    ] {
        for s in subs {
            v.push(vec![top, s]);
        }
    }
    v
}

#[test]
fn scenario_cli_every_subcommand_has_help() {
    let data = tempfile::tempdir().unwrap();
    for path in help_paths() {
        let mut args = path.clone();
        args.push("--help");
        let o = run(data.path(), &args);
        assert_eq!(o.status.code(), Some(0), "{args:?}");
        let s = String::from_utf8_lossy(&o.stdout);
        assert!(s.contains("Usage:"), "{args:?}: {s}");
    }
    assert!(
        !data.path().join("catalog.db").exists(),
        "help creates nothing"
    );
}

#[test]
fn scenario_cli_json_output_parses() {
    let data = scanned();
    let list = json(&ok(data.path(), &["--json", "groups", "list"]));
    let id = list["data"]["groups"][0]["id"]
        .as_i64()
        .unwrap()
        .to_string();
    for args in [
        vec!["--json", "sources", "list"],
        vec!["--json", "status"],
        vec!["--json", "groups", "list"],
        vec!["--json", "groups", "show", &id],
        vec!["--json", "groups", "suggestions", "--limit", "3"],
        vec!["--json", "doctor"],
        vec!["--json", "ai", "status"],
        vec!["--json", "ai", "providers"],
    ] {
        let o = ok(data.path(), &args);
        let v = json(&o);
        assert_eq!(
            v["command"].as_str().unwrap(),
            args[1..]
                .iter()
                .take_while(|a| !a.starts_with('-') && a.parse::<i64>().is_err())
                .copied()
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
}

#[test]
fn scenario_cli_doctor_lists_decoders() {
    let data = tempfile::tempdir().unwrap();
    // A provider that would record any request: doctor must not contact it.
    let server = ps_llm::testing::MockServer::with_handler(|_| {
        ps_llm::testing::Reply::json(200, &serde_json::json!({}))
    });
    std::fs::create_dir_all(data.path().join("config")).unwrap();
    std::fs::write(
        data.path().join("config/settings.toml"),
        format!(
            "[ai]\nprovider = \"lm_studio\"\nbase_url = \"{}/v1\"\n",
            server.url()
        ),
    )
    .unwrap();
    ok(
        data.path(),
        &["sources", "add", corpus().join("drive-a").to_str().unwrap()],
    );
    let o = cli(data.path())
        .env("PHOTOSQUIRREL_HEIF_DECODER", "none")
        .args(["--json", "doctor"])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v = json(&o);
    let d = &v["data"];
    assert_eq!(d["heic"], false);
    let entry = |name: &str| {
        d["decoders"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"] == name)
            .unwrap_or_else(|| panic!("{name} listed: {d}"))
            .clone()
    };
    let heic = entry("heic");
    assert_eq!(heic["available"], false);
    assert!(
        heic["reason"]
            .as_str()
            .unwrap()
            .contains("PHOTOSQUIRREL_HEIF_DECODER=none")
    );
    assert!(heic["fix"]["summary"].is_string(), "{heic}");
    assert!(heic["fix"]["steps"].is_array());
    assert_eq!(d["decoder_override"][0], "PHOTOSQUIRREL_HEIF_DECODER=none");
    let avif = entry("avif");
    assert_eq!(avif["available"], true);
    assert!(avif["backend"].as_str().unwrap().contains("rav1d"));
    if cfg!(target_arch = "x86_64") {
        assert_eq!(avif["assembly"], cfg!(feature = "avif-asm"));
    } else {
        assert!(
            avif["assembly"].is_null(),
            "no rav1d assembly for this architecture"
        );
    }
    assert!(d["os"]["family"].is_string());
    assert!(entry("poster_frames")["available"].is_boolean());
    assert_eq!(
        d["data_dir"].as_str().unwrap(),
        data.path().to_str().unwrap()
    );
    assert_eq!(
        d["catalog"]["schema_version"],
        ps_catalog::latest_schema_version()
    );
    assert!(d["keychain_available"].is_boolean());
    assert_eq!(d["llm_provider"]["name"], "LM Studio (local)");
    assert_eq!(d["network_used"], false);
    assert_eq!(server.request_count(), 0, "no network request");
}

#[test]
fn scenario_cli_evaluate_fails_below_gate() {
    let data = scanned();
    // The real truth passes.
    ok(
        data.path(),
        &["fixtures", "evaluate", corpus().to_str().unwrap()],
    );
    // Every file its own truth group: every result pair is wrong, precision 0.
    let mut t: Value =
        serde_json::from_slice(&std::fs::read(corpus().join("truth.json")).unwrap()).unwrap();
    for (i, f) in t["files"].as_array_mut().unwrap().iter_mut().enumerate() {
        f["group"] = format!("solo{i}").into();
    }
    let altered = data.path().join("altered.json");
    std::fs::write(&altered, serde_json::to_vec(&t).unwrap()).unwrap();
    let o = run(
        data.path(),
        &["fixtures", "evaluate", "--truth", altered.to_str().unwrap()],
    );
    assert_eq!(o.status.code(), Some(1));
    let s = String::from_utf8_lossy(&o.stdout);
    assert!(
        s.contains("precision") && s.contains("recall") && s.contains("keeper accuracy"),
        "{s}"
    );
    assert!(s.contains("gate: FAIL"));
}

/// headless-cli task 4.2: the end-to-end script, every step `--json` and exit 0.
#[test]
fn gate_script_runs_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let c = tmp.path().join("corpus");
    let v = json(&ok(
        &data,
        &[
            "--json",
            "fixtures",
            "generate",
            "--seed",
            "42",
            "--preset",
            "small",
            "--out",
            c.to_str().unwrap(),
        ],
    ));
    assert!(v["data"]["files"].as_u64().unwrap() > 500);
    for d in ["drive-a", "drive-b", "drive-c"] {
        json(&ok(
            &data,
            &["--json", "sources", "add", c.join(d).to_str().unwrap()],
        ));
    }
    let o = ok(&data, &["--json", "scan"]);
    let s = String::from_utf8_lossy(&o.stdout);
    let last: Value = serde_json::from_str(s.lines().last().unwrap()).unwrap();
    assert_eq!(last["data"]["status"], "completed");
    json(&ok(&data, &["--json", "groups", "list"]));
    let e = json(&ok(
        &data,
        &["--json", "fixtures", "evaluate", c.to_str().unwrap()],
    ));
    assert_eq!(e["data"]["passes_gate"], true);
    let e = json(&ok(&data, &["--json", "eval-corpus", c.to_str().unwrap()]));
    assert_eq!(e["data"]["score"]["precision"], 1.0);
}

#[test]
fn scenario_export_cli_dry_run_prints_plan() {
    let data = scanned();
    let lib = data.path().join("Library");
    let v = json(&ok(
        data.path(),
        &[
            "--json",
            "export",
            "dry-run",
            "--library",
            lib.to_str().unwrap(),
        ],
    ));
    let files = v["data"]["files"].as_array().unwrap();
    assert!(!files.is_empty());
    assert!(
        files
            .iter()
            .all(|f| f["target"].is_string() && f["source_path"].is_string())
    );
    assert_eq!(
        v["data"]["totals"]["files"].as_u64().unwrap() as usize,
        files.iter().filter(|f| f["action"] == "copy").count()
    );
    assert!(!lib.exists(), "the dry run writes nothing to the library");
}

#[test]
fn scenario_completion_report_cli_report_matches_ui() {
    let data = scanned();
    let lib = data.path().join("Library");
    ok(
        data.path(),
        &[
            "export",
            "run",
            "--library",
            lib.to_str().unwrap(),
            "--profile",
            "lightroom",
            "--yes",
        ],
    );
    let v = json(&ok(data.path(), &["--json", "report", "--source", "2"]));
    // What the Reports view shows comes from the same service call.
    let svc = ps_service::scan::ScanService::open(data.path(), Default::default()).unwrap();
    let c = svc.exports().completion(None, false).unwrap();
    let s = c.report.sources.iter().find(|s| s.source.0 == 2).unwrap();
    let cli = &v["data"]["sources"][0];
    assert_eq!(cli["source"], 2);
    for d in ps_model::Disposition::ALL {
        assert_eq!(
            cli["counts"]["files"][d.as_str()].as_u64().unwrap(),
            s.counts.files_of(d),
            "{d:?}"
        );
        assert_eq!(
            cli["counts"]["bytes"][d.as_str()].as_u64().unwrap(),
            s.counts.bytes[d as usize]
        );
    }
    assert_eq!(cli["counts"]["fully_accounted"], true);
}

/// `report excluded` counts with the catalog's query behind the Excluded view's chips (ADR-0102), lists the
/// files of the categories asked for, and leaves `report` itself as it was.
#[test]
fn report_excluded_counts_match_the_excluded_view() {
    let data = scanned();
    let v = json(&ok(data.path(), &["--json", "report", "excluded"]));
    assert_eq!(v["command"], "report excluded");
    let svc = ps_service::scan::ScanService::open(data.path(), Default::default()).unwrap();
    let counts = svc
        .engine()
        .catalog()
        .read()
        .exclusion_counts(&ps_model::Filter::default())
        .unwrap();
    assert!(counts.total() > 0);
    assert_eq!(v["data"]["total"].as_u64().unwrap(), counts.total());
    let rows = v["data"]["counts"].as_array().unwrap();
    assert_eq!(rows.len(), counts.rows.len());
    for (c, k, n) in &counts.rows {
        let row = rows
            .iter()
            .find(|r| {
                r["category"] == c.key() && r["ai_kind"].as_str() == k.map(ps_model::AiKind::key)
            })
            .unwrap_or_else(|| panic!("{c:?} {k:?} in {rows:?}"));
        assert_eq!(row["files"].as_u64().unwrap(), *n);
    }
    assert!(
        v["data"]["files"].as_array().unwrap().is_empty(),
        "counts only"
    );
    let cache = ps_model::ExclusionCategory::Cache;
    let v = json(&ok(
        data.path(),
        &["--json", "report", "excluded", "--category", "cache"],
    ));
    let files = v["data"]["files"].as_array().unwrap();
    assert_eq!(files.len() as u64, counts.of(cache));
    assert!(
        files
            .iter()
            .all(|f| f["category"] == "cache" && !f["reasons"].as_array().unwrap().is_empty())
    );
    let human = ok(data.path(), &["report", "excluded", "--category", "cache"]);
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(text.contains("Thumbnail caches"), "{text}");
    assert_eq!(
        run(
            data.path(),
            &["report", "excluded", "--category", "nonsense"]
        )
        .status
        .code(),
        Some(1)
    );
    drop(svc);
    // `report` itself is unchanged: before an export it still asks for a library.
    let r = run(data.path(), &["report"]);
    assert_eq!(r.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&r.stderr).contains("no export library is registered yet"));
}

/// `report excluded --json` prints a path that is not UTF-8 as a string, with its exact bytes in `path_raw`
/// (ADR-0104; the CLI's JSON rule since the final gate review fix 4), instead of failing the whole report.
#[cfg(target_os = "linux")]
#[test]
fn report_excluded_json_prints_a_non_utf8_path_as_a_string() {
    use std::os::unix::ffi::OsStrExt as _;
    let src = tempfile::tempdir().unwrap();
    let name = std::ffi::OsStr::from_bytes(b"bad\xffname.dat");
    std::fs::write(src.path().join(name), vec![0x5a; 4096]).unwrap();
    std::fs::write(src.path().join("notes.txt"), vec![0x5b; 4096]).unwrap();
    let data = tempfile::tempdir().unwrap();
    ok(
        data.path(),
        &["sources", "add", src.path().to_str().unwrap()],
    );
    ok(data.path(), &["scan"]);
    let v = json(&ok(
        data.path(),
        &["--json", "report", "excluded", "--category", "unsupported"],
    ));
    let files = v["data"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "{v}");
    let bad = files
        .iter()
        .find(|f| f["path"].as_str().unwrap().ends_with("bad\u{fffd}name.dat"))
        .unwrap_or_else(|| panic!("{v}"));
    let raw: Vec<u8> = bad["path_raw"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_u64().unwrap() as u8)
        .collect();
    assert!(raw.ends_with(b"/bad\xffname.dat"));
    let good = files
        .iter()
        .find(|f| f["path"].as_str().unwrap().ends_with("/notes.txt"))
        .unwrap();
    assert!(
        good.get("path_raw").is_none(),
        "only for bytes that are not UTF-8"
    );
    // The human report prints it too.
    let text = String::from_utf8_lossy(
        &ok(
            data.path(),
            &["report", "excluded", "--category", "unsupported"],
        )
        .stdout,
    )
    .into_owned();
    assert!(text.contains("bad\u{fffd}name.dat"), "{text}");
}

fn recording_settings(data: &Path, url: &str) {
    std::fs::create_dir_all(data.join("config")).unwrap();
    std::fs::write(
        data.join("config/settings.toml"),
        format!("[ai]\nprovider = \"lm_studio\"\nbase_url = \"{url}/v1\"\nmodel = \"recording-vlm\"\nmax_concurrent_requests = 1\n"),
    )
    .unwrap();
}

fn insight_reply(delay: Duration) -> ps_llm::testing::Reply {
    ps_llm::testing::Reply::json(
        200,
        &ps_llm::testing::openai_reply(
            &ps_llm::testing::insight_json("people", 2, 1, &[]).to_string(),
        ),
    )
    .with_delay(delay)
}

#[test]
fn scenario_ai_queue_cli_starts_queue() {
    let data = scanned();
    let server = ps_llm::testing::MockServer::with_handler(|_| insight_reply(Duration::ZERO));
    recording_settings(data.path(), &server.url());
    let o = ok(data.path(), &["--json", "ai", "start"]);
    let s = String::from_utf8_lossy(&o.stdout);
    let last: Value = serde_json::from_str(s.lines().last().unwrap()).unwrap();
    assert_eq!(last["type"], "summary");
    let done = last["data"]["done"].as_u64().unwrap();
    assert!(done > 0 && done as usize == server.request_count());
    let r = json(&ok(
        data.path(),
        &["--json", "ai", "results", "--limit", "1000"],
    ));
    let results = r["data"].as_array().unwrap();
    // A RAW+JPEG pair is described once and its result stored for both contents, so there can be more results
    // than requests, never fewer.
    assert!(
        results.len() as u64 >= done,
        "{} results for {done}",
        results.len()
    );
    assert_eq!(results[0]["insight"]["category"], "people");
    assert!(results[0]["model"].as_str().is_some_and(|m| !m.is_empty()));
    assert_eq!(results[0]["provider"], "LM Studio (local)");
}

#[test]
fn scenario_ai_queue_queue_progress_reported() {
    let data = scanned();
    let server =
        ps_llm::testing::MockServer::with_handler(|_| insight_reply(Duration::from_millis(150)));
    recording_settings(data.path(), &server.url());
    let mut child = cli(data.path())
        .args(["--json", "ai", "start"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let t = Instant::now();
    let mut seen_running = false;
    while t.elapsed() < Duration::from_secs(60) {
        let v = json(&ok(data.path(), &["--json", "ai", "status"]));
        let d = &v["data"];
        let total: u64 = ["done", "pending", "in_flight", "failed", "deferred"]
            .iter()
            .map(|k| d[*k].as_u64().unwrap())
            .sum();
        if d["state"] == "running" && total > 0 {
            seen_running = true;
            assert!(d["done"].as_u64().unwrap() <= server.request_count() as u64);
            assert_eq!(
                d["results"], d["done"],
                "counts consistent with the catalog"
            );
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(seen_running);
    // Pause from this terminal: the running command stops sending and exits.
    ok(data.path(), &["ai", "pause"]);
    assert!(child.wait().unwrap().success());
    let v = json(&ok(data.path(), &["--json", "ai", "status"]));
    assert_eq!(v["data"]["state"], "paused");
}

#[test]
fn scenario_export_cli_run_needs_yes() {
    let data = scanned();
    let lib = data.path().join("Library");
    let o = run(
        data.path(),
        &["export", "run", "--library", lib.to_str().unwrap()],
    );
    assert!(!o.status.success(), "an unconfirmed export does not run");
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("--yes"), "{err}");
    assert!(
        !err.contains("Some(") && !err.contains("PlanError"),
        "friendly: {err}"
    );
    assert!(!lib.exists(), "nothing was written");
}

/// Export the small corpus, then make a derivative member the keeper of one exported group.
fn exported_then_keeper_changed() -> (tempfile::TempDir, PathBuf, i64) {
    let data = scanned();
    let lib = data.path().join("Library");
    ok(
        data.path(),
        &[
            "export",
            "run",
            "--library",
            lib.to_str().unwrap(),
            "--profile",
            "lightroom",
            "--yes",
        ],
    );
    let (id, member) = first_group_with_choice(data.path());
    let f = member["file"].as_i64().unwrap();
    ok(
        data.path(),
        &["groups", "set-keeper", &id.to_string(), &f.to_string()],
    );
    (data, lib, id)
}

fn library_tree(lib: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![lib.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if !p.to_string_lossy().contains(".photosquirrel") {
                out.push((p.clone(), std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn scenario_export_cli_dry_run_lists_better_copies() {
    let (data, lib, id) = exported_then_keeper_changed();
    let before = library_tree(&lib);
    let l = lib.to_str().unwrap();
    let text = String::from_utf8_lossy(
        &ok(
            data.path(),
            &[
                "export",
                "dry-run",
                "--library",
                l,
                "--profile",
                "lightroom",
            ],
        )
        .stdout,
    )
    .into_owned();
    assert!(
        text.contains("1 better copy available (add --upgrade"),
        "{text}"
    );
    let line = text
        .lines()
        .find(|l| l.starts_with(&format!("  group {id}: ")))
        .unwrap_or_else(|| panic!("no line for group {id}: {text}"));
    assert!(line.contains("in the library; better copy "), "{line}");
    let v = json(&ok(
        data.path(),
        &[
            "--json",
            "export",
            "dry-run",
            "--library",
            l,
            "--profile",
            "lightroom",
        ],
    ));
    assert_eq!(v["data"]["totals"]["better_copies"], 1);
    assert!(v["data"]["totals"]["better_copy_bytes"].as_u64().unwrap() > 0);
    let b = &v["data"]["better_copies"][0];
    assert_eq!(b["group"], id);
    let library_copy = b["library"][0]["library_path"].as_str().unwrap();
    assert!(line.contains(library_copy), "{line} vs {library_copy}");
    let keeper = b["keeper"][0]["source_path"].as_str().unwrap();
    assert!(line.contains(keeper), "{line} vs {keeper}");
    assert_eq!(v["data"]["totals"]["files"], 0);
    assert_eq!(library_tree(&lib), before, "the dry run writes nothing");
}

#[test]
fn scenario_export_manual_keeper_change_after_export_copies_nothing() {
    let (data, lib, id) = exported_then_keeper_changed();
    let before = library_tree(&lib);
    let l = lib.to_str().unwrap();
    let v = json(&ok(
        data.path(),
        &[
            "--json",
            "export",
            "run",
            "--library",
            l,
            "--profile",
            "lightroom",
            "--yes",
        ],
    ));
    assert_eq!(v["data"]["copied"], 0, "{v}");
    assert_eq!(v["data"]["better_copies"][0]["group"], id);
    assert_eq!(library_tree(&lib), before);
    // With --upgrade the better copy lands beside the earlier copy, which stays as it was.
    let v = json(&ok(
        data.path(),
        &[
            "--json",
            "export",
            "run",
            "--library",
            l,
            "--profile",
            "lightroom",
            "--upgrade",
            "--yes",
        ],
    ));
    assert!(v["data"]["copied"].as_u64().unwrap() >= 1, "{v}");
    let after = library_tree(&lib);
    for f in &before {
        assert!(after.contains(f), "{} changed or removed", f.0.display());
    }
    let v = json(&ok(
        data.path(),
        &[
            "--json",
            "export",
            "dry-run",
            "--library",
            l,
            "--profile",
            "lightroom",
        ],
    ));
    assert_eq!(v["data"]["totals"]["better_copies"], 0);
    assert_eq!(v["data"]["totals"]["files"], 0);
}

/// After a keeper change, the new keeper is better than the group's library copy as far as the catalog knows:
/// the report lists it as a better copy not in the library, not as accounted for (ADR-0093), in text and JSON,
/// and `--upgrade` turns it into an exported file.
#[test]
fn scenario_completion_report_reports_name_better_copies_not_in_the_library() {
    let (data, lib, _) = exported_then_keeper_changed();
    let l = lib.to_str().unwrap();
    let text =
        String::from_utf8_lossy(&ok(data.path(), &["report", "--library", l]).stdout).into_owned();
    assert!(
        text.contains("1 better copy not in the library yet: NOT accounted for")
            && text.contains("export run --upgrade")
            && text.contains("Cleanup never moves them"),
        "{text}"
    );
    let v = json(&ok(data.path(), &["--json", "report", "--library", l]));
    let superseded = |v: &Value| {
        v["data"]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["counts"]["files"]["superseded"].as_u64().unwrap())
            .sum::<u64>()
    };
    assert_eq!(superseded(&v), 1, "{v}");
    assert_eq!(v["data"]["totals"]["files"]["superseded"], 1);
    assert_eq!(v["data"]["totals"]["fully_accounted"], false);
    ok(
        data.path(),
        &[
            "export",
            "run",
            "--library",
            l,
            "--profile",
            "lightroom",
            "--upgrade",
            "--yes",
        ],
    );
    let v = json(&ok(data.path(), &["--json", "report", "--library", l]));
    assert_eq!(superseded(&v), 0, "{v}");
}

/// A folder of three different HEIC photos (the sample re-boxed with different rotations).
fn heic_folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let sample = include_bytes!("../../ps-sysdecode/data/selftest.heic");
    std::fs::create_dir_all(dir.path().join("DCIM")).unwrap();
    for i in 0..3u8 {
        let b = ps_fixtures::heif::heif_with_transforms(sample, i, None).unwrap();
        std::fs::write(dir.path().join(format!("DCIM/IMG_{i}.HEIC")), b).unwrap();
    }
    dir
}

#[test]
fn scenario_cli_summary_explains_heic_without_a_decoder() {
    let photos = heic_folder();
    let data = tempfile::tempdir().unwrap();
    ok(
        data.path(),
        &["sources", "add", photos.path().to_str().unwrap()],
    );
    let scan = |json: bool| {
        let mut c = cli(data.path());
        c.env("PHOTOSQUIRREL_HEIF_DECODER", "none");
        if json {
            c.arg("--json");
        }
        let o = c.arg("scan").output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let text = scan(false);
    let at = text
        .find("3 HEIC photos have no preview: no HEIC decoder on this system")
        .unwrap_or_else(|| panic!("{text}"));
    assert!(text[at..].contains("(they are still catalogued, de-duplicated and exported)"));
    assert!(text.contains("How to enable HEIC previews:"), "{text}");
    // The steps are the platform's: macOS decodes HEIC itself, so there the only step is to stop overriding it.
    let step = if cfg!(target_os = "macos") {
        "Unset PHOTOSQUIRREL_HEIF_DECODER"
    } else {
        "restart PhotoSquirrel"
    };
    assert!(text.contains(step), "{text}");
    // JSON: the summary line carries the same count, reason and steps (a rescan keeps them waiting).
    let out = scan(true);
    let summary: Value = out
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["kind"] == "summary" || v["data"]["undecoded"].is_array())
        .unwrap_or_else(|| panic!("{out}"));
    let u = &summary["data"]["undecoded"][0];
    assert_eq!(u["count"], 3, "{summary}");
    assert_eq!(u["format"], "heic");
    assert!(u["reason"].as_str().unwrap().contains("no HEIC decoder"));
    assert!(!u["fix"]["steps"].as_array().unwrap().is_empty());
    assert_eq!(summary["data"]["diff"]["awaiting_decoder"], 3);
}

#[test]
fn scenario_cli_no_notice_when_every_photo_is_decoded() {
    let data = tempfile::tempdir().unwrap();
    for d in ["drive-a", "drive-b", "drive-c"] {
        ok(
            data.path(),
            &["sources", "add", corpus().join(d).to_str().unwrap()],
        );
    }
    let text = String::from_utf8_lossy(&ok(data.path(), &["scan"]).stdout).into_owned();
    assert!(
        !text.contains("have no preview") && !text.contains("has no preview"),
        "{text}"
    );
    assert!(!text.contains("How to enable"), "{text}");
    let out = String::from_utf8_lossy(&ok(data.path(), &["--json", "scan"]).stdout).into_owned();
    assert!(!out.contains("\"undecoded\""), "{out}");
}

#[test]
fn scenario_settings_scan_new_sources_setting_persists() {
    let data = tempfile::tempdir().unwrap();
    let doctor =
        |dir: &Path| json(&ok(dir, &["--json", "doctor"]))["data"]["scan_new_sources"].clone();
    // Defaults from an empty configuration directory: on.
    assert_eq!(doctor(data.path()), true);
    let store = ps_service::settings::SettingsStore::in_dir(data.path().join("config"));
    assert!(store.load().settings.scanning.scan_new_sources);
    store
        .update(|s| s.scanning.scan_new_sources = false)
        .unwrap();
    // Read again by a new store (the app restarting) and by the CLI.
    let again = ps_service::settings::SettingsStore::in_dir(data.path().join("config"));
    assert!(!again.load().settings.scanning.scan_new_sources);
    assert_eq!(doctor(data.path()), false);
    let text = String::from_utf8(ok(data.path(), &["doctor"]).stdout).unwrap();
    assert!(
        text.contains("new sources: not scanned until started"),
        "{text}"
    );
    // `sources add` registers without scanning, and says so.
    let added = String::from_utf8(
        ok(
            data.path(),
            &["sources", "add", corpus().join("drive-a").to_str().unwrap()],
        )
        .stdout,
    )
    .unwrap();
    assert!(added.contains("not scanned yet"), "{added}");
}

// ---- ai-filtered-duplicates: insight filters on `groups list` --------------------------------------------------

/// The ids `groups list` printed.
fn listed_ids(v: &Value) -> Vec<i64> {
    let mut ids: Vec<i64> = v["data"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_i64().unwrap())
        .collect();
    ids.sort();
    ids
}

#[test]
fn scenario_cli_cli_lists_groups_with_pets() {
    let data = scanned();
    let all = json(&ok(
        data.path(),
        &["--json", "groups", "list", "--limit", "100000"],
    ));
    let total = all["data"]["totals"]["groups"].as_u64().unwrap();
    let ids = listed_ids(&all);
    assert!(ids.len() >= 3);
    // The AI describes two groups' files with pets (one through a copy, not the keeper) and a third without.
    {
        let svc = ps_service::scan::ScanService::open(
            data.path(),
            ps_service::scan::ScanOptions::default(),
        )
        .unwrap();
        let cat = svc.engine().catalog();
        let describe = |group: i64, keeper: bool, pets: &[&str]| {
            let d = json(&ok(
                data.path(),
                &["--json", "groups", "show", &group.to_string()],
            ));
            let member = d["data"]["members"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["keeper"].as_bool() == Some(keeper))
                .unwrap()["file"]
                .as_i64()
                .unwrap();
            let content = cat
                .read()
                .file_by_id(ps_model::FileId(member))
                .unwrap()
                .and_then(|r| r.identity)
                .unwrap();
            cat.writer()
                .ai_complete(ps_catalog::AiResultRow {
                    content,
                    provider: "test".into(),
                    model: "test".into(),
                    schema_version: ps_model::INSIGHT_SCHEMA_VERSION,
                    prompt_version: 1,
                    insight: serde_json::json!({
                        "subject": "test", "category": if pets.is_empty() { "landscape" } else { "pets" }, "is_photo": true,
                        "people": {"total": 0, "adults": 0, "children": 0},
                        "pets": pets, "confidence": 0.9
                    })
                    .to_string(),
                    latency_ms: 1,
                    requests: 1,
                    at_ms: 1,
                })
                .unwrap();
        };
        describe(ids[0], true, &["dog"]);
        describe(ids[1], false, &["cat"]);
        describe(ids[2], true, &[]);
        cat.writer().flush().unwrap();
    }
    let v = json(&ok(
        data.path(),
        &["--json", "groups", "list", "--pets", "--limit", "100000"],
    ));
    assert_eq!(
        listed_ids(&v),
        vec![ids[0], ids[1]],
        "exactly the groups with pets"
    );
    assert_eq!(v["data"]["matching"].as_u64(), Some(2));
    assert_eq!(v["data"]["matching_reviewed"].as_u64(), Some(0));
    assert_eq!(
        v["data"]["totals"]["groups"].as_u64(),
        Some(total),
        "the total is unchanged"
    );
    // The CLI-only extras: a pet kind.
    let dogs = json(&ok(
        data.path(),
        &[
            "--json",
            "groups",
            "list",
            "--pet-kind",
            "dog",
            "--limit",
            "100000",
        ],
    ));
    assert_eq!(listed_ids(&dogs), vec![ids[0]]);
}

#[test]
fn scenario_cli_cli_lists_undescribed_groups() {
    let data = scanned();
    let v = json(&ok(
        data.path(),
        &[
            "--json",
            "groups",
            "list",
            "--undescribed",
            "--limit",
            "100000",
        ],
    ));
    let total = v["data"]["totals"]["groups"].as_u64().unwrap();
    assert!(total > 0);
    assert_eq!(listed_ids(&v).len() as u64, total, "every group is listed");
    assert_eq!(v["data"]["matching"].as_u64(), Some(total));
    // The flags are documented.
    let help = String::from_utf8_lossy(&ok(data.path(), &["groups", "list", "--help"]).stdout)
        .into_owned();
    for flag in [
        "--category",
        "--people",
        "--children",
        "--pets",
        "--pet-kind",
        "--people-min",
        "--people-max",
        "--undescribed",
        "--unreviewed",
    ] {
        assert!(help.contains(flag), "{flag} in {help}");
    }
}

// ---- similar-shot-explained -----------------------------------------------------------------------------------

/// A burst pair taken whole seconds apart: (a, b, seconds).
fn burst_pair(data: &Path) -> (i64, i64, i64, Value) {
    let v = json(&ok(
        data,
        &["--json", "groups", "suggestions", "--limit", "100000"],
    ));
    for s in v["data"].as_array().unwrap() {
        if s["reason_kind"] == "capture_time"
            && let Some(c) = s.get("contradiction")
        {
            let t = |k: &str| {
                c[k]["local_seconds"].as_i64().unwrap() * 1000
                    + c[k]["millis"].as_i64().unwrap_or(0)
            };
            let ms = (t("a") - t("b")).abs();
            if (1_000..120_000).contains(&ms) {
                return (
                    s["file_a"].as_i64().unwrap(),
                    s["file_b"].as_i64().unwrap(),
                    ms / 1000,
                    s.clone(),
                );
            }
        }
    }
    panic!("no burst pair taken seconds apart in {v}");
}

#[test]
fn scenario_cli_suggestion_json_carries_the_explanation() {
    let data = scanned();
    let (_, _, secs, s) = burst_pair(data.path());
    assert_eq!(s["reason_kind"], "capture_time");
    assert_eq!(
        s["explanation"].as_str(),
        Some(format!("Look the same, but taken {secs} s apart").as_str())
    );
    let detail = s["explanation_detail"].as_str().unwrap();
    assert!(
        detail.contains("of 6") && detail.contains("of 8"),
        "{detail}"
    );
}

#[test]
fn scenario_cli_explain_prints_the_reason() {
    let data = scanned();
    let (a, b, secs, s) = burst_pair(data.path());
    let out = String::from_utf8_lossy(
        &ok(
            data.path(),
            &["groups", "explain", &a.to_string(), &b.to_string()],
        )
        .stdout,
    )
    .into_owned();
    assert!(
        out.contains(&format!("Look the same, but taken {secs} s apart")),
        "{out}"
    );
    let (p, d) = (
        s["phash_distance"].as_u64().unwrap(),
        s["dhash_distance"].as_u64().unwrap(),
    );
    assert!(
        out.contains(&format!("pHash {p} of 6, dHash {d} of 8")),
        "{out}"
    );
}

// ---- exclude-group-in-review: `groups exclude` / `groups include` -----------------------------------------------

/// Files excluded by the user, from `report excluded --json`.
fn excluded_by_you(data: &Path) -> u64 {
    let v = json(&ok(data, &["--json", "report", "excluded"]));
    v["data"]["counts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["category"] == "you")
        .map(|r| r["files"].as_u64().unwrap())
        .sum()
}

/// The first listed group (most reclaimable) and its copy count.
fn biggest_listed(data: &Path) -> (i64, u64) {
    let list = json(&ok(data, &["--json", "groups", "list", "--limit", "1"]));
    let g = &list["data"]["groups"][0];
    (
        g["id"].as_i64().unwrap(),
        g["member_count"].as_u64().unwrap(),
    )
}

fn listed(data: &Path, id: i64) -> Value {
    let list = json(&ok(
        data,
        &["--json", "groups", "list", "--limit", "100000"],
    ));
    list["data"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["id"].as_i64() == Some(id))
        .unwrap()
        .clone()
}

/// Size and modification time of every corpus file.
fn corpus_stamps() -> std::collections::BTreeMap<PathBuf, (u64, std::time::SystemTime)> {
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![corpus().to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let m = std::fs::metadata(&p).unwrap();
            if m.is_dir() {
                stack.push(p);
            } else {
                out.insert(p, (m.len(), m.modified().unwrap()));
            }
        }
    }
    out
}

#[test]
fn scenario_cli_exclude_a_group_from_the_cli() {
    let data = scanned();
    let (id, copies) = biggest_listed(data.path());
    assert!(copies >= 2);
    assert_eq!(listed(data.path(), id)["excluded"], false);
    let before_you = excluded_by_you(data.path());
    let before = corpus_stamps();
    let v = json(&ok(
        data.path(),
        &[
            "--json",
            "groups",
            "exclude",
            &id.to_string(),
            "--reason",
            "not ours",
        ],
    ));
    assert_eq!(v["command"], "groups exclude");
    assert_eq!(v["data"]["excluded"].as_u64(), Some(copies));
    let g = listed(data.path(), id);
    assert_eq!(g["excluded"], true, "{g}");
    assert_eq!(g["reviewed"], true, "{g}");
    assert_eq!(excluded_by_you(data.path()), before_you + copies);
    assert_eq!(corpus_stamps(), before, "no file changed");
}

#[test]
fn scenario_cli_include_a_group_from_the_cli() {
    let data = scanned();
    let (id, _) = biggest_listed(data.path());
    let before_you = excluded_by_you(data.path());
    ok(data.path(), &["groups", "exclude", &id.to_string()]);
    let v = json(&ok(
        data.path(),
        &["--json", "groups", "include", &id.to_string()],
    ));
    assert_eq!(v["command"], "groups include");
    assert_eq!(v["data"]["excluded"].as_u64(), Some(0));
    assert_eq!(listed(data.path(), id)["excluded"], false);
    assert_eq!(excluded_by_you(data.path()), before_you);
}

// ---- best-of-stacks: the `[review]` settings ------------------------------------------------------------------

#[test]
fn scenario_settings_review_defaults() {
    let data = tempfile::tempdir().unwrap();
    let store = ps_service::settings::SettingsStore::in_dir(data.path().join("config"));
    let t = store.load().settings.review.thresholds();
    assert_eq!(t.window_s, 5);
    assert_eq!(t.similarity, ps_model::StackSimilarity::Balanced);
    let d = json(&ok(data.path(), &["--json", "doctor"]));
    assert_eq!(d["data"]["stack_window_s"], 5);
    assert_eq!(d["data"]["stack_similarity"], "balanced");
}

#[test]
fn scenario_settings_invalid_stack_window() {
    let data = tempfile::tempdir().unwrap();
    let config = data.path().join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("settings.toml"),
        "settings_version = 4\n\n[scanning]\nscan_new_sources = false\n\n[review]\nstack_window_s = 0\nstack_similarity = \"loose\"\n",
    )
    .unwrap();
    let store = ps_service::settings::SettingsStore::in_dir(config.clone());
    let loaded = store.load();
    assert!(loaded.recovered.is_none(), "not treated as a corrupt file");
    let s = loaded.settings;
    let errors = ps_service::settings::validate(&s);
    assert!(
        errors.iter().any(|e| e.key == "review.stack_window_s"),
        "{errors:?}"
    );
    assert_eq!(s.review.thresholds().window_s, 5, "the default is used");
    assert_eq!(
        s.review.stack_similarity,
        ps_model::StackSimilarity::Loose,
        "the rest of the section is kept"
    );
    assert!(!s.scanning.scan_new_sources, "every other setting is kept");
}

// ---- best-of-stacks: `stacks` and `export run --best-of` ---------------------------------------------------------

#[test]
fn scenario_cli_list_stacks_as_json() {
    let data = scanned();
    let v = json(&ok(data.path(), &["--json", "stacks", "list"]));
    assert_eq!(v["command"], "stacks list");
    let d = &v["data"];
    assert_eq!(d["window_s"], 5);
    assert_eq!(d["similarity"], "balanced");
    let list = d["list"].as_array().unwrap();
    assert!(!list.is_empty(), "the corpus has stacks");
    for s in list {
        let shots = s["shots"].as_array().unwrap();
        assert!(shots.len() >= 2);
        assert_eq!(
            shots.iter().filter(|x| x["pick"] == true).count(),
            1,
            "exactly one pick"
        );
        assert!(!s["reason_text"].as_str().unwrap().is_empty());
        let times: Vec<&str> = shots
            .iter()
            .map(|x| x["captured"].as_str().unwrap())
            .collect();
        let mut sorted = times.clone();
        sorted.sort();
        assert_eq!(times, sorted, "shots in time order");
    }
}

#[test]
fn scenario_cli_thresholds_from_the_command_line() {
    let data = scanned();
    let config = data.path().join("config").join("settings.toml");
    let before = std::fs::read(&config).ok();
    let v = json(&ok(
        data.path(),
        &[
            "--json",
            "stacks",
            "list",
            "--similarity",
            "loose",
            "--window",
            "10",
        ],
    ));
    assert_eq!(v["data"]["window_s"], 10);
    assert_eq!(v["data"]["similarity"], "loose");
    let default = json(&ok(data.path(), &["--json", "stacks", "list"]));
    assert!(v["data"]["stacked_shots"].as_u64() >= default["data"]["stacked_shots"].as_u64());
    assert_eq!(
        std::fs::read(&config).ok(),
        before,
        "the settings file is unchanged"
    );
}

#[test]
fn scenario_cli_pick_from_the_cli() {
    let data = scanned();
    let v = json(&ok(data.path(), &["--json", "stacks", "list"]));
    let s = &v["data"]["list"][0];
    let other = s["shots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["pick"] == false)
        .unwrap()["file"]
        .as_i64()
        .unwrap();
    ok(data.path(), &["stacks", "pick", &other.to_string()]);
    let after = json(&ok(data.path(), &["--json", "stacks", "list"]));
    let s = after["data"]["list"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| {
            s["shots"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x["file"] == other)
        })
        .unwrap();
    assert_eq!(s["pick"], other);
    assert_eq!(s["reason_text"], "Picked by you");
}

#[test]
fn scenario_cli_best_of_export_from_the_cli() {
    let data = scanned();
    let library = data.path().join("library");
    ok(
        data.path(),
        &[
            "export",
            "run",
            "--library",
            library.to_str().unwrap(),
            "--profile",
            "google",
            "--best-of",
            "only",
            "--yes",
        ],
    );
    let r = json(&ok(data.path(), &["--json", "report"]));
    let not_picked: u64 = r["data"]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["counts"]["files"]["not_picked"].as_u64().unwrap())
        .sum();
    assert!(not_picked > 0, "the report counts the shots left out");
    let pending: u64 = r["data"]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["counts"]["files"]["pending"].as_u64().unwrap())
        .sum();
    assert_eq!(pending, 0);
    let text = String::from_utf8(ok(data.path(), &["report"]).stdout).unwrap();
    assert!(text.contains("not picked"), "{text}");
}

/// `sources` asks every root again on each call (ADR-0136): a drive plugged in since the last call lists online.
#[test]
fn scenario_cli_sources_list_rechecks_every_source() {
    let data = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("drive");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("note.txt"), b"x").unwrap();
    ok(data.path(), &["sources", "add", root.to_str().unwrap()]);
    let status = || {
        let list = json(&ok(data.path(), &["--json", "sources", "list"]));
        list["data"][0]["status"].as_str().unwrap().to_owned()
    };
    assert_eq!(status(), "online");
    let away = tmp.path().join("away");
    std::fs::rename(&root, &away).unwrap();
    assert_eq!(status(), "offline");
    std::fs::rename(&away, &root).unwrap();
    assert_eq!(status(), "online");
}

/// A folder that cannot be listed (permissions taken away for real, so Unix only; the engine's own tests inject the
/// failure on every system): the scan names it, says its photos were left as they are, and marks nothing missing.
#[cfg(unix)]
#[test]
fn scenario_scan_progress_scan_json_names_the_folders_not_read() {
    use std::os::unix::fs::PermissionsExt;
    fn chmod(p: &Path, mode: u32) -> std::io::Result<()> {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode))
    }
    struct Restore(PathBuf);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = chmod(&self.0, 0o755);
        }
    }
    let photos = tempfile::tempdir().unwrap();
    for (rel, seed) in [("Trip/a.jpg", 1u64), ("Trip/b.jpg", 2), ("Home/c.jpg", 3)] {
        let p = photos.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, ps_fixtures::media::jpeg(640, 480, seed, 85)).unwrap();
    }
    let data = tempfile::tempdir().unwrap();
    ok(
        data.path(),
        &["sources", "add", photos.path().to_str().unwrap()],
    );
    ok(data.path(), &["scan"]);
    let trip = photos.path().join("Trip");
    chmod(&trip, 0o000).unwrap();
    let _restore = Restore(trip.clone());
    if std::fs::read_dir(&trip).is_ok() {
        eprintln!("SKIPPED: this user can list a folder without permissions (root)");
        return;
    }
    let out = ok(data.path(), &["--json", "scan"]);
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    let summary: Value = out
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["data"]["incomplete_sources"].is_array())
        .unwrap_or_else(|| panic!("{out}"));
    let s = &summary["data"];
    assert_eq!(
        s["sources"][0]["unread"],
        serde_json::json!(["Trip"]),
        "{s}"
    );
    assert_eq!(s["sources"][0]["walk_errors"], 1);
    assert_eq!(s["diff"]["unread"], 2, "{s}");
    assert_eq!(s["diff"]["missing"], 0, "{s}");
    // Text: named, and the photos were left as they are.
    let out = ok(data.path(), &["scan"]);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        text.contains(
            "1 folder could not be read: the 2 catalogued files under it were left as they are (not marked missing)"
        ),
        "{text}"
    );
    assert!(text.contains("  not read: source 1: Trip"), "{text}");
    assert!(text.contains("0 missing"), "{text}");
    // Readable again: nothing is named and nothing is missing.
    chmod(&trip, 0o755).unwrap();
    let out = ok(data.path(), &["scan"]);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(!text.contains("could not be read:"), "{text}");
    assert!(text.contains("3 unchanged, 0 missing"), "{text}");
}

/// Two scanned drives holding the same photo (and one photo each of their own when `own`); the drive of the
/// shared photo's keeper is then labelled "Backup 2014" and unplugged. Returns the data folder, the scratch
/// folder, the keeper's path and the other copy's path.
fn online_copy_setup(own: bool) -> (tempfile::TempDir, tempfile::TempDir, PathBuf, PathBuf) {
    let data = tempfile::tempdir().unwrap();
    let drives = tempfile::tempdir().unwrap();
    let root = drives.path().canonicalize().unwrap();
    let photo = |seed: u64| {
        let rgb = ps_fixtures::media::photo_rgb(900, 600, seed);
        ps_fixtures::media::encode_jpeg(&rgb, 900, 600, 90)
    };
    let shared = photo(140);
    for (d, folder, seed) in [("drive-a", "DCIM", 141), ("drive-b", "Backup", 142)] {
        std::fs::create_dir_all(root.join(d).join(folder)).unwrap();
        std::fs::write(root.join(d).join(folder).join("IMG_0140.JPG"), &shared).unwrap();
        if own {
            std::fs::write(
                root.join(d).join(folder).join(format!("IMG_{seed}.JPG")),
                photo(seed),
            )
            .unwrap();
        }
        ok(
            data.path(),
            &["sources", "add", root.join(d).to_str().unwrap()],
        );
    }
    ok(data.path(), &["scan"]);
    let lib = data.path().join("Library");
    let plan = json(&ok(
        data.path(),
        &[
            "--json",
            "export",
            "dry-run",
            "--library",
            lib.to_str().unwrap(),
        ],
    ));
    let files = plan["data"]["files"].as_array().unwrap();
    assert_eq!(plan["data"]["totals"]["substituted"], Value::Null, "{plan}");
    let keeper = files
        .iter()
        .map(|f| PathBuf::from(f["source_path"].as_str().unwrap()))
        .find(|p| p.ends_with("IMG_0140.JPG"))
        .expect("the shared photo is planned");
    let (keeper_drive, other) = if keeper.starts_with(root.join("drive-a")) {
        ("drive-a", root.join("drive-b/Backup/IMG_0140.JPG"))
    } else {
        ("drive-b", root.join("drive-a/DCIM/IMG_0140.JPG"))
    };
    // The keeper's drive has a label and is unplugged.
    let c = rusqlite::Connection::open(data.path().join("catalog.db")).unwrap();
    let n = c
        .execute(
            "UPDATE source SET device_hint = 'class=rotational;label=Backup 2014' WHERE id = ?1",
            [if keeper_drive == "drive-a" { 1 } else { 2 }],
        )
        .unwrap();
    assert_eq!(n, 1);
    drop(c);
    std::fs::rename(root.join(keeper_drive), root.join("unplugged")).unwrap();
    (data, drives, keeper, other)
}

#[test]
fn scenario_export_cli_dry_run_names_the_copy_read() {
    let (data, _drives, keeper, other) = online_copy_setup(false);
    let lib = data.path().join("Library");
    let args = ["export", "dry-run", "--library", lib.to_str().unwrap()];
    let v = json(&ok(data.path(), &[&["--json"], &args[..]].concat()));
    let d = &v["data"];
    assert_eq!(d["totals"]["files"], 1, "{v}");
    assert_eq!(d["totals"]["substituted"], 1, "{v}");
    assert_eq!(d["totals"]["unavailable"], 0, "{v}");
    assert_eq!(d["drives_to_connect"].as_array().unwrap().len(), 0, "{v}");
    let f = &d["files"][0];
    assert_eq!(
        f["source_path"].as_str().map(PathBuf::from),
        Some(other.clone()),
        "{v}"
    );
    assert_eq!(
        f["instead_of"]["source_path"].as_str().map(PathBuf::from),
        Some(keeper.clone()),
        "{v}"
    );
    assert!(f["instead_of"]["file"].is_i64(), "{v}");
    assert_ne!(f["instead_of"]["file"], f["file"], "{v}");
    assert!(f["instead_of"]["source"].is_i64(), "{v}");
    assert_eq!(f["instead_of"]["volume_label"], "Backup 2014", "{v}");
    assert!(
        f["target"].as_str().unwrap().ends_with("/IMG_0140.JPG"),
        "{v}"
    );

    let text = String::from_utf8(ok(data.path(), &args).stdout).unwrap();
    let line = text
        .lines()
        .find(|l| l.starts_with("copy "))
        .expect("a copy line");
    assert!(line.contains(other.to_str().unwrap()), "{text}");
    assert!(
        line.contains(&format!("identical copy of {}", keeper.display())),
        "{text}"
    );
    assert!(line.contains("\"Backup 2014\" ("), "{text}");
    assert!(line.contains("is offline"), "{text}");
    assert!(
        text.contains(
            "1 file is read from a byte-identical copy because its keeper's source is offline"
        ),
        "{text}"
    );
    assert!(!text.contains("connect to export the rest"), "{text}");
    assert!(!lib.exists(), "the dry run writes nothing");

    // The run copies from the connected drive and says so; a second run has nothing to do.
    let run_args = ["export", "run", "--library", lib.to_str().unwrap(), "--yes"];
    let text = String::from_utf8(ok(data.path(), &run_args).stdout).unwrap();
    assert!(text.contains("exported 1 files"), "{text}");
    assert!(text.contains("read from a byte-identical copy"), "{text}");
    let v = json(&ok(data.path(), &[&["--json"], &run_args[..]].concat()));
    assert_eq!(v["data"]["copied"], 0, "{v}");
}

#[test]
fn export_dry_run_names_the_drive_to_connect() {
    let (data, _drives, _keeper, _other) = online_copy_setup(true);
    let lib = data.path().join("Library");
    let args = ["export", "dry-run", "--library", lib.to_str().unwrap()];
    let v = json(&ok(data.path(), &[&["--json"], &args[..]].concat()));
    let d = &v["data"];
    // The shared photo and the connected drive's own photo are copied; the unplugged drive's own photo waits.
    assert_eq!(d["totals"]["files"], 2, "{v}");
    assert_eq!(d["totals"]["substituted"], 1, "{v}");
    assert_eq!(d["totals"]["unavailable"], 1, "{v}");
    assert_eq!(d["unavailable"][0]["volume_label"], "Backup 2014", "{v}");
    let drives = d["drives_to_connect"].as_array().unwrap();
    assert_eq!(drives.len(), 1, "{v}");
    assert_eq!(drives[0]["volume_label"], "Backup 2014", "{v}");
    assert_eq!(drives[0]["files"], 1, "{v}");
    let text = String::from_utf8(ok(data.path(), &args).stdout).unwrap();
    assert!(
        text.contains("connect to export the rest: \"Backup 2014\" (drive-"),
        "{text}"
    );
    assert!(text.contains("(1 file)"), "{text}");
}
