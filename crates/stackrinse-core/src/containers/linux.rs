mod report;

use super::{ContainerError as Error, ContainerReport};
use socket2::{Domain, SockAddr, Socket, Type};
use std::{
    env, fs,
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{FileTypeExt, MetadataExt},
            net::UnixStream,
        },
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const HOST: &str = "unix:///var/run/docker.sock";
const REQUEST: &[u8] = b"GET /v1.44/system/df HTTP/1.0\r\nHost: localhost\r\nAccept: application/json\r\nConnection: close\r\n\r\n";
const MAX_HEADER: usize = 16 * 1024;
const MAX_BODY: usize = 4 * 1024 * 1024;
const IO_SLICE: Duration = Duration::from_millis(150);
const DEADLINE: Duration = Duration::from_secs(10);

pub(super) fn measure(cancel: &AtomicBool) -> Result<ContainerReport, Error> {
    // SAFETY: geteuid has no arguments or pointer inputs.
    let uid = unsafe { libc::geteuid() };
    let (requested, rootless) = configured_endpoint(uid, |key| match env::var(key) {
        Ok(value) => Some(value),
        Err(env::VarError::NotPresent) => None,
        Err(env::VarError::NotUnicode(_)) => Some("invalid".into()),
    })?;
    check(cancel, Instant::now() + DEADLINE)?;
    let canonical = fs::canonicalize(&requested).map_err(|_| Error::Unavailable)?;
    if canonical != rootless
        && canonical != Path::new("/run/docker.sock")
        && canonical != Path::new("/run/codex-docker/docker.sock")
    {
        return Err(Error::Endpoint);
    }
    if requested == rootless && canonical != rootless {
        return Err(Error::Endpoint);
    }
    let stream = connect(&canonical, cancel)?;
    let payload = request(stream, cancel, Instant::now() + DEADLINE)?;
    report::parse(&payload, format!("unix://{}", requested.display()))
}

fn configured_endpoint(
    uid: u32,
    read: impl Fn(&str) -> Option<String>,
) -> Result<(PathBuf, PathBuf), Error> {
    if read("DOCKER_CONTEXT").is_some_and(|context| !context.is_empty() && context != "default")
        || ["DOCKER_TLS", "DOCKER_TLS_VERIFY", "DOCKER_CERT_PATH"]
            .iter()
            .any(|key| read(key).is_some_and(|value| !value.is_empty()))
    {
        return Err(Error::Endpoint);
    }
    let rootless = PathBuf::from(format!("/run/user/{uid}/docker.sock"));
    let host = read("DOCKER_HOST").filter(|value| !value.is_empty());
    let selected = match host.as_deref().unwrap_or(HOST) {
        HOST | "unix:///run/docker.sock" => PathBuf::from("/var/run/docker.sock"),
        host if host
            .strip_prefix("unix://")
            .is_some_and(|path| Path::new(path) == rootless) =>
        {
            rootless.clone()
        }
        _ => return Err(Error::Endpoint),
    };
    Ok((selected, rootless))
}

fn check(cancel: &AtomicBool, deadline: Instant) -> Result<(), Error> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else if Instant::now() >= deadline {
        Err(Error::Timeout)
    } else {
        Ok(())
    }
}

fn connect(path: &Path, cancel: &AtomicBool) -> Result<UnixStream, Error> {
    let before = fs::symlink_metadata(path).map_err(|_| Error::Unavailable)?;
    if !before.file_type().is_socket() {
        return Err(Error::Unavailable);
    }
    check(cancel, Instant::now() + DEADLINE)?;
    let socket = Socket::new(Domain::UNIX, Type::STREAM, None).map_err(|_| Error::Unavailable)?;
    let address = SockAddr::unix(path).map_err(|_| Error::Endpoint)?;
    socket
        .connect_timeout(&address, IO_SLICE)
        .map_err(|error| {
            if error.kind() == io::ErrorKind::TimedOut {
                Error::Timeout
            } else {
                Error::Unavailable
            }
        })?;
    let stream = UnixStream::from(std::os::fd::OwnedFd::from(socket));
    let after = fs::symlink_metadata(path).map_err(|_| Error::Peer)?;
    if (before.dev(), before.ino(), before.uid()) != (after.dev(), after.ino(), after.uid())
        || !after.file_type().is_socket()
        || !verified_peer(&stream, before.uid(), path)
    {
        return Err(Error::Peer);
    }
    stream
        .set_read_timeout(Some(IO_SLICE))
        .map_err(|_| Error::Unavailable)?;
    stream
        .set_write_timeout(Some(IO_SLICE))
        .map_err(|_| Error::Unavailable)?;
    Ok(stream)
}

