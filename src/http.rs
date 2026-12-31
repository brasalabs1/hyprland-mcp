//! Private Streamable HTTP adapter for an exclusive, authenticated MCP client.
//! Loopback binding only; a separately authorized private proxy may forward.
use crate::{mcp::DesktopServer, recording};
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, HeaderName, Method, StatusCode, header, uri::Authority},
    response::Response,
    routing::any,
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use serde_json::Value;
use std::{
    ffi::CStr,
    fs::OpenOptions,
    io::{self, Read},
    net::{Ipv4Addr, SocketAddrV4},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{sync::Semaphore, time::timeout};
use tokio_util::sync::CancellationToken;

const MAX_REQUEST: usize = 256 * 1024;
pub(crate) const MAX_ENCODED_RESPONSE: usize = 10_000_000;
const IDLE: Duration = Duration::from_secs(300);
const SESSION_HEADER: &str = "mcp-session-id";
const VERSION_HEADER: &str = "mcp-protocol-version";
const VERSIONS: &[&str] = &["2025-03-26", "2025-06-18", "2025-11-25"];

type McpHttp = StreamableHttpService<DesktopServer, LocalSessionManager>;

pub struct HttpOptions {
    pub port: u16,
    pub token_file: PathBuf,
    pub proxy_host: Option<String>,
    pub tailnet_ip: Option<Ipv4Addr>,
}

fn bad_input(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

impl HttpOptions {
    pub fn parse(args: impl Iterator<Item = String>) -> io::Result<Self> {
        let mut args = args;
        let mut port = None;
        let mut token_file = None;
        let mut proxy_host = None;
        let mut tailnet_ip = None;
        while let Some(key) = args.next() {
            let value = args
                .next()
                .ok_or_else(|| bad_input("Missing HTTP option value"))?;
            match key.as_str() {
                "--port" if port.is_none() => {
                    port = Some(
                        value
                            .parse::<u16>()
                            .ok()
                            .filter(|p| *p != 0)
                            .ok_or_else(|| bad_input("Invalid loopback port"))?,
                    );
                }
                "--token-file" if token_file.is_none() => token_file = Some(PathBuf::from(value)),
                "--tailnet-ip" if tailnet_ip.is_none() => {
                    let ip = value
                        .parse::<Ipv4Addr>()
                        .ok()
                        .filter(|ip| is_tailnet_range(*ip))
                        .ok_or_else(|| {
                            bad_input("Tailnet IP must be an explicit Tailscale-range IPv4")
                        })?;
                    tailnet_ip = Some(ip);
                }
                "--proxy-host" if proxy_host.is_none() => {
                    proxy_authority(&value)?;
                    proxy_host = Some(value);
                }
                _ => return Err(bad_input("Unknown or duplicate HTTP option")),
            }
        }
        let port = port.unwrap_or(8765);
        if tailnet_ip.is_some()
            && let Some(host) = &proxy_host
            && proxy_authority(host)?.port_u16() != Some(port)
        {
            return Err(bad_input(
                "Direct tailnet MagicDNS Host must include the exact listener port",
            ));
        }
        Ok(Self {
            port,
            token_file: token_file.ok_or_else(|| bad_input("HTTP requires --token-file"))?,
            proxy_host,
            tailnet_ip,
        })
    }
}

fn proxy_authority(value: &str) -> io::Result<Authority> {
    let authority = value
        .parse::<Authority>()
        .map_err(|_| bad_input("Invalid private proxy authority"))?;
    let host = authority.host();
    if value.contains('@')
        || value.contains('*')
        || !host.ends_with(".ts.net")
        || !host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        || host.len() <= ".ts.net".len()
        || authority.port_u16().is_some_and(|p| p == 0)
    {
        return Err(bad_input(
            "Proxy authority must be an exact lowercase tailnet .ts.net host, optionally port",
        ));
    }
    Ok(authority)
}

// Tailscale allocates IPv4 addresses from 100.64.0.0/10. Range alone does
// not authorize a bind: the exact address must be on this host's UP tailscale0.
fn is_tailnet_range(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

fn assigned_to_tailscale(ip: Ipv4Addr) -> io::Result<bool> {
    if !is_tailnet_range(ip) {
        return Ok(false);
    }
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs initializes our pointer; the list is valid until
    // freeifaddrs. We walk it synchronously, read only AF_INET sockaddr_in
    // entries with non-null names/addresses, and release exactly once.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Err(io::Error::last_os_error());
    }
    struct Interfaces(*mut libc::ifaddrs);
    impl Drop for Interfaces {
        fn drop(&mut self) {
            unsafe { libc::freeifaddrs(self.0) }
        }
    }
    let _guard = Interfaces(list);
    let mut node = list;
    while !node.is_null() {
        let entry = unsafe { &*node };
        if !entry.ifa_name.is_null()
            && !entry.ifa_addr.is_null()
            && unsafe { CStr::from_ptr(entry.ifa_name) }.to_bytes() == b"tailscale0"
            && entry.ifa_flags & libc::IFF_UP as u32 != 0
            && unsafe { (*entry.ifa_addr).sa_family } == libc::AF_INET as libc::sa_family_t
        {
            let address = unsafe { &*entry.ifa_addr.cast::<libc::sockaddr_in>() };
            if Ipv4Addr::from(address.sin_addr.s_addr.to_ne_bytes()) == ip {
                return Ok(true);
            }
        }
        node = entry.ifa_next;
    }
    Ok(false)
}

fn reusable_ipv4_socket() -> io::Result<socket2::Socket> {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )?;
    // A sequential service restart may inherit server-side TIME_WAIT sockets.
    // REUSEADDR permits rebinding after the old listener exits, not multiple
    // concurrent listeners; never enable SO_REUSEPORT.
    socket.set_reuse_address(true)?;
    Ok(socket)
}

fn bind_tailnet(ip: Ipv4Addr, port: u16) -> io::Result<tokio::net::TcpListener> {
    if !assigned_to_tailscale(ip)? {
        return Err(bad_input(
            "Tailnet IP is not assigned to the active tailscale0 interface",
        ));
    }
    let socket = reusable_ipv4_socket()?;
    // Bind to both the exact interface and the exact address. If the OS denies
    // SO_BINDTODEVICE, do not fall back to a generic listener or request sudo.
    socket.bind_device(Some(b"tailscale0"))?;
    socket.bind(&std::net::SocketAddr::V4(SocketAddrV4::new(ip, port)).into())?;
    socket.listen(128)?;
    socket.set_nonblocking(true)?;
    tokio::net::TcpListener::from_std(socket.into())
}

fn load_token(path: &PathBuf) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| bad_input("Cannot open protected HTTP credential file"))?;
    let meta = file
        .metadata()
        .map_err(|_| bad_input("Cannot inspect HTTP credential file"))?;
    // SAFETY: geteuid has no arguments or side effects.
    let owner = unsafe { libc::geteuid() };
    if !meta.is_file() || meta.uid() != owner || meta.mode() & 0o077 != 0 || meta.len() > 129 {
        return Err(bad_input(
            "HTTP credential must be a regular owner-only file (0600/0400)",
        ));
    }
    let mut token = Vec::new();
    file.take(130)
        .read_to_end(&mut token)
        .map_err(|_| bad_input("Cannot read HTTP credential"))?;
    if token.last() == Some(&b'\n') {
        token.pop();
    }
    if !(32..=128).contains(&token.len())
        || !token
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
    {
        return Err(bad_input(
            "HTTP credential must contain 32–128 base64url/hex characters",
        ));
    }
    Ok(token)
}

