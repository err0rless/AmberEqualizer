//! What may keep the sound from changing, for the check in the app.

use winreg::RegKey;
use winreg::enums::HKEY_LOCAL_MACHINE;

use crate::programs::using_audio;
use crate::wasapi::Com;
use crate::{Device, Facts};

/// Looks at the current state of Windows. Takes a moment.
pub fn gather(outputs: &[Device], microphones: &[Device]) -> Result<Facts, String> {
    // The caller may have set up COM differently on its thread.
    let used = std::thread::scope(|scope| {
        scope
            .spawn(|| using_audio(&Com::init()?))
            .join()
            .unwrap_or_else(|_| Err(windows::core::Error::empty()))
    });
    let [playing, recording] = used.map_err(|e| e.message())?;
    let devices = || {
        let outputs = outputs.iter().map(|d| (d, false));
        outputs.chain(microphones.iter().map(|d| (d, true)))
    };
    let with = |is: fn(&RegKey) -> bool| {
        let found = devices().filter(|(d, capture)| effects(d, *capture).is_some_and(|k| is(&k)));
        found.map(|(d, _)| d.id.clone()).collect()
    };
    Ok(Facts {
        playing,
        recording,
        effects_off: with(are_effects_off),
        evened_out: with(is_evened_out),
    })
}

/// Where Windows keeps the effects of a device.
pub(crate) fn effects(device: &Device, capture: bool) -> Option<RegKey> {
    let flow = if capture { "Capture" } else { "Render" };
    let guid = device.guid();
    let path = format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\{flow}\{guid}\FxProperties"
    );
    RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(path).ok()
}

/// `PKEY_AudioEndpoint_Disable_SysFx`
fn are_effects_off(effects: &RegKey) -> bool {
    const NAME: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";
    effects.get_value::<u32, _>(NAME).is_ok_and(|v| v == 1)
}

/// "Loudness Equalization". The value is a serialized boolean, true is all ones.
fn is_evened_out(effects: &RegKey) -> bool {
    const NAME: &str = "{fc52a749-4be9-4510-896e-966ba6525980},3";
    let value = effects.get_raw_value(NAME);
    value.is_ok_and(|v| v.bytes.get(8..10) == Some(&[0xff, 0xff]))
}
