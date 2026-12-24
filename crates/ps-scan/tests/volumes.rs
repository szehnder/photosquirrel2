//! Real volumes (ADR-0139): two disk images mounted one after the other at the same folder are two volumes, and a
//! source on the first is not the second. macOS makes the images with `hdiutil` (attached without showing in
//! Finder), Windows makes VHDs with `diskpart` (which needs an elevated runner). Where the tool is missing or
//! refuses, the scenarios say so and pass without checking anything. The images live in a temp dir under the
//! target directory and are detached before it is removed.

mod common;

#[cfg(any(target_os = "macos", windows))]
mod real {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn run(cmd: &mut Command) -> Result<(), String> {
        let out = cmd.output().map_err(|e| format!("{cmd:?}: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "{cmd:?}: {}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ))
        }
    }

    /// A new, detached image in `dir` holding one volume labelled `label`.
    #[cfg(target_os = "macos")]
    pub fn create(dir: &Path, name: &str, label: &str) -> Result<PathBuf, String> {
        let image = dir.join(format!("{name}.dmg"));
        run(Command::new("hdiutil")
            .args([
                "create", "-quiet", "-size", "16m", "-fs", "HFS+", "-volname", label,
            ])
            .arg(&image))?;
        Ok(image)
    }

    /// Mount `image` at `mount`. `-nobrowse`: not shown in Finder or on the desktop, no window.
    #[cfg(target_os = "macos")]
    pub fn attach(image: &Path, mount: &Path) -> Result<(), String> {
        run(Command::new("hdiutil")
            .args([
                "attach",
                "-quiet",
                "-nobrowse",
                "-noautoopen",
                "-mountpoint",
            ])
            .arg(mount)
            .arg(image))
    }

    #[cfg(target_os = "macos")]
    pub fn detach(_image: &Path, mount: &Path) -> Result<(), String> {
        run(Command::new("hdiutil")
            .args(["detach", "-quiet", "-force"])
            .arg(mount))
    }

    #[cfg(windows)]
    fn diskpart(dir: &Path, lines: &[String]) -> Result<(), String> {
        let script = dir.join("diskpart.txt");
        ps_fixtures::scratch::write(&script, lines.join("\r\n") + "\r\n")
            .map_err(|e| e.to_string())?;
        run(Command::new("diskpart").arg("/s").arg(&script))
    }

    #[cfg(windows)]
    fn dir_of(p: &Path) -> &Path {
        p.parent().unwrap_or(p)
    }

    #[cfg(windows)]
    pub fn create(dir: &Path, name: &str, label: &str) -> Result<PathBuf, String> {
        let image = dir.join(format!("{name}.vhd"));
        diskpart(
            dir,
            &[
                format!(
                    "create vdisk file=\"{}\" maximum=64 type=expandable",
                    image.display()
                ),
                "attach vdisk".into(),
                "create partition primary".into(),
                format!("format fs=ntfs label=\"{label}\" quick"),
                "detach vdisk".into(),
            ],
        )?;
        Ok(image)
    }

    #[cfg(windows)]
    pub fn attach(image: &Path, mount: &Path) -> Result<(), String> {
        diskpart(
            dir_of(image),
            &[
                format!("select vdisk file=\"{}\"", image.display()),
                "attach vdisk".into(),
                "select partition 1".into(),
                format!("assign mount=\"{}\\\"", mount.display()),
            ],
        )
    }

    /// Take the volume off the folder first, so no dead mount point is left behind, then detach the disk.
    #[cfg(windows)]
    pub fn detach(image: &Path, mount: &Path) -> Result<(), String> {
        let unmount = diskpart(
            dir_of(image),
            &[
                format!("select volume=\"{}\\\"", mount.display()),
                format!("remove mount=\"{}\\\"", mount.display()),
            ],
        );
        diskpart(
            dir_of(image),
            &[
                format!("select vdisk file=\"{}\"", image.display()),
                "detach vdisk".into(),
            ],
        )?;
        unmount
    }

    /// Two images and one mount point; whatever is mounted is detached on drop, before the temp dir goes.
    pub struct Drives {
        pub one: PathBuf,
        pub two: PathBuf,
        pub mount: PathBuf,
        mounted: Option<PathBuf>,
        _dir: tempfile::TempDir,
    }

    impl Drives {
        /// `Err` says why this machine cannot make or mount disk images.
        pub fn new() -> Result<Drives, String> {
            let dir =
                tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).map_err(|e| e.to_string())?;
            let base = std::fs::canonicalize(dir.path()).map_err(|e| e.to_string())?;
            let base = ps_model::path::simplify_canonical(base);
            let mount = base.join("mnt");
            std::fs::create_dir_all(&mount).map_err(|e| e.to_string())?;
            let mut d = Drives {
                one: create(&base, "one", "PS ONE")?,
                two: create(&base, "two", "PS TWO")?,
                mount,
                mounted: None,
                _dir: dir,
            };
            // Both hold `Photos/` with files of the same names and other content.
            for (image, fill) in [(d.one.clone(), b'1'), (d.two.clone(), b'2')] {
                d.attach(&image)?;
                let photos = d.mount.join("Photos");
                std::fs::create_dir_all(&photos).map_err(|e| e.to_string())?;
                for i in 0..4u8 {
                    ps_fixtures::scratch::write(
                        photos.join(format!("IMG_000{i}.JPG")),
                        vec![fill; 2000 + usize::from(i)],
                    )
                    .map_err(|e| e.to_string())?;
                }
                d.detach()?;
            }
            Ok(d)
        }

        pub fn attach(&mut self, image: &Path) -> Result<(), String> {
            attach(image, &self.mount)?;
            self.mounted = Some(image.to_path_buf());
            Ok(())
        }

        pub fn detach(&mut self) -> Result<(), String> {
            match self.mounted.take() {
                Some(image) => detach(&image, &self.mount),
                None => Ok(()),
            }
        }
    }

    impl Drop for Drives {
        fn drop(&mut self) {
            if let Err(e) = self.detach() {
                eprintln!(
                    "could not detach the test volume at {}: {e}",
                    self.mount.display()
                );
            }
        }
    }

    /// The drives, or `None` after saying why the scenario is skipped here.
    pub fn drives(scenario: &str) -> Option<Drives> {
        match Drives::new() {
            Ok(d) => Some(d),
            Err(e) => {
                eprintln!(
                    "SKIPPED {scenario}: this machine cannot make or mount a disk image: {e}"
                );
                None
            }
        }
    }
}

