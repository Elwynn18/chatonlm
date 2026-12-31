//! Accès aux modèles de langage pour toute l'app (contrat 102 § 1.2) :
//! modèles locaux du moteur llama.cpp ([`crate::engine`]), modèles distants
//! (crochet [`remote::RemoteModels`], lot L7), réglages lus à chaque appel,
//! et point d'appel prêt ([`Session`]) pour le client d'inférence
//! ([`crate::inference`]).
//!
//! - [`ids`] : identifiants (local, `@remote/<fournisseur>/<modèle>`) ;
//!   [`models`] : façade du sélecteur et de l'onglet Models ; [`errors`] :
//!   erreurs et leur code pour la page ; [`defaults`] : réglages repris
//!   d'Ollama appliqués aux requêtes.
//! - [`Access`] est un état Tauri (cloné à volonté). Un appelant qui n'a que
//!   la base passe par [`access_for`].

pub mod defaults;
pub mod errors;
pub mod ids;
pub mod models;
pub mod remote;
#[cfg(test)]
pub(crate) mod testing;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use tokio_util::sync::CancellationToken;

use crate::engine::{Engine, KeepAlive, Lease, LoadOptions};
use crate::error::AppResult;
use crate::hub::downloads::HubDownloads;
use crate::inference::{self, ChatRequest, Endpoint, InferenceError, Message};
use crate::local_models::ModelCapabilities;
use crate::search::WebSearch;
use crate::store::Store;
use crate::store::model_import::ModelDefaults;
pub use errors::LlmError;
use ids::Target;
use remote::RemoteModels;

/// Accès aux modèles (état Tauri ; `Arc` dedans).
#[derive(Clone)]
pub struct Access {
    inner: Arc<Inner>,
}

struct Inner {
    engine: Engine,
    store: Store,
    data_dir: PathBuf,
    remote: Arc<dyn RemoteModels>,
    web_search: Arc<WebSearch>,
    downloads: HubDownloads,
}

/// Réglages de l'app qui comptent pour une requête, lus à chaque appel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prefs {
    /// Contexte réglé (0 : défaut du modèle, puis du moteur).
    pub context_length: u32,
    /// Durée en mémoire (secondes ; 0 : défaut, négatif : toujours).
    pub keep_alive: i64,
    /// Modèles distants permis (réglage `remoteModels`).
    pub remote_models: bool,
    /// Recherche web activée (réglage `webSearchEnabled`).
    pub web_search: bool,
}

impl Prefs {
    pub fn of(settings: &crate::store::settings::Settings) -> Prefs {
        Prefs {
            context_length: settings.context_length,
            keep_alive: settings.keep_alive,
            remote_models: settings.remote_models,
            web_search: settings.web_search_enabled,
        }
    }
}

/// Options d'une ouverture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenOptions {
    /// Contexte imposé par l'appelant (FIM, visite) ; `None` : réglage, puis
    /// défaut repris du modèle, puis moteur.
    pub ctx: Option<u32>,
    /// `None` : réglage `keep_alive`.
    pub keep_alive: Option<KeepAlive>,
    pub cpu_only: bool,
    /// L'appelant ne fait que converser (page de conversation, mode vocal,
    /// Easy Link, bouton Load) : un modèle servi par Colibrì lui convient.
    /// Faux (par défaut) : tout autre travail (Étude, Atelier, correction,
    /// polissage de la dictée, synthèse d'une transcription, visite…) ;
    /// l'ouverture d'un modèle que Colibrì sert, ou servirait, est alors
    /// refusée AVANT tout chargement ([`LlmError::ConversationOnly`]) :
    /// Colibrì n'a ni schéma JSON, ni `/tokenize`, ni `/infill` (contrat 119
    /// § 3), et ces travaux ne doivent pas déloger les autres modèles pour
    /// un moteur qui ne les sert pas.
    pub conversation: bool,
}

