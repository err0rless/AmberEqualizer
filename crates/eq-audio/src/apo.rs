//! Equalizer APO integration.
//!
//! The app owns a single file, `rust-eq.txt`, and adds one `Include` line to
//! the user's `config.txt`. Nothing else in that file is touched.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use eq_core::storage::{patiently, write_file};
use eq_core::{Band, Profile, tr};

const OWN_FILE: &str = "rust-eq.txt";
const MAIN_FILE: &str = "config.txt";
const BACKUP_FILE: &str = "config.txt.rust-eq.bak";
const INCLUDE: &str = "Include: rust-eq.txt";
const HEADER: &str = "# rust-eq가 자동으로 관리하는 파일입니다. 직접 수정하지 마십시오.\n";

/// What Equalizer APO should do.
#[derive(Clone, Copy, Default)]
pub struct Setup<'a> {
    /// Applied to all outputs that are not in `own`.
    pub profile: Option<&'a Profile>,
    /// Guids of outputs with another profile. They need `profile`, too.
    pub own: &'a [(String, Profile)],
    /// [`Device::guid`](crate::Device::guid) of the microphone to process.
    pub microphone: Option<&'a str>,
    /// Guid of an output that should prove that its sound gets here, see
    /// [`MicEngine::last_check`](crate::MicEngine::last_check).
    pub check: Option<&'a str>,
    /// The library built from `eq-bridge`. All but the bands need it.
    pub plugin: Option<&'a Path>,
}

pub struct Apo {
    config_dir: PathBuf,
    install_dir: PathBuf,
    written: Option<String>,
}

impl Apo {
    pub fn new(install_dir: PathBuf, config_dir: PathBuf) -> Self {
        Self {
            config_dir,
            install_dir,
            written: None,
        }
    }

    /// Finds the installation. `RUST_EQ_APO_CONFIG` redirects the config
    /// directory, which allows testing without touching the real one.
    #[cfg(windows)]
    pub fn detect() -> Option<Self> {
        let key = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\EqualizerAPO")
            .ok()?;
        let install: String = key.get_value("InstallPath").ok()?;
        let config = std::env::var("RUST_EQ_APO_CONFIG")
            .or_else(|_| key.get_value::<String, _>("ConfigPath"))
            .ok()?;
        let (install, config) = (PathBuf::from(install), PathBuf::from(config));
        (install.is_dir() && config.is_dir()).then(|| Self::new(install, config))
    }

    /// Makes the setup effective. The empty one bypasses everything.
    pub fn apply(&mut self, setup: &Setup) -> io::Result<()> {
        let body = setup.render();
        if self.written.as_ref() == Some(&body) {
            return Ok(());
        }
        // If this fails, the setup from before does not apply any more either.
        self.written = None;
        self.write_own(&body)?;
        if !body.is_empty() {
            self.ensure_included()?;
        }
        self.written = Some(body);
        Ok(())
    }

    fn write_own(&self, body: &str) -> io::Result<()> {
        // Equalizer APO may be reading the previous version.
        let own = self.config_dir.join(OWN_FILE);
        patiently(|| fs::write(&own, format!("{HEADER}{body}")))
    }

    /// Bypasses the equalizer if this app ever set it up.
    pub fn release(&mut self) -> io::Result<()> {
        if self.config_dir.join(OWN_FILE).exists() {
            self.apply(&Setup::default())
        } else {
            self.written = None;
            Ok(())
        }
    }

    /// Repairs the setup if another program has changed it, and returns how many
    /// commands of others apply on top of it.
    pub fn verify(&mut self) -> io::Result<usize> {
        if let Err(e) = self.repair() {
            // The next `apply` has to try again.
            self.written = None;
            return Err(e);
        }
        let content = patiently(|| fs::read(self.config_dir.join(MAIN_FILE)))?;
        Ok(foreign_commands(&String::from_utf8_lossy(&content)))
    }