#[test]
fn scenario_sources_two_disk_images_at_one_mount_point_are_two_volumes() {
    #[cfg(any(target_os = "macos", windows))]
    {
        use ps_scan::source::{volume_info, volume_uuid};
        let Some(mut d) = real::drives("two disk images at one mount point are two volumes") else {
            return;
        };
        let (one, two, mount) = (d.one.clone(), d.two.clone(), d.mount.clone());
        // Nothing mounted: the folder is on the volume that holds the target directory.
        let host = volume_uuid(&mount);
        d.attach(&one).expect("attach one");
        let first = volume_info(&mount);
        assert!(first.uuid.is_some(), "{first:?}");
        assert_ne!(first.uuid, host, "the image is its own volume");
        assert_eq!(first.label.as_deref(), Some("PS ONE"), "{first:?}");
        assert!(
            first.fs_type.is_some() && first.device.is_some(),
            "{first:?}"
        );
        assert_eq!(
            volume_uuid(&mount.join("Photos")),
            first.uuid,
            "a folder inside"
        );
        d.detach().expect("detach one");
        assert_eq!(
            volume_uuid(&mount),
            host,
            "the empty mount point left behind"
        );
        d.attach(&two).expect("attach two");
        let second = volume_info(&mount);
        assert!(second.uuid.is_some(), "{second:?}");
        assert_ne!(second.uuid, first.uuid);
        assert_eq!(second.label.as_deref(), Some("PS TWO"), "{second:?}");
        d.detach().expect("detach two");
        // The first drive again: the identifier it had.
        d.attach(&one).expect("attach one again");
        assert_eq!(volume_info(&mount).uuid, first.uuid);
        d.detach().expect("detach");
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    eprintln!(
        "SKIPPED: real-volume scenarios run on macOS and Windows; Linux identity is covered by the mount-table tests"
    );
}

#[test]
fn scenario_sources_real_second_drive_at_the_mount_point_is_refused() {
    #[cfg(any(target_os = "macos", windows))]
    {
        use common::*;
        use ps_model::SourceStatus;
        let Some(mut d) = real::drives("real second drive at the mount point is refused") else {
            return;
        };
        let _cores = shared();
        let (one, two) = (d.one.clone(), d.two.clone());
        let root = d.mount.join("Photos");
        d.attach(&one).expect("attach one");
        let e = env();
        let id = e.add(&root);
        completed(&e.scan(&[id]));
        let before = e.files(id);
        assert_eq!(before.len(), 4, "{:?}", before.keys());
        let info = |e: &Env| {
            e.s()
                .refresh_sources()
                .expect("refresh")
                .into_iter()
                .find(|s| s.id == id)
                .expect("source")
        };
        let s = info(&e);
        assert_eq!((s.status, s.other_volume), (SourceStatus::Online, false));
        assert_eq!(s.volume_label.as_deref(), Some("PS ONE"));
        assert!(s.volume_uuid.is_some());
        // Unplugged: the folder is gone.
        d.detach().expect("detach one");
        let s = info(&e);
        assert_eq!((s.status, s.other_volume), (SourceStatus::Offline, false));
        // Another drive at the same mount point, with the same folder and file names.
        d.attach(&two).expect("attach two");
        let s = info(&e);
        assert_eq!((s.status, s.other_volume), (SourceStatus::Offline, true));
        // A scan now scans nothing of it: no row missing, none changed, none added.
        e.instr.reset();
        let run = e.scan(&[id]);
        completed(&run);
        assert_eq!(run.incomplete_sources, vec![id], "{run:#?}");
        assert_eq!(e.files(id), before);
        assert_eq!(
            e.instr.open_count(),
            0,
            "no file of the other drive was opened"
        );
        d.detach().expect("detach two");
        // The source's own drive is back.
        d.attach(&one).expect("attach one again");
        let s = info(&e);
        assert_eq!((s.status, s.other_volume), (SourceStatus::Online, false));
        let run = e.scan(&[id]);
        completed(&run);
        assert!(run.incomplete_sources.is_empty(), "{run:#?}");
        assert_eq!(
            (run.diff.missing, run.diff.new, run.diff.changed),
            (0, 0, 0)
        );
        drop(e);
        d.detach().expect("detach");
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    eprintln!(
        "SKIPPED: real-volume scenarios run on macOS and Windows; Linux identity is covered by the mount-table tests"
    );
}
