//! Recherche documentée (lot 4, contrat 113 § 2.4) : questions de recherche
//! et leurs requêtes, accord regroupé de l'utilisateur (autonomie `Ask` :
//! UNE question pour toutes les recherches du projet), recherche web,
//! choix des pages (adresses dédoublonnées, 2 par site et par question, 3
//! lues par question, 12 en tout), lecture des pages tour à tour (une page
//! par question, puis une deuxième… : chaque question a sa page avant
//! qu'une autre en ait deux, même quand le plafond de 12 est atteint) :
//! chaque page lue devient une source numérotée.
//!
//! Écart au contrat, pour la qualité : une page qui ne se lit pas est
//! remplacée par la suivante des résultats de sa question (jusqu'à
//! [`CANDIDATES`] essais par question), au lieu de manquer.
//!
//! Reprise : questions (et accord) sous `Questions`, résultats de chaque
//! requête sous `Search(n)`, pages choisies et leur état sous `Found`,
//! chaque page lue sous `Source(n)` : rien n'est cherché ni lu deux fois.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::flow::soft;
use super::prompts;
use super::sources::{MIN_SOURCE_CHARS, first_found, keep_source};
use super::tools::{Hit, ToolError};
use super::types::{
    Activity, Answer, Autonomy, EventKind, Question, Source, SourceKind, Spec, StateKey,
};
use super::{Run, Stop};

/// Pages lues par question, au plus.
pub const PER_QUESTION: usize = 3;
/// Pages lues en tout, au plus.
pub const MAX_PAGES: usize = 12;
/// Pages d'un même site retenues pour une question, au plus.
pub const PER_SITE: usize = 2;
/// Pages essayées par question, au plus (les suivantes remplacent une page
/// qui ne se lit pas).
pub const CANDIDATES: usize = 5;
/// Sources en dessous desquelles la recherche est dite maigre.
pub const FEW_SOURCES: usize = 4;

/// Une question de recherche et ses requêtes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Asked {
    pub question: String,
    pub queries: Vec<String>,
}

/// Questions de recherche (forme de la réponse du modèle, plus l'accord).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Questions {
    pub questions: Vec<Asked>,
    /// Recherches permises par l'utilisateur (autonomie `Ask`).
    #[serde(default)]
    pub approved: bool,
}

/// Un résultat gardé (état reprenable).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Found {
    title: String,
    url: String,
    snippet: String,
}

/// État d'une page choisie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum PageState {
    Pending,
    /// Lue : numéro de la source.
    Read(u32),
    Failed,
}

/// Une page choisie.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Page {
    /// Rang de sa question (0…).
    question: usize,
    url: String,
    title: String,
    state: PageState,
}

/// Pages choisies et leur état (sauvé sous [`StateKey::Found`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Pages {
    pages: Vec<Page>,
    /// Toutes les pages ont été lues ou sautées.
    done: bool,
}

/// Paramètres de suivi retirés d'une adresse.
fn tracking(name: &str) -> bool {
    name.starts_with("utm_")
        || matches!(
            name,
            "fbclid" | "gclid" | "msclkid" | "mc_cid" | "mc_eid" | "igshid" | "ref" | "ref_src"
        )
}

/// Adresse ramenée à une forme comparable : sans fragment ni paramètres de
/// suivi, hôte en minuscules sans « www. », sans barre finale. `None` : pas
/// une adresse http(s).
pub(super) fn canonical(raw: &str) -> Option<String> {
    let mut url = url::Url::parse(raw.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    url.set_fragment(None);
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(name, _)| !tracking(name))
        .map(|(n, v)| (n.into_owned(), v.into_owned()))
        .collect();
    if kept.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(kept);
    }
    let host = url.host_str()?.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    let mut rest = url.path().trim_end_matches('/').to_owned();
    if let Some(query) = url.query() {
        rest.push('?');
        rest.push_str(query);
    }
    Some(format!("{host}{rest}"))
}

/// Site d'une adresse canonique (son hôte).
fn site(canonical: &str) -> &str {
    canonical.split(['/', '?']).next().unwrap_or(canonical)
}

