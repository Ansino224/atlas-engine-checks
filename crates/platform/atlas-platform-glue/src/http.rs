//! One HTTPS `GET` through `WinHTTP`, the Windows HTTP client (beta-installer design section 7.3,
//! INS-8): the operating system's TLS and certificate checks and the person's proxy.
//!
//! - **HTTPS only.** Any other scheme, a name or password in the address, a backslash, a fragment
//!   or a character outside printable ASCII is refused in safe code before the call (ADR 0040
//!   decision 3); so is a header that holds a line break or any other control character.
//! - **Nothing is followed or added.** A redirect comes back as its status and its `Location`;
//!   `WinHTTP` sends no cookie and answers no request to sign in, so the only headers are the
//!   request's own, and they go to the host the address names and to no other.
//! - **Bounded.** The body has a size limit, each step (finding the host, connecting, sending,
//!   waiting for the server) a time limit, and the body as a whole the same time limit. A server
//!   that sends the head of its answer byte by byte is bounded only by the size `WinHTTP` gives a
//!   head, 64 KiB (L-platform-glue-06).
//!
//! No error and no `Debug` text holds an address or a header: they may carry a secret.

use std::time::Duration;

/// The longest address taken, in bytes: signed download addresses are about a thousand.
pub const MAX_URL: usize = 8192; // fixed: a bound for a hostile redirect
/// The longest header value taken, in bytes.
pub const MAX_HEADER: usize = 8192; // fixed: the header size common servers accept

/// The longest host name taken, in bytes.
const MAX_HOST: usize = 253; // fixed: the limit of a domain name

/// Why a request was refused or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpError {
    /// The address does not start with `https://`.
    NotHttps,
    /// The address is too long, names no plain host or port, or holds a character it may not.
    BadUrl,
    /// A header name is not plain letters, digits and `-`, or a value is too long or holds a
    /// control character or text outside ASCII.
    BadHeader,
    /// The answer, or its `Location`, is larger than the limit.
    TooLarge,
    /// The exchange took longer than its time limit.
    TimedOut,
    /// The system's error code.
    Os(u32),
    /// Not Windows: there is no `WinHTTP`.
    Unsupported,
}

/// One request. It has no `Debug`: a header may hold a secret.
#[derive(Clone, Copy)]
pub struct Request<'a> {
    /// The address, `https://` only.
    pub url: &'a str,
    /// The headers: name and value.
    pub headers: &'a [(&'a str, &'a str)],
    /// The first and the last byte asked for, counted from 0; without it, everything.
    pub range: Option<(u64, u64)>,
    /// The largest body taken, in bytes.
    pub limit: usize,
    /// The longest any step may take, and all of them up to the end of the body.
    pub time: Duration,
}

/// A part of a file, as a server names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentRange {
    /// The first byte, counted from 0.
    pub first: u64,
    /// The last byte.
    pub last: u64,
    /// The size of the whole file.
    pub total: u64,
}

/// What the server answered.
#[derive(Clone, PartialEq, Eq)]
pub struct Response {
    /// The status code.
    pub status: u32,
    /// The `Location` of a redirect, as the server sent it: hostile text, and it may hold a
    /// signature.
    pub location: Option<String>,
    /// What a `206` answer says it holds (`Content-Range`); `None` when it does not say so plainly.
    pub range: Option<ContentRange>,
    /// The body of a `200` answer, or of a `206` answer to a request with a range; empty for any
    /// other status.
    pub body: Vec<u8>,
}

/// An address, split and checked once.
struct Url<'a> {
    host: &'a str,
    port: u16,
    /// The path with its query, starting with `/`.
    object: String,
    /// TLS. Only the tests speak without it, with a server of this machine ([`get_loopback`]).
    secure: bool,
}

