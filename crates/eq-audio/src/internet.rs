//! Gets files from the internet.

use std::{io, ptr};

use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::core::{HSTRING, PCWSTR, w};

/// A handle of WinHTTP.
struct Internet(*mut core::ffi::c_void);

impl Internet {
    fn new(handle: *mut core::ffi::c_void) -> io::Result<Self> {
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Internet {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Gets a file over an encrypted connection, but not much more than `most` bytes of it.
/// `go_on` hears how much there is after each part. The server only learns the name of
/// the app.
pub fn get(
    server: &str,
    path: &str,
    most: usize,
    mut go_on: impl FnMut(usize) -> bool,
) -> io::Result<Vec<u8>> {
    const TIMEOUT_MS: i32 = 20_000;
    const OK: u32 = 200;
    let (server, path) = (HSTRING::from(server), HSTRING::from(path));
    // SAFETY: the strings outlive the calls, the handles are closed after their last use in
    // the order that WinHTTP asks for, and the buffers are as long as stated.
    unsafe {
        let session = Internet::new(WinHttpOpen(
            w!("AmberEQ"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS)?;
        let server = Internet::new(WinHttpConnect(
            session.0,
            &server,
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ))?;
        // It follows redirections to mirrors, but never to an unencrypted one.
        let request = Internet::new(WinHttpOpenRequest(
            server.0,
            w!("GET"),
            &path,
            PCWSTR::null(),
            PCWSTR::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, ptr::null_mut())?;
        let mut status = 0u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut (size_of::<u32>() as u32),
            ptr::null_mut(),
        )?;
        if status != OK {
            return Err(io::Error::other(format!("HTTP {status}")));
        }
        let mut content = Vec::new();
        let mut block = vec![0u8; 1 << 16];
        while content.len() < most {
            let mut read = 0;
            let buffer = block.as_mut_ptr().cast();
            WinHttpReadData(request.0, buffer, block.len() as u32, &mut read)?;
            if read == 0 {
                break;
            }
            content.extend_from_slice(&block[..read as usize]);
            if !go_on(content.len()) {
                break;
            }
        }
        Ok(content)
    }
}
