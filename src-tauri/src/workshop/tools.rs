//! Outils réels d'un projet de l'Atelier (trait `pipeline::tools::Tools`) :
//! - `search` : la recherche web de l'app (`search::WebSearch`, moteur
//!   personnel puis DuckDuckGo), 8 résultats au plus ;
//! - `read` : une page publique par `chat::tools::read_page` (mêmes
//!   protections que la lecture d'une page dans une conversation, mais
//!   200 000 caractères de texte au lieu de 40 000 ; au-delà, `truncated`) ;
//! - `transcribe` : l'outil Transcription de l'app (modèle et langue de la
//!   dictée), attendu jusqu'à sa fin ; une seule transcription tourne à la
//!   fois : celle de l'utilisateur est attendue. Le texte rendu est celui de
//!   la transcription (pas sa synthèse) ; elle reste dans l'historique de
//!   l'outil Transcription, comme toute autre.
//!
//! Réglage web coupé (`ProjectInfo.web`) : `search` est refusé (`webOff`),
//! `read` et `transcribe` d'une adresse aussi, SAUF pour un lien donné par
//! l'utilisateur à la création (il l'a demandé). L'arrêt du projet (pause,
//! annulation, fermeture) interrompt chaque outil (`cancelled`) ; la
//! transcription en cours est alors annulée.
//!
//! Prêt de la carte graphique : tant que le projet n'a pas ouvert son modèle
//! (collecte), une transcription décharge d'abord le modèle de texte du
//! projet s'il est resté chargé ET libre (projet précédent, conversation
//! finie), après avoir attendu que la Transcription soit libre (celle de
//! l'utilisateur d'abord : rien n'est déchargé ni annoncé pendant cette
//! attente), puis que l'utilisateur ne se serve plus de l'app
//! (`Resources::lend_gpu`). Un modèle tenu par un autre travail (Étude,
//! synthèse, réponse en cours) n'est jamais arrêté : la transcription se
//! fait alors sans prêt. Les événements `GpuLent { to: "transcription" }`
//! et `GpuBack` ne sont émis que si un modèle a vraiment été arrêté ;
//! `GpuBack` suit toujours `GpuLent`, même si l'outil est abandonné en route
//! (projet arrêté pendant la transcription : [`Lent`]). Une fois le modèle
//! du projet ouvert ([`ProjectTools::model_opened`]), plus rien n'est
//! déchargé (le projet s'en sert).
//!
//! Le moteur ne rend que des codes (`ToolError`). Code commun à Linux et
//! Windows.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::future::BoxFuture;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::links;
use super::pipeline::host::{Host, HostFuture};
use super::pipeline::tools::{Hit, Media, PageText, ToolError, Tools, Transcript};
use super::pipeline::types::EventKind;
use crate::chat::tools::{FetchError, ReadPageError};
use crate::error::AppResult;
use crate::resources::Resources;
use crate::resources::lend::TextEngine;
use crate::search::WebSearch;
use crate::store::Store;
use crate::transcription::paragraphs::to_text;
use crate::transcription::{
    Prepared, Transcription, TranscriptionOutcome, TranscriptionRequest, WaitError,
};
use web_search::SearchError;

/// Résultats demandés au plus à une recherche.
const MAX_HITS: u8 = 8;

/// Moteur nommé par `GpuLent` quand la carte est prêtée à la transcription.
const LENT_TO: &str = "transcription";

/// Attente au plus entre deux regards sur la transcription de l'utilisateur
/// (sa fin est aussi diffusée : ce délai n'est qu'un filet).
const BUSY_POLL: Duration = Duration::from_secs(1);

/// Ce qu'il faut transcrire, pour [`Speech::prepare`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MediaSource {
    /// Chemin absolu d'un fichier.
    File(String),
    /// Adresse d'une vidéo.
    Url(String),
}

