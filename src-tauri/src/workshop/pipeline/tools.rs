//! Trait [`Tools`] : les outils à effet qu'un projet demande au socle
//! (recherche web, lecture d'une page, transcription). Contrat :
//! `.tools/research/113-lot4-contrat.md` § 1.2. Implémenté par le socle
//! (`workshop/tools.rs`), et par un faux en mémoire dans les essais du
//! pipeline. Futurs boxés, comme [`super::host::Host`].
//!
//! Le socle refuse `search` et `read` (`webOff`) quand le réglage web est
//! coupé, sauf `read` d'un lien DONNÉ par l'utilisateur à la création.
//! L'annulation du projet interrompt chaque outil (`cancelled`).

use super::host::HostFuture;
use super::types::MediaFile;

/// Un résultat de recherche.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

/// Texte d'une page lue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageText {
    /// Adresse finale (après redirections).
    pub url: String,
    pub title: String,
    pub text: String,
    /// Le texte dépassait la borne de lecture : sa fin manque (dit au
    /// rapport, avertissement `pageCut`).
    pub truncated: bool,
}

/// Transcription finie (le texte, pas sa synthèse).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transcript {
    pub title: String,
    pub text: String,
}

/// Ce qu'il faut transcrire (lu par les outils du socle).
#[derive(Clone, Copy, Debug)]
pub enum Media<'a> {
    /// Vidéo en ligne.
    Url(&'a str),
    /// Fichier audio ou vidéo joint.
    File(&'a MediaFile),
}

/// Échec d'un outil. Codes stables : `cancelled`, `webOff`, `timeout`,
/// `blocked`, `notFound`, `tooLarge`, `empty`, `search.<code>`,
/// `transcription.<code>`, `io`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolError {
    pub code: String,
}

impl ToolError {
    pub fn new(code: impl Into<String>) -> Self {
        ToolError { code: code.into() }
    }

    /// L'outil a été interrompu par l'annulation du projet.
    pub fn cancelled(&self) -> bool {
        self.code == "cancelled"
    }
}

/// Les outils d'un projet, vus du pipeline.
pub trait Tools: Send + Sync {
    /// Recherche web (≤ 8 résultats), langue souhaitée `lang` (ISO 639-1).
    fn search<'a>(
        &'a self,
        query: &'a str,
        lang: &'a str,
    ) -> HostFuture<'a, Result<Vec<Hit>, ToolError>>;

    /// Lit une page publique (mêmes protections que
    /// `chat::tools::read_page`).
    fn read<'a>(&'a self, url: &'a str) -> HostFuture<'a, Result<PageText, ToolError>>;

    /// Transcrit une vidéo (adresse) ou un fichier audio ou vidéo ; attend
    /// la fin.
    fn transcribe<'a>(&'a self, media: Media<'a>) -> HostFuture<'a, Result<Transcript, ToolError>>;
}

/// Aucun outil : tout est refusé (`webOff`). Sert aux appelants qui n'ont
/// pas d'outils (essais sans source, socle d'avant la fusion du lot 4).
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(not(test), allow(dead_code))]
pub struct NoTools;

impl Tools for NoTools {
    fn search<'a>(
        &'a self,
        _query: &'a str,
        _lang: &'a str,
    ) -> HostFuture<'a, Result<Vec<Hit>, ToolError>> {
        Box::pin(async { Err(ToolError::new("webOff")) })
    }

    fn read<'a>(&'a self, _url: &'a str) -> HostFuture<'a, Result<PageText, ToolError>> {
        Box::pin(async { Err(ToolError::new("webOff")) })
    }

    fn transcribe<'a>(
        &'a self,
        _media: Media<'a>,
    ) -> HostFuture<'a, Result<Transcript, ToolError>> {
        Box::pin(async { Err(ToolError::new("webOff")) })
    }
}
