//! Pack Colibrì sous Windows : archives `windows-x86_64` (.zip, x86-64
//! seulement) ; aucun droit d'exécution à poser, aucun lien (un .zip qui en
//! contient est refusé : en créer demande un droit que l'app n'a pas),
//! aucune bibliothèque du système à chercher.
//!
//! Jamais essayé sur une vraie machine pendant le développement : le
//! contenu des deux .zip n'a pas été inspecté (voir `pack.rs`), et Smart App
//! Control peut bloquer ces binaires non signés au lancement (lot suivant).

use std::path::Path;

use super::Platform;

pub const PLATFORM: Option<Platform> = if cfg!(target_arch = "x86_64") {
    Some(Platform::Windows)
} else {
    None
};

/// Sans objet sous Windows.
pub fn set_executable(_path: &Path, _executable: bool) -> std::io::Result<()> {
    Ok(())
}

/// Jamais de lien sous Windows.
pub fn symlink(_target: &str, _link: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        // i18n-ignore : détail technique, dans un message traduit.
        "links are not supported",
    ))
}

/// Sans objet sous Windows.
pub fn missing_library() -> Option<&'static str> {
    None
}

/// Demande son arrêt au serveur de Colibrì : sous Windows, aucun signal ne
/// l'atteint proprement ; il surveille (toutes les 0,5 s) le fichier
/// `<TEMP>\coli-serve-<port>.stop`, que l'app crée ici (`stop_file`, dans
/// le dossier temporaire donné au serveur). `_pid` ne sert que sous Linux.
/// Jamais exécuté pendant le développement.
pub fn request_stop(_pid: u32, stop_file: &Path) {
    if let Err(error) = std::fs::write(stop_file, b"") {
        // i18n-ignore : journal.
        crate::app_log!(
            "chatonlm: cannot ask Colibrì to stop ({}): {error}",
            stop_file.display()
        );
    }
}
