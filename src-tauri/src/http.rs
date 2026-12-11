//! Bounded, cancellable HTTP probes over a direct IPv4 loopback socket.
//! A single deadline covers connecting, writing, headers and body. Socket
//! timeouts are only short polling intervals, not a replacement for that deadline.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::util::{err, Error, Result, HOST};

const CONNECT_TIMEOUT: Duration = Duration::from_millis(150);
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const CANCEL_POLL: Duration = Duration::from_millis(100);
const MAX_BODY: usize = 100_000;
const MAX_LINE: usize = 8 * 1024;
const MAX_HEADERS: usize = 32 * 1024;

/// Next.js may spend seconds loading its route graph on the first request.
/// This budget must also fit within the remaining overall startup timeout.
pub const FIRST_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub fn check_server(base: &str, closed: &AtomicBool) -> bool {
    check_server_detail(base, closed).is_ok()
}

fn check_server_detail(base: &str, closed: &AtomicBool) -> Result<()> {
    let manifest = local_json_within(
        &format!("{base}/manifest.webmanifest"),
        READ_TIMEOUT,
        closed,
    )?;
    if !matches!(
        manifest.get("name").and_then(Value::as_str),
        Some("Pi Web") | Some("Pi Agent")
    ) {
        return Err(err("manifest.webmanifest 的 name 不是 Pi Web / Pi Agent"));
    }
    check_ready_within(base, READ_TIMEOUT, closed)
}

/// For our own verified child only `/api/home` is needed as the readiness gate.
pub fn check_ready_within(base: &str, timeout: Duration, closed: &AtomicBool) -> Result<()> {
    let home = local_json_within(&format!("{base}/api/home"), timeout, closed)?;
    if home
        .get("home")
        .and_then(Value::as_str)
        .map(is_windows_absolute)
        .unwrap_or(false)
    {
        Ok(())
    } else {
        Err(err("api/home 的 home 不是 Windows 绝对路径"))
    }
}

fn is_windows_absolute(value: &str) -> bool {
    if value.starts_with(r"\\") {
        return value.len() > 2;
    }
    let mut chars = value.chars();
    matches!(
        (chars.next(), chars.next(), chars.next()),
        (Some(drive), Some(':'), Some(sep))
            if drive.is_ascii_alphabetic() && (sep == '\\' || sep == '/')
    )
}

pub fn is_port_free(port: u16) -> bool {
    TcpListener::bind((HOST, port)).is_ok()
}

/// Whether something is already listening on the loopback port.
///
/// Deliberately not `!is_port_free`: a bind test holds the port for as long as
/// the socket lives, so polling it while the backend is booting can make the
/// child fail with EADDRINUSE — startup then dies for no visible reason. This
/// asks the kernel what is listening, which holds nothing.
pub fn is_listening(port: u16) -> bool {
    #[cfg(windows)]
    {
        // The table query can fail (rare: iphlpapi missing, out of memory). Fall
        // back to the bind test rather than guess, even though it races.
        win::port_is_listening(port).unwrap_or_else(|| !is_port_free(port))
    }
    #[cfg(not(windows))]
    {
        !is_port_free(port)
    }
}

#[cfg(windows)]
mod win {
    use std::cell::RefCell;
    use std::ffi::c_void;