/// Splits `url`, which must be a plain `https://host[:port][/path][?query]`.
fn split(url: &str) -> Result<Url<'_>, HttpError> {
    let scheme = url.get(..8).unwrap_or_default();
    if !scheme.eq_ignore_ascii_case("https://") {
        return Err(HttpError::NotHttps);
    }
    let plain = |b: u8| b.is_ascii_graphic() && b != b'\\' && b != b'#';
    if url.len() > MAX_URL || !url.bytes().all(plain) {
        return Err(HttpError::BadUrl);
    }
    let rest = &url[8..];
    let (authority, object) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let (host, port) = match authority.split_once(':') {
        None => (authority, 443),
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => (
            host,
            port.parse()
                .ok()
                .filter(|&port| port != 0)
                .ok_or(HttpError::BadUrl)?,
        ),
        Some(_) => return Err(HttpError::BadUrl),
    };
    let label_ok = |label: &str| {
        !label.is_empty()
            && !label.starts_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    if host.len() > MAX_HOST || !host.split('.').all(label_ok) {
        return Err(HttpError::BadUrl);
    }
    let slash = if object.starts_with('/') { "" } else { "/" };
    Ok(Url {
        host,
        port,
        object: format!("{slash}{object}"),
        secure: true,
    })
}

/// The header lines of a request, checked, each with its line end.
fn header_lines(headers: &[(&str, &str)]) -> Result<String, HttpError> {
    let name_ok = |name: &str| {
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let value_ok = |value: &str| {
        value.len() <= MAX_HEADER && value.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
    };
    let mut lines = String::new();
    for (name, value) in headers {
        if !name_ok(name) || !value_ok(value) {
            return Err(HttpError::BadHeader);
        }
        for part in [name, ": ", value, "\r\n"] {
            lines.push_str(part);
        }
    }
    Ok(lines)
}

/// Asks for `request.url` and gives the answer, following no redirect.
///
/// # Errors
/// [`HttpError`].
pub fn get(request: &Request<'_>) -> Result<Response, HttpError> {
    let url = split(request.url)?;
    os::get(&url, &lines_of(request)?, request)
}

/// The header lines of `request`, with the one of its range.
fn lines_of(request: &Request<'_>) -> Result<String, HttpError> {
    let mut lines = header_lines(request.headers)?;
    if let Some((first, last)) = request.range {
        if last < first {
            return Err(HttpError::BadHeader);
        }
        lines.push_str(&header_lines(&[(
            "Range",
            &format!("bytes={first}-{last}"),
        )])?);
    }
    Ok(lines)
}

/// The part a `Content-Range` names: `bytes <first>-<last>/<size>` in plain digits, inside the
/// size; `None` for anything else.
fn content_range(text: &str) -> Option<ContentRange> {
    let (part, total) = text.strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = part.split_once('-')?;
    let number = |text: &str| {
        let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| text.parse::<u64>().ok()).flatten()
    };
    let (first, last, total) = (number(first)?, number(last)?, number(total)?);
    (first <= last && last < total).then_some(ContentRange { first, last, total })
}

/// [`get`] without TLS from the port `port` of this machine, whatever host the address names:
/// for the tests only, so a server of the test's own can see what is sent.
#[cfg(test)]
#[cfg(windows)]
pub(crate) fn get_loopback(port: u16, request: &Request<'_>) -> Result<Response, HttpError> {
    let url = Url {
        host: "127.0.0.1",
        port,
        secure: false,
        ..split(request.url)?
    };
    os::get(&url, &lines_of(request)?, request)
}

#[cfg(not(windows))]
mod os {
    use super::{HttpError, Request, Response, Url};

    pub(super) fn get(_: &Url<'_>, _: &str, _: &Request<'_>) -> Result<Response, HttpError> {
        Err(HttpError::Unsupported)
    }
}

#[cfg(windows)]
mod os {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::time::Instant;

    use super::{content_range, HttpError, Request, Response, Url, MAX_URL};

