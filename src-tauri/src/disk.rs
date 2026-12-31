//! Disque : place libre d'un dossier, pour l'utilisateur (quotas compris),
//! partagée par le changement du dossier des modèles d'Ollama et les modèles
//! d'images ; et type du disque d'un dossier ([`kind`] : NVMe, SSD, disque
//! dur), pour prévenir qu'un modèle plus gros que la mémoire, lu sur le
//! disque à mesure, sera très lent hors d'un SSD NVMe (contrat 119 § 4).
//! Lecture propre au système dans `disk/linux.rs` (`statvfs`, `/proc` et
//! `/sys`) et `disk/windows.rs` (`GetDiskFreeSpaceExW`,
//! `IOCTL_STORAGE_QUERY_PROPERTY`).

use std::path::Path;

use serde::Serialize;
use ts_rs::TS;

#[cfg(target_os = "linux")]
#[path = "disk/linux.rs"]
mod os;
#[cfg(windows)]
#[path = "disk/windows.rs"]
mod os;

/// Type du disque qui porte un dossier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DiskKind {
    /// SSD NVMe.
    Nvme,
    /// SSD d'un autre bus (SATA, USB, carte mémoire).
    Ssd,
    /// Disque dur à plateaux.
    Hdd,
    /// Illisible : disque réseau, mémoire, volume que le système ne décrit
    /// pas.
    Unknown,
}

impl DiskKind {
    /// Type d'un volume fait de plusieurs disques (RAID, LVM, btrfs à
    /// plusieurs périphériques) : le plus lent ; `Unknown` dès que l'un
    /// d'eux est inconnu, ou sans aucun disque.
    #[cfg_attr(
        windows,
        allow(dead_code, reason = "volumes de Linux ; essayé partout")
    )]
    pub fn slowest(kinds: impl IntoIterator<Item = DiskKind>) -> DiskKind {
        let rank = |kind: DiskKind| match kind {
            DiskKind::Nvme => 0,
            DiskKind::Ssd => 1,
            DiskKind::Hdd => 2,
            DiskKind::Unknown => 3,
        };
        kinds
            .into_iter()
            .max_by_key(|kind| rank(*kind))
            .unwrap_or(DiskKind::Unknown)
    }

    /// Type d'après ce que Windows dit d'un volume : son bus est NVMe
    /// (`BusTypeNvme`), sinon ses lectures paient un déplacement de tête
    /// (`IncursSeekPenalty` : disque dur) ou non (SSD). Derrière un pilote
    /// RAID (`BusTypeRAID` : Intel RST ou VMD, AMD RAID), le bus ne dit pas
    /// ce qu'est le disque : sans déplacement de tête, c'est un SSD qui est
    /// très souvent un NVMe, donc `Unknown` (aucun avertissement) plutôt
    /// qu'un « pas sur un SSD NVMe » dit à tort ; un disque dur y reste un
    /// disque dur. Rien de lu : `Unknown`. Logique pure, essayée sous Linux.
    #[cfg_attr(
        not(windows),
        allow(dead_code, reason = "appelé par disk/windows.rs ; essayé partout")
    )]
    pub fn from_windows(bus: Option<WindowsBus>, seek_penalty: Option<bool>) -> DiskKind {
        match (bus, seek_penalty) {
            (Some(WindowsBus::Nvme), _) => DiskKind::Nvme,
            (_, Some(true)) => DiskKind::Hdd,
            (Some(WindowsBus::Raid), Some(false)) => DiskKind::Unknown,
            (_, Some(false)) => DiskKind::Ssd,
            (_, None) => DiskKind::Unknown,
        }
    }
}

/// Bus de la carte d'un volume sous Windows (`STORAGE_BUS_TYPE`), pour ce
/// qui compte ici.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "lu par disk/windows.rs ; essayé partout")
)]
pub enum WindowsBus {
    /// `BusTypeNvme`.
    Nvme,
    /// `BusTypeRAID` : pilote RAID, qui cache le bus réel du disque.
    Raid,
    /// SATA, USB, carte mémoire…
    Other,
}

impl WindowsBus {
    /// `BusTypeRAID` et `BusTypeNvme` de `STORAGE_BUS_TYPE` (winioctl.h).
    const RAID: i32 = 8;
    const NVME: i32 = 17;

    /// Bus d'après la valeur `BusType` lue dans le descripteur de la carte.
    #[cfg_attr(
        not(windows),
        allow(dead_code, reason = "appelé par disk/windows.rs ; essayé partout")
    )]
    pub fn of(bus_type: i32) -> WindowsBus {
        match bus_type {
            Self::NVME => WindowsBus::Nvme,
            Self::RAID => WindowsBus::Raid,
            _ => WindowsBus::Other,
        }
    }
}

