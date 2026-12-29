//! The named shared memory and the event that wakes the app.

use std::ops::Deref;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForSingleObject,
};
use windows::core::{HSTRING, Result, w};

use crate::protocol::Section;

/// The version is part of the name, so mismatched versions never meet.
const NAME: &str = "rust-eq-mic-1";

/// Milliseconds since the system started, the same in every process.
pub fn now() -> u64 {
    // SAFETY: no preconditions.
    unsafe { GetTickCount64() }
}

pub struct Memory {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    mapping: HANDLE,
    event: HANDLE,
}

// SAFETY: `Section` consists of atomics and the handles are only used through
// thread safe system calls.
unsafe impl Send for Memory {}
unsafe impl Sync for Memory {}

fn names(scope: &str) -> [HSTRING; 2] {
    ["", "-event"].map(|suffix| format!("{scope}\\{NAME}{suffix}").into())
}

impl Memory {
    /// Creates the section. Used by the plugin, as only services may create
    /// objects that are visible in every session (`scope` "Global").
    pub fn create(scope: &str) -> Result<Self> {
        let [memory, event] = names(scope);
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: all pointers outlive the calls, the descriptor is freed once.
        unsafe {
            // Full access for the system, services and the creator; signed-in
            // users may read, write and wait.
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:(A;;GA;;;SY)(A;;GA;;;LS)(A;;GA;;;OW)(A;;GRGWGX;;;IU)"),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let mapping = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                Some(&attributes),
                PAGE_READWRITE,
                0,
                size_of::<Section>() as u32,
                &memory,
            );
            let event = CreateEventW(Some(&attributes), false, false, &event);
            LocalFree(Some(HLOCAL(descriptor.0)));
            Self::map(mapping, event)
        }
    }

    /// Opens the section if the plugin is running.
    pub fn open(scope: &str) -> Result<Self> {
        let [memory, event] = names(scope);
        let access = FILE_MAP_READ.0 | FILE_MAP_WRITE.0;
        // SAFETY: the names outlive the calls.
        unsafe {
            Self::map(
                OpenFileMappingW(access, false, &memory),
                OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &event),
            )
        }
    }

    /// # Safety
    /// The mapping must have the size of a `Section`.
    unsafe fn map(mapping: Result<HANDLE>, event: Result<HANDLE>) -> Result<Self> {
        // Owns the handles from here on, whatever fails.
        let mut this = Self {
            view: MEMORY_MAPPED_VIEW_ADDRESS::default(),
            mapping: *mapping.as_ref().unwrap_or(&HANDLE::default()),
            event: *event.as_ref().unwrap_or(&HANDLE::default()),
        };
        mapping?;
        event?;
        // SAFETY: guaranteed by the caller. New sections are zeroed.
        this.view = unsafe {
            MapViewOfFile(
                this.mapping,
                FILE_MAP_READ | FILE_MAP_WRITE,
                0,
                0,
                size_of::<Section>(),
            )
        };
        if this.view.Value.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        Ok(this)
    }

    pub fn wake(&self) {
        // SAFETY: the event is open.
        let _ = unsafe { SetEvent(self.event) };
    }

    pub fn wait(&self, milliseconds: u32) {
        // SAFETY: the event is open.
        unsafe { WaitForSingleObject(self.event, milliseconds) };
    }
}

impl Deref for Memory {
    type Target = Section;

    fn deref(&self) -> &Section {
        // SAFETY: the view has the right size, stays mapped as long as `self`
        // and is only ever accessed through atomics.
        unsafe { &*self.view.Value.cast::<Section>() }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: we own the view and the handles; empty ones are skipped.
        unsafe {
            if !self.view.Value.is_null() {
                let _ = UnmapViewOfFile(self.view);
            }
            for handle in [self.mapping, self.event] {
                if !handle.is_invalid() {
                    let _ = CloseHandle(handle);
                }
            }
        }
    }
}
