//! Chooses the output and the microphone that Windows uses.

use std::ffi::c_void;
use std::{io, thread};

use windows::Win32::Media::Audio::{ERole, IMMEndpoint, eCommunications, eConsole, eMultimedia};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{
    GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, Result, interface,
};

use crate::wasapi::{Com, Enumerator};

const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// What the sound settings of Windows use. There is no documented way, but this one has
/// been the same since Windows 7 and other volume programs rely on it, too. Only the
/// position of the last function matters.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn unused_0(&self, unused: *const c_void) -> HRESULT;
    unsafe fn unused_1(&self, unused: *const c_void) -> HRESULT;
    unsafe fn unused_2(&self, unused: *const c_void) -> HRESULT;
    unsafe fn unused_3(&self, unused: *const c_void) -> HRESULT;
    unsafe fn unused_4(&self, unused: *const c_void) -> HRESULT;
    unsafe fn unused_5(&self, unused: *const c_void) -> HRESULT;
    unsafe fn unused_6(&self, unused: *const c_void) -> HRESULT;
    unsafe fn unused_7(&self, unused: *const c_void) -> HRESULT;
    unsafe fn unused_8(&self, unused: *const c_void) -> HRESULT;
    unsafe fn unused_9(&self, unused: *const c_void) -> HRESULT;
    unsafe fn set_default_endpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
}

/// Makes the device with this [`id`](crate::Device::id) the default one of its kind.
pub fn set_default_device(id: &str) -> io::Result<()> {
    // The calling thread may have its own idea of COM.
    thread::scope(|scope| scope.spawn(|| choose(id)).join())
        .map_err(|_| io::Error::other("the thread has panicked"))?
        .map_err(Into::into)
}

fn choose(id: &str) -> Result<()> {
    let com = Com::init()?;
    let enumerator = Enumerator::new(&com)?;
    // SAFETY: plain call.
    let kind = unsafe {
        enumerator
            .device(id)?
            .cast::<IMMEndpoint>()?
            .GetDataFlow()?
    };
    // Whoever has chosen another device for calls keeps it.
    let is_shared =
        enumerator.default(kind, eCommunications)? == enumerator.default(kind, eConsole)?;
    let id = HSTRING::from(id);
    // SAFETY: COM is initialised, the interface belongs to the class, and the id is valid
    // during the calls.
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)?;
        let set = |role| policy.set_default_endpoint(PCWSTR(id.as_ptr()), role).ok();
        set(eConsole)?;
        set(eMultimedia)?;
        if is_shared {
            set(eCommunications)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows::Win32::Media::Audio::{eCapture, eRender};

    use super::*;

    /// Chooses what is chosen already, so nothing changes.
    #[test]
    #[ignore = "needs an output and a microphone"]
    fn the_default_device_can_be_chosen() {
        let com = Com::init().unwrap();
        let enumerator = Enumerator::new(&com).unwrap();
        let roles = [eConsole, eMultimedia, eCommunications];
        let defaults = || {
            [eRender, eCapture]
                .map(|kind| roles.map(|role| enumerator.default(kind, role).unwrap()))
        };
        let before = defaults();
        for of_kind in &before {
            set_default_device(of_kind[0].as_ref().unwrap()).unwrap();
            assert_eq!(defaults(), before);
        }
        assert!(set_default_device("{0.0.0.00000000}.{no-device}").is_err());
        assert_eq!(defaults(), before);
    }
}