/// Réglages de la dictée et demande de transcription pour une source
/// (l'app : `transcription::prepare_file` / `prepare_url` ; essais :
/// `prepare_in`).
pub(crate) type Prepare = Arc<
    dyn Fn(MediaSource) -> BoxFuture<'static, AppResult<(Prepared, TranscriptionRequest)>>
        + Send
        + Sync,
>;

/// L'outil Transcription de l'app, vu d'un projet.
#[derive(Clone)]
pub(crate) struct Speech {
    pub transcription: Transcription,
    pub store: Store,
    pub prepare: Prepare,
}

/// De quoi prêter la carte graphique à la transcription.
#[derive(Clone)]
pub(crate) struct Card {
    pub resources: Resources,
    /// Moteur de texte de l'app (un faux dans les essais).
    pub engine: Arc<dyn TextEngine>,
    /// Modèle de texte du projet : le seul déchargé.
    pub model: String,
}

/// Comment lire une page.
pub(crate) enum Reader {
    /// Internet public seulement (`chat::tools::read_page`).
    Public,
    /// Essais : faux site local.
    #[cfg(test)]
    Testing(crate::chat::tools::Policy, Duration),
}

/// Les outils d'un projet lancé.
pub(crate) struct ProjectTools {
    host: Arc<dyn Host>,
    search: Arc<WebSearch>,
    reader: Reader,
    /// `None` : l'app n'a pas l'outil Transcription (`transcription.unavailable`).
    speech: Option<Speech>,
    /// `None` : rien à prêter (pas de moteur de texte local).
    card: Option<Card>,
    /// Le projet a ouvert son modèle : plus de prêt.
    model_open: AtomicBool,
    /// Le moteur de recherche est resté bloqué malgré les attentes : les
    /// recherches suivantes n'attendent plus.
    search_gave_up: AtomicBool,
}

/// Essais d'une recherche que le moteur bloque (le premier compris) : entre
/// deux, l'Atelier attend la fin de la pause du moteur. Un projet dure des
/// heures, une minute d'attente vaut mieux qu'une recherche sans sources.
const BLOCKED_TRIES: u32 = 3;

fn error(code: impl Into<String>) -> ToolError {
    ToolError::new(code)
}

/// Code d'une page non lue.
fn read_code(failure: &ReadPageError) -> &'static str {
    match failure {
        ReadPageError::Cancelled => "cancelled",
        ReadPageError::Timeout => "timeout",
        ReadPageError::Fetch(fetch) => match fetch {
            FetchError::Scheme | FetchError::Address | FetchError::NotPublic => "blocked",
            FetchError::Status(401 | 403 | 429) => "blocked",
            FetchError::Status(404 | 410) => "notFound",
            FetchError::TooLarge => "tooLarge",
            FetchError::ContentType(_) => "empty",
            FetchError::Resolve
            | FetchError::Connect
            | FetchError::Redirects
            | FetchError::Interrupted
            | FetchError::Status(_) => "io",
        },
    }
}

/// Code d'une recherche impossible.
fn search_code(failure: &SearchError) -> String {
    match failure {
        SearchError::Cancelled => "cancelled".into(),
        SearchError::InvalidQuery => "search.invalidQuery".into(),
        SearchError::Failed { duckduckgo, .. } => format!("search.{}", duckduckgo.as_str()),
    }
}

impl ProjectTools {
    pub(crate) fn new(
        host: Arc<dyn Host>,
        search: Arc<WebSearch>,
        reader: Reader,
        speech: Option<Speech>,
        card: Option<Card>,
    ) -> Self {
        Self {
            host,
            search,
            reader,
            speech,
            card,
            model_open: AtomicBool::new(false),
            search_gave_up: AtomicBool::new(false),
        }
    }

    /// Le projet a ouvert son modèle de texte : une transcription ne le
    /// décharge plus.
    pub(crate) fn model_opened(&self) {
        self.model_open.store(true, Ordering::SeqCst);
    }

    fn cancel(&self) -> CancellationToken {
        self.host.cancelled()
    }

