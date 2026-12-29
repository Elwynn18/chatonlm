//! Place libre sous Linux (`statvfs`) et type du disque d'un dossier
//! (`/proc/self/mountinfo`, puis `/sys`), voir `disk.rs`.
//!
//! Type du disque : le montage qui porte le dossier donne son périphérique
//! (numéro majeur:mineur, ou, pour un système de fichiers à périphérique
//! anonyme comme btrfs, la source du montage) ; de là, `/sys` remonte de la
//! partition au disque et à travers les couches (dm-crypt, LVM, RAID : dossier
//! `slaves`) jusqu'aux disques réels, dont le nom (`nvme…`) et
//! `queue/rotational` disent le type. La logique reçoit le texte de
//! mountinfo et la racine de sysfs : elle s'essaie sur des arbres factices.

use std::ffi::{CString, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use super::DiskKind;

/// Place libre pour un utilisateur ordinaire (`statvfs`).
pub fn free_space(path: &Path) -> Option<u64> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY : chemin terminé par un octet nul ; structure de sortie à la
    // taille attendue, lue seulement si l'appel réussit.
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY : remplie par statvfs, qui a réussi.
    let stat = unsafe { stat.assume_init() };
    // Types de 32 ou 64 bits selon l'architecture.
    #[allow(clippy::unnecessary_cast)]
    let (blocks, block_size) = (stat.f_bavail as u64, stat.f_frsize as u64);
    Some(blocks.saturating_mul(block_size))
}

/// Type du disque qui porte `path` (existant).
pub fn kind(path: &Path) -> DiskKind {
    let Ok(path) = std::fs::canonicalize(path) else {
        return DiskKind::Unknown;
    };
    let Ok(mounts) = std::fs::read_to_string("/proc/self/mountinfo") else {
        return DiskKind::Unknown;
    };
    let Some(mount) = mount_of(&mounts, &path) else {
        return DiskKind::Unknown;
    };
    kind_of_mount(Path::new("/sys"), &mount, |source| {
        // `/dev/mapper/data` est un lien vers `/dev/dm-1` : le nom du noyau.
        let device = std::fs::canonicalize(source).ok()?;
        Some(device.file_name()?.to_str()?.to_owned())
    })
}

/// Couches traversées au plus (dm-crypt sur LVM sur RAID sur partition : 4).
const MAX_DEPTH: u32 = 8;

/// Périphériques d'un montage (lignes de mountinfo).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Mount {
    /// Numéro majeur:mineur ; majeur 0 : périphérique anonyme (btrfs, tmpfs,
    /// réseau…).
    device: (u32, u32),
    /// Source du montage (`/dev/mapper/data`, `tmpfs`, `hôte:/partage`).
    source: String,
}

/// Montage qui porte `path` (absolu, liens résolus) : celui dont le point de
/// montage est le plus long préfixe du chemin ; à égalité, le dernier monté
/// (il recouvre les précédents). Format d'une ligne (`proc(5)`) :
/// `id parent maj:min racine point options [champs…] - type source options`.
fn mount_of(mountinfo: &str, path: &Path) -> Option<Mount> {
    let mut best: Option<(usize, Mount)> = None;
    for line in mountinfo.lines() {
        let Some((before, after)) = line.split_once(" - ") else {
            continue;
        };
        let mut fields = before.split(' ');
        let (Some(device), Some(point)) = (fields.nth(2), fields.nth(1)) else {
            continue;
        };
        let Some((major, minor)) = device.split_once(':') else {
            continue;
        };
        let (Ok(major), Ok(minor)) = (major.parse(), minor.parse()) else {
            continue;
        };
        let point = PathBuf::from(OsString::from_vec(unescape(point)));
        if !path.starts_with(&point) {
            continue;
        }
        let length = point.components().count();
        if best.as_ref().is_some_and(|(longest, _)| length < *longest) {
            continue;
        }
        let source = after.split(' ').nth(1).unwrap_or("");
        let source = String::from_utf8_lossy(&unescape(source)).into_owned();
        best = Some((
            length,
            Mount {
                device: (major, minor),
                source,
            },
        ));
    }
    best.map(|(_, mount)| mount)
}

