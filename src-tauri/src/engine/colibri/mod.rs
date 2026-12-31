//! Pack Colibrì facultatif (`packaging/colibri.env`) : un moteur
//! d'inférence TIERS pour les modèles plus gros que la mémoire (mélanges
//! d'experts dont les experts sont lus sur le disque), téléchargé à la
//! demande depuis Settings › Engine, comme le pack CUDA.
//!
//! - Ce que c'est : Colibrì (<https://github.com/JustVugg/colibri>, Vincenzo
//!   Fornaro, licence Apache-2.0), version épinglée. Deux archives par
//!   système : le lot « terminal » (un Python 3.12 complet et le programme
//!   `app/coli`) et le moteur Vulkan (un programme par famille de modèles,
//!   `shaders/`).
//! - D'où il vient : de la Release GitHub de son auteur, et de nulle part
//!   ailleurs. Il n'est JAMAIS rehébergé ni livré dans nos paquets : le lot
//!   Python contient des composants tiers sous leurs propres licences (dont
//!   Berkeley DB et des bibliothèques GPL à exception) que ChatonLM ne
//!   distribue pas ; c'est l'utilisateur qui le télécharge, après un écran
//!   d'accord (logiciel tiers, binaires non signés).
//! - Confiance : les SHA-256 des archives sont épinglés dans l'app
//!   ([`pins`]) et vérifiés AVANT toute extraction ; après l'extraction
//!   ([`archive`] : arborescence gardée, chemins et liens sortants refusés),
//!   chaque fichier du moteur est recontrôlé contre `engine-component.json`
//!   ([`pack`]). Le lot « terminal » n'a pas d'empreinte par fichier :
//!   celle de son archive fait foi.
//! - Dossier : `<données>/engine/colibri/` : `<version>/terminal/…` et
//!   `<version>/engine/…` (pack installé, marque `.chatonlm-verified`),
//!   `<version>.part/` pendant l'assemblage (renommé d'un coup à la fin),
//!   `downloads/` (archives, reprises, effacées après une installation
//!   réussie), `disabled` (réglage coupé).
//! - [`manager`] : téléchargement, vérification, installation, annulation,
//!   réglage, retrait (état Tauri [`Colibri`], événement [`STATUS_EVENT`]).
//!
//! Exécution (contrat 119 § 2 et 3), à partir de [`Pack::runtime`] :
//! - [`families`] : architectures GGUF servies par la version épinglée ;
//!   [`route`] : la règle « ce modèle va à Colibrì » (pack utilisable,
//!   architecture servie, mélange d'experts plus gros que la mémoire, ou
//!   réglage « Moteur » du modèle) ;
//! - [`import`] : un GGUF devient un dossier de modèle de Colibrì sous
//!   `<données>/engine/colibri/models/<clé>/` (refait si le fichier a
//!   bougé ou changé) ;
//! - [`run`] : lancement confiné du serveur (environnement vidé, écritures
//!   sous `<données>/engine/colibri/run/`, journal
//!   `<données>/logs/colibri-<modèle>.log`), prêt, arrêt.
//! - Le modèle servi est un modèle du moteur de texte comme les autres
//!   (`engine::Engine` : liste, prêt, durée de garde, déchargement), jamais
//!   en même temps qu'un modèle de `llama-server` ; il ne sert que la
//!   conversation (`inference::Dialect::Colibri`).
//! - Retrait du pack : tout `<données>/engine/colibri` est effacé, donc
//!   aussi `run/` et `models/` (le modèle servi est d'abord déchargé :
//!   commande `colibri_remove`) ; les journaux restent sous
//!   `<données>/logs`.
//!
//! Linux et Windows : mêmes signatures, ce qui dépend du système dans
//! `linux.rs` et `windows.rs` (droits, liens, bibliothèque du système).

pub mod archive;
pub mod families;
pub mod import;
pub mod manager;
pub mod pack;
pub mod pins;
pub mod route;
pub mod run;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod os;
#[cfg(windows)]
#[path = "windows.rs"]
mod os;
#[cfg(not(any(target_os = "linux", windows)))]
mod os {
    pub const PLATFORM: Option<super::Platform> = None;

    pub fn set_executable(_path: &std::path::Path, _executable: bool) -> std::io::Result<()> {
        Ok(())
    }

    pub fn symlink(_target: &str, _link: &std::path::Path) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

    pub fn missing_library() -> Option<&'static str> {
        None
    }

    pub fn request_stop(_pid: u32, _stop_file: &std::path::Path) {}
}

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub use manager::{Colibri, ColibriPhase, ColibriStatus, STATUS_EVENT};
use pins::Pins;