    use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};

    /// dwLocalAddr is in network byte order, so 127.0.0.1 is these four bytes in
    /// memory regardless of the host's endianness.
    const LOOPBACK: u32 = u32::from_ne_bytes([127, 0, 0, 1]);
    /// A listener bound to the wildcard address blocks or intercepts loopback too.
    const ANY: u32 = 0;
    const IPV6_ANY: [u8; 16] = [0; 16];
    const IPV6_LOOPBACK: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    const IPV6_MAPPED_LOOPBACK: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 127, 0, 0, 1];
    /// Both listener tables are `dwNumEntries` followed by that many rows, so
    /// rows start this many bytes into the raw buffer.
    const TABLE_HEADER: usize = std::mem::size_of::<u32>();

    thread_local! {
        /// Reused across probes. Readiness asks for the listener table every
        /// 20 ms while the backend boots, and the table is far larger than the
        /// one port being looked for, so allocating it fresh each round was the
        /// bulk of the work. `RefCell` is enough: the IPv4 and IPv6 lookups
        /// never nest, and every thread keeps its own buffer.
        static LISTENER_WORDS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    /// Fetches the listener table for `family` and hands it to `inspect`.
    /// `None` means the query itself failed, never "nothing is listening".
    fn with_listener_table<T>(family: u16, inspect: impl FnOnce(&[u32]) -> T) -> Option<T> {
        LISTENER_WORDS.with(|cell| {
            let mut words = cell.borrow_mut();
            // A u32 buffer, not u8: both tables are cast to structs of u32-aligned
            // fields, and a byte vector is not guaranteed to be suitably aligned.
            //
            // Start from the buffer we already hold. Passing 0 forced an
            // ERROR_INSUFFICIENT_BUFFER round on every probe even when the
            // reused buffer was already large enough, which is the one extra
            // Win32 call that made reuse worth less than it looked.
            let mut size: u32 = (words.len() * 4) as u32;
            for _ in 0..4 {
                let buffer = if words.is_empty() {
                    std::ptr::null_mut()
                } else {
                    words.as_mut_ptr().cast::<c_void>()
                };
                let code = unsafe {
                    GetExtendedTcpTable(
                        buffer,
                        &mut size,
                        0,
                        u32::from(family),
                        TCP_TABLE_OWNER_PID_LISTENER,
                        0,
                    )
                };
                if code == ERROR_INSUFFICIENT_BUFFER {
                    // `size` now holds the bytes required. Grow to it and never
                    // shrink: the table size is a high-water mark, and handing
                    // capacity back would just cost the same call again later.
                    if size as usize > words.len() * 4 {
                        words.resize((size as usize).div_ceil(4).max(1), 0);
                    }
                    size = (words.len() * 4) as u32;
                    continue;
                }
                if code != 0 {
                    return None;
                }
                return Some(inspect(&words));
            }
            // Kept growing for four rounds: the table is churning. Say nothing
            // rather than read a buffer that was never filled.
            None
        })
    }

    /// Reads `dwNumEntries` and the rows that follow it straight out of the raw
    /// table buffer, clamped to what the buffer can actually hold.
    ///
    /// Rows are addressed by offset rather than by casting the buffer to
    /// `MIB_TCPTABLE_OWNER_PID`/`MIB_TCP6TABLE_OWNER_PID`: a reused buffer can be
    /// longer than the rows it currently holds, so the count the kernel reports
    /// is not on its own proof that the buffer carries that many rows. `T` is
    /// always one of those two row structs, whose fields are `u32`-aligned, and
    /// the base is a `Vec<u32>`, so the offset stays properly aligned.
    unsafe fn table_rows<T>(words: &[u32]) -> &[T] {
        debug_assert!(std::mem::align_of::<T>() <= std::mem::align_of::<u32>());
        let base = words.as_ptr().cast::<u8>();
        let count = unsafe { base.cast::<u32>().read_unaligned() } as usize;
        let room = (words.len() * 4).saturating_sub(TABLE_HEADER) / std::mem::size_of::<T>();
        unsafe { std::slice::from_raw_parts(base.add(TABLE_HEADER).cast::<T>(), count.min(room)) }
    }

    fn v4_port_is_listening(port: u16) -> Option<bool> {
        with_listener_table(AF_INET, |words| {
            if words.is_empty() {
                return false;
            }
            let rows: &[MIB_TCPROW_OWNER_PID] = unsafe { table_rows(words) };
            rows.iter().any(|row| {
                local_port(row.dwLocalPort) == port && matches!(row.dwLocalAddr, ANY | LOOPBACK)
            })
        })
    }

    fn v6_port_is_listening(port: u16) -> Option<bool> {
        with_listener_table(AF_INET6, |words| {
            if words.is_empty() {
                return false;
            }
            let rows: &[MIB_TCP6ROW_OWNER_PID] = unsafe { table_rows(words) };
            rows.iter().any(|row: &MIB_TCP6ROW_OWNER_PID| {
                local_port(row.dwLocalPort) == port
                    && matches!(
                        row.ucLocalAddr,
                        IPV6_ANY | IPV6_LOOPBACK | IPV6_MAPPED_LOOPBACK
                    )
            })
        })
    }

    /// `None` when the query itself failed, so the caller can pick a fallback.
    pub(super) fn port_is_listening(port: u16) -> Option<bool> {
        let v4 = v4_port_is_listening(port)?;
        if v4 {
            return Some(true);
        }
        // Dual-stack `[::]` (Node's default when `--hostname` is omitted) and
        // `[::1]` live in the IPv6 listener table, not the IPv4 one.
        Some(v6_port_is_listening(port).unwrap_or(false))
    }

    /// dwLocalPort carries the port in network byte order in its low 16 bits.
    fn local_port(raw: u32) -> u16 {
        u16::from_be(raw as u16)
    }
}