/// Champ de mountinfo sans ses échappements octaux (`\040` : espace, `\011`,
/// `\012`, `\134`).
fn unescape(field: &str) -> Vec<u8> {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let octal = bytes
            .get(index + 1..index + 4)
            .filter(|digits| {
                bytes[index] == b'\\' && digits.iter().all(|d| (b'0'..=b'7').contains(d))
            })
            .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 8).ok());
        match octal {
            Some(byte) => {
                out.push(byte);
                index += 4;
            }
            None => {
                out.push(bytes[index]);
                index += 1;
            }
        }
    }
    out
}

/// Type du disque d'un montage, lu sous `sys` (la racine de sysfs).
/// `name_of` rend le nom du noyau (`dm-1`, `sda1`) de la source d'un montage
/// à périphérique anonyme. Un btrfs sur plusieurs périphériques n'en montre
/// qu'un dans sa source : c'est lui qui est lu.
fn kind_of_mount(sys: &Path, mount: &Mount, name_of: impl Fn(&str) -> Option<String>) -> DiskKind {
    let (major, minor) = mount.device;
    let device = if major != 0 {
        sys.join("dev/block").join(format!("{major}:{minor}"))
    } else if mount.source.starts_with("/dev/") {
        match name_of(&mount.source) {
            Some(name) => sys.join("class/block").join(name),
            None => return DiskKind::Unknown,
        }
    } else {
        // Mémoire, réseau, système de fichiers sans périphérique.
        return DiskKind::Unknown;
    };
    kind_of_device(&device, 0)
}

