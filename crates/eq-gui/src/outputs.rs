//! Outputs with a sound of their own.

use eq_audio::Device;
use eq_core::{Band, Profile};
use serde::{Deserialize, Serialize};

use crate::headphones::Correction;
use crate::model::Snapshot;

/// Models that are offered again.
const RECENT: usize = 5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Output {
    /// [`Device::guid`]
    guid: String,
    name: String,
    /// Otherwise it has the sound that all share, and this one is only remembered.
    is_own: bool,
    /// Guids of others with the same name that were present at the same time.
    #[serde(default)]
    twins: Vec<String>,
    /// Out of date while it is the active one. Missing if it never had its own.
    #[serde(default)]
    sound: Option<Snapshot>,
    /// For what is connected to it.
    #[serde(default)]
    headphones: Option<Correction>,
}

/// The output whose own sound is in the session at the moment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Active {
    guid: String,
    /// What the others share.
    shared: Snapshot,
}

/// The session always has the sound of the output in use. This holds the rest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outputs {
    list: Vec<Output>,
    active: Option<Active>,
    /// Names of the models that were chosen last, the latest one first.
    recent: Vec<String>,
}

/// Which sound belongs to which output.
#[derive(Clone, Debug, PartialEq)]
pub struct Sounds {
    /// Of all outputs that are not in the list.
    pub shared: Profile,
    /// By guid.
    pub own: Vec<(String, Profile)>,
}

impl Sounds {
    /// Gives an output another sound for now.
    pub fn replace(&mut self, device: &Device, profile: Profile) {
        self.own.retain(|(guid, _)| guid != device.guid());
        self.own.push((device.guid().into(), profile));
    }
}

impl Outputs {
    pub fn is_own(&self, device: &Device) -> bool {
        self.find(device).is_some_and(|o| o.is_own)
    }

    /// Names of the other outputs with a sound of their own.
    pub fn others(&self, device: &Device) -> impl Iterator<Item = &str> {
        let others = self.list.iter().filter(|o| o.guid != device.guid());
        others.filter(|o| o.is_own).map(|o| &*o.name)
    }

    fn find(&self, device: &Device) -> Option<&Output> {
        self.list.iter().find(|o| o.guid == device.guid())
    }

    /// Whether another sound has to be in the session for this output.
    pub fn is_other(&self, device: &Device) -> bool {
        let wanted = self.is_own(device).then(|| device.guid());
        wanted != self.owner()
    }

    pub fn headphones(&self, device: &Device) -> Option<&Correction> {
        self.find(device)?.headphones.as_ref()
    }

    pub fn headphones_mut(&mut self, device: &Device) -> Option<&mut Correction> {
        let output = self.list.iter_mut().find(|o| o.guid == device.guid());
        output?.headphones.as_mut()
    }

    /// The bands that have to be added for this output.
    pub fn correction(&self, device: &Device) -> &[Band] {
        self.headphones(device).map_or(&[], Correction::bands)
    }

    pub fn recent(&self) -> &[String] {
        &self.recent
    }

    pub fn set_headphones(&mut self, device: &Device, headphones: Option<Correction>) {
        if let Some(new) = &headphones {
            self.recent.retain(|name| *name != new.name);
            self.recent.insert(0, new.name.clone());
            self.recent.truncate(RECENT);
        }
        if headphones.is_some() || self.find(device).is_some() {
            self.entry(device).headphones = headphones;
        }
    }

    fn entry(&mut self, device: &Device) -> &mut Output {
        let known = self.list.iter().position(|o| o.guid == device.guid());
        let index = known.unwrap_or_else(|| {
            self.list.push(Output {
                guid: device.guid().into(),
                name: device.name.clone(),
                is_own: false,
                twins: Vec::new(),
                sound: None,
                headphones: None,
            });
            self.list.len() - 1
        });
        &mut self.list[index]
    }

    /// Windows gives a device a new id at another USB port. Then the one with its
    /// name is gone, unless both have been seen together.
    pub fn recognise(&mut self, present: &[Device]) {
        for i in 0..self.list.len() {
            let output = &mut self.list[i];
            let itself = present.iter().find(|d| d.guid() == output.guid);
            if let Some(device) = itself {
                // The user can rename it in Windows.
                output.name.clone_from(&device.name);
            }
            let is_present = itself.is_some();
            let output = &self.list[i];
            let same = present.iter().filter(|d| d.name == output.name);
            let mut new = same.filter(|d| {
                let is_known = output.twins.iter().any(|t| t == d.guid());
                !is_known && self.find(d).is_none()
            });
            if is_present {
                let twins: Vec<String> = new.map(|d| d.guid().into()).collect();
                self.list[i].twins.extend(twins);
            } else if let Some(device) = new.next() {
                let old = std::mem::replace(&mut self.list[i].guid, device.guid().into());
                if let Some(active) = self.active.as_mut().filter(|a| a.guid == old) {
                    active.guid = device.guid().into();
                }
            }
        }
    }

