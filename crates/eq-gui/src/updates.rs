//! The versions of this app. Finds the latest one, and puts it in the place of this one.
//!
//! 1. [`fetch`] downloads the program, checks who has made it, and saves it next to the
//!    present one.
//! 2. [`exchange`] gives the new file the name of the present one, which stays under another.
//!    Windows allows that while the program runs, but not writing to its file.
//! 3. The app closes as usual. Then `main` calls [`restart`], which starts the new version
//!    and waits for its first picture. If it fails before, the old file comes back.

use std::fmt::{self, Display};
use std::path::{Path, PathBuf};
use std::{fs, io};

#[cfg(windows)]
pub use windows_part::*;

/// Of a new version that starts for the first time.
pub const UPDATED: &str = "--updated";
/// Of the old version if the new one did not start.
pub const RESTORED: &str = "--restored";

const PROGRAM: &str = "amber-eq.exe";
const SIGNATURE: &str = "amber-eq.exe.sig";

/// Major, minor and patch, as in Semantic Versioning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub [u32; 3]);

impl Version {
    /// Reads three numbers. The first releases only had one: v5 came right before 1.0.6.
    fn read(text: &str) -> Option<Self> {
        let numbers: Result<Vec<u32>, _> = text.split('.').map(str::parse).collect();
        match numbers.ok()?[..] {
            [major, minor, patch] => Some(Self([major, minor, patch])),
            [old] => Some(Self([1, 0, old])),
            _ => None,
        }
    }
}

impl Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// The number of this version.
pub fn own_version() -> Version {
    Version::read(env!("CARGO_PKG_VERSION")).expect("cargo wants three numbers")
}

/// A version that was published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// Bytes of the program. Missing if there is no signature: such a version has to be
    /// installed by hand.
    pub size: Option<usize>,
}

/// Reads what GitHub says about a release.
#[cfg_attr(not(windows), allow(dead_code))]
fn release(answer: &[u8]) -> Option<Release> {
    let release: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let version = release["tag_name"].as_str()?.strip_prefix('v')?;
    let size = |name: &str| {
        let mut files = release["assets"].as_array()?.iter();
        files.find(|file| file["name"] == name)?["size"].as_u64()
    };
    Some(Release {
        version: Version::read(version)?,
        size: size(SIGNATURE)
            .and(size(PROGRAM))
            .and_then(|size| size.try_into().ok()),
    })
}

/// What the signature of a version covers. `scripts/sign-release.sh` makes the same text.
#[cfg_attr(not(windows), allow(dead_code))]
fn statement(version: impl Display, hash: &[u8; 32]) -> String {
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("AmberEQ v{version}\n{hash}\n")
}

/// Where the new and the old version wait next to the program.
fn beside(program: &Path, ending: &str) -> PathBuf {
    let mut path = program.as_os_str().to_owned();
    path.push(ending);
    path.into()
}

fn new_file(program: &Path) -> PathBuf {
    beside(program, ".new")
}

fn old_file(program: &Path) -> PathBuf {
    beside(program, ".old")
}

/// Puts the file from [`fetch`] in the place of the program. After an error everything is
/// as before.
#[cfg_attr(not(windows), allow(dead_code))]
fn exchange(program: &Path) -> io::Result<()> {
    let (new, old) = (new_file(program), old_file(program));
    // Otherwise the program would be gone for nothing.
    fs::metadata(&new)?;
    // Replaces that of the last update.
    fs::rename(program, &old)?;
    fs::rename(&new, program).inspect_err(|_| {
        let _ = fs::rename(&old, program);
    })
}

/// Undoes [`exchange`]. The new version is gone then.
#[cfg_attr(not(windows), allow(dead_code))]
fn restore(program: &Path) -> io::Result<()> {
    fs::rename(old_file(program), program)
}

#[cfg(windows)]
mod windows_part {
    use std::process::{Child, Command};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    use std::sync::{Arc, Mutex};

