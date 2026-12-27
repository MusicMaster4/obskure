//! Update manifests: minisign signature, channel, strictly newer version,
//! and the installer's size and SHA-256.

use crate::error::{Error, Result};
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fmt;
use std::io::Read;
use std::str::FromStr;
use subtle::ConstantTimeEq;

const MAX_MANIFEST: usize = 64 * 1024;
const MAX_INSTALLER: u64 = 512 * 1024 * 1024;
const TESTING: &str = "-testing.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Stable,
    Testing,
}

/// `X.Y.Z` on stable, `X.Y.Z-testing.N` on testing. Ordered like semver:
/// a testing build comes before the release of the same number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub testing: Option<u32>,
}

impl Version {
    pub fn channel(&self) -> Channel {
        if self.testing.is_some() {
            Channel::Testing
        } else {
            Channel::Stable
        }
    }
}

fn number(s: &str) -> Option<u32> {
    let canonical =
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'));
    canonical.then(|| s.parse().ok()).flatten()
}

impl FromStr for Version {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let bad = Error::Invalid("version");
        let (core, testing) = match s.split_once(TESTING) {
            Some((core, n)) => (core, Some(number(n).ok_or(bad)?)),
            None => (s, None),
        };
        let parts: Vec<&str> = core.split('.').collect();
        let [major, minor, patch] = parts.as_slice() else {
            return Err(bad);
        };
        Ok(Version {
            major: number(major).ok_or(bad)?,
            minor: number(minor).ok_or(bad)?,
            patch: number(patch).ok_or(bad)?,
            testing,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(n) = self.testing {
            write!(f, "{TESTING}{n}")?;
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.testing, other.testing) {
                (None, None) => Ordering::Equal,
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(a), Some(b)) => a.cmp(&b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installer {
    pub name: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

/// A verified `release.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub version: Version,
    pub channel: Channel,
    pub tag: String,
    pub notes: String,
    pub pub_date: String,
    pub installer: Installer,
}

#[derive(Deserialize)]
struct RawManifest {
    version: String,
    channel: Channel,
    tag: String,
    notes: String,
    pub_date: String,
    installer: RawInstaller,
}

#[derive(Deserialize)]
struct RawInstaller {
    name: String,
    size: u64,
    sha256: String,
}

/// Checks `release.json` against `release.json.sig` and the compiled-in
/// minisign `public_key`. Returns `None` when the signed release is not newer
/// than `current`, so an old release cannot be replayed.
pub fn verify_manifest(
    json: &[u8],
    signature: &str,
    public_key: &str,
    channel: Channel,
    current: &Version,
) -> Result<Option<Manifest>> {
    let key = PublicKey::from_base64(public_key).map_err(|_| Error::Invalid("public key"))?;
    let sig = Signature::decode(signature).map_err(|_| Error::BadSignature)?;
    // Legacy (not prehashed) signatures are refused.
    key.verify(json, &sig, false)
        .map_err(|_| Error::BadSignature)?;
    let manifest = parse_manifest(json)?;
    check_manifest(manifest, channel, current)
}

fn parse_manifest(json: &[u8]) -> Result<Manifest> {
    if json.len() > MAX_MANIFEST {
        return Err(Error::Invalid("manifest size"));
    }
    let raw: RawManifest = serde_json::from_slice(json).map_err(|_| Error::Invalid("manifest"))?;
    let sha256 = data_encoding::HEXLOWER_PERMISSIVE
        .decode(raw.installer.sha256.as_bytes())
        .ok()
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .ok_or(Error::Invalid("installer sha256"))?;
    Ok(Manifest {
        version: raw.version.parse()?,
        channel: raw.channel,
        tag: raw.tag,
        notes: raw.notes,
        pub_date: raw.pub_date,
        installer: Installer {
            name: raw.installer.name,
            size: raw.installer.size,
            sha256,
        },
    })
}

fn check_manifest(m: Manifest, channel: Channel, current: &Version) -> Result<Option<Manifest>> {
    if m.channel != channel || m.version.channel() != channel {
        return Err(Error::Invalid("channel"));
    }
    let name = &m.installer.name;
    let plain_name = !name.is_empty()
        && name.len() <= 255
        && name.to_ascii_lowercase().ends_with(".exe")
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if !plain_name {
        return Err(Error::Invalid("installer name"));
    }
    if m.installer.size == 0 || m.installer.size > MAX_INSTALLER {
        return Err(Error::Invalid("installer size"));
    }
    Ok((m.version > *current).then_some(m))
}

/// Reads the installer from a file the caller holds open and unshared, and
/// checks it is exactly the size and hash the signed manifest names.
pub fn verify_installer(installer: &Installer, file: impl Read) -> Result<()> {
    let mut hasher = Sha256::new();
    let mut limited = file.take(installer.size + 1);
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = limited.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        hasher.update(&buf[..n]);
    }
    if total != installer.size {
        return Err(Error::BadSignature);
    }
    let digest: [u8; 32] = hasher.finalize().into();
    if bool::from(digest.ct_eq(&installer.sha256)) {
        Ok(())
    } else {
        Err(Error::BadSignature)
    }
}

#[cfg(test)]
mod fixtures;

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    fn v(s: &str) -> Version {
        s.parse().unwrap()
    }

    #[test]
    fn versions_parse_strictly() {
        assert_eq!(
            v("1.2.3"),
            Version {
                major: 1,
                minor: 2,
                patch: 3,
                testing: None
            }
        );
        assert_eq!(
            v("0.10.0-testing.7"),
            Version {
                major: 0,
                minor: 10,
                patch: 0,
                testing: Some(7)
            }
        );
        assert_eq!(v("1.2.3-testing.12").to_string(), "1.2.3-testing.12");
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.02.3",
            "1.2.03",
            "1.2.3-testing.",
            "1.2.3-testing.01",
            "1.2.3-beta.1",
            "1.2.3-testing.1.2",
            "v1.2.3",
            " 1.2.3",
            "1.2.3 ",
            "1.-2.3",
            "1.2.3-testing.-1",
            "4294967296.0.0",
            "+1.2.3",
        ] {
            assert!(bad.parse::<Version>().is_err(), "{bad}");
        }
    }

    #[test]
    fn versions_order() {
        let ordered = [
            "0.9.9",
            "0.10.0-testing.1",
            "0.10.0-testing.2",
            "0.10.0-testing.10",
            "0.10.0",
            "0.10.1-testing.1",
            "0.10.1",
            "1.0.0",
            "1.0.10",
            "1.1.0",
            "10.0.0",
        ];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
        assert_eq!(v("1.2.3").cmp(&v("1.2.3")), Ordering::Equal);
    }

    #[test]
    fn accepts_signed_newer_release() {
        let m = verify_manifest(
            STABLE_NEW.as_bytes(),
            STABLE_NEW_SIG,
            PUBLIC_KEY,
            Channel::Stable,
            &v("1.1.0"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(m.version, v("1.2.0"));
        assert_eq!(m.installer.size, 28);
        assert_eq!(m.installer.name, "Obskure_1.2.0_x64-setup.exe");
        verify_installer(&m.installer, INSTALLER).unwrap();
        let t = verify_manifest(
            TESTING_NEW.as_bytes(),
            TESTING_NEW_SIG,
            PUBLIC_KEY,
            Channel::Testing,
            &v("1.2.0-testing.2"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(t.version, v("1.2.0-testing.3"));
    }

    #[test]
    fn refuses_replay_and_same_version() {
        let check = |sig_json: &str, sig: &str, current: &str| {
            verify_manifest(
                sig_json.as_bytes(),
                sig,
                PUBLIC_KEY,
                Channel::Stable,
                &v(current),
            )
        };
        assert_eq!(check(STABLE_OLD, STABLE_OLD_SIG, "1.1.0").unwrap(), None);
        assert_eq!(check(STABLE_NEW, STABLE_NEW_SIG, "1.2.0").unwrap(), None);
        let t = verify_manifest(
            TESTING_NEW.as_bytes(),
            TESTING_NEW_SIG,
            PUBLIC_KEY,
            Channel::Testing,
            &v("1.2.0-testing.3"),
        );
        assert_eq!(t.unwrap(), None);
    }

    #[test]
    fn refuses_bad_signatures() {
        let current = v("1.0.0");
        let run = |json: &[u8], sig: &str, key: &str| {
            verify_manifest(json, sig, key, Channel::Stable, &current)
        };
        assert_eq!(
            run(STABLE_NEW.as_bytes(), STABLE_NEW_SIG, OTHER_KEY).unwrap_err(),
            Error::BadSignature
        );
        assert_eq!(
            run(STABLE_NEW.as_bytes(), STABLE_OLD_SIG, PUBLIC_KEY).unwrap_err(),
            Error::BadSignature
        );
        assert_eq!(
            run(STABLE_NEW.as_bytes(), "", PUBLIC_KEY).unwrap_err(),
            Error::BadSignature
        );
        assert_eq!(
            run(STABLE_NEW.as_bytes(), STABLE_NEW_SIG, "not a key").unwrap_err(),
            Error::Invalid("public key")
        );
        let mut tampered = STABLE_NEW.as_bytes().to_vec();
        for i in [0, 20, tampered.len() / 2, tampered.len() - 1] {
            tampered[i] ^= 1;
            assert_eq!(
                run(&tampered, STABLE_NEW_SIG, PUBLIC_KEY).unwrap_err(),
                Error::BadSignature,
                "byte {i}"
            );
            tampered[i] ^= 1;
        }
        let comment = STABLE_NEW_SIG.replace("timestamp:1767000000", "timestamp:1767000001");
        assert_eq!(
            run(STABLE_NEW.as_bytes(), &comment, PUBLIC_KEY).unwrap_err(),
            Error::BadSignature
        );
    }

    #[test]
    fn refuses_other_channel() {
        let wrong = verify_manifest(
            TESTING_NEW.as_bytes(),
            TESTING_NEW_SIG,
            PUBLIC_KEY,
            Channel::Stable,
            &v("1.0.0"),
        );
        assert_eq!(wrong.unwrap_err(), Error::Invalid("channel"));
        let wrong = verify_manifest(
            STABLE_NEW.as_bytes(),
            STABLE_NEW_SIG,
            PUBLIC_KEY,
            Channel::Testing,
            &v("1.0.0-testing.1"),
        );
        assert_eq!(wrong.unwrap_err(), Error::Invalid("channel"));
    }

    fn manifest_json(version: &str, channel: &str, name: &str, size: u64, sha: &str) -> String {
        serde_json::json!({
            "version": version,
            "channel": channel,
            "tag": format!("v{version}"),
            "notes": "",
            "pub_date": "",
            "installer": {"name": name, "size": size, "sha256": sha},
        })
        .to_string()
    }

    #[test]
    fn checks_fields_after_signature() {
        let sha = "02845f64d87b399f77af435c44db00a6741a504c9ae23c7dcb783f5f467f3dcc";
        let current = v("1.0.0");
        let check = |json: String| {
            parse_manifest(json.as_bytes())
                .and_then(|m| check_manifest(m, Channel::Stable, &current))
        };
        assert!(
            check(manifest_json("1.1.0", "stable", "Obskure.exe", 10, sha))
                .unwrap()
                .is_some()
        );
        assert_eq!(
            check(manifest_json(
                "1.1.0-testing.1",
                "stable",
                "Obskure.exe",
                10,
                sha
            ))
            .unwrap_err(),
            Error::Invalid("channel")
        );
        assert_eq!(
            check(manifest_json("1.1.0", "beta", "Obskure.exe", 10, sha)).unwrap_err(),
            Error::Invalid("manifest")
        );
        assert_eq!(
            check(manifest_json("1.1", "stable", "Obskure.exe", 10, sha)).unwrap_err(),
            Error::Invalid("version")
        );
        for name in [
            "..\\evil.exe",
            "dir/evil.exe",
            "evil.msi",
            "",
            ".exe",
            "a b.exe",
            "C:evil.exe",
        ] {
            assert_eq!(
                check(manifest_json("1.1.0", "stable", name, 10, sha)).unwrap_err(),
                Error::Invalid("installer name"),
                "{name}"
            );
        }
        assert_eq!(
            check(manifest_json("1.1.0", "stable", "a.exe", 0, sha)).unwrap_err(),
            Error::Invalid("installer size")
        );
        assert_eq!(
            check(manifest_json("1.1.0", "stable", "a.exe", 10, &sha[2..])).unwrap_err(),
            Error::Invalid("installer sha256")
        );
        assert_eq!(
            check(manifest_json("1.1.0", "stable", "a.exe", 10, "zz")).unwrap_err(),
            Error::Invalid("installer sha256")
        );
    }

    #[test]
    fn installer_size_and_hash() {
        let m = verify_manifest(
            STABLE_NEW.as_bytes(),
            STABLE_NEW_SIG,
            PUBLIC_KEY,
            Channel::Stable,
            &v("1.0.0"),
        )
        .unwrap()
        .unwrap();
        let mut longer = INSTALLER.to_vec();
        longer.push(0);
        assert_eq!(
            verify_installer(&m.installer, &longer[..]).unwrap_err(),
            Error::BadSignature
        );
        assert_eq!(
            verify_installer(&m.installer, &INSTALLER[1..]).unwrap_err(),
            Error::BadSignature
        );
        let mut flipped = INSTALLER.to_vec();
        flipped[3] ^= 1;
        assert_eq!(
            verify_installer(&m.installer, &flipped[..]).unwrap_err(),
            Error::BadSignature
        );
    }
}