/// Pages à lire : pour chaque question, les résultats de ses requêtes pris
/// tour à tour dans l'ordre (premier de chaque requête, puis deuxième…),
/// adresses dédoublonnées sur tout le projet (`taken` : adresses déjà au
/// dossier), [`PER_SITE`] pages au plus par site et par question,
/// [`CANDIDATES`] par question.
pub(super) fn pick(results: &[Vec<Vec<Hit>>], taken: &BTreeSet<String>) -> Vec<Page> {
    let mut seen = taken.clone();
    let mut out = Vec::new();
    for (question, queries) in results.iter().enumerate() {
        let longest = queries.iter().map(Vec::len).max().unwrap_or(0);
        let mut sites: Vec<String> = Vec::new();
        let mut kept = 0;
        'ranks: for rank in 0..longest {
            for hits in queries {
                let Some(hit) = hits.get(rank) else {
                    continue;
                };
                let Some(address) = canonical(&hit.url) else {
                    continue;
                };
                let host = site(&address).to_owned();
                if sites.iter().filter(|s| **s == host).count() >= PER_SITE {
                    continue;
                }
                if !seen.insert(address) {
                    continue;
                }
                sites.push(host);
                out.push(Page {
                    question,
                    url: hit.url.trim().to_owned(),
                    title: hit.title.trim().to_owned(),
                    state: PageState::Pending,
                });
                kept += 1;
                if kept >= CANDIDATES {
                    break 'ranks;
                }
            }
        }
    }
    out
}