struct Budget<'a> {
    deadline: Instant,
    closed: &'a AtomicBool,
}

impl Budget<'_> {
    fn remaining(&self) -> io::Result<Duration> {
        if self.closed.load(Ordering::SeqCst) {
            // read_exact/read_to_end automatically retry Interrupted, so cancellation
            // must use a terminal error kind rather than an interrupted syscall.
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "应用正在退出",
            ));
        }
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "本地 HTTP 请求超时"))
    }
}

struct DeadlineStream<'a> {
    socket: TcpStream,
    budget: Budget<'a>,
}

impl Read for DeadlineStream<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let left = self.budget.remaining()?;
            self.socket.set_read_timeout(Some(left.min(CANCEL_POLL)))?;
            match self.socket.read(buffer) {
                Err(error) if retryable(&error) => continue,
                result => {
                    self.budget.remaining()?;
                    return result;
                }
            }
        }
    }
}

impl Write for DeadlineStream<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        loop {
            let left = self.budget.remaining()?;
            self.socket.set_write_timeout(Some(left.min(CANCEL_POLL)))?;
            match self.socket.write(buffer) {
                Err(error) if retryable(&error) => continue,
                result => {
                    self.budget.remaining()?;
                    return result;
                }
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.budget.remaining()?;
        self.socket.flush()
    }
}

