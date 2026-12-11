//! The staged scope of a run: a run that works on what is staged in git, and puts back what is
//! not.
//!
//! A staged file can also have changes that are not staged. A run that read or rewrote the
//! working-tree copy would judge, or change, content that the commit will not hold. So, as
//! pre-commit and lint-staged do, [`Aside::begin`] sets that part aside: for each such file it
//! copies the working-tree bytes into git's folder, then has git write the staged content over
//! the file. The run then sees the staged content only. [`Aside::finish`] puts the part back:
//!
//! - a file the run left as it found it gets its copy back, byte for byte;
//! - a file a fix changed is merged, three ways (the staged content, the fixed content, the
//!   unstaged copy), by `git merge-file`; the fixed content is staged, and the merge, which is
//!   the fix with the unstaged part on top of it, is written to the working tree;
//! - when that merge conflicts, because the fix touched lines that the unstaged part changed, the
//!   file is rolled back to the unstaged copy and its fix is dropped: nothing is staged for it,
//!   and the run fails naming it.
//!
//! A file that is fully staged and was fixed is only staged again. Nothing else is ever staged:
//! the selection is the staged files, and a fix that ended abnormally stages nothing.
//!
//! The invariant is that a run never loses or stages a change the person did not stage, whatever
//! happens to it. Three things keep it. The copies are made, and flushed, before the first byte of
//! the working tree is written. Whatever ends the run before [`Aside::finish`] has finished (an
//! error, a panic, an interrupt that [`crate::runner`] turned into an error) puts the copies back
//! when the [`Aside`] is dropped. And when something cannot be put back (the disk, a permission),
//! the folder is kept, the error names it, and the next run refuses to start over it, so that the
//! only copy is never overwritten. The folder is also the lock of the staged scope: two runs
//! cannot be at it together, which would let one stage the working tree of the other.
//!
//! The folder is `codebase-staged` in git's own directory (the one of the working tree, which has
//! its own index), and holds `worktree/<file>`, the unstaged copies at the paths they have in the
//! repository, so that `cp -R worktree/. .` puts all of them back by hand (a copy is removed once its file is put back, so that the command never undoes a file already done).

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::interrupt::{self, InstallError};
use crate::repository::{self, LoadError};

/// The folder in git's directory that holds what a run set aside.
const FOLDER: &str = "codebase-staged";

/// Under [`FOLDER`]: the working-tree copies, as they were before the run.
const WORKTREE: &str = "worktree";

/// Under [`FOLDER`]: the staged content, as written to the working tree for the run.
const STAGED: &str = "staged";

/// Under [`FOLDER`]: the result of a three-way merge.
const MERGED: &str = "merged";

/// Why the unstaged part of the staged files could not be set aside or put back.
#[derive(Debug, thiserror::Error)]
pub enum StagedError {
    /// A folder of an earlier run, or of one that is still going.
    #[error(
        "{} exists: a run of `--staged` did not end, or is still running, and what it set aside \
         is in it, under `worktree`, at the paths the files have in the repository; nothing was \
         changed. Once no run is going, copy those files back over the working tree (`cp -R \
         worktree/. .` from the root) and remove the folder, then run again",
        .dir.display()
    )]
    LeftBehind { dir: PathBuf },
    #[error(transparent)]
    Git(#[from] LoadError),
    #[error(transparent)]
    Interrupts(#[from] InstallError),
    /// A git command that sets aside, stages or merges failed.
    #[error("{what}: git {message}")]
    Command { what: String, message: String },
    #[error("{what}: {source}")]
    Io { what: String, source: io::Error },
    /// The fix of these files touched lines that an unstaged change touched too, or the lines
    /// next to them, which `git merge-file` also takes for a conflict.
    #[error(
        "{}: the fix changes lines that you changed and did not stage, so the two cannot be put \
         together; each file is as you left it, with your changes in place, and nothing was \
         staged for it: stage or discard your changes there and run again, or run the command \
         without `--staged` on it",
        .files.join(", ")
    )]
    Conflicts { files: Vec<String> },
    /// The unstaged part of these files could not be put back, and is kept.
    #[error(
        "{}: the unstaged changes could not be put back ({detail}); they are kept in {}, under \
         `worktree`, at the paths the files have in the repository",
        .files.join(", "),
        .dir.display()
    )]
    NotRestored {
        files: Vec<String>,
        dir: PathBuf,
        detail: String,
    },
}