    fn repair(&self) -> io::Result<()> {
        let Some(body) = self.written.as_ref().filter(|body| !body.is_empty()) else {
            return Ok(());
        };
        // With the header it is from this app, maybe run by another user of the
        // computer. Two of them must not take turns.
        let own = patiently(|| fs::read(self.config_dir.join(OWN_FILE)));
        let is_ours = match own {
            Ok(content) => content.starts_with(HEADER.as_bytes()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(e),
        };
        if !is_ours {
            self.write_own(body)?;
        }
        self.ensure_included()
    }

    fn ensure_included(&self) -> io::Result<()> {
        let main = self.config_dir.join(MAIN_FILE);
        // Replacing a link would cut it off from the file that the user edits.
        let main = fs::canonicalize(&main).unwrap_or(main);
        let content = match patiently(|| fs::read(&main)) {
            Ok(content) => content,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let Some(updated) = with_include(&content)? else {
            return Ok(());
        };
        let backup = self.config_dir.join(BACKUP_FILE);
        if !content.is_empty() && !backup.exists() {
            fs::write(backup, &content)?;
        }
        write_file(&main, &updated)
    }

    /// The tool that installs Equalizer APO on devices.
    pub fn device_selector(&self) -> Option<PathBuf> {
        ["DeviceSelector.exe", "Configurator.exe"]
            .into_iter()
            .map(|name| self.install_dir.join(name))
            .find(|path| path.is_file())
    }
}

impl Setup<'_> {
    fn render(&self) -> String {
        let load = |parameters: &str| match self.plugin {
            Some(path) => format!("VSTPlugin: Library \"{}\" {parameters}\n", path.display()),
            None => String::new(),
        };
        let plugin = |parameter: &str, value: f32| load(&format!("{parameter} {value:.3}"));
        let equalizer = |profile: &Profile| {
            let mut text = String::new();
            // The thresholds are meant for the sound before all other filters.
            let dynamic = eq_bridge::dynamics::parameters(&profile.bands);
            if self.plugin.is_none() {
                // Then they can only be constant.
                let mut constant = profile.clone();
                constant
                    .bands
                    .iter_mut()
                    .for_each(|b| b.threshold_db = None);
                text += &render_filters(&constant);
            } else {
                if !dynamic.is_empty() {
                    text += &load(&dynamic);
                }
                text += &render_filters(profile);
            }
            if profile.leveling > 0.0 {
                text += &plugin(eq_bridge::LEVELING, profile.leveling);
            }
            text
        };
        let mut text = String::new();
        if let Some(profile) = self.profile {
            // Without the condition, microphones would be equalized, too.
            text += "If: stage != \"capture\"\n";
            // `Device` cannot say "all others", so this takes conditions.
            for (i, (guid, own)) in self.own.iter().enumerate() {
                let start = if i == 0 { "If" } else { "ElseIf" };
                let guid = guid.to_lowercase();
                text += &format!("{start}: tolower(deviceGuid) == \"{guid}\"\n");
                text += &equalizer(own);
            }
            if self.own.is_empty() {
                text += &equalizer(profile);
            } else {
                text += "Else:\n";
                text += &equalizer(profile);
                text += "EndIf:\n";
            }
            text += "EndIf:\n";
        }
        if let Some(guid) = self.microphone {
            // Equalizer APO resets the device selection at the end of the file.
            text += &format!("Device: {guid}\n");
            text += &plugin(eq_bridge::MICROPHONE, 1.0);
        }
        if let Some(guid) = self.check {
            text += &format!("Device: {guid}\n");
            text += &plugin(eq_bridge::CHECK, 1.0);
        }
        text
    }
}

/// Like the export, but filters are left out on devices with a sample rate that is
/// too low for them. Equalizer APO does not check that, and they would become
/// unstable: headsets run at 8 or 16 kHz while their microphone is in use.
///
/// Dynamic bands are left to the plugin.
fn render_filters(profile: &Profile) -> String {
    /// Every device supports filters up to here.
    const ALWAYS: f32 = 3900.0;
    let mut text = format!("Preamp: {:.2} dB\n", profile.effective_preamp_db());
    let active = |band: &&Band| band.is_active() && !band.is_dynamic();
    for (i, band) in profile.bands.iter().filter(active).enumerate() {
        let line = eq_core::apo::filter_line(i + 1, band);
        if band.freq < ALWAYS {
            text += &line;
        } else {
            let rate = band.lowest_rate().ceil();
            text += &format!("If: sampleRate > {rate}\n{line}EndIf:\n");
        }
    }
    text
}

/// Writes the plugin library to `dir` and returns its path.
///
/// The name depends on the content: the audio engine keeps a loaded library
/// locked, so an update needs a new file. Older ones go as soon as possible.
pub fn install_plugin(dir: &Path, library: &[u8]) -> io::Result<PathBuf> {
    const PREFIX: &str = "eq-bridge-";
    // FNV-1a, only used to tell versions apart.
    let hash = library.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ *byte as u64).wrapping_mul(0x100_0000_01b3)
    });
    let name = format!("{PREFIX}{hash:016x}.dll");
    let path = dir.join(&name);
    fs::create_dir_all(dir)?;
    if fs::read(&path).ok().as_deref() != Some(library) {
        write_file(&path, library)?;
    }
    for entry in fs::read_dir(dir)?.flatten() {
        let other = entry.file_name();
        let other = other.to_string_lossy();
        if other.starts_with(PREFIX) && other != name.as_str() {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(path)
}

/// Adds the include line, or returns `None` when it is already there.
///
/// It goes to the top because `Channel:` or `Device:` commands further up would
/// otherwise limit it. The remaining bytes stay as they are, whatever the
/// encoding is.
fn with_include(content: &[u8]) -> io::Result<Option<Vec<u8>>> {
    if content.starts_with(&[0xff, 0xfe]) || content.starts_with(&[0xfe, 0xff]) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            tr(
                "UTF-16으로 저장된 config.txt는 지원하지 않습니다",
                "config.txt files saved as UTF-16 are not supported",
            ),
        ));
    }
    // Equalizer APO reads a byte order mark as a part of the first command, which
    // it then does not know. So the line has to be in front of the mark.
    let text = String::from_utf8_lossy(content);
    if text.lines().any(|line| line.trim() == INCLUDE) {
        return Ok(None);
    }
    Ok(Some([INCLUDE.as_bytes(), b"\r\n", content].concat()))
}