impl Run<'_> {
    /// Un outil, interrompu par l'annulation du projet.
    async fn tool<T>(
        &self,
        call: impl Future<Output = Result<T, ToolError>>,
    ) -> Result<Result<T, ToolError>, Stop> {
        if self.cancel.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        let result = tokio::select! {
            biased;
            () = self.cancel.cancelled() => return Err(Stop::Cancelled),
            result = call => result,
        };
        match result {
            // Arrêt du projet : quel que soit le code rendu par l'outil
            // interrompu (délai, entrée-sortie…), rien n'est marqué en échec.
            Err(error) if error.cancelled() || self.cancel.is_cancelled() => Err(Stop::Cancelled),
            other => Ok(other),
        }
    }

    /// Questions de recherche (réflexion 6 000, JSON) ; réponse illisible :
    /// une seule question, la tâche elle-même.
    async fn questions(&self, spec: &Spec) -> Result<Questions, Stop> {
        let project = self.project();
        let value = soft(
            self.json(
                StateKey::Questions,
                Activity::WritingQuestions,
                prompts::questions_call(spec, &project.task, &self.docs_early()),
            )
            .await,
        )?;
        let mut asked: Questions = value
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        for question in &mut asked.questions {
            question.question = question.question.trim().to_owned();
            question.queries = question
                .queries
                .iter()
                .map(|q| q.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|q| !q.is_empty())
                .take(2)
                .collect();
        }
        asked.questions.retain(|q| !q.queries.is_empty());
        asked.questions.truncate(6);
        if asked.questions.is_empty() {
            self.warn("questionsFallback").await;
            let query = if spec.title.is_empty() {
                project.title.clone()
            } else {
                spec.title.clone()
            };
            asked.questions.push(Asked {
                question: spec.goal.clone(),
                queries: vec![query],
            });
        }
        Ok(asked)
    }

    /// Recherche documentée : questions, accord, recherche, lecture des
    /// pages. Les pages lues s'ajoutent aux sources du projet.
    pub(super) async fn research(&mut self, spec: &Spec) -> Result<(), Stop> {
        let project = self.host.project();
        if !project.web {
            return Err(Stop::Failed("webOff".into()));
        }
        let mut asked = self.questions(spec).await?;
        // Accord regroupé (conception § 7) : une question pour toutes les
        // recherches du projet.
        if project.autonomy == Autonomy::Ask && !asked.approved {
            let target = asked
                .questions
                .iter()
                .flat_map(|q| q.queries.iter().cloned())
                .collect::<Vec<_>>()
                .join("\n");
            let question = Question::ApproveAction {
                tool: "webSearch".into(),
                target,
            };
            match self.ask(question).await {
                Answer::Action(true) => {}
                Answer::Cancelled => return Err(Stop::Cancelled),
                _ => return Err(Stop::Failed("webDenied".into())),
            }
            asked.approved = true;
            self.save(StateKey::Questions, &asked).await;
        }
        let mut pages = match self.load::<Pages>(StateKey::Found).await {
            Some(pages) => pages,
            None => {
                let pages = Pages {
                    pages: self.search(spec, &asked).await?,
                    done: false,
                };
                self.save(StateKey::Found, &pages).await;
                pages
            }
        };
        let base = first_found(project);
        let mut found: Vec<Source> = Vec::new();
        for page in &pages.pages {
            if let PageState::Read(n) = page.state
                && let Some(source) = self.load::<Source>(StateKey::Source(n)).await
            {
                found.push(source);
            }
        }
        // Numéros donnés dans l'ordre de lecture (tour à tour), pas dans
        // celui des questions : sources remises par numéro croissant.
        found.sort_by_key(|source| source.n);
        if !pages.done {
            let mut taken: BTreeSet<String> = self
                .material
                .sources
                .iter()
                .chain(found.iter())
                .filter_map(|s| s.url.as_deref().and_then(canonical))
                .collect();
            // Tour à tour : à chaque tour, chaque question lit UNE page (sa
            // candidate suivante ; une page qui ne se lit pas laisse la place
            // à la suivante de la même question, dans le même tour). Avec six
            // questions et douze pages au plus, chacune a ses deux pages, au
            // lieu de trois pour les quatre premières et aucune pour les
            // dernières. Le tour d'une question se lit dans son nombre de
            // pages lues : une reprise continue là où l'arrêt l'a laissée.
            let questions = pages
                .pages
                .iter()
                .map(|p| p.question + 1)
                .max()
                .unwrap_or(0);
            'rounds: for round in 0..PER_QUESTION {
                for question in 0..questions {
                    if found.len() >= MAX_PAGES {
                        break 'rounds;
                    }
                    let read_for_question = pages
                        .pages
                        .iter()
                        .filter(|p| p.question == question && matches!(p.state, PageState::Read(_)))
                        .count();
                    if read_for_question > round {
                        continue;
                    }
                    while let Some(i) = pages
                        .pages
                        .iter()
                        .position(|p| p.question == question && p.state == PageState::Pending)
                    {
                        let url = pages.pages[i].url.clone();
                        self.emit(EventKind::Activity {
                            activity: Activity::ReadingPage { url: url.clone() },
                        })
                        .await;
                        let read = self.tool(self.tools.read(&url)).await?;
                        let read = read.and_then(|page| {
                            if page.text.trim().chars().count() < MIN_SOURCE_CHARS {
                                return Err(ToolError::new("empty"));
                            }
                            // Redirigée vers une page déjà au dossier : en double.
                            match canonical(&page.url) {
                                Some(address) if !taken.insert(address.clone()) => {
                                    Err(ToolError::new("duplicate"))
                                }
                                _ => Ok(page),
                            }
                        });
                        let kept = match read {
                            Ok(page) => {
                                let n =
                                    base + u32::try_from(found.len()).unwrap_or(u32::MAX - base);
                                if page.truncated {
                                    // Page plus longue que la borne de
                                    // lecture : dit au rapport.
                                    self.note("pageCut").await;
                                }
                                let title = page.title.trim();
                                let source = Source {
                                    n,
                                    kind: SourceKind::Page,
                                    name: if title.is_empty() {
                                        pages.pages[i].title.clone()
                                    } else {
                                        title.to_owned()
                                    },
                                    url: Some(page.url),
                                    text: page.text.trim().to_owned(),
                                };
                                keep_source(self.host, &source).await;
                                found.push(source);
                                pages.pages[i].state = PageState::Read(n);
                                true
                            }
                            Err(error) => {
                                // i18n-ignore : journal.
                                crate::app_log!(
                                    "chatonlm: workshop: page skipped ({})",
                                    error.code
                                );
                                self.note("pageSkipped").await;
                                pages.pages[i].state = PageState::Failed;
                                false
                            }
                        };
                        self.save(StateKey::Found, &pages).await;
                        if kept {
                            break;
                        }
                    }
                }
            }
            // Assez de pages : celles qui restent ne servaient que de rechange.
            for page in &mut pages.pages {
                if page.state == PageState::Pending {
                    page.state = PageState::Failed;
                }
            }
            pages.done = true;
            self.save(StateKey::Found, &pages).await;
        }
        if found.len() < 2 && self.material.sources.is_empty() {
            return Err(Stop::Failed("noSources".into()));
        }
        if found.len() < FEW_SOURCES {
            self.note("fewSources").await;
        }
        // Question de chaque page : sa lecture s'y oriente.
        for page in &pages.pages {
            if let (PageState::Read(n), Some(asked)) =
                (page.state, asked.questions.get(page.question))
            {
                self.material
                    .questions
                    .insert(n, format!("{} {}", asked.question, asked.queries.join(" ")));
            }
        }
        let mut sources = std::mem::take(&mut self.material.sources);
        sources.extend(found);
        self.set_sources(sources);
        Ok(())
    }

    /// Recherches de toutes les requêtes (résultats sauvés un par un ; un
    /// échec : avertissement `searchFailed`, on continue), puis choix des
    /// pages.
    async fn search(&self, spec: &Spec, asked: &Questions) -> Result<Vec<Page>, Stop> {
        let total = u32::try_from(
            asked
                .questions
                .iter()
                .map(|q| q.queries.len())
                .sum::<usize>(),
        )
        .unwrap_or(u32::MAX);
        let mut n = 0u32;
        let mut results: Vec<Vec<Vec<Hit>>> = Vec::new();
        for question in &asked.questions {
            let mut per_query = Vec::new();
            for query in &question.queries {
                n += 1;
                let hits = match self.load::<Vec<Found>>(StateKey::Search(n)).await {
                    Some(saved) => saved,
                    None => {
                        self.emit(EventKind::Activity {
                            activity: Activity::Searching { n, total },
                        })
                        .await;
                        match self.tool(self.tools.search(query, &spec.language)).await? {
                            Ok(hits) => {
                                let hits: Vec<Found> = hits
                                    .into_iter()
                                    .take(8)
                                    .map(|h| Found {
                                        title: h.title,
                                        url: h.url,
                                        snippet: h.snippet,
                                    })
                                    .collect();
                                self.save(StateKey::Search(n), &hits).await;
                                hits
                            }
                            // Web coupé en cours de route : rien ne se
                            // trouvera, le projet s'arrête là-dessus.
                            Err(error) if error.code == "webOff" => {
                                return Err(Stop::Failed("webOff".into()));
                            }
                            Err(error) => {
                                // i18n-ignore : journal.
                                crate::app_log!(
                                    "chatonlm: workshop: search failed ({})",
                                    error.code
                                );
                                self.note("searchFailed").await;
                                Vec::new()
                            }
                        }
                    }
                };
                per_query.push(
                    hits.into_iter()
                        .map(|h| Hit {
                            title: h.title,
                            url: h.url,
                            snippet: h.snippet,
                        })
                        .collect::<Vec<Hit>>(),
                );
            }
            results.push(per_query);
        }
        let taken: BTreeSet<String> = self
            .material
            .sources
            .iter()
            .filter_map(|s| s.url.as_deref().and_then(canonical))
            .collect();
        Ok(pick(&results, &taken))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(url: &str) -> Hit {
        Hit {
            title: format!("Titre de {url}"),
            url: url.into(),
            snippet: String::new(),
        }
    }

    #[test]
    fn addresses_are_compared_without_fragments_or_tracking() {
        assert_eq!(
            canonical("https://www.Exemple.org/a/?utm_source=x&id=3&fbclid=y#partie").unwrap(),
            "exemple.org/a?id=3"
        );
        assert_eq!(
            canonical("http://exemple.org/a").unwrap(),
            canonical("https://www.exemple.org/a/#haut").unwrap()
        );
        assert!(canonical("ftp://exemple.org/a").is_none());
        assert!(canonical("pas une adresse").is_none());
    }

    /// Dédoublonnage et plafonds : résultats des requêtes pris tour à tour,
    /// 2 pages par site et par question, 5 candidates par question, une
    /// adresse jamais deux fois (ni déjà au dossier).
    #[test]
    fn pages_are_deduplicated_and_capped() {
        let first = vec![
            hit("https://a.org/1"),
            hit("https://a.org/2"),
            hit("https://a.org/3"),
            hit("https://b.org/1?utm_source=x"),
            hit("https://c.org/1"),
            hit("https://d.org/1"),
            hit("https://e.org/1"),
        ];
        let second = vec![hit("https://b.org/1#haut"), hit("https://f.org/1")];
        let other = vec![vec![
            hit("https://a.org/1/"),
            hit("https://deja.org/page"),
            hit("https://g.org/1"),
        ]];
        let taken = BTreeSet::from(["deja.org/page".to_owned()]);
        let pages = pick(&[vec![first, second], other], &taken);
        let urls = |question: usize| -> Vec<&str> {
            pages
                .iter()
                .filter(|p| p.question == question)
                .map(|p| p.url.as_str())
                .collect()
        };
        assert_eq!(
            urls(0),
            vec![
                "https://a.org/1",
                "https://b.org/1#haut",
                "https://a.org/2",
                "https://f.org/1",
                "https://c.org/1",
            ]
        );
        // a.org/1 déjà pris par la première question, deja.org déjà au dossier.
        assert_eq!(urls(1), vec!["https://g.org/1"]);
        assert!(pages.iter().all(|p| p.state == PageState::Pending));
    }
}
