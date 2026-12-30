//! What may keep the sound from changing, for the check in the app.

use crate::effects::{are_effects_off, is_evened_out};
use crate::programs::using_audio;
use crate::wasapi::with_com;
use crate::{Device, Facts};

/// Looks at the current state of Windows. Takes a moment.
pub fn gather(outputs: &[Device], microphones: &[Device]) -> Result<Facts, String> {
    let [playing, recording] = with_com(using_audio).map_err(|e| e.message())?;
    let devices = || {
        let outputs = outputs.iter().map(|d| (d, false));
        outputs.chain(microphones.iter().map(|d| (d, true)))
    };
    let with = |is: fn(&Device, bool) -> bool| {
        let found = devices().filter(|(d, capture)| is(d, *capture));
        found.map(|(d, _)| d.id.clone()).collect()
    };
    Ok(Facts {
        playing,
        recording,
        effects_off: with(are_effects_off),
        evened_out: with(is_evened_out),
    })
}
