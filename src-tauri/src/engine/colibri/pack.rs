//! Pack Colibrì extrait : contrôle des deux lots avant la bascule, marque
//! du pack vérifié, pack installé, recherche de la bibliothèque du système
//! que le moteur exige sous Linux (`libgomp.so.1`).
//!
//! - Lot « terminal » ([`check_terminal`]) : `BUNDLE.json` donne la version
//!   et l'interpréteur (`python_path`, jamais un chemin en dur : celui de
//!   Windows n'a pas été inspecté) ; l'interpréteur et `app/coli` doivent
//!   être là. Ce lot n'a pas d'empreinte par fichier : c'est le SHA-256 de
//!   son ARCHIVE, épinglé dans l'app et vérifié avant l'extraction, qui fait
//!   foi.
//! - Moteur ([`check_engine`]) : `engine-component.json` donne, pour chaque
//!   fichier, son SHA-256 et sa taille : chacun est recalculé après
//!   l'extraction (un fichier altéré, tronqué ou absent est vu).
//! - Rien de tout cela n'exécute un fichier du pack.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use super::Platform;
use super::pins::Pins;
use crate::engine::cuda::pack::sha256_file;
use crate::tools::install::safe_relative;

/// Manifeste du lot « terminal ».
pub const BUNDLE: &str = "BUNDLE.json";
/// Manifeste du moteur.
pub const COMPONENT: &str = "engine-component.json";
/// Programme de Colibrì (script Python), dans le lot « terminal ».
pub const COLI: &str = "app/coli";
/// Shaders du moteur Vulkan.
pub const SHADERS: &str = "shaders";
/// Dossiers des deux lots dans le dossier de la version.
pub const TERMINAL_DIR: &str = "terminal";
pub const ENGINE_DIR: &str = "engine";
/// Marque d'un pack extrait et vérifié (écrite juste avant la bascule).
pub const VERIFIED: &str = ".chatonlm-verified";
/// Bibliothèque du système exigée par le moteur sous Linux (OpenMP de GCC,
/// absente de quelques installations minimales).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const LIBGOMP: &str = "libgomp.so.1";

/// Taille au plus d'un manifeste lu.
const MAX_MANIFEST: u64 = 4 * 1024 * 1024;
/// Fichiers au plus dans le manifeste du moteur (2.5.0 : 97).
const MAX_COMPONENT_FILES: usize = 10_000;

#[derive(Debug, Deserialize)]
struct Bundle {
    version: String,
    python_path: String,
}

#[derive(Debug, Deserialize)]
struct Component {
    version: String,
    files: Vec<ComponentFile>,
}

#[derive(Debug, Deserialize)]
struct ComponentFile {
    path: String,
    sha256: String,
    bytes: u64,
}

/// Contenu de la marque [`VERIFIED`].
#[derive(Debug, Serialize, Deserialize)]
struct Marker {
    version: String,
    /// Octets extraits (les deux lots).
    bytes: u64,
    /// Interpréteur, relatif au lot « terminal » (`python_path`).
    python: String,
}

/// Pack installé et vérifié.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    /// Dossier de la version (`<racine>/<version>`).
    pub dir: PathBuf,
    pub bytes: u64,
    /// Interpréteur Python du lot « terminal ».
    pub python: PathBuf,
    /// Script `coli`.
    pub coli: PathBuf,
    /// Dossier du moteur (un programme par famille).
    pub engine_dir: PathBuf,
    /// Shaders du moteur Vulkan.
    pub shaders_dir: PathBuf,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let meta = std::fs::symlink_metadata(path).map_err(|error| format!("{name}: {error}"))?;
    if !meta.is_file() || meta.len() > MAX_MANIFEST {
        // i18n-ignore : détail technique, dans un message traduit.
        return Err(format!("{name}: not a small regular file"));
    }
    let bytes = std::fs::read(path).map_err(|error| format!("{name}: {error}"))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("{name}: {error}"))
}

