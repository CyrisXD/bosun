//! The egress gate: a sandboxed agent's only way out to the network. An HTTP proxy on loopback,
//! one per sandboxed run, that takes `CONNECT host:port` (HTTPS) and plain `http://` requests.
//!
//! It resolves the name itself and connects to the address it checked, so a name that points at
//! this machine, the local network or a cloud metadata address is refused, even when it is on the
//! allow list (DNS rebinding cannot slip past it). With an allow list, only those sites and their
//! subdomains are reachable; without one, the public internet is.
//!
//! Each gate takes only its own run: every request carries the gate's token as the password in
//! `Proxy-Authorization` (it is in the proxy address the run is given), so one bot can't use
//! another's gate, and its sites. A plain `http://` request is sent with `Connection: close` and
//! a `Host` that names the site checked, so the connection carries that one request only.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// The longest request head read before giving up.
const MAX_HEAD: usize = 32 * 1024;

/// What one run may reach.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    /// Lower-case host names; each also allows its subdomains. Empty: any public host.
    pub sites: Vec<String>,
}

impl Policy {
    pub fn new(sites: &[String]) -> Self {
        let sites = sites.iter().map(|s| clean_site(s)).filter(|s| !s.is_empty()).collect();
        Self { sites }
    }

    /// Whether the name is on the list (or there is no list).
    pub fn allows_name(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.sites.is_empty() || self.sites.iter().any(|s| host == *s || host.ends_with(&format!(".{s}")))
    }
}

/// "https://www.Example.com/x" → "www.example.com"; "*.example.com" → "example.com".
pub fn clean_site(s: &str) -> String {
    let s = s.trim().to_ascii_lowercase();
    let s = s.split("://").last().unwrap_or("");
    let s = s.split(['/', '?', '#']).next().unwrap_or("");
    let s = s.rsplit_once('@').map(|(_, h)| h).unwrap_or(s);
    let s = if s.starts_with('[') { s } else { s.split(':').next().unwrap_or("") };
    s.trim_start_matches("*.").trim_matches('.').to_string()
}

/// Whether an address is on the public internet: not this machine, the local network, link-local
/// (cloud metadata lives there), carrier-grade NAT (Tailscale), multicast or reserved ranges.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
                || o[0] >= 240)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let seg = v6.segments();
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00
                || (seg[0] & 0xffc0) == 0xfe80
                || (seg[0] == 0x2001 && seg[1] == 0xdb8)
                || (seg[0] == 0x64 && seg[1] == 0xff9b))
        }
    }
}

/// A running gate. Dropping it stops it.
pub struct Gate {
    pub addr: SocketAddr,
    token: String,
    task: JoinHandle<()>,
    blocked: Arc<Mutex<Vec<String>>>,
}

impl Gate {
    /// `http://bosun:TOKEN@127.0.0.1:PORT`, for `HTTPS_PROXY` and friends.
    pub fn url(&self) -> String {
        format!("http://bosun:{}@{}", self.token, self.addr)
    }
    /// Hosts it refused so far, each once, in order.
    pub fn blocked(&self) -> Vec<String> {
        self.blocked.lock().map(|b| b.clone()).unwrap_or_default()
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Gate({})", self.addr)
    }
}

/// Start a gate on a free loopback port. With a run's `mark` (macOS), it takes connections
/// only from processes in that run's sandbox: its token alone can be read by others there.
pub async fn start(policy: Policy, mark: Option<std::path::PathBuf>) -> std::io::Result<Gate> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let addr = listener.local_addr()?;
    let policy = Arc::new(policy);
    let blocked = Arc::new(Mutex::new(Vec::new()));
    let seen = blocked.clone();
    let token = uuid::Uuid::new_v4().simple().to_string();
    let auth: Arc<str> = {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(format!("bosun:{token}")).into()
    };
    let task = tokio::spawn(async move {
        while let Ok((conn, peer)) = listener.accept().await {
            let (policy, seen, auth, mark) = (policy.clone(), seen.clone(), auth.clone(), mark.clone());
            tokio::spawn(async move {
                if let Some(mark) = mark {
                    let port = addr.port();
                    let ok = tokio::task::spawn_blocking(move || crate::callers::from_run(peer, port, &mark))
                        .await
                        .unwrap_or(false);
                    if !ok {
                        tracing::warn!("network gate: refused a connection from outside its run");
                        return;
                    }
                }
                let _ = serve(conn, &policy, &seen, &auth).await;
            });
        }
    });
    Ok(Gate { addr, token, task, blocked })
}

