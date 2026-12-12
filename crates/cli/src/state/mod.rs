// Local state management: paths, config, queue, audit
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub fn root(input: &Path) -> io::Result<PathBuf> {
    let start = input.canonicalize()?;
    let start = if start.is_file() {
        start.parent().map(Path::to_path_buf).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "input has no parent directory")
        })?
    } else {
        start
    };
    let home = dirs::home_dir().and_then(|path| path.canonicalize().ok());
    Ok(start
        .ancestors()
        // A new folder must not inherit tracking from the entire home directory.
        .take_while(|path| *path == start || home.as_deref() != Some(*path))
        .find(|p| p.join(".git").exists() || is_tracked(p))
        .map(Path::to_path_buf)
        // Non-Git directories are first-class projects too. Git contributes
        // optional evidence and submission-gate data when it is available.
        .unwrap_or(start))
}

/// Resolve a folder being explicitly enrolled. Git checkouts stay grouped at
/// their repository root; standalone folders are independent projects even
/// when they are nested inside another tracked standalone folder.
pub fn tracking_root(input: &Path) -> io::Result<PathBuf> {
    let start = input.canonicalize()?;
    let start = if start.is_file() {
        start.parent().map(Path::to_path_buf).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "input has no parent directory")
        })?
    } else {
        start
    };
    let home = dirs::home_dir().and_then(|path| path.canonicalize().ok());
    Ok(start
        .ancestors()
        .take_while(|path| *path == start || home.as_deref() != Some(*path))
        .find(|path| path.join(".git").exists())
        .map(Path::to_path_buf)
        .unwrap_or(start))
}

/// Describe how a folder will be grouped for tracking in CLI onboarding.
pub fn tracking_scope(root: &Path) -> &'static str {
    if root.join(".git").exists() {
        "Git project"
    } else {
        "standalone folder"
    }
}

/// Keep the project-local credential file out of Git without editing a
/// project's shared `.gitignore`.
pub fn exclude_local_config(root: &Path) -> io::Result<()> {
    let tracked = Command::new("git")
        .args(["ls-files", "--error-unmatch", "--", ".hackai.cfg"])
        .current_dir(root)
        .output();
    let tracked = match tracked {
        Ok(output) => output,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if tracked.status.success() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            ".hackai.cfg is tracked by Git; refusing to write credentials. Remove it from the index and rotate any key already committed.",
        ));
    }
    let output = Command::new("git")
        .args(["rev-parse", "--git-path", "info/exclude"])
        .current_dir(root)
        .output();
    let output = match output {
        Ok(output) => output,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !output.status.success() {
        return Ok(());
    }
    let git_path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if git_path.is_empty() {
        return Ok(());
    }
    let path = PathBuf::from(&git_path);
    let path = if path.is_absolute() {
        path
    } else {
        root.join(path)
    };
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Git's private exclude file must be a regular file; refusing to follow a link",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut options = fs::OpenOptions::new();
    options.read(true).create(true).append(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&path)?;
    if !path_matches_open_file(&path, &file)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Git's private exclude file changed while it was being opened",
        ));
    }
    let metadata = file.metadata()?;
    if !metadata.is_file() || has_multiple_links(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Git's private exclude file must be a single-link regular file",
        ));
    }
    if metadata.len() > 1_048_576 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Git's private exclude file exceeds the 1 MiB limit",
        ));
    }
    let mut existing = Vec::with_capacity(metadata.len() as usize);
    file.try_clone()?
        .take(1_048_577)
        .read_to_end(&mut existing)?;
    if existing.len() > 1_048_576 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Git's private exclude file exceeds the 1 MiB limit",
        ));
    }
    let existing = String::from_utf8_lossy(&existing);
    if existing.lines().any(|line| line.trim() == ".hackai.cfg") {
        return Ok(());
    }
    if !existing.is_empty() && !existing.ends_with('\n') {
        writeln!(file)?;
    }
    writeln!(
        file,
        "# Keep HackAI's project-local API key private\n.hackai.cfg"
    )
}

pub fn state_dir(root: &Path) -> PathBuf {
    let dot_git = root.join(".git");
    if let Ok(metadata) = fs::symlink_metadata(&dot_git) {
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            return dot_git.join("hackai");
        }
        if metadata.is_file()
            && !metadata.file_type().is_symlink()
            && let Some(gitdir) = linked_worktree_git_dir(root, &dot_git)
        {
            return gitdir.join("hackai");
        }
    }
    root.join(".hackai")
}

fn linked_worktree_git_dir(root: &Path, dot_git: &Path) -> Option<PathBuf> {
    let contents =
        String::from_utf8(read_regular_file_limited(dot_git, 4_096, "Git metadata").ok()?).ok()?;
    let gitdir = Path::new(contents.trim().strip_prefix("gitdir:")?.trim());
    let gitdir = if gitdir.is_absolute() {
        gitdir.to_path_buf()
    } else {
        root.join(gitdir)
    };
    let gitdir_meta = fs::symlink_metadata(&gitdir).ok()?;
    if !gitdir_meta.is_dir() || gitdir_meta.file_type().is_symlink() {
        return None;
    }
    if !regular_file(&gitdir.join("HEAD")) {
        return None;
    }
    let backlink = gitdir.join("gitdir");
    let commondir_file = gitdir.join("commondir");
    if regular_file(&backlink) && regular_file(&commondir_file) {
        let expected_backlink = dot_git.canonicalize().ok()?;
        let backlink_path = PathBuf::from(
            String::from_utf8(read_regular_file_limited(&backlink, 4_096, "Git backlink").ok()?)
                .ok()?
                .trim(),
        );
        if backlink_path.canonicalize().ok()? != expected_backlink {
            return None;
        }
        let commondir = Path::new(
            String::from_utf8(
                read_regular_file_limited(&commondir_file, 4_096, "Git common-dir metadata")
                    .ok()?,
            )
            .ok()?
            .trim(),
        )
        .to_path_buf();
        let commondir = if commondir.is_absolute() {
            commondir
        } else {
            gitdir.join(commondir)
        };
        let common_meta = fs::symlink_metadata(&commondir).ok()?;
        if !common_meta.is_dir()
            || common_meta.file_type().is_symlink()
            || !regular_file(&commondir.join("HEAD"))
        {
            return None;
        }
        return gitdir.canonicalize().ok();
    }

    if !is_submodule_gitdir(&gitdir) {
        return None;
    }
    let config = gitdir.join("config");
    if !regular_file(&config) {
        return None;
    }
    if fs::metadata(&config).ok()?.len() > 65_536 {
        return None;
    }
    let output = Command::new("git")
        .args(["config", "--file"])
        .arg(config)
        .args(["--get", "core.worktree"])
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.len() > 32_768 {
        return None;
    }
    let worktree = String::from_utf8(output.stdout).ok()?;
    let worktree = Path::new(worktree.trim());
    let worktree = if worktree.is_absolute() {
        worktree.to_path_buf()
    } else {
        gitdir.join(worktree)
    };
    if worktree.canonicalize().ok()? != root.canonicalize().ok()? {
        return None;
    }
    gitdir.canonicalize().ok()
}

fn regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
}

fn is_submodule_gitdir(gitdir: &Path) -> bool {
    gitdir.ancestors().any(|ancestor| {
        ancestor.file_name().is_some_and(|name| name == ".git")
            && gitdir.starts_with(ancestor.join("modules"))
            && ancestor.join("modules").is_dir()
    })
}

/// Create and protect HackAI's per-project state directory. It contains local
/// feedback, event metadata, and queued upload payloads.
pub fn ensure_state_directory(root: &Path) -> io::Result<PathBuf> {
    let directory = state_dir(root);
    ensure_private_directory(&directory)?;
    Ok(directory)
}

pub(crate) fn ensure_state_subdirectory(root: &Path, components: &[&str]) -> io::Result<PathBuf> {
    let mut directory = ensure_state_directory(root)?;
    for component in components {
        let mut path_components = Path::new(component).components();
        if !matches!(
            path_components.next(),
            Some(std::path::Component::Normal(_))
        ) || path_components.next().is_some()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid state directory component",
            ));
        }
        directory.push(component);
        match fs::symlink_metadata(&directory) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "HackAI state subdirectory must be a real directory",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match fs::create_dir(&directory) {
                    Ok(()) => {}
                    Err(create_error) if create_error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(create_error) => return Err(create_error),
                }
                let metadata = fs::symlink_metadata(&directory)?;
                if metadata.file_type().is_symlink() || !metadata.is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "HackAI state subdirectory changed while it was being created",
                    ));
                }
            }
            Err(error) => return Err(error),
        }
        #[cfg(unix)]
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
    }
    Ok(directory)
}

/// Write a state file by replacing the directory entry instead of following
/// a pre-existing symlink planted inside a project checkout.
pub fn write_state_file(root: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    if name.is_empty() || Path::new(name).components().count() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid state filename",
        ));
    }
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let directory = ensure_state_directory(root)?;
    let destination = directory.join(name);
    let (temporary, mut file) = loop {
        let suffix = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temporary = directory.join(format!(".{name}.{}.{}.tmp", std::process::id(), suffix));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&temporary) {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    if let Err(error) = replace_file(&temporary, &destination) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

/// Append to a local state log while refusing a pre-existing symlink target.
pub fn append_state_file(root: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    if name.is_empty() || Path::new(name).components().count() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid state filename",
        ));
    }
    let directory = ensure_state_directory(root)?;
    let path = directory.join(name);
    let mut file = open_state_file_locked(&directory, name, false)?;
    let size = file.metadata()?.len();
    if size.saturating_add(bytes.len() as u64) > MAX_EVENT_LOG_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "HackAI event log exceeds the 512 MiB limit; sync existing records before continuing",
        ));
    }
    let current = fs::symlink_metadata(&path)?;
    let opened = file.metadata()?;
    if current.file_type().is_symlink() || !current.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "HackAI state log must be a regular file",
        ));
    }
    if !path_matches_open_file(&path, &file)? || has_multiple_links(&opened) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "HackAI state log changed while it was being opened",
        ));
    }
    file.write_all(bytes)
}

