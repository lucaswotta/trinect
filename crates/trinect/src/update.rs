//! Updates from the GitHub releases: which release is newer, the check of
//! what was downloaded, and how this copy of the app takes it.
//!
//! Each release carries `SHA256SUMS.txt` and `SHA256SUMS.txt.sig`, the
//! Ed25519 signature of the sums made by the release workflow with a key
//! kept out of the repository. A package is used only when that signature
//! verifies with the public key built in here and its SHA-256 is the one
//! listed: neither GitHub nor the network can hand over something else.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui;
use serde::{Deserialize, Serialize};
use sha2::Digest;

use crate::i18n::t;

/// The key of `packaging/update-signing.pub.pem`, raw.
const PUBLIC_KEY: [u8; 32] = [
    0x61, 0xa2, 0x48, 0xc9, 0xba, 0x8f, 0xd0, 0xec, 0x41, 0x76, 0xdb, 0x04, 0xa9, 0xec, 0xf3, 0x5d, 0xe0,
    0x32, 0x0b, 0xb7, 0x73, 0xb3, 0x7f, 0x56, 0xce, 0xad, 0xa3, 0xcb, 0xd0, 0x9d, 0xce, 0xfd,
];

const RELEASES: &str = "https://api.github.com/repos/lucaswotta/trinect/releases?per_page=30";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const SUMS: &str = "SHA256SUMS.txt";
const SIGNATURE: &str = "SHA256SUMS.txt.sig";
/// Larger than any package of the app; a bigger download is refused.
const PACKAGE_LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    /// Also the versions with a hyphen, as `1.1.0-beta.1`.
    Pre,
}

/// A SemVer version: numbers compared as numbers, and a version with a
/// pre-release part before the same version without it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    numbers: [u64; 3],
    pre: Vec<String>,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_start_matches('v');
        let text = text.split('+').next()?;
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, pre.split('.').map(str::to_owned).collect()),
            None => (text, Vec::new()),
        };
        let mut numbers = core.split('.').map(|part| part.parse().ok());
        let parsed = [numbers.next()??, numbers.next()??, numbers.next()??];
        if numbers.next().is_some() {
            return None;
        }
        Some(Self { numbers: parsed, pre })
    }

    pub fn is_pre(&self) -> bool {
        !self.pre.is_empty()
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        self.numbers.cmp(&other.numbers).then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => {
                for (a, b) in self.pre.iter().zip(&other.pre) {
                    let order = match (a.parse::<u64>(), b.parse::<u64>()) {
                        (Ok(a), Ok(b)) => a.cmp(&b),
                        (Ok(_), Err(_)) => Ordering::Less,
                        (Err(_), Ok(_)) => Ordering::Greater,
                        (Err(_), Err(_)) => a.cmp(b),
                    };
                    if order != Ordering::Equal {
                        return order;
                    }
                }
                self.pre.len().cmp(&other.pre.len())
            }
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    /// The release text, the version's section of the changelog.
    pub notes: String,
    pub page: String,
    pub assets: Vec<Asset>,
}

impl Release {
    fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }
}

/// The newest release of the channel that is newer than `current`, from
/// the answer of the GitHub API.
pub fn newest(releases: &serde_json::Value, current: &str, channel: Channel) -> Option<Release> {
    let current = Version::parse(current)?;
    releases
        .as_array()?
        .iter()
        .filter(|release| !release["draft"].as_bool().unwrap_or(false))
        .filter_map(|release| {
            let tag = release["tag_name"].as_str()?;
            let version = Version::parse(tag)?;
            let wanted = channel == Channel::Pre || !version.is_pre();
            (wanted && version > current).then_some((version, release))
        })
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .map(|(_, release)| Release {
            version: release["tag_name"].as_str().unwrap_or_default().trim_start_matches('v').to_owned(),
            notes: release["body"].as_str().unwrap_or_default().trim().to_owned(),
            page: release["html_url"].as_str().unwrap_or_default().to_owned(),
            assets: release["assets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|asset| {
                    Some(Asset {
                        name: asset["name"].as_str()?.to_owned(),
                        url: asset["browser_download_url"].as_str()?.to_owned(),
                    })
                })
                .collect(),
        })
}

/// How this copy was installed, which decides what an update does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Format {
    /// The file the AppImage runtime names in `APPIMAGE`: replaced in place.
    AppImage(PathBuf),
    /// From the .deb: the package manager installs the new one.
    Deb,
    /// The Windows installer: the new installer runs over it.
    Installer,
    /// The .tar.gz, the portable .zip, or a build from source: the release
    /// page is opened.
    Manual,
}

impl Format {
    pub fn detect() -> Self {
        let exe = std::env::current_exe().ok();
        let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
        detect(exe.as_deref(), appimage, Path::new("/var/lib/dpkg/info/trinect.list"))
    }

