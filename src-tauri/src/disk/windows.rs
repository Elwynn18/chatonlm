//! Place libre sous Windows (`GetDiskFreeSpaceExW`) et type du disque d'un
//! dossier (`IOCTL_STORAGE_QUERY_PROPERTY` sur son volume), voir `disk.rs`.
//!
//! Type du disque : le volume du dossier (`GetVolumePathNameW`, puis son nom
//! `\\?\Volume{…}` par `GetVolumeNameForVolumeMountPointW`) est ouvert sans
//! aucun droit de lecture (permis à un utilisateur ordinaire), puis interrogé
//! deux fois : le bus de sa carte (`StorageAdapterProperty` : NVMe, pilote
//! RAID ou autre) et
//! le coût d'un déplacement de tête (`StorageDeviceSeekPenaltyProperty` :
//! disque dur ou SSD). Un partage réseau, un volume que Windows ne décrit pas
//! (certains espaces de stockage) : `Unknown`. Le classement est dans
//! `DiskKind::from_windows` (logique pure, essayée sous Linux) ; ce fichier
//! n'est prouvé que par le contrôle croisé et la CI.

use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    BusTypeNvme, BusTypeRAID, CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetVolumeNameForVolumeMountPointW,
    GetVolumePathNameW, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
    STORAGE_ADAPTER_DESCRIPTOR, STORAGE_PROPERTY_ID, STORAGE_PROPERTY_QUERY,
    StorageAdapterProperty, StorageDeviceSeekPenaltyProperty,
};
use windows::core::PCWSTR;

use super::{DiskKind, WindowsBus};

// Les valeurs de `WindowsBus::of` (essayées sous Linux) sont celles du
// système.
const _: () = assert!(BusTypeNvme.0 == 17 && BusTypeRAID.0 == 8);
use crate::os_util::wide_os;

/// Place libre pour l'utilisateur (quotas compris).
pub fn free_space(path: &Path) -> Option<u64> {
    let path = wide_os(path);
    let mut free = 0u64;
    // SAFETY : chemin UTF-16 terminé par un zéro, sortie de 8 octets.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(path.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// Type du disque qui porte `path` (existant).
pub fn kind(path: &Path) -> DiskKind {
    let Some(volume) = Volume::of(path) else {
        return DiskKind::Unknown;
    };
    // Carte du volume : octet `BusType` de STORAGE_ADAPTER_DESCRIPTOR (NVMe,
    // pilote RAID, autre).
    let bus = volume
        .property::<{ size_of::<STORAGE_ADAPTER_DESCRIPTOR>() }>(StorageAdapterProperty)
        .map(|bytes| {
            WindowsBus::of(i32::from(
                bytes[offset_of!(STORAGE_ADAPTER_DESCRIPTOR, BusType)],
            ))
        });
    // Octet `IncursSeekPenalty` (BOOLEAN) de DEVICE_SEEK_PENALTY_DESCRIPTOR.
    let seek_penalty = volume
        .property::<{ size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() }>(
            StorageDeviceSeekPenaltyProperty,
        )
        .map(|bytes| bytes[offset_of!(DEVICE_SEEK_PENALTY_DESCRIPTOR, IncursSeekPenalty)] != 0);
    DiskKind::from_windows(bus, seek_penalty)
}

/// Volume ouvert pour des questions seulement, fermé à la fin de la portée.
struct Volume(HANDLE);

impl Volume {
    /// Volume qui porte `path` ; `None` : partage réseau, chemin illisible.
    fn of(path: &Path) -> Option<Volume> {
        let path = wide_os(path);
        // Racine du volume : `C:\`, ou le dossier où il est monté.
        let mut root = [0u16; 512];
        // SAFETY : chemin UTF-16 terminé par un zéro, sortie de la taille
        // annoncée par la tranche.
        unsafe { GetVolumePathNameW(PCWSTR(path.as_ptr()), &mut root) }.ok()?;
        // Nom du volume : `\\?\Volume{…}\`.
        let mut name = [0u16; 64];
        // SAFETY : racine terminée par un zéro (écrite par l'appel
        // précédent), sortie de la taille annoncée par la tranche.
        unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut name) }.ok()?;
        // Sans la barre finale, le nom désigne le volume lui-même (avec
        // elle : son dossier racine).
        let end = name.iter().position(|unit| *unit == 0)?;
        if end == 0 || name[end - 1] != u16::from(b'\\') {
            return None;
        }
        name[end - 1] = 0;
        // SAFETY : nom UTF-16 terminé par un zéro ; aucun droit demandé
        // (0 : questions seulement), partage complet, volume existant.
        let handle = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }
        .ok()?;
        Some(Volume(handle))
    }

    /// Les `N` premiers octets du descripteur d'une propriété du stockage,
    /// lus comme des octets (un BOOLEAN du système n'est pas un `bool` de
    /// Rust) ; `None` : propriété inconnue du volume, ou réponse plus courte.
    fn property<const N: usize>(&self, id: STORAGE_PROPERTY_ID) -> Option<[u8; N]> {
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: id,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        let mut out = [0u8; N];
        let mut written = 0u32;
        // SAFETY : entrée et sortie aux tailles annoncées, vivantes pendant
        // l'appel (synchrone : pas de structure OVERLAPPED) ; volume ouvert.
        unsafe {
            DeviceIoControl(
                self.0,
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some((&raw const query).cast::<c_void>()),
                size_of::<STORAGE_PROPERTY_QUERY>() as u32,
                Some(out.as_mut_ptr().cast::<c_void>()),
                N as u32,
                Some(&mut written),
                None,
            )
        }
        .ok()?;
        (written as usize >= N).then_some(out)
    }
}

impl Drop for Volume {
    fn drop(&mut self) {
        // SAFETY : descripteur ouvert par `Volume::of`, fermé une fois.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