/// Point d'appel prêt pour des requêtes : un modèle local tenu par le
/// moteur (son `Lease` vit autant que la session), ou un modèle distant.
pub struct Session {
    /// Identifiant canonique (base locale, ou `@remote/…`).
    pub id: String,
    /// Local : `127.0.0.1` et la clé du processus ; distant : le fournisseur.
    pub endpoint: Endpoint,
    /// Contexte du processus (`-c`) ; distant : contexte annoncé, sinon
    /// `None`.
    pub context: Option<u32>,
    /// Capacités du modèle (le chat lit celles de [`models::details`]).
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "contrat 102 § 1.2, lu par les essais")
    )]
    pub capabilities: ModelCapabilities,
    pub remote: bool,
    /// Sur le processeur après l'échec de la carte (l'escargot de la page
    /// lit l'état du moteur).
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "contrat 102 § 1.2, lu par les essais")
    )]
    pub cpu_fallback: bool,
    /// Réglages repris d'Ollama (modèle local importé).
    defaults: Option<ModelDefaults>,
    /// Nom du modèle chez le fournisseur (distant), écrit dans les requêtes.
    model: Option<String>,
    /// Nom du fournisseur choisi par l'utilisateur (distant), repris dans les
    /// textes d'erreur.
    provider_name: Option<String>,
    lease: Option<Lease>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("id", &self.id)
            .field("endpoint", &self.endpoint)
            .field("context", &self.context)
            .field("remote", &self.remote)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Session d'un modèle distant (crochet [`remote::RemoteModels`]) :
    /// `id` = `@remote/<fournisseur>/<modèle>`, `model` = nom du
    /// fournisseur, `provider_name` = nom choisi par l'utilisateur,
    /// `context` = contexte annoncé.
    pub fn remote(
        id: String,
        model: String,
        provider_name: String,
        endpoint: Endpoint,
        context: Option<u32>,
        capabilities: ModelCapabilities,
    ) -> Session {
        Session {
            id,
            endpoint,
            context,
            capabilities,
            remote: true,
            cpu_fallback: false,
            defaults: None,
            model: Some(model),
            provider_name: Some(provider_name),
            lease: None,
        }
    }

    /// Session locale sans prêt du moteur, vers `endpoint` (essais : adresse
    /// où plus rien n'écoute).
    #[cfg(test)]
    pub fn stale(id: &str, endpoint: Endpoint) -> Session {
        Session {
            id: id.to_owned(),
            endpoint,
            context: None,
            capabilities: ModelCapabilities::default(),
            remote: false,
            cpu_fallback: false,
            defaults: None,
            model: None,
            provider_name: None,
            lease: None,
        }
    }

    /// Requête avec `model` (distant : nom du fournisseur ; local : rien) et
    /// les réglages repris du modèle ([`Session::apply_defaults`]).
    pub fn request(&self, messages: Vec<Message>) -> ChatRequest {
        let mut request = ChatRequest {
            model: self.model.clone(),
            ..ChatRequest::new(messages)
        };
        self.apply_defaults(&mut request);
        request
    }

    /// Réglages repris d'Ollama ([`defaults::apply`]) : un champ déjà posé
    /// par l'appelant gagne.
    pub fn apply_defaults(&self, request: &mut ChatRequest) {
        if let Some(defaults) = &self.defaults {
            defaults::apply(defaults, request);
        }
    }

    /// Le moteur a déchargé CE processus à la demande (bouton, suppression,
    /// sortie) : une coupure est un arrêt, pas une erreur. Toujours faux pour
    /// un distant.
    pub fn unloaded(&self) -> bool {
        self.lease.as_ref().is_some_and(Lease::unloaded)
    }

    /// Classe une erreur d'une requête de cette session : coupure d'un
    /// modèle déchargé à la demande → [`LlmError::Cancelled`] ; distant :
    /// table propre aux fournisseurs ([`remote::classify`]). Modèle servi
    /// par Colibrì : une erreur qui peut venir de son moteur fait vérifier
    /// le serveur (hors de cet appel).
    pub fn error(&self, error: InferenceError) -> LlmError {
        if error == InferenceError::Cancelled {
            return LlmError::Cancelled;
        }
        if !self.remote {
            // Colibrì : son moteur est peut-être tombé (le serveur, lui,
            // répond encore) ; vérifié en tâche de fond, le modèle est
            // arrêté s'il l'est (`Lease::failure_probe`).
            if let Some(probe) = self
                .lease
                .as_ref()
                .and_then(|lease| lease.failure_probe(&error))
            {
                crate::process::spawn_task(async move {
                    probe.await;
                });
            }
            let cut = matches!(
                error,
                InferenceError::Interrupted(_) | InferenceError::Connect(_)
            );
            return if cut && self.unloaded() {
                LlmError::Cancelled
            } else {
                LlmError::Inference(error)
            };
        }
        let provider = match (&self.provider_name, ids::parse(&self.id)) {
            (Some(name), _) => name.clone(),
            (None, Some(Target::Remote { provider, .. })) => provider,
            (None, _) => self.id.clone(),
        };
        remote::classify(&provider, error)
    }
}