    /// L'adresse est un lien donné par l'utilisateur à la création.
    fn given(&self, url: &str) -> bool {
        let Some(url) = links::normalize(url) else {
            return false;
        };
        self.host
            .project()
            .links
            .iter()
            .any(|link| links::normalize(&link.url).as_deref() == Some(url.as_str()))
    }

    /// Refus d'une adresse : web coupé et lien non donné, ou projet arrêté.
    fn web_refusal(&self, url: Option<&str>) -> Option<ToolError> {
        if self.cancel().is_cancelled() {
            return Some(error("cancelled"));
        }
        let allowed = self.host.project().web || url.is_some_and(|url| self.given(url));
        (!allowed).then(|| error("webOff"))
    }

    async fn search_web(&self, query: &str, lang: &str) -> Result<Vec<Hit>, ToolError> {
        if let Some(refusal) = self.web_refusal(None) {
            return Err(refusal);
        }
        let lang = lang.trim().to_ascii_lowercase();
        let mut tries = 0;
        let found = loop {
            tries += 1;
            let failure = match self
                .search
                .search(
                    query,
                    Some(MAX_HITS),
                    Some(lang.as_str()).filter(|lang| !lang.is_empty()),
                    &self.cancel(),
                )
                .await
            {
                Ok(found) => break found,
                Err(failure) => error(search_code(&failure)),
            };
            // Moteur bloqué : toute recherche est refusée sans partir
            // jusqu'à la fin de sa pause. On l'attend (un peu plus), puis on
            // réessaie ; un blocage qui dure n'est attendu qu'une fois par
            // projet lancé.
            if failure.code != "search.blocked"
                || tries >= BLOCKED_TRIES
                || self.search_gave_up.load(Ordering::SeqCst)
            {
                if failure.code == "search.blocked" {
                    self.search_gave_up.store(true, Ordering::SeqCst);
                }
                return Err(failure);
            }
            let pause = self.search.pause();
            let cancel = self.cancel();
            tokio::select! {
                () = tokio::time::sleep(pause + pause / 10) => {}
                () = cancel.cancelled() => return Err(error("cancelled")),
            }
        };
        Ok(found
            .results
            .into_iter()
            .take(usize::from(MAX_HITS))
            .map(|result| Hit {
                title: result.title,
                url: result.url,
                snippet: result.content,
            })
            .collect())
    }

    async fn read_page(&self, url: &str) -> Result<PageText, ToolError> {
        if let Some(refusal) = self.web_refusal(Some(url)) {
            return Err(refusal);
        }
        let cancel = self.cancel();
        let read = match &self.reader {
            Reader::Public => crate::chat::tools::read_page(url, &cancel).await,
            #[cfg(test)]
            Reader::Testing(policy, timeout) => {
                crate::chat::tools::read_page_with(policy, url, &cancel, *timeout).await
            }
        };
        let page = read.map_err(|failure| error(read_code(&failure)))?;
        if page.text.trim().is_empty() {
            return Err(error("empty"));
        }
        Ok(PageText {
            // La lecture ne rend pas l'adresse d'arrivée des redirections :
            // celle demandée.
            url: url.trim().to_owned(),
            title: page.title.trim().to_owned(),
            text: page.text,
            truncated: page.truncated,
        })
    }