fn verified_peer(stream: &UnixStream, socket_owner: u32, path: &Path) -> bool {
    let mut credentials: libc::ucred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut length = std::mem::size_of_val(&credentials) as libc::socklen_t;
    // SAFETY: arguments refer to the connected local socket and live output storage.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut credentials).cast(),
            &mut length,
        )
    };
    if result != 0
        || length as usize != std::mem::size_of_val(&credentials)
        || credentials.pid <= 0
        || credentials.uid != socket_owner
    {
        return false;
    }
    let process = fs::read_to_string(format!("/proc/{}/comm", credentials.pid));
    process.is_ok_and(|name| {
        name.trim_end() == "dockerd"
            // A systemd-activated Docker socket is bound by the system manager.
            // Restrict this case to the single standard, root-owned endpoint.
            || (credentials.pid == 1 && credentials.uid == 0
                && path == Path::new("/run/docker.sock")
                && name.trim_end() == "systemd")
    })
}

fn retry(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::Interrupted | io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

fn request(
    mut socket: UnixStream,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<Vec<u8>, Error> {
    let mut remaining = REQUEST;
    while !remaining.is_empty() {
        check(cancel, deadline)?;
        match socket.write(remaining) {
            Ok(0) => return Err(Error::Response),
            Ok(bytes) => remaining = &remaining[bytes..],
            Err(error) if retry(&error) => continue,
            Err(_) => return Err(Error::Response),
        }
    }
    let mut response = Vec::new();
    let mut buffer = [0; 8192];
    let mut body_start = None;
    let mut expected = None;
    loop {
        check(cancel, deadline)?;
        match socket.read(&mut buffer) {
            Ok(0) => break,
            Ok(bytes) => response.extend_from_slice(&buffer[..bytes]),
            Err(error) if retry(&error) => continue,
            Err(_) => return Err(Error::Response),
        }
        if body_start.is_none() {
            if let Some(end) = response.windows(4).position(|window| window == b"\r\n\r\n") {
                if end > MAX_HEADER {
                    return Err(Error::TooLarge);
                }
                expected = header(&response[..end])?;
                body_start = Some(end + 4);
            } else if response.len() >= MAX_HEADER {
                return Err(Error::TooLarge);
            }
        }
        if let Some(start) = body_start {
            let received = response.len() - start;
            if received > MAX_BODY {
                return Err(Error::TooLarge);
            }
            if let Some(size) = expected {
                if received == size {
                    break;
                }
                if received > size {
                    return Err(Error::Response);
                }
            }
        }
    }
    check(cancel, deadline)?;
    let start = body_start.ok_or(Error::Response)?;
    if expected.is_some_and(|length| length != response.len() - start) {
        return Err(Error::Response);
    }
    response.drain(..start);
    Ok(response)
}

fn header(bytes: &[u8]) -> Result<Option<usize>, Error> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Response)?;
    let mut lines = text.split("\r\n");
    let mut status = lines.next().ok_or(Error::Response)?.split_whitespace();
    if !matches!(status.next(), Some("HTTP/1.0" | "HTTP/1.1")) || status.next() != Some("200") {
        return Err(Error::Response);
    }
    let mut length = None;
    let mut json = false;
    let mut docker = false;
    for line in lines {
        let (key, value) = line.split_once(':').ok_or(Error::Response)?;
        let value = value.trim();
        if key.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(Error::Response);
            }
            let size = value.parse().map_err(|_| Error::Response)?;
            if size > MAX_BODY {
                return Err(Error::TooLarge);
            }
            length = Some(size);
        } else if key.eq_ignore_ascii_case("transfer-encoding") {
            return Err(Error::Response); // HTTP/1.0 EOF or Content-Length only.
        } else if key.eq_ignore_ascii_case("content-type") {
            json = value
                .split(';')
                .next()
                .is_some_and(|mime| mime.trim() == "application/json");
        } else if key.eq_ignore_ascii_case("api-version") {
            docker = !value.is_empty();
        }
    }
    if !json || !docker {
        return Err(Error::Response);
    }
    Ok(length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::net::UnixListener, thread};

    #[test]
    fn only_conventional_local_paths_are_accepted() {
        let resolve = |host: Option<&str>, context: Option<&str>, tls: Option<&str>| {
            configured_endpoint(1000, |key| {
                match key {
                    "DOCKER_HOST" => host,
                    "DOCKER_CONTEXT" => context,
                    "DOCKER_TLS_VERIFY" => tls,
                    _ => None,
                }
                .map(String::from)
            })
        };
        assert_eq!(
            resolve(None, None, None).unwrap().0,
            Path::new("/var/run/docker.sock")
        );
        assert_eq!(
            resolve(
                Some("unix:///run/user/1000/docker.sock"),
                Some("default"),
                None
            )
            .unwrap()
            .0,
            Path::new("/run/user/1000/docker.sock")
        );
        for host in [
            "tcp://localhost:2375",
            "ssh://remote",
            "http://remote",
            "unix:///tmp/docker.sock",
            "unix:///run/user/2000/docker.sock",
            "npipe:////./pipe/docker_engine",
            "unix:///run/user/1000/../1000/docker.sock",
        ] {
            assert!(
                matches!(resolve(Some(host), None, None), Err(Error::Endpoint)),
                "{host}"
            );
        }
        assert!(matches!(
            resolve(Some(HOST), Some("remote"), None),
            Err(Error::Endpoint)
        ));
        assert!(matches!(
            resolve(None, None, Some("1")),
            Err(Error::Endpoint)
        ));
    }

    #[test]
    fn exact_request_and_limited_structured_response() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("engine");
        let listener = UnixListener::bind(&path).unwrap();
        let worker = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![0; REQUEST.len()];
            stream.read_exact(&mut request).unwrap();
            assert_eq!(request, REQUEST);
            let response = br#"{"LayersSize":65536,"Images":[{"Id":"a","Size":49152,"SharedSize":32768,"RepoTags":["sample:a","sample:b"],"Labels":{"token":"secret-sentinel"}},{"Id":"a","Size":49152}],"Containers":[{"Id":"c","Names":["/worker"],"SizeRw":-1,"State":"exited","Command":"secret-sentinel"}],"Volumes":[{"Name":"anon","Driver":"local","Labels":{"com.docker.volume.anonymous":"","private":"secret-sentinel"},"UsageData":{"Size":0},"Mountpoint":"secret-sentinel"}],"BuildCache":[{"ID":"cache","Type":"regular","Shared":true,"InUse":false,"Size":4096}]}"#;
            write!(stream, "HTTP/1.0 200 OK\r\nApi-Version: 1.44\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", response.len()).unwrap();
            stream.write_all(response).unwrap();
        });
        let stop = AtomicBool::new(false);
        let stream = UnixStream::connect(&path).unwrap();
        stream.set_read_timeout(Some(IO_SLICE)).unwrap();
        let bytes = request(stream, &stop, Instant::now() + DEADLINE).unwrap();
        let report = report::parse(&bytes, "local fixture".into()).unwrap();
        assert_eq!(report.image_count, 1);
        assert_eq!(report.image_layers_bytes, Some(65536));
        assert_eq!(report.images[0].shared_bytes, Some(32768));
        assert_eq!(report.stopped_count, 1);
        assert_eq!(report.containers[0].writable_bytes, None);
        assert_eq!(report.volumes[0].reported_bytes, Some(0));
        assert!(report.volumes[0].anonymous_marker);
        assert_eq!(report.build_cache[0].shared, Some(true));
        assert!(!serde_json::to_string(&report)
            .unwrap()
            .contains("secret-sentinel"));
        worker.join().unwrap();
    }

    #[test]
    fn a_local_non_engine_socket_is_refused_before_a_request() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("engine");
        let listener = UnixListener::bind(&path).unwrap();
        assert!(matches!(
            connect(&path, &AtomicBool::new(false)),
            Err(Error::Peer)
        ));
        let (mut socket, _) = listener.accept().unwrap();
        assert_eq!(socket.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn refusal_does_not_follow_redirects_or_accept_oversized_payloads() {
        assert!(matches!(
            header(b"HTTP/1.0 301 Moved\r\nLocation: http://remote"),
            Err(Error::Response)
        ));
        assert!(matches!(header(b"HTTP/1.0 200 OK\r\nApi-Version: 1.44\r\nContent-Type: application/json\r\nContent-Length: 99999999"), Err(Error::TooLarge)));
        assert!(matches!(header(b"HTTP/1.0 200 OK\r\nApi-Version: 1.44\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked"), Err(Error::Response)));
    }

    #[test]
    fn stalled_peer_times_out_and_cancelled_requests_send_nothing() {
        let (client, mut server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let stop = AtomicBool::new(true);
        assert!(matches!(
            request(client, &stop, Instant::now() + DEADLINE),
            Err(Error::Cancelled)
        ));
        assert_eq!(server.read(&mut [0]).unwrap(), 0);
        let (client, _server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        stop.store(false, Ordering::Relaxed);
        assert!(matches!(
            request(client, &stop, Instant::now() + Duration::from_millis(30)),
            Err(Error::Timeout)
        ));
    }
}