/// Type du périphérique dont `device` est le dossier (ou un lien vers lui)
/// dans sysfs : une partition renvoie à son disque (dossier parent) ; un
/// périphérique posé sur d'autres (`slaves` : dm-crypt, LVM, RAID) a le type
/// du plus lent ; un disque réel dit le sien par son nom et
/// `queue/rotational`.
fn kind_of_device(device: &Path, depth: u32) -> DiskKind {
    if depth > MAX_DEPTH {
        return DiskKind::Unknown;
    }
    let Ok(mut dir) = std::fs::canonicalize(device) else {
        return DiskKind::Unknown;
    };
    if dir.join("partition").exists() {
        match dir.parent() {
            Some(disk) => dir = disk.to_path_buf(),
            None => return DiskKind::Unknown,
        }
    }
    let below: Vec<PathBuf> = std::fs::read_dir(dir.join("slaves"))
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    if !below.is_empty() {
        return DiskKind::slowest(below.iter().map(|device| kind_of_device(device, depth + 1)));
    }
    let name = dir.file_name().and_then(|name| name.to_str()).unwrap_or("");
    if name.starts_with("nvme") {
        return DiskKind::Nvme;
    }
    // Fichier monté en boucle, mémoire, réseau, lecteur optique : pas un
    // disque dont `rotational` dise la vitesse.
    if ["loop", "zram", "ram", "nbd", "sr", "fd"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
    {
        return DiskKind::Unknown;
    }
    match std::fs::read_to_string(dir.join("queue/rotational")) {
        Ok(text) if text.trim() == "0" => DiskKind::Ssd,
        Ok(text) if text.trim() == "1" => DiskKind::Hdd,
        _ => DiskKind::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    /// Montages d'une machine : racine et `/home` en btrfs sur dm-crypt
    /// (périphérique anonyme 0:37), `/data` de même sur un autre disque,
    /// `/games` en ext4 sur une partition, un point de montage avec une
    /// espace, de la mémoire et un partage réseau.
    const MOUNTS: &str = "\
44 1 0:37 /@ / rw,noatime shared:1 - btrfs /dev/mapper/cryptroot rw,ssd,subvol=/@
53 44 0:30 / /run rw,nosuid,nodev shared:12 - tmpfs tmpfs rw,size=6391808k
42 44 0:37 /@home /home rw,noatime shared:92 - btrfs /dev/mapper/cryptroot rw,ssd,subvol=/@home
143 44 8:17 / /games rw,noatime shared:139 - ext4 /dev/sdb1 rw
148 44 259:1 / /efi rw,relatime shared:143 - vfat /dev/nvme0n1p1 rw,fmask=0077
202 44 0:73 /@data /data rw,noatime shared:522 - btrfs /dev/mapper/data rw,ssd,subvol=/@data
210 202 8:33 / /data/My\\040Disk rw - ext4 /dev/sdc1 rw
211 44 0:80 / /mnt/share rw - nfs4 server:/export rw
212 44 0:81 / /games rw - tmpfs tmpfs rw
ligne illisible
";

    fn mount(path: &str) -> Mount {
        mount_of(MOUNTS, Path::new(path)).unwrap()
    }

    #[test]
    fn the_mount_of_a_path_is_its_longest_mount_point() {
        assert_eq!(mount("/usr/lib").device, (0, 37));
        assert_eq!(mount("/usr/lib").source, "/dev/mapper/cryptroot");
        assert_eq!(
            mount("/home/someone/models").source,
            "/dev/mapper/cryptroot"
        );
        assert_eq!(mount("/data/Documents/x").source, "/dev/mapper/data");
        assert_eq!(mount("/efi").device, (259, 1));
        // Préfixe par composants : `/database` n'est pas sous `/data`.
        assert_eq!(mount("/database").source, "/dev/mapper/cryptroot");
        // Espace échappée dans le point de montage.
        assert_eq!(mount("/data/My Disk/models").device, (8, 33));
        assert_eq!(mount("/data/My Disk").source, "/dev/sdc1");
        // Deux montages au même point : le dernier recouvre le premier.
        assert_eq!(mount("/games/x").source, "tmpfs");
        assert_eq!(mount("/mnt/share/x").source, "server:/export");
        assert_eq!(mount_of("", Path::new("/x")), None);
        assert_eq!(unescape("a\\040b\\134c\\04"), b"a b\\c\\04");
    }

    /// Faux sysfs : un NVMe, un SSD SATA, un disque dur, chacun avec une
    /// partition ; dm-0 (chiffré) sur le NVMe, dm-1 sur le SSD, dm-2 (LVM)
    /// sur dm-0 et sur le disque dur, dm-9 sur lui-même.
    fn sysfs() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let sys = dir.path();
        let devices = sys.join("devices");
        let disk = |name: &str, rotational: Option<&str>, partition: Option<&str>| {
            let path = devices.join(name);
            std::fs::create_dir_all(path.join("queue")).unwrap();
            if let Some(rotational) = rotational {
                std::fs::write(path.join("queue/rotational"), format!("{rotational}\n")).unwrap();
            }
            if let Some(partition) = partition {
                std::fs::create_dir_all(path.join(partition)).unwrap();
                std::fs::write(path.join(partition).join("partition"), "1\n").unwrap();
            }
        };
        disk("nvme0n1", Some("0"), Some("nvme0n1p6"));
        disk("sda", Some("0"), Some("sda1"));
        disk("sdb", Some("1"), Some("sdb1"));
        disk("sdd", None, None);
        disk("loop0", Some("0"), None);
        std::fs::create_dir_all(sys.join("class/block")).unwrap();
        std::fs::create_dir_all(sys.join("dev/block")).unwrap();
        let layer = |name: &str, below: &[&str]| {
            let path = devices.join("virtual").join(name);
            std::fs::create_dir_all(path.join("slaves")).unwrap();
            std::fs::create_dir_all(path.join("queue")).unwrap();
            // Le noyau recopie `rotational` : la couche seule ne dit pas NVMe.
            std::fs::write(path.join("queue/rotational"), "0\n").unwrap();
            for target in below {
                let name = Path::new(target).file_name().unwrap();
                symlink(devices.join(target), path.join("slaves").join(name)).unwrap();
            }
            symlink(&path, sys.join("class/block").join(name)).unwrap();
        };
        layer("dm-0", &["nvme0n1/nvme0n1p6"]);
        layer("dm-1", &["sda/sda1"]);
        layer("dm-2", &["virtual/dm-0", "sdb/sdb1"]);
        layer("dm-9", &["virtual/dm-9"]);
        for (number, target) in [
            ("259:6", "nvme0n1/nvme0n1p6"),
            ("8:1", "sda/sda1"),
            ("8:17", "sdb/sdb1"),
            ("8:16", "sdb"),
            ("8:48", "sdd"),
            ("7:0", "loop0"),
            ("253:2", "virtual/dm-2"),
        ] {
            symlink(devices.join(target), sys.join("dev/block").join(number)).unwrap();
        }
        dir
    }

    fn kind_at(sys: &Path, device: (u32, u32), source: &str) -> DiskKind {
        let mount = Mount {
            device,
            source: source.to_owned(),
        };
        // `/dev/mapper/cryptroot` → dm-0, `/dev/mapper/data` → dm-1.
        kind_of_mount(sys, &mount, |source| match source {
            "/dev/mapper/cryptroot" => Some("dm-0".to_owned()),
            "/dev/mapper/data" => Some("dm-1".to_owned()),
            "/dev/mapper/loop" => Some("dm-9".to_owned()),
            _ => None,
        })
    }

    #[test]
    fn the_kind_is_read_through_partitions_and_layers() {
        let dir = sysfs();
        let sys = dir.path();
        // Partition d'un disque, par son numéro.
        assert_eq!(kind_at(sys, (259, 6), "/dev/nvme0n1p6"), DiskKind::Nvme);
        assert_eq!(kind_at(sys, (8, 1), "/dev/sda1"), DiskKind::Ssd);
        assert_eq!(kind_at(sys, (8, 17), "/dev/sdb1"), DiskKind::Hdd);
        assert_eq!(kind_at(sys, (8, 16), "/dev/sdb"), DiskKind::Hdd);
        // btrfs sur dm-crypt : périphérique anonyme, source du montage, puis
        // la couche chiffrée jusqu'au disque.
        assert_eq!(
            kind_at(sys, (0, 37), "/dev/mapper/cryptroot"),
            DiskKind::Nvme
        );
        assert_eq!(kind_at(sys, (0, 73), "/dev/mapper/data"), DiskKind::Ssd);
        // LVM sur un NVMe chiffré et un disque dur : le plus lent.
        assert_eq!(kind_at(sys, (253, 2), "/dev/mapper/vg-lv"), DiskKind::Hdd);
    }

    #[test]
    fn what_is_not_a_known_disk_is_unknown() {
        let dir = sysfs();
        let sys = dir.path();
        // Mémoire, réseau : pas de périphérique.
        assert_eq!(kind_at(sys, (0, 30), "tmpfs"), DiskKind::Unknown);
        assert_eq!(kind_at(sys, (0, 80), "server:/export"), DiskKind::Unknown);
        // Source dont le nom ne se lit pas, numéro absent de sysfs.
        assert_eq!(kind_at(sys, (0, 90), "/dev/mapper/gone"), DiskKind::Unknown);
        assert_eq!(kind_at(sys, (9, 9), "/dev/md9"), DiskKind::Unknown);
        // Disque sans `rotational`, fichier monté en boucle.
        assert_eq!(kind_at(sys, (8, 48), "/dev/sdd"), DiskKind::Unknown);
        assert_eq!(kind_at(sys, (7, 0), "/dev/loop0"), DiskKind::Unknown);
        // Couches en boucle : arrêt, sans réponse.
        assert_eq!(kind_at(sys, (0, 91), "/dev/mapper/loop"), DiskKind::Unknown);
    }
}
