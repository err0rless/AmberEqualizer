//! The versions of this app: v1, v2 and so on.

/// Where new ones are published.
#[cfg(windows)]
pub const PAGE: &str = "https://github.com/err0rless/AmberEqualizer/releases/latest";
#[cfg(windows)]
const SERVER: &str = "api.github.com";
#[cfg(windows)]
const PATH: &str = "/repos/err0rless/AmberEqualizer/releases/latest";

/// The number of this version.
pub fn own_version() -> u32 {
    env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap_or_default()
}

/// Reads the number from what GitHub says about a release.
#[cfg(any(windows, test))]
fn number(answer: &[u8]) -> Option<u32> {
    let release: serde_json::Value = serde_json::from_slice(answer).ok()?;
    release["tag_name"]
        .as_str()?
        .strip_prefix('v')?
        .parse()
        .ok()
}

/// Asks GitHub for the number of the latest version. This can take several seconds.
#[cfg(windows)]
pub fn latest_version() -> Option<u32> {
    /// More than any release has.
    const MOST: usize = 1 << 20;
    let answer = eq_audio::internet::get(SERVER, PATH, MOST, |_| true);
    number(&answer.ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_is_in_the_tag() {
        assert!(own_version() > 0);
        assert_eq!(number(br#"{"id": 7, "tag_name": "v12"}"#), Some(12));
        for other in ["", "{}", r#"{"tag_name": "beta"}"#, r#"{"tag_name": 3}"#] {
            assert_eq!(number(other.as_bytes()), None);
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "needs the internet"]
    fn github_knows_the_latest_version() {
        assert!(latest_version().is_some_and(|latest| latest >= 2));
    }
}