/// The unstaged part of the staged files of a run, set aside until [`Aside::finish`]. Dropping it
/// before then puts the part back, and stages nothing.
#[derive(Debug)]
pub struct Aside {
    root: PathBuf,
    dir: PathBuf,
    /// The staged files of the run, relative to `root` with `/` between folders.
    selection: Vec<String>,
    /// The files of the selection that also have unstaged changes.
    partly: Vec<String>,
    /// The files of `partly` whose copy is complete, and not yet put back.
    pending: Vec<String>,
    done: bool,
}

/// What became of one partly staged file at the end of the run.
enum PutBack {
    /// Its unstaged part is back, on top of the fix when there was one.
    Back,
    /// The fix conflicts with the unstaged part: the file was rolled back to its copy.
    Conflict,
}

impl Aside {
    /// Sets aside the unstaged part of the `selection`, the staged files the run is about.
    /// Returns `None` when the selection is empty: there is nothing to protect.
    ///
    /// # Errors
    /// [`StagedError::LeftBehind`] when an earlier run left its folder, and nothing was touched;
    /// otherwise what could not be done, with the working tree as it was.
    pub fn begin(root: &Path, selection: &[String]) -> Result<Option<Self>, StagedError> {
        if selection.is_empty() {
            return Ok(None);
        }
        let dir = git_dir(root)?.join(FOLDER);
        interrupt::install()?;
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {
                return Err(StagedError::LeftBehind { dir });
            }
            Err(source) => {
                return Err(StagedError::Io {
                    what: format!("{} cannot be created", dir.display()),
                    source,
                });
            }
        }
        let mut aside = Self {
            root: root.to_owned(),
            dir,
            selection: selection.to_vec(),
            partly: Vec::new(),
            pending: Vec::new(),
            done: false,
        };
        // On an error the half-done set-aside is dropped, which puts back what was copied.
        aside.set_aside()?;
        Ok(Some(aside))
    }

    fn set_aside(&mut self) -> Result<(), StagedError> {
        let unstaged = repository::unstaged(&self.root)?;
        self.partly = self
            .selection
            .iter()
            .filter(|file| unstaged.contains(*file))
            .cloned()
            .collect();
        for file in self.partly.clone() {
            copy(&self.on_disk(&file), &self.copy(WORKTREE, &file))?;
            self.pending.push(file);
        }
        if self.partly.is_empty() {
            return Ok(());
        }
        // Every copy is complete and flushed: only now is the working tree written.
        self.git_with_paths(
            &["checkout-index", "--force", "-z", "--stdin"],
            &self.partly,
        )?;
        for file in &self.partly {
            copy(&self.on_disk(file), &self.copy(STAGED, file))?;
        }
        Ok(())
    }

    /// Puts the unstaged part back, and stages what a fix changed when `fixed`: the fix of a
    /// fully staged file, and the fix of a partly staged one on top of which its unstaged part is
    /// put back. Call it with `fixed` only when every fix ended normally.
    ///
    /// # Errors
    /// [`StagedError::Conflicts`] when a fix cannot be put together with an unstaged part: those
    /// files are rolled back, and the others are done. Another error puts back what was not yet
    /// put back, and stages nothing more.
    pub fn finish(mut self, fixed: bool) -> Result<(), StagedError> {
        let changed: BTreeSet<String> = if fixed {
            let unstaged = repository::unstaged(&self.root)?;
            self.selection
                .iter()
                .filter(|file| unstaged.contains(*file))
                .cloned()
                .collect()
        } else {
            BTreeSet::new()
        };
        let mut conflicts = Vec::new();
        let mut written = Vec::new();
        for file in self.partly.clone() {
            // A run that fixes nothing leaves the staged content in place: a file that holds
            // anything else was written by someone else meanwhile (the person's editor, another
            // command). The unstaged part is not put over it. In a fix a change of the file is
            // taken for the fix, and nothing tells the two apart.
            if !fixed && self.written_meanwhile(&file) {
                written.push(file.clone());
                self.pending.retain(|pending| *pending != file);
                continue;
            }
            if let PutBack::Conflict = self.put_back(&file, changed.contains(&file))? {
                conflicts.push(file.clone());
            }
            self.pending.retain(|pending| *pending != file);
            // Restored: its set-aside copy is removed, so that the recovery by hand after a kill
            // in the rest of this loop (`cp -R worktree/. .`) never puts the pre-run bytes over
            // what is already merged. A copy that cannot be removed stays: a recovery that
            // overwrites a merge is better than one that has lost the file.
            drop(fs::remove_file(self.copy(WORKTREE, &file)));
        }
        let fully: Vec<String> = changed
            .iter()
            .filter(|file| !self.partly.contains(file))
            .cloned()
            .collect();
        if !fully.is_empty() {
            self.stage(&fully)?;
        }
        self.done = true;
        if !written.is_empty() {
            // The folder stays: it holds the person's copies, which were not put back.
            return Err(StagedError::NotRestored {
                files: written,
                dir: self.dir.clone(),
                detail: "the file was written by something else during the run".to_owned(),
            });
        }
        fs::remove_dir_all(&self.dir).map_err(|source| StagedError::Io {
            what: format!("{} cannot be removed", self.dir.display()),
            source,
        })?;
        if conflicts.is_empty() {
            Ok(())
        } else {
            Err(StagedError::Conflicts { files: conflicts })
        }
    }

    /// Whether the working-tree file no longer holds the staged content the run left in it.
    fn written_meanwhile(&self, file: &str) -> bool {
        match (
            fs::read(self.on_disk(file)),
            fs::read(self.copy(STAGED, file)),
        ) {
            (Ok(now), Ok(staged)) => now != staged,
            // What cannot be read cannot be put back over safely.
            _ => true,
        }
    }

    fn put_back(&self, file: &str, changed: bool) -> Result<PutBack, StagedError> {
        let disk = self.on_disk(file);
        let original = self.copy(WORKTREE, file);
        if !changed {
            copy(&original, &disk)?;
            return Ok(PutBack::Back);
        }
        let merged = self.copy(MERGED, file);
        if !self.merge(file, &disk, &merged)? {
            copy(&original, &disk)?;
            return Ok(PutBack::Conflict);
        }
        // The working-tree file is still the fixed content, which is what the index takes.
        self.stage(&[file.to_owned()])?;
        copy_permissions(&original, &merged)?;
        copy(&merged, &disk)?;
        Ok(PutBack::Back)
    }

    /// Merges the unstaged copy of `file` into its fixed content, into `out`: true when the two
    /// changes do not touch the same lines.
    fn merge(&self, file: &str, fixed: &Path, out: &Path) -> Result<bool, StagedError> {
        let output = repository::git(&self.root)
            .args(["merge-file", "-p"])
            .arg(fixed)
            .arg(self.copy(STAGED, file))
            .arg(self.copy(WORKTREE, file))
            .output()
            .map_err(|error| StagedError::Command {
                what: file.to_owned(),
                message: format!("cannot be run: {error}"),
            })?;
        // The status is the number of conflicts, at most 127; anything else is a failure.
        match output.status.code() {
            Some(0) => {
                if let Some(parent) = out.parent() {
                    create_dir(parent)?;
                }
                fs::write(out, &output.stdout).map_err(|source| StagedError::Io {
                    what: format!("{} cannot be written", out.display()),
                    source,
                })?;
                Ok(true)
            }
            Some(1..=127) => Ok(false),
            Some(_) | None => Err(StagedError::Command {
                what: file.to_owned(),
                message: format!("merge-file failed{}", first_line(&output.stderr)),
            }),
        }
    }

    fn stage(&self, files: &[String]) -> Result<(), StagedError> {
        self.git_with_paths(&["update-index", "-z", "--stdin"], files)
    }

    /// Runs git with `args`, the `paths` on stdin, separated by NUL: literal paths, never
    /// patterns, and not limited by the length of a command line.
    fn git_with_paths(&self, args: &[&str], paths: &[String]) -> Result<(), StagedError> {
        let what = args.first().copied().unwrap_or("git").to_owned();
        let failed = |message: String| StagedError::Command {
            what: what.clone(),
            message,
        };
        let mut child = repository::git_index(&self.root)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| failed(format!("cannot be run: {error}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            let mut input = Vec::new();
            for path in paths {
                input.extend_from_slice(path.as_bytes());
                input.push(0);
            }
            // A git that stopped reading says why on stderr, which is read below.
            if stdin.write_all(&input).is_err() {}
        }
        let output = child
            .wait_with_output()
            .map_err(|error| failed(format!("cannot be followed: {error}")))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(failed(format!("failed{}", first_line(&output.stderr))))
        }
    }

    /// Puts back every copy not yet put back, then removes the folder. What cannot be put back
    /// keeps the folder.
    fn abandon(&mut self) -> Result<(), StagedError> {
        let mut lost = Vec::new();
        let mut detail = String::new();
        for file in std::mem::take(&mut self.pending) {
            if let Err(error) = copy(&self.copy(WORKTREE, &file), &self.on_disk(&file)) {
                detail = error.to_string();
                lost.push(file);
            }
        }
        if !lost.is_empty() {
            return Err(StagedError::NotRestored {
                files: lost,
                dir: self.dir.clone(),
                detail,
            });
        }
        fs::remove_dir_all(&self.dir).map_err(|source| StagedError::Io {
            what: format!("{} cannot be removed", self.dir.display()),
            source,
        })
    }

    fn on_disk(&self, file: &str) -> PathBuf {
        file.split('/')
            .fold(self.root.clone(), |path, part| path.join(part))
    }

    fn copy(&self, kind: &str, file: &str) -> PathBuf {
        file.split('/')
            .fold(self.dir.join(kind), |path, part| path.join(part))
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        if !self.done
            && let Err(error) = self.abandon()
        {
            // The run is ending with its own error, which cannot carry this one too.
            eprintln!("codebase: {error}");
        }
    }
}