fn exactly_one<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, ()> {
    let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| ())?;
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .map(|v| v.to_str().map_err(|_| ()))
        .transpose()?;
    if values.next().is_some() {
        return Err(());
    }
    Ok(value)
}

fn token_matches(expected: &[u8], header: Option<&str>) -> bool {
    let Some(token) = header.and_then(|h| h.strip_prefix("Bearer ")) else {
        return false;
    };
    let supplied = token.as_bytes();
    if supplied.len() != expected.len() {
        return false;
    }
    expected
        .iter()
        .zip(supplied)
        .fold(0u8, |difference, (a, b)| difference | (a ^ b))
        == 0
}

#[derive(Debug)]
enum ExclusiveSession {
    Fresh,
    Initializing {
        started: Instant,
    },
    Active {
        id: String,
        version: String,
        last_activity: Instant,
    },
    Closed,
}

struct HttpState {
    token: Vec<u8>,
    hosts: Vec<String>,
    origins: Vec<String>,
    session: Mutex<ExclusiveSession>,
    service: McpHttp,
    cancellation: CancellationToken,
    slots: Semaphore,
}

fn reject(status: StatusCode, reason: &'static str) -> Response {
    let mut response = Response::new(Body::from(reason));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    if status == StatusCode::UNAUTHORIZED {
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            header::HeaderValue::from_static("Bearer realm=\"hyprland-mcp\""),
        );
    }
    if status == StatusCode::METHOD_NOT_ALLOWED {
        response.headers_mut().insert(
            header::ALLOW,
            header::HeaderValue::from_static("POST, DELETE"),
        );
    }
    response
}