    use eq_audio::signature::{is_signed, sha256};
    use eq_audio::{Task, internet};
    use eq_core::tr;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        CreateEventW, EVENT_MODIFY_STATE, OpenEventW, SetEvent, WaitForMultipleObjects,
    };
    use windows::core::{Owned, PCWSTR, w};

    use super::*;
    use crate::backend::{Job, Update};
    use crate::lock;

    /// Where versions are published.
    pub const PAGE: &str = "https://github.com/err0rless/AmberEqualizer/releases/latest";
    const LATEST: (&str, &str) = (
        "api.github.com",
        "/repos/err0rless/AmberEqualizer/releases/latest",
    );
    /// With the number and the name of a file behind it.
    const FILES: (&str, &str) = (
        "github.com",
        "/err0rless/AmberEqualizer/releases/download/v",
    );
    /// The last 64 bytes are the point of the key. The other half is not in the repository.
    static KEY: &[u8] = include_bytes!("../assets/release-key.der");
    /// More than any version has.
    const LARGEST: usize = 1 << 28;

    /// Only for trying out updates: a folder that is used instead of GitHub, with
    /// `latest.json` and the files. It is fixed when the app is built, so nobody can lead a
    /// published one elsewhere. The signature counts there too.
    const FOLDER: Option<&str> = option_env!("RUST_EQ_RELEASES");

    fn get(
        (server, path): (&str, &str),
        most: usize,
        go_on: impl FnMut(usize) -> bool,
    ) -> io::Result<Vec<u8>> {
        internet::get(server, path, most, go_on)
    }

    /// Asks GitHub for the latest version. This can take several seconds.
    pub fn latest() -> Option<Release> {
        /// More than the description of any release.
        const MOST: usize = 1 << 20;
        let answer = match FOLDER {
            Some(folder) => fs::read(Path::new(folder).join("latest.json")),
            None => get(LATEST, MOST, |_| true),
        };
        release(&answer.ok()?)
    }

    fn file(
        version: impl Display,
        name: &str,
        most: usize,
        go_on: impl FnMut(usize) -> bool,
    ) -> io::Result<Vec<u8>> {
        if let Some(folder) = FOLDER {
            return fs::read(Path::new(folder).join(name));
        }
        let path = format!("{}{version}/{name}", FILES.1);
        get((FILES.0, &path), most, go_on)
    }

    /// Whether this is the program of that version, made by the owner of the key.
    fn is_genuine(version: impl Display, program: &[u8], signature: &[u8]) -> io::Result<bool> {
        let (Ok(signature), Some(key)) = (signature.try_into(), KEY.last_chunk()) else {
            return Ok(false);
        };
        is_signed(
            statement(version, &sha256(program)?).as_bytes(),
            signature,
            key,
        )
    }

    /// A version on its way to the folder of the app.
    pub struct Fetching {
        task: Option<Task>,
        /// The bits of the finished part.
        done: Arc<AtomicU32>,
    }

    /// Downloads a version in the background. It waits next to the program then.
    pub fn fetch(release: Release) -> io::Result<Fetching> {
        let program = std::env::current_exe()?;
        let done = Arc::<AtomicU32>::default();
        let task = Task::start("eq-update", {
            let done = done.clone();
            move |quit| {
                let result = download(release, &program, quit, &done);
                if result.is_err() || quit.load(Relaxed) {
                    let _ = fs::remove_file(new_file(&program));
                }
                result
            }
        })?;
        Ok(Fetching {
            task: Some(task),
            done,
        })
    }

    fn download(
        release: Release,
        program: &Path,
        quit: &AtomicBool,
        done: &AtomicU32,
    ) -> Result<(), String> {
        let not_saved = |e: io::Error| match e.kind() {
            io::ErrorKind::PermissionDenied => tr(
                "앱이 있는 폴더에 쓸 권한이 없습니다. 새 파일을 직접 받아 바꾸세요.",
                "The app can't write to its folder. Download the new file and replace it yourself.",
            )
            .into(),
            _ => tr!(
                "새 파일을 저장하지 못했습니다: {}",
                "Couldn't save the new file: {}",
                e.to_string()
            ),
        };
        let not_downloaded = |e: io::Error| {
            tr!(
                "새 버전을 받지 못했습니다: {}",
                "Couldn't download the new version: {}",
                e.to_string()
            )
        };
        let new = new_file(program);
        // Nobody should wait for a download that has no place.
        fs::write(&new, []).map_err(not_saved)?;
        let signature = file(release.version, SIGNATURE, 1 << 10, |_| true);
        let signature = signature.map_err(not_downloaded)?;
        let size = release.size.unwrap_or(LARGEST).clamp(1, LARGEST);
        let content = file(release.version, PROGRAM, size + 1, |length| {
            done.store((length as f32 / size as f32).to_bits(), Relaxed);
            !quit.load(Relaxed)
        });
        let content = content.map_err(not_downloaded)?;
        if quit.load(Relaxed) {
            return Ok(());
        }
        if !is_genuine(release.version, &content, &signature).map_err(not_downloaded)? {
            return Err(tr(
                "받은 파일이 배포된 파일과 다릅니다. 설치하지 않았습니다.",
                "The downloaded file isn't the published one. It was not installed.",
            )
            .into());
        }
        fs::write(&new, content).map_err(not_saved)
    }

    impl Job for Fetching {
        fn is_finished(&self) -> bool {
            self.task.as_ref().is_none_or(Task::is_finished)
        }

        fn finish(mut self: Box<Self>) -> Result<(), String> {
            self.task.take().map_or(Ok(()), Task::finish)
        }
    }

    impl Update for Fetching {
        fn done(&self) -> f32 {
            f32::from_bits(self.done.load(Relaxed)).min(1.0)
        }
    }

    impl Drop for Fetching {
        fn drop(&mut self) {
            // The network can take seconds to answer, and nobody should wait for that.
            if let Some(task) = self.task.take() {
                task.abandon();
            }
        }
    }

    /// The arguments for the new version, once it has taken the place of this one.
    static NEXT: Mutex<Option<Vec<&'static str>>> = Mutex::new(None);

    /// Puts the version that was fetched in place. It starts when this one has closed.
    pub fn install(in_background: bool) -> io::Result<()> {
        exchange(&std::env::current_exe()?)?;
        let mut arguments = vec![UPDATED];
        arguments.extend(in_background.then_some(crate::MINIMIZED));
        *lock(&NEXT) = Some(arguments);
        Ok(())
    }

    /// Forgets the version that was fetched.
    pub fn discard() {
        if let Ok(program) = std::env::current_exe() {
            let _ = fs::remove_file(new_file(&program));
        }
    }

    const STARTED: PCWSTR = w!("Local\\rust-eq-started");

    /// Tells the old version that this one works.
    pub fn confirm_start() {
        // SAFETY: plain calls, the handle is ours.
        unsafe {
            if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, STARTED) {
                let _ = SetEvent(*Owned::new(event));
            }
        }
    }

    /// Starts the new version if there is one, after this one has given up everything that
    /// only one of them can have.
    pub fn restart() {
        let Some(arguments) = lock(&NEXT).take() else {
            return;
        };
        let Ok(program) = std::env::current_exe() else {
            return;
        };
        // SAFETY: plain call, nobody else owns the handle.
        let event = unsafe { CreateEventW(None, true, false, STARTED).map(|e| Owned::new(e)) };
        let started = Command::new(&program).args(&arguments).spawn();
        let works = started.is_ok_and(|child| match event {
            Ok(event) => has_started(child, *event),
            Err(_) => true,
        });
        if !works && restore(&program).is_ok() {
            let arguments = arguments.iter().filter(|a| **a != UPDATED);
            let _ = Command::new(&program).arg(RESTORED).args(arguments).spawn();
        }
    }

    /// Waits until a version works or has failed.
    fn has_started(mut child: Child, event: HANDLE) -> bool {
        /// It may show an error, which takes as long as the user wants. But nothing should
        /// wait forever.
        const PATIENCE_MS: u32 = 5 * 60 * 1000;
        const ENDED: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);
        let handles = [event, HANDLE(child.as_raw_handle())];
        // SAFETY: both handles are valid until the end of the function.
        let result = unsafe { WaitForMultipleObjects(&handles, false, PATIENCE_MS) };
        // It also ends when the user has started another one meanwhile, but then without an
        // error.
        result != ENDED || child.wait().is_ok_and(|status| status.success())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        #[ignore = "needs the internet"]
        fn github_knows_the_latest_version() {
            assert!(latest().is_some_and(|latest| latest.version >= Version([1, 0, 5])));
        }

        /// To be run after each release.
        #[test]
        #[ignore = "needs the internet"]
        fn the_latest_version_can_be_installed() {
            let release = latest().unwrap();
            let get = |name| file(release.version, name, LARGEST, |_| true).unwrap();
            let program = get(PROGRAM);
            assert_eq!(Some(program.len()), release.size);
            assert!(is_genuine(release.version, &program, &get(SIGNATURE)).unwrap());
        }

        /// The first version without a signature, so it is not accepted either.
        #[test]
        #[ignore = "needs the internet"]
        fn a_version_can_be_downloaded() {
            const SIZE: usize = 47_428_096;
            let mut last = 0;
            let content = file(3, PROGRAM, SIZE + 1, |length| {
                assert!(length > last);
                last = length;
                true
            });
            let content = content.unwrap();
            assert_eq!((content.len(), last), (SIZE, SIZE));
            assert!(statement(3, &sha256(&content).unwrap()).contains("2bd1f0e996a4d9dc"));
            assert!(!is_genuine(3, &content, &[]).unwrap());
            assert!(!is_genuine(3, &content, &[1; 64]).unwrap());
            assert!(file(3, SIGNATURE, 1 << 10, |_| true).is_err());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_has_a_number_and_a_signed_program() {
        assert!(own_version() >= Version([1, 0, 5]));
        let read = |files: &str| {
            let answer = format!(r#"{{"id": 7, "tag_name": "v1.12.0", "assets": [{files}]}}"#);
            release(answer.as_bytes()).unwrap()
        };
        let program = r#"{"name": "amber-eq.exe", "size": 47}"#;
        let signature = r#"{"name": "amber-eq.exe.sig", "size": 64}"#;
        let both = format!("{program}, {signature}");
        let expected = |size| Release {
            version: Version([1, 12, 0]),
            size,
        };
        assert_eq!(read(&both), expected(Some(47)));
        for others in ["", program, signature] {
            assert_eq!(read(others), expected(None));
        }
        for other in [
            "",
            "{}",
            r#"{"tag_name": "beta"}"#,
            r#"{"tag_name": 3}"#,
            r#"{"tag_name": "v1.2"}"#,
        ] {
            assert_eq!(release(other.as_bytes()), None);
        }
    }

    #[test]
    fn versions_have_an_order() {
        let read = |text| Version::read(text).unwrap();
        let sorted = ["4", "5", "1.0.6", "1.0.10", "1.2.0", "1.10.0", "2.0.0"].map(read);
        assert!(sorted.is_sorted_by(|a, b| a < b));
        assert_eq!(read("1.0.6").to_string(), "1.0.6");
        for other in ["", "1.0", "1.0.6.1", "1.0.x", "1.0.6-beta", "1..6"] {
            assert_eq!(Version::read(other), None);
        }
    }

    /// The script that signs has to write the same.
    #[test]
    fn the_signature_covers_the_number_and_the_content() {
        let mut hash = [0xab; 32];
        hash[0] = 1;
        let expected = format!("AmberEQ v1.12.0\n01{}\n", "ab".repeat(31));
        assert_eq!(statement(Version([1, 12, 0]), &hash), expected);
    }

    #[test]
    fn the_program_is_exchanged_and_brought_back() {
        let folder = std::env::temp_dir().join(format!("eq-update-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        // Whatever the user calls it.
        let program = folder.join("amber-eq (1).exe");
        let read = |path: &Path| fs::read_to_string(path).unwrap_or_default();
        fs::write(&program, "one").unwrap();

        // Without a new file nothing changes.
        assert!(exchange(&program).is_err());
        assert_eq!(read(&program), "one");
        assert!(!old_file(&program).exists());

        for (new, old) in [("two", "one"), ("three", "two")] {
            fs::write(new_file(&program), new).unwrap();
            exchange(&program).unwrap();
            assert_eq!(read(&program), new);
            assert_eq!(read(&old_file(&program)), old);
            assert!(!new_file(&program).exists());
        }
        restore(&program).unwrap();
        assert_eq!(read(&program), "two");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(&folder).unwrap();
    }
}
