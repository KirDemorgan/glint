use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::Deserialize;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

use crate::{Result, ShellError, http};

const SITE: &str = "github.com";
const API: &str = "api.github.com";
const LATEST: &str = "/repos/KirDemorgan/glint/releases/latest";
const DOWNLOADS: &str = "https://github.com/KirDemorgan/glint/releases/download/";
/// Where a person can read about the newest release and download it.
pub const RELEASES_PAGE: &str = "https://github.com/KirDemorgan/glint/releases/latest";
const SETUP: &str = "GlintSetup.exe";
const CHECKSUMS: &str = "SHA256SUMS.txt";
const TEXT_LIMIT: usize = 1024 * 1024;
const SETUP_LIMIT: usize = 200 * 1024 * 1024;

/// A release number, ordered from older to newer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl FromStr for Version {
    type Err = ShellError;

    /// Reads `1.2.3`, with or without the `v` of a tag.
    fn from_str(text: &str) -> Result<Self> {
        let bad = || ShellError::BadRelease("the version is not a number like 1.2.3");
        let numbers = text
            .strip_prefix('v')
            .unwrap_or(text)
            .split('.')
            .map(|part| part.parse().map_err(|_| bad()))
            .collect::<Result<Vec<u32>>>()?;
        match numbers[..] {
            [major, minor, patch] => Ok(Self(major, minor, patch)),
            _ => Err(bad()),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// A published version of Glint and where its files are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    setup: String,
    checksums: String,
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

impl Release {
    /// Asks GitHub for the newest release. `None` when it is not newer than `current`.
    pub fn newer_than(current: Version) -> Result<Option<Self>> {
        let release = Self::parse(&http::get(API, LATEST, TEXT_LIMIT)?)?;
        Ok((release.version > current).then_some(release))
    }

    fn parse(json: &[u8]) -> Result<Self> {
        let answer: Answer = serde_json::from_slice(json)?;
        let file = |name: &str| {
            answer
                .assets
                .iter()
                .find(|asset| asset.name == name)
                .map(|asset| asset.browser_download_url.as_str())
                .filter(|url| url.starts_with(DOWNLOADS))
                .and_then(|url| url.strip_prefix("https://github.com"))
                .map(str::to_owned)
                .ok_or(ShellError::BadRelease("the setup file is missing"))
        };
        Ok(Self {
            version: answer.tag_name.parse()?,
            setup: file(SETUP)?,
            checksums: file(CHECKSUMS)?,
        })
    }

    /// Downloads the setup file into `folder` once its checksum matches the published one.
    pub fn download(&self, folder: &Path) -> Result<PathBuf> {
        let checksums = http::get(SITE, &self.checksums, TEXT_LIMIT)?;
        let expected = published_checksum(&String::from_utf8_lossy(&checksums))?;
        let setup = http::get(SITE, &self.setup, SETUP_LIMIT)?;
        if sha256(&setup)? != expected {
            return Err(ShellError::BadRelease("the checksum does not match"));
        }
        std::fs::create_dir_all(folder)?;
        let path = folder.join(SETUP);
        std::fs::write(&path, setup)?;
        Ok(path)
    }
}

/// The setup file's line in a `sha256sum` listing.
fn published_checksum(listing: &str) -> Result<String> {
    listing
        .lines()
        .filter_map(|line| line.split_once(char::is_whitespace))
        .find(|(_, name)| name.trim_start().trim_start_matches('*') == SETUP)
        .map(|(hash, _)| hash.to_ascii_lowercase())
        .ok_or(ShellError::BadRelease("the checksum is missing"))
}

fn sha256(data: &[u8]) -> Result<String> {
    use fmt::Write;
    let mut hash = [0u8; 32];
    // SAFETY: the output buffer is the size of a SHA-256 hash.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) }
        .ok()
        .map_err(|source| ShellError::Win32 {
            call: "BCryptHash",
            source,
        })?;
    Ok(hash.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{
        "tag_name": "v1.10.0",
        "name": "Glint 1.10.0",
        "assets": [
            {"name": "GlintSetup.exe", "browser_download_url":
             "https://github.com/KirDemorgan/glint/releases/download/v1.10.0/GlintSetup.exe"},
            {"name": "SHA256SUMS.txt", "browser_download_url":
             "https://github.com/KirDemorgan/glint/releases/download/v1.10.0/SHA256SUMS.txt"}
        ]
    }"#;

    #[test]
    fn versions_compare_by_number_and_reject_anything_else() {
        let version = |text: &str| text.parse::<Version>().unwrap();
        assert!(version("v0.10.0") > version("0.9.9"));
        assert!(version("1.0.0") > version("0.99.99"));
        assert_eq!(version("v0.2.0").to_string(), "0.2.0");
        for text in ["", "1.2", "1.2.3.4", "1.2.x", "1.2.3-beta"] {
            assert!(text.parse::<Version>().is_err(), "{text}");
        }
    }

    #[test]
    fn a_release_names_its_setup_and_checksums() {
        let release = Release::parse(ANSWER.as_bytes()).unwrap();
        assert_eq!(release.version, Version(1, 10, 0));
        assert_eq!(
            release.setup,
            "/KirDemorgan/glint/releases/download/v1.10.0/GlintSetup.exe"
        );
        assert!(release.checksums.ends_with("/SHA256SUMS.txt"));
    }

    #[test]
    fn files_from_elsewhere_or_missing_ones_are_refused() {
        for (from, to) in [
            (
                "https://github.com/KirDemorgan",
                "https://github.com/someone",
            ),
            ("https://github.com", "http://github.com"),
            ("https://github.com", "https://github.com.example.org"),
            ("GlintSetup.exe", "Other.exe"),
        ] {
            let answer = ANSWER.replace(from, to);
            assert!(
                matches!(
                    Release::parse(answer.as_bytes()),
                    Err(ShellError::BadRelease(_))
                ),
                "{to}"
            );
        }
        assert!(matches!(
            Release::parse(b"not json"),
            Err(ShellError::Json(_))
        ));
    }

    #[test]
    fn checksums_are_found_by_file_name_and_computed_the_same_way() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(b"abc").unwrap(), abc);
        let listing = format!(
            "00ff  Other.exe\r\n{}  GlintSetup.exe\r\n",
            abc.to_uppercase()
        );
        assert_eq!(published_checksum(&listing).unwrap(), abc);
        assert_eq!(
            published_checksum("AB *GlintSetup.exe").unwrap(),
            "ab",
            "the binary mark"
        );
        assert!(published_checksum("00ff  Other.exe").is_err());
    }
}
