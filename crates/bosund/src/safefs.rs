//! Files the daemon reads and writes in folders an agent can write too: a project's `.bosun`
//! folder and a bot's own folder. A sandboxed agent could put a link there (`MEMORY.md` →
//! `~/.zshenv`) so the daemon, which is not walled in, writes or reads the owner's file for it.
//! Here every link between the trusted root and the file is removed first, files are replaced
//! by a rename (which replaces a link, never its target) and appends refuse to follow a link.

use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

/// The folder an agent cannot change, above `path`: the project that holds a `.bosun` folder,
/// else Bosun's home, else the file's own folder.
pub fn root_of(path: &Path, home: &Path) -> PathBuf {
    let mut at = PathBuf::new();
    for c in path.components() {
        if c == Component::Normal(".bosun".as_ref()) {
            return at;
        }
        at.push(c);
    }
    if path.starts_with(home) {
        return home.to_path_buf();
    }
    path.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// Whether any part of `path` below `root` is a link.
pub fn links_below(root: &Path, path: &Path) -> bool {
    let Ok(rest) = path.strip_prefix(root) else { return true };
    let mut at = root.to_path_buf();
    for c in rest.components() {
        at.push(c);
        if std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
            return true;
        }
    }
    false
}

/// Remove every link in `path` below `root` (a link is removed, never what it points at).
pub fn unlink_below(root: &Path, path: &Path) -> io::Result<()> {
    let Ok(rest) = path.strip_prefix(root) else {
        return Err(io::Error::other(format!("{} is not inside {}", path.display(), root.display())));
    };
    let mut at = root.to_path_buf();
    for c in rest.components() {
        at.push(c);
        if std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
            std::fs::remove_file(&at)?;
        }
    }
    Ok(())
}

/// Make `dir` (and its parents below `root`) a real folder.
pub fn make_dir(root: &Path, dir: &Path) -> io::Result<()> {
    unlink_below(root, dir)?;
    std::fs::create_dir_all(dir)?;
    if links_below(root, dir) {
        return Err(io::Error::other(format!("{} changed while it was made", dir.display())));
    }
    Ok(())
}

/// Write a whole file: a new file beside it, renamed over it.
pub fn write(root: &Path, path: &Path, body: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| io::Error::other("no folder"))?;
    make_dir(root, dir)?;
    let tmp = dir.join(format!(".bosun-{}", uuid::Uuid::new_v4().simple()));
    let wrote = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut f| f.write_all(body))
        .and_then(|_| std::fs::rename(&tmp, path));
    if wrote.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    wrote
}

/// Write a file where it is (keeping its mode), never through a link and never outside `root`:
/// the file is opened without following a link, and where it really is is asked of the open
/// file itself before a byte changes. A folder swapped for a link in between is caught there.
pub fn write_in_place(root: &Path, path: &Path, body: &[u8]) -> io::Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut opts, libc::O_NOFOLLOW);
    let mut file = opts.open(path)?;
    #[cfg(unix)]
    {
        let real = opened_path(&file)?;
        let root = root.canonicalize()?;
        if !real.starts_with(&root) {
            return Err(io::Error::other("that file is not in the project any more"));
        }
    }
    #[cfg(not(unix))]
    let _ = root;
    file.set_len(0)?;
    file.write_all(body)
}

/// Where an open file really is.
#[cfg(target_os = "macos")]
fn opened_path(file: &std::fs::File) -> io::Result<std::path::PathBuf> {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStringExt;
    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes at most PATH_MAX bytes into the buffer.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    buf.truncate(end);
    std::path::PathBuf::from(std::ffi::OsString::from_vec(buf)).canonicalize()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn opened_path(file: &std::fs::File) -> io::Result<std::path::PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

/// Add to the end of a file, never through a link.
pub fn append(root: &Path, path: &Path, body: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| io::Error::other("no folder"))?;
    make_dir(root, dir)?;
    unlink_below(root, path)?;
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut opts, libc::O_NOFOLLOW);
    opts.open(path)?.write_all(body)
}

/// Read a file, or nothing when the way to it goes through a link.
pub fn read(root: &Path, path: &Path) -> Option<String> {
    if links_below(root, path) {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn links_an_agent_plants_are_never_followed() {
        let t = tempfile::tempdir().unwrap();
        let (root, outside) = (t.path().join("project"), t.path().join("owner"));
        std::fs::create_dir_all(root.join(".bosun/memory")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("zshenv"), "mine").unwrap();
        assert_eq!(root_of(&root.join(".bosun/memory/a.md"), Path::new("/nowhere")), root);

        // A file that is a link: written over, read as nothing, appended to as a new file.
        let file = root.join(".bosun/memory/a.md");
        std::os::unix::fs::symlink(outside.join("zshenv"), &file).unwrap();
        assert_eq!(read(&root, &file), None);
        write(&root, &file, b"agent text").unwrap();
        assert_eq!(std::fs::read_to_string(outside.join("zshenv")).unwrap(), "mine");
        assert!(!std::fs::symlink_metadata(&file).unwrap().file_type().is_symlink());
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(outside.join("zshenv"), &file).unwrap();
        append(&root, &file, b"more").unwrap();
        assert_eq!(std::fs::read_to_string(outside.join("zshenv")).unwrap(), "mine");

        // A folder that is a link: replaced by a real one.
        std::fs::remove_dir_all(root.join(".bosun/memory")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join(".bosun/memory")).unwrap();
        write(&root, &root.join(".bosun/memory/zshenv"), b"agent text").unwrap();
        assert_eq!(std::fs::read_to_string(outside.join("zshenv")).unwrap(), "mine");
        assert!(root.join(".bosun/memory").is_dir() && !links_below(&root, &root.join(".bosun/memory")));
    }

    /// A save from the Files editor lands in the file itself, keeps its mode, and is refused
    /// when the file's folder was swapped for a link out of the project.
    #[cfg(unix)]
    #[test]
    fn a_save_in_place_never_leaves_the_project() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("project");
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let file = root.join("src/run.sh");
        std::fs::write(&file, "old").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        write_in_place(&root, &file, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o755);

        // The file itself becomes a link.
        std::fs::write(outside.join("secret"), "theirs").unwrap();
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(outside.join("secret"), &file).unwrap();
        assert!(write_in_place(&root, &file, b"x").is_err());
        // Its folder becomes a link.
        std::fs::remove_dir_all(root.join("src")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("src")).unwrap();
        assert!(write_in_place(&root, &root.join("src/secret"), b"x").is_err());
        assert_eq!(std::fs::read_to_string(outside.join("secret")).unwrap(), "theirs");
    }
}
