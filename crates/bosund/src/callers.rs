//! Which sandboxed run a connection on this machine comes from.
//!
//! A sandboxed run's tokens (its network gate's, its turn's for Bosun's MCP server and proxy, its
//! worker's hook) are in its environment and arguments. On macOS any process of the same user
//! can read another's (`kern.procargs2`), and Seatbelt has no rule against it. So a token alone
//! does not say who sends it: Bosun also asks the kernel which process holds the other end of
//! the connection, and whether that process is in the run's own sandbox.
//!
//! The sandbox is told apart by a mark: a file in Bosun's own folder (hidden from every
//! sandbox) that only this run's profile may read. `sandbox_check` answers, for any process,
//! whether its sandbox lets it read that file: only processes in this run's sandbox, whoever
//! started them, can. On Linux each run has its own process namespace and network, so nothing
//! of another run is visible and every check passes.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

/// A run's mark: made with the run's fence, removed when it is dropped.
#[derive(Debug)]
pub struct Mark {
    pub path: PathBuf,
}

impl Mark {
    /// A new mark in `dir` (in Bosun's own folder).
    pub fn new(dir: &Path) -> std::io::Result<Mark> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(uuid::Uuid::new_v4().simple().to_string());
        std::fs::write(&path, b"")?;
        // Seatbelt matches real paths.
        Ok(Mark { path: crate::isolation::real(&path) })
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Whether the connection from `peer` to this machine's `local_port` comes from a process in
/// the sandbox whose mark is `mark`.
pub fn from_run(peer: SocketAddr, local_port: u16, mark: &Path) -> bool {
    run_pid(peer, local_port, mark).is_some()
}

/// The process in the run's sandbox that holds the connection from `peer`, if one does (0 off
/// macOS, where every check passes).
pub fn run_pid(peer: SocketAddr, local_port: u16, mark: &Path) -> Option<i32> {
    if !peer.ip().is_loopback() {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        mac::pids_with_socket(peer.port(), local_port).into_iter().find(|pid| mac::in_sandbox(*pid, mark))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (local_port, mark);
        Some(0)
    }
}

/// Whether `pid` still holds the connection from `peer` and is still in the run's sandbox: a
/// remembered good connection whose port another process took over no longer counts.
pub fn still_run_pid(pid: i32, peer: SocketAddr, local_port: u16, mark: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        mac::holds_socket(pid, peer.port(), local_port) && mac::in_sandbox(pid, mark)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, peer, local_port, mark);
        true
    }
}