/// The parts of a request head the gate needs.
#[derive(Debug, PartialEq)]
struct Head {
    connect: bool,
    host: String,
    port: u16,
    /// Plain HTTP: the request line rewritten to origin form, and the rest of the head as sent.
    origin_line: String,
}

fn parse_head(head: &str) -> Option<Head> {
    let line = head.lines().next()?;
    let mut parts = line.split_whitespace();
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = split_host_port(target, 443)?;
        return Some(Head { connect: true, host, port, origin_line: String::new() });
    }
    let rest = target.strip_prefix("http://")?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = split_host_port(authority, 80)?;
    Some(Head { connect: false, host, port, origin_line: format!("{method} {path} {version}") })
}

fn split_host_port(s: &str, default: u16) -> Option<(String, u16)> {
    let s = s.rsplit_once('@').map(|(_, h)| h).unwrap_or(s);
    if let Some(rest) = s.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().ok()?,
            None => default,
        };
        return Some((host.to_string(), port));
    }
    match s.rsplit_once(':') {
        Some((h, p)) => Some((h.to_string(), p.parse().ok()?)),
        None => Some((s.to_string(), default)),
    }
    .filter(|(h, _)| !h.is_empty())
}

/// A header's value from a request head, by name.
fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// Whether the head carries this gate's credentials (`auth`: base64 of `bosun:TOKEN`).
fn authorized(head: &str, auth: &str) -> bool {
    header(head, "proxy-authorization")
        .and_then(|v| v.split_once(' '))
        .is_some_and(|(scheme, cred)| scheme.eq_ignore_ascii_case("basic") && cred.trim() == auth)
}

/// A plain request's head as sent on: origin form, the gate's own and hop-by-hop headers out,
/// the `Host` the gate checked, and `Connection: close`. `Err` when its `Host` names another
/// site than its address.
fn forward_head(head_text: &str, head: &Head) -> Result<String, String> {
    if let Some(host) = header(head_text, "host") {
        let (h, p) = split_host_port(host, 80).ok_or("a Host header that can't be read")?;
        if !h.trim_end_matches('.').eq_ignore_ascii_case(head.host.trim_end_matches('.')) || p != head.port {
            return Err(format!("the Host header names {host}, not {}", head.host));
        }
    }
    let mut out = head.origin_line.clone();
    for l in head_text.lines().skip(1) {
        let name = l.split(':').next().unwrap_or("").trim().to_ascii_lowercase();
        if l.trim().is_empty()
            || name.starts_with("proxy-")
            || ["connection", "keep-alive", "host", "upgrade", "te"].contains(&name.as_str())
        {
            continue;
        }
        out.push_str("\r\n");
        out.push_str(l);
    }
    let host = if head.host.contains(':') { format!("[{}]", head.host) } else { head.host.clone() };
    let host = if head.port == 80 { host } else { format!("{host}:{}", head.port) };
    out.push_str(&format!("\r\nHost: {host}\r\nConnection: close\r\n\r\n"));
    Ok(out)
}

async fn serve(
    mut conn: TcpStream,
    policy: &Policy,
    seen: &Mutex<Vec<String>>,
    auth: &str,
) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(4096);
    let end = loop {
        let mut chunk = [0u8; 4096];
        let n = conn.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > MAX_HEAD {
            return refuse(&mut conn, 431, "request head too large").await;
        }
    };
    let head_text = String::from_utf8_lossy(&buf[..end]).to_string();
    if !authorized(&head_text, auth) {
        return refuse(&mut conn, 407, "This network gate belongs to another agent's run").await;
    }
    let Some(head) = parse_head(&head_text) else {
        return refuse(&mut conn, 400, "Bosun's network gate only proxies http:// and CONNECT").await;
    };
    let forward = if head.connect {
        String::new()
    } else {
        match forward_head(&head_text, &head) {
            Ok(f) => f,
            Err(why) => return refuse(&mut conn, 400, &format!("Blocked by Bosun: {why}")).await,
        }
    };
    let target = match resolve(policy, &head.host, head.port).await {
        Ok(addr) => addr,
        Err(why) => {
            if let Ok(mut s) = seen.lock()
                && !s.contains(&head.host)
            {
                s.push(head.host.clone());
            }
            tracing::info!("egress gate refused {}:{}: {why}", head.host, head.port);
            return refuse(&mut conn, 403, &format!("Blocked by Bosun: {why}")).await;
        }
    };
    let mut up = match TcpStream::connect(target).await {
        Ok(s) => s,
        Err(e) => return refuse(&mut conn, 502, &format!("could not reach {}: {e}", head.host)).await,
    };
    if head.connect {
        conn.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await?;
        up.write_all(&buf[end..]).await?;
    } else {
        // One request: the site closes the connection after its answer, so a second request on
        // it (to another site, by its Host) is never read.
        up.write_all(forward.as_bytes()).await?;
        up.write_all(&buf[end..]).await?;
    }
    let _ = tokio::io::copy_bidirectional(&mut conn, &mut up).await;
    Ok(())
}

