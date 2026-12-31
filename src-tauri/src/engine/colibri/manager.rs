//! Pack Colibrì de l'écran du moteur (état Tauri [`Colibri`]) : état,
//! accord puis téléchargement des deux archives du système par la file
//! commune des téléchargements (reprise par `Range`, progression limitée à
//! quatre émissions par seconde, annulation), vérification (SHA-256 des
//! archives contre les épingles AVANT toute extraction, bibliothèque du
//! système, extraction sûre, contrôle des deux lots), bascule d'un coup,
//! réglage marche/arrêt et retrait. Chaque changement part vers la page
//! ([`STATUS_EVENT`]). Rien ici ne lance un fichier du pack.
//!
//! Adresse : la Release de l'auteur, épinglée ([`Pins::url`]) ; essais
//! (builds de débogage et e2e seulement, jamais le build de production) :
//! `CHATONLM_COLIBRI_URL` (dossier des deux archives).
//!
//! Erreurs : un code ([`ColibriError`]) que la page traduit, et un détail
//! technique à part ; la page ne compare jamais un texte du moteur.
//! Une erreur laisse l'étape à `Absent` (ou `Installed` si un pack était
//! déjà là : il reste intact) avec son code.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use serde::Serialize;
use ts_rs::TS;

use super::archive::{self, Kind, Rules};
use super::pins::Pins;
use super::{DOWNLOADS, Pack, Platform, pack};
use crate::dictation::downloads::{
    DownloadItem, ItemFile, Options, SpeechDownload, SpeechDownloadState, SpeechDownloads,
};
use crate::engine::cuda::manager::retry_busy;
use crate::engine::cuda::pack::sha256_file;
use crate::error::{AppError, AppResult};
use crate::i18n::t;
use crate::tools::install::remove_dir_patiently;

/// Événement de l'état du pack vers la page.
pub const STATUS_EVENT: &str = "engine-colibri";
/// Identifiant du pack dans la file.
const QUEUE_ID: &str = "colibri";
/// Variable de l'adresse d'essai (dossier des archives).
pub const TEST_URL_ENV: &str = "CHATONLM_COLIBRI_URL";
/// Place prise par l'extraction, en multiple des archives (Linux 2.5.0 :
/// 372 Mo extraits pour 119 Mo, soit 3,1 ; les .zip de Windows n'ont pas
/// été mesurés). Les archives et le pack extrait coexistent un instant.
const EXTRACTED_FACTOR: u64 = 4;
/// Attente au plus d'une installation en cours avant un retrait.
const BUSY_WAIT: Duration = Duration::from_secs(120);
/// Nouveaux essais d'un renommage refusé un instant (Windows : antivirus).
const BUSY_TRIES: u32 = 10;
const BUSY_PAUSE: Duration = Duration::from_millis(500);

/// Étape du pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ColibriPhase {
    /// Pas installé (ni en cours).
    Absent,
    /// En file ou en téléchargement.
    Downloading,
    /// Empreintes, extraction et contrôle des deux lots.
    Verifying,
    Installed,
    /// Retrait en cours.
    Removing,
}

/// Raison du dernier échec (traduite par la page).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ColibriError {
    /// Téléchargement : réseau, serveur, fichier retiré de la Release.
    Network,
    /// Une archive n'a pas l'empreinte épinglée (rien n'a été extrait).
    Checksum,
    /// Place insuffisante sur le disque.
    Space,
    /// Archive refusée à l'extraction (chemin ou lien sortant, fichier
    /// spécial, trop grosse, illisible).
    Extraction,
    /// Pack extrait qui ne correspond pas à ses manifestes (fichier du
    /// moteur altéré, interpréteur ou `coli` absent, autre version).
    Verification,
    /// Bibliothèque du système absente (Linux : `libgomp.so.1`, nommée
    /// dans le détail).
    MissingLibrary,
    /// Arrêté par l'utilisateur (les archives reçues sont gardées).
    Cancelled,
    /// Écriture sur le disque refusée.
    Io,
}

