use std::ffi::c_void;

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::{Result, ShellError, Win32Context};

const HTTPS_PORT: u16 = 443;
const TIMEOUT_MS: i32 = 20_000;
const CHUNK: usize = 64 * 1024;

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void, call: &'static str) -> Result<Self> {
        if handle.is_null() {
            return Err(ShellError::Win32 {
                call,
                source: windows::core::Error::from_thread(),
            });
        }
        Ok(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Downloads `https://host/path` through the system's proxy and certificate settings. Answers
/// longer than `limit` bytes are refused.
pub(crate) fn get(host: &str, path: &str, limit: usize) -> Result<Vec<u8>> {
    let agent = HSTRING::from(concat!("Glint/", env!("CARGO_PKG_VERSION")));
    // SAFETY: every handle is live for the calls that use it and closed in reverse order.
    unsafe {
        let session = Handle::new(
            WinHttpOpen(
                &agent,
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ),
            "WinHttpOpen",
        )?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS)
            .context("WinHttpSetTimeouts")?;
        let connection = Handle::new(
            WinHttpConnect(session.0, &HSTRING::from(host), HTTPS_PORT, 0),
            "WinHttpConnect",
        )?;
        let request = Handle::new(
            WinHttpOpenRequest(
                connection.0,
                w!("GET"),
                &HSTRING::from(path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ),
            "WinHttpOpenRequest",
        )?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).context("WinHttpSendRequest")?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .context("WinHttpReceiveResponse")?;
        let status = status(&request)?;
        if status != 200 {
            return Err(ShellError::HttpStatus(status));
        }
        read_body(&request, limit)
    }
}

fn status(request: &Handle) -> Result<u32> {
    let mut status = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the numeric form of the header fits the four bytes given.
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &raw mut size,
            std::ptr::null_mut(),
        )
    }
    .context("WinHttpQueryHeaders")?;
    Ok(status)
}

fn read_body(request: &Handle, limit: usize) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    let mut chunk = vec![0u8; CHUNK];
    loop {
        let mut read = 0;
        // SAFETY: `chunk` has room for `CHUNK` bytes.
        unsafe {
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                CHUNK as u32,
                &raw mut read,
            )
        }
        .context("WinHttpReadData")?;
        if read == 0 {
            return Ok(body);
        }
        body.extend_from_slice(&chunk[..read as usize]);
        if body.len() > limit {
            return Err(ShellError::BadRelease("the download is too large"));
        }
    }
}
