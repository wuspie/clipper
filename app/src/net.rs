//! Downloading and checking what was downloaded, with what Windows has for both.
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::*;

use crate::detect::wide;

/// Closes itself.
struct Handle(*mut core::ffi::c_void);

impl Handle {
    fn new(raw: *mut core::ffi::c_void) -> Result<Handle, String> {
        if raw.is_null() { Err(last_error()) } else { Ok(Handle(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn last_error() -> String {
    format!("WinHTTP {}", unsafe { GetLastError() })
}

/// Whether the connection is encrypted, the server, the port and the path.
fn parts(url: &str) -> Option<(bool, &str, u16, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let secure = match scheme {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let (server, path) = rest.split_at(rest.find('/')?);
    let (host, port) = match server.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (server, if secure { 443 } else { 80 }),
    };
    Some((secure, host, port, path))
}

/// The body of the answer, which may take `limit` bytes at most. Tells how many there are so far.
/// Goes through the proxy of Windows and follows to where the server sends it.
pub fn get(url: &str, limit: usize, mut progress: impl FnMut(usize)) -> Result<Vec<u8>, String> {
    let (secure, host, port, path) = parts(url).ok_or("URL")?;
    let done = |ok: i32| if ok == 0 { Err(last_error()) } else { Ok(()) };
    unsafe {
        let agent = wide("Clipper");
        let session = Handle::new(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        done(WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 30_000))?;
        let connection = Handle::new(WinHttpConnect(session.0, wide(host).as_ptr(), port, 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let request = Handle::new(WinHttpOpenRequest(connection.0, wide("GET").as_ptr(), wide(path).as_ptr(), null(), null(), null(), flags))?;
        done(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        done(WinHttpReceiveResponse(request.0, null_mut()))?;
        let (mut status, mut size) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        done(WinHttpQueryHeaders(request.0, what, null(), (&raw mut status).cast(), &mut size, null_mut()))?;
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        let mut body = Vec::new();
        let mut part = vec![0u8; 64 << 10];
        loop {
            let mut read = 0;
            done(WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut read))?;
            if read == 0 {
                return Ok(body);
            }
            body.extend_from_slice(&part[..read as usize]);
            if body.len() > limit {
                return Err(format!("> {limit} B"));
            }
            progress(body.len());
        }
    }
}

pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    let mut hash = [0; 32];
    let size = u32::try_from(data.len()).ok()?;
    (unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, null(), 0, data.as_ptr(), size, hash.as_mut_ptr(), 32) } == 0).then_some(hash)
}

/// Whether `signature` was made of `data` by the owner of `key`: ECDSA on the curve P-256 over
/// SHA-256. The key is as Windows exports it (`BCRYPT_ECCPUBLIC_BLOB`), the signature two numbers.
pub fn signed(data: &[u8], signature: &[u8], key: &[u8]) -> bool {
    let Some(hash) = sha256(data) else { return false };
    if signature.len() != 64 || key.len() != 72 {
        return false;
    }
    unsafe {
        let mut handle = null_mut();
        if BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, null_mut(), BCRYPT_ECCPUBLIC_BLOB, &mut handle, key.as_ptr(), key.len() as u32, 0) != 0 {
            return false;
        }
        let good = BCryptVerifySignature(handle, null(), hash.as_ptr(), 32, signature.as_ptr(), 64, 0) == 0;
        BCryptDestroyKey(handle);
        good
    }
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = text.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    digits.len().is_multiple_of(2).then(|| digits.chunks(2).map(|d| d[0] << 4 | d[1]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn addresses_are_split() {
        assert_eq!(parts("https://github.com/a/b?c"), Some((true, "github.com", 443, "/a/b?c")));
        assert_eq!(parts("http://127.0.0.1:81/a"), Some((false, "127.0.0.1", 81, "/a")));
        assert_eq!((parts("ftp://a/b"), parts("github.com/a")), (None, None));
    }

    #[test]
    fn hexadecimal_is_read() {
        assert_eq!(unhex("00ffA1"), Some(vec![0, 255, 161]));
        assert_eq!((unhex("0"), unhex("zz"), unhex("я0")), (None, None, None));
    }

    /// A server of one answer after another.
    fn serve(answers: Vec<&'static str>) -> String {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = server.accept().unwrap();
                let _ = stream.read(&mut [0; 4096]);
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        url
    }

    #[test]
    fn files_are_downloaded() {
        let good = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello";
        let url = serve(vec![good, good, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"]);
        let mut seen = 0;
        assert_eq!(get(&url, 5, |n| seen = n), Ok(b"hello".to_vec()));
        assert_eq!(seen, 5);
        assert!(get(&url, 4, |_| {}).is_err());
        assert_eq!(get(&url, 5, |_| {}), Err("HTTP 404".to_owned()));
    }
}