impl Access {
    pub fn new(
        engine: Engine,
        store: Store,
        data_dir: PathBuf,
        remote: Arc<dyn RemoteModels>,
        downloads: HubDownloads,
    ) -> Self {
        let web_search = Arc::new(WebSearch::new(store.clone()));
        Self::with_web_search(engine, store, data_dir, remote, web_search, downloads)
    }

    /// Comme [`Access::new`], avec une recherche web donnée (essais : faux
    /// moteurs).
    pub fn with_web_search(
        engine: Engine,
        store: Store,
        data_dir: PathBuf,
        remote: Arc<dyn RemoteModels>,
        web_search: Arc<WebSearch>,
        downloads: HubDownloads,
    ) -> Self {
        Access {
            inner: Arc::new(Inner {
                engine,
                store,
                data_dir,
                remote,
                web_search,
                downloads,
            }),
        }
    }

    pub fn engine(&self) -> &Engine {
        &self.inner.engine
    }

    pub fn store(&self) -> &Store {
        &self.inner.store
    }

    /// Dossier des données de l'app.
    pub fn data_dir(&self) -> &Path {
        &self.inner.data_dir
    }

    /// Recherche web (faite depuis cet ordinateur : `crate::search`).
    pub fn web_search(&self) -> &Arc<WebSearch> {
        &self.inner.web_search
    }

    pub fn downloads(&self) -> &HubDownloads {
        &self.inner.downloads
    }

    pub fn remote(&self) -> &Arc<dyn RemoteModels> {
        &self.inner.remote
    }

    /// Réglages lus à chaque appel.
    pub async fn prefs(&self) -> AppResult<Prefs> {
        self.store()
            .call(|connection| {
                crate::store::settings::get(connection).map(|settings| Prefs::of(&settings))
            })
            .await
    }

    /// Point d'appel prêt pour `id`. Local : modèle chargé (ou relancé) par
    /// le moteur avec le contexte de `options`, sinon du réglage, sinon du
    /// modèle ; `on_loading` est appelé une fois, AVANT d'attendre, si le
    /// modèle n'est pas déjà prêt avec ces options (jamais pour un distant,
    /// ni sans moteur installé).
    /// Distant : refusé ([`LlmError::RemoteOff`]) sans rien appeler si le
    /// réglage est coupé. Annulation : [`LlmError::Cancelled`] (le
    /// chargement continue dans le moteur, comme `Engine::ensure`).
    pub async fn open(
        &self,
        id: &str,
        options: OpenOptions,
        cancel: &CancellationToken,
        on_loading: &(dyn Fn() + Send + Sync),
    ) -> Result<Session, LlmError> {
        let prefs = self.prefs().await.map_err(store_error)?;
        if let Some(Target::Remote { provider, model }) = ids::parse(id) {
            if !prefs.remote_models {
                return Err(LlmError::RemoteOff);
            }
            return tokio::select! {
                biased;
                () = cancel.cancelled() => Err(LlmError::Cancelled),
                session = self.remote().open(&provider, &model) => session,
            };
        }
        if ids::is_remote(id) {
            // `@remote/…` mal formé : jamais au moteur local.
            return Err(if prefs.remote_models {
                LlmError::RemoteUnavailable
            } else {
                LlmError::RemoteOff
            });
        }
        let model = crate::local_models::get(self.store(), self.data_dir(), id)
            .await
            .map_err(store_error)?
            .ok_or_else(|| LlmError::NotInstalled(id.to_owned()))?;
        let key = model.id.clone();
        let defaults = self
            .store()
            .call(move |connection| crate::store::model_import::defaults(connection, &key))
            .await
            .ok()
            .flatten();
        let load = LoadOptions {
            ctx: options
                .ctx
                .filter(|ctx| *ctx > 0)
                .or_else(|| defaults::context(prefs.context_length, defaults.as_ref())),
            keep_alive: options
                .keep_alive
                .unwrap_or_else(|| KeepAlive::from_setting(prefs.keep_alive)),
            cpu_only: options.cpu_only,
        };
        // Contexte non imposé par l'appelant (chat, Correction, nettoyage,
        // Load) : une instance déjà chargée avec un contexte au moins égal est
        // reprise, au lieu d'attendre qu'un travail de l'Étude ou de la visite
        // (contexte imposé, plus grand) la lâche (relecture L5a, B1).
        let at_least = options.ctx.filter(|ctx| *ctx > 0).is_none();
        let engine = self.engine();
        // Modèle que Colibrì sert (ou servirait) : conversation seulement.
        if !options.conversation && engine.colibri_serves(&model.id, load).await {
            return Err(LlmError::ConversationOnly);
        }
        let ready = if at_least {
            engine.is_ready_at_least(&model.id, load).await
        } else {
            engine.is_ready(&model.id, load).await
        };
        // Sans moteur installé, rien ne se chargera : rien d'annoncé (l'erreur
        // `engineUnavailable` suit).
        if engine.available() && !ready {
            on_loading();
        }
        let ensure = async {
            if at_least {
                engine.ensure_at_least(&model.id, load).await
            } else {
                engine.ensure(&model.id, load).await
            }
        };
        let lease = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(LlmError::Cancelled),
            lease = ensure => lease?,
        };
        // Décidé par Colibrì entre-temps (pack tout juste installé) : le
        // `Lease` est rendu, rien n'est envoyé.
        if !options.conversation && lease.served_by == crate::engine::ServedBy::Colibri {
            return Err(LlmError::ConversationOnly);
        }
        Ok(Session {
            id: lease.model.clone(),
            endpoint: lease.endpoint.clone(),
            context: Some(lease.ctx),
            capabilities: model.capabilities,
            remote: false,
            cpu_fallback: lease.cpu_fallback,
            defaults,
            model: None,
            provider_name: None,
            lease: Some(lease),
        })
    }

    /// Accès de secours sans moteur ni fournisseur, sur `store` (transition :
    /// appelants qui n'ont pas encore d'`Access`, essais sur l'ancien chemin
    /// d'Ollama). Rien n'est écrit sous `data_dir` tant qu'aucun modèle n'est
    /// lancé (impossible : pas de binaire).
    pub(crate) fn detached(store: Store, data_dir: PathBuf) -> Access {
        let engine = Engine::new(
            crate::engine::Config::new(None, &data_dir),
            Arc::new(crate::engine::AppModels::new(
                Some(store.clone()),
                data_dir.clone(),
            )),
        );
        let downloads = HubDownloads::with_options(|_| {}, Default::default());
        downloads.attach(store.clone(), data_dir.clone());
        Access::new(
            engine,
            store,
            data_dir,
            Arc::new(remote::Unavailable),
            downloads,
        )
    }
}