fn open_state_file_locked(directory: &Path, name: &str, nonblocking: bool) -> io::Result<fs::File> {
    let path = directory.join(name);
    for _ in 0..3 {
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "HackAI state log must be a regular file",
                ));
            }
            Ok(metadata) => Some(metadata),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let mut options = fs::OpenOptions::new();
        options.write(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = if metadata.is_some() {
            options.open(&path)
        } else {
            options.create_new(true).open(&path)
        };
        let file = match file {
            Ok(file) => file,
            Err(error) if metadata.is_none() && error.kind() == io::ErrorKind::AlreadyExists => {
                continue;
            }
            Err(error) => return Err(error),
        };
        if metadata.is_some() {
            if !path_matches_open_file(&path, &file)? {
                continue;
            }
            let opened = file.metadata()?;
            if has_multiple_links(&opened) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "HackAI state log must not be a hard link",
                ));
            }
        }
        if nonblocking {
            match file.try_lock() {
                Ok(()) => {}
                Err(fs::TryLockError::WouldBlock) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "another sync is already running for this project",
                    ));
                }
                Err(fs::TryLockError::Error(error)) => return Err(error),
            }
        } else {
            file.lock()?;
        }
        let current = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "HackAI state log must be a regular file",
                ));
            }
            Ok(metadata) => metadata,
            Err(error) => return Err(error),
        };
        let opened = file.metadata()?;
        if current.file_type().is_symlink() || !current.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "HackAI state log must be a regular file",
            ));
        }
        if !path_matches_open_file(&path, &file)? || has_multiple_links(&opened) {
            continue;
        }
        return Ok(file);
    }
    Err(io::Error::new(
        io::ErrorKind::WouldBlock,
        "HackAI state log changed repeatedly while opening",
    ))
}

pub(crate) fn path_matches_open_file(path: &Path, file: &fs::File) -> io::Result<bool> {
    #[cfg(unix)]
    {
        let path_metadata = fs::metadata(path)?;
        let file_metadata = file.metadata()?;
        Ok(
            path_metadata.dev() == file_metadata.dev()
                && path_metadata.ino() == file_metadata.ino(),
        )
    }
    #[cfg(not(unix))]
    {
        let path_metadata = fs::metadata(path)?;
        let file_metadata = file.metadata()?;
        Ok(path_metadata.len() == file_metadata.len()
            && path_metadata.modified().ok() == file_metadata.modified().ok())
    }
}

#[cfg(unix)]
fn has_multiple_links(metadata: &fs::Metadata) -> bool {
    metadata.nlink() != 1
}

#[cfg(not(unix))]
fn has_multiple_links(_metadata: &fs::Metadata) -> bool {
    false
}

fn ensure_private_directory(directory: &Path) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let metadata = fs::symlink_metadata(directory)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "HackAI state path must be a real directory",
        ));
    }
    #[cfg(unix)]
    fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

pub(crate) fn read_regular_file_limited(
    path: &Path,
    limit: u64,
    label: &str,
) -> io::Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{label} must be a regular file"),
        ));
    }
    if metadata.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} exceeds the size limit"),
        ));
    }
    if has_multiple_links(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{label} must not be a hard link"),
        ));
    }
    let file = fs::File::open(path)?;
    if !path_matches_open_file(path, &file)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{label} changed while it was being opened"),
        ));
    }
    let current_metadata = fs::symlink_metadata(path)?;
    if current_metadata.file_type().is_symlink() || !current_metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{label} must be a regular file"),
        ));
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} exceeds the size limit"),
        ));
    }
    Ok(bytes)
}

/// Replace a completed temporary file. Unix rename replaces an existing
/// destination atomically; Windows requires moving the old destination aside
/// first, with rollback if installing the new file fails.
pub fn replace_file(temporary: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(not(windows))]
    {
        fs::rename(temporary, destination)
    }
    #[cfg(windows)]
    {
        match fs::rename(temporary, destination) {
            Ok(()) => Ok(()),
            Err(rename_error) if fs::symlink_metadata(destination).is_ok() => {
                let backup = temporary.with_extension("backup");
                fs::rename(destination, &backup).map_err(|backup_error| {
                    io::Error::other(format!(
                        "could not replace {}: {rename_error}; could not stage previous file: {backup_error}",
                        destination.display()
                    ))
                })?;
                match fs::rename(temporary, destination) {
                    Ok(()) => {
                        let _ = fs::remove_file(backup);
                        Ok(())
                    }
                    Err(install_error) => match fs::rename(&backup, destination) {
                        Ok(()) => Err(install_error),
                        Err(rollback_error) => Err(io::Error::other(format!(
                            "could not install {}: {install_error}; could not restore previous file: {rollback_error}",
                            destination.display()
                        ))),
                    },
                }
            }
            Err(error) => Err(error),
        }
    }
}

pub fn is_tracked(root: &Path) -> bool {
    matches!(read_state_file_limited(root, "tracked", 16), Ok(Some(_)))
}

const UPLOAD_CONSENT_FILE: &str = "server-upload-consent";
const UPLOAD_AUTHORIZED_FILE: &str = "server-upload-authorized";
const MAX_BACKGROUND_PROJECTS_BYTES: u64 = 1_048_576;
const MAX_BACKGROUND_PROJECTS: usize = 10_000;
const MAX_DISCOVERED_TRANSCRIPTS: usize = 10_000;
const MAX_TRANSCRIPT_DISCOVERY_DEPTH: usize = 32;
pub const MAX_TRANSCRIPT_FILE_BYTES: u64 = 268_435_456;
const MAX_SYNC_QUEUE_BYTES: u64 = 134_217_728;
const MAX_SYNC_QUEUE_ITEMS: usize = 10_000;
const MAX_EVENT_LOG_BYTES: u64 = 536_870_912;
const MAX_ANNOTATIONS_BYTES: u64 = 4_194_304;
const MAX_DERIVED_EPISODES_BYTES: u64 = 67_108_864;
const MAX_TOKEN_USAGE_BYTES: u64 = 4_194_304;

/// Read a harness transcript with a fixed memory bound and reject symlinks.
pub fn read_transcript_file(path: &Path) -> io::Result<String> {
    String::from_utf8(read_regular_file_limited(
        path,
        MAX_TRANSCRIPT_FILE_BYTES,
        "transcript",
    )?)
    .map_err(io::Error::other)
}

pub fn server_upload_consented(root: &Path) -> bool {
    read_state_file_limited(root, UPLOAD_CONSENT_FILE, 16)
        .is_ok_and(|value| value.is_some_and(|bytes| bytes.as_slice() == b"yes\n"))
}

fn background_projects_file() -> io::Result<PathBuf> {
    let base = dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "user data directory not found"))?;
    Ok(base.join("hackai").join("background-projects.json"))
}

pub fn background_projects() -> io::Result<Vec<PathBuf>> {
    let file = background_projects_file()?;
    let parent = file
        .parent()
        .ok_or_else(|| io::Error::other("background registry has no parent"))?;
    ensure_background_directory(parent)?;
    let bytes = match read_regular_file_limited(
        &file,
        MAX_BACKGROUND_PROJECTS_BYTES,
        "background project registry",
    ) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let projects: Vec<PathBuf> = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    validate_background_projects(projects)
}

fn validate_background_projects(projects: Vec<PathBuf>) -> io::Result<Vec<PathBuf>> {
    if projects.len() > MAX_BACKGROUND_PROJECTS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "background project registry contains too many entries",
        ));
    }
    let mut unique = std::collections::HashSet::with_capacity(projects.len());
    for project in &projects {
        if !project.is_absolute() || project.as_os_str().len() > 32_768 || !unique.insert(project) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "background project registry contains an invalid path",
            ));
        }
    }
    Ok(projects)
}

pub fn register_background_project(root: &Path) -> io::Result<bool> {
    let root = root.canonicalize()?;
    with_background_registry_lock(|| {
        let mut projects = background_projects()?;
        let added = !projects.contains(&root);
        if added {
            projects.push(root);
        }
        write_background_projects(projects)?;
        Ok(added)
    })
}

pub fn unregister_background_project(root: &Path) -> io::Result<Vec<PathBuf>> {
    with_background_registry_lock(|| {
        let projects = without_background_project(background_projects()?, root)?;
        write_background_projects(projects.clone())?;
        Ok(projects)
    })
}

fn with_background_registry_lock<T>(action: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let file = background_projects_file()?;
    let parent = file
        .parent()
        .ok_or_else(|| io::Error::other("background registry has no parent"))?;
    ensure_background_directory(parent)?;
    let lock_path = file.with_extension("lock");
    let name = lock_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid registry lock name"))?;
    let lock = open_state_file_locked(parent, name, false)?;
    let result = action();
    drop(lock);
    result
}

fn without_background_project(projects: Vec<PathBuf>, root: &Path) -> io::Result<Vec<PathBuf>> {
    let root = match root.canonicalize() {
        Ok(root) => root,
        // A removed project can only be present as its former absolute,
        // canonical path in this registry. Keep it removable after deletion.
        Err(error) if error.kind() == io::ErrorKind::NotFound && root.is_absolute() => {
            root.to_path_buf()
        }
        Err(error) => return Err(error),
    };
    Ok(projects
        .into_iter()
        .filter(|project| project != &root)
        .collect())
}

