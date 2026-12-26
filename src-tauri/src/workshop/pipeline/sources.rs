//! Sources d'un projet (lot 4, contrat 113 § 1.3 et § 2.1) : collecte des
//! liens et des médias (sans modèle de texte), numérotation, et le
//! « matériel » que les consignes montrent : sources ENTIÈRES quand elles
//! tiennent dans la place que le contexte du modèle leur laisse, sinon
//! NOTES de lecture choisies pour chaque consigne (jamais un document
//! coupé, sauf si la lecture par notes n'a rien donné : `attachmentsCut`).
//!
//! Numéros : les pièces jointes en texte sont les sources 1…k, dans
//! l'ordre ; puis les liens, puis les médias (numéro fixé par la position,
//! même si une source manque) ; puis les pages trouvées par la recherche.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::citations::{self, Corpus};
use super::finish::WORK_DIR;
use super::host::Host;
use super::notes::{self, Note, PART_NOTES_TOKENS, PLAN_NOTES_TOKENS, SourceNotes};
use super::prompts::{self, ANSWER, THINK_PLAN};
use super::text::slug;
use super::tools::{Media, ToolError, Tools};
use super::types::{
    Activity, Check, EventKind, Phase, ProjectInfo, Source, SourceKind, Spec, StateKey, Strategy,
};
use super::{Run, RunEnd, Stop};

/// Texte en dessous duquel une page ou une transcription ne vaut pas une
/// source (caractères) : page vide, mur de connexion, erreur.
pub const MIN_SOURCE_CHARS: usize = 200;

/// Les pièces jointes en texte, comme sources 1…k.
pub(super) fn attached(project: &ProjectInfo) -> Vec<Source> {
    project
        .attachments
        .iter()
        .zip(1u32..)
        .map(|(a, n)| Source {
            n,
            kind: SourceKind::File,
            name: a.name.clone(),
            url: None,
            text: a.text.clone(),
        })
        .collect()
}

/// Numéro de la première source collectée (après les pièces jointes).
fn first_collected(project: &ProjectInfo) -> u32 {
    u32::try_from(project.attachments.len()).unwrap_or(u32::MAX - 1_000) + 1
}

/// Numéro de la première page trouvée par la recherche (après les pièces
/// jointes, les liens et les médias).
pub(super) fn first_found(project: &ProjectInfo) -> u32 {
    first_collected(project)
        + u32::try_from(project.links.len() + project.media.len()).unwrap_or(1_000)
}

/// Fichier d'une source dans le dossier de travail : `NN-<nom>.md`.
pub(super) fn source_file(source: &Source) -> String {
    format!(
        "{WORK_DIR}/sources/{:02}-{}.md",
        source.n,
        slug(&source.name, "source")
    )
}

/// Contenu du fichier d'une source : titre, adresse, texte.
fn source_text(source: &Source) -> String {
    let mut out = format!("# [{}] {}\n\n", source.n, source.name);
    if let Some(url) = &source.url {
        out.push_str(&format!("{url}\n\n"));
    }
    out.push_str(&source.text);
    out.push('\n');
    out
}

/// Une source qui a manqué à la collecte.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Missed {
    n: u32,
    name: String,
    kind: SourceKind,
    code: String,
}

/// Collecte finie (sauvée sous [`StateKey::Collected`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Collected {
    /// Numéros des sources lues ou transcrites.
    sources: Vec<u32>,
    failed: Vec<Missed>,
}

async fn load<T: serde::de::DeserializeOwned>(host: &dyn Host, key: StateKey) -> Option<T> {
    serde_json::from_value(host.load(key).await?).ok()
}

async fn save<T: Serialize>(host: &dyn Host, key: StateKey, value: &T) {
    if let Ok(value) = serde_json::to_value(value) {
        host.save(key, value).await;
    }
}

/// Noms des sources données par l'utilisateur (liens, médias) qui n'ont pas
/// pu être lues ou transcrites à la collecte : nommées au rapport.
pub(super) async fn failed_sources(host: &dyn Host) -> Vec<String> {
    load::<Collected>(host, StateKey::Collected)
        .await
        .map(|done| done.failed.into_iter().map(|missed| missed.name).collect())
        .unwrap_or_default()
}

/// Ajoute `code` aux avertissements gardés pour le rapport.
async fn keep_note(host: &dyn Host, code: &str) {
    let mut notes: Vec<String> = load(host, StateKey::Notes).await.unwrap_or_default();
    if !notes.iter().any(|n| n == code) {
        notes.push(code.to_owned());
        save(host, StateKey::Notes, &notes).await;
    }
}