/// `relative` (venu d'un manifeste) sous `dir`, s'il désigne, liens résolus,
/// un fichier ordinaire resté sous `dir`.
fn file_inside(dir: &Path, relative: &str) -> Option<PathBuf> {
    let relative = safe_relative(relative)?;
    let root = std::fs::canonicalize(dir).ok()?;
    let resolved = std::fs::canonicalize(dir.join(&relative)).ok()?;
    (resolved.starts_with(&root) && resolved.is_file()).then(|| dir.join(relative))
}

/// Contrôle le lot « terminal » extrait dans `dir` ; rend `python_path`
/// (relatif au lot).
pub fn check_terminal(dir: &Path, version: &str, platform: Platform) -> Result<String, String> {
    let bundle: Bundle = read_json(&dir.join(BUNDLE))?;
    if bundle.version != version {
        // i18n-ignore : détail technique, dans un message traduit.
        return Err(format!("{BUNDLE}: version {} ≠ {version}", bundle.version));
    }
    let python = file_inside(dir, &bundle.python_path)
        // i18n-ignore : détail technique, dans un message traduit.
        .ok_or_else(|| format!("interpreter missing: {}", bundle.python_path))?;
    if platform == Platform::Linux && !crate::process::is_executable(&python) {
        // i18n-ignore : détail technique, dans un message traduit.
        return Err(format!(
            "interpreter not executable: {}",
            bundle.python_path
        ));
    }
    if file_inside(dir, COLI).is_none() {
        // i18n-ignore : détail technique, dans un message traduit.
        return Err(format!("{COLI} missing"));
    }
    Ok(bundle.python_path)
}

/// Contrôle le moteur extrait dans `dir` : version, puis taille et SHA-256
/// de chaque fichier de `engine-component.json` (fichier ordinaire, jamais
/// un lien), et le dossier des shaders.
pub fn check_engine(dir: &Path, version: &str, cancel: &AtomicBool) -> Result<(), String> {
    let component: Component = read_json(&dir.join(COMPONENT))?;
    if component.version != version {
        // i18n-ignore : détail technique, dans un message traduit.
        return Err(format!(
            "{COMPONENT}: version {} ≠ {version}",
            component.version
        ));
    }
    if component.files.is_empty() || component.files.len() > MAX_COMPONENT_FILES {
        // i18n-ignore : détail technique, dans un message traduit.
        return Err(format!("{COMPONENT}: {} files", component.files.len()));
    }
    for file in &component.files {
        if cancel.load(Ordering::Relaxed) {
            // i18n-ignore : jamais montré (annulé).
            return Err("cancelled".to_owned());
        }
        let relative = safe_relative(&file.path)
            // i18n-ignore : détail technique, dans un message traduit.
            .ok_or_else(|| format!("{COMPONENT}: unsafe path {}", file.path))?;
        let path = dir.join(relative);
        let meta = std::fs::symlink_metadata(&path)
            // i18n-ignore : détail technique, dans un message traduit.
            .map_err(|_| format!("{} missing", file.path))?;
        if !meta.is_file() {
            // i18n-ignore : détail technique, dans un message traduit.
            return Err(format!("{} is not a regular file", file.path));
        }
        if meta.len() != file.bytes {
            // i18n-ignore : détail technique, dans un message traduit.
            return Err(format!(
                "{}: size {} ≠ {}",
                file.path,
                meta.len(),
                file.bytes
            ));
        }
        let sum = sha256_file(&path).map_err(|error| format!("{}: {error}", file.path))?;
        if !sum.eq_ignore_ascii_case(&file.sha256) {
            // i18n-ignore : détail technique, dans un message traduit.
            return Err(format!("{}: wrong SHA-256", file.path));
        }
    }
    if !dir.join(SHADERS).is_dir() {
        // i18n-ignore : détail technique, dans un message traduit.
        return Err(format!("{SHADERS} missing"));
    }
    Ok(())
}

/// Écrit la marque du pack vérifié dans `dir` (dossier de la version en
/// cours d'assemblage).
pub fn write_marker(dir: &Path, version: &str, bytes: u64, python: &str) -> std::io::Result<()> {
    use std::io::Write;
    let marker = serde_json::to_vec(&Marker {
        version: version.to_owned(),
        bytes,
        python: python.to_owned(),
    })
    .map_err(std::io::Error::other)?;
    let mut file = std::fs::File::create(dir.join(VERIFIED))?;
    file.write_all(&marker)?;
    file.sync_all()
}