fn write_background_projects(projects: Vec<PathBuf>) -> io::Result<()> {
    let projects = validate_background_projects(projects)?;
    let file = background_projects_file()?;
    let parent = file
        .parent()
        .ok_or_else(|| io::Error::other("background registry has no parent"))?;
    ensure_background_directory(parent)?;
    let bytes = serde_json::to_vec(&projects).map_err(io::Error::other)?;
    if bytes.len() as u64 > MAX_BACKGROUND_PROJECTS_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "background project registry exceeds the size limit",
        ));
    }
    let temporary = file.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.open(&temporary)?;
    if let Err(error) = output.write_all(&bytes).and_then(|()| output.sync_all()) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    drop(output);
    if let Err(error) = replace_file(&temporary, &file) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

fn ensure_background_directory(directory: &Path) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let metadata = fs::symlink_metadata(directory)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "background project registry directory must be a real directory",
        ));
    }
    #[cfg(unix)]
    fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

pub fn write_server_upload_consent(root: &Path, consented: bool) -> io::Result<()> {
    write_state_file(
        root,
        UPLOAD_CONSENT_FILE,
        if consented { b"yes\n" } else { b"no\n" },
    )
}

pub fn mark_server_upload_authorized(root: &Path) -> io::Result<()> {
    write_state_file(root, UPLOAD_AUTHORIZED_FILE, b"authorized\n")
}

pub fn clear_server_upload_authorization(root: &Path) -> io::Result<()> {
    match fs::remove_file(state_dir(root).join(UPLOAD_AUTHORIZED_FILE)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TrackerConfig {
    pub checkpoint_turn_interval: u16,
}
impl Default for TrackerConfig {
    fn default() -> Self {
        Self {
            checkpoint_turn_interval: 5,
        }
    }
}

pub fn tracker_config(root: &Path) -> io::Result<TrackerConfig> {
    let config = match read_state_file_limited(root, "config.json", 65_536)? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
        None => TrackerConfig::default(),
    };
    if !(5..=100).contains(&config.checkpoint_turn_interval) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "checkpoint_turn_interval must be between 5 and 100",
        ));
    }
    Ok(config)
}

pub fn write_config(root: &Path, config: &TrackerConfig) -> io::Result<()> {
    write_state_file(
        root,
        "config.json",
        &serde_json::to_vec_pretty(config).map_err(io::Error::other)?,
    )
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct CheckpointState {
    pub turns_since_nudge: u16,
    pub last_nudge_unix: u64,
}

pub fn read_checkpoint_state(root: &Path) -> io::Result<CheckpointState> {
    let state = match read_state_file_limited(root, "checkpoint-state.json", 65_536)? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
        None => CheckpointState::default(),
    };
    Ok(state)
}

pub fn write_checkpoint_state(root: &Path, state: &CheckpointState) -> io::Result<()> {
    write_state_file(
        root,
        "checkpoint-state.json",
        &serde_json::to_vec(state).map_err(io::Error::other)?,
    )
}

/// Cursor tracking for append-only local logs. Each cursor advances only after
/// the server acknowledges the corresponding sync snapshot.
/// Stored as byte offset to handle partial line writes correctly.
#[derive(Debug, Deserialize, Serialize, Default)]
pub struct EventLogCursors {
    #[serde(default)]
    pub prompt: EventLogPosition,
    #[serde(default)]
    pub harness: EventLogPosition,
    #[serde(default)]
    pub feedback: EventLogPosition,
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct EventLogPosition {
    offset: usize,
    anchor: String,
}

pub fn read_event_log_cursors(root: &Path) -> io::Result<EventLogCursors> {
    match read_state_file_limited(root, "event-log-cursors.json", 65_536)? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        None => Ok(EventLogCursors::default()),
    }
}

fn read_state_file_limited(root: &Path, name: &str, limit: u64) -> io::Result<Option<Vec<u8>>> {
    if name.is_empty() || Path::new(name).components().count() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid state filename",
        ));
    }
    let directory = state_dir(root);
    let directory_metadata = match fs::symlink_metadata(&directory) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "HackAI state path must be a real directory",
            ));
        }
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    #[cfg(unix)]
    if directory_metadata.permissions().mode() & 0o077 != 0 {
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = directory_metadata;

    let path = directory.join(name);
    match read_regular_file_limited(&path, limit, "HackAI state file") {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn read_state_bytes(root: &Path, name: &str, limit: u64) -> io::Result<Option<Vec<u8>>> {
    read_state_file_limited(root, name, limit)
}

pub fn write_event_log_cursors(root: &Path, cursors: &EventLogCursors) -> io::Result<()> {
    let bytes = serde_json::to_vec(cursors).map_err(io::Error::other)?;
    write_state_file(root, "event-log-cursors.json", &bytes)
}

/// Only acknowledge newline-terminated records. If the acknowledged boundary
/// changed during truncation or rotation, restart from the beginning.
pub fn read_event_log_since(
    repo_root: &Path,
    name: &str,
    cursor: &EventLogPosition,
) -> io::Result<(Vec<Value>, EventLogPosition)> {
    if name.is_empty() || Path::new(name).components().count() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid event log filename",
        ));
    }
    let content =
        read_state_file_limited(repo_root, name, MAX_EVENT_LOG_BYTES)?.unwrap_or_default();
    let anchor = |offset: usize| {
        format!(
            "{:x}",
            Sha256::digest(&content[offset.saturating_sub(256)..offset])
        )
    };
    let start = if cursor.offset <= content.len() && cursor.anchor == anchor(cursor.offset) {
        cursor.offset
    } else {
        0
    };
    let end = content[start..]
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(start, |position| start + position + 1);
    let mut events = Vec::new();
    let mut skipped = 0_usize;
    for line in content[start..end].split(|&byte| byte == b'\n') {
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match serde_json::from_slice::<Value>(line) {
            Ok(event) if event.is_object() => events.push(event),
            _ => skipped += 1,
        }
    }
    if skipped > 0 {
        eprintln!("Skipped {skipped} malformed record(s) in {name}.");
    }
    Ok((
        events,
        EventLogPosition {
            offset: end,
            anchor: anchor(end),
        },
    ))
}

/// Store a short agent-authored coaching note requested by the user. Unlike
/// transcripts, this is an explicit opt-in export artifact and is bounded at
/// write time so it cannot become a covert prompt log.
pub fn feedback_enabled(root: &Path) -> bool {
    matches!(
        read_state_file_limited(root, "feedback-disabled", 16),
        Ok(None)
    )
}

pub fn write_user_feedback(root: &Path, feedback: &str) -> io::Result<()> {
    write_checkpoint_feedback(root, feedback, None)
}

pub fn write_checkpoint_feedback(
    root: &Path,
    feedback: &str,
    annotation: Option<&Annotation<'_>>,
) -> io::Result<()> {
    if !feedback_enabled(root) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "feedback is disabled for this repository",
        ));
    }
    let feedback = feedback.trim();
    if feedback.is_empty() || feedback.split_whitespace().count() > 50 || feedback.len() > 600 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "feedback must contain 1 through 50 words",
        ));
    }
    if feedback.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "feedback must not contain control characters",
        ));
    }
    let record = serde_json::json!({
        "recorded_at_unix_ms": now_millis()?,
        "feedback": feedback,
        "annotation_label": annotation.map(|value| value.label),
        "annotation_events": annotation.map_or(&[][..], |value| value.evidence),
    });
    let mut line = serde_json::to_vec(&record).map_err(io::Error::other)?;
    line.push(b'\n');
    append_state_file(root, "user-feedback.jsonl", &line)
}

fn now_millis() -> io::Result<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)
        .and_then(|duration| i64::try_from(duration.as_millis()).map_err(io::Error::other))
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct OfflineQueueItem {
    pub id: String,
    pub repo_root: String,
    pub project_name: String,
    pub payload: crate::api::SyncPayload,
    pub created_at: u64,
    pub attempts: u32,
    #[serde(default)]
    pub next_attempt_at: u64,
    #[serde(default)]
    pub destination: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct SignedQueue<T> {
    items: T,
    mac: String,
    #[serde(default)]
    local_key: bool,
}

fn queue_path(root: &Path) -> PathBuf {
    state_dir(root).join("sync_queue.json")
}

pub fn read_queue(root: &Path) -> io::Result<Vec<OfflineQueueItem>> {
    let Some(bytes) = read_state_file_limited(root, "sync_queue.json", MAX_SYNC_QUEUE_BYTES)?
    else {
        return Ok(Vec::new());
    };
    let content = String::from_utf8(bytes).map_err(io::Error::other)?;
    let queue: SignedQueue<&serde_json::value::RawValue> =
        serde_json::from_str(&content).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("sync queue is corrupt or uses the legacy unsigned format: {error}"),
            )
        })?;
    let payload = compact_queue_json(queue.items.get());
    if payload == b"[]" {
        return Ok(Vec::new());
    }
    let key = if queue.local_key {
        read_queue_key(root)?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "sync queue integrity key is missing",
            )
        })?
    } else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "this offline queue uses the retired system-keychain format; it was left untouched. Run `hackai queue clear` to discard it, then sync again",
        ));
    };
    let expected = queue_mac(&key, &payload);
    if !constant_time_eq(queue.mac.as_bytes(), expected.as_bytes()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "sync queue integrity check failed",
        ));
    }
    count_queue_items(queue.items.get())?;
    serde_json::from_str(queue.items.get()).map_err(io::Error::other)
}

fn write_queue(root: &Path, queue: &[OfflineQueueItem]) -> io::Result<()> {
    if queue.len() > MAX_SYNC_QUEUE_ITEMS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "sync queue exceeds the 10,000 snapshot limit; existing snapshots were left untouched",
        ));
    }
    if queue.is_empty() {
        return match fs::remove_file(queue_path(root)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    }
    let payload = serde_json::to_vec(queue).map_err(io::Error::other)?;
    let signed = SignedQueue {
        items: queue.to_vec(),
        mac: queue_mac(&local_queue_key(root)?, &payload),
        local_key: true,
    };
    let bytes = serde_json::to_vec_pretty(&signed).map_err(io::Error::other)?;
    if bytes.len() as u64 > MAX_SYNC_QUEUE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "sync queue exceeds the 128 MiB limit; existing snapshots were left untouched",
        ));
    }
    write_state_file(root, "sync_queue.json", &bytes)
}