fn retryable(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

fn read_line(reader: &mut impl BufRead) -> Result<String> {
    let mut bytes = Vec::new();
    (&mut *reader)
        .take((MAX_LINE + 1) as u64)
        .read_until(b'\n', &mut bytes)?;
    if bytes.len() > MAX_LINE {
        return Err(err("HTTP line too large"));
    }
    if !bytes.ends_with(b"\r\n") {
        return Err(err("HTTP line is truncated or has invalid framing"));
    }
    String::from_utf8(bytes).map_err(|_| err("HTTP header is not UTF-8"))
}

fn count_headers(total: &mut usize, length: usize) -> Result<()> {
    if length > MAX_HEADERS.saturating_sub(*total) {
        return Err(err("HTTP headers too large"));
    }
    *total += length;
    Ok(())
}

fn local_json_within(url: &str, timeout: Duration, closed: &AtomicBool) -> Result<Value> {
    // Never accept hostnames, non-loopback IPs or request-line control bytes.
    let rest = url
        .strip_prefix("http://127.0.0.1:")
        .ok_or_else(|| err("非法的本地 HTTP 地址"))?;
    let (port, path) = rest.split_once('/').unwrap_or((rest, ""));
    let port: u16 = port.parse().map_err(|_| err("非法的本地 HTTP 端口"))?;
    if path.bytes().any(|byte| byte <= b' ' || byte == 0x7f) {
        return Err(err("非法的本地 HTTP 路径"));
    }
    let budget = Budget {
        deadline: Instant::now()
            .checked_add(timeout)
            .ok_or_else(|| err("非法的本地 HTTP 超时"))?,
        closed,
    };
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let socket = TcpStream::connect_timeout(&address, budget.remaining()?.min(CONNECT_TIMEOUT))?;
    let mut stream = DeadlineStream { socket, budget };
    let request = format!(
        "GET /{path} HTTP/1.1\r\nHost: {HOST}:{port}\r\nAccept: application/json\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes())?;
    let mut reader = BufReader::new(stream);
    let status_line = read_line(&mut reader)?;
    let mut parts = status_line.split_whitespace();
    if !matches!(parts.next(), Some("HTTP/1.0") | Some("HTTP/1.1")) {
        return Err(err("本地服务返回了无效的 HTTP 状态行"));
    }
    let status = parts
        .next()
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| err("本地服务返回了无效的 HTTP 状态码"))?;
    let mut header_bytes = status_line.len();
    let mut chunked = false;
    let mut content_length: Option<usize> = None;
    loop {
        let line = read_line(&mut reader)?;
        count_headers(&mut header_bytes, line.len())?;
        if line == "\r\n" {
            break;
        }
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| err("HTTP header is malformed"))?;
        match key.to_ascii_lowercase().as_str() {
            "transfer-encoding" => {
                if chunked || !value.trim().eq_ignore_ascii_case("chunked") {
                    return Err(err("Unsupported HTTP transfer encoding"));
                }
                chunked = true;
            }
            "content-length" => {
                let length = value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| err("Invalid HTTP content length"))?;
                if content_length.is_some_and(|previous| previous != length) {
                    return Err(err("Conflicting HTTP content lengths"));
                }
                content_length = Some(length);
            }
            _ => {}
        }
    }
    if status != 200 {
        return Err(Error(format!("HTTP {status}")));
    }
    if chunked && content_length.is_some() {
        return Err(err("Ambiguous HTTP response framing"));
    }
    if content_length.is_some_and(|length| length > MAX_BODY) {
        return Err(err("Response too large"));
    }
    let mut body = Vec::new();
    if chunked {
        loop {
            let line = read_line(&mut reader)?;
            let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or_default(), 16)
                .map_err(|_| err("chunked 响应长度无效"))?;
            if size == 0 {
                loop {
                    let trailer = read_line(&mut reader)?;
                    count_headers(&mut header_bytes, trailer.len())?;
                    if trailer == "\r\n" {
                        break;
                    }
                }
                break;
            }
            if size > MAX_BODY - body.len() {
                return Err(err("Response too large"));
            }
            let start = body.len();
            body.resize(start + size, 0);
            reader.read_exact(&mut body[start..])?;
            let mut ending = [0; 2];
            reader.read_exact(&mut ending)?;
            if ending != *b"\r\n" {
                return Err(err("Invalid HTTP chunk terminator"));
            }
        }
    } else if let Some(length) = content_length {
        body.resize(length, 0);
        reader.read_exact(&mut body)?;
    } else {
        // Read no more than one byte beyond the limit, even without framing.
        (&mut reader)
            .take((MAX_BODY + 1) as u64)
            .read_to_end(&mut body)?;
        if body.len() > MAX_BODY {
            return Err(err("Response too large"));
        }
    }
    reader.get_ref().budget.remaining()?;
    Ok(serde_json::from_slice(&body)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serve(response: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind((HOST, 0)).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut request = [0; 4096];
            let _ = socket.read(&mut request);
            let _ = socket.write_all(&response);
        });
        (url, thread)
    }

    fn probe(response: impl Into<Vec<u8>>) -> Result<Value> {
        let (url, server) = serve(response.into());
        let result = local_json_within(&url, Duration::from_secs(2), &AtomicBool::new(false));
        server.join().unwrap();
        result
    }

    #[test]
    fn accepts_framed_chunked_and_eof_json() {
        for response in [
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}".as_slice(),
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2;ext=yes\r\n{}\r\n0\r\nX-End: yes\r\n\r\n",
            b"HTTP/1.0 200 OK\r\n\r\n{}",
        ] {
            assert!(probe(response).unwrap().is_object());
        }
    }

    #[test]
    fn rejects_oversized_unframed_body_during_read() {
        let mut response = b"HTTP/1.0 200 OK\r\n\r\n".to_vec();
        response.resize(response.len() + MAX_BODY + 1000, b' ');
        assert!(probe(response)
            .unwrap_err()
            .to_string()
            .contains("too large"));
    }

    #[test]
    fn rejects_huge_chunk_without_overflow_or_allocation() {
        let response = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n{:x}\r\n",
            usize::MAX
        );
        assert!(probe(response.into_bytes())
            .unwrap_err()
            .to_string()
            .contains("too large"));
    }

    #[test]
    fn rejects_long_lines_and_total_headers() {
        let mut response = b"HTTP/1.1 200 OK\r\nX: ".to_vec();
        response.resize(response.len() + MAX_LINE, b'a');
        response.extend_from_slice(b"\r\n\r\n{}");
        assert!(probe(response)
            .unwrap_err()
            .to_string()
            .contains("line too large"));
        let mut response = String::from("HTTP/1.1 200 OK\r\n");
        for _ in 0..10 {
            response.push_str(&format!("X: {}\r\n", "a".repeat(4000)));
        }
        response.push_str("\r\n{}");
        assert!(probe(response.into_bytes())
            .unwrap_err()
            .to_string()
            .contains("headers too large"));
    }

    #[test]
    fn rejects_bad_framing_and_truncation() {
        for response in [
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\n{}",
            "HTTP/1.1 200 OK\r\nContent-Length: nope\r\n\r\n{}",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 2\r\n\r\n{}",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}xx0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n{}",
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n",
        ] {
            assert!(probe(response.as_bytes()).is_err());
        }
    }

    #[test]
    fn deadline_applies_to_a_dripping_response() {
        let listener = TcpListener::bind((HOST, 0)).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let _ = socket.read(&mut request);
            for part in ["HTTP/1.1 200 OK\r\n", "X: a\r\n", "X: b\r\n", "\r\n", "{}"] {
                std::thread::sleep(Duration::from_millis(60));
                if socket.write_all(part.as_bytes()).is_err() {
                    break;
                }
            }
        });
        let start = Instant::now();
        let result = local_json_within(&url, Duration::from_millis(140), &AtomicBool::new(false));
        let elapsed = start.elapsed();
        assert!(result.is_err());
        assert!(elapsed < Duration::from_millis(800), "elapsed={elapsed:?}");
        server.join().unwrap();
    }

    #[test]
    fn cancel_interrupts_a_blocked_response() {
        let listener = TcpListener::bind((HOST, 0)).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let closed = std::sync::Arc::new(AtomicBool::new(false));
        let cancel = closed.clone();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let _ = socket.read(&mut request);
            cancel.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(400));
        });
        let start = Instant::now();
        let result = local_json_within(&url, Duration::from_secs(10), &closed);
        let elapsed = start.elapsed();
        assert!(result.unwrap_err().to_string().contains("正在退出"));
        assert!(elapsed < Duration::from_secs(1), "elapsed={elapsed:?}");
        server.join().unwrap();
    }

    #[test]
    fn only_loopback_and_safe_request_paths_are_accepted() {
        for url in [
            "http://example.com:80/",
            "http://127.0.0.2:80/",
            "http://127.0.0.1:80/a\r\nX: b",
        ] {
            assert!(local_json_within(url, READ_TIMEOUT, &AtomicBool::new(false)).is_err());
        }
        assert!(
            local_json_within("http://127.0.0.1:80/", READ_TIMEOUT, &AtomicBool::new(true))
                .is_err()
        );
        assert!(local_json_within(
            "http://127.0.0.1:80/",
            Duration::ZERO,
            &AtomicBool::new(false)
        )
        .is_err());
    }

    #[test]
    fn accepts_windows_absolute_paths() {
        for path in [
            r"C:\Users\example",
            "C:/Users/example",
            r"D:/",
            r"\\server\share\user",
            r"\\?\C:\Users\example",
        ] {
            assert!(is_windows_absolute(path));
        }
    }

    #[test]
    fn rejects_everything_else() {
        for path in ["C:", "/home/example", r"\Users\example", "", r"1:\Users"] {
            assert!(!is_windows_absolute(path));
        }
    }

    #[test]
    fn port_is_listening_sees_wildcard_ipv4_and_ipv6_listeners() {
        let v4_any = TcpListener::bind(("0.0.0.0", 0)).unwrap();
        let v4_port = v4_any.local_addr().unwrap().port();
        assert!(is_listening(v4_port), "0.0.0.0:{v4_port} must be visible");
        drop(v4_any);

        if let Ok(v6_loopback) = TcpListener::bind(("::1", 0)) {
            let v6_port = v6_loopback.local_addr().unwrap().port();
            assert!(is_listening(v6_port), "[::1]:{v6_port} must be visible");
        }
        if let Ok(v6_any) = TcpListener::bind(("::", 0)) {
            let v6_port = v6_any.local_addr().unwrap().port();
            assert!(is_listening(v6_port), "[::]:{v6_port} must be visible");
        }
    }
}
