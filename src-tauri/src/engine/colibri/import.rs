//! Import d'un GGUF pour Colibrì (contrat 119 § 2) : `serve` ne prend pas
//! un GGUF nu, mais le dossier que l'import en fait (`config.json`,
//! `tokenizer*.json`, `generation_config.json`, et `gguf.json`, qui garde le
//! CHEMIN ABSOLU du fichier : les poids sont lus là où ils sont, rien n'est
//! copié). Quelques secondes, sans réseau.
//!
//! - Où : `<données>/engine/colibri/models/<clé>/`, la clé étant
//!   l'identifiant du modèle dans la base locale ([`dir_name`] : son nom de
//!   fichier sûr, plus une empreinte de l'identifiant exact).
//! - Quand le refaire ([`is_current`]) : l'app écrit, APRÈS un import
//!   réussi, sa marque [`MARKER`] (chemin, taille et date du fichier,
//!   version du pack). Un dossier sans marque (import interrompu), ou dont
//!   la marque ou `gguf.json` ne désignent plus ce fichier (dossier des
//!   modèles déplacé, fichier remplacé, pack mis à jour), est effacé et
//!   refait.
//! - Projecteur de vision : jamais lié (`--no-mmproj`, voir
//!   [`super::run::import_args`]) : texte seulement dans ce lot.
//! - Le dossier reçoit ensuite des fichiers de Colibrì lui-même
//!   (`.coli_analysis.json`, `.coli_usage.decode` à l'arrêt propre) : ils
//!   restent sous les données de l'app.
//! - La sortie de l'outil va dans `<données>/logs/colibri-import.log`
//!   (remplacé à chaque import, borné).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::ColibriRuntime;
use super::run::{self, Dirs, IMPORT_LOG, Settings, System};
use crate::engine::journal;
use crate::os_util::NoWindow;

/// Marque de l'app dans un dossier importé, écrite en dernier.
pub const MARKER: &str = ".chatonlm-import.json";
/// Pointeur de Colibrì vers le GGUF.
const POINTER: &str = "gguf.json";
/// Fichier que le serveur lit pour choisir la famille.
const CONFIG: &str = "config.json";
/// Sortie de l'outil gardée au journal, au plus.
const MAX_OUTPUT: usize = 64 * 1024;

/// Échec d'un import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportError {
    /// Fichier du modèle illisible, ou dossier d'import impossible à
    /// préparer.
    Io(String),
    /// L'interpréteur du pack n'a pas démarré (binaire bloqué, pack abîmé).
    Launch(String),
    /// L'outil a fini en erreur : fin de sa sortie.
    Failed(String),
    /// Pas fini dans le délai.
    Timeout,
    /// L'outil a fini sans erreur, mais le dossier n'est pas celui attendu.
    Incomplete,
}

impl ImportError {
    /// Code stable (journal, écran du moteur).
    pub fn code(&self) -> &'static str {
        match self {
            ImportError::Io(_) => "importIo",
            ImportError::Launch(_) => "importLaunch",
            ImportError::Failed(_) => "importFailed",
            ImportError::Timeout => "importTimeout",
            ImportError::Incomplete => "importIncomplete",
        }
    }

    /// Détail technique (anglais ou texte de l'outil), pour le journal.
    pub fn detail(&self) -> String {
        match self {
            ImportError::Io(detail) | ImportError::Launch(detail) | ImportError::Failed(detail) => {
                detail.clone()
            }
            ImportError::Timeout | ImportError::Incomplete => String::new(),
        }
    }
}

/// Ce qui identifie le fichier importé.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    /// Chemin absolu du GGUF (premier morceau d'un modèle découpé).
    pub gguf: String,
    pub size: u64,
    /// Date de modification, en millisecondes depuis 1970.
    pub modified_ms: i64,
    /// Version du pack qui a fait l'import.
    pub version: String,
}

/// Identité du fichier `gguf` pour le pack `version`.
pub fn identity(gguf: &Path, version: &str) -> std::io::Result<Identity> {
    let meta = std::fs::metadata(gguf)?;
    if !meta.is_file() {
        return Err(std::io::Error::from(std::io::ErrorKind::NotFound));
    }
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        });
    Ok(Identity {
        gguf: gguf.to_string_lossy().into_owned(),
        size: meta.len(),
        modified_ms,
        version: version.to_owned(),
    })
}

/// Nom du dossier d'import du modèle `id` (identifiant de la base locale) :
/// son nom de fichier sûr, plus une empreinte de l'identifiant exact (deux
/// identifiants qui ne diffèrent que par un caractère remplacé ne
/// partagent pas un dossier).
pub fn dir_name(id: &str) -> String {
    // FNV-1a 64 bits.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{}-{:08x}", journal::sanitized(id), hash as u32)
}