    /// What the request says it is; nothing about the person or the machine.
    const AGENT: &str = "atlas-engine"; // fixed: the API asks for a name
    /// The person's proxy settings, found by the system.
    const ACCESS_AUTOMATIC_PROXY: u32 = 4; // fixed: the Windows API value
    /// No proxy: the loopback server of a test.
    const ACCESS_NO_PROXY: u32 = 1; // fixed: the Windows API value
    /// The address is sent as it is: it is checked, and a signed one must not change.
    const FLAG_ESCAPE_DISABLE: u32 = 0x40; // fixed: the Windows API value
    /// TLS.
    const FLAG_SECURE: u32 = 0x0080_0000; // fixed: the Windows API value
    /// The option that turns features off.
    const OPTION_DISABLE_FEATURE: u32 = 63; // fixed: the Windows API value
    /// Cookies, redirects and answers to a request to sign in.
    const DISABLED: u32 = 0x1 | 0x2 | 0x4; // fixed: the Windows API values
    /// The option that names the TLS versions.
    const OPTION_SECURE_PROTOCOLS: u32 = 84; // fixed: the Windows API value
    /// TLS 1.2.
    const TLS_1_2: u32 = 0x800; // fixed: the Windows API value
    /// TLS 1.3, which an older Windows refuses to name.
    const TLS_1_3: u32 = 0x2000; // fixed: the Windows API value
    /// The status code, as a number.
    const QUERY_STATUS: u32 = 0x2000_0013; // fixed: the Windows API values 19 and the number flag
    /// The `Location` header.
    const QUERY_LOCATION: u32 = 33; // fixed: the Windows API value
    /// The `Content-Range` header.
    const QUERY_CONTENT_RANGE: u32 = 53; // fixed: the Windows API value
    /// The buffer is too small.
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122; // fixed: the Windows API value
    /// A time limit passed.
    const ERROR_TIMEOUT: u32 = 12_002; // fixed: the Windows API value
    /// The header is not there.
    const ERROR_HEADER_NOT_FOUND: u32 = 12_150; // fixed: the Windows API value
    /// The bytes read at a time.
    const CHUNK: usize = 16 * 1024; // fixed: the size of a TLS record

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access: u32,
            proxy: *const u16,
            bypass: *const u16,
            flags: u32,
        ) -> *mut c_void;
        fn WinHttpConnect(
            session: *mut c_void,
            server: *const u16,
            port: u16,
            reserved: u32,
        ) -> *mut c_void;
        fn WinHttpOpenRequest(
            connection: *mut c_void,
            verb: *const u16,
            object: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept: *const *const u16,
            flags: u32,
        ) -> *mut c_void;
        fn WinHttpSetOption(
            handle: *mut c_void,
            option: u32,
            value: *const c_void,
            size: u32,
        ) -> i32;
        fn WinHttpSetTimeouts(
            handle: *mut c_void,
            resolve: i32,
            connect: i32,
            send: i32,
            receive: i32,
        ) -> i32;
        fn WinHttpSendRequest(
            request: *mut c_void,
            headers: *const u16,
            headers_len: u32,
            body: *const c_void,
            body_len: u32,
            total_len: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: *mut c_void, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            request: *mut c_void,
            info: u32,
            name: *const u16,
            buffer: *mut c_void,
            size: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpQueryDataAvailable(request: *mut c_void, size: *mut u32) -> i32;
        fn WinHttpReadData(
            request: *mut c_void,
            buffer: *mut c_void,
            size: u32,
            read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(handle: *mut c_void) -> i32;
    }

    /// A `WinHTTP` handle, not null, closed once when dropped.
    struct Handle(*mut c_void);

    impl Handle {
        /// The handle a call gave, or the error it left.
        fn of(raw: *mut c_void) -> Result<Self, HttpError> {
            if raw.is_null() {
                Err(last_error())
            } else {
                Ok(Self(raw))
            }
        }
    }

    impl Drop for Handle {
        #[expect(unsafe_code, reason = "the winhttp call of this FFI shell (ADR 0040)")]
        fn drop(&mut self) {
            // SAFETY: `self.0` is a handle a WinHTTP call gave (checked not null in `Handle::of`),
            // owned by this value alone and closed only here. Test:
            // the_request_arrives_with_its_headers_only.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    /// The error the last call of this thread left.
    fn last_error() -> HttpError {
        match std::io::Error::last_os_error().raw_os_error() {
            Some(code) if code.cast_unsigned() == ERROR_TIMEOUT => HttpError::TimedOut,
            code => HttpError::Os(code.unwrap_or_default().cast_unsigned()),
        }
    }

    fn check(answer: i32) -> Result<(), HttpError> {
        if answer == 0 {
            Err(last_error())
        } else {
            Ok(())
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Sets an option whose value is one number.
    #[expect(unsafe_code, reason = "the winhttp call of this FFI shell (ADR 0040)")]
    fn set_option(handle: &Handle, option: u32, value: u32) -> Result<(), HttpError> {
        // SAFETY: `handle.0` is open; `value` is a live `u32` read for its 4 bytes, the size both
        // options take. Tests: a_redirect_is_given_back_and_not_followed (the features),
        // a_server_without_tls_never_sees_a_header (the protocols).
        check(unsafe { WinHttpSetOption(handle.0, option, (&raw const value).cast(), 4) })
    }

    /// Opens the session, the connection and the request, in the order they must be closed
    /// backwards: the caller keeps the three alive.
    #[expect(unsafe_code, reason = "the winhttp calls of this FFI shell (ADR 0040)")]
    fn open(url: &Url<'_>, time: i32) -> Result<(Handle, Handle, Handle), HttpError> {
        let access = if url.secure {
            ACCESS_AUTOMATIC_PROXY
        } else {
            ACCESS_NO_PROXY
        };
        let agent = wide(AGENT);
        // SAFETY: `agent` is a NUL-terminated wide string alive for the call; the proxy names are
        // null, as both access types need. Test: the_request_arrives_with_its_headers_only.
        let session =
            Handle::of(unsafe { WinHttpOpen(agent.as_ptr(), access, null(), null(), 0) })?;
        // SAFETY: `session.0` is an open session; the four limits are plain numbers. Test:
        // a_server_that_never_answers_is_given_up.
        check(unsafe { WinHttpSetTimeouts(session.0, time, time, time, time) })?;
        if url.secure {
            set_option(&session, OPTION_SECURE_PROTOCOLS, TLS_1_2 | TLS_1_3)
                .or_else(|_| set_option(&session, OPTION_SECURE_PROTOCOLS, TLS_1_2))?;
        }
        let host = wide(url.host);
        // SAFETY: `session.0` is an open session; `host` is a NUL-terminated wide string alive
        // for the call; the reserved argument is 0. Test: the_request_arrives_with_its_headers_only.
        let connection =
            Handle::of(unsafe { WinHttpConnect(session.0, host.as_ptr(), url.port, 0) })?;
        let (verb, object) = (wide("GET"), wide(&url.object));
        let flags = FLAG_ESCAPE_DISABLE | if url.secure { FLAG_SECURE } else { 0 };
        // SAFETY: `connection.0` is an open connection; `verb` and `object` are NUL-terminated
        // wide strings alive for the call; the version, the referrer and the accepted types are
        // optional and null. Test: the_request_arrives_with_its_headers_only.
        let request = Handle::of(unsafe {
            WinHttpOpenRequest(
                connection.0,
                verb.as_ptr(),
                object.as_ptr(),
                null(),
                null(),
                null(),
                flags,
            )
        })?;
        set_option(&request, OPTION_DISABLE_FEATURE, DISABLED)?;
        Ok((session, connection, request))
    }

    /// The status code of an answer received.
    #[expect(unsafe_code, reason = "the winhttp call of this FFI shell (ADR 0040)")]
    fn status(request: &Handle) -> Result<u32, HttpError> {
        let (mut status, mut size) = (0u32, 4u32);
        // SAFETY: `request.0` is a request whose answer was received; with the number flag the
        // function writes a `u32` into `status`, whose 4 bytes `size` names; the name and the
        // index are optional and null. Test: a_redirect_is_given_back_and_not_followed.
        check(unsafe {
            WinHttpQueryHeaders(
                request.0,
                QUERY_STATUS,
                null(),
                (&raw mut status).cast(),
                &raw mut size,
                null_mut(),
            )
        })?;
        Ok(status)
    }

    /// The header `query` of an answer received.
    #[expect(unsafe_code, reason = "the winhttp call of this FFI shell (ADR 0040)")]
    fn header(request: &Handle, query: u32) -> Result<Option<String>, HttpError> {
        let mut buffer = vec![0u16; MAX_URL + 1];
        let mut size = (buffer.len() * 2) as u32;
        // SAFETY: `request.0` is a request whose answer was received; `buffer` is valid for
        // `size` bytes, at most which the function writes; the name and the index are optional
        // and null. Tests: a_redirect_is_given_back_and_not_followed,
        // a_location_over_the_limit_is_refused, a_part_comes_back_only_when_it_was_asked_for.
        let found = unsafe {
            WinHttpQueryHeaders(
                request.0,
                query,
                null(),
                buffer.as_mut_ptr().cast(),
                &raw mut size,
                null_mut(),
            )
        };
        match check(found) {
            Ok(()) => {
                let units = buffer.iter().copied().take_while(|&unit| unit != 0);
                let text: Vec<u16> = units.collect();
                Ok(Some(String::from_utf16_lossy(&text)))
            }
            Err(HttpError::Os(ERROR_HEADER_NOT_FOUND)) => Ok(None),
            Err(HttpError::Os(ERROR_INSUFFICIENT_BUFFER)) => Err(HttpError::TooLarge),
            Err(error) => Err(error),
        }
    }

    /// The body, up to `limit` bytes and `end`.
    #[expect(unsafe_code, reason = "the winhttp call of this FFI shell (ADR 0040)")]
    fn body(request: &Handle, limit: usize, end: Instant) -> Result<Vec<u8>, HttpError> {
        let mut body = Vec::new();
        let mut chunk = vec![0u8; CHUNK];
        loop {
            if Instant::now() >= end {
                return Err(HttpError::TimedOut);
            }
            let mut ready = 0u32;
            // SAFETY: `request.0` is a request whose answer was received; the count lands in the
            // local `ready`. Test: a_server_that_drips_is_given_up.
            check(unsafe { WinHttpQueryDataAvailable(request.0, &raw mut ready) })?;
            // A read waits until its whole size came, so it asks only for what is there: the time
            // limit is then looked at after each piece, however small.
            let size = chunk.len().min(ready as usize) as u32;
            if size == 0 {
                return Ok(body);
            }
            let mut read = 0u32;
            // SAFETY: `request.0` is a request whose answer was received; `chunk` is valid for
            // `size` bytes (at most its length), at most which the function writes, and the count lands in `read`.
            // Tests: an_answer_over_the_limit_is_refused, a_server_that_drips_is_given_up.
            check(unsafe {
                WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), size, &raw mut read)
            })?;
            let got = chunk.get(..read as usize).unwrap_or_default();
            if got.is_empty() {
                return Ok(body);
            }
            if got.len() > limit - body.len() {
                return Err(HttpError::TooLarge);
            }
            body.extend_from_slice(got);
        }
    }

    #[expect(unsafe_code, reason = "the winhttp calls of this FFI shell (ADR 0040)")]
    pub(super) fn get(
        url: &Url<'_>,
        headers: &str,
        asked: &Request<'_>,
    ) -> Result<Response, HttpError> {
        let end = Instant::now() + asked.time;
        // 0 would mean no limit at all.
        let time = i32::try_from(asked.time.as_millis())
            .unwrap_or(i32::MAX)
            .max(1);
        let (_session, _connection, request) = open(url, time)?;
        let headers: Vec<u16> = headers.encode_utf16().collect();
        let text = if headers.is_empty() {
            null()
        } else {
            headers.as_ptr()
        };
        // SAFETY: `request.0` is an open request; `headers` holds exactly the units its length
        // names (or is null with length 0) and is copied by the call; there is no body and no
        // context. Tests: the_request_arrives_with_its_headers_only,
        // a_server_without_tls_never_sees_a_header.
        check(unsafe {
            WinHttpSendRequest(request.0, text, headers.len() as u32, null(), 0, 0, 0)
        })?;
        // SAFETY: `request.0` is a request that was sent; the reserved argument is null. Test:
        // a_server_that_never_answers_is_given_up.
        check(unsafe { WinHttpReceiveResponse(request.0, null_mut()) })?;
        let status = status(&request)?;
        let range = match status {
            206 => header(&request, QUERY_CONTENT_RANGE)?,
            _ => None,
        };
        Ok(Response {
            status,
            location: header(&request, QUERY_LOCATION)?,
            range: range.as_deref().and_then(content_range),
            body: if status == 200 || (status == 206 && asked.range.is_some()) {
                body(&request, asked.limit, end)?
            } else {
                Vec::new()
            },
        })
    }
}