    async fn transcribe_media(&self, media: Media<'_>) -> Result<Transcript, ToolError> {
        let (source, fallback) = match media {
            Media::Url(url) => {
                if let Some(refusal) = self.web_refusal(Some(url)) {
                    return Err(refusal);
                }
                (
                    MediaSource::Url(url.trim().to_owned()),
                    url.trim().to_owned(),
                )
            }
            Media::File(file) => {
                if self.cancel().is_cancelled() {
                    return Err(error("cancelled"));
                }
                (MediaSource::File(file.path.clone()), file.name.clone())
            }
        };
        let Some(speech) = &self.speech else {
            return Err(error("transcription.unavailable"));
        };
        let lend = self
            .card
            .as_ref()
            .filter(|_| !self.model_open.load(Ordering::SeqCst));
        let Some(card) = lend else {
            return self.run_transcription(speech, source, &fallback).await;
        };
        let cancel = self.cancel();
        loop {
            // La transcription de l'utilisateur d'abord : tant qu'elle
            // tourne, celle du projet ne peut pas partir. Rien n'est
            // déchargé ni annoncé pendant cette attente (son modèle de
            // conversation reste chargé, la carte n'est pas dite prêtée).
            loop {
                // Abonné avant de regarder : une fin ne passe pas entre les deux.
                let mut ends = speech.transcription.subscribe();
                if !speech.transcription.busy() {
                    break;
                }
                wait_free(&mut ends, &cancel).await?;
            }
            // Le prêt décharge un modèle au repos : d'abord laisser
            // l'utilisateur finir ce qu'il fait dans l'app.
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(error("cancelled")),
                () = self.host.yield_to_user() => {}
            }
            if cancel.is_cancelled() {
                return Err(error("cancelled"));
            }
            // Transcription lancée par l'utilisateur pendant la cession : on
            // l'attend de nouveau, avant tout déchargement.
            if !speech.transcription.busy() {
                break;
            }
        }
        let (result, _) = card
            .resources
            .lend_gpu(&*card.engine, Some(&card.model), |unloaded| async move {
                // Posée avant l'annonce : `GpuBack` suit `GpuLent` même si ce
                // futur est lâché (arrêt du projet pendant la transcription).
                let lent = unloaded.then(|| Lent::new(self.host.clone()));
                if unloaded {
                    self.host
                        .emit(EventKind::GpuLent { to: LENT_TO.into() })
                        .await;
                }
                let result = self.run_transcription(speech, source, &fallback).await;
                if let Some(lent) = lent {
                    lent.back().await;
                }
                result
            })
            .await;
        result
    }

    /// Lance la transcription (après celle de l'utilisateur, s'il y en a
    /// une), attend sa fin, rend son texte.
    async fn run_transcription(
        &self,
        speech: &Speech,
        source: MediaSource,
        fallback: &str,
    ) -> Result<Transcript, ToolError> {
        let cancel = self.cancel();
        let id = loop {
            // Abonné avant de regarder : une fin ne passe pas entre les deux.
            let mut ends = speech.transcription.subscribe();
            if speech.transcription.busy() {
                wait_free(&mut ends, &cancel).await?;
                continue;
            }
            let prepared = tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(error("cancelled")),
                prepared = (speech.prepare)(source.clone()) => prepared,
            };
            let (prepared, request) = prepared.map_err(|failure| {
                // i18n-ignore : journal.
                crate::app_log!("chatonlm: workshop: transcription not prepared: {failure}");
                error("transcription.failed")
            })?;
            // Chemin gardé par le projet : remis au moment de transcrire (une
            // page rechargée a oublié les chemins remis).
            if let MediaSource::File(path) = &source {
                speech.transcription.grant([path.clone()]);
            }
            match speech
                .transcription
                .start(speech.store.clone(), prepared, request)
            {
                Ok(id) => break id,
                // Lancée entre-temps par l'utilisateur : attendre la sienne.
                Err(_) if speech.transcription.busy() => {
                    wait_free(&mut ends, &cancel).await?;
                }
                Err(failure) => {
                    // i18n-ignore : journal.
                    crate::app_log!("chatonlm: workshop: transcription refused: {failure}");
                    return Err(error("transcription.failed"));
                }
            }
        };
        // Outil abandonné en route (l'appelant n'attend plus, projet arrêté) :
        // la transcription lancée pour lui est annulée ; sans effet une fois
        // qu'elle est finie.
        let _stop = StopOnDrop {
            transcription: &speech.transcription,
            id: &id,
        };
        let outcome = speech.transcription.wait(&id, &cancel).await;
        let segments = match outcome {
            Ok(TranscriptionOutcome::Done { segments, .. }) => segments,
            Ok(TranscriptionOutcome::Failed { error: failure, .. }) => {
                return Err(error(format!("transcription.{}", failure.code.as_str())));
            }
            // Arrêt du projet, ou app qui ferme.
            Err(WaitError::Cancelled) | Ok(TranscriptionOutcome::Interrupted) => {
                return Err(error("cancelled"));
            }
            Ok(TranscriptionOutcome::Cancelled) if cancel.is_cancelled() => {
                return Err(error("cancelled"));
            }
            // Annulée par l'utilisateur dans l'outil Transcription (ou par
            // « Erase my data ») : la source manque, le projet continue.
            Ok(TranscriptionOutcome::Cancelled) => {
                return Err(error("transcription.cancelled"));
            }
            Err(WaitError::Unknown) => return Err(error("transcription.failed")),
        };
        let text = to_text(&segments, false).trim().to_owned();
        if text.is_empty() {
            return Err(error("transcription.noSpeech"));
        }
        // Titre de la vidéo (yt-dlp) ou nom du fichier, tels qu'enregistrés.
        let title = {
            let id = id.clone();
            speech
                .store
                .call(move |c| crate::store::transcriptions::get(c, &id))
                .await
                .ok()
                .flatten()
                .map(|detail| detail.item.title.trim().to_owned())
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| fallback.to_owned())
        };
        Ok(Transcript { title, text })
    }
}

