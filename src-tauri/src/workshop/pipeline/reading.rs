//! Lecture par notes d'une source (lot 4, contrat 113 § 2.2) : une requête
//! par morceau (réflexion 4 000, JSON), contrôles par programme
//! (`notes.rs` : citation mot pour mot, plafond → morceau recoupé et relu
//! une fois, couverture → UNE requête de complément), notes sauvées et
//! écrites dans `.atelier/notes/NN.md`.
//!
//! Reprise : chaque requête a sa clé (`Reading`, `ReadingMore`), les notes
//! vérifiées d'une source la leur (`SourceNotes`) : rien n'est relu.

use std::future::Future;
use std::pin::Pin;

use super::finish::WORK_DIR;
use super::flow::soft;
use super::notes::{self, CHUNK_CHARS, MAX_MISSING, MAX_NOTES, Note, SourceNotes};
use super::prompts;
use super::types::{Activity, Source, Spec, StateKey};
use super::{Run, Stop};

/// Clé d'une moitié de morceau recoupé : `chunk * 1000 + 1` ou `+ 2` (un
/// morceau n'atteint jamais ce rang : il faudrait une source de 6 millions
/// de caractères).
const HALF_KEY: u32 = 1_000;

/// Ce qu'une lecture d'un morceau a donné.
#[derive(Default)]
struct Read {
    notes: Vec<Note>,
    /// Requêtes de lecture abouties.
    requests: u32,
    dropped: u32,
    capped: bool,
    landmarks: u32,
    missing: u32,
}

/// Un morceau à lire.
struct Passage<'a> {
    text: &'a str,
    /// Clé d'état.
    key: u32,
    /// Rang montré (1…) et nombre de morceaux de la source.
    rank: u32,
    total: u32,
}

type Boxed<'b, T> = Pin<Box<dyn Future<Output = T> + Send + 'b>>;

impl Run<'_> {
    /// Notes de `source`, orientées par la tâche, la spécification et, en
    /// recherche, la `question` de la page (vide : aucune ; les morceaux qui
    /// n'en partagent aucun mot ne sont pas lus, et sont comptés).
    pub(super) async fn read_source(
        &self,
        spec: &Spec,
        source: &Source,
        question: &str,
    ) -> Result<SourceNotes, Stop> {
        if let Some(saved) = self
            .load::<SourceNotes>(StateKey::SourceNotes(source.n))
            .await
        {
            return Ok(saved);
        }
        let chunks = notes::chunks(&source.text, CHUNK_CHARS);
        let total = u32::try_from(chunks.len()).unwrap_or(u32::MAX);
        let mut out = SourceNotes {
            source: source.n,
            ..SourceNotes::default()
        };
        for (text, rank) in chunks.iter().zip(1u32..) {
            if !question.is_empty() && !notes::relevant(text, question) {
                out.skipped += 1;
                continue;
            }
            let passage = Passage {
                text,
                key: rank,
                rank,
                total,
            };
            let read = self
                .read_passage(spec, source, question, passage, 0)
                .await?;
            out.chunks += read.requests;
            out.quotes_dropped += read.dropped;
            out.capped |= read.capped;
            out.landmarks += read.landmarks;
            out.landmarks_missing += read.missing;
            out.notes.extend(read.notes);
        }
        notes::dedupe(&mut out.notes);
        if out.quotes_dropped > 0 {
            self.note("quotesDropped").await;
        }
        if out.capped {
            self.note("notesCapped").await;
        }
        self.save(StateKey::SourceNotes(source.n), &out).await;
        let file = format!("{WORK_DIR}/notes/{:02}.md", source.n);
        if let Err(code) = self
            .host
            .write_file(&file, notes::notes_file(source, &out).as_bytes())
            .await
        {
            // Copie lisible seulement : le projet continue.
            // i18n-ignore : journal.
            crate::app_log!("chatonlm: workshop: notes file not written ({code})");
        }
        Ok(out)
    }

    /// Lit un morceau ; plafond atteint au premier passage : recoupé en deux
    /// moitiés, relues (une fois : `depth` 1 ne recoupe plus).
    fn read_passage<'b>(
        &'b self,
        spec: &'b Spec,
        source: &'b Source,
        question: &'b str,
        passage: Passage<'b>,
        depth: u8,
    ) -> Boxed<'b, Result<Read, Stop>> {
        Box::pin(async move {
            let project = self.project();
            let activity = Activity::ReadingSource {
                source: source.n,
                chunk: passage.rank,
                chunks: passage.total,
            };
            let value = soft(
                self.json(
                    StateKey::Reading {
                        source: source.n,
                        chunk: passage.key,
                    },
                    activity,
                    prompts::notes_call(
                        spec,
                        &project.task,
                        question,
                        source,
                        passage.text,
                        passage.rank,
                        passage.total,
                    ),
                )
                .await,
            )?;
            let Some(value) = value else {
                // Réponse illisible : le morceau manque (dit), on continue.
                self.warn("readingFailed").await;
                return Ok(Read::default());
            };
            let mut found = notes::read_notes(&value, source.n, passage.rank);
            if found.len() >= MAX_NOTES
                && depth == 0
                && let Some((first, second)) = notes::halves(passage.text)
            {
                // Plafond atteint : le morceau avait plus à dire. Deux
                // moitiés, relues chacune avec son propre plafond.
                let mut out = Read::default();
                for (text, k) in [(first, 1), (second, 2)] {
                    let half = Passage {
                        text: &text,
                        key: passage.key * HALF_KEY + k,
                        rank: passage.rank,
                        total: passage.total,
                    };
                    let read = self.read_passage(spec, source, question, half, 1).await?;
                    out.requests += read.requests;
                    out.dropped += read.dropped;
                    out.capped |= read.capped;
                    out.landmarks += read.landmarks;
                    out.missing += read.missing;
                    out.notes.extend(read.notes);
                }
                return Ok(out);
            }
            // Encore au plafond après la recoupe (`capped`) : dit au rapport,
            // une seule fois, en fin de lecture de la source.
            let mut out = Read {
                requests: 1,
                capped: found.len() >= MAX_NOTES,
                dropped: notes::verify_quotes(&mut found, passage.text),
                ..Read::default()
            };
            // Couverture : noms propres et années du morceau absents de
            // toutes ses notes → UNE requête de complément. Un morceau sans
            // aucune note a été jugé inutile à la tâche : rien à compléter.
            let marks = notes::landmarks(passage.text);
            let mut absent = notes::missing(&marks, &found);
            if !absent.is_empty() && !found.is_empty() {
                absent.truncate(MAX_MISSING);
                let noted: Vec<String> = found.iter().map(|n| n.fact.clone()).collect();
                let more = soft(
                    self.json(
                        StateKey::ReadingMore {
                            source: source.n,
                            chunk: passage.key,
                        },
                        Activity::CompletingNotes {
                            source: source.n,
                            chunk: passage.rank,
                        },
                        prompts::notes_more_call(
                            spec,
                            &project.task,
                            question,
                            source,
                            passage.text,
                            &noted,
                            &absent,
                        ),
                    )
                    .await,
                )?;
                if let Some(more) = more {
                    let mut extra = notes::read_notes(&more, source.n, passage.rank);
                    out.dropped += notes::verify_quotes(&mut extra, passage.text);
                    found.extend(extra);
                    notes::dedupe(&mut found);
                }
            }
            out.landmarks = u32::try_from(marks.len()).unwrap_or(u32::MAX);
            out.missing = u32::try_from(notes::missing(&marks, &found).len()).unwrap_or(u32::MAX);
            out.notes = found;
            Ok(out)
        })
    }
}
