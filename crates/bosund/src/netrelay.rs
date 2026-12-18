//! The Linux sandbox's way out. bubblewrap gives a sandboxed run a network of its own
//! (`--unshare-net`): just its own loopback, so the kernel refuses every direct connection, as
//! Seatbelt does on macOS. The few ports of this machine the run may use (its egress gate and the
//! daemon's own port: Bosun's MCP server, the model proxy) are carried across by two relays:
//!
//! - inside the sandbox, `bosund net-relay --port P=SOCKET … -- program args` listens on its own
//!   `127.0.0.1:P` for each port, hands every connection to the socket, and runs the program;
//! - outside, [`HostRelay`] listens on each socket (a file in a folder the sandbox can see) and
//!   connects it to this machine's `127.0.0.1:P`.
//!
//! So the agent uses the same addresses as on the host, and nothing else on this machine or
//! beyond is reachable.

use std::io::{Read, Write};
use std::net::Shutdown;
use std::path::{Path, PathBuf};

use tokio::task::JoinHandle;

/// The sockets of one sandboxed run, served on this machine. Dropping it stops them and removes
/// their folder.
pub struct HostRelay {
    dir: PathBuf,
    ports: Vec<u16>,
    tasks: Vec<JoinHandle<()>>,
}

impl HostRelay {
    /// The arguments for the relay inside: `--port P=SOCKET` for each port.
    pub fn args(&self) -> Vec<String> {
        self.ports
            .iter()
            .flat_map(|p| ["--port".to_string(), format!("{p}={}", self.socket(*p).display())])
            .collect()
    }

    /// The folder its sockets are in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn socket(&self, port: u16) -> PathBuf {
        self.dir.join(format!("{port}.sock"))
    }
}

impl Drop for HostRelay {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl std::fmt::Debug for HostRelay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HostRelay({:?})", self.ports)
    }
}

/// Serve `ports` of this machine on sockets in a new folder under `parent` (one the sandbox sees;
/// short, as a socket's path may not pass 107 bytes).
pub async fn start(parent: &Path, ports: &[u16]) -> std::io::Result<HostRelay> {
    let dir = parent.join(format!("bosun-net-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]));
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let mut relay = HostRelay { dir, ports: ports.to_vec(), tasks: vec![] };
    for &port in ports {
        let listener = tokio::net::UnixListener::bind(relay.socket(port))?;
        relay.tasks.push(tokio::spawn(async move {
            while let Ok((mut inside, _)) = listener.accept().await {
                tokio::spawn(async move {
                    if let Ok(mut out) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await {
                        let _ = tokio::io::copy_bidirectional(&mut inside, &mut out).await;
                    }
                });
            }
        }));
    }
    Ok(relay)
}

/// `bosund net-relay --port P=SOCKET … -- program args`, inside the sandbox: listen, run the
/// program, and exit as it did.
pub fn run_inside(args: &[String]) -> i32 {
    let mut ports: Vec<(u16, PathBuf)> = vec![];
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--" => break,
            "--port" => {
                let Some((p, s)) = rest.next().and_then(|v| v.split_once('=')) else {
                    eprintln!("net-relay: --port takes PORT=SOCKET");
                    return 2;
                };
                let Ok(p) = p.parse() else {
                    eprintln!("net-relay: bad port {p}");
                    return 2;
                };
                ports.push((p, PathBuf::from(s)));
            }
            other => {
                eprintln!("net-relay: unknown argument {other}");
                return 2;
            }
        }
    }
    let rest: Vec<&String> = rest.collect();
    let Some((program, args)) = rest.split_first() else {
        eprintln!("net-relay: no program after --");
        return 2;
    };
    for (port, socket) in ports {
        let listener = match std::net::TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("net-relay: cannot listen on 127.0.0.1:{port}: {e}");
                return 1;
            }
        };
        std::thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let socket = socket.clone();
                std::thread::spawn(move || {
                    if let Ok(out) = std::os::unix::net::UnixStream::connect(&socket) {
                        pump(conn, out);
                    }
                });
            }
        });
    }
    match std::process::Command::new(program).args(args).status() {
        Ok(s) => {
            use std::os::unix::process::ExitStatusExt;
            s.code().or_else(|| s.signal().map(|n| 128 + n)).unwrap_or(1)
        }
        Err(e) => {
            eprintln!("net-relay: cannot start {program}: {e}");
            127
        }
    }
}

/// Copy both ways until each side has finished, closing the other's writing half as it does.
fn pump(tcp: std::net::TcpStream, unix: std::os::unix::net::UnixStream) {
    let (Ok(tcp2), Ok(unix2)) = (tcp.try_clone(), unix.try_clone()) else { return };
    let up = std::thread::spawn(move || {
        copy(tcp2, unix2, |s: &std::os::unix::net::UnixStream| {
            let _ = s.shutdown(Shutdown::Write);
        })
    });
    copy(unix, tcp, |s: &std::net::TcpStream| {
        let _ = s.shutdown(Shutdown::Write);
    });
    let _ = up.join();
}

fn copy<R: Read, W: Write>(mut from: R, mut to: W, done: impl Fn(&W)) {
    let mut buf = [0u8; 16 * 1024];
    loop {
        match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
    done(&to);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both halves together, without a sandbox: a client on the inside port reaches a server on
    /// this machine's port through the socket.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_connection_crosses_both_relays() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut c, _) = server.accept().await.unwrap();
            let mut b = [0u8; 4];
            tokio::io::AsyncReadExt::read_exact(&mut c, &mut b).await.unwrap();
            tokio::io::AsyncWriteExt::write_all(&mut c, b"pong").await.unwrap();
        });
        let dir = tempfile_dir();
        let relay = start(&dir, &[port]).await.unwrap();
        let socket = relay.socket(port);
        // The inside half, on a port of its own (the real one is taken by the server here).
        let inside = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let inside_port = inside.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let conn = inside.incoming().next().unwrap().unwrap();
            let out = std::os::unix::net::UnixStream::connect(&socket).unwrap();
            pump(conn, out);
        });
        let reply = tokio::task::spawn_blocking(move || {
            let mut c = std::net::TcpStream::connect(("127.0.0.1", inside_port)).unwrap();
            c.write_all(b"ping").unwrap();
            let mut b = [0u8; 4];
            c.read_exact(&mut b).unwrap();
            b
        })
        .await
        .unwrap();
        assert_eq!(&reply, b"pong");
        let gone = relay.dir.clone();
        drop(relay);
        assert!(!gone.exists());
    }

    #[test]
    fn bad_arguments_are_refused() {
        assert_eq!(run_inside(&["--port".into(), "x".into()]), 2);
        assert_eq!(run_inside(&["--port".into(), "1=/s".into()]), 2);
        assert_eq!(run_inside(&["--".into(), "/bin/sh".into(), "-c".into(), "exit 3".into()]), 3);
    }

    fn tempfile_dir() -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("relay-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