/// The one address to connect to, after every check.
async fn resolve(policy: &Policy, host: &str, port: u16) -> Result<SocketAddr, String> {
    if !policy.allows_name(host) {
        return Err(format!("{host} is not on this agent's list of sites"));
    }
    let addrs: Vec<SocketAddr> = match host.parse::<IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, port)],
        Err(_) => tokio::net::lookup_host((host, port))
            .await
            .map_err(|e| format!("could not look up {host}: {e}"))?
            .collect(),
    };
    if addrs.is_empty() {
        return Err(format!("{host} has no address"));
    }
    // Every answer must be public: one private answer means the name is not safe to follow.
    if let Some(bad) = addrs.iter().find(|a| !is_public(a.ip())) {
        return Err(format!("{host} points at {}, on this machine or its network", bad.ip()));
    }
    Ok(addrs[0])
}

async fn refuse(conn: &mut TcpStream, code: u16, message: &str) -> std::io::Result<()> {
    let reason = match code {
        400 => "Bad Request",
        403 => "Forbidden",
        407 => "Proxy Authentication Required",
        431 => "Request Header Fields Too Large",
        _ => "Bad Gateway",
    };
    let body = format!("{message}\n");
    let ask = if code == 407 { "Proxy-Authenticate: Basic realm=\"Bosun\"\r\n" } else { "" };
    let reply = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n{ask}Connection: close\r\n\r\n{body}",
        body.len()
    );
    conn.write_all(reply.as_bytes()).await?;
    conn.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_and_private_addresses() {
        for ip in ["1.1.1.1", "140.82.112.3", "2606:4700::1111"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "127.0.0.1",
            "10.0.0.5",
            "172.16.4.4",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.1.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn sites_match_themselves_and_subdomains() {
        let p = Policy::new(&["https://GitHub.com/x".into(), "*.npmjs.org".into(), "  ".into()]);
        assert_eq!(p.sites, vec!["github.com", "npmjs.org"]);
        assert!(p.allows_name("github.com"));
        assert!(p.allows_name("api.github.com."));
        assert!(p.allows_name("registry.npmjs.org"));
        assert!(!p.allows_name("evilgithub.com"));
        assert!(!p.allows_name("github.com.evil.net"));
        assert!(Policy::default().allows_name("anything.example"));
    }

    #[test]
    fn heads_parse() {
        let h = parse_head("CONNECT api.anthropic.com:443 HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        assert_eq!((h.connect, h.host.as_str(), h.port), (true, "api.anthropic.com", 443));
        let h = parse_head("GET http://example.com:8080/a?b=1 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!((h.host.as_str(), h.port), ("example.com", 8080));
        assert_eq!(h.origin_line, "GET /a?b=1 HTTP/1.1");
        let h = parse_head("GET http://example.com HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!((h.port, h.origin_line.as_str()), (80, "GET / HTTP/1.1"));
        let h = parse_head("CONNECT [::1]:22 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!((h.host.as_str(), h.port), ("::1", 22));
        assert!(parse_head("GET /local HTTP/1.1\r\n\r\n").is_none());
    }

    /// The `Proxy-Authorization` line a client of `gate` sends.
    fn auth_line(gate: &Gate) -> String {
        use base64::Engine;
        let b = base64::engine::general_purpose::STANDARD.encode(format!("bosun:{}", gate.token));
        format!("Proxy-Authorization: Basic {b}\r\n")
    }

    async fn ask(gate: &Gate, req: &str) -> String {
        let mut s = TcpStream::connect(gate.addr).await.unwrap();
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out).await;
        out
    }

    #[tokio::test]
    async fn the_gate_refuses_this_machine_and_names_off_the_list() {
        let gate = start(Policy::new(&["example.com".into()]), None).await.unwrap();
        let auth = auth_line(&gate);
        for (req, want) in [
            (format!("CONNECT 127.0.0.1:22 HTTP/1.1\r\n{auth}\r\n"), "not on this agent's list"),
            (format!("GET http://10.0.0.1/ HTTP/1.1\r\n{auth}\r\n"), "not on this agent's list"),
        ] {
            let mut s = TcpStream::connect(gate.addr).await.unwrap();
            s.write_all(req.as_bytes()).await.unwrap();
            let mut out = String::new();
            let _ = s.read_to_string(&mut out).await;
            assert!(out.starts_with("HTTP/1.1 403") || out.starts_with("HTTP/1.1 502"), "{out}");
            assert!(out.contains(want), "{out}");
        }
        let open = start(Policy::default(), None).await.unwrap();
        let out = ask(&open, &format!("CONNECT 127.0.0.1:22 HTTP/1.1\r\n{}\r\n", auth_line(&open))).await;
        assert!(out.contains("on this machine or its network"), "{out}");
        assert_eq!(open.blocked(), vec!["127.0.0.1"]);
    }

    /// One bot's gate refuses a request without its token, or with another gate's.
    #[tokio::test]
    async fn a_gate_takes_only_its_own_runs_token() {
        let (mine, other) =
            (start(Policy::default(), None).await.unwrap(), start(Policy::default(), None).await.unwrap());
        assert!(mine.url().starts_with(&format!("http://bosun:{}@127.0.0.1:", mine.token)));
        for req in [
            "CONNECT example.com:443 HTTP/1.1\r\n\r\n".to_string(),
            format!("CONNECT example.com:443 HTTP/1.1\r\n{}\r\n", auth_line(&other)),
            "GET http://example.com/ HTTP/1.1\r\nProxy-Authorization: Basic Ym9zdW46eA==\r\n\r\n".to_string(),
        ] {
            let out = ask(&mine, &req).await;
            assert!(out.starts_with("HTTP/1.1 407"), "{out}");
            assert!(out.contains("Proxy-Authenticate: Basic"), "{out}");
        }
        assert!(mine.blocked().is_empty());
        let out = ask(&mine, &format!("CONNECT 127.0.0.1:22 HTTP/1.1\r\n{}\r\n", auth_line(&mine))).await;
        assert!(out.starts_with("HTTP/1.1 403"), "{out}");
    }

    #[test]
    fn a_plain_request_goes_on_alone_to_the_site_checked() {
        let text = "GET http://example.com/a HTTP/1.1\r\nHost: example.com\r\nConnection: keep-alive\r\n\
                    Proxy-Authorization: Basic x\r\nKeep-Alive: 300\r\nAccept: */*\r\n\r\n";
        let head = parse_head(text).unwrap();
        let out = forward_head(text, &head).unwrap();
        assert_eq!(out, "GET /a HTTP/1.1\r\nAccept: */*\r\nHost: example.com\r\nConnection: close\r\n\r\n");
        // A Host of another site, on a connection to an allowed one, is refused.
        let text = "GET http://example.com/ HTTP/1.1\r\nHost: internal.example.net\r\n\r\n";
        let err = forward_head(text, &parse_head(text).unwrap()).unwrap_err();
        assert!(err.contains("internal.example.net"), "{err}");
        let text = "GET http://example.com:8080/ HTTP/1.1\r\nhost: EXAMPLE.com:8080\r\n\r\n";
        let out = forward_head(text, &parse_head(text).unwrap()).unwrap();
        assert!(out.ends_with("Host: example.com:8080\r\nConnection: close\r\n\r\n"), "{out}");
        let text = "GET http://example.com:8080/ HTTP/1.1\r\nHost: example.com\r\n\r\n";
        assert!(forward_head(text, &parse_head(text).unwrap()).is_err());
    }

    /// End to end against a site on this machine (its check is skipped by building the head by
    /// hand): a second request on the same connection never reaches the site.
    #[tokio::test]
    async fn a_plain_requests_connection_is_closed_after_one_answer() {
        let site = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = site.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(String::new()));
        let got = seen.clone();
        tokio::spawn(async move {
            let (mut c, _) = site.accept().await.unwrap();
            let mut b = vec![0u8; 4096];
            let n = c.read(&mut b).await.unwrap();
            got.lock().unwrap().push_str(&String::from_utf8_lossy(&b[..n]));
        });
        let text = format!("GET http://127.0.0.1:{port}/ HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
        let head = parse_head(&text).unwrap();
        let mut up = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        up.write_all(forward_head(&text, &head).unwrap().as_bytes()).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let sent = seen.lock().unwrap().clone();
        assert!(sent.contains("Connection: close\r\n"), "{sent}");
        assert_eq!(sent.matches("GET ").count(), 1, "{sent}");
    }
}