/// Efface le dossier importé du modèle `id` sous `models`
/// (`<données>/engine/colibri/models`), à la suppression du modèle ; absent :
/// rien. Seul CE dossier part : un lien n'est jamais suivi (`remove_dir_all`
/// retire le lien lui-même, et n'entre pas dans ceux qu'il rencontre), donc
/// ni le GGUF ni rien hors du dossier.
pub fn forget(models: &Path, id: &str) {
    let dir = models.join(dir_name(id));
    if std::fs::symlink_metadata(&dir).is_err() {
        return;
    }
    if let Err(error) = crate::tools::install::remove_dir_patiently(&dir) {
        // i18n-ignore : journal.
        crate::app_log!("chatonlm: the Colibrì import of {id} was not removed: {error}");
    }
}

/// Deux chemins désignent le même fichier, tels qu'écrits : exact sous
/// Linux ; sous Windows (`os.path.abspath` de Python y normalise), sans la
/// casse ni le sens des barres.
fn same_path(a: &str, b: &str, windows: bool) -> bool {
    if !windows {
        return a == b;
    }
    let norm = |path: &str| path.replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}

/// Le dossier `dir` est un import fini de CE fichier par CE pack : marque
/// de l'app identique, `gguf.json` qui désigne le fichier, `config.json`
/// présent.
pub fn is_current(dir: &Path, identity: &Identity, windows: bool) -> bool {
    let read = |name: &str| std::fs::read(dir.join(name)).ok();
    let Some(marker) =
        read(MARKER).and_then(|bytes| serde_json::from_slice::<Identity>(&bytes).ok())
    else {
        return false;
    };
    if marker != *identity {
        return false;
    }
    let Some(pointer) =
        read(POINTER).and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    else {
        return false;
    };
    pointer["gguf"]
        .as_str()
        .is_some_and(|gguf| same_path(gguf, &identity.gguf, windows))
        && dir.join(CONFIG).is_file()
}