// Check expiration before renewing a session, not only on the timer tick.
fn renew_activity(last_activity: &mut Instant, now: Instant) -> bool {
    if now.saturating_duration_since(*last_activity) >= IDLE {
        return false;
    }
    *last_activity = now;
    true
}

fn close(state: &HttpState) {
    if let Ok(mut session) = state.session.lock() {
        *session = ExclusiveSession::Closed;
    }
    recording::shutdown();
    state.cancellation.cancel();
}

async fn route(State(state): State<Arc<HttpState>>, request: Request) -> Response {
    let headers = request.headers();
    // Validate exact singleton authorities before touching body or desktop state.
    let host = exactly_one(headers, "host").ok().flatten();
    if !host.is_some_and(|h| state.hosts.iter().any(|v| v == h)) {
        return reject(StatusCode::FORBIDDEN, "Unapproved Host");
    }
    match exactly_one(headers, "origin") {
        Ok(None) => (),
        Ok(Some(origin)) if state.origins.iter().any(|v| v == origin) => (),
        _ => return reject(StatusCode::FORBIDDEN, "Unapproved Origin"),
    }
    if !token_matches(
        &state.token,
        exactly_one(headers, "authorization").ok().flatten(),
    ) {
        return reject(StatusCode::UNAUTHORIZED, "Authentication required");
    }
    if request.uri().query().is_some() {
        return reject(StatusCode::BAD_REQUEST, "Unexpected query");
    }
    if !matches!(*request.method(), Method::POST | Method::DELETE) {
        return reject(StatusCode::METHOD_NOT_ALLOWED, "POST or DELETE required");
    }
    let Ok(_lease) = state.slots.try_acquire() else {
        return reject(
            StatusCode::SERVICE_UNAVAILABLE,
            "HTTP operation capacity reached",
        );
    };
    let (parts, body) = request.into_parts();
    let session_id = match exactly_one(&parts.headers, SESSION_HEADER) {
        Ok(value) => value.map(str::to_owned),
        Err(()) => {
            return reject(
                StatusCode::BAD_REQUEST,
                "Duplicate or invalid session header",
            );
        }
    };
    let version_header = match exactly_one(&parts.headers, VERSION_HEADER) {
        Ok(value) => value.map(str::to_owned),
        Err(()) => {
            return reject(
                StatusCode::BAD_REQUEST,
                "Duplicate or invalid protocol header",
            );
        }
    };
    let deleting = parts.method == Method::DELETE;
    let bytes = match timeout(Duration::from_secs(5), to_bytes(body, MAX_REQUEST)).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => return reject(StatusCode::PAYLOAD_TOO_LARGE, "Request body exceeds limit"),
        Err(_) => return reject(StatusCode::REQUEST_TIMEOUT, "Request body timed out"),
    };
    let mut initializing = false;
    let mut requested_version = String::new();
    let mut canonical = bytes.to_vec();
    if deleting {
        if !bytes.is_empty() {
            return reject(StatusCode::BAD_REQUEST, "DELETE body must be empty");
        }
    } else {
        let value: Value = match serde_json::from_slice(&bytes) {
            Ok(Value::Object(map)) => Value::Object(map),
            _ => return reject(StatusCode::BAD_REQUEST, "Expected one JSON-RPC object"),
        };
        if value["jsonrpc"] != "2.0" {
            return reject(StatusCode::BAD_REQUEST, "Invalid JSON-RPC version");
        }
        let method = value["method"].as_str().unwrap_or_default();
        initializing = method == "initialize";
        if method.is_empty() || method == "server/discover" {
            return reject(
                StatusCode::BAD_REQUEST,
                "Exclusive legacy MCP session required",
            );
        }
        if initializing {
            let Some(version) = value["params"]["protocolVersion"]
                .as_str()
                .filter(|v| VERSIONS.contains(v))
            else {
                return reject(
                    StatusCode::BAD_REQUEST,
                    "Supported legacy protocol version required",
                );
            };
            if version_header.as_deref().is_some_and(|h| h != version) {
                return reject(StatusCode::BAD_REQUEST, "Protocol version mismatch");
            }
            requested_version = version.to_owned();
        }
        // The SDK can select discover/stateless semantics even with a legacy
        // header when draft metadata is present. Reject that entire namespace
        // so no request can instantiate a second service/registry identity.
        if value["params"]["_meta"].as_object().is_some_and(|meta| {
            meta.keys()
                .any(|key| key.starts_with("io.modelcontextprotocol/"))
        }) {
            return reject(
                StatusCode::BAD_REQUEST,
                "Stateless protocol metadata unsupported",
            );
        }
        // Guard and SDK consume the exact same normalized object, including any
        // duplicate-key collapse done by serde_json; no interpretation mismatch.
        canonical = serde_json::to_vec(&value).expect("JSON value serializes");
        if canonical.len() > MAX_REQUEST {
            return reject(StatusCode::PAYLOAD_TOO_LARGE, "Request body exceeds limit");
        }
    }
    {
        let Ok(mut session) = state.session.lock() else {
            return reject(StatusCode::SERVICE_UNAVAILABLE, "Session unavailable");
        };
        match &mut *session {
            ExclusiveSession::Fresh if initializing && session_id.is_none() => {
                *session = ExclusiveSession::Initializing {
                    started: Instant::now(),
                }
            }
            ExclusiveSession::Fresh => {
                return reject(StatusCode::NOT_FOUND, "No active MCP session");
            }
            ExclusiveSession::Initializing { .. } => {
                return reject(StatusCode::CONFLICT, "MCP session initialization pending");
            }
            ExclusiveSession::Active { .. } if initializing => {
                return reject(
                    StatusCode::CONFLICT,
                    "Only one exclusive MCP session per process",
                );
            }
            ExclusiveSession::Active {
                id,
                version,
                last_activity,
            } => {
                if session_id.as_deref() != Some(id.as_str()) {
                    return reject(StatusCode::NOT_FOUND, "Unknown MCP session");
                }
                if version_header.as_deref() != Some(version.as_str()) {
                    return reject(
                        StatusCode::BAD_REQUEST,
                        "Protocol version mismatch or missing",
                    );
                }
                if !renew_activity(last_activity, Instant::now()) {
                    // Do not refresh an expired session during the watchdog's
                    // five-second polling interval. Mark it closed before releasing
                    // the registry lock, so another concurrent request cannot race.
                    *session = ExclusiveSession::Closed;
                    drop(session);
                    close(&state);
                    return reject(StatusCode::GONE, "MCP session expired");
                }
            }
            ExclusiveSession::Closed => return reject(StatusCode::GONE, "MCP session closed"),
        }
    }
    // Forward validated request to official rmcp transport. Authorization is not
    // required in its request extensions and must not reach backend/log sinks.
    let mut parts = parts;
    parts.headers.remove(header::AUTHORIZATION);
    parts.headers.remove(header::CONTENT_LENGTH);
    let response = match timeout(
        Duration::from_secs(25),
        state
            .service
            .handle(Request::from_parts(parts, Body::from(canonical))),
    )
    .await
    {
        Ok(response) => response,
        Err(_) => {
            if initializing {
                close(&state);
            }
            return reject(
                StatusCode::GATEWAY_TIMEOUT,
                "MCP request timed out; effect may be unknown",
            );
        }
    };
    let (mut response_parts, response_body) = response.into_parts();
    let payload = match timeout(
        Duration::from_secs(25),
        to_bytes(Body::new(response_body), MAX_ENCODED_RESPONSE),
    )
    .await
    {
        Ok(Ok(bytes)) => bytes,
        _ => {
            if initializing {
                close(&state);
            }
            return reject(
                StatusCode::BAD_GATEWAY,
                "MCP response exceeded limit or deadline; effect may be unknown",
            );
        }
    };
    if initializing {
        let new_id = exactly_one(&response_parts.headers, SESSION_HEADER)
            .ok()
            .flatten()
            .map(str::to_owned);
        if !response_parts.status.is_success() || new_id.is_none() {
            // If initialization allocated an SDK session before failing, never
            // issue a second identity in this process.
            close(&state);
            return reject(
                StatusCode::BAD_REQUEST,
                "MCP initialization failed; restart required",
            );
        }
        if let Ok(mut session) = state.session.lock() {
            *session = ExclusiveSession::Active {
                id: new_id.expect("checked"),
                version: requested_version,
                last_activity: Instant::now(),
            };
        } else {
            close(&state);
            return reject(StatusCode::SERVICE_UNAVAILABLE, "Session unavailable");
        }
    }
    if deleting && response_parts.status.is_success() {
        close(&state);
    }
    response_parts.headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response_parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(response_parts, Body::from(payload))
}