/// État du pack (écran du moteur).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ColibriStatus {
    /// Ce système a un pack (Linux et Windows x86-64).
    pub supported: bool,
    pub phase: ColibriPhase,
    pub completed_bytes: u64,
    pub total_bytes: u64,
    /// À télécharger (les deux archives épinglées de ce système).
    pub download_bytes: u64,
    /// Version épinglée de Colibrì.
    pub version: String,
    /// Taille du pack installé.
    pub installed_bytes: Option<u64>,
    /// Un pack d'une autre version est là (à remplacer).
    pub stale: bool,
    pub enabled: bool,
    /// Installé, vérifié et activé.
    pub active: bool,
    /// Dernier échec.
    pub error: Option<ColibriError>,
    /// Détail technique du dernier échec (bibliothèque absente, fichier en
    /// cause, message de la file), pour le diagnostic.
    pub error_detail: Option<String>,
    /// Page du projet Colibrì.
    pub homepage: String,
}

/// Échec d'une installation : code pour la page, détail pour le diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub code: ColibriError,
    pub detail: String,
}

impl Failure {
    fn new(code: ColibriError, detail: impl Into<String>) -> Failure {
        Failure {
            code,
            detail: detail.into(),
        }
    }
}

/// Le pack dans la file : les deux archives de la Release.
struct ColibriItem {
    pins: Pins,
}

impl DownloadItem for ColibriItem {
    fn id(&self) -> &str {
        QUEUE_ID
    }

    fn name(&self) -> &str {
        "Colibrì"
    }

    /// `base` : dossier imposé par les essais, sinon celui de l'épingle.
    fn files(&self, base: Option<&str>) -> Vec<ItemFile> {
        let base = base.unwrap_or(&self.pins.url).trim_end_matches('/');
        self.pins
            .archives()
            .into_iter()
            .map(|archive| ItemFile {
                path: archive.file.clone(),
                size: archive.size,
                sha256: archive.sha256.clone(),
                local: PathBuf::from(&archive.file),
                url: format!("{base}/{}", archive.file),
            })
            .collect()
    }
}

/// Contrôle de la file : la taille seulement. L'empreinte est calculée par
/// [`install_from`], avant l'extraction, y compris pour une archive déjà
/// là (que la file ne recontrôle pas) : un seul endroit dit « empreinte
/// fausse » ([`ColibriError::Checksum`]).
fn size_only(path: &Path, size: u64, _sha256: &str) -> std::io::Result<bool> {
    Ok(std::fs::metadata(path)?.len() == size)
}

/// Recherche de la bibliothèque du système qui manque.
pub(crate) type MissingLibrary = fn() -> Option<&'static str>;

/// Ce que les essais imposent ; par défaut, la production.
#[derive(Clone, Debug)]
pub(crate) struct Sources {
    /// Dossier des archives ; `None` : [`TEST_URL_ENV`] (builds d'essai),
    /// sinon l'adresse épinglée.
    pub url: Option<String>,
    /// Place libre imposée.
    pub free_space: Option<u64>,
    pub missing_library: MissingLibrary,
    /// Plus aucun octet reçu pendant ce délai : échec (reprise possible).
    pub read_timeout: Duration,
}

impl Default for Sources {
    fn default() -> Self {
        Sources {
            url: None,
            free_space: None,
            missing_library: super::missing_library,
            read_timeout: Options::default().read_timeout,
        }
    }
}

#[derive(Default)]
struct State {
    installing: Option<Arc<AtomicBool>>,
    removing: bool,
    download: Option<SpeechDownload>,
    error: Option<Failure>,
}

type Emit = Box<dyn Fn(&ColibriStatus) + Send + Sync>;

struct Inner {
    pack: Pack,
    queue: OnceLock<SpeechDownloads>,
    state: parking_lot::Mutex<State>,
    /// Vrai pendant un retrait (comme `State::removing`) : une seconde
    /// demande de retrait attend qu'il retombe ([`Colibri::removal_done`]).
    removal: tokio::sync::watch::Sender<bool>,
    emit: Emit,
    sources: Sources,
}

/// Un retrait en cours ([`Colibri::begin_removal`]) : tant qu'il vit, le
/// pack n'est donné à aucun lancement et l'état dit « retrait » ; lâché,
/// tout revient et la page est prévenue.
pub struct Removal(Arc<Inner>);

impl Drop for Removal {
    fn drop(&mut self) {
        self.0.pack.set_removing(false);
        self.0.state.lock().removing = false;
        self.0.removal.send_replace(false);
        self.0.emit_now();
    }
}

/// Pack Colibrì de l'app (état Tauri).
#[derive(Clone)]
pub struct Colibri(Arc<Inner>);

impl Colibri {
    /// `emit` reçoit l'état à chaque changement.
    pub fn new(pack: Pack, emit: impl Fn(&ColibriStatus) + Send + Sync + 'static) -> Colibri {
        Self::with_sources(pack, emit, Sources::default())
    }