/// Dossier des archives sous la racine du pack.
pub const DOWNLOADS: &str = "downloads";
/// Marque du réglage coupé.
const DISABLED: &str = "disabled";

/// Système d'un pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Windows,
}

impl Platform {
    /// Système de cette app (x86-64 seulement), sinon `None`.
    pub fn current() -> Option<Platform> {
        os::PLATFORM
    }
}

/// Bibliothèque du système qui manque au moteur sur cette machine (Linux :
/// `libgomp.so.1`), cherchée sans exécuter un fichier du pack.
pub fn missing_library() -> Option<&'static str> {
    os::missing_library()
}

/// Ce qu'un lancement de Colibrì reçoit ([`run`], [`import`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColibriRuntime {
    pub version: String,
    /// Interpréteur Python du pack.
    pub python: PathBuf,
    /// Script `coli` (à donner à l'interpréteur).
    pub coli: PathBuf,
    /// Dossier du moteur (`COLI_ENGINE_DIR`).
    pub engine_dir: PathBuf,
    /// Shaders du moteur Vulkan (`COLI_VK_SHADERS`).
    pub shaders_dir: PathBuf,
}

/// Pack sur le disque, partagé entre l'écran ([`Colibri`]) et le moteur de
/// texte (`engine::Config::colibri`, lancements).
#[derive(Clone)]
pub struct Pack(Arc<Inner>);

struct Inner {
    root: PathBuf,
    platform: Option<Platform>,
    pins: Option<Pins>,
    /// Retrait en cours : le pack n'est plus donné à un lancement.
    removing: AtomicBool,
}

impl std::fmt::Debug for Pack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pack")
            .field("root", &self.0.root)
            .field("platform", &self.0.platform)
            .finish_non_exhaustive()
    }
}

impl Pack {
    /// `root` : `<données>/engine/colibri`.
    pub fn new(root: PathBuf) -> Pack {
        Pack(Arc::new(Inner {
            root,
            platform: Platform::current(),
            pins: pins::current().cloned(),
            removing: AtomicBool::new(false),
        }))
    }

    /// Essais : système et épingles imposés.
    #[cfg(test)]
    pub fn fixed(root: PathBuf, platform: Platform, pins: Pins) -> Pack {
        Pack(Arc::new(Inner {
            root,
            platform: Some(platform),
            pins: Some(pins),
            removing: AtomicBool::new(false),
        }))
    }

    /// Essais : système sans pack.
    #[cfg(test)]
    pub fn unsupported(root: PathBuf) -> Pack {
        Pack(Arc::new(Inner {
            root,
            platform: None,
            pins: None,
            removing: AtomicBool::new(false),
        }))
    }

    pub fn root(&self) -> &Path {
        &self.0.root
    }

    pub fn platform(&self) -> Option<Platform> {
        self.0.platform
    }

    pub fn pins(&self) -> Option<&Pins> {
        self.0.pins.as_ref()
    }

    /// Pack de la version épinglée, installé et vérifié.
    pub fn installed(&self) -> Option<pack::Installed> {
        self.0.platform?;
        pack::installed(&self.0.root, self.0.pins.as_ref()?)
    }

    /// Réglage « Utiliser Colibrì » (activé tant que la marque manque).
    pub fn enabled(&self) -> bool {
        !self.0.root.join(DISABLED).exists()
    }

    pub fn set_enabled(&self, enabled: bool) -> std::io::Result<()> {
        let marker = self.0.root.join(DISABLED);
        if enabled {
            match std::fs::remove_file(&marker) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        } else {
            std::fs::create_dir_all(&self.0.root)?;
            std::fs::write(marker, b"")
        }
    }

    /// Retrait du pack en cours (voir [`Colibri::begin_removal`]).
    pub fn removing(&self) -> bool {
        self.0.removing.load(Ordering::SeqCst)
    }

    pub(crate) fn set_removing(&self, removing: bool) {
        self.0.removing.store(removing, Ordering::SeqCst);
    }

    /// Chemins du pack s'il est installé, vérifié, activé, et pas en cours
    /// de retrait : ce qu'il faut pour importer et servir un modèle
    /// ([`run::Settings::runtime`]).
    pub fn runtime(&self) -> Option<ColibriRuntime> {
        if !self.enabled() || self.removing() {
            return None;
        }
        let installed = self.installed()?;
        Some(ColibriRuntime {
            version: installed.version,
            python: installed.python,
            coli: installed.coli,
            engine_dir: installed.engine_dir,
            shaders_dir: installed.shaders_dir,
        })
    }
}

#[cfg(all(test, unix))]
pub(crate) mod serve_tests;
#[cfg(test)]
mod tests;