pub async fn serve(options: HttpOptions) -> io::Result<()> {
    let token = load_token(&options.token_file)?;
    let tailnet = options.tailnet_ip.is_some();
    let listen_ip = options.tailnet_ip.unwrap_or(Ipv4Addr::LOCALHOST);
    let listener = if let Some(ip) = options.tailnet_ip {
        bind_tailnet(ip, options.port)?
    } else {
        tokio::net::TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, options.port)).await?
    };
    let mut hosts = vec![format!("{listen_ip}:{}", options.port)];
    // Direct tailnet HTTP is intended for native agents only. Even a matching
    // browser Origin is rejected; private TLS proxy mode remains separate.
    let mut origins = if tailnet {
        Vec::new()
    } else {
        vec![format!("http://127.0.0.1:{}", options.port)]
    };
    if let Some(proxy) = options.proxy_host {
        let authority = proxy_authority(&proxy)?;
        if tailnet && authority.port_u16() != Some(options.port) {
            return Err(bad_input(
                "Direct tailnet MagicDNS Host must include exact listener port",
            ));
        }
        hosts.push(proxy.clone());
        if !tailnet {
            origins.push(format!("https://{proxy}"));
            if authority.port_u16() == Some(443) {
                origins.push(format!("https://{}", authority.host()));
            }
        }
    }
    let cancellation = CancellationToken::new();
    let config = StreamableHttpServerConfig::default()
        .with_allowed_hosts(hosts.clone())
        .with_allowed_origins(origins.clone())
        .enforce_origin_validation()
        .with_legacy_session_mode(true)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_sse_retry(None)
        .with_max_request_body_bytes(MAX_REQUEST)
        .with_cancellation_token(cancellation.clone());
    let service = StreamableHttpService::new(
        || Ok(DesktopServer::new_http()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    let state = Arc::new(HttpState {
        token,
        hosts,
        origins,
        session: Mutex::new(ExclusiveSession::Fresh),
        service,
        cancellation: cancellation.clone(),
        slots: Semaphore::new(16),
    });
    let check = state.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            tokio::select! {
                _ = check.cancellation.cancelled() => break,
                _ = tick.tick() => {
                    let expired = check.session.lock().ok().is_some_and(|s| matches!(&*s, ExclusiveSession::Active {last_activity, ..} if last_activity.elapsed() >= IDLE) || matches!(&*s, ExclusiveSession::Initializing {started} if started.elapsed() >= Duration::from_secs(60)));
                    if expired { close(&check); break; }
                }
            }
        }
    });
    let shutdown = state.clone();
    tokio::spawn(async move {
        let mut term =
            match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                Ok(signal) => signal,
                Err(_) => return,
            };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => close(&shutdown),
            _ = term.recv() => close(&shutdown),
            _ = shutdown.cancellation.cancelled() => (),
        }
    });
    // No credentials, session IDs, requests or screenshots are logged.
    let router = Router::new().route("/mcp", any(route)).with_state(state);
    axum::serve(listener, router)
        .with_graceful_shutdown(cancellation.cancelled_owned())
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_tailnet_proxy_only() {
        assert!(proxy_authority("notebook.example.ts.net").is_ok());
        for invalid in [
            "*.ts.net",
            "example.com",
            "notebook.ts.net@evil.com",
            "https://notebook.ts.net",
            "notebook.ts.net/other",
            "UPPER.ts.net",
        ] {
            assert!(proxy_authority(invalid).is_err());
        }
    }
    #[test]
    fn reusable_socket_rebinds_after_active_close_without_parallel_listener() {
        use std::net::{Shutdown, TcpListener, TcpStream};
        let first = reusable_ipv4_socket().unwrap();
        assert!(first.reuse_address().unwrap());
        first
            .bind(&SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0).into())
            .unwrap();
        first.listen(8).unwrap();
        let listener: TcpListener = first.into();
        let addr = listener.local_addr().unwrap();
        // REUSEADDR does not permit a second live listener for the same address.
        let competing = reusable_ipv4_socket().unwrap();
        assert!(competing.bind(&addr.into()).is_err());
        let mut client = TcpStream::connect_timeout(&addr, Duration::from_secs(1)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let (mut accepted, _) = listener.accept().unwrap();
        accepted
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        accepted.shutdown(Shutdown::Write).unwrap();
        assert_eq!(client.read(&mut [0u8; 1]).unwrap(), 0);
        client.shutdown(Shutdown::Write).unwrap();
        assert_eq!(accepted.read(&mut [0u8; 1]).unwrap(), 0);
        drop(accepted);
        drop(client);
        drop(listener);
        // Server was active closer; immediate same-port bind must succeed even
        // if its prior connection is still in TIME_WAIT.
        let restart = reusable_ipv4_socket().unwrap();
        restart.bind(&addr.into()).unwrap();
        restart.listen(8).unwrap();
    }
    #[test]
    fn tailnet_bind_requires_exact_ipv4_and_magicdns_port() {
        let parse = |extra: &[&str]| {
            HttpOptions::parse(
                ["--token-file", "/path/not-read"]
                    .into_iter()
                    .chain(extra.iter().copied())
                    .map(str::to_owned),
            )
        };
        assert!(parse(&[]).unwrap().tailnet_ip.is_none());
        let valid = parse(&[
            "--tailnet-ip",
            "100.64.1.2",
            "--port",
            "18788",
            "--proxy-host",
            "device.example.ts.net:18788",
        ])
        .unwrap();
        assert_eq!(valid.tailnet_ip, Some(Ipv4Addr::new(100, 64, 1, 2)));
        for host in [
            "0.0.0.0",
            "127.0.0.1",
            "192.168.1.1",
            "100.63.1.1",
            "100.128.1.1",
            "::1",
        ] {
            assert!(parse(&["--tailnet-ip", host]).is_err());
        }
        assert!(
            parse(&[
                "--tailnet-ip",
                "100.64.1.2",
                "--port",
                "18788",
                "--proxy-host",
                "device.example.ts.net:18787"
            ])
            .is_err()
        );
        assert!(!assigned_to_tailscale(Ipv4Addr::LOCALHOST).unwrap());
    }
    #[test]
    fn expired_session_cannot_be_renewed_before_watchdog_tick() {
        let start = Instant::now();
        let mut expired = start;
        assert!(!renew_activity(&mut expired, start + IDLE));
        assert_eq!(expired, start);
        assert!(!renew_activity(
            &mut expired,
            start + IDLE + Duration::from_secs(1)
        ));
        assert_eq!(expired, start);
        let mut active = start;
        let before = start + IDLE - Duration::from_nanos(1);
        assert!(renew_activity(&mut active, before));
        assert_eq!(active, before);
    }
    #[test]
    fn bearer_and_singleton_headers() {
        let token = b"012345678901234567890123456789ab";
        assert!(token_matches(
            token,
            Some("Bearer 012345678901234567890123456789ab")
        ));
        assert!(!token_matches(
            token,
            Some("Bearer 012345678901234567890123456789ac")
        ));
        let mut headers = HeaderMap::new();
        headers.append(
            header::HOST,
            header::HeaderValue::from_static("127.0.0.1:8765"),
        );
        assert_eq!(exactly_one(&headers, "host"), Ok(Some("127.0.0.1:8765")));
        headers.append(
            header::HOST,
            header::HeaderValue::from_static("evil.example"),
        );
        assert!(exactly_one(&headers, "host").is_err());
    }
}