/// Base illisible pendant une ouverture : le moteur ne peut pas servir.
fn store_error(error: crate::error::AppError) -> LlmError {
    LlmError::Engine(crate::engine::EngineError::StartFailed(error.to_string()))
}

/// Pose l'accès de l'app une fois la base ouverte (démarrage, ou base
/// récupérée) : état Tauri et accès global ([`access_for`]). Le moteur et
/// la file du ModelHub sont déjà des états de l'app.
pub fn setup(app: &tauri::AppHandle, store: Store) -> AppResult<()> {
    use tauri::Manager;
    if app.try_state::<Access>().is_some() {
        return Ok(());
    }
    let data_dir = crate::paths::data_dir(app)?;
    let engine = app.state::<Engine>().inner().clone();
    let downloads = app.state::<HubDownloads>().inner().clone();
    let remote = remote::for_app(&store, &data_dir);
    // Clé d'installation de l'ancien relais de recherche : plus utilisée.
    crate::search::remove_relay_identity(&data_dir);
    let access = Access::new(engine, store, data_dir, remote, downloads);
    install(access.clone());
    app.manage(access);
    Ok(())
}

/// Accès de l'app, posé une fois au démarrage (lib.rs).
static INSTALLED: OnceLock<Access> = OnceLock::new();

/// Pose l'accès de l'app (une fois, au démarrage).
pub fn install(access: Access) {
    let _ = INSTALLED.set(access);
}

/// Accès de l'app pour un appelant qui n'a que la base (commandes de
/// l'Étude quand l'état `Access` n'est pas encore posé) ; hors de l'app
/// (essais), un accès de secours sur cette base ([`Access::detached`]).
pub fn access_for(store: &Store) -> Access {
    INSTALLED
        .get()
        .cloned()
        .unwrap_or_else(|| Access::detached(store.clone(), detached_dir()))
}

/// Dossier de l'accès de secours (rien n'y est écrit) : sous `.tools` du
/// projet pour les essais.
fn detached_dir() -> PathBuf {
    #[cfg(test)]
    {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.tools/tmp/detached")
    }
    #[cfg(not(test))]
    {
        std::env::temp_dir().join("chatonlm-detached")
    }
}

/// Appel d'une session (raccourci des lots : flux classé par
/// [`Session::error`]).
pub async fn chat_stream(
    session: &Session,
    request: &ChatRequest,
    cancel: CancellationToken,
) -> Result<inference::ChatStream, LlmError> {
    inference::chat_stream(&session.endpoint, request, cancel)
        .await
        .map_err(|error| session.error(error))
}

#[cfg(test)]
mod tests;