/// Sauve une source prête, écrit son fichier, l'annonce.
pub(super) async fn keep_source(host: &dyn Host, source: &Source) {
    save(host, StateKey::Source(source.n), source).await;
    if let Err(code) = host
        .write_file(&source_file(source), source_text(source).as_bytes())
        .await
    {
        // Le fichier n'est qu'une copie lisible : le projet continue.
        // i18n-ignore : journal.
        crate::app_log!("chatonlm: workshop: source file not written ({code})");
    }
    host.emit(EventKind::SourceReady {
        source: source.info(),
    })
    .await;
}

/// Ce qu'il faut collecter : (numéro, nom montré, nature, quoi).
enum Wanted<'a> {
    Page(&'a str),
    Video(&'a str),
    File(&'a super::types::MediaFile),
}

/// Collecte des liens et des médias du projet, SANS modèle de texte
/// (appelée par le socle avant d'ouvrir le modèle : la carte est libre pour
/// la transcription). Pour chacun, dans l'ordre : activité, lecture ou
/// transcription, source sauvée, fichier écrit, `SourceReady` ; un échec :
/// `SourceFailed` + avertissement `sourceFailed`, on continue. Reprise : une
/// source déjà sauvée n'est pas relue ; collecte finie : rien n'est refait.
/// `None` : continuer ; `Some(fin)` : arrêt (annulé).
pub async fn collect(host: &dyn Host, tools: &dyn Tools) -> Option<RunEnd> {
    if host.load(StateKey::Delivered).await.is_some() {
        return None;
    }
    let cancel = host.cancelled();
    if cancel.is_cancelled() {
        return Some(RunEnd::Cancelled);
    }
    let phase = Phase::Collect;
    host.emit(EventKind::PhaseStarted { phase }).await;
    if host.load(StateKey::Collected).await.is_some() {
        host.emit(EventKind::PhaseDone { phase }).await;
        return None;
    }
    let project = host.project();
    let wanted = project
        .links
        .iter()
        .map(|link| match link.kind {
            SourceKind::Media => Wanted::Video(&link.url),
            _ => Wanted::Page(&link.url),
        })
        .chain(project.media.iter().map(Wanted::File));
    let mut done = Collected::default();
    for (wanted, n) in wanted.zip(first_collected(project)..) {
        if host.load(StateKey::Source(n)).await.is_some() {
            done.sources.push(n);
            continue;
        }
        let (name, kind, activity) = match &wanted {
            Wanted::Page(url) => (
                (*url).to_owned(),
                SourceKind::Page,
                Activity::ReadingPage {
                    url: (*url).to_owned(),
                },
            ),
            Wanted::Video(url) => (
                (*url).to_owned(),
                SourceKind::Media,
                Activity::Transcribing {
                    name: (*url).to_owned(),
                },
            ),
            Wanted::File(file) => (
                file.name.clone(),
                SourceKind::Media,
                Activity::Transcribing {
                    name: file.name.clone(),
                },
            ),
        };
        host.emit(EventKind::Activity { activity }).await;
        let fetched = async {
            match &wanted {
                Wanted::Page(url) => tools.read(url).await.map(|page| {
                    let title = page.title.trim().to_owned();
                    (title, Some(page.url), page.text, page.truncated)
                }),
                Wanted::Video(url) => tools.transcribe(Media::Url(url)).await.map(|t| {
                    let title = t.title.trim().to_owned();
                    (title, Some((*url).to_owned()), t.text, false)
                }),
                Wanted::File(file) => tools
                    .transcribe(Media::File(file))
                    .await
                    .map(|t| (t.title.trim().to_owned(), None, t.text, false)),
            }
        };
        let result = tokio::select! {
            biased;
            () = cancel.cancelled() => Err(ToolError::new("cancelled")),
            result = fetched => result,
        };
        let result = result.and_then(|(title, url, text, truncated)| {
            if text.trim().chars().count() < MIN_SOURCE_CHARS {
                Err(ToolError::new("empty"))
            } else {
                Ok((title, url, text, truncated))
            }
        });
        match result {
            Ok((title, url, text, truncated)) => {
                if truncated {
                    // Page plus longue que la borne de lecture : sa fin
                    // manque, dit au rapport.
                    host.emit(EventKind::Warning {
                        code: "pageCut".into(),
                    })
                    .await;
                    keep_note(host, "pageCut").await;
                }
                let source = Source {
                    n,
                    kind,
                    name: if title.is_empty() { name } else { title },
                    url,
                    text: text.trim().to_owned(),
                };
                keep_source(host, &source).await;
                done.sources.push(n);
            }
            Err(error) if error.cancelled() || cancel.is_cancelled() => {
                return Some(RunEnd::Cancelled);
            }
            Err(error) => {
                host.emit(EventKind::SourceFailed {
                    name: name.clone(),
                    kind,
                    code: error.code.clone(),
                })
                .await;
                host.emit(EventKind::Warning {
                    code: "sourceFailed".into(),
                })
                .await;
                keep_note(host, "sourceFailed").await;
                done.failed.push(Missed {
                    n,
                    name,
                    kind,
                    code: error.code,
                });
            }
        }
    }
    save(host, StateKey::Collected, &done).await;
    host.emit(EventKind::PhaseDone { phase }).await;
    None
}

/// Ce que les consignes montrent comme sources.
#[derive(Default)]
pub(super) struct Material {
    /// Toutes les sources lisibles, par numéro croissant.
    pub sources: Vec<Source>,
    /// Lecture par notes faite : notes de chaque source ; `None` : sources
    /// montrées entières.
    pub read: Option<Vec<SourceNotes>>,
    /// Toutes les notes, dans l'ordre de lecture.
    pub notes: Vec<Note>,
    /// Les sources prêtes à être interrogées (citations, nombres).
    pub corpus: Corpus,
    /// Question de recherche de chaque page trouvée (numéro de source →
    /// question et requêtes).
    pub questions: BTreeMap<u32, String>,
    /// Sources trop longues ET lecture par notes sans résultat : coupées
    /// dans les consignes (dit au rapport).
    pub cut: bool,
    /// Spécification (texte montré aux rédacteurs) : ses mots peuvent être
    /// cités entre guillemets, ses nombres sont permis.
    pub spec: String,
}

impl Material {
    pub fn by_notes(&self) -> bool {
        self.read.is_some()
    }
}

impl Run<'_> {
    /// Sources présentes au lancement : pièces jointes, puis liens et médias
    /// collectés (sources sauvées ; absentes : aucune).
    pub(super) async fn load_sources(&mut self) {
        let project = self.project();
        let mut sources = attached(project);
        for n in first_collected(project)..first_found(project) {
            if let Some(source) = self.load::<Source>(StateKey::Source(n)).await {
                sources.push(source);
            }
        }
        self.set_sources(sources);
    }

    /// Remplace les sources : corpus et mots permis refaits. Mots permis
    /// (ceux que l'utilisateur emploie lui-même, que le contrôle des mots
    /// internes ne signale pas) : titre, tâche, texte de ses pièces jointes,
    /// et NOMS des sources. Pas le texte des pages trouvées ni des liens
    /// collectés : une seule page qui écrit « atelier » ou « fiche » aurait
    /// éteint le contrôle pour tout le livrable.
    pub(super) fn set_sources(&mut self, sources: Vec<Source>) {
        let project = self.host.project();
        let mut allowed = format!("{}\n{}", project.title, project.task);
        for attachment in &project.attachments {
            allowed.push('\n');
            allowed.push_str(&attachment.text);
        }
        for source in &sources {
            allowed.push('\n');
            allowed.push_str(&source.name);
        }
        self.allowed = allowed;
        self.material.corpus = Corpus::new(
            &sources,
            &format!("{}\n{}", project.task, self.material.spec),
        );
        self.material.sources = sources;
    }

    /// La spécification est connue : ses mots et ses nombres ne sont pas
    /// des citations ni des chiffres « absents des sources ».
    pub(super) fn set_spec(&mut self, spec: &Spec) {
        self.material.spec = prompts::spec_text(spec);
        let sources = std::mem::take(&mut self.material.sources);
        self.set_sources(sources);
    }

    /// Les sources tiennent entières dans une consigne.
    pub(super) fn sources_fit(&self) -> bool {
        !prompts::sources_exceed(&self.material.sources, self.attachment_room())
    }

    /// Sources montrées avant leur lecture (spécification, questions de
    /// recherche) : entières si elles tiennent, sinon un aperçu (taille,
    /// titres, début) dit comme tel.
    pub(super) fn docs_early(&self) -> String {
        let room = self.attachment_room();
        if self.sources_fit() {
            prompts::documents_block(&self.material.sources, room)
        } else {
            prompts::overview_block(&self.material.sources, room / 2)
        }
    }

    /// Prépare le matériel : rien à faire si les sources tiennent entières ;
    /// sinon lecture par notes de chaque source. Aucune note au bout du
    /// compte : sources coupées dans les consignes (`attachmentsCut`).
    pub(super) async fn prepare_material(&mut self, spec: &Spec) -> Result<(), Stop> {
        if self.material.sources.is_empty() || self.sources_fit() {
            return Ok(());
        }
        let mut read: Vec<SourceNotes> = Vec::new();
        for source in &self.material.sources {
            let question = self
                .material
                .questions
                .get(&source.n)
                .map_or("", String::as_str);
            read.push(self.read_source(spec, source, question).await?);
        }
        let notes: Vec<Note> = read.iter().flat_map(|r| r.notes.iter().cloned()).collect();
        if notes.is_empty() {
            // Lecture impossible (modèle muet sur tous les morceaux) :
            // documents coupés, dit tel quel.
            self.material.cut = true;
            self.note("attachmentsCut").await;
            return Ok(());
        }
        self.material.notes = notes;
        self.material.read = Some(read);
        Ok(())
    }

    /// Sources d'une consigne de rédaction ou d'un juge, pour le sujet
    /// `focus` : documents entiers, ou notes les plus proches de `focus`
    /// dans `tokens` jetons (mesurés ; `only` : notes de ces seules sources,
    /// vide : toutes).
    pub(super) async fn docs_for(
        &self,
        focus: &str,
        tokens: usize,
        only: &[u32],
    ) -> Result<String, Stop> {
        let material = &self.material;
        if !material.by_notes() {
            return Ok(prompts::documents_block(
                &material.sources,
                self.attachment_room(),
            ));
        }
        let pick = |budget: usize| {
            let chosen = notes::select(&material.notes, focus, budget, false, only);
            notes::notes_block(&material.sources, &chosen, false)
        };
        let block = pick(tokens);
        let measured = self.tokens(&block).await?;
        if measured <= tokens || measured == 0 {
            return Ok(block);
        }
        // L'estimation était trop large : budget réduit d'autant.
        Ok(pick(tokens * tokens / measured))
    }

    /// Sources d'une partie : [`PART_NOTES_TOKENS`] jetons de notes, la
    /// moitié quand ses consignes débordent (`tight`).
    pub(super) async fn docs_for_part(&self, focus: &str, tight: bool) -> Result<String, Stop> {
        if tight && !self.material.by_notes() {
            return Ok(String::new());
        }
        let tokens = if tight {
            PART_NOTES_TOKENS / 2
        } else {
            PART_NOTES_TOKENS
        };
        self.docs_for(focus, tokens, &[]).await
    }

    /// Sources du juge d'exactitude pour le texte `text` de la partie `id` :
    /// les mêmes que le rédacteur ; en recherche documentée par notes,
    /// celles des sources que le texte cite. Livrable entier (`id` 0,
    /// version directe) : TOUTES les notes quand elles tiennent, comme son
    /// rédacteur ([`Self::docs_for_direct`]) ; un choix plus étroit faisait
    /// juger « fausse » une affirmation tirée d'une note que le juge ne
    /// voyait pas.
    pub(super) async fn docs_for_judge(
        &self,
        id: u32,
        focus: &str,
        text: &str,
    ) -> Result<String, Stop> {
        if id == 0
            && self.material.by_notes()
            && let Some(all) = self.docs_for_direct()
        {
            return Ok(all);
        }
        let cited: Vec<u32> = if self.strategy == Strategy::Research {
            let known = self.material.corpus.known();
            citations::cited(text)
                .into_iter()
                .filter(|n| known.contains(n))
                .collect()
        } else {
            Vec::new()
        };
        self.docs_for(focus, PART_NOTES_TOKENS, &cited).await
    }

    /// Sources montrées au plan : sommaire des notes (sources, faits
    /// abrégés, puis études nommées par source) ; sources entières si elles tiennent à côté du plan, sinon
    /// leur aperçu.
    pub(super) fn docs_for_plan(&self, focus: &str) -> String {
        let material = &self.material;
        if material.sources.is_empty() {
            return String::new();
        }
        if material.by_notes() {
            let chosen = notes::select(&material.notes, focus, PLAN_NOTES_TOKENS, true, &[]);
            let mut block = notes::notes_block(&material.sources, &chosen, true);
            // Le sommaire ne montre qu'une partie des notes : toutes les
            // études nommées, par source, pour que l'objectif d'une partie
            // puisse nommer celles à employer.
            let studies = notes::studies_block(&material.sources, &material.notes);
            if !studies.is_empty() {
                if !block.is_empty() {
                    block.push('\n');
                }
                block.push_str(&studies);
            }
            return block;
        }
        // Place à côté de la réflexion et de la réponse du plan.
        let room = (self
            .model
            .context()
            .saturating_sub(THINK_PLAN + 2 * ANSWER + 3_000) as usize
            * 3)
        .max(6_000);
        if prompts::sources_exceed(&material.sources, room) {
            prompts::overview_block(&material.sources, room)
        } else {
            prompts::documents_block(&material.sources, room)
        }
    }

    /// Sources de la version directe : documents entiers, ou TOUTES les
    /// notes si elles tiennent dans la place ; `None` : elles ne tiennent
    /// pas (pas de version directe).
    pub(super) fn docs_for_direct(&self) -> Option<String> {
        let material = &self.material;
        let room = self.attachment_room();
        if !material.by_notes() {
            return (!material.cut).then(|| prompts::documents_block(&material.sources, room));
        }
        let all: Vec<&Note> = material.notes.iter().collect();
        let block = notes::notes_block(&material.sources, &all, false);
        (block.chars().count() <= room).then_some(block)
    }

    /// Le texte doit citer ses sources par renvoi `[n]`.
    pub(super) fn cites(&self) -> bool {
        self.strategy == Strategy::Research && !self.material.sources.is_empty()
    }

    /// Les citations et les nombres du texte sont vérifiés contre les
    /// sources (analyse de documents, recherche documentée).
    pub(super) fn checks_sources(&self) -> bool {
        matches!(self.strategy, Strategy::Documents | Strategy::Research)
            && !self.material.sources.is_empty()
    }

    /// Vérifications par programme d'un texte contre les sources : `quote`
    /// (bloquant), `figure` (signalé), et en recherche `citation` et, si
    /// `must_cite`, `uncited` (bloquants).
    pub(super) fn source_checks(&self, text: &str, must_cite: bool) -> Vec<Check> {
        if !self.checks_sources() {
            return Vec::new();
        }
        let corpus = &self.material.corpus;
        let (mut checks, _) = citations::quote_checks(text, corpus);
        checks.extend(citations::figure_checks(text, corpus).0);
        if self.cites() {
            checks.extend(citations::citation_checks(text, &corpus.known(), must_cite));
        }
        checks
    }

    /// Version gardée après la correction ciblée : une citation introuvable
    /// ou un renvoi inconnu restés sont réparés par programme ; leurs
    /// vérifications bloquantes laissent la place aux signalements
    /// (`quoteRemoved`, `citationRemoved`). Un texte qui n'a plus aucun
    /// renvoi alors qu'il doit citer (`must_cite`) garde `uncited`.
    pub(super) fn repaired(
        &self,
        text: String,
        checks: Vec<Check>,
        must_cite: bool,
    ) -> (String, Vec<Check>) {
        let faulty = |c: &Check| !c.passed && matches!(c.criterion.as_str(), "quote" | "citation");
        if !checks.iter().any(faulty) {
            return (text, checks);
        }
        let (fixed, flags) = self.repair_sources(&text);
        let mut checks: Vec<Check> = checks.into_iter().filter(|c| !faulty(c)).collect();
        checks.extend(flags);
        if self.cites() && !checks.iter().any(|c| c.criterion == "uncited") {
            checks.extend(
                citations::citation_checks(&fixed, &self.material.corpus.known(), must_cite)
                    .into_iter()
                    .filter(|c| c.criterion == "uncited"),
            );
        }
        (fixed, checks)
    }

    /// Ce que la correction a laissé, réparé par programme
    /// ([`citations::repair`]) ; rend le texte et les signalements.
    pub(super) fn repair_sources(&self, text: &str) -> (String, Vec<Check>) {
        if !self.checks_sources() {
            return (text.to_owned(), Vec::new());
        }
        let known = self.material.corpus.known();
        citations::repair(
            text,
            &self.material.corpus,
            self.cites().then_some(known.as_slice()),
        )
    }
}