    pub fn label(&self) -> String {
        match self {
            Self::AppImage(_) => t!("update-format-appimage"),
            Self::Deb => t!("update-format-deb"),
            Self::Installer => t!("update-format-installer"),
            Self::Manual => t!("update-format-manual"),
        }
    }

    /// The package of `version` this format takes, as the release
    /// workflow names it.
    fn package(&self, version: &str) -> Option<String> {
        match self {
            Self::AppImage(_) => Some(format!("trinect-{version}-x86_64.AppImage")),
            Self::Deb => Some(format!("trinect_{version}_amd64.deb")),
            Self::Installer => Some(format!("trinect-{version}-windows-x86_64-setup.exe")),
            Self::Manual => None,
        }
    }
}

fn detect(exe: Option<&Path>, appimage: Option<PathBuf>, dpkg_list: &Path) -> Format {
    if cfg!(target_os = "linux")
        && let Some(appimage) = appimage.filter(|path| path.is_file())
    {
        return Format::AppImage(appimage);
    }
    let Some(exe) = exe else { return Format::Manual };
    if cfg!(target_os = "linux") && exe == Path::new("/usr/bin/trinect") && dpkg_list.is_file() {
        return Format::Deb;
    }
    // Inno Setup leaves its uninstaller beside the executable.
    if cfg!(windows) && exe.parent().is_some_and(|dir| dir.join("unins000.exe").is_file()) {
        return Format::Installer;
    }
    Format::Manual
}

/// The SHA-256 listed for `name` in a `sha256sum` file.
fn listed_hash(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.split_once(char::is_whitespace)?;
        (file.trim_start().trim_start_matches('*') == name).then(|| hash.to_ascii_lowercase())
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The package is the one the release signed: the signature of the sums
/// verifies with `key`, and the sums list the package's hash.
fn verify(package: &[u8], name: &str, sums: &[u8], signature: &[u8], key: &[u8; 32]) -> Result<(), String> {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(sums, signature)
        .map_err(|_| t!("update-bad-signature"))?;
    let sums = std::str::from_utf8(sums).map_err(|_| t!("update-bad-signature"))?;
    let listed = listed_hash(sums, name).ok_or_else(|| t!("update-not-listed", name = name))?;
    if listed != sha256_hex(package) {
        return Err(t!("update-bad-hash", name = name));
    }
    Ok(())
}

/// What the update screen shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading(Release),
    /// Downloaded and checked: what is left to do.
    Ready(Release, Done),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Done {
    /// The AppImage was replaced; the app restarts into it.
    Restart(PathBuf),
    /// The installer is saved; running it closes the app.
    Installer(PathBuf),
    /// The .deb is saved; the command installs it.
    Command(String),
}

/// One updater per process, shared by the settings and the start check.
#[derive(Clone, Default)]
pub struct Updater(Arc<Mutex<State>>);

impl Updater {
    pub fn global() -> &'static Updater {
        static UPDATER: std::sync::OnceLock<Updater> = std::sync::OnceLock::new();
        UPDATER.get_or_init(Updater::default)
    }

    pub fn state(&self) -> State {
        self.0.lock().map(|state| state.clone()).unwrap_or_default()
    }

    fn set(&self, ctx: &egui::Context, state: State) {
        if let Ok(mut held) = self.0.lock() {
            *held = state;
        }
        ctx.request_repaint();
    }

    fn busy(&self) -> bool {
        matches!(self.state(), State::Checking | State::Downloading(_))
    }

    /// Asks GitHub for a newer release, on a thread of its own.
    pub fn check(&self, ctx: &egui::Context, channel: Channel) {
        if self.busy() {
            return;
        }
        self.set(ctx, State::Checking);
        let (updater, ctx) = (self.clone(), ctx.clone());
        std::thread::spawn(move || {
            let state = match crate::http::get_json(RELEASES) {
                Ok(releases) => match newest(&releases, CURRENT, channel) {
                    Some(release) => State::Available(release),
                    None => State::UpToDate,
                },
                Err(error) => State::Failed(error),
            };
            log::info!("update: {state:?}");
            updater.set(&ctx, state);
        });
    }

    /// Downloads the package of this format, checks it and puts it in place.
    pub fn download(&self, ctx: &egui::Context, release: Release, format: Format) {
        if self.busy() {
            return;
        }
        self.set(ctx, State::Downloading(release.clone()));
        let (updater, ctx) = (self.clone(), ctx.clone());
        std::thread::spawn(move || {
            let state = match fetch(&release, &format) {
                Ok(done) => State::Ready(release, done),
                Err(error) => {
                    log::warn!("update {}: {error}", release.version);
                    State::Failed(error)
                }
            };
            updater.set(&ctx, state);
        });
    }
}