/// Counts the lines that change the sound apart from ours.
fn foreign_commands(config: &str) -> usize {
    const HARMLESS: [&str; 7] = [
        "device", "channel", "stage", "if", "elseif", "else", "endif",
    ];
    let commands = config.lines().filter_map(|line| line.split_once(':'));
    commands
        .filter(|(name, value)| {
            let name = name
                .trim_start_matches('\u{feff}')
                .trim()
                .to_ascii_lowercase();
            let is_ours = name == "include" && value.trim().eq_ignore_ascii_case(OWN_FILE);
            !name.is_empty()
                && !name.starts_with('#')
                && !HARMLESS.contains(&name.as_str())
                && !is_ours
        })
        .count()
}

/// Whether Equalizer APO processes this device.
#[cfg(windows)]
pub(crate) fn is_attached(device: &crate::Device, capture: bool) -> bool {
    // Class ids of the pre-mix and post-mix effects.
    const CLASS_IDS: [&str; 2] = [
        "{EACD2258-FCAC-4FF4-B36D-419E924A6D79}",
        "{EC1CC9CE-FAED-4822-828A-82A81A6F018F}",
    ];
    let Some(key) = crate::facts::effects(device, capture) else {
        return false;
    };
    key.enum_values().flatten().any(|(_, value)| {
        let text = value.to_string().to_ascii_uppercase();
        CLASS_IDS.iter().any(|id| text.contains(id))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(name: &str, config: &[u8]) -> (Apo, PathBuf) {
        let dir = std::env::temp_dir().join(format!("eq-audio-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(MAIN_FILE), config).unwrap();
        (Apo::new(dir.clone(), dir.clone()), dir)
    }

    fn eq(profile: &Profile) -> Setup<'_> {
        Setup {
            profile: Some(profile),
            ..Default::default()
        }
    }

    #[test]
    fn plugin_lines() {
        let mut profile = Profile::flat();
        profile.bands.clear();
        profile.leveling = 0.5;
        let setup = Setup {
            profile: Some(&profile),
            own: &[],
            microphone: Some("{19e50bcb}"),
            check: Some("{73c2047f}"),
            plugin: Some(Path::new("C:\\Program Data\\x.dll")),
        };
        assert_eq!(
            setup.render(),
            "If: stage != \"capture\"\n\
             Preamp: 0.00 dB\n\
             VSTPlugin: Library \"C:\\Program Data\\x.dll\" Level 0.500\n\
             EndIf:\n\
             Device: {19e50bcb}\n\
             VSTPlugin: Library \"C:\\Program Data\\x.dll\" Mic 1.000\n\
             Device: {73c2047f}\n\
             VSTPlugin: Library \"C:\\Program Data\\x.dll\" Check 1.000\n"
        );
    }

    #[test]
    fn outputs_can_have_their_own_profile() {
        let with = |bands: Vec<Band>| Profile {
            bands,
            ..Profile::flat()
        };
        let shared = with(vec![Band::peak(100.0, -1.0, 1.0)]);
        let own = [
            (
                "{73C2047F}".to_string(),
                with(vec![Band::peak(8000.0, -2.0, 1.0)]),
            ),
            (
                "{86c13c25}".to_string(),
                with(vec![Band::peak(300.0, -3.0, 1.0).with_threshold(-30.0)]),
            ),
        ];
        let setup = Setup {
            own: &own,
            plugin: Some(Path::new("x.dll")),
            ..eq(&shared)
        };
        assert_eq!(
            setup.render(),
            "If: stage != \"capture\"\n\
             If: tolower(deviceGuid) == \"{73c2047f}\"\n\
             Preamp: 0.00 dB\n\
             If: sampleRate > 16400\n\
             Filter 1: ON PK Fc 8000.00 Hz Gain -2.00 dB Q 1.000\n\
             EndIf:\n\
             ElseIf: tolower(deviceGuid) == \"{86c13c25}\"\n\
             VSTPlugin: Library \"x.dll\" S0 0.000 F0 300.000 G0 -3.000 Q0 1.000 T0 -30.000\n\
             Preamp: 0.00 dB\n\
             Else:\n\
             Preamp: 0.00 dB\n\
             Filter 1: ON PK Fc 100.00 Hz Gain -1.00 dB Q 1.000\n\
             EndIf:\n\
             EndIf:\n"
        );
    }

    #[test]
    fn dynamic_bands_go_to_the_plugin() {
        let profile = Profile {
            bands: vec![
                Band::peak(500.0, -3.0, 1.0),
                Band::peak(100.0, -6.0, 1.0).with_threshold(-30.0),
            ],
            ..Profile::flat()
        };
        let mut setup = Setup {
            plugin: Some(Path::new("x.dll")),
            ..eq(&profile)
        };
        assert_eq!(
            setup.render(),
            "If: stage != \"capture\"\n\
             VSTPlugin: Library \"x.dll\" S0 0.000 F0 100.000 G0 -6.000 Q0 1.000 T0 -30.000\n\
             Preamp: 0.00 dB\n\
             Filter 1: ON PK Fc 500.00 Hz Gain -3.00 dB Q 1.000\n\
             EndIf:\n"
        );
        setup.plugin = None;
        assert!(setup.render().contains("Fc 100.00 Hz Gain -6.00 dB"));
    }

    #[test]
    fn include_is_added_once_and_the_rest_is_preserved() {
        // Not valid UTF-8 on purpose.
        let original = b"\xef\xbb\xbfChannel: L\r\n# \xb0\xa1\r\nPreamp: -3 dB";
        let (mut apo, dir) = setup("include", original);
        apo.apply(&eq(&Profile::flat())).unwrap();
        apo.apply(&eq(&Profile::octaves([1.0; 10]))).unwrap();

        let content = fs::read(dir.join(MAIN_FILE)).unwrap();
        let expected = [&b"Include: rust-eq.txt\r\n"[..], original].concat();
        assert_eq!(content, expected);
        assert_eq!(fs::read(dir.join(BACKUP_FILE)).unwrap(), original);
    }

    #[test]
    fn an_include_behind_a_byte_order_mark_does_not_count() {
        let broken = b"\xef\xbb\xbfInclude: rust-eq.txt\r\n";
        let repaired = with_include(broken).unwrap().unwrap();
        assert!(repaired.starts_with(b"Include: rust-eq.txt\r\n\xef"));
        assert!(with_include(&repaired).unwrap().is_none());
    }

    #[test]
    fn high_filters_need_a_high_sample_rate() {
        let mut profile = Profile::flat();
        profile.auto_preamp = false;
        profile.bands = vec![
            Band::peak(1000.0, 3.0, 1.0),
            Band::peak(8000.0, 3.0, 1.0),
            Band::peak(9000.0, 0.0, 1.0),
        ];
        assert_eq!(
            render_filters(&profile),
            "Preamp: 0.00 dB\n\
             Filter 1: ON PK Fc 1000.00 Hz Gain 3.00 dB Q 1.000\n\
             If: sampleRate > 16400\n\
             Filter 2: ON PK Fc 8000.00 Hz Gain 3.00 dB Q 1.000\n\
             EndIf:\n"
        );
    }

    #[test]
    fn bypass_leaves_no_filters() {
        let (mut apo, dir) = setup("bypass", b"");
        apo.release().unwrap();
        assert!(!dir.join(OWN_FILE).exists());

        let profile = Profile::octaves([3.0; 10]);
        apo.apply(&eq(&profile)).unwrap();
        let text = fs::read_to_string(dir.join(OWN_FILE)).unwrap();
        let import = eq_core::apo::parse(&text).unwrap();
        assert_eq!(import.profile.bands, profile.bands);

        apo.release().unwrap();
        let text = fs::read_to_string(dir.join(OWN_FILE)).unwrap();
        assert!(text.lines().all(|l| l.starts_with('#')));
    }

    #[test]
    fn plugin_updates_replace_older_versions() {
        let (_, dir) = setup("plugin", b"");
        let old = install_plugin(&dir, b"one").unwrap();
        assert_eq!(install_plugin(&dir, b"one").unwrap(), old);
        let new = install_plugin(&dir, b"two").unwrap();
        assert_eq!(fs::read(&new).unwrap(), b"two");
        assert!(!old.exists());
        assert!(dir.join(MAIN_FILE).exists());
    }

    #[test]
    fn utf16_config_is_refused() {
        let (mut apo, dir) = setup("utf16", b"\xff\xfeP\0");
        assert!(apo.apply(&eq(&Profile::flat())).is_err());
        assert_eq!(fs::read(dir.join(MAIN_FILE)).unwrap(), b"\xff\xfeP\0");
    }

    #[test]
    fn a_removed_include_line_comes_back() {
        let (mut apo, dir) = setup("verify", b"# Preamp: -9 dB\nDevice: all\nPreamp: -6 dB\n");
        apo.apply(&eq(&Profile::flat())).unwrap();
        fs::write(
            dir.join(MAIN_FILE),
            "Include: example.txt\nGraphicEQ: 25 0\n",
        )
        .unwrap();
        assert_eq!(apo.verify().unwrap(), 2);
        let config = fs::read_to_string(dir.join(MAIN_FILE)).unwrap();
        assert!(config.starts_with(INCLUDE));
        assert_eq!(
            foreign_commands("# Preamp: -9 dB\nInclude: rust-eq.txt\nIf: 1\nElse:\nEndIf:\n"),
            0
        );
        // The end of our name is not our name.
        assert_eq!(foreign_commands("Include: eq.txt\nInclude: txt\n"), 2);
    }

    #[test]
    fn a_lost_or_foreign_file_of_ours_comes_back() {
        let (mut apo, dir) = setup("own", b"");
        let own = dir.join(OWN_FILE);
        // Nothing to repair before there was a setup.
        apo.verify().unwrap();
        assert!(!own.exists());
        apo.apply(&eq(&Profile::flat())).unwrap();
        let written = fs::read_to_string(&own).unwrap();
        fs::remove_file(&own).unwrap();
        apo.verify().unwrap();
        assert_eq!(fs::read_to_string(&own).unwrap(), written);
        fs::write(&own, "Preamp: -30 dB\n").unwrap();
        apo.verify().unwrap();
        assert_eq!(fs::read_to_string(&own).unwrap(), written);
        // The app of another user is left alone.
        let other = format!("{HEADER}Preamp: -3 dB\n");
        fs::write(&own, &other).unwrap();
        apo.verify().unwrap();
        assert_eq!(fs::read_to_string(&own).unwrap(), other);
    }

    #[test]
    fn a_failed_repair_is_tried_again() {
        let (mut apo, dir) = setup("again", b"");
        apo.apply(&eq(&Profile::flat())).unwrap();
        fs::write(dir.join(MAIN_FILE), b"\xff\xfeP\0").unwrap();
        assert!(apo.verify().is_err());
        assert!(apo.apply(&eq(&Profile::flat())).is_err());
        fs::write(dir.join(MAIN_FILE), b"").unwrap();
        apo.apply(&eq(&Profile::flat())).unwrap();
        assert!(
            fs::read(dir.join(MAIN_FILE))
                .unwrap()
                .starts_with(INCLUDE.as_bytes())
        );
    }

    #[test]
    fn after_a_failure_the_setup_from_before_is_written_again() {
        let (mut apo, dir) = setup("back", b"");
        let own = dir.join(OWN_FILE);
        let before = Profile::octaves([3.0; 10]);
        apo.apply(&eq(&before)).unwrap();
        let written = fs::read_to_string(&own).unwrap();
        fs::write(dir.join(MAIN_FILE), b"\xff\xfeP\0").unwrap();
        assert!(apo.apply(&eq(&Profile::flat())).is_err());
        fs::write(dir.join(MAIN_FILE), b"").unwrap();
        apo.apply(&eq(&before)).unwrap();
        assert_eq!(fs::read_to_string(&own).unwrap(), written);

        // The same if the file was gone when everything was switched off.
        fs::remove_file(&own).unwrap();
        apo.release().unwrap();
        apo.apply(&eq(&before)).unwrap();
        assert_eq!(fs::read_to_string(&own).unwrap(), written);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_config_stays_a_link() {
        let (mut apo, dir) = setup("link", b"");
        let (main, real) = (dir.join(MAIN_FILE), dir.join("real.txt"));
        fs::rename(&main, &real).unwrap();
        std::os::unix::fs::symlink(&real, &main).unwrap();
        apo.apply(&eq(&Profile::flat())).unwrap();
        assert!(main.is_symlink());
        assert!(fs::read(real).unwrap().starts_with(INCLUDE.as_bytes()));
    }
}