/// Whether the connection from `peer` to this machine's `local_port` comes from no sandboxed
/// process (a VM's calls arrive through `msb`, which runs unsandboxed).
pub fn from_no_sandbox(peer: SocketAddr, local_port: u16) -> bool {
    #[cfg(target_os = "macos")]
    {
        // A sandboxed process reaches nothing but loopback addresses.
        !peer.ip().is_loopback() || mac::pids_with_socket(peer.port(), local_port).is_empty()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (peer, local_port);
        true
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::path::Path;

    unsafe extern "C" {
        fn proc_listallpids(buf: *mut c_void, size: c_int) -> c_int;
        fn proc_pidinfo(pid: c_int, flavor: c_int, arg: u64, buf: *mut c_void, size: c_int) -> c_int;
        fn proc_pidfdinfo(pid: c_int, fd: c_int, flavor: c_int, buf: *mut c_void, size: c_int) -> c_int;
        fn sandbox_check(pid: c_int, operation: *const c_char, kind: c_int, ...) -> c_int;
    }

    // <sys/proc_info.h>, the same on Apple silicon and Intel.
    const PROC_PIDLISTFDS: c_int = 1;
    const PROC_PIDFDSOCKETINFO: c_int = 3;
    const PROX_FDTYPE_SOCKET: u32 = 2;
    const SOCKINFO_TCP: i32 = 2;
    const SOCKET_FDINFO_SIZE: usize = 792;
    const SOI_KIND: usize = 256;
    const INSI_FPORT: usize = 264;
    const INSI_LPORT: usize = 268;
    const SANDBOX_FILTER_PATH: c_int = 1;

    fn i32_at(b: &[u8], at: usize) -> i32 {
        i32::from_ne_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    /// Port fields hold the port in network order in their low 16 bits.
    fn port_at(b: &[u8], at: usize) -> u16 {
        u16::from_be(i32_at(b, at) as u16)
    }

    pub fn sandboxed(pid: i32) -> bool {
        // SAFETY: a null operation asks only whether the process is sandboxed.
        unsafe { sandbox_check(pid, std::ptr::null(), 0) == 1 }
    }

    /// Whether the process's sandbox lets it read `mark` (0: allowed).
    pub fn in_sandbox(pid: i32, mark: &Path) -> bool {
        let Ok(path) = CString::new(mark.as_os_str().as_encoded_bytes()) else { return false };
        let op = c"file-read-data";
        // SAFETY: valid C strings; the path filter takes one `const char *`.
        sandboxed(pid) && unsafe { sandbox_check(pid, op.as_ptr(), SANDBOX_FILTER_PATH, path.as_ptr()) == 0 }
    }

    /// Sandboxed processes holding a TCP socket from `local` to `remote` (ports on this machine).
    pub fn pids_with_socket(local: u16, remote: u16) -> Vec<i32> {
        let mut found = vec![];
        let me = std::process::id() as i32;
        for pid in all_pids() {
            if pid <= 0 || pid == me || !sandboxed(pid) {
                continue;
            }
            if fds(pid).into_iter().any(|fd| tcp_ports(pid, fd) == Some((local, remote))) {
                found.push(pid);
            }
        }
        found
    }

    pub fn holds_socket(pid: i32, local: u16, remote: u16) -> bool {
        fds(pid).into_iter().any(|fd| tcp_ports(pid, fd) == Some((local, remote)))
    }

    fn all_pids() -> Vec<i32> {
        // SAFETY: a null buffer asks for the count.
        let n = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
        if n <= 0 {
            return vec![];
        }
        let mut v = vec![0i32; n as usize + 64];
        let bytes = (v.len() * 4) as c_int;
        // SAFETY: the buffer is `bytes` long.
        let got = unsafe { proc_listallpids(v.as_mut_ptr().cast(), bytes) };
        v.truncate(got.max(0) as usize);
        v
    }

    /// A process's socket descriptors.
    fn fds(pid: i32) -> Vec<i32> {
        let mut buf = vec![0u8; 8 * 1024];
        loop {
            // SAFETY: the buffer is its length long; entries are `proc_fdinfo` (fd, type).
            let got =
                unsafe { proc_pidinfo(pid, PROC_PIDLISTFDS, 0, buf.as_mut_ptr().cast(), buf.len() as c_int) };
            if got <= 0 {
                return vec![];
            }
            if (got as usize) < buf.len() || buf.len() >= 1 << 20 {
                return buf[..got as usize]
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .filter(|e| u32::from_ne_bytes([e[4], e[5], e[6], e[7]]) == PROX_FDTYPE_SOCKET)
                    .map(|e| i32_at(e, 0))
                    .collect();
            }
            buf.resize(buf.len() * 4, 0);
        }
    }

    /// A TCP socket's (local, remote) ports.
    pub fn tcp_ports(pid: i32, fd: i32) -> Option<(u16, u16)> {
        let mut b = vec![0u8; SOCKET_FDINFO_SIZE];
        // SAFETY: the buffer is the struct's size.
        let got =
            unsafe { proc_pidfdinfo(pid, fd, PROC_PIDFDSOCKETINFO, b.as_mut_ptr().cast(), b.len() as c_int) };
        (got as usize == SOCKET_FDINFO_SIZE && i32_at(&b, SOI_KIND) == SOCKINFO_TCP)
            .then(|| (port_at(&b, INSI_LPORT), port_at(&b, INSI_FPORT)))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The struct offsets read right: this process's own connection is found by its ports.
        #[test]
        fn a_sockets_ports_are_read() {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let conn = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (local, remote) = (conn.local_addr().unwrap().port(), listener.local_addr().unwrap().port());
            let me = std::process::id() as i32;
            let found = fds(me).into_iter().filter_map(|fd| tcp_ports(me, fd)).any(|p| p == (local, remote));
            assert!(found, "no socket {local} -> {remote}");
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// A process in the run's sandbox passes; one in another sandbox, with the same token in
    /// hand, does not; nor does an unsandboxed one.
    #[test]
    fn only_the_runs_own_sandbox_passes() {
        let root = crate::isolation::real(&std::env::temp_dir())
            .join(format!("bosun-callers-{}", uuid::Uuid::new_v4().simple()));
        let marks = root.join("marks");
        let (a, b) = (Mark::new(&marks).unwrap(), Mark::new(&marks).unwrap());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let profile = |mine: &Path| {
            format!(
                "(version 1)(allow default)(deny file-read* (subpath \"{}\"))(allow file-read* (literal \"{}\"))",
                marks.display(),
                mine.display()
            )
        };
        // Python is on every Mac with the command line tools; a held connection is all it does.
        let hold =
            format!("import socket,time; s=socket.create_connection(('127.0.0.1',{port})); time.sleep(20)");
        let mut child = std::process::Command::new("/usr/bin/sandbox-exec")
            .args(["-p", &profile(&a.path), "/usr/bin/python3", "-c", &hold])
            .spawn()
            .unwrap();
        listener.set_nonblocking(false).unwrap();
        let (_conn, peer) = listener.accept().unwrap();
        assert!(from_run(peer, port, &a.path), "its own sandbox");
        assert!(!from_run(peer, port, &b.path), "another run's mark");
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&root);
    }
}

impl crate::Daemon {
    /// Tie a run's token to its fence: a sandboxed run's to its mark; a VM's (its calls come
    /// through `msb` on this machine) to "never from a sandbox".
    pub fn mark_token(&self, token: &str, fence: &crate::isolation::Fence) {
        let who = match (&fence.mark, &fence.vm) {
            (Some(m), _) => Some(m.clone()),
            (None, _) => None,
        };
        crate::lock(&self.run_marks).insert(token.to_string(), who);
    }

    /// A run on the host itself: its token is in its environment or arguments, which a
    /// sandboxed process of the same user can read on macOS. So it is never taken from one.
    pub fn mark_host_token(&self, token: &str) {
        crate::lock(&self.run_marks).insert(token.to_string(), None);
    }

    /// The run of a token ended.
    pub fn unmark_token(&self, token: &str) {
        crate::lock(&self.run_marks).remove(token);
        crate::lock(&self.run_callers).retain(|(_, t), _| t != token);
    }

    /// Whether a request with `token`, on a connection from `peer`, may be taken: a sandboxed
    /// run's only from a process in that run's sandbox; a host or VM run's from no sandboxed
    /// process. A connection found good is remembered for a minute.
    pub async fn caller_ok(&self, token: &str, peer: SocketAddr) -> bool {
        let Some(mark) = crate::lock(&self.run_marks).get(token).cloned() else { return true };
        if !cfg!(target_os = "macos") {
            return true;
        }
        let key = (peer, token.to_string());
        let now = self.now();
        let port = self.port();
        let cached =
            crate::lock(&self.run_callers).get(&key).filter(|(t, _)| now - *t < 60_000).map(|(_, p)| *p);
        let found = tokio::task::spawn_blocking(move || match (mark, cached) {
            // Remembered: the same process must still hold this very connection.
            (Some(m), Some(pid)) if pid > 0 => still_run_pid(pid, peer, port, &m.path).then_some(pid),
            (Some(m), _) => run_pid(peer, port, &m.path),
            // A VM's calls come through `msb`, a host run's from the agent itself: no sandboxed
            // process may hold the connection.
            (None, _) => from_no_sandbox(peer, port).then_some(0),
        })
        .await
        .ok()
        .flatten();
        let ok = found.is_some();
        let mut seen = crate::lock(&self.run_callers);
        seen.retain(|_, (t, _)| now - *t < 60_000);
        if let Some(pid) = found {
            seen.entry(key).or_insert((now, pid));
        } else {
            tracing::warn!("refused a sandboxed run's token from a process outside its sandbox");
        }
        ok
    }
}
