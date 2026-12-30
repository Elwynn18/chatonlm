//! Pack Colibrì sous Linux : archives `linux-x86_64` (.tar.gz, x86-64
//! seulement) ; droit d'exécution et liens symboliques repris de l'archive ;
//! le moteur exige `libgomp.so.1` du système, cherchée sans rien exécuter
//! du pack.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::Platform;
use super::pack::{self, LIBGOMP};
use crate::os_util::NoWindow;

pub const PLATFORM: Option<Platform> = if cfg!(target_arch = "x86_64") {
    Some(Platform::Linux)
} else {
    None
};

/// `0o755` pour un exécutable (programme, bibliothèque marquée exécutable
/// dans l'archive), `0o644` sinon : jamais d'autre droit venu de l'archive
/// (setuid, écriture pour tous).
pub fn set_executable(path: &Path, executable: bool) -> std::io::Result<()> {
    let mode = if executable { 0o755 } else { 0o644 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

/// Lien symbolique `link` → `target` (cible déjà contrôlée par
/// `archive::link_stays_inside`).
pub fn symlink(target: &str, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Bibliothèque du système qui manque au moteur, s'il y en a une :
/// `libgomp.so.1`, cherchée dans les dossiers de l'éditeur de liens
/// ([`pack::library_dirs`]), puis, faute de l'y voir, dans le cache de
/// `ldconfig -p` (dossiers propres à une distribution). Aucun fichier du
/// pack n'est lancé.
pub fn missing_library() -> Option<&'static str> {
    let dirs = pack::library_dirs(Path::new("/etc"));
    if pack::find_library(LIBGOMP, &dirs).is_some() {
        return None;
    }
    for program in ["ldconfig", "/sbin/ldconfig", "/usr/sbin/ldconfig"] {
        let output = std::process::Command::new(program)
            .arg("-p")
            .env("LC_ALL", "C")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .no_window()
            .output();
        if let Ok(output) = output
            && output.status.success()
        {
            let listed = pack::ldconfig_lists(&String::from_utf8_lossy(&output.stdout), LIBGOMP);
            return (!listed).then_some(LIBGOMP);
        }
    }
    Some(LIBGOMP)
}

/// Demande son arrêt au serveur de Colibrì `pid` : SIGTERM au seul Python
/// (il ferme alors l'entrée de son moteur et l'attend ; le moteur, son
/// enfant, est dans le même groupe mais ne reçoit rien ici). `_stop_file`
/// ne sert que sous Windows.
pub fn request_stop(pid: u32, _stop_file: &Path) {
    crate::process::ask_to_stop(pid);
}