fn count_queue_items(items_json: &str) -> io::Result<usize> {
    use serde::de::{Deserializer, IgnoredAny, SeqAccess, Visitor};
    use std::fmt;

    struct Counter<'a>(&'a mut usize);
    impl<'de> Visitor<'de> for Counter<'_> {
        type Value = ();

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("an array of queued sync snapshots")
        }

        fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
        where
            A: SeqAccess<'de>,
        {
            while sequence.next_element::<IgnoredAny>()?.is_some() {
                *self.0 += 1;
                if *self.0 > MAX_SYNC_QUEUE_ITEMS {
                    return Err(serde::de::Error::custom(
                        "sync queue exceeds the 10,000 snapshot limit",
                    ));
                }
            }
            Ok(())
        }
    }

    let mut count = 0;
    let mut deserializer = serde_json::Deserializer::from_str(items_json);
    deserializer
        .deserialize_seq(Counter(&mut count))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    deserializer
        .end()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(count)
}

pub fn acquire_sync_lock(root: &Path) -> io::Result<fs::File> {
    let directory = ensure_state_directory(root)?;
    open_state_file_locked(&directory, "sync.lock", true)
}

/// Ask the existing device worker to sync this project soon after an
/// annotation. The marker contains no transcript or annotation content.
pub fn request_background_sync(root: &Path) -> io::Result<()> {
    let directory = ensure_state_directory(root)?;
    let _lock = open_state_file_locked(&directory, "sync-request.lock", false)?;
    write_state_file(root, "sync-request", b"1\n")
}

/// Consume a pending sync request atomically with writers.
pub fn take_background_sync_request(root: &Path) -> io::Result<bool> {
    let directory = ensure_state_directory(root)?;
    let _lock = open_state_file_locked(&directory, "sync-request.lock", false)?;
    let marker = directory.join("sync-request");
    match read_regular_file_limited(&marker, 8, "background sync request") {
        Ok(_) => {
            fs::remove_file(marker)?;
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn with_queue_lock<T>(root: &Path, action: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let directory = ensure_state_directory(root)?;
    let lock = open_state_file_locked(&directory, "sync_queue.lock", false)?;
    let result = action();
    drop(lock);
    result
}

pub fn clear_queue(root: &Path) -> io::Result<()> {
    with_queue_lock(root, || write_queue(root, &[]))
}

pub enum QueueResult {
    Uploaded,
    Retry { attempts: u32, next_attempt_at: u64 },
}

fn reconcile_queue(
    queue: &mut Vec<OfflineQueueItem>,
    results: &std::collections::HashMap<String, QueueResult>,
) {
    queue.retain_mut(|item| match results.get(&item.id) {
        Some(QueueResult::Uploaded) => false,
        Some(QueueResult::Retry {
            attempts,
            next_attempt_at,
        }) => {
            item.attempts = item.attempts.max(*attempts);
            item.next_attempt_at = item.next_attempt_at.max(*next_attempt_at);
            true
        }
        None => true,
    });
}

pub fn apply_queue_results(
    root: &Path,
    results: &std::collections::HashMap<String, QueueResult>,
) -> io::Result<Vec<OfflineQueueItem>> {
    with_queue_lock(root, || {
        let mut queue = read_queue(root)?;
        if !results.is_empty() && !queue.is_empty() {
            reconcile_queue(&mut queue, results);
            write_queue(root, &queue)?;
        }
        Ok(queue)
    })
}

fn compact_queue_json(json: &str) -> Vec<u8> {
    let mut inside_string = false;
    let mut escaped = false;
    json.bytes()
        .filter(|&byte| {
            if inside_string {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    inside_string = false;
                }
                true
            } else {
                inside_string = byte == b'"';
                !byte.is_ascii_whitespace()
            }
        })
        .collect()
}

pub fn queue_destination(server: &str, token: &str) -> String {
    format!(
        "{:x}",
        Sha256::digest(format!("{server}\n{token}").as_bytes())
    )
}

fn read_queue_key(root: &Path) -> io::Result<Option<Vec<u8>>> {
    let Some(key) = read_state_file_limited(root, "sync-queue.key", 72)? else {
        return Ok(None);
    };
    if key.len() != 72 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "sync queue key has an invalid size",
        ));
    }
    if !key.iter().all(u8::is_ascii_graphic) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "sync queue key contains invalid bytes",
        ));
    }
    Ok(Some(key))
}

fn local_queue_key(root: &Path) -> io::Result<Vec<u8>> {
    if let Some(key) = read_queue_key(root)? {
        return Ok(key);
    }
    let directory = ensure_state_directory(root)?;
    let path = directory.join("sync-queue.key");
    let key = format!("{}{}", Uuid::new_v4(), Uuid::new_v4()).into_bytes();
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            return read_state_file_limited(root, "sync-queue.key", 72)?.ok_or(error);
        }
        Err(error) => return Err(error),
    };
    std::io::Write::write_all(&mut file, &key)?;
    file.sync_all()?;
    Ok(key)
}

fn queue_mac(key: &[u8], payload: &[u8]) -> String {
    const BLOCK: usize = 64;
    let mut padded_key = [0_u8; BLOCK];
    let source = if key.len() > BLOCK {
        Sha256::digest(key).to_vec()
    } else {
        key.to_vec()
    };
    padded_key[..source.len()].copy_from_slice(&source);
    let inner_key: Vec<u8> = padded_key.iter().map(|byte| byte ^ 0x36).collect();
    let outer_key: Vec<u8> = padded_key.iter().map(|byte| byte ^ 0x5c).collect();
    let mut inner = Sha256::new();
    inner.update(&inner_key);
    inner.update(payload);
    let mut outer = Sha256::new();
    outer.update(&outer_key);
    outer.update(inner.finalize());
    format!("{:x}", outer.finalize())
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0_u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

pub fn enqueue_sync(
    root: &Path,
    repo_root: &Path,
    payload: crate::api::SyncPayload,
    destination: Option<String>,
) -> io::Result<()> {
    let project_name = repo_root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string();
    let item = OfflineQueueItem {
        id: uuid::Uuid::new_v4().to_string(),
        repo_root: repo_root.display().to_string(),
        project_name,
        payload,
        created_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs(),
        attempts: 0,
        next_attempt_at: 0,
        destination,
    };
    with_queue_lock(root, || {
        let mut queue = read_queue(root)?;
        queue.push(item);
        write_queue(root, &queue)
    })
}

/// Bind snapshots created before credentials were available to the account
/// selected for this same project. They remain signed locally until then.
pub fn bind_unbound_queue(root: &Path, destination: &str) -> io::Result<usize> {
    with_queue_lock(root, || {
        let mut queue = read_queue(root)?;
        let mut bound = 0;
        for item in &mut queue {
            if item.destination.is_none() && Path::new(&item.repo_root) == root {
                item.destination = Some(destination.to_owned());
                bound += 1;
            }
        }
        if bound > 0 {
            write_queue(root, &queue)?;
        }
        Ok(bound)
    })
}

pub fn audit(root: &Path, action: &str) -> io::Result<()> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    append_state_file(
        root,
        "audit.jsonl",
        format!("{{\"time\":{seconds},\"action\":\"{action}\"}}\n").as_bytes(),
    )
}

pub fn safe_terminal(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if let Some(&next) = chars.peek() {
                if next == '[' {
                    chars.next();
                    for inner in chars.by_ref() {
                        if ('@'..='~').contains(&inner) {
                            break;
                        }
                    }
                } else if next == ']' {
                    chars.next();
                    let mut prev = ' ';
                    for inner in chars.by_ref() {
                        if inner == '\u{07}' || (prev == '\u{1b}' && inner == '\\') {
                            break;
                        }
                        prev = inner;
                    }
                } else {
                    chars.next();
                }
            }
        } else if !c.is_control() {
            output.push(c);
        }
    }
    output
}

#[derive(Deserialize)]
struct LocalAnnotationFile {
    #[serde(alias = "window")]
    session_key: String,
    label: String,
    evidence: serde_json::Value,
}

pub fn read_local_annotations(repo_root: &Path) -> io::Result<Vec<serde_json::Value>> {
    let Some(bytes) =
        read_state_file_limited(repo_root, "annotations.jsonl", MAX_ANNOTATIONS_BYTES)?
    else {
        return Ok(Vec::new());
    };
    let content = String::from_utf8(bytes).map_err(io::Error::other)?;
    Ok(content
        .lines()
        .filter_map(|line| serde_json::from_str::<LocalAnnotationFile>(line).ok())
        .filter_map(|a| {
            let evidence = match a.evidence {
                serde_json::Value::String(value) => value,
                value @ serde_json::Value::Array(_) => value.to_string(),
                _ => return None,
            };
            if evidence.trim().is_empty() || evidence.len() > 1024 {
                return None;
            }
            Some(serde_json::json!({
                "session_key": a.session_key,
                "label": a.label,
                "evidence": evidence,
            }))
        })
        .collect())
}

pub fn read_token_usage(root: &Path) -> io::Result<Vec<hackai_schema::SessionTokenUsage>> {
    match read_state_file_limited(root, "token-usage.json", MAX_TOKEN_USAGE_BYTES)? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        None => Ok(Vec::new()),
    }
}