/// Carte prêtée (`GpuLent` annoncé) : `GpuBack` est émis par [`Lent::back`]
/// en fin de transcription, ou, si l'outil est abandonné avant (le pipeline
/// lâche le futur d'un outil dès que le projet s'arrête : pause, annulation,
/// fermeture), à l'abandon, par une tâche à part (l'émission est
/// asynchrone). Sans cela, la page restait sur « carte prêtée à la
/// transcription » jusqu'à la fin du projet (relecture 114).
struct Lent {
    host: Option<Arc<dyn Host>>,
}

impl Lent {
    fn new(host: Arc<dyn Host>) -> Self {
        Self { host: Some(host) }
    }

    /// La carte est rendue : `GpuBack`, une fois.
    async fn back(mut self) {
        // Lâché pendant cette émission : `Drop` la refait (l'hôte n'est
        // retiré qu'une fois l'événement écrit).
        if let Some(host) = self.host.clone() {
            host.emit(EventKind::GpuBack).await;
        }
        self.host = None;
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        let Some(host) = self.host.take() else {
            return;
        };
        // Hors d'un runtime (arrêt du processus) : plus rien à écrire.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                host.emit(EventKind::GpuBack).await;
            });
        }
    }
}

/// Annule la transcription `id` quand il est lâché, si elle tourne encore.
struct StopOnDrop<'a> {
    transcription: &'a Transcription,
    id: &'a str,
}

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.transcription.cancel_id(self.id);
    }
}

/// Attend la fin de la transcription en cours (celle de l'utilisateur), ou
/// l'arrêt du projet.
async fn wait_free(
    ends: &mut broadcast::Receiver<crate::transcription::TranscriptionEnd>,
    cancel: &CancellationToken,
) -> Result<(), ToolError> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(error("cancelled")),
        _ = ends.recv() => Ok(()),
        () = tokio::time::sleep(BUSY_POLL) => Ok(()),
    }
}

impl Tools for ProjectTools {
    fn search<'a>(
        &'a self,
        query: &'a str,
        lang: &'a str,
    ) -> HostFuture<'a, Result<Vec<Hit>, ToolError>> {
        Box::pin(self.search_web(query, lang))
    }

    fn read<'a>(&'a self, url: &'a str) -> HostFuture<'a, Result<PageText, ToolError>> {
        Box::pin(self.read_page(url))
    }

    fn transcribe<'a>(&'a self, media: Media<'a>) -> HostFuture<'a, Result<Transcript, ToolError>> {
        Box::pin(self.transcribe_media(media))
    }
}

#[cfg(test)]
mod tests;
