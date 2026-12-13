//! Release versions (`X.Y.Z` or `X.Y.Z-rc.N`) and the update policy.
//!
//! Stable outranks every RC of the same base version; a candidate that is not newer is never
//! offered (no downgrades; rollback is a separate, explicit action).

use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    /// `Some(n)` for `-rc.n`; `None` for a stable release.
    pub rc: Option<u32>,
}

impl Version {
    /// Parses `1.2.3`, `v1.2.3` or `1.2.3-rc.4`. Anything else is `None`.
    pub fn parse(text: &str) -> Option<Version> {
        let text = text.strip_prefix('v').unwrap_or(text);
        let (core, rc) = match text.split_once('-') {
            Some((core, pre)) => {
                let n = pre.strip_prefix("rc.")?;
                let n = number(n)?;
                if n == 0 {
                    return None;
                }
                (core, Some(n))
            }
            None => (text, None),
        };
        let mut parts = core.split('.');
        let major = number(parts.next()?)?;
        let minor = number(parts.next()?)?;
        let patch = number(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Version { major, minor, patch, rc })
    }

    pub fn is_stable(&self) -> bool {
        self.rc.is_none()
    }
}

/// Plain decimal digits only, no sign, no leading zeros, at most 6 digits.
fn number(text: &str) -> Option<u32> {
    let ok = !text.is_empty()
        && text.len() <= 6
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    if ok { text.parse().ok() } else { None }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let base = (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch));
        base.then_with(|| match (self.rc, other.rc) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => a.cmp(&b),
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        match self.rc {
            Some(n) => write!(f, "-rc.{n}"),
            None => Ok(()),
        }
    }
}

/// What to do about a published version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Newer and allowed: offer it.
    Available,
    /// Same or older: nothing to do (never a downgrade).
    UpToDate,
    /// Newer, but an RC and the user did not opt into RCs.
    PrereleaseSkipped,
}

pub fn evaluate(current: &Version, candidate: &Version, allow_rc: bool) -> Outcome {
    if candidate <= current {
        Outcome::UpToDate
    } else if !candidate.is_stable() && !allow_rc {
        Outcome::PrereleaseSkipped
    } else {
        Outcome::Available
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn parses_stable_and_rc_with_optional_v() {
        assert_eq!(v("v0.0.2"), Version { major: 0, minor: 0, patch: 2, rc: None });
        assert_eq!(v("1.2.3-rc.4").rc, Some(4));
        assert_eq!(v("0.0.2-rc.1").to_string(), "0.0.2-rc.1");
    }

    #[test]
    fn rejects_malformed_versions() {
        for bad in [
            "", "1", "1.2", "1.2.3.4", "01.2.3", "1.2.-3", "1.2.3-rc", "1.2.3-rc.0",
            "1.2.3-beta.1", "1.2.3-rc.1.2", "1.2.3+build", " 1.2.3", "1.2.x", "1.2.3-rc.01",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn stable_outranks_its_release_candidates() {
        assert!(v("0.0.2") > v("0.0.2-rc.9"));
        assert!(v("0.0.2-rc.2") > v("0.0.2-rc.1"));
        assert!(v("0.0.3-rc.1") > v("0.0.2"));
        assert!(v("0.1.0") > v("0.0.99"));
    }

    #[test]
    fn never_offers_a_downgrade_or_the_same_version() {
        assert_eq!(evaluate(&v("0.0.2"), &v("0.0.2"), true), Outcome::UpToDate);
        assert_eq!(evaluate(&v("0.0.2"), &v("0.0.1"), true), Outcome::UpToDate);
        // An installed RC newer than the latest stable is left alone.
        assert_eq!(evaluate(&v("0.0.2-rc.1"), &v("0.0.1"), false), Outcome::UpToDate);
        assert_eq!(evaluate(&v("0.0.2"), &v("0.0.2-rc.3"), true), Outcome::UpToDate);
    }

    #[test]
    fn rc_needs_opt_in_but_its_stable_release_does_not() {
        assert_eq!(evaluate(&v("0.0.1"), &v("0.0.2-rc.1"), false), Outcome::PrereleaseSkipped);
        assert_eq!(evaluate(&v("0.0.1"), &v("0.0.2-rc.1"), true), Outcome::Available);
        assert_eq!(evaluate(&v("0.0.2-rc.1"), &v("0.0.2"), false), Outcome::Available);
    }
}