pub fn save_token_usage(
    root: &Path,
    additions: Vec<hackai_schema::SessionTokenUsage>,
) -> io::Result<()> {
    if additions.is_empty() {
        return Ok(());
    }
    let mut usage = read_token_usage(root)?
        .into_iter()
        .map(|sample| (sample.session_digest.clone(), sample))
        .collect::<std::collections::BTreeMap<_, _>>();
    for sample in additions {
        usage
            .entry(sample.session_digest.clone())
            .and_modify(|current| {
                current.input_tokens = current.input_tokens.max(sample.input_tokens);
                current.output_tokens = current.output_tokens.max(sample.output_tokens);
            })
            .or_insert(sample);
    }
    let bytes =
        serde_json::to_vec(&usage.into_values().collect::<Vec<_>>()).map_err(io::Error::other)?;
    write_state_file(root, "token-usage.json", &bytes)
}

fn session_title_path(root: &Path, session: &str) -> PathBuf {
    state_dir(root)
        .join("session-titles")
        .join(format!("{:x}", Sha256::digest(session.as_bytes())))
}

pub fn save_claude_session_title(root: &Path, session: &str, transcript: &str) -> io::Result<()> {
    let title = transcript
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|record| record["type"] == "custom-title");
    if let Some(record) = title
        && let Some(title) = record["customTitle"].as_str()
    {
        save_session_title(root, session, title)?;
    }
    Ok(())
}

pub fn save_session_title(root: &Path, session: &str, title: &str) -> io::Result<()> {
    let title = title.trim();
    if !title.is_empty()
        && title.len() <= 120
        && !title.chars().any(|ch| {
            ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        let path = session_title_path(root, session);
        let directory = state_dir(root).join("session-titles");
        write_private_file(&directory, &path, title.as_bytes())?;
    }
    Ok(())
}

pub(crate) fn write_private_file(directory: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    ensure_private_directory(directory)?;
    if path.parent() != Some(directory) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "private file must be directly inside its state directory",
        ));
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "refusing to replace a linked or non-file state target",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let temporary = directory.join(format!(
        ".{}.{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy(),
        Uuid::new_v4()
    ));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&temporary)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    drop(file);
    if let Err(error) = replace_file(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

pub fn session_title(root: &Path, session: &str) -> Option<String> {
    let directory = state_dir(root).join("session-titles");
    let metadata = fs::symlink_metadata(&directory).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return None;
    }
    let value =
        read_regular_file_limited(&session_title_path(root, session), 512, "session title").ok()?;
    String::from_utf8(value).ok()
}

pub fn read_local_episodes(repo_root: &Path) -> io::Result<Vec<serde_json::Value>> {
    let Some(bytes) =
        read_state_file_limited(repo_root, "episodes.json", MAX_DERIVED_EPISODES_BYTES)?
    else {
        return Ok(Vec::new());
    };
    let content = String::from_utf8(bytes).map_err(io::Error::other)?;
    serde_json::from_str(&content).map_err(io::Error::other)
}

/// Find Claude Code transcripts for this checkout. Compaction artifacts are
/// skipped because they replay already-seen turns.
pub fn discover_claude_transcripts(repo_root: &Path) -> io::Result<Vec<PathBuf>> {
    let Some(home) = dirs::home_dir() else {
        return Ok(Vec::new());
    };
    let directory = home
        .join(".claude/projects")
        .join(claude_project_key(repo_root));
    discover_jsonl_files(&directory, true)
}

fn claude_project_key(repo_root: &Path) -> String {
    repo_root
        .to_string_lossy()
        .replace(['/', '\\'], "-")
        .to_owned()
}

/// Locate Codex rollout files below `$CODEX_HOME/sessions`, falling back to
/// `~/.codex/sessions`.
pub fn discover_codex_rollouts() -> io::Result<Vec<PathBuf>> {
    let base = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".codex")));
    match base {
        Some(base) => discover_files_named(&base.join("sessions"), "rollout-", ".jsonl"),
        None => Ok(Vec::new()),
    }
}

/// Gemini CLI keeps resumable chats beneath a per-user temporary project tree.
/// The directory name is not stable across releases, so callers must still
/// confirm the structured working directory inside each JSONL record.
pub fn discover_gemini_sessions() -> io::Result<Vec<PathBuf>> {
    let Some(home) = dirs::home_dir() else {
        return Ok(Vec::new());
    };
    discover_files_named(&home.join(".gemini/tmp"), "session-", ".jsonl")
}

/// Discover OpenCode's SQLite database. Prefer its own path resolver, then
/// use documented environment/XDG fallbacks when the executable is absent.
pub fn discover_opencode_database() -> Option<PathBuf> {
    if let Ok(output) = Command::new("opencode")
        .args(["debug", "paths", "db"])
        .output()
        && output.status.success()
        && let Ok(path) = String::from_utf8(output.stdout)
    {
        let candidate = PathBuf::from(path.trim());
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let candidate = std::env::var_os("OPENCODE_DB")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .map(|base| base.join("opencode/opencode.db"))
        })
        .or_else(|| dirs::home_dir().map(|home| home.join(".local/share/opencode/opencode.db")));
    candidate.filter(|path| path.is_file())
}

fn discover_jsonl_files(directory: &Path, skip_compactions: bool) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(files),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension == "jsonl")
            && (!skip_compactions
                || !path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("agent-acompact-")))
        {
            if files.len() >= MAX_DISCOVERED_TRANSCRIPTS {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "harness history contains more than 10,000 transcript files",
                ));
            }
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn discover_files_named(
    directory: &Path,
    prefix: &str,
    extension: &str,
) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    discover_files_named_into(directory, prefix, extension, 0, &mut files)?;
    files.sort();
    Ok(files)
}

fn discover_files_named_into(
    directory: &Path,
    prefix: &str,
    extension: &str,
    depth: usize,
    files: &mut Vec<PathBuf>,
) -> io::Result<()> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            if depth < MAX_TRANSCRIPT_DISCOVERY_DEPTH {
                discover_files_named_into(&path, prefix, extension, depth + 1, files)?;
            } else {
                eprintln!("Skipped a harness history directory nested deeper than 32 levels.");
            }
        } else if file_type.is_file()
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix) && name.ends_with(extension))
        {
            if files.len() >= MAX_DISCOVERED_TRANSCRIPTS {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "harness history contains more than 10,000 transcript files",
                ));
            }
            files.push(path);
        }
    }
    Ok(())
}

/// Append derived normalized events to the repository-local SQLite store.
/// Raw transcript records are deliberately rejected: callers may persist
/// feature objects, never prompt text, code, or tool output.
pub fn clock_millis() -> io::Result<i64> {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?;
    i64::try_from(elapsed.as_millis()).map_err(io::Error::other)
}

pub(crate) fn open_state_database(
    root: &Path,
    name: &str,
    create: bool,
) -> io::Result<Option<Connection>> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    if create {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    open_state_database_with_flags(root, name, flags, create)
}

pub fn open_event_store_readonly(root: &Path) -> io::Result<Option<Connection>> {
    open_state_database_with_flags(
        root,
        "events.sqlite",
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        false,
    )
}

fn open_state_database_with_flags(
    root: &Path,
    name: &str,
    flags: OpenFlags,
    create: bool,
) -> io::Result<Option<Connection>> {
    if name.is_empty() || Path::new(name).components().count() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid state database filename",
        ));
    }
    let directory = ensure_state_directory(root)?.canonicalize()?;
    let path = directory.join(name);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "HackAI state database must be a regular file",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound && !create => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let connection = Connection::open_with_flags(&path, flags).map_err(io::Error::other)?;
    let metadata = fs::symlink_metadata(&path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "HackAI state database changed while it was being opened",
        ));
    }
    #[cfg(unix)]
    {
        if metadata.nlink() != 1 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "HackAI state database must not be a hard link",
            ));
        }
        if flags.contains(OpenFlags::SQLITE_OPEN_READ_WRITE)
            && metadata.permissions().mode() & 0o077 != 0
        {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(Some(connection))
}

pub fn pause_windows(root: &Path) -> io::Result<Vec<(i64, i64)>> {
    let mut windows = match read_state_bytes(root, "history-cutoff-ms", 64)? {
        Some(cutoff) => {
            let cutoff = std::str::from_utf8(&cutoff).map_err(io::Error::other)?;
            vec![(
                i64::MIN,
                cutoff.trim().parse::<i64>().map_err(io::Error::other)?,
            )]
        }
        None => Vec::new(),
    };
    let Some(db) = open_state_database(root, "tracking-pauses.sqlite", false)? else {
        return Ok(windows);
    };
    let mut query = db
        .prepare("SELECT start_ms, end_ms FROM pauses")
        .map_err(io::Error::other)?;
    let pauses = query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(io::Error::other)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(io::Error::other)?;
    windows.extend(pauses);
    Ok(windows)
}

pub fn within_pause(windows: &[(i64, i64)], timestamp: i64) -> bool {
    windows
        .iter()
        .any(|&(start, end)| start <= timestamp && timestamp < end)
}

pub fn tracking_paused(root: &Path) -> io::Result<bool> {
    Ok(within_pause(&pause_windows(root)?, clock_millis()?))
}

pub fn set_tracking_pause(root: &Path, minutes: Option<u16>) -> io::Result<()> {
    if !is_tracked(root) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "directory is not tracked",
        ));
    }
    let now = clock_millis()?;
    let mut db = open_state_database(root, "tracking-pauses.sqlite", true)?
        .ok_or_else(|| io::Error::other("pause database could not be created"))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS pauses (start_ms INTEGER NOT NULL, end_ms INTEGER NOT NULL)",
    )
    .map_err(io::Error::other)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(io::Error::other)?;
    tx.execute(
        "UPDATE pauses SET end_ms = ?1 WHERE start_ms <= ?1 AND end_ms > ?1",
        [now],
    )
    .map_err(io::Error::other)?;
    if let Some(minutes) = minutes {
        tx.execute(
            "INSERT INTO pauses VALUES (?1, ?2)",
            [now, now + i64::from(minutes) * 60_000],
        )
        .map_err(io::Error::other)?;
    }
    tx.commit().map_err(io::Error::other)
}