    pub(crate) fn with_sources(
        pack: Pack,
        emit: impl Fn(&ColibriStatus) + Send + Sync + 'static,
        sources: Sources,
    ) -> Colibri {
        let inner = Arc::new(Inner {
            pack,
            queue: OnceLock::new(),
            state: parking_lot::Mutex::new(State::default()),
            removal: tokio::sync::watch::channel(false).0,
            emit: Box::new(emit),
            sources,
        });
        let weak: Weak<Inner> = Arc::downgrade(&inner);
        let queue = SpeechDownloads::with_options(
            move |list| {
                if let Some(inner) = weak.upgrade() {
                    inner.state.lock().download =
                        list.iter().find(|item| item.id == QUEUE_ID).cloned();
                    inner.emit_now();
                }
            },
            inner.pack.root().join(DOWNLOADS),
            Options {
                max_running: 1,
                base_url: inner.sources.url.clone(),
                test_env: TEST_URL_ENV,
                read_timeout: inner.sources.read_timeout,
                find: Arc::new(|_| None),
                verify: size_only,
                count_ending_tasks: true,
                // La Release est en https (les faux serveurs des essais, en
                // http, ne sont pas concernés).
                https_only: true,
                ..Options::default()
            },
        );
        let weak = Arc::downgrade(&inner);
        queue.on_installed(move |id| {
            if id == QUEUE_ID
                && let Some(inner) = weak.upgrade()
            {
                Colibri(inner).assemble();
            }
        });
        let _ = inner.queue.set(queue);
        Colibri(inner)
    }

    fn queue(&self) -> &SpeechDownloads {
        self.0.queue.get().expect("file créée par Colibri::new")
    }

    /// Pack sur le disque (celui du moteur de texte) ; essais.
    #[cfg(all(test, unix))]
    pub(crate) fn pack(&self) -> &Pack {
        &self.0.pack
    }

    /// État lu maintenant.
    pub fn status(&self) -> ColibriStatus {
        self.0.snapshot()
    }

    /// Télécharge et installe le pack ; `accept` : l'utilisateur a accepté
    /// d'installer ce logiciel tiers aux binaires non signés. Déjà en
    /// cours : rien. Place insuffisante : dite par l'état (code `Space`).
    pub async fn install(&self, accept: bool) -> AppResult<()> {
        if !accept {
            return Err(AppError::Invalid(t!("engine.colibri.consentRequired")));
        }
        let (Some(_), Some(pins)) = (self.0.pack.platform(), self.0.pack.pins().cloned()) else {
            return Err(AppError::Invalid(t!("engine.colibri.unsupported")));
        };
        {
            let mut state = self.0.state.lock();
            let downloading = state
                .download
                .as_ref()
                .is_some_and(|download| active(download.state));
            if state.installing.is_some() || state.removing || downloading {
                return Ok(());
            }
            state.error = None;
        }
        let root = self.0.pack.root().to_path_buf();
        let free = self
            .0
            .sources
            .free_space
            .or_else(|| crate::disk::free_space_for(&root));
        if let Some(problem) =
            crate::image_models::downloads::space_problem(needed_bytes(&pins), free)
        {
            self.0.fail(Failure::new(ColibriError::Space, problem));
            return Ok(());
        }
        self.queue().enqueue(Arc::new(ColibriItem { pins }));
        Ok(())
    }

    /// Arrête le téléchargement ou l'installation en cours (archives et
    /// morceaux gardés : un nouveau téléchargement reprend).
    pub fn cancel(&self) {
        if let Some(flag) = self.0.state.lock().installing.as_ref() {
            flag.store(true, Ordering::Relaxed);
        }
        self.queue().cancel(QUEUE_ID);
        self.0.emit_now();
    }

    /// Réglage marche/arrêt. Pendant un retrait : sans effet (la marque du
    /// réglage serait écrite dans le dossier en cours d'effacement).
    pub fn set_enabled(&self, enabled: bool) -> AppResult<()> {
        if self.0.state.lock().removing {
            return Ok(());
        }
        self.0.pack.set_enabled(enabled)?;
        self.0.emit_now();
        Ok(())
    }