/// Place libre à l'emplacement de `path` ; `None` si elle ne se lit pas.
pub fn free_space(path: &Path) -> Option<u64> {
    os::free_space(path)
}

/// Place libre pour un dossier qui n'existe peut-être pas encore : celle de
/// son plus proche ancêtre existant.
pub fn free_space_for(path: &Path) -> Option<u64> {
    path.ancestors()
        .find(|ancestor| ancestor.is_dir())
        .and_then(free_space)
}

/// Type du disque qui porte `path` (ou son plus proche ancêtre existant,
/// pour un dossier pas encore créé). Lecture de fichiers du système
/// seulement (aucun programme lancé, aucun droit particulier) ; bloquante,
/// brève.
pub fn kind(path: &Path) -> DiskKind {
    path.ancestors()
        .find(|ancestor| ancestor.exists())
        .map_or(DiskKind::Unknown, os::kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_space_is_read_for_missing_folders_too() {
        let dir = tempfile::tempdir().unwrap();
        let known = free_space(dir.path()).expect("free space of a temporary folder");
        assert!(known > 0);
        let missing = dir.path().join("not").join("yet");
        assert!(free_space(&missing).is_none());
        assert!(free_space_for(&missing).is_some());
    }

    #[test]
    fn a_volume_is_as_slow_as_its_slowest_disk() {
        use DiskKind::*;
        assert_eq!(DiskKind::slowest([Nvme]), Nvme);
        assert_eq!(DiskKind::slowest([Nvme, Ssd, Nvme]), Ssd);
        assert_eq!(DiskKind::slowest([Ssd, Hdd]), Hdd);
        assert_eq!(DiskKind::slowest([Nvme, Unknown, Hdd]), Unknown);
        assert_eq!(DiskKind::slowest([]), Unknown);
    }

    #[test]
    fn windows_properties_tell_the_kind() {
        use DiskKind::*;
        let (nvme, other) = (Some(WindowsBus::Nvme), Some(WindowsBus::Other));
        assert_eq!(DiskKind::from_windows(nvme, Some(false)), Nvme);
        assert_eq!(DiskKind::from_windows(nvme, None), Nvme);
        assert_eq!(DiskKind::from_windows(other, Some(false)), Ssd);
        assert_eq!(DiskKind::from_windows(None, Some(false)), Ssd);
        assert_eq!(DiskKind::from_windows(other, Some(true)), Hdd);
        assert_eq!(DiskKind::from_windows(other, None), Unknown);
        assert_eq!(DiskKind::from_windows(None, None), Unknown);
    }

    /// Derrière un pilote RAID (Intel RST ou VMD, AMD), un disque sans
    /// déplacement de tête est très souvent un NVMe que le bus cache :
    /// inconnu (aucun avertissement « pas sur un SSD NVMe »), jamais « SSD
    /// d'un autre bus » ; un disque dur y reste un disque dur.
    #[test]
    fn a_raid_bus_without_seek_penalty_is_unknown() {
        use DiskKind::*;
        let raid = Some(WindowsBus::Raid);
        assert_eq!(DiskKind::from_windows(raid, Some(false)), Unknown);
        assert_eq!(DiskKind::from_windows(raid, Some(true)), Hdd);
        assert_eq!(DiskKind::from_windows(raid, None), Unknown);
        // Aucun avis de disque lent pour ce cas.
        assert_eq!(
            crate::engine::options::slow_disk(true, DiskKind::from_windows(raid, Some(false))),
            None
        );
        // Valeurs de `STORAGE_BUS_TYPE`.
        assert_eq!(WindowsBus::of(17), WindowsBus::Nvme);
        assert_eq!(WindowsBus::of(8), WindowsBus::Raid);
        for sata_usb_sd in [11, 7, 12, 0] {
            assert_eq!(WindowsBus::of(sata_usb_sd), WindowsBus::Other);
        }
    }

    /// Le type se lit aussi pour un dossier pas encore créé, sans erreur.
    #[test]
    fn the_kind_of_a_missing_folder_is_that_of_its_parent() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("not").join("yet");
        assert_eq!(kind(&missing), kind(dir.path()));
    }

    /// Relevé de cette machine (à lire avec `--ignored --nocapture`) : le
    /// dossier personnel, le dossier du projet et le dossier temporaire.
    #[test]
    #[ignore = "dépend des disques de la machine"]
    fn the_disks_of_this_machine() {
        let project = Path::new(env!("CARGO_MANIFEST_DIR"));
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let temp = std::env::temp_dir();
        for path in [
            home.as_deref(),
            Some(Path::new("/home")),
            Some(project),
            Some(temp.as_path()),
        ]
        .into_iter()
        .flatten()
        {
            println!("{} : {:?}", path.display(), kind(path));
        }
    }
}
