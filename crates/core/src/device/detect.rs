//! Finding connected readers: mounted USB mass-storage volumes recognised by
//! their marker folders (`.kobo`, Kindle `documents` + `system`…), plus
//! profiles with a fixed `path`.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::DeviceProfile;

/// File systems readers use over USB mass storage.
const REMOVABLE_FILE_SYSTEMS: [&str; 6] = ["vfat", "exfat", "msdos", "fuseblk", "ntfs", "ntfs3"];
/// Where desktops mount removable volumes.
const MOUNT_PREFIXES: [&str; 3] = ["/media/", "/run/media/", "/mnt/"];

/// A connected (or configured) reader.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Device {
    /// Stable identifier used to remember what was sent: `profile:label`.
    pub key: String,
    /// Volume name (the mount point's last component).
    pub label: String,
    /// Mount point.
    pub root: PathBuf,
    /// Matching profile.
    pub profile: DeviceProfile,
}

impl Device {
    /// A device mounted at `root` with `profile`.
    #[must_use]
    pub fn new(root: PathBuf, profile: DeviceProfile) -> Self {
        let label = root.file_name().map_or_else(
            || root.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        Self {
            key: format!("{}:{label}", profile.name),
            label,
            root,
            profile,
        }
    }

    /// Folder receiving the books.
    #[must_use]
    pub fn books_folder(&self) -> PathBuf {
        if self.profile.folder.is_empty() {
            self.root.clone()
        } else {
            self.root.join(&self.profile.folder)
        }
    }

    /// Bytes available on the reader now ([`free_space`](super::free_space)
    /// of its books folder); `None` when the system cannot tell. Asked
    /// every time: it changes with each copy.
    #[must_use]
    pub fn free_space(&self) -> Option<u64> {
        super::free_space(&self.books_folder())
    }
}

/// Profiles to match, user profiles first; a user profile named like a
/// preset replaces it.
#[must_use]
pub fn effective_profiles(user: &[DeviceProfile]) -> Vec<DeviceProfile> {
    let mut profiles = user.to_vec();
    profiles.extend(
        DeviceProfile::presets()
            .into_iter()
            .filter(|preset| user.iter().all(|profile| profile.name != preset.name)),
    );
    profiles
}

/// Connected readers: mounted volumes matched against `profiles` (user
/// profiles before presets), then profiles with an existing fixed `path`.
#[must_use]
pub fn detect(user_profiles: &[DeviceProfile]) -> Vec<Device> {
    detect_in(&mount_points(), &effective_profiles(user_profiles))
}

/// [`detect`] over the given mount points.
#[must_use]
pub fn detect_in(mount_points: &[PathBuf], profiles: &[DeviceProfile]) -> Vec<Device> {
    let mut devices: Vec<Device> = Vec::new();
    for profile in profiles {
        if let Some(path) = &profile.path
            && path.is_dir()
        {
            devices.push(Device::new(path.clone(), profile.clone()));
        }
    }
    for root in mount_points {
        if devices.iter().any(|device| &device.root == root) {
            continue;
        }
        let matched = profiles.iter().find(|profile| {
            profile.path.is_none()
                && !profile.markers.is_empty()
                && profile
                    .markers
                    .iter()
                    .all(|marker| root.join(marker).exists())
        });
        if let Some(profile) = matched {
            log::info!("found {} at {}", profile.name, root.display());
            devices.push(Device::new(root.clone(), profile.clone()));
        }
    }
    devices
}

/// Mount points that may be readers.
#[must_use]
pub fn mount_points() -> Vec<PathBuf> {
    if cfg!(target_os = "linux") {
        fs::read_to_string("/proc/self/mountinfo")
            .map(|content| parse_mountinfo(&content))
            .unwrap_or_default()
    } else if cfg!(target_os = "macos") {
        list_dirs(Path::new("/Volumes"))
    } else if cfg!(windows) {
        ('D'..='Z')
            .map(|letter| PathBuf::from(format!("{letter}:\\")))
            .filter(|root| root.is_dir())
            .collect()
    } else {
        Vec::new()
    }
}

/// Removable-looking mount points from `/proc/self/mountinfo`: a removable
/// file system type, or a desktop mount folder.
fn parse_mountinfo(content: &str) -> Vec<PathBuf> {
    content
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(' ').collect();
            let mount_point = unescape(fields.get(4)?);
            // Optional fields end with "-", then the file system type.
            let separator = fields.iter().position(|field| *field == "-")?;
            let file_system = fields.get(separator + 1)?;
            let removable = REMOVABLE_FILE_SYSTEMS.contains(file_system)
                || MOUNT_PREFIXES
                    .iter()
                    .any(|prefix| mount_point.starts_with(prefix));
            removable.then(|| PathBuf::from(mount_point))
        })
        .collect()
}