    /// The output whose own sound is in the session, or none for the shared one.
    pub fn owner(&self) -> Option<&str> {
        self.active.as_ref().map(|a| &*a.guid)
    }

    /// Gives an output its own sound or takes it away. It starts with `sound`, or
    /// with the one from the last time.
    pub fn set_own(&mut self, device: &Device, on: bool, sound: &Snapshot) {
        if on || self.find(device).is_some() {
            let output = self.entry(device);
            output.is_own = on;
            if on {
                output.sound.get_or_insert_with(|| sound.clone());
            }
        }
    }

    /// Puts away the sound of the output before and returns that of the new one.
    pub fn switch(&mut self, device: &Device, current: Snapshot) -> Snapshot {
        let shared = match self.active.take() {
            None => current,
            Some(active) => {
                let mut list = self.list.iter_mut();
                if let Some(output) = list.find(|o| o.guid == active.guid) {
                    output.sound = Some(current);
                }
                active.shared
            }
        };
        let own = self.find(device).filter(|o| o.is_own);
        match own.and_then(|o| Some((o, o.sound.clone()?))) {
            None => shared,
            Some((output, sound)) => {
                self.active = Some(Active {
                    guid: output.guid.clone(),
                    shared,
                });
                sound
            }
        }
    }

    /// `current` is the sound of the output in use, without its correction.
    pub fn sounds(&self, current: &Profile) -> Sounds {
        let active = self.active.as_ref();
        let shared = active.map_or(current, |a| &a.shared.profile);
        let own = self.list.iter().filter_map(|o| {
            let correction = o.headphones.as_ref().map_or(&[][..], Correction::bands);
            let is_active = active.is_some_and(|a| a.guid == o.guid);
            let profile = match &o.sound {
                _ if is_active => current,
                Some(sound) if o.is_own => &sound.profile,
                _ if correction.is_empty() => return None,
                _ => shared,
            };
            Some((o.guid.clone(), profile.corrected(correction)))
        });
        Sounds {
            shared: shared.clone(),
            own: own.collect(),
        }
    }

    fn put_away(&mut self) -> impl Iterator<Item = &mut Snapshot> {
        let own = self.list.iter_mut().filter_map(|o| o.sound.as_mut());
        own.chain(self.active.as_mut().map(|a| &mut a.shared))
    }

    /// A preset has been saved anew. Outputs that use it without changes follow.
    pub fn update_preset(&mut self, id: &str, old: &Profile, new: &Profile) {
        for sound in self.put_away() {
            if sound.preset_id.as_deref() == Some(id) && sound.profile == *old {
                sound.profile.clone_from(new);
            }
        }
    }

    /// Ids of all presets that are mentioned here, whether they still exist or not.
    pub fn presets(&self) -> impl Iterator<Item = &str> {
        let shared = self.active.iter().map(|a| &a.shared);
        let sounds = self.list.iter().filter_map(|o| o.sound.as_ref());
        let sounds = sounds.chain(shared);
        sounds.filter_map(|s| s.preset_id.as_deref())
    }

