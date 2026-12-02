//! Spec `telemetry` "Symbols stay out of packages": a crash report's offsets resolve with the kept symbol file of
//! the same build, while a stripped copy of the program holds no debug sections. Linux only (binutils); its own test
//! binary because the panic hook is process-wide. The test binary stands in for the packaged program.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

use ps_telemetry::crash;
use ps_telemetry::schema::{self, Arch, Family, Kind, Os, System, Version};
use ps_telemetry::store::TelemetryDir;

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
}

#[inline(never)]
fn panics_in_this_function() {
    panic!("a message that must not matter");
}

#[test]
fn scenario_telemetry_offsets_resolve_with_the_kept_symbols() {
    if !["objcopy", "strip", "nm", "addr2line", "objdump"]
        .iter()
        .all(|t| have(t))
    {
        eprintln!("skipping: binutils are not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let exe = std::env::current_exe().unwrap();
    // The kept symbols, and the "packaged" stripped program.
    let symbols = tmp.path().join("photosquirrel.symbols");
    let packaged = tmp.path().join("photosquirrel");
    assert!(
        Command::new("objcopy")
            .arg("--only-keep-debug")
            .arg(&exe)
            .arg(&symbols)
            .status()
            .unwrap()
            .success()
    );
    std::fs::copy(&exe, &packaged).unwrap();
    assert!(
        Command::new("strip")
            .arg("--strip-all")
            .arg(&packaged)
            .status()
            .unwrap()
            .success()
    );
    let sections = Command::new("objdump")
        .arg("-h")
        .arg(&packaged)
        .output()
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&sections.stdout)
            .replace(".debug_gdb_scripts", "")
            .contains(".debug_"),
        "the packaged binary has no debug sections"
    );

    // A panic in this process (the same code as the program above) writes a report.
    let dir = TelemetryDir::at(tmp.path().join("telemetry"));
    let system = System {
        os: Os {
            family: Family::Linux,
            distribution: None,
            version: None,
        },
        arch: Arch::X86_64,
        kind: Kind::Appimage,
    };
    crash::install_hook(dir.clone(), system, Version::new("0.5.1").unwrap());
    crash::set_enabled(true);
    let _ = std::thread::spawn(panics_in_this_function).join();
    let stored = crash::stored(&dir);
    assert_eq!(stored.len(), 1);
    let report = schema::parse_crash(&stored[0].text).unwrap();

    let lines = ps_telemetry::symbolicate::symbolicate(&report, &symbols).unwrap();
    let all = lines.join("\n");
    assert!(all.contains("panics_in_this_function"), "{all}");
    assert!(all.contains("symbols.rs"), "{all}");
}