/// Decodes the octal escapes of mountinfo (`\040` for a space).
fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let octal = bytes.get(index + 1..index + 4).and_then(|digits| {
            let text = std::str::from_utf8(digits).ok()?;
            u8::from_str_radix(text, 8).ok()
        });
        match (bytes[index], octal) {
            (b'\\', Some(value)) => {
                decoded.push(value);
                index += 4;
            }
            (byte, _) => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn list_dirs(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .map(|entries| {
            entries
                .filter_map(std::result::Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTINFO: &str = "\
22 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
40 22 8:17 / /run/media/me/KOBOeReader rw,nosuid shared:50 - vfat /dev/sdb1 rw
41 22 8:33 / /mnt/My\\040Kindle rw - ext4 /dev/sdc1 rw
42 22 8:49 / /data/usb rw - exfat /dev/sdd1 rw
43 22 0:5 / /proc rw - proc proc rw
";

    #[test]
    fn test_mountinfo_keeps_removable_volumes() {
        assert_eq!(
            parse_mountinfo(MOUNTINFO),
            [
                PathBuf::from("/run/media/me/KOBOeReader"),
                PathBuf::from("/mnt/My Kindle"),
                PathBuf::from("/data/usb"),
            ]
        );
        assert_eq!(unescape("a\\040b\\134c\\9"), "a b\\c\\9");
    }

    #[test]
    fn test_devices_matched_by_markers_and_fixed_paths() {
        let base = std::env::temp_dir().join(format!("exlibrust-detect-{}", std::process::id()));
        let kobo = base.join("KOBOeReader");
        let kindle = base.join("Kindle");
        let stick = base.join("STICK");
        let fixed = base.join("Boox");
        for folder in [
            kobo.join(".kobo"),
            kindle.join("documents"),
            kindle.join("system"),
            stick.clone(),
            fixed.clone(),
        ] {
            fs::create_dir_all(folder).unwrap();
        }
        let mut boox = DeviceProfile::preset("boox").unwrap();
        boox.name = "tablet".into();
        boox.path = Some(fixed.clone());
        let profiles = effective_profiles(&[boox]);
        assert_eq!(profiles.len(), 6);
        let found = detect_in(&[kobo.clone(), kindle, stick, fixed.clone()], &profiles);
        let names: Vec<(&str, &str)> = found
            .iter()
            .map(|device| (device.key.as_str(), device.profile.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("tablet:Boox", "tablet"),
                ("kobo:KOBOeReader", "kobo"),
                ("kindle:Kindle", "kindle")
            ]
        );
        assert_eq!(found[1].books_folder(), kobo.join("Books"));
        let mut generic = Device::new(fixed, DeviceProfile::generic("x"));
        generic.profile.folder.clear();
        assert_eq!(generic.books_folder(), generic.root);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn test_user_profile_replaces_preset() {
        let mut kobo = DeviceProfile::preset("kobo").unwrap();
        kobo.width = 1264;
        let profiles = effective_profiles(&[kobo]);
        assert_eq!(profiles.len(), DeviceProfile::presets().len());
        assert_eq!(profiles[0].width, 1264);
        assert_eq!(
            profiles
                .iter()
                .filter(|profile| profile.name == "kobo")
                .count(),
            1
        );
    }

    #[test]
    fn test_device_free_space_is_the_books_folder_file_system() {
        let root = std::env::temp_dir().join(format!("exlibrust-space-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let device = Device::new(root.clone(), DeviceProfile::preset("kobo").unwrap());
        assert!(!device.books_folder().exists());
        assert!(device.free_space().is_some_and(|free| free > 0));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn test_mount_points_do_not_fail() {
        // Whatever the machine, listing must not panic.
        let _points = mount_points();
        assert!(list_dirs(Path::new("/nonexistent/exlibrust")).is_empty());
    }
}
