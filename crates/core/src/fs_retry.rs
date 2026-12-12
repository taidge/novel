//! Stage a generation beside its destination, and keep the last generation until commit.
//! A persistent lock inode coordinates writers and clean across processes, including after a crash.
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, ensure};

const OWNER: &[u8] = b"Novel output transaction v1\n";
pub(crate) const OUTPUT_MARKER: &str = ".novel-output";

// Keep local paths out of published files. This identifies an accidental
// destination mismatch, not an authentication boundary.
fn output_identity(output: &Path, project: Option<&Path>) -> Result<String> {
    let fingerprint = |path: &Path| -> Result<u64> {
        let resolved = crate::project::resolved_location(path)?;
        Ok(crate::util::fnv1a(resolved.as_os_str().as_encoded_bytes()))
    };
    let owner = match project {
        Some(root) => format!("dir-{:016x}", fingerprint(root)?),
        None => "embedded".to_owned(),
    };
    Ok(format!(
        "Novel output v1 {owner} {:016x}\n",
        fingerprint(output)?
    ))
}

struct Publication {
    output: PathBuf,
    state: PathBuf,
    identity: String,
    _lock: File,
}

impl Publication {
    fn open(output: &Path, project: Option<&Path>) -> Result<Self> {
        let absolute = std::path::absolute(output)?;
        let output = match fs::symlink_metadata(&absolute) {
            Ok(meta) if is_link(&meta) => fs::canonicalize(absolute)?,
            Ok(meta) => {
                ensure!(
                    meta.is_dir(),
                    "output is not a directory: {}",
                    absolute.display()
                );
                // A concurrent publisher may rename this directory before we take
                // the lock. Its parent and the transaction path remain stable.
                absolute
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => absolute,
            Err(e) => return Err(e.into()),
        };
        let parent = output
            .parent()
            .context("output must have a parent directory")?;
        let state = crate::project::output_transaction_dir(&output)?;
        fs::create_dir_all(parent)?;

        if !state.try_exists()? {
            // Expose a complete directory with an ownership marker, even with two first-time
            // writers.
            let initial = tempfile::Builder::new()
                .prefix(".novel-publish-")
                .tempdir_in(parent)?;
            fs::write(initial.path().join("owner"), OWNER)?;
            File::create(initial.path().join("lock"))?;
            if let Err(error) = fs::rename(initial.path(), &state)
                && !state.try_exists()?
            {
                return Err(error.into());
            }
        }
        ensure!(
            plain_entry(&state, true)?
                && plain_entry(&state.join("owner"), false)?
                && plain_entry(&state.join("lock"), false)?
                && fs::read(state.join("owner"))? == OWNER,
            "cannot use existing transaction directory {}",
            state.display()
        );
        let lock = File::options()
            .read(true)
            .write(true)
            .open(state.join("lock"))?;
        lock.lock()?;
        let publication = Self {
            identity: output_identity(&output, project)?,
            output,
            state,
            _lock: lock,
        };
        for name in [
            "previous",
            "saved-entries",
            "stage",
            "obsolete",
            "installing",
        ] {
            let entry = publication.state.join(name);
            match fs::symlink_metadata(&entry) {
                Ok(metadata) => ensure!(
                    !is_link(&metadata)
                        && if name == "installing" {
                            metadata.is_file()
                        } else {
                            metadata.is_dir()
                        },
                    "unexpected entry in output transaction: {}",
                    entry.display()
                ),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        publication.recover()?;
        publication.check_destination()?;
        Ok(publication)
    }

    fn check_destination(&self) -> Result<()> {
        if !self.output.try_exists()? {
            return Ok(());
        }
        ensure!(
            plain_entry(&self.output, true)?,
            "output must be a directory: {}",
            self.output.display()
        );
        if fs::read_dir(&self.output)?.next().transpose()?.is_none() {
            return Ok(());
        }
        let marker = self.output.join(OUTPUT_MARKER);
        ensure!(
            marker.try_exists()?
                && plain_entry(&marker, false)?
                && fs::read(marker)? == self.identity.as_bytes(),
            "refusing to replace or clean non-empty output {} without a matching Novel ownership marker. Choose an empty directory or move the old files aside",
            self.output.display()
        );
        Ok(())
    }

    fn recover(&self) -> Result<()> {
        let previous = self.state.join("previous");
        if previous.try_exists()? {
            if self.output.try_exists()? {
                remove_dir(&previous)?;
            } else {
                rename(&previous, &self.output)?;
            }
        }

        // A Windows watcher can hold the root directory open. Recover the alternate
        // entry-by-entry transaction using its phase marker before any subsequent work.
        let saved = self.state.join("saved-entries");
        if saved.try_exists()? {
            let installing = self.state.join("installing");
            if installing.try_exists()? {
                ensure!(
                    fs::read(&installing)? == self.identity.as_bytes(),
                    "cannot recover an installation owned by another project: {}",
                    self.output.display()
                );
                // All original entries are backed up at this phase. Remove only the
                // incomplete replacement, then make restoration itself restartable.
                for entry in fs::read_dir(&self.output)? {
                    let path = entry?.path();
                    if fs::symlink_metadata(&path)?.is_dir() {
                        remove_dir(&path)?;
                    } else {
                        retry(|| fs::remove_file(&path))?;
                    }
                }
                fs::remove_file(installing)?;
            }
            move_entries(&saved, &self.output)?;
            fs::remove_dir(saved)?;
        }
        for name in ["stage", "obsolete"] {
            let path = self.state.join(name);
            if path.try_exists()? {
                remove_dir(&path)?;
            }
        }
        let marker = self.state.join("installing");
        if marker.try_exists()? {
            fs::remove_file(marker)?;
        }
        Ok(())
    }

    fn install(&self, stage: &Path) -> Result<()> {
        // Claim each generation before committing it. Never overwrite a
        // conflicting user asset or plugin result in the staging directory.
        crate::util::write_output(
            &stage.join(OUTPUT_MARKER),
            &self.identity,
            "output ownership",
        )?;
        self.check_destination()?;
        if !self.output.try_exists()? {
            return Ok(rename(stage, &self.output)?);
        }
        let previous = self.state.join("previous");
        match rename(&self.output, &previous) {
            Ok(()) => {
                rename(stage, &self.output)?;
            }
            #[cfg(windows)]
            Err(error) if is_sharing_violation(&error) => {
                let saved = self.state.join("saved-entries");
                fs::create_dir(&saved)?;
                move_entries(&self.output, &saved)?;
                fs::write(self.state.join("installing"), &self.identity)?;
                move_entries(stage, &self.output)?;
                // This rename commits the replacement. Recovery never restores obsolete.
                rename(&saved, &self.state.join("obsolete"))?;
            }
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }
}

fn plain_entry(path: &Path, directory: bool) -> io::Result<bool> {
    let entry = fs::symlink_metadata(path)?;
    Ok(!is_link(&entry)
        && if directory {
            entry.is_dir()
        } else {
            entry.is_file()
        })
}

#[cfg(windows)]
fn is_link(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT includes junctions.
}

#[cfg(not(windows))]
fn is_link(metadata: &fs::Metadata) -> bool {
    metadata.is_symlink()
}

fn move_entries(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)?.collect::<io::Result<Vec<_>>>()? {
        rename(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    retry(|| fs::rename(from, to))
}

fn remove_dir(path: &Path) -> io::Result<()> {
    retry(|| fs::remove_dir_all(path))
}

fn is_sharing_violation(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

fn retry(mut operation: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for delay in [25, 50, 100, 200] {
        match operation() {
            Err(e) if is_sharing_violation(&e) => std::thread::sleep(Duration::from_millis(delay)),
            result => return result,
        }
    }
    operation()
}

pub(crate) fn publish(
    output: &Path,
    project: Option<&Path>,
    write: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let publication = Publication::open(output, project)?;
    let stage = publication.state.join("stage");
    fs::create_dir(&stage)?;
    if let Err(error) = write(&stage).and_then(|()| publication.install(&stage)) {
        publication
            .recover()
            .with_context(|| format!("recovering output after: {error:#}"))?;
        return Err(error);
    }
    if let Err(error) = publication.recover() {
        tracing::warn!("Published site; previous generation cleanup will be retried: {error:#}");
    }
    Ok(())
}

/// Remove the published generation under the same lock used by writers.
pub(crate) fn clean(output: &Path, project: &Path) -> Result<()> {
    let publication = Publication::open(output, Some(project))?;
    if publication.output.try_exists()? {
        remove_dir(&publication.output)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_site(output: &Path) {
        publish(output, None, |stage| {
            fs::write(stage.join("old"), "live")?;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn recovers_an_interrupted_directory_replacement() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("site");
        seed_site(&output);
        {
            let transaction = Publication::open(&output, None).unwrap();
            fs::rename(&output, transaction.state.join("previous")).unwrap();
            fs::create_dir(transaction.state.join("stage")).unwrap();
        }
        let _transaction = Publication::open(&output, None).unwrap();
        assert_eq!(fs::read_to_string(output.join("old")).unwrap(), "live");
    }

    #[test]
    fn interrupted_entry_installation_restores_original_files() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("site");
        seed_site(&output);
        {
            let transaction = Publication::open(&output, None).unwrap();
            let saved = transaction.state.join("saved-entries");
            fs::create_dir(&saved).unwrap();
            move_entries(&output, &saved).unwrap();
            fs::write(transaction.state.join("installing"), &transaction.identity).unwrap();
            fs::write(output.join("partial"), "incomplete").unwrap();
        }
        let _transaction = Publication::open(&output, None).unwrap();
        assert!(output.join("old").is_file());
        assert!(!output.join("partial").exists());
    }

    #[test]
    fn concurrent_writers_publish_complete_generations() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("site");
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|threads| {
            for n in 0..4 {
                let output = &output;
                let start = &start;
                threads.spawn(move || {
                    start.wait();
                    publish(output, None, |stage| {
                        fs::write(stage.join("name"), n.to_string())?;
                        fs::write(stage.join(n.to_string()), "ready")?;
                        Ok(())
                    })
                    .unwrap();
                });
            }
        });
        let winner = fs::read_to_string(output.join("name")).unwrap();
        assert!(output.join(winner).is_file());
        assert_eq!(fs::read_dir(output).unwrap().count(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn publishes_while_a_directory_watcher_holds_the_output_root() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("site");
        seed_site(&output);
        let watcher = File::options()
            .read(true)
            .share_mode(0x1 | 0x2) // share read/write but disallow rename of the root
            .custom_flags(0x02000000) // FILE_FLAG_BACKUP_SEMANTICS opens a directory
            .open(&output)
            .unwrap();
        publish(&output, None, |stage| {
            fs::write(stage.join("new"), "v2")?;
            Ok(())
        })
        .unwrap();
        assert!(!output.join("old").exists());
        assert_eq!(fs::read_to_string(output.join("new")).unwrap(), "v2");
        drop(watcher);
    }
}
