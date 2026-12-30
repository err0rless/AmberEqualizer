//! The effects that Windows applies to a device, from the registry.

use winreg::RegKey;
use winreg::enums::HKEY_LOCAL_MACHINE;

use crate::Device;

fn open(device: &Device, capture: bool) -> Option<RegKey> {
    let flow = if capture { "Capture" } else { "Render" };
    let guid = device.guid();
    let path = format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\{flow}\{guid}\FxProperties"
    );
    RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(path).ok()
}

/// Whether Equalizer APO processes this device.
pub(crate) fn has_apo(device: &Device, capture: bool) -> bool {
    // Class ids of the pre-mix and post-mix effects.
    const CLASS_IDS: [&str; 2] = [
        "{EACD2258-FCAC-4FF4-B36D-419E924A6D79}",
        "{EC1CC9CE-FAED-4822-828A-82A81A6F018F}",
    ];
    let Some(effects) = open(device, capture) else {
        return false;
    };
    effects.enum_values().flatten().any(|(_, value)| {
        let text = value.to_string().to_ascii_uppercase();
        CLASS_IDS.iter().any(|id| text.contains(id))
    })
}

/// `PKEY_AudioEndpoint_Disable_SysFx`
pub(crate) fn are_effects_off(device: &Device, capture: bool) -> bool {
    const NAME: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";
    open(device, capture)
        .is_some_and(|effects| effects.get_value::<u32, _>(NAME).is_ok_and(|v| v == 1))
}

/// "Loudness Equalization". The value is a serialized boolean, true is all ones.
pub(crate) fn is_evened_out(device: &Device, capture: bool) -> bool {
    const NAME: &str = "{fc52a749-4be9-4510-896e-966ba6525980},3";
    let value = open(device, capture).and_then(|effects| effects.get_raw_value(NAME).ok());
    value.is_some_and(|v| v.bytes.get(8..10) == Some(&[0xff, 0xff]))
}