    /// Début d'un retrait : dès maintenant, le pack n'est plus donné à un
    /// lancement ([`Pack::runtime`]) et l'état dit « retrait » (la page est
    /// prévenue AVANT le déchargement du modèle servi, qui peut durer).
    /// `None` : un retrait est déjà en cours (second clic) ; l'appelant
    /// l'attend ([`Colibri::removal_done`]) au lieu d'en lancer un second.
    pub fn begin_removal(&self) -> Option<Removal> {
        {
            let mut state = self.0.state.lock();
            if state.removing {
                return None;
            }
            state.removing = true;
        }
        self.0.pack.set_removing(true);
        self.0.removal.send_replace(true);
        self.0.emit_now();
        Some(Removal(self.0.clone()))
    }

    /// Attend la fin du retrait en cours ; aucun : rend aussitôt.
    pub async fn removal_done(&self) {
        let mut removal = self.0.removal.subscribe();
        let _ = removal.wait_for(|removing| !*removing).await;
    }

    /// Retire le pack ([`Colibri::begin_removal`], puis
    /// [`Colibri::finish_removal`]) ; un retrait déjà en cours est attendu,
    /// sans en lancer un second. Essais : l'app passe par la commande
    /// `colibri_remove`, qui décharge le modèle servi entre les deux.
    #[cfg(test)]
    pub(crate) async fn remove(&self) -> AppResult<()> {
        match self.begin_removal() {
            Some(removal) => self.finish_removal(removal).await,
            None => {
                self.removal_done().await;
                Ok(())
            }
        }
    }

    /// Retire le pack : toutes les versions, les archives et le réglage.
    /// Pendant le retrait (`removal`), le pack n'est plus donné à un
    /// lancement ; une installation en cours (extraction, contrôle,
    /// renommage : tâche bloquante) est d'abord arrêtée et attendue.
    pub async fn finish_removal(&self, removal: Removal) -> AppResult<()> {
        self.cancel();
        let _ = self
            .queue()
            .wait_idle(QUEUE_ID, Duration::from_secs(5))
            .await;
        let deadline = std::time::Instant::now() + BUSY_WAIT;
        while self.installing() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.queue().dismiss(QUEUE_ID);
        let root = self.0.pack.root().to_path_buf();
        let result = tauri::async_runtime::spawn_blocking(move || remove_dir_patiently(&root))
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;
        {
            let mut state = self.0.state.lock();
            state.download = None;
            state.error = None;
        }
        // Fin du retrait : la page est prévenue.
        drop(removal);
        result.map_err(|error| {
            AppError::System(t!(
                "engine.colibri.removeFailed",
                reason = error.to_string()
            ))
        })
    }

    /// Assemblage en cours.
    fn installing(&self) -> bool {
        self.0.state.lock().installing.is_some()
    }

    /// Essais : une installation en cours (tenue jusqu'à
    /// [`Colibri::release_install`]).
    #[cfg(test)]
    pub(crate) fn hold_install(&self) {
        self.0.state.lock().installing = Some(Arc::new(AtomicBool::new(false)));
    }

    #[cfg(test)]
    pub(crate) fn release_install(&self) {
        self.0.state.lock().installing = None;
    }

    /// Sortie de l'app : téléchargement arrêté (archives et morceaux
    /// gardés), assemblage en cours interrompu.
    pub async fn stop_all(&self, limit: Duration) {
        if let Some(flag) = self.0.state.lock().installing.as_ref() {
            flag.store(true, Ordering::Relaxed);
        }
        self.queue().stop_all(limit).await;
    }

    /// Archives reçues : vérification, extraction et mise en place (tâche
    /// bloquante).
    fn assemble(&self) {
        let (Some(platform), Some(pins)) = (self.0.pack.platform(), self.0.pack.pins().cloned())
        else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.0.state.lock().installing = Some(cancel.clone());
        self.0.emit_now();
        let this = self.clone();
        crate::process::spawn_task(async move {
            let root = this.0.pack.root().to_path_buf();
            let flag = cancel.clone();
            let missing_library = this.0.sources.missing_library;
            let result = tauri::async_runtime::spawn_blocking(move || {
                install_from(&root, platform, &pins, &missing_library, &flag)
            })
            .await
            .unwrap_or_else(|error| Err(Failure::new(ColibriError::Io, error.to_string())));
            this.queue().dismiss(QUEUE_ID);
            {
                let mut state = this.0.state.lock();
                state.installing = None;
                state.download = None;
                state.error = result.err();
                if let Some(failure) = &state.error
                    && failure.code != ColibriError::Cancelled
                {
                    // i18n-ignore : journal.
                    crate::app_log!(
                        "chatonlm: Colibri pack not installed ({:?}): {}",
                        failure.code,
                        failure.detail
                    );
                }
            }
            this.0.emit_now();
        });
    }
}