/// git's directory of the working tree at `root`: the one that holds its index.
fn git_dir(root: &Path) -> Result<PathBuf, StagedError> {
    let output = repository::git(root)
        .args(["rev-parse", "--absolute-git-dir"])
        .output()
        .map_err(|error| {
            StagedError::Git(LoadError::Git {
                root: root.to_owned(),
                message: format!("git cannot be run: {error}"),
            })
        })?;
    let text = String::from_utf8(output.stdout)
        .ok()
        .filter(|_| output.status.success());
    text.map(|text| PathBuf::from(text.trim_end_matches(['\n', '\r'])))
        .ok_or_else(|| {
            StagedError::Git(LoadError::Git {
                root: root.to_owned(),
                message: first_line(&output.stderr)
                    .trim_start_matches(": ")
                    .to_owned(),
            })
        })
}

fn create_dir(folder: &Path) -> Result<(), StagedError> {
    fs::create_dir_all(folder).map_err(|source| StagedError::Io {
        what: format!("{} cannot be created", folder.display()),
        source,
    })
}

/// Copies `from` to `to`, permissions included, creating the folders `to` is in. A copy that is
/// to hold the only version of a file is flushed to the disk before this returns, as far as the
/// system lets a file be flushed: a copy that cannot be flushed is still a copy.
fn copy(from: &Path, to: &Path) -> Result<(), StagedError> {
    if let Some(parent) = to.parent() {
        create_dir(parent)?;
    }
    // The selection holds regular files only, but the working tree can change under a run: a
    // copy never follows a link, at either end, so it never writes where it was not pointed.
    for end in [from, to] {
        if fs::symlink_metadata(end).is_ok_and(|meta| meta.is_symlink()) {
            return Err(StagedError::Io {
                what: format!("{} cannot be copied to {}", from.display(), to.display()),
                source: io::Error::other(format!("{} is a link", end.display())),
            });
        }
    }
    fs::copy(from, to).map_err(|source| StagedError::Io {
        what: format!("{} cannot be copied to {}", from.display(), to.display()),
        source,
    })?;
    if let Ok(file) = fs::OpenOptions::new().write(true).open(to)
        && file.sync_all().is_err()
    {
        // Not flushed: the copy is made all the same.
    }
    sync_folders(to);
    Ok(())
}

