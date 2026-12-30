//! Outputs with a sound of their own.

use eq_audio::Device;
use eq_core::Profile;
use serde::{Deserialize, Serialize};

use crate::model::Snapshot;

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
    /// Out of date while it is the active one.
    sound: Snapshot,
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
}

/// Which sound belongs to which output.
#[derive(Clone, Debug, PartialEq)]
pub struct Sounds {
    /// Of all outputs that are not in the list.
    pub shared: Profile,
    /// By guid.
    pub own: Vec<(String, Profile)>,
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
        match self.list.iter_mut().find(|o| o.guid == device.guid()) {
            Some(output) => output.is_own = on,
            None if on => self.list.push(Output {
                guid: device.guid().into(),
                name: device.name.clone(),
                is_own: true,
                twins: Vec::new(),
                sound: sound.clone(),
            }),
            None => {}
        }
    }

    /// Puts away the sound of the output before and returns that of the new one.
    pub fn switch(&mut self, device: &Device, current: Snapshot) -> Snapshot {
        let shared = match self.active.take() {
            None => current,
            Some(active) => {
                let mut list = self.list.iter_mut();
                if let Some(output) = list.find(|o| o.guid == active.guid) {
                    output.sound = current;
                }
                active.shared
            }
        };
        match self.find(device).filter(|o| o.is_own) {
            None => shared,
            Some(output) => {
                let sound = output.sound.clone();
                self.active = Some(Active {
                    guid: output.guid.clone(),
                    shared,
                });
                sound
            }
        }
    }

    /// `current` is the sound of the output in use.
    pub fn sounds(&self, current: &Profile) -> Sounds {
        let active = self.active.as_ref();
        let own = self.list.iter().filter(|o| o.is_own).map(|o| {
            let is_active = active.is_some_and(|a| a.guid == o.guid);
            let profile = if is_active { current } else { &o.sound.profile };
            (o.guid.clone(), profile.clone())
        });
        Sounds {
            shared: active.map_or(current, |a| &a.shared.profile).clone(),
            own: own.collect(),
        }
    }

    fn put_away(&mut self) -> impl Iterator<Item = &mut Snapshot> {
        let own = self.list.iter_mut().map(|o| &mut o.sound);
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
        let sounds = self.list.iter().map(|o| &o.sound).chain(shared);
        sounds.filter_map(|s| s.preset_id.as_deref())
    }

    /// The file may have been edited.
    pub fn sanitize(&mut self) {
        for sound in self.put_away() {
            sound.profile = std::mem::take(&mut sound.profile).sanitized();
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