pub fn append_normalized_events(root: &Path, events: &[serde_json::Value]) -> io::Result<usize> {
    let database = open_state_database(root, "events.sqlite", true)?
        .ok_or_else(|| io::Error::other("event store could not be created"))?;
    database
        .execute_batch(
            "PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;
            CREATE TABLE IF NOT EXISTS event_store_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            INSERT OR IGNORE INTO event_store_meta (key, value)
                VALUES ('schema_version', '1');
            CREATE TABLE IF NOT EXISTS normalized_events (
                event_id TEXT PRIMARY KEY,
                occurred_at_ms INTEGER NOT NULL,
                source TEXT NOT NULL,
                session_id TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS normalized_events_time
                ON normalized_events (occurred_at_ms);",
        )
        .map_err(|error| io::Error::other(format!("initialize event store: {error}")))?;
    let transaction = database
        .unchecked_transaction()
        .map_err(|error| io::Error::other(format!("begin event store transaction: {error}")))?;
    let pauses = pause_windows(root)?;
    let mut inserted = 0_usize;
    for event in events {
        if contains_raw_transcript_field(event) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "normalized event contains a raw transcript field",
            ));
        }
        let id = event
            .get("id")
            .and_then(|value| value.as_str())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "normalized event missing id")
            })?;
        let occurred_at = event
            .get("occurred_at")
            .and_then(|value| value.as_i64())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "normalized event missing time")
            })?;
        let source = event
            .get("source")
            .and_then(|value| value.as_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "normalized event missing source",
                )
            })?;
        let session = event
            .get("session")
            .and_then(|value| value.as_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "normalized event missing session",
                )
            })?;
        if within_pause(&pauses, occurred_at) {
            continue;
        }
        let payload = serde_json::to_string(event).map_err(io::Error::other)?;
        inserted += transaction
            .execute(
                "INSERT INTO normalized_events (event_id, occurred_at_ms, source, session_id, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(event_id) DO UPDATE
                 SET session_id = excluded.session_id, payload_json = excluded.payload_json
                 WHERE normalized_events.source = 'OpenCode' AND excluded.source = 'OpenCode'
                   AND normalized_events.occurred_at_ms = excluded.occurred_at_ms
                   AND normalized_events.session_id <> excluded.session_id",
                rusqlite::params![id, occurred_at, source, session, payload],
            )
            .map_err(|error| io::Error::other(format!("write event store: {error}")))?;
    }
    transaction
        .commit()
        .map_err(|error| io::Error::other(format!("commit event store: {error}")))?;
    Ok(inserted)
}

/// Replace one harness' derived history during discovery. Transcript event
/// IDs are stable, but a previous CLI version associated Codex rollouts using
/// a loose text search. Rebuilding only that harness preserves all git and
/// other-harness observations.
#[allow(dead_code)]
pub fn remove_events_from_source(root: &Path, source: &str) -> io::Result<usize> {
    let Some(database) = open_state_database(root, "events.sqlite", false)? else {
        return Ok(0);
    };
    database
        .execute(
            "DELETE FROM normalized_events WHERE source = ?1",
            rusqlite::params![source],
        )
        .map_err(|error| io::Error::other(format!("remove harness events: {error}")))
}

/// Import sources independently so a malformed transcript cannot drop its peers.
pub fn import_collected_events<F>(
    root: &Path,
    sources: &[&Path],
    mut parser: F,
) -> io::Result<(usize, usize)>
where
    F: FnMut(&Path) -> io::Result<Vec<hackai_schema::NormalizedEvent<String, String>>>,
{
    let mut stored = 0;
    let mut failures = 0;
    for source in sources {
        let events = match parser(source) {
            Ok(events) => events,
            Err(error) => {
                failures += 1;
                eprintln!("Skipped one transcript: {error}");
                continue;
            }
        };
        if !events.is_empty() {
            let records = events
                .iter()
                .map(serde_json::to_value)
                .collect::<Result<Vec<_>, _>>()
                .map_err(io::Error::other)?;
            stored += append_normalized_events(root, &records)?;
        }
    }
    Ok((stored, failures))
}