/// Flushes the folders that hold a copy inside `codebase-staged`, from its own up to the folder
/// itself and the one that holds it: without it a power loss can leave the file out of the
/// folder, after the working-tree file has been replaced. Best effort, as the file's own flush:
/// a folder cannot be opened to be flushed on Windows, and that is no reason to refuse the copy.
fn sync_folders(to: &Path) {
    if !to.components().any(|part| part.as_os_str() == FOLDER) {
        return;
    }
    for folder in to.ancestors().skip(1) {
        if let Ok(opened) = fs::File::open(folder) {
            // Nothing more can be done for a folder that refuses to flush.
            drop(opened.sync_all());
        }
        if folder.file_name().is_some_and(|name| name == FOLDER) {
            // The folder that holds it is flushed with the next step up, then the walk ends.
            if let Some(parent) = folder.parent()
                && let Ok(opened) = fs::File::open(parent)
            {
                drop(opened.sync_all());
            }
            break;
        }
    }
}

fn copy_permissions(from: &Path, to: &Path) -> Result<(), StagedError> {
    fs::metadata(from)
        .and_then(|meta| fs::set_permissions(to, meta.permissions()))
        .map_err(|source| StagedError::Io {
            what: format!("the permissions of {} cannot be set", to.display()),
            source,
        })
}

/// The first line of what git printed on stderr, ready to append to a message, or empty.
fn first_line(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .next()
        .map_or_else(String::new, |line| format!(": {line}"))
}
