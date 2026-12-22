//! Web requests through WinHTTP, which brings Windows' own TLS and proxy settings.

use super::wide;
use crate::run::Res;
use std::ffi::c_void;
use windows::{
    Win32::Networking::WinHttp::*,
    core::{PCWSTR, PWSTR},
};

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Res<Self> {
        if raw.is_null() {
            Err(last_error())
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn last_error() -> String {
    let code = unsafe { windows::Win32::Foundation::GetLastError() }.0;
    match code {
        12002 => "The server did not answer in time".to_owned(),
        12005 | 12006 => {
            "This is not a web address. It has to start with http:// or https://".to_owned()
        }
        12007 => "There is no server with this address (or no internet connection)".to_owned(),
        12029 | 12030 => "Could not connect to the server".to_owned(),
        12175 => "The secure connection to the server failed".to_owned(),
        _ => format!("The web request failed (error {code})"),
    }
}

/// Largest reply kept in a variable.
const MAX_REPLY: usize = 16 << 20;

pub fn request(method: &str, url: &str, body: &str) -> Res<(u16, String)> {
    let url = wide(url);
    let mut parts = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        dwSchemeLength: u32::MAX,
        dwHostNameLength: u32::MAX,
        dwUrlPathLength: u32::MAX,
        dwExtraInfoLength: u32::MAX,
        ..Default::default()
    };
    unsafe {
        WinHttpCrackUrl(&url[..url.len() - 1], 0, &mut parts).map_err(|_| last_error())?;
        let copy = |p: PWSTR, len: u32| -> Vec<u16> {
            if p.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(p.0, len as usize).to_vec()
            }
        };
        let mut host = copy(parts.lpszHostName, parts.dwHostNameLength);
        host.push(0);
        // Path and query lie next to each other in the address.
        let mut path = copy(
            parts.lpszUrlPath,
            parts.dwUrlPathLength + parts.dwExtraInfoLength,
        );
        path.push(0);
        let method = wide(&method.to_uppercase());
        let agent = wide("RustyClicker/2");

        let session = Handle::new(WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            None,
            None,
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 20_000, 30_000).map_err(|_| last_error())?;
        let connection = Handle::new(WinHttpConnect(
            session.0,
            PCWSTR(host.as_ptr()),
            parts.nPort,
            0,
        ))?;
        let secure = if parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            PCWSTR(method.as_ptr()),
            PCWSTR(path.as_ptr()),
            None,
            None,
            std::ptr::null(),
            secure,
        ))?;
        let looks_like_json = body.trim_start().starts_with(['{', '[']);
        let headers = wide(match (body.is_empty(), looks_like_json) {
            (true, _) => "",
            (_, true) => "Content-Type: application/json; charset=utf-8",
            _ => "Content-Type: text/plain; charset=utf-8",
        });
        let headers = &headers[..headers.len() - 1];
        WinHttpSendRequest(
            request.0,
            (!headers.is_empty()).then_some(headers),
            (!body.is_empty()).then_some(body.as_ptr().cast()),
            body.len() as u32,
            body.len() as u32,
            0,
        )
        .map_err(|_| last_error())?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| last_error())?;

        let mut status = 0u32;
        let mut size = 4u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            None,
            Some((&raw mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(|_| last_error())?;

        let mut reply = Vec::new();
        let mut chunk = vec![0u8; 32 * 1024];
        loop {
            let mut read = 0;
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
            )
            .map_err(|_| last_error())?;
            if read == 0 || reply.len() > MAX_REPLY {
                break;
            }
            reply.extend_from_slice(&chunk[..read as usize]);
        }
        Ok((status as u16, String::from_utf8_lossy(&reply).into_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn talks_to_a_local_server() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut seen = Vec::new();
            let mut buffer = [0; 4096];
            while !String::from_utf8_lossy(&seen).ends_with("{\"a\":1}") {
                let n = stream.read(&mut buffer).unwrap();
                seen.extend_from_slice(&buffer[..n]);
            }
            stream
                .write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 5\r\nConnection: close\r\n\r\nh\xc3\xa9y!")
                .unwrap();
            String::from_utf8(seen).unwrap()
        });
        let (status, reply) = request(
            "post",
            &format!("http://127.0.0.1:{port}/api?x=1"),
            "{\"a\":1}",
        )
        .unwrap();
        let seen = thread.join().unwrap();
        assert_eq!((status, reply.as_str()), (201, "héy!"));
        assert!(seen.starts_with("POST /api?x=1 HTTP/1.1\r\n"), "{seen}");
        assert!(seen.contains("application/json"));
        assert!(
            request("GET", "not a url", "")
                .unwrap_err()
                .contains("http://")
        );
    }
}
