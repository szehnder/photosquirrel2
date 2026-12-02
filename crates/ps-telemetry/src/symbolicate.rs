//! Resolve a crash report's offsets with the symbol file of the same build, on the owner's machine (ADR-0138).
//!
//! The offsets are relative to [`crate::crash::anchor`]. This module finds the anchor's link-time address in the
//! symbol file with `nm`, adds each offset, and asks `addr2line` for the function and line. Symbols and source
//! never go to a third party; nothing here touches the network.

use std::path::Path;
use std::process::Command;

use crate::crash::ANCHOR_SYMBOL;
use crate::schema::{CrashReport, Module};

#[derive(Debug, thiserror::Error)]
pub enum SymbolError {
    #[error("{0} could not be run: {1}")]
    Tool(&'static str, String),
    #[error("the anchor function {ANCHOR_SYMBOL} is not in the symbol file")]
    NoAnchor,
}

/// The address of the anchor function in `nm -C` output (`0000000000401130 T ps_telemetry::crash::anchor::h..`).
pub fn parse_anchor(nm_output: &str) -> Option<u64> {
    nm_output.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let addr = parts.next()?;
        let _kind = parts.next()?;
        let name = parts.next()?;
        (name == ANCHOR_SYMBOL || name.starts_with(&format!("{ANCHOR_SYMBOL}::h")))
            .then(|| u64::from_str_radix(addr, 16).ok())
            .flatten()
    })
}

/// A frame's offset text (`0x1a2b`, `-0x40`) as a signed number.
pub fn parse_offset(text: &str) -> Option<i64> {
    let (neg, hex) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let n = i64::from_str_radix(hex.strip_prefix("0x")?, 16).ok()?;
    Some(if neg { -n } else { n })
}

fn run(tool: &'static str, args: &[&str]) -> Result<String, SymbolError> {
    let out = Command::new(tool)
        .args(args)
        .output()
        .map_err(|e| SymbolError::Tool(tool, e.to_string()))?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// One resolved frame: its place in the stack and `function at file:line` (or what could not be resolved).
pub fn symbolicate(report: &CrashReport, symbols: &Path) -> Result<Vec<String>, SymbolError> {
    let file = symbols.to_string_lossy().into_owned();
    let nm = run("nm", &["-C", "--defined-only", &file])?;
    let anchor = parse_anchor(&nm).ok_or(SymbolError::NoAnchor)?;
    let mut out = Vec::new();
    for (i, frame) in report.stack.iter().enumerate() {
        let line = match (
            frame.module,
            frame.offset.as_ref().and_then(|o| parse_offset(o.as_str())),
        ) {
            (Module::Photosquirrel, Some(delta)) => {
                // A return address points after its call: look up the call itself (all frames but the first).
                let addr = anchor
                    .wrapping_add_signed(delta)
                    .wrapping_sub(u64::from(i > 0));
                let text = run(
                    "addr2line",
                    &["-e", &file, "-f", "-C", "-i", "-p", &format!("0x{addr:x}")],
                )?;
                text.lines().collect::<Vec<_>>().join(" | ")
            }
            _ => "(other module)".to_owned(),
        };
        out.push(format!("#{i} {line}"));
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_anchor_is_found_in_nm_output() {
        let text = "0000000000401000 T main\n0000000000401130 T ps_telemetry::crash::anchor::h0123456789abcdef\n\
                    0000000000401140 T ps_telemetry::crash::anchor_address::h1\n";
        assert_eq!(parse_anchor(text), Some(0x401130));
        assert_eq!(parse_anchor("0000 T other"), None);
    }

    #[test]
    fn offsets_are_signed_hex() {
        assert_eq!(parse_offset("0x1a2b"), Some(0x1a2b));
        assert_eq!(parse_offset("-0x40"), Some(-0x40));
        assert_eq!(parse_offset("1a"), None);
    }
}