/// Dossier importé du modèle `id` (fichier `gguf`), prêt pour `serve` :
/// celui déjà là s'il est à jour, sinon refait (l'ancien, ou un import
/// laissé à moitié, est d'abord effacé).
pub async fn ensure(
    settings: &Settings,
    dirs: &Dirs,
    runtime: &ColibriRuntime,
    id: &str,
    gguf: &Path,
) -> Result<PathBuf, ImportError> {
    let io = |error: std::io::Error| ImportError::Io(error.to_string());
    let identity = identity(gguf, &runtime.version).map_err(io)?;
    let out = dirs.models().join(dir_name(id));
    if is_current(&out, &identity, cfg!(windows)) {
        return Ok(out);
    }
    dirs.create().map_err(io)?;
    if out.exists() {
        std::fs::remove_dir_all(&out).map_err(io)?;
    }
    let environment = run::environment(runtime, dirs, &System::current(), None, cfg!(windows));
    let command = run::command(
        settings,
        runtime,
        dirs,
        run::import_args(runtime, gguf, &out),
        environment,
    );
    let mut command = tokio::process::Command::from(command);
    command.kill_on_drop(true).no_window();
    let child = command
        .spawn()
        .map_err(|error| ImportError::Launch(error.to_string()))?;
    let output = match tokio::time::timeout(settings.import_timeout, child.wait_with_output()).await
    {
        Err(_) => {
            // L'outil (lâché ici) est tué ; son dossier à moitié écrit part.
            let _ = std::fs::remove_dir_all(&out);
            return Err(ImportError::Timeout);
        }
        Ok(Err(error)) => {
            let _ = std::fs::remove_dir_all(&out);
            return Err(ImportError::Launch(error.to_string()));
        }
        Ok(Ok(output)) => output,
    };
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    if text.len() > MAX_OUTPUT {
        let mut from = text.len() - MAX_OUTPUT;
        while !text.is_char_boundary(from) {
            from += 1;
        }
        text.drain(..from);
    }
    let _ = std::fs::write(dirs.logs.join(IMPORT_LOG), &text);
    if !output.status.success() {
        let _ = std::fs::remove_dir_all(&out);
        let reason = run::tail(&text);
        return Err(ImportError::Failed(if reason.is_empty() {
            crate::process::describe_exit(Some(output.status))
        } else {
            reason
        }));
    }
    // Marque écrite en dernier : sans elle, le dossier est à refaire.
    let marker =
        serde_json::to_vec(&identity).map_err(|error| ImportError::Io(error.to_string()))?;
    std::fs::write(out.join(MARKER), marker).map_err(|_| ImportError::Incomplete)?;
    if !is_current(&out, &identity, cfg!(windows)) {
        let _ = std::fs::remove_dir_all(&out);
        return Err(ImportError::Incomplete);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity_of(gguf: &str) -> Identity {
        Identity {
            gguf: gguf.into(),
            size: 5,
            modified_ms: 42,
            version: "2.5.0".into(),
        }
    }

    /// Écrit un import complet dans `dir`.
    fn write_import(dir: &Path, identity: &Identity) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(CONFIG), r#"{"model_type":"qwen3"}"#).unwrap();
        std::fs::write(
            dir.join(POINTER),
            serde_json::json!({ "format": "colibri-gguf-v1", "gguf": identity.gguf, "mode": "link" })
                .to_string(),
        )
        .unwrap();
        std::fs::write(dir.join(MARKER), serde_json::to_vec(identity).unwrap()).unwrap();
    }

    #[test]
    fn the_folder_name_is_safe_and_unique() {
        let name = dir_name("unsloth/Qwen3-8B-GGUF:Q4_K_M");
        assert!(name.starts_with("unsloth_Qwen3-8B-GGUF_Q4_K_M-"));
        assert!(
            name.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        );
        assert_eq!(name, dir_name("unsloth/Qwen3-8B-GGUF:Q4_K_M"));
        // Même nom de fichier sûr, identifiants différents : deux dossiers.
        assert_ne!(dir_name("a/b:Q"), dir_name("a_b:Q"));
        assert_ne!(dir_name("a/b:Q"), dir_name("a/b_Q"));
    }

    /// Un import est repris seulement s'il est fini et désigne ce fichier,
    /// tel qu'il est, pour ce pack.
    #[test]
    fn an_import_is_kept_only_for_the_same_file() {
        let dir = crate::engine::tests::temp_dir();
        let out = dir.path().join("m");
        let identity = identity_of("/models/m.gguf");
        assert!(!is_current(&out, &identity, false), "nothing there");
        write_import(&out, &identity);
        assert!(is_current(&out, &identity, false));
        // Fichier déplacé, remplacé (taille, date), pack mis à jour.
        for changed in [
            Identity {
                gguf: "/elsewhere/m.gguf".into(),
                ..identity.clone()
            },
            Identity {
                size: 6,
                ..identity.clone()
            },
            Identity {
                modified_ms: 43,
                ..identity.clone()
            },
            Identity {
                version: "2.6.0".into(),
                ..identity.clone()
            },
        ] {
            assert!(!is_current(&out, &changed, false), "{changed:?}");
        }
        // `gguf.json` désigne un autre fichier que la marque.
        std::fs::write(out.join(POINTER), r#"{"gguf":"/old/m.gguf"}"#).unwrap();
        assert!(!is_current(&out, &identity, false));
        write_import(&out, &identity);
        // Import laissé à moitié : sans marque, sans `config.json`, ou
        // marque illisible.
        std::fs::remove_file(out.join(MARKER)).unwrap();
        assert!(!is_current(&out, &identity, false));
        write_import(&out, &identity);
        std::fs::remove_file(out.join(CONFIG)).unwrap();
        assert!(!is_current(&out, &identity, false));
        write_import(&out, &identity);
        std::fs::write(out.join(MARKER), b"{").unwrap();
        assert!(!is_current(&out, &identity, false));
    }

    /// Sous Windows, Python réécrit le chemin (barres, casse du lecteur) :
    /// le même fichier est reconnu ; sous Linux, la casse compte.
    #[test]
    fn paths_are_compared_like_the_system_does() {
        assert!(same_path(r"C:\Models\m.gguf", "c:/models/M.gguf", true));
        assert!(!same_path(r"C:\Models\m.gguf", r"C:\Models\n.gguf", true));
        assert!(!same_path("/models/m.gguf", "/models/M.gguf", false));
        assert!(same_path("/models/m.gguf", "/models/m.gguf", false));
    }

    #[test]
    fn the_identity_follows_the_file() {
        let dir = crate::engine::tests::temp_dir();
        let gguf = dir.path().join("m.gguf");
        assert!(identity(&gguf, "2.5.0").is_err(), "missing file");
        std::fs::write(&gguf, b"GGUF1").unwrap();
        let first = identity(&gguf, "2.5.0").unwrap();
        assert_eq!(first.size, 5);
        assert_eq!(first.gguf, gguf.to_string_lossy());
        assert_eq!(first.version, "2.5.0");
        std::fs::write(&gguf, b"GGUF-longer").unwrap();
        assert_ne!(identity(&gguf, "2.5.0").unwrap(), first);
        // Un dossier n'est pas un modèle.
        assert!(identity(dir.path(), "2.5.0").is_err());
    }

    #[test]
    fn every_failure_has_its_own_code() {
        let all = [
            ImportError::Io(String::new()),
            ImportError::Launch(String::new()),
            ImportError::Failed(String::new()),
            ImportError::Timeout,
            ImportError::Incomplete,
        ];
        let codes: std::collections::BTreeSet<_> = all.iter().map(ImportError::code).collect();
        assert_eq!(codes.len(), all.len());
    }
}