fn fetch(release: &Release, format: &Format) -> Result<Done, String> {
    let name = format.package(&release.version).ok_or_else(|| t!("update-manual"))?;
    let missing = |name: &str| t!("update-not-listed", name = name);
    let package = release.asset(&name).ok_or_else(|| missing(&name))?;
    let sums = release.asset(SUMS).ok_or_else(|| missing(SUMS))?;
    let signature = release.asset(SIGNATURE).ok_or_else(|| missing(SIGNATURE))?;
    let sums = crate::http::get_bytes(&sums.url, 1024 * 1024)?;
    let signature = crate::http::get_bytes(&signature.url, 1024)?;
    let bytes = crate::http::get_bytes(&package.url, PACKAGE_LIMIT)?;
    verify(&bytes, &name, &sums, &signature, &PUBLIC_KEY)?;
    place(format, &name, &bytes)
}

/// Puts a checked package where its format takes it.
fn place(format: &Format, name: &str, bytes: &[u8]) -> Result<Done, String> {
    let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    match format {
        Format::AppImage(path) => {
            // Beside the old one and renamed over it: a crash in between
            // leaves the old AppImage whole.
            let next = path.with_extension("AppImage.new");
            std::fs::write(&next, bytes).map_err(|error| failed(&next, error))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755))
                    .map_err(|error| failed(&next, error))?;
            }
            std::fs::rename(&next, path).map_err(|error| failed(path, error))?;
            Ok(Done::Restart(path.clone()))
        }
        Format::Deb | Format::Installer => {
            let dir = directories::UserDirs::new()
                .and_then(|dirs| dirs.download_dir().map(Path::to_path_buf))
                .unwrap_or_else(std::env::temp_dir);
            let file = dir.join(name);
            std::fs::write(&file, bytes).map_err(|error| failed(&file, error))?;
            Ok(match format {
                Format::Deb => Done::Command(format!("sudo apt install '{}'", file.display())), // shell
                _ => Done::Installer(file),
            })
        }
        Format::Manual => Err(t!("update-manual")),
    }
}