/// Dossier de la version épinglée.
pub fn version_dir(root: &Path, pins: &Pins) -> PathBuf {
    root.join(&pins.version)
}

/// Pack de la version épinglée, installé : dossier, marque du pack vérifié
/// (de cette version), interpréteur, `coli`, moteur et shaders présents.
/// Les empreintes ne sont pas recalculées ici (lecture fréquente).
pub fn installed(root: &Path, pins: &Pins) -> Option<Installed> {
    let dir = version_dir(root, pins);
    let marker: Marker = serde_json::from_slice(&std::fs::read(dir.join(VERIFIED)).ok()?).ok()?;
    if marker.version != pins.version {
        return None;
    }
    let terminal = dir.join(TERMINAL_DIR);
    let engine_dir = dir.join(ENGINE_DIR);
    let python = file_inside(&terminal, &marker.python)?;
    let coli = file_inside(&terminal, COLI)?;
    let shaders_dir = engine_dir.join(SHADERS);
    (engine_dir.join(COMPONENT).is_file() && shaders_dir.is_dir()).then_some(Installed {
        version: marker.version,
        dir,
        bytes: marker.bytes,
        python,
        coli,
        engine_dir,
        shaders_dir,
    })
}

/// `name` est le dossier d'une version (`2.5.0`) ou de son assemblage
/// (`2.5.0.part`) : il commence par un chiffre. Les autres dossiers du pack
/// (`downloads`, et ceux que les lots suivants y rangeront) n'en sont pas.
pub fn is_version_dir(name: &str) -> bool {
    let version = name.strip_suffix(".part").unwrap_or(name);
    version.starts_with(|c: char| c.is_ascii_digit()) && super::pins::valid_version(version)
}

/// Dossiers d'autres versions que `current` (ou d'assemblages abandonnés,
/// `.part`) sous `root`.
pub fn other_versions(root: &Path, current: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter(|name| name != current && is_version_dir(name))
        .collect();
    names.sort();
    names
}

/// Dossiers de bibliothèques listés par un fichier `ld.so.conf` (les lignes
/// `include` et les commentaires sont laissés : voir [`library_dirs`]).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn ld_conf_dirs(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(|line| line.split('#').next().unwrap_or_default().trim())
        .filter(|line| line.starts_with('/'))
        .map(PathBuf::from)
        .collect()
}

/// Dossiers où l'éditeur de liens de Linux cherche une bibliothèque :
/// les dossiers usuels des distributions (x86-64), puis ceux de
/// `/etc/ld.so.conf` et de `/etc/ld.so.conf.d/*.conf`. `LD_LIBRARY_PATH`
/// n'est pas lu : celui de l'app (AppImage) ne sera pas celui du moteur,
/// lancé dans un environnement vidé.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn library_dirs(etc: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [
        "/usr/lib",
        "/usr/lib64",
        "/lib",
        "/lib64",
        "/usr/lib/x86_64-linux-gnu",
        "/lib/x86_64-linux-gnu",
        "/usr/local/lib",
        "/usr/local/lib64",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    let mut files = vec![etc.join("ld.so.conf")];
    if let Ok(entries) = std::fs::read_dir(etc.join("ld.so.conf.d")) {
        let mut extra: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "conf")
            })
            .collect();
        extra.sort();
        files.extend(extra);
    }
    for file in files {
        if let Ok(text) = std::fs::read_to_string(file) {
            for dir in ld_conf_dirs(&text) {
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
    }
    dirs
}

/// Premier dossier de `dirs` qui contient la bibliothèque `name` (fichier ou
/// lien vers un fichier).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn find_library(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// La sortie de `ldconfig -p` liste `name` pour x86-64
/// (`\tlibgomp.so.1 (libc6,x86-64) => /usr/lib/libgomp.so.1`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn ldconfig_lists(output: &str, name: &str) -> bool {
    output.lines().any(|line| {
        let line = line.trim();
        line.strip_prefix(name)
            .is_some_and(|rest| rest.starts_with(" (") && rest.contains("x86-64"))
    })
}