    /// The file may have been edited.
    pub fn sanitize(&mut self) {
        for sound in self.put_away() {
            sound.profile = std::mem::take(&mut sound.profile).sanitized();
        }
        for output in &mut self.list {
            // Without a sound there is none of its own.
            output.is_own &= output.sound.is_some();
            if let Some(headphones) = &mut output.headphones {
                headphones.sanitize();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(guid: &str, name: &str) -> Device {
        Device {
            id: format!("{{0.0.0.00000000}}.{guid}"),
            name: name.into(),
            is_default: true,
            has_apo: true,
        }
    }

    fn sound(gain: f32) -> Snapshot {
        Snapshot {
            profile: Profile::octaves([gain; 10]),
            preset_id: Some(format!("user.{gain}")),
        }
    }

    #[test]
    fn every_output_gets_its_sound_back() {
        let (phones, speakers) = (device("{a}", "phones"), device("{b}", "speakers"));
        let mut outputs = Outputs::default();
        assert!(!outputs.is_other(&phones));
        outputs.set_own(&speakers, true, &sound(1.0));
        assert!(outputs.is_other(&speakers));
        assert_eq!(outputs.switch(&speakers, sound(1.0)), sound(1.0));
        assert!(!outputs.is_other(&speakers));

        // Changed on the speakers, then on the headphones.
        assert_eq!(outputs.switch(&phones, sound(2.0)), sound(1.0));
        let sounds = outputs.sounds(&sound(3.0).profile);
        assert_eq!(sounds.shared, sound(3.0).profile);
        assert_eq!(sounds.own, [("{b}".into(), sound(2.0).profile)]);
        assert_eq!(outputs.switch(&speakers, sound(3.0)), sound(2.0));
        let sounds = outputs.sounds(&sound(4.0).profile);
        assert_eq!(sounds.shared, sound(3.0).profile);
        assert_eq!(sounds.own, [("{b}".into(), sound(4.0).profile)]);

        // Without its own sound it has that of the others, but remembers it.
        outputs.set_own(&speakers, false, &sound(4.0));
        assert_eq!(outputs.switch(&speakers, sound(4.0)), sound(3.0));
        assert_eq!(outputs.sounds(&sound(3.0).profile).own, []);
        outputs.set_own(&speakers, true, &sound(3.0));
        assert_eq!(outputs.switch(&speakers, sound(3.0)), sound(4.0));
    }

    #[test]
    fn a_correction_belongs_to_one_output() {
        let (phones, speakers) = (device("{a}", "phones"), device("{b}", "speakers"));
        let model = crate::headphones::find("Sennheiser HD 600").unwrap();
        let bands = model.correction().bands().to_vec();
        let mut outputs = Outputs::default();
        outputs.set_headphones(&phones, Some(model.correction()));
        assert!(!outputs.is_own(&phones) && !outputs.is_other(&phones));
        assert_eq!(outputs.correction(&phones), bands);
        assert_eq!(outputs.correction(&speakers), []);
        // Still the shared sound, but with the correction on one of them.
        let sounds = outputs.sounds(&sound(1.0).profile);
        assert_eq!(sounds.shared, sound(1.0).profile);
        let corrected = |gain| sound(gain).profile.corrected(&bands);
        assert_eq!(sounds.own, [("{a}".into(), corrected(1.0))]);

        // An own sound starts with the current one.
        outputs.set_own(&phones, true, &sound(2.0));
        assert_eq!(outputs.switch(&phones, sound(2.0)), sound(2.0));
        let sounds = outputs.sounds(&sound(3.0).profile);
        assert_eq!(sounds.shared, sound(2.0).profile);
        assert_eq!(sounds.own, [("{a}".into(), corrected(3.0))]);

        // Turned off it is only remembered.
        outputs.headphones_mut(&phones).unwrap().enabled = false;
        let sounds = outputs.sounds(&sound(3.0).profile);
        assert_eq!(sounds.own, [("{a}".into(), sound(3.0).profile)]);
        outputs.set_headphones(&phones, None);
        assert_eq!(outputs.recent(), ["Sennheiser HD 600"]);
    }

    #[test]
    fn older_settings_are_read() {
        let mut outputs = Outputs::default();
        outputs.set_own(&device("{a}", "phones"), true, &sound(1.0));
        let mut json = serde_json::to_value(&outputs).unwrap();
        let output = json["list"][0].as_object_mut().unwrap();
        output.remove("headphones");
        json.as_object_mut().unwrap().remove("recent");
        assert_eq!(serde_json::from_value::<Outputs>(json).unwrap(), outputs);
    }

    #[test]
    fn a_device_at_another_port_is_recognised() {
        let (old, new) = (device("{a}", "phones"), device("{b}", "phones"));
        let mut outputs = Outputs::default();
        outputs.set_own(&old, true, &sound(1.0));
        outputs.switch(&old, sound(1.0));
        outputs.recognise(&[device("{c}", "speakers"), new.clone()]);
        assert!(outputs.is_own(&new) && !outputs.is_other(&new));
        assert!(!outputs.is_own(&old));
    }

    #[test]
    fn a_renamed_device_is_known_by_its_new_name() {
        let mut outputs = Outputs::default();
        outputs.set_own(&device("{a}", "phones"), true, &sound(1.0));
        outputs.recognise(&[device("{a}", "desk")]);
        let other = device("{b}", "speakers");
        assert_eq!(outputs.others(&other).collect::<Vec<_>>(), ["desk"]);
        outputs.recognise(&[device("{c}", "desk")]);
        assert!(outputs.is_own(&device("{c}", "desk")));
    }

    #[test]
    fn two_devices_of_the_same_kind_are_told_apart() {
        let (one, two) = (device("{a}", "TV"), device("{b}", "TV"));
        let mut outputs = Outputs::default();
        outputs.set_own(&one, true, &sound(1.0));
        outputs.recognise(&[one.clone(), two.clone()]);
        assert!(!outputs.is_own(&two));
        // The first one is only switched off.
        outputs.recognise(std::slice::from_ref(&two));
        assert!(!outputs.is_own(&two) && outputs.is_own(&one));
    }
}