/// Téléchargement actif dans la file.
fn active(state: SpeechDownloadState) -> bool {
    matches!(
        state,
        SpeechDownloadState::Queued
            | SpeechDownloadState::Downloading
            | SpeechDownloadState::Verifying
    )
}

/// Place demandée avant de télécharger : les archives, et le pack extrait.
pub(crate) fn needed_bytes(pins: &Pins) -> u64 {
    pins.download_bytes().saturating_mul(1 + EXTRACTED_FACTOR)
}

impl Inner {
    fn snapshot(&self) -> ColibriStatus {
        let state = self.state.lock();
        let pack = &self.pack;
        let pins = pack.pins().filter(|_| pack.platform().is_some());
        let installed = pack.installed();
        let download = state.download.as_ref();
        let downloading = download.filter(|download| active(download.state));
        // Archives reçues, assemblage pas encore commencé : déjà « vérification ».
        let received = download.is_some_and(|download| download.state == SpeechDownloadState::Done);
        let phase = if state.removing {
            ColibriPhase::Removing
        } else if state.installing.is_some() || received {
            ColibriPhase::Verifying
        } else if downloading.is_some() {
            ColibriPhase::Downloading
        } else if installed.is_some() {
            ColibriPhase::Installed
        } else {
            ColibriPhase::Absent
        };
        let busy = matches!(
            phase,
            ColibriPhase::Downloading | ColibriPhase::Verifying | ColibriPhase::Removing
        );
        let failure = if busy {
            None
        } else {
            state.error.clone().or_else(|| match download {
                Some(download) if download.state == SpeechDownloadState::Failed => {
                    Some(Failure::new(
                        ColibriError::Network,
                        download.error.clone().unwrap_or_default(),
                    ))
                }
                Some(download) if download.state == SpeechDownloadState::Cancelled => {
                    Some(Failure::new(ColibriError::Cancelled, ""))
                }
                _ => None,
            })
        };
        let enabled = pack.enabled();
        ColibriStatus {
            supported: pins.is_some(),
            phase,
            completed_bytes: downloading.map_or(0, |download| download.completed_bytes),
            total_bytes: downloading.map_or(0, |download| download.total_bytes),
            download_bytes: pins.map_or(0, Pins::download_bytes),
            version: pins.map_or_else(String::new, |pins| pins.version.clone()),
            installed_bytes: installed.as_ref().map(|installed| installed.bytes),
            stale: installed.is_none()
                && pins.is_some_and(|pins| {
                    pack::other_versions(pack.root(), &pins.version)
                        .iter()
                        .any(|name| !name.ends_with(".part"))
                }),
            enabled,
            active: installed.is_some() && enabled && !state.removing,
            error: failure.as_ref().map(|failure| failure.code),
            error_detail: failure
                .map(|failure| failure.detail)
                .filter(|detail| !detail.is_empty()),
            homepage: pins.map_or_else(String::new, |pins| pins.homepage.clone()),
        }
    }

    fn emit_now(&self) {
        (self.emit)(&self.snapshot());
    }

    /// Échec dit à la page (et au journal).
    fn fail(&self, failure: Failure) {
        // i18n-ignore : journal.
        crate::app_log!(
            "chatonlm: Colibri pack not installed ({:?}): {}",
            failure.code,
            failure.detail
        );
        self.state.lock().error = Some(failure);
        self.emit_now();
    }
}

/// [`retry_busy`] de ce système.
fn patiently<T>(op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    retry_busy(cfg!(windows), BUSY_TRIES, BUSY_PAUSE, op)
}

/// Les deux archives reçues ont la taille et le SHA-256 épinglés ; une
/// archive fausse est effacée (le prochain essai la retélécharge).
fn check_archives(downloads: &Path, pins: &Pins, cancel: &AtomicBool) -> Result<(), Failure> {
    for archive in pins.archives() {
        if cancel.load(Ordering::Relaxed) {
            return Err(Failure::new(ColibriError::Cancelled, ""));
        }
        let path = downloads.join(&archive.file);
        let size = std::fs::metadata(&path)
            .map_err(|error| Failure::new(ColibriError::Io, format!("{}: {error}", archive.file)))?
            .len();
        let matches = size == archive.size
            && sha256_file(&path)
                .map_err(|error| {
                    Failure::new(ColibriError::Io, format!("{}: {error}", archive.file))
                })?
                .eq_ignore_ascii_case(&archive.sha256);
        if !matches {
            let _ = std::fs::remove_file(&path);
            return Err(Failure::new(ColibriError::Checksum, archive.file.clone()));
        }
    }
    Ok(())
}