/// Starts what was downloaded; the caller closes the app after it.
pub fn launch(done: &Done) -> Result<(), String> {
    let (program, args): (&Path, &[&str]) = match done {
        Done::Restart(path) => (path, &[]),
        // `/SP-` skips the "This will install" question.
        Done::Installer(path) => (path, &["/SP-"]),
        Done::Command(_) => return Ok(()),
    };
    std::process::Command::new(program)
        .args(args)
        .spawn()
        .map(drop)
        .map_err(|error| format!("{}: {error}", program.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
    }

    #[test]
    fn versions_order_as_semver() {
        let v = |text| Version::parse(text).unwrap();
        assert!(v("1.0.0") > v("0.0.1-beta"));
        assert!(v("1.0.0") > v("1.0.0-rc.1"));
        assert!(v("1.0.0-rc.2") > v("1.0.0-rc.1"));
        assert!(v("1.0.0-rc.10") > v("1.0.0-rc.2"), "numbers as numbers");
        assert!(v("1.0.0-beta") > v("1.0.0-alpha.1"));
        assert!(v("1.0.0-alpha.1") > v("1.0.0-alpha"));
        assert!(v("1.10.0") > v("1.9.9"));
        assert_eq!(v("v1.2.3+build.5"), v("1.2.3"));
        assert!(Version::parse("1.2").is_none());
        assert!(Version::parse("1.2.3.4").is_none());
        assert!(Version::parse("latest").is_none());
    }

    #[test]
    fn the_newest_release_of_the_channel_is_offered() {
        let releases = serde_json::json!([
            {"tag_name": "v1.1.0-beta.1", "prerelease": true, "draft": false, "body": "beta", "html_url": "p/b", "assets": []},
            {"tag_name": "v1.0.1", "prerelease": false, "draft": false, "body": " fixes \n", "html_url": "p/1",
             "assets": [{"name": "SHA256SUMS.txt", "browser_download_url": "u/sums"}]},
            {"tag_name": "v2.0.0", "draft": true, "assets": []},
            {"tag_name": "v1.0.0", "prerelease": false, "draft": false, "assets": []}
        ]);
        let stable = newest(&releases, "1.0.0", Channel::Stable).unwrap();
        assert_eq!((stable.version.as_str(), stable.notes.as_str()), ("1.0.1", "fixes"));
        assert_eq!(stable.asset("SHA256SUMS.txt").unwrap().url, "u/sums");
        assert_eq!(newest(&releases, "1.0.0", Channel::Pre).unwrap().version, "1.1.0-beta.1");
        assert_eq!(newest(&releases, "1.0.1", Channel::Stable), None, "a draft is never offered");
        assert_eq!(newest(&releases, "0.0.1-beta", Channel::Stable).unwrap().version, "1.0.1");
        assert_eq!(newest(&serde_json::json!({"message": "rate limit"}), "1.0.0", Channel::Stable), None);
    }

    #[test]
    fn a_package_is_used_only_when_signed_and_listed() {
        // Signed with a test key by `openssl pkeyutl -sign -rawin`.
        let key: [u8; 32] =
            hex("b36f120cac82e453ce79d43aad5ea13c0a2f6bbcca8e2626bf64d8ae1ce77aec").try_into().unwrap();
        let signature = hex("9a15d5b66f1168a4bb66930d9938df00b3872adca46ab676fd2e7fe584fb1ded\
             02e55a937840bb5fb656d7d19afd95cc72b1229bc5eaf736454b2545af6efa02");
        let name = "trinect-9.9.9-x86_64.AppImage";
        let sums = format!("aaaa  {name}\n");
        // The signature holds, but "aaaa" is not the package's hash.
        let error = verify(b"package", name, sums.as_bytes(), &signature, &key).unwrap_err();
        assert_eq!(error, t!("update-bad-hash", name = name));
        // Sums changed after signing: refused before any hash is read.
        let changed = format!("{}  {name}\n", sha256_hex(b"package"));
        let error = verify(b"package", name, changed.as_bytes(), &signature, &key).unwrap_err();
        assert_eq!(error, t!("update-bad-signature"));
        let error = verify(b"package", "other.deb", sums.as_bytes(), &signature, &key).unwrap_err();
        assert_eq!(error, t!("update-not-listed", name = "other.deb"));
        // The release key is not the test key.
        assert!(verify(b"package", name, sums.as_bytes(), &signature, &PUBLIC_KEY).is_err());
    }

    #[test]
    fn listed_hashes_read_both_sha256sum_forms() {
        let sums = "ABC123  trinect.deb\ndef456 *trinect.exe\n";
        assert_eq!(listed_hash(sums, "trinect.deb").as_deref(), Some("abc123"));
        assert_eq!(listed_hash(sums, "trinect.exe").as_deref(), Some("def456"));
        assert_eq!(listed_hash(sums, "trinect"), None);
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn the_built_in_key_is_the_one_in_packaging() {
        let pem = include_str!("../../../packaging/update-signing.pub.pem");
        let body: String = pem.lines().filter(|line| !line.starts_with("-----")).collect();
        let der = base64_decode(&body);
        // SubjectPublicKeyInfo of Ed25519: 12 bytes of header, then the key.
        assert_eq!(der.len(), 44);
        assert_eq!(der[12..], PUBLIC_KEY);
    }

    fn base64_decode(text: &str) -> Vec<u8> {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut bits = 0u32;
        let mut count = 0;
        let mut out = Vec::new();
        for byte in text.bytes().filter(|byte| *byte != b'=') {
            let value = ALPHABET.iter().position(|c| *c == byte).unwrap() as u32;
            bits = (bits << 6) | value;
            count += 6;
            if count >= 8 {
                count -= 8;
                out.push((bits >> count) as u8);
            }
        }
        out
    }

    #[test]
    fn the_format_follows_how_the_app_was_installed() {
        let dir = std::env::temp_dir().join(format!("trinect-format-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let appimage = dir.join("Trinect.AppImage");
        std::fs::write(&appimage, "").unwrap();
        let no_dpkg = dir.join("missing.list");
        let exe = Path::new("/tmp/.mount_x/usr/bin/trinect");
        if cfg!(target_os = "linux") {
            assert_eq!(detect(Some(exe), Some(appimage.clone()), &no_dpkg), Format::AppImage(appimage));
            let list = dir.join("trinect.list");
            std::fs::write(&list, "").unwrap();
            assert_eq!(detect(Some(Path::new("/usr/bin/trinect")), None, &list), Format::Deb);
            assert_eq!(detect(Some(Path::new("/usr/bin/trinect")), None, &no_dpkg), Format::Manual);
        }
        assert_eq!(detect(Some(&dir.join("trinect")), None, &no_dpkg), Format::Manual);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn packages_are_named_as_the_release_workflow_names_them() {
        assert_eq!(Format::Deb.package("1.0.1").unwrap(), "trinect_1.0.1_amd64.deb");
        assert_eq!(Format::Installer.package("1.0.1").unwrap(), "trinect-1.0.1-windows-x86_64-setup.exe");
        let appimage = Format::AppImage(PathBuf::from("/x"));
        assert_eq!(appimage.package("1.0.1").unwrap(), "trinect-1.0.1-x86_64.AppImage");
        assert_eq!(Format::Manual.package("1.0.1"), None);
    }
}