fn contains_raw_transcript_field(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(object) => object.iter().any(|(key, value)| {
            matches!(
                key.as_str(),
                "text" | "content" | "output" | "prompt_text" | "raw"
            ) || contains_raw_transcript_field(value)
        }),
        serde_json::Value::Array(values) => values.iter().any(contains_raw_transcript_field),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_BACKGROUND_PROJECTS, discover_files_named, discover_jsonl_files, is_submodule_gitdir,
        linked_worktree_git_dir, read_event_log_cursors, state_dir, validate_background_projects,
    };
    use std::fs;
    use std::path::PathBuf;

    fn temporary_directory(label: &str) -> std::path::PathBuf {
        let directory =
            std::env::temp_dir().join(format!("hackai-state-{label}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap_or_else(|_| unreachable!());
        directory
    }

    #[cfg(unix)]
    #[test]
    fn event_cursor_rejects_symlinked_state_files() -> std::io::Result<()> {
        let root = temporary_directory("cursor-link");
        let state = root.join(".hackai");
        fs::create_dir(&state)?;
        let external = root.join("external.json");
        fs::write(&external, br#"{"prompt":{"offset":999999,"anchor":""}}"#)?;
        std::os::unix::fs::symlink(&external, state.join("event-log-cursors.json"))?;
        let result = read_event_log_cursors(&root);
        fs::remove_dir_all(&root)?;
        assert!(result.is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn opt_in_and_tracking_markers_fail_closed_on_symlinks() -> std::io::Result<()> {
        let root = temporary_directory("marker-links");
        let state = root.join(".hackai");
        fs::create_dir(&state)?;
        let outside = root.join("outside");
        fs::write(&outside, b"yes\n")?;
        std::os::unix::fs::symlink(&outside, state.join("server-upload-consent"))?;
        std::os::unix::fs::symlink(&outside, state.join("feedback-disabled"))?;
        std::os::unix::fs::symlink(&outside, state.join("tracked"))?;

        assert!(!super::server_upload_consented(&root));
        assert!(!super::feedback_enabled(&root));
        assert!(!super::is_tracked(&root));
        assert_eq!(fs::read(&outside)?, b"yes\n");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn derived_upload_inputs_reject_symlinked_files() -> std::io::Result<()> {
        let root = temporary_directory("derived-input-links");
        let state = root.join(".hackai");
        fs::create_dir(&state)?;
        let outside = root.join("outside.json");
        fs::write(&outside, b"[]")?;
        for name in ["episodes.json", "annotations.jsonl", "token-usage.json"] {
            std::os::unix::fs::symlink(&outside, state.join(name))?;
        }

        assert!(super::read_local_episodes(&root).is_err());
        assert!(super::read_local_annotations(&root).is_err());
        assert_eq!(
            super::read_token_usage(&root)
                .err()
                .map(|error| error.kind()),
            Some(std::io::ErrorKind::PermissionDenied)
        );
        assert_eq!(fs::read(&outside)?, b"[]");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn state_directory_rejects_git_symlinks_and_unverified_gitdirs() -> std::io::Result<()> {
        let root = temporary_directory("state-path");
        let external_git = root.join("external.git");
        fs::create_dir(&external_git)?;
        fs::create_dir(root.join("project"))?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&external_git, root.join("project/.git"))?;
        let project = root.join("project");
        assert_eq!(state_dir(&project), project.join(".hackai"));

        let pointer_root = root.join("pointer-project");
        let target_git = root.join("untrusted.git");
        fs::create_dir(&pointer_root)?;
        fs::create_dir(&target_git)?;
        fs::write(target_git.join("HEAD"), "ref: refs/heads/main\n")?;
        fs::write(
            target_git.join("config"),
            "[core]\n\trepositoryformatversion = 0\n",
        )?;
        fs::write(
            pointer_root.join(".git"),
            format!("gitdir: {}\n", target_git.display()),
        )?;
        assert_eq!(state_dir(&pointer_root), pointer_root.join(".hackai"));
        let _ = fs::remove_dir_all(root);
        Ok(())
    }

    #[test]
    fn state_directory_is_private_on_unix() -> std::io::Result<()> {
        let root = temporary_directory("private-state");
        let directory = super::ensure_state_directory(&root)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(directory)?.permissions().mode() & 0o777, 0o700);
        }
        let _ = fs::remove_dir_all(root);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn state_file_write_replaces_symlink_without_touching_target() -> std::io::Result<()> {
        let root = temporary_directory("state-file-symlink");
        let directory = super::ensure_state_directory(&root)?;
        let outside = root.join("outside");
        fs::write(&outside, b"keep")?;
        std::os::unix::fs::symlink(&outside, directory.join("tracked"))?;

        super::write_state_file(&root, "tracked", b"v1\n")?;

        assert_eq!(fs::read(&outside)?, b"keep");
        assert_eq!(fs::read(directory.join("tracked"))?, b"v1\n");
        std::os::unix::fs::symlink(&outside, directory.join("audit.jsonl"))?;
        assert_eq!(
            super::append_state_file(&root, "audit.jsonl", b"bad\n")
                .err()
                .map(|error| error.kind()),
            Some(std::io::ErrorKind::PermissionDenied)
        );
        assert_eq!(
            super::read_event_log_since(&root, "audit.jsonl", &super::EventLogPosition::default(),)
                .err()
                .map(|error| error.kind()),
            Some(std::io::ErrorKind::PermissionDenied)
        );
        assert_eq!(
            super::read_event_log_since(&root, "../outside", &super::EventLogPosition::default(),)
                .err()
                .map(|error| error.kind()),
            Some(std::io::ErrorKind::InvalidInput)
        );
        assert_eq!(fs::read(&outside)?, b"keep");
        let _ = fs::remove_dir_all(root);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn sync_lock_rejects_symlink_without_touching_target() -> std::io::Result<()> {
        let root = temporary_directory("sync-lock-link");
        let directory = super::ensure_state_directory(&root)?;
        let outside = root.join("outside");
        fs::write(&outside, b"keep")?;
        std::os::unix::fs::symlink(&outside, directory.join("sync.lock"))?;

        let result = super::acquire_sync_lock(&root);
        assert!(result.is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied));
        assert_eq!(fs::read(&outside)?, b"keep");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn upload_consent_rejects_symlinks_and_replaces_them_safely() -> std::io::Result<()> {
        let root = temporary_directory("upload-consent-symlink");
        let directory = super::ensure_state_directory(&root)?;
        let outside = root.join("outside");
        fs::write(&outside, b"yes\n")?;
        std::os::unix::fs::symlink(&outside, directory.join("server-upload-consent"))?;

        assert!(!super::server_upload_consented(&root));
        super::write_server_upload_consent(&root, false)?;
        assert!(!super::server_upload_consented(&root));
        assert_eq!(fs::read(&outside)?, b"yes\n");
        assert_eq!(fs::read(directory.join("server-upload-consent"))?, b"no\n");
        super::write_server_upload_consent(&root, true)?;
        assert!(super::server_upload_consented(&root));
        let _ = fs::remove_dir_all(root);
        Ok(())
    }

    #[test]
    fn state_directory_accepts_valid_linked_worktree_and_submodule_paths() -> std::io::Result<()> {
        let root = temporary_directory("git-worktree-state");
        let worktree = root.join("worktree");
        let common = root.join("main/.git");
        let gitdir = common.join("worktrees/wt");
        fs::create_dir_all(&worktree)?;
        fs::create_dir_all(&gitdir)?;
        fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", gitdir.display()),
        )?;
        fs::write(gitdir.join("HEAD"), "ref: refs/heads/main\n")?;
        fs::write(
            gitdir.join("gitdir"),
            format!("{}\n", worktree.join(".git").display()),
        )?;
        fs::write(gitdir.join("commondir"), "../..\n")?;
        fs::create_dir_all(&common)?;
        fs::write(common.join("HEAD"), "ref: refs/heads/main\n")?;
        assert_eq!(
            linked_worktree_git_dir(&worktree, &worktree.join(".git")),
            Some(gitdir.canonicalize()?)
        );

        let submodule = root.join("super/modules/child");
        let module_gitdir = root.join("super/.git/modules/child");
        fs::create_dir_all(&submodule)?;
        fs::create_dir_all(&module_gitdir)?;
        fs::write(submodule.join(".git"), "gitdir: ../../.git/modules/child\n")?;
        fs::write(module_gitdir.join("HEAD"), "ref: refs/heads/main\n")?;
        fs::write(
            module_gitdir.join("config"),
            "[core]\n\trepositoryformatversion = 0\n\tworktree = ../../../modules/child\n",
        )?;
        assert!(is_submodule_gitdir(&module_gitdir));
        assert_eq!(
            linked_worktree_git_dir(&submodule, &submodule.join(".git")),
            Some(module_gitdir.canonicalize()?)
        );
        let _ = fs::remove_dir_all(root);
        Ok(())
    }

    #[test]
    fn background_registry_rejects_relative_duplicate_and_excess_paths() {
        assert!(validate_background_projects(vec![PathBuf::from("relative/project")]).is_err());
        assert!(
            validate_background_projects(vec![
                PathBuf::from("/project"),
                PathBuf::from("/project")
            ])
            .is_err()
        );
        assert!(
            validate_background_projects(
                (0..=MAX_BACKGROUND_PROJECTS)
                    .map(|index| PathBuf::from(format!("/project-{index}")))
                    .collect()
            )
            .is_err()
        );
    }

    #[test]
    fn queue_results_preserve_new_entries_and_cannot_restore_removed_entries() -> std::io::Result<()>
    {
        let fixture = |id: &str, attempts: u32| {
            serde_json::from_value::<super::OfflineQueueItem>(serde_json::json!({
                "id": id, "repo_root": "/test", "project_name": "test", "created_at": 1,
                "attempts": attempts, "next_attempt_at": 120,
                "payload": {
                    "annotations": [], "episodes": [],
                    "prompt_metrics": [], "prompt_events": [], "adapter_sha256": {},
                    "annotation_policy_sha256": "", "cli_release_sha256": ""
                }
            }))
            .map_err(std::io::Error::other)
        };
        let mut queue = vec![
            fixture("uploaded", 1)?,
            fixture("retried", 4)?,
            fixture("new", 0)?,
        ];
        let results = std::collections::HashMap::from([
            ("uploaded".into(), super::QueueResult::Uploaded),
            (
                "retried".into(),
                super::QueueResult::Retry {
                    attempts: 2,
                    next_attempt_at: 60,
                },
            ),
            (
                "already-removed".into(),
                super::QueueResult::Retry {
                    attempts: 1,
                    next_attempt_at: 60,
                },
            ),
        ]);
        super::reconcile_queue(&mut queue, &results);
        assert_eq!(
            queue
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["retried", "new"]
        );
        assert_eq!((queue[0].attempts, queue[0].next_attempt_at), (4, 120));
        Ok(())
    }

    #[test]
    fn signed_queue_bytes_are_preserved_across_schema_changes() -> std::io::Result<()> {
        let original = serde_json::json!([{"note": "spaces, a quote \" and slash \\"}]);
        let compact = serde_json::to_vec(&original).map_err(std::io::Error::other)?;
        let pretty = serde_json::to_string_pretty(&original).map_err(std::io::Error::other)?;
        assert_eq!(compact, super::compact_queue_json(&pretty));
        Ok(())
    }

    #[test]
    fn queue_destinations_are_bound_to_credentials_and_server() {
        let original = super::queue_destination("https://one.example", "original-key");
        assert_ne!(
            original,
            super::queue_destination("https://two.example", "original-key")
        );
        assert_ne!(
            original,
            super::queue_destination("https://one.example", "replacement-key")
        );
        assert_eq!(
            original,
            super::queue_destination("https://one.example", "original-key")
        );
    }

    #[test]
    fn deleted_project_can_be_removed_from_background_registry() -> std::io::Result<()> {
        let removed = std::env::temp_dir().join(format!("hackai-removed-{}", uuid::Uuid::new_v4()));
        let retained =
            std::env::temp_dir().join(format!("hackai-retained-{}", uuid::Uuid::new_v4()));
        let projects =
            super::without_background_project(vec![removed.clone(), retained.clone()], &removed)?;
        assert_eq!(projects, vec![retained]);
        Ok(())
    }

    #[test]
    fn tracked_config_is_rejected_before_credentials_can_be_written() -> std::io::Result<()> {
        let root = temporary_directory("tracked-config");
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_err()
        {
            fs::remove_dir_all(root)?;
            return Ok(());
        }
        let initialized = std::process::Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&root)
            .status()?;
        assert!(initialized.success());
        fs::write(root.join(".hackai.cfg"), "api_key=not-a-real-secret\n")?;
        let added = std::process::Command::new("git")
            .args(["add", ".hackai.cfg"])
            .current_dir(&root)
            .status()?;
        assert!(added.success());
        let error = match super::exclude_local_config(&root) {
            Ok(()) => {
                return Err(std::io::Error::other(
                    "tracked credentials unexpectedly accepted",
                ));
            }
            Err(error) => error,
        };
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn local_config_exclusion_rejects_git_exclude_symlinks() -> std::io::Result<()> {
        let root = temporary_directory("git-exclude-symlink");
        let initialized = std::process::Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&root)
            .status()?;
        assert!(initialized.success());
        let outside = root.join("outside");
        fs::write(&outside, b"keep")?;
        fs::remove_file(root.join(".git/info/exclude"))?;
        std::os::unix::fs::symlink(&outside, root.join(".git/info/exclude"))?;

        let error = super::exclude_local_config(&root)
            .err()
            .ok_or_else(|| std::io::Error::other("Git exclude symlink unexpectedly accepted"))?;
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&outside)?, b"keep");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn hook_cursor_retries_partial_records_and_recovers_after_rotation() -> std::io::Result<()> {
        let root = temporary_directory("hook-cursor");
        let directory = super::state_dir(&root);
        fs::create_dir_all(&directory)?;
        let path = directory.join("events.jsonl");
        fs::write(&path, b"{\"id\":1}\n{\"id\":")?;
        let (events, cursor) =
            super::read_event_log_since(&root, "events.jsonl", &Default::default())?;
        assert_eq!(events, vec![serde_json::json!({"id":1})]);
        fs::write(&path, b"{\"id\":1}\n{\"id\":2}\n")?;
        let (events, cursor) = super::read_event_log_since(&root, "events.jsonl", &cursor)?;
        assert_eq!(events, vec![serde_json::json!({"id":2})]);
        fs::write(&path, b"{\"id\":30}\n{\"id\":40}\n")?;
        let (events, _) = super::read_event_log_since(&root, "events.jsonl", &cursor)?;
        assert_eq!(
            events,
            vec![serde_json::json!({"id":30}), serde_json::json!({"id":40})]
        );
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn resumed_tracking_still_filters_history_from_the_pause() -> std::io::Result<()> {
        let root = temporary_directory("pause-history");
        fs::create_dir_all(super::state_dir(&root))?;
        fs::write(super::state_dir(&root).join("tracked"), b"v1")?;
        super::set_tracking_pause(&root, Some(30))?;
        assert!(super::tracking_paused(&root)?);
        let windows = super::pause_windows(&root)?;
        let start = windows[0].0;
        let db = rusqlite::Connection::open(super::state_dir(&root).join("tracking-pauses.sqlite"))
            .map_err(std::io::Error::other)?;
        db.execute("UPDATE pauses SET start_ms = ?1", [start - 1_000])
            .map_err(std::io::Error::other)?;
        super::set_tracking_pause(&root, None)?;
        assert!(!super::tracking_paused(&root)?);
        let events = [
            serde_json::json!({"id":"before","occurred_at":start-1001,"source":"Codex","session":"test"}),
            serde_json::json!({"id":"paused","occurred_at":start-1,"source":"Codex","session":"test"}),
        ];
        assert_eq!(super::append_normalized_events(&root, &events)?, 1);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn pause_database_and_session_title_reject_symlinks() -> std::io::Result<()> {
        let root = temporary_directory("state-db-symlink");
        let directory = super::ensure_state_directory(&root)?;
        let outside = root.join("outside-state");
        fs::write(&outside, b"preserve")?;
        std::os::unix::fs::symlink(&outside, directory.join("tracking-pauses.sqlite"))?;
        assert!(super::pause_windows(&root).is_err());
        assert!(super::set_tracking_pause(&root, Some(5)).is_err());
        assert_eq!(fs::read(&outside)?, b"preserve");
        fs::remove_file(directory.join("tracking-pauses.sqlite"))?;

        std::os::unix::fs::symlink(&outside, directory.join("events.sqlite"))?;
        assert!(super::open_event_store_readonly(&root).is_err());
        assert!(super::append_normalized_events(
            &root,
            &[serde_json::json!({"id":"test","occurred_at":1,"source":"Codex","session":"test"})],
        )
        .is_err());
        assert_eq!(fs::read(&outside)?, b"preserve");

        let titles = directory.join("session-titles");
        fs::create_dir(&titles)?;
        let title_path = super::session_title_path(&root, "session-1");
        std::os::unix::fs::symlink(&outside, title_path)?;
        assert!(super::save_session_title(&root, "session-1", "replacement").is_err());
        assert_eq!(fs::read(&outside)?, b"preserve");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn nested_state_writes_reject_symlinked_directories_and_files() -> std::io::Result<()> {
        let root = temporary_directory("nested-state-symlink");
        let state_directory = super::ensure_state_directory(&root)?;
        let outside = root.join("outside");
        fs::create_dir(&outside)?;
        std::os::unix::fs::symlink(&outside, state_directory.join("evidence-queue"))?;
        assert!(super::ensure_state_subdirectory(&root, &["evidence-queue", "account"]).is_err());
        fs::remove_file(state_directory.join("evidence-queue"))?;

        let queue = super::ensure_state_subdirectory(&root, &["evidence-queue", "account"])?;
        let target = root.join("preserve.json");
        fs::write(&target, b"preserve")?;
        let bundle = queue.join("bundle.json");
        std::os::unix::fs::symlink(&target, &bundle)?;
        assert!(super::write_private_file(&queue, &bundle, b"replacement").is_err());
        assert_eq!(fs::read(&target)?, b"preserve");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn claude_discovery_skips_compaction_artifacts() {
        let directory = temporary_directory("claude-discovery");
        fs::write(directory.join("session.jsonl"), "{}").unwrap_or_else(|_| unreachable!());
        fs::write(directory.join("agent-acompact-old.jsonl"), "{}")
            .unwrap_or_else(|_| unreachable!());
        fs::write(directory.join("notes.txt"), "ignored").unwrap_or_else(|_| unreachable!());

        let files = discover_jsonl_files(&directory, true).unwrap_or_else(|_| unreachable!());
        let _ = fs::remove_dir_all(&directory);
        assert_eq!(files.len(), 1);
        assert!(files[0].ends_with("session.jsonl"));
    }

    #[cfg(unix)]
    #[test]
    fn transcript_discovery_does_not_follow_symlinks() -> std::io::Result<()> {
        let directory = temporary_directory("no-follow-discovery");
        let outside = temporary_directory("no-follow-outside");
        fs::write(outside.join("rollout-external.jsonl"), "{}")?;
        std::os::unix::fs::symlink(&outside, directory.join("linked-directory"))?;
        std::os::unix::fs::symlink(
            outside.join("rollout-external.jsonl"),
            directory.join("rollout-linked.jsonl"),
        )?;
        fs::write(directory.join("rollout-local.jsonl"), "{}")?;

        let files = discover_files_named(&directory, "rollout-", ".jsonl")?;
        assert_eq!(files.len(), 1);
        assert!(files[0].ends_with("rollout-local.jsonl"));
        fs::remove_dir_all(directory)?;
        fs::remove_dir_all(outside)?;
        Ok(())
    }

    #[test]
    fn transcript_reads_are_bounded_and_reject_links() -> std::io::Result<()> {
        let directory = temporary_directory("bounded-transcript");
        let source = directory.join("session.jsonl");
        fs::write(&source, "safe")?;
        assert_eq!(super::read_transcript_file(&source)?, "safe");

        let oversized = directory.join("oversized.jsonl");
        let file = fs::File::create(&oversized)?;
        file.set_len(super::MAX_TRANSCRIPT_FILE_BYTES + 1)?;
        assert_eq!(
            super::read_transcript_file(&oversized)
                .err()
                .map(|error| error.kind()),
            Some(std::io::ErrorKind::InvalidData)
        );

        #[cfg(unix)]
        {
            let link = directory.join("linked.jsonl");
            std::os::unix::fs::symlink(&source, &link)?;
            assert_eq!(
                super::read_transcript_file(&link)
                    .err()
                    .map(|error| error.kind()),
                Some(std::io::ErrorKind::PermissionDenied)
            );
        }
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn sync_queue_reader_rejects_links_and_oversized_files() -> std::io::Result<()> {
        let root = temporary_directory("bounded-queue");
        let directory = super::ensure_state_directory(&root)?;
        let outside = root.join("outside");
        fs::write(&outside, b"keep")?;
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, directory.join("sync_queue.json"))?;
            assert_eq!(
                super::read_queue(&root).err().map(|error| error.kind()),
                Some(std::io::ErrorKind::PermissionDenied)
            );
            fs::remove_file(directory.join("sync_queue.json"))?;
            std::os::unix::fs::symlink(&outside, directory.join("sync-queue.key"))?;
            assert_eq!(
                super::local_queue_key(&root)
                    .err()
                    .map(|error| error.kind()),
                Some(std::io::ErrorKind::PermissionDenied)
            );
            fs::remove_file(directory.join("sync-queue.key"))?;
            let queue_key = directory.join("queue-key-source");
            fs::write(&queue_key, b"a".repeat(72))?;
            fs::hard_link(&queue_key, directory.join("sync-queue.key"))?;
            assert_eq!(
                super::local_queue_key(&root)
                    .err()
                    .map(|error| error.kind()),
                Some(std::io::ErrorKind::PermissionDenied)
            );
        }
        let oversized = directory.join("sync_queue.json");
        let file = fs::File::create(&oversized)?;
        file.set_len(super::MAX_SYNC_QUEUE_BYTES + 1)?;
        assert_eq!(
            super::read_queue(&root).err().map(|error| error.kind()),
            Some(std::io::ErrorKind::InvalidData)
        );
        assert_eq!(fs::read(outside)?, b"keep");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn sync_queue_item_count_is_bounded() -> std::io::Result<()> {
        assert_eq!(super::count_queue_items("[]")?, 0);
        let too_many = format!(
            "[{}]",
            vec!["null"; super::MAX_SYNC_QUEUE_ITEMS + 1].join(",")
        );
        assert_eq!(
            super::count_queue_items(&too_many)
                .err()
                .map(|error| error.kind()),
            Some(std::io::ErrorKind::InvalidData)
        );
        Ok(())
    }

    #[test]
    fn codex_discovery_recurses_and_filters_file_names() {
        let directory = temporary_directory("codex-discovery");
        let nested = directory.join("2026/11/23");
        fs::create_dir_all(&nested).unwrap_or_else(|_| unreachable!());
        fs::write(nested.join("rollout-one.jsonl"), "{}").unwrap_or_else(|_| unreachable!());
        fs::write(nested.join("session.jsonl"), "{}").unwrap_or_else(|_| unreachable!());

        let files = discover_files_named(&directory, "rollout-", ".jsonl")
            .unwrap_or_else(|_| unreachable!());
        let _ = fs::remove_dir_all(&directory);
        assert_eq!(files.len(), 1);
        assert!(files[0].ends_with("rollout-one.jsonl"));
    }
}

#[derive(Serialize)]
pub struct Annotation<'a> {
    #[serde(rename = "session_key")]
    pub window: &'a str,
    pub label: &'a str,
    pub user_role: &'a str,
    pub evidence: &'a [String],
    pub chapter_title: Option<&'a str>,
}

pub fn annotation_value<'a>(
    window: &'a str,
    label: &'a str,
    user_role: &'a str,
    evidence: &'a [String],
    chapter_title: Option<&'a str>,
) -> io::Result<Annotation<'a>> {
    if window.is_empty()
        || window.len() > 128
        || !matches!(
            label,
            "debugging" | "guided" | "delegated" | "reading" | "exploring"
        )
        || !matches!(user_role, "drove" | "steered" | "approved" | "absent")
        || evidence.is_empty()
        || evidence.len() > 16
        || evidence.iter().any(|value| {
            value.is_empty() || value.len() > 128 || value.chars().any(char::is_control)
        })
        || chapter_title
            .is_some_and(|title| title.len() > 120 || title.chars().any(char::is_control))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid advisory annotation",
        ));
    }
    Ok(Annotation {
        window,
        label,
        user_role,
        evidence,
        chapter_title,
    })
}

pub fn write_annotation(root: &Path, annotation: &Annotation<'_>) -> io::Result<()> {
    let encoded = serde_json::to_string(annotation).map_err(io::Error::other)?;
    append_state_file(root, "annotations.jsonl", format!("{encoded}\n").as_bytes())?;
    audit(root, "annotate")
}