/// Installe le pack depuis les archives de `<racine>/downloads` :
/// 1. taille et SHA-256 de chaque archive contre l'épingle, avant toute
///    extraction ;
/// 2. bibliothèque du système (Linux), sans lancer un fichier du pack ;
/// 3. extraction sûre des deux lots dans `<version>.part/` (`terminal`,
///    `engine`), contrôle de chacun ([`pack::check_terminal`],
///    [`pack::check_engine`]), marque du pack vérifié ;
/// 4. bascule : `<version>.part` renommé en `<version>` ;
/// 5. archives et autres versions effacées.
///
/// Un échec efface `<version>.part` et laisse intact le pack déjà installé
/// (sauf à l'étape 4, où l'ancien dossier de la même version est remplacé).
pub(crate) fn install_from(
    root: &Path,
    platform: Platform,
    pins: &Pins,
    missing_library: &dyn Fn() -> Option<&'static str>,
    cancel: &AtomicBool,
) -> Result<(), Failure> {
    let io = |error: std::io::Error| Failure::new(ColibriError::Io, error.to_string());
    let downloads = root.join(DOWNLOADS);
    check_archives(&downloads, pins, cancel)?;
    if platform == Platform::Linux
        && let Some(library) = missing_library()
    {
        return Err(Failure::new(ColibriError::MissingLibrary, library));
    }
    let target = pack::version_dir(root, pins);
    let part = root.join(format!("{}.part", pins.version));
    remove_dir_patiently(&part).map_err(io)?;
    std::fs::create_dir_all(&part).map_err(io)?;
    let result = (|| {
        let rules = Rules::of(platform == Platform::Windows);
        let mut bytes = 0u64;
        for (archive, name, marker) in [
            (&pins.terminal, pack::TERMINAL_DIR, pack::BUNDLE),
            (&pins.engine, pack::ENGINE_DIR, pack::COMPONENT),
        ] {
            let extraction = |error: std::io::Error| {
                Failure::new(
                    ColibriError::Extraction,
                    format!("{}: {error}", archive.file),
                )
            };
            let kind = Kind::of(&archive.file)
                // i18n-ignore : détail technique, dans un message traduit.
                .ok_or_else(|| extraction(std::io::Error::other("unknown archive format")))?;
            let raw = part.join(format!("{name}.raw"));
            std::fs::create_dir(&raw).map_err(io)?;
            let extracted =
                archive::extract_tree(&downloads.join(&archive.file), kind, &raw, rules, cancel)
                    .map_err(extraction)?;
            bytes = bytes.saturating_add(extracted.bytes);
            // Le dossier de tête de l'archive, s'il y en a un, disparaît.
            let lot = archive::lot_root(&raw, marker).map_err(extraction)?;
            patiently(|| std::fs::rename(&lot, part.join(name))).map_err(io)?;
            if lot != raw {
                std::fs::remove_dir(&raw).map_err(io)?;
            }
        }
        let verification = |detail: String| Failure::new(ColibriError::Verification, detail);
        let python = pack::check_terminal(&part.join(pack::TERMINAL_DIR), &pins.version, platform)
            .map_err(verification)?;
        pack::check_engine(&part.join(pack::ENGINE_DIR), &pins.version, cancel)
            .map_err(verification)?;
        if cancel.load(Ordering::Relaxed) {
            return Err(Failure::new(ColibriError::Cancelled, ""));
        }
        pack::write_marker(&part, &pins.version, bytes, &python).map_err(io)?;
        remove_dir_patiently(&target).map_err(io)?;
        patiently(|| std::fs::rename(&part, &target)).map_err(io)
    })();
    if let Err(failure) = result {
        let _ = remove_dir_patiently(&part);
        return Err(if cancel.load(Ordering::Relaxed) {
            Failure::new(ColibriError::Cancelled, "")
        } else {
            failure
        });
    }
    // Archives et autres versions : un reste (fichier ouvert sous Windows)
    // n'empêche rien.
    let _ = std::fs::remove_dir_all(&downloads);
    for name in pack::other_versions(root, &pins.version) {
        let _ = std::fs::remove_dir_all(root.join(name));
    }
    Ok(())
}
