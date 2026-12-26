//! Citations et renvois d'un texte, vérifiés par programme contre les
//! sources (lot 4, contrat 113 § 2.3 et § 2.4). Logique pure.
//!
//! - `quote` : tout passage entre guillemets d'au moins [`MIN_QUOTE_WORDS`]
//!   mots doit se retrouver mot pour mot dans une source (texte ENTIER des
//!   sources) ; bloquant.
//! - `figure` : nombres (2 chiffres et plus, pourcentages, années) absents de
//!   toutes les sources ; signalés, jamais bloquants.
//! - `citation` : un renvoi `[n]` désigne une source lue ; bloquant.
//! - `uncited` : un texte qui doit citer n'a aucun renvoi ; bloquant.
//! - Réparation par programme de ce que la correction ciblée a laissé :
//!   guillemets d'un passage introuvable retirés, renvoi inconnu retiré
//!   (signalés : `quoteRemoved`, `citationRemoved`). Le livrable ne garde
//!   ainsi jamais une fausse citation mot pour mot ni un renvoi dans le vide.
//! - Bibliographie des seules sources citées.
//!
//! Code commun à Linux et Windows.

use std::collections::BTreeSet;

use super::notes::{normal, quote_in, word_count};
use super::text::clip;
use super::types::{Check, CheckMethod, Source};

/// Mots d'un passage entre guillemets à partir desquels il est cherché dans
/// les sources (en dessous : un terme, un titre court).
pub const MIN_QUOTE_WORDS: usize = 6;
/// Nombres absents listés un par un dans les vérifications, au plus (le
/// décompte, lui, est entier).
const MAX_FIGURE_CHECKS: usize = 15;

/// Les sources, prêtes à être interrogées.
#[derive(Clone, Debug, Default)]
pub struct Corpus {
    /// (numéro, texte normalisé par [`normal`]).
    texts: Vec<(u32, String)>,
    /// Nombres des sources (et de la tâche), normalisés.
    numbers: BTreeSet<String>,
    /// Tâche, spécification et noms des sources, normalisés : leurs mots
    /// peuvent être cités entre guillemets (le texte d'une règle donnée par
    /// l'utilisateur, le titre d'une page), sans être une source.
    extra: String,
}

impl Corpus {
    /// `extra` : tâche de l'utilisateur et spécification ; leurs nombres
    /// sont permis, leurs mots peuvent être cités.
    pub fn new(sources: &[Source], extra: &str) -> Self {
        let mut numbers: BTreeSet<String> = BTreeSet::new();
        for source in sources {
            numbers.extend(figures(&source.text).into_iter().map(|f| f.value));
            numbers.extend(figures(&source.name).into_iter().map(|f| f.value));
        }
        numbers.extend(figures(extra).into_iter().map(|f| f.value));
        // Noms des sources : le titre d'une page ou d'un document cité entre
        // guillemets (« selon l'article « … » ») n'est pas une fausse
        // citation.
        let mut extra = extra.to_owned();
        for source in sources {
            extra.push('\n');
            extra.push_str(&source.name);
        }
        Corpus {
            texts: sources.iter().map(|s| (s.n, normal(&s.text))).collect(),
            numbers,
            extra: normal(&extra),
        }
    }

    /// Numéros des sources.
    pub fn known(&self) -> Vec<u32> {
        self.texts.iter().map(|(n, _)| *n).collect()
    }

    /// Source où `passage` se retrouve mot pour mot ; 0 : dans la tâche, la
    /// spécification ou le nom d'une source (pas le texte d'une source).
    pub fn find(&self, passage: &str) -> Option<u32> {
        self.texts
            .iter()
            .find(|(_, text)| quote_in(passage, text))
            .map(|(n, _)| *n)
            .or_else(|| quote_in(passage, &self.extra).then_some(0))
    }
}

// ---------------------------------------------------------------------------
// Passages entre guillemets

/// Un passage entre guillemets : octets du guillemet ouvrant, du contenu, du
/// guillemet fermant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Quoted {
    open: usize,
    start: usize,
    end: usize,
    close: usize,
}

/// Passages entre guillemets (« », “ ”, " ") d'un texte, hors blocs de code ;
/// un guillemet ouvert se ferme dans son paragraphe.
fn quoted(text: &str) -> Vec<Quoted> {
    let mut out = Vec::new();
    let mut fenced = false;
    let mut offset = 0;
    // (guillemet fermant attendu, octet du guillemet ouvrant, début du contenu).
    let mut open: Option<(char, usize, usize)> = None;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            open = None;
        } else if line.trim().is_empty() {
            open = None;
        } else if !fenced {
            for (i, c) in line.char_indices() {
                let at = offset + i;
                match open {
                    Some((closing, from, start)) if c == closing => {
                        out.push(Quoted {
                            open: from,
                            start,
                            end: at,
                            close: at + c.len_utf8(),
                        });
                        open = None;
                    }
                    Some(_) => {}
                    None => {
                        let closing = match c {
                            '«' => Some('»'),
                            '“' => Some('”'),
                            '"' => Some('"'),
                            _ => None,
                        };
                        if let Some(closing) = closing {
                            open = Some((closing, at, at + c.len_utf8()));
                        }
                    }
                }
            }
        }
        offset += line.len();
    }
    out
}

/// Passages cités assez longs pour être cherchés.
fn long_quotes(text: &str) -> Vec<(Quoted, &str)> {
    quoted(text)
        .into_iter()
        .map(|q| (q, text[q.start..q.end].trim()))
        .filter(|(_, passage)| word_count(passage) >= MIN_QUOTE_WORDS)
        .collect()
}

/// Décompte des citations d'un texte.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Quotes {
    pub checked: u32,
    pub found: u32,
    /// Sources où une citation a été retrouvée.
    pub sources: BTreeSet<u32>,
}

/// Citations d'un texte cherchées dans les sources : une vérification
/// bloquante `quote` par passage introuvable, et le décompte.
pub fn quote_checks(text: &str, corpus: &Corpus) -> (Vec<Check>, Quotes) {
    let mut checks = Vec::new();
    let mut stats = Quotes::default();
    for (_, passage) in long_quotes(text) {
        stats.checked += 1;
        match corpus.find(passage) {
            Some(n) => {
                stats.found += 1;
                if n > 0 {
                    stats.sources.insert(n);
                }
            }
            None => checks.push(Check {
                criterion: "quote".into(),
                method: CheckMethod::Program,
                passed: false,
                evidence: "notFound".into(),
                where_: Some(clip(passage, 300).to_owned()),
                blocking: true,
            }),
        }
    }
    (checks, stats)
}

// ---------------------------------------------------------------------------
// Nombres

/// Un nombre d'un texte : tel qu'écrit, et normalisé (séparateurs de
/// milliers retirés, virgule décimale changée en point, « 32k » → 32000).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Figure {
    pub shown: String,
    pub value: String,
    pub percent: bool,
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '\u{2009}')
}

/// Nombres d'un texte. Écartés : un nombre collé à des lettres (« GPT-4 »,
/// « A100 »), un renvoi `[n]`, un numéro de liste ou de titre en tête de
/// ligne. Les deux bornes d'une plage à trait d'union sont lues
/// (« 2019-2024 », « 10-15 % »).
pub fn figures(text: &str) -> Vec<Figure> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if !c.is_ascii_digit() {
            if !(c.is_whitespace() || matches!(c, '#' | '-' | '*' | '>' | '|')) {
                line_start = false;
            }
            i += 1;
            continue;
        }
        let start = i;
        // Collé : une lettre juste avant, ou un trait d'union précédé d'une
        // lettre (« GPT-4 »). « -5 » après une espace et la seconde borne
        // d'une plage (« 2019-2024 », « 10-15 % ») sont des nombres.
        let glued = match start.checked_sub(1).map(|i| chars[i]) {
            Some('-') => start >= 2 && chars[start - 2].is_alphabetic(),
            Some(before) => before.is_alphabetic(),
            None => false,
        };
        let bracket = start > 0 && matches!(chars[start - 1], '[' | '^');
        let mut value = String::new();
        let mut group = 0usize;
        while i < chars.len() {
            let c = chars[i];
            if c.is_ascii_digit() {
                value.push(c);
                group += 1;
                i += 1;
                continue;
            }
            let digits_after = chars[i + 1..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            let thousands = digits_after == 3
                && group <= 3
                && (is_space(c) || c == ',' || c == '.')
                && chars.get(i + 4).is_none_or(|c| !c.is_ascii_digit());
            if thousands {
                // Séparateur de milliers : sauté. Une décimale à trois
                // chiffres (« 0.125 ») reste une décimale.
                if (c == '.' || c == ',') && value == "0" {
                    value.push('.');
                }
                i += 1;
                group = 0;
                continue;
            }
            if (c == ',' || c == '.') && digits_after > 0 && !value.contains('.') {
                value.push('.');
                i += 1;
                group = 4;
                continue;
            }
            break;
        }
        let shown: String = chars[start..i].iter().collect();
        // « 32k » : milliers.
        if chars.get(i).is_some_and(|c| matches!(c, 'k' | 'K'))
            && chars.get(i + 1).is_none_or(|c| !c.is_alphanumeric())
            && !value.contains('.')
        {
            value.push_str("000");
            i += 1;
        }
        let mut j = i;
        while chars.get(j).is_some_and(|c| is_space(*c)) {
            j += 1;
        }
        let percent = chars.get(j) == Some(&'%');
        // Numéro de liste ou de titre : « 1. », « 12) » en tête de ligne.
        let marker = line_start
            && chars.get(i).is_some_and(|c| matches!(c, '.' | ')'))
            && chars.get(i + 1).is_none_or(|c| c.is_whitespace());
        line_start = false;
        if glued || bracket || marker {
            continue;
        }
        out.push(Figure {
            shown,
            value,
            percent,
        });
    }
    out
}

/// Décompte des nombres d'un texte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Figures {
    pub checked: u32,
    pub missing: u32,
}

/// Nombres du texte (2 chiffres et plus, pourcentages) absents de toutes
/// les sources : une vérification `figure` non bloquante par nombre (au plus
/// [`MAX_FIGURE_CHECKS`]), et le décompte.
pub fn figure_checks(text: &str, corpus: &Corpus) -> (Vec<Check>, Figures) {
    let mut checks = Vec::new();
    let mut stats = Figures::default();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    // Les renvois et la bibliographie ne sont pas des nombres du texte.
    for figure in figures(text) {
        let digits = figure.value.chars().filter(char::is_ascii_digit).count();
        if digits < 2 && !figure.percent {
            continue;
        }
        if !seen.insert(format!("{}{}", figure.value, u8::from(figure.percent))) {
            continue;
        }
        stats.checked += 1;
        if corpus.numbers.contains(&figure.value) {
            continue;
        }
        stats.missing += 1;
        if checks.len() < MAX_FIGURE_CHECKS {
            let shown = if figure.percent {
                format!("{} %", figure.shown)
            } else {
                figure.shown.clone()
            };
            checks.push(Check {
                criterion: "figure".into(),
                method: CheckMethod::Program,
                passed: false,
                evidence: shown.clone(),
                where_: Some(shown),
                blocking: false,
            });
        }
    }
    (checks, stats)
}

// ---------------------------------------------------------------------------
// Renvois [n]

/// Un renvoi : ses octets dans le texte, les numéros qu'il porte.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Reference {
    start: usize,
    end: usize,
    numbers: Vec<u32>,
}

/// Octets de `text` qui sont du code : blocs ``` / ~~~ (lignes de clôture
/// comprises ; un bloc jamais fermé va jusqu'à la fin) et code en ligne
/// (entre deux suites d'accents graves de même longueur, sur une ligne).
fn code_spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut fenced: Option<usize> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            match fenced.take() {
                Some(start) => out.push((start, offset + line.len())),
                None => fenced = Some(offset),
            }
        } else if fenced.is_none() {
            let bytes = line.as_bytes();
            let run_at = |at: usize| bytes[at..].iter().take_while(|b| **b == b'`').count();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] != b'`' {
                    i += 1;
                    continue;
                }
                let run = run_at(i);
                let mut j = i + run;
                let mut close = None;
                while j < bytes.len() {
                    if bytes[j] != b'`' {
                        j += 1;
                        continue;
                    }
                    let found = run_at(j);
                    if found == run {
                        close = Some(j + found);
                        break;
                    }
                    j += found;
                }
                match close {
                    Some(end) => {
                        out.push((offset + i, offset + end));
                        i = end;
                    }
                    None => i += run,
                }
            }
        }
        offset += line.len();
    }
    if let Some(start) = fenced {
        out.push((start, text.len()));
    }
    out
}

/// Renvois `[n]`, `[1, 3]`, `[2-4]` d'un texte. Pas un lien Markdown
/// (`[1](…)`, définition `[1]: …` en tête de ligne), ni une note de bas de
/// page (`[^1]`), ni du code (bloc ou code en ligne : `items[0]`,
/// `m[1][2]`), ni un crochet qui porte un 0 (aucune source n'a ce numéro :
/// indice, intervalle « [0, 1] »). `[3]:` dans une phrase est un renvoi.
fn references(text: &str) -> Vec<Reference> {
    let bytes = text.as_bytes();
    let code = code_spans(text);
    let mut spans = code.iter().peekable();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        // Code : sauté d'un bloc.
        while spans.peek().is_some_and(|(_, end)| *end <= i) {
            spans.next();
        }
        if let Some((start, end)) = spans.peek()
            && *start <= i
        {
            i = *end;
            continue;
        }
        if bytes[i] != b'[' {
            i += 1;
            continue;
        }
        let Some(len) = text[i + 1..].find(']') else {
            break;
        };
        let inner = &text[i + 1..i + 1 + len];
        let end = i + len + 2;
        let after = bytes.get(end).copied();
        let plain = !inner.is_empty()
            && inner.len() <= 40
            && inner
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, ',' | ';' | ' ' | '-' | '–'))
            && inner.chars().any(|c| c.is_ascii_digit())
            && after != Some(b'(')
            // Définition de lien Markdown : `[1]: adresse` en tête de ligne.
            && !(after == Some(b':')
                && text[..i]
                    .trim_end_matches([' ', '\t'])
                    .chars()
                    .next_back()
                    .is_none_or(|c| c == '\n'));
        if !plain {
            i += 1;
            continue;
        }
        let mut numbers: Vec<u32> = Vec::new();
        for piece in inner.split([',', ';']) {
            let piece = piece.trim();
            let bounds: Vec<u32> = piece
                .split(['-', '–'])
                .filter_map(|n| n.trim().parse().ok())
                .collect();
            match bounds.as_slice() {
                [n] => numbers.push(*n),
                [a, b] if a <= b && b - a <= 30 => numbers.extend(*a..=*b),
                other => numbers.extend(other.iter().copied()),
            }
        }
        if numbers.contains(&0) {
            // Les sources sont numérotées à partir de 1.
            i = end;
            continue;
        }
        out.push(Reference {
            start: i,
            end,
            numbers,
        });
        i = end;
    }
    out
}

/// Sources citées par renvoi dans `text`.
pub fn cited(text: &str) -> BTreeSet<u32> {
    references(text)
        .into_iter()
        .flat_map(|r| r.numbers)
        .collect()
}

/// Renvois du texte : `citation` (bloquant) pour chaque numéro qui ne
/// désigne aucune source de `known` ; `uncited` (bloquant) si `must_cite` et
/// que le texte n'a aucun renvoi.
pub fn citation_checks(text: &str, known: &[u32], must_cite: bool) -> Vec<Check> {
    let found = cited(text);
    let mut checks: Vec<Check> = found
        .iter()
        .filter(|n| !known.contains(n))
        .map(|n| Check {
            criterion: "citation".into(),
            method: CheckMethod::Program,
            passed: false,
            evidence: "unknown".into(),
            where_: Some(format!("[{n}]")),
            blocking: true,
        })
        .collect();
    if must_cite && found.is_empty() {
        checks.push(Check {
            criterion: "uncited".into(),
            method: CheckMethod::Program,
            passed: false,
            evidence: "0".into(),
            where_: None,
            blocking: true,
        });
    }
    checks
}

// ---------------------------------------------------------------------------
// Réparation par programme

fn flag(criterion: &str, place: String) -> Check {
    Check {
        criterion: criterion.into(),
        method: CheckMethod::Program,
        passed: false,
        evidence: place.clone(),
        where_: Some(place),
        blocking: false,
    }
}

/// Ce que la correction ciblée a laissé, réparé par programme : guillemets
/// d'un passage introuvable dans les sources retirés (le passage reste,
/// comme une reformulation : plus de fausse citation mot pour mot) ; avec
/// `known`, numéros de renvoi inconnus retirés. Chaque retrait est signalé
/// (`quoteRemoved`, `citationRemoved`, non bloquants).
pub fn repair(text: &str, corpus: &Corpus, known: Option<&[u32]>) -> (String, Vec<Check>) {
    let mut flags = Vec::new();
    // (début, fin, remplacement), triés ensuite par position.
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for (q, passage) in long_quotes(text) {
        if corpus.find(passage).is_none() {
            edits.push((q.open, q.close, passage.to_owned()));
            flags.push(flag("quoteRemoved", clip(passage, 300).to_owned()));
        }
    }
    if let Some(known) = known {
        for reference in references(text) {
            if reference.numbers.iter().all(|n| known.contains(n)) {
                continue;
            }
            let kept: Vec<String> = reference
                .numbers
                .iter()
                .filter(|n| known.contains(n))
                .map(u32::to_string)
                .collect();
            for n in reference.numbers.iter().filter(|n| !known.contains(n)) {
                flags.push(flag("citationRemoved", format!("[{n}]")));
            }
            if kept.is_empty() {
                // L'espace d'avant part avec le renvoi.
                let start = if text[..reference.start].ends_with([' ', '\u{a0}']) {
                    text[..reference.start]
                        .char_indices()
                        .next_back()
                        .map_or(reference.start, |(i, _)| i)
                } else {
                    reference.start
                };
                edits.push((start, reference.end, String::new()));
            } else {
                edits.push((
                    reference.start,
                    reference.end,
                    format!("[{}]", kept.join(", ")),
                ));
            }
        }
    }
    if edits.is_empty() {
        return (text.to_owned(), flags);
    }
    edits.sort_by_key(|(start, _, _)| *start);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end, replacement) in edits {
        if start < at {
            // Renvoi à l'intérieur d'un passage déjà réécrit : laissé.
            continue;
        }
        out.push_str(&text[at..start]);
        out.push_str(&replacement);
        at = end;
    }
    out.push_str(&text[at..]);
    (out, flags)
}

// ---------------------------------------------------------------------------
// Bibliographie

/// Titre de la section des sources, dans la langue de sortie. i18n-ignore :
/// contenu du livrable (langue de la tâche).
pub fn sources_heading(language: &str) -> &'static str {
    match language {
        "es" => "Fuentes",
        "de" => "Quellen",
        "it" => "Fonti",
        "pt" => "Fontes",
        "nl" => "Bronnen",
        _ => "Sources",
    }
}

/// Titres d'une liste de sources écrite par le modèle (retirée : celle du
/// programme la remplace). i18n-ignore : titres cherchés.
const OWN_LISTS: &[&str] = &[
    "sources",
    "references",
    "bibliographie",
    "bibliography",
    "fuentes",
    "referencias",
    "bibliografia",
    "quellen",
    "fonti",
    "fontes",
    "bronnen",
    "sources et references",
    "liste des sources",
];

/// Le texte sans sa dernière section si c'est une liste de sources écrite
/// par le modèle.
pub fn without_own_list(text: &str) -> String {
    let mut last: Option<usize> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('#') {
            last = Some(offset);
        }
        offset += line.len();
    }
    let Some(at) = last.filter(|at| *at > 0) else {
        return text.to_owned();
    };
    let title = text[at..].lines().next().unwrap_or("");
    let title = super::text::folded(title.trim_start_matches('#').trim());
    let title = title.trim_matches(|c: char| !c.is_alphanumeric());
    if OWN_LISTS.contains(&title) {
        text[..at].trim_end().to_owned()
    } else {
        text.to_owned()
    }
}

/// Section finale des sources citées par renvoi : `[n] Titre — adresse`,
/// numéros inchangés ; `None` : aucune source citée.
pub fn bibliography(text: &str, sources: &[Source], language: &str) -> Option<String> {
    let cited = cited(text);
    let lines: Vec<String> = sources
        .iter()
        .filter(|s| cited.contains(&s.n))
        .map(|s| match &s.url {
            Some(url) => format!("- [{}] {} — {url}", s.n, s.name),
            None => format!("- [{}] {}", s.n, s.name),
        })
        .collect();
    (!lines.is_empty()).then(|| format!("## {}\n\n{}", sources_heading(language), lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workshop::pipeline::types::SourceKind;

    fn source(n: u32, name: &str, url: Option<&str>, text: &str) -> Source {
        Source {
            n,
            kind: if url.is_some() {
                SourceKind::Page
            } else {
                SourceKind::File
            },
            name: name.into(),
            url: url.map(str::to_owned),
            text: text.into(),
        }
    }

    fn corpus() -> Corpus {
        Corpus::new(
            &[
                source(
                    1,
                    "doc.md",
                    None,
                    "RULER (2024) montre que la longueur utile n’atteint que 50 % de la fenêtre \
                     annoncée, soit 16 000 jetons sur 32k. Le coût est de 3,5 € par million.",
                ),
                source(
                    2,
                    "Page",
                    Some("https://exemple.org/a"),
                    "NoLiMa (2025): recall drops at 32,000 tokens; 11 models out of 12 fall below \
                     half of their baseline.",
                ),
            ],
            "Écris 1 500 mots sur la règle « garder le contexte de chaque tâche très court ».",
        )
    }

    #[test]
    fn long_quotes_must_be_found_word_for_word_in_a_source() {
        let text = "Le rapport dit : « la longueur utile n'atteint que 50 % de la fenêtre \
                    annoncée ». Il ajoute que « le rappel s'effondre toujours avant dix mille \
                    jetons de contexte ». Le terme « longueur utile » revient souvent. \
                    “recall drops at 32,000 tokens; 11 models” is quoted too.\n\n```\n« un bloc \
                    de code avec plus de six mots dedans »\n```";
        let (checks, stats) = quote_checks(text, &corpus());
        assert_eq!((stats.checked, stats.found), (3, 2));
        assert_eq!(stats.sources, BTreeSet::from([1, 2]));
        // Les mots de la tâche peuvent être cités : pas une source.
        let (none, task) = quote_checks(
            "La règle « garder le contexte de chaque tâche très court » est la première.",
            &corpus(),
        );
        assert!(none.is_empty());
        assert_eq!((task.checked, task.found, task.sources.len()), (1, 1, 0));
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].criterion, "quote");
        assert!(checks[0].blocking && !checks[0].passed);
        assert!(
            checks[0]
                .where_
                .as_deref()
                .unwrap()
                .starts_with("le rappel s'effondre")
        );
    }

    #[test]
    fn figures_are_normalised_and_looked_up_in_the_sources() {
        let values =
            |text: &str| -> Vec<String> { figures(text).into_iter().map(|f| f.value).collect() };
        assert_eq!(
            values("16 000 jetons, 32,000 tokens, 3,5 €, 0.125, 32k, 1.500, 50 %, 2024"),
            vec![
                "16000", "32000", "3.5", "0.125", "32000", "1500", "50", "2024"
            ]
        );
        // Collé à des lettres, renvoi, numéro de liste : pas des nombres.
        assert_eq!(
            values("GPT-4, A100, [12], [^3]\n1. Titre\n12) Suite"),
            Vec::<String>::new()
        );
        assert_eq!(values("entre -5 et 20 °C"), vec!["5", "20"]);
        // Plage à trait d'union : les deux bornes sont lues ; « GPT-4 »
        // reste écarté.
        assert_eq!(
            values("2019-2024, 10-15 %, GPT-4"),
            vec!["2019", "2024", "10", "15"]
        );
        let ranged = Corpus::new(&[source(1, "a", None, "Entre 10-15 % en 2019-2024.")], "");
        let (none, stats) = figure_checks("Jusqu'à 15 % en 2024, voire 10-95 %.", &ranged);
        assert_eq!((stats.checked, stats.missing), (4, 1));
        assert_eq!(none[0].evidence, "95 %");
        let text = "## 1. Contexte\n\nLa longueur utile est de 16 000 jetons (50 %), soit 32 000 \
                    au plus, pour 3,5 € [2]. En 2019, 73 % des essais échouaient ; 7 fois sur \
                    10. Le texte fait 1 500 mots.";
        let (checks, stats) = figure_checks(text, &corpus());
        let missing: Vec<&str> = checks.iter().map(|c| c.evidence.as_str()).collect();
        assert_eq!(missing, vec!["2019", "73 %", "10"]);
        assert_eq!((stats.checked, stats.missing), (8, 3));
        assert!(
            checks
                .iter()
                .all(|c| !c.blocking && c.criterion == "figure")
        );
    }

    #[test]
    fn unknown_references_and_texts_without_any_are_blocking() {
        let text = "Un fait [1]. Un autre [2, 7] et [3-4]. Un [lien](https://x) et [1](https://y), \
                    une case [ ] et une note[^5].";
        assert_eq!(cited(text), BTreeSet::from([1, 2, 3, 4, 7]));
        let checks = citation_checks(text, &[1, 2, 3], true);
        let places: Vec<&str> = checks.iter().filter_map(|c| c.where_.as_deref()).collect();
        assert_eq!(places, vec!["[4]", "[7]"]);
        assert!(
            checks
                .iter()
                .all(|c| c.criterion == "citation" && c.blocking)
        );
        let none = citation_checks("Aucun renvoi ici.", &[1], true);
        assert_eq!(none.len(), 1);
        assert_eq!(none[0].criterion, "uncited");
        assert!(citation_checks("Aucun renvoi ici.", &[1], false).is_empty());
        assert!(citation_checks("Un fait [1].", &[1], true).is_empty());
        // « [3]: » dans une phrase est un renvoi ; en tête de ligne, une
        // définition de lien Markdown.
        assert_eq!(
            cited("Selon [3]: le rappel chute.\n\n[4]: https://exemple.org\n  [5]: x"),
            BTreeSet::from([3])
        );
    }

    /// Du code et un intervalle ne sont pas des renvois : ni comptés, ni
    /// bloquants, ni « réparés », ni en bibliographie.
    #[test]
    fn brackets_in_code_and_intervals_are_not_references() {
        let text = "`a[0]` et ``b[7] ` c[8]`` puis\n```\nm[1][2]\n```\n~~~\nn[9]\n~~~\nfait \
                    [3], valeurs dans [0, 1] et indice [0].";
        assert_eq!(cited(text), BTreeSet::from([3]));
        assert!(citation_checks(text, &[3], true).is_empty());
        // Seul du code porte des crochets : le texte ne cite rien.
        let only_code = "Voir `matrix[1][2]`.";
        assert_eq!(
            citation_checks(only_code, &[1, 2], true)[0].criterion,
            "uncited"
        );
        let (fixed, flags) = repair(text, &corpus(), Some(&[3]));
        assert_eq!(fixed, text);
        assert!(flags.is_empty());
        // Un bloc jamais fermé va jusqu'à la fin ; un accent grave seul
        // n'ouvre rien.
        assert_eq!(cited("Un ` seul [2].\n```\nx[4]"), BTreeSet::from([2]));
        let sources = [source(1, "A", None, ""), source(2, "B", None, "")];
        assert_eq!(
            bibliography("Un fait [2] et `t[1]`.", &sources, "fr").unwrap(),
            "## Sources\n\n- [2] B"
        );
    }

    /// Le titre d'une source cité entre guillemets n'est pas une fausse
    /// citation (il n'est dans le texte d'aucune source).
    #[test]
    fn the_title_of_a_source_may_be_quoted() {
        let corpus = Corpus::new(
            &[source(
                1,
                "Les limites réelles de la fenêtre de contexte des modèles",
                Some("https://exemple.org/a"),
                "Un texte qui ne répète pas son titre.",
            )],
            "",
        );
        let text = "Selon l'article « Les limites réelles de la fenêtre de contexte des modèles » \
                    [1], le rappel chute.";
        let (checks, stats) = quote_checks(text, &corpus);
        assert!(checks.is_empty(), "{checks:?}");
        assert_eq!((stats.checked, stats.found), (1, 1));
        // Pas compté comme une citation de la source.
        assert!(stats.sources.is_empty());
        assert_eq!(repair(text, &corpus, Some(&[1])).0, text);
    }

    #[test]
    fn what_is_left_is_repaired_by_program() {
        let text = "Il écrit « la longueur utile n'atteint que 50 % de la fenêtre annoncée » [1] \
                    et « le rappel s'effondre toujours avant dix mille jetons » [7]. Voir aussi \
                    [2, 9].";
        let (fixed, flags) = repair(text, &corpus(), Some(&[1, 2]));
        assert_eq!(
            fixed,
            "Il écrit « la longueur utile n'atteint que 50 % de la fenêtre annoncée » [1] et le \
             rappel s'effondre toujours avant dix mille jetons. Voir aussi [2]."
        );
        let codes: Vec<&str> = flags.iter().map(|c| c.criterion.as_str()).collect();
        assert_eq!(
            codes,
            vec!["quoteRemoved", "citationRemoved", "citationRemoved"]
        );
        assert!(flags.iter().all(|c| !c.blocking));
        // Réparé : plus rien de bloquant.
        assert!(quote_checks(&fixed, &corpus()).0.is_empty());
        assert!(citation_checks(&fixed, &[1, 2], true).is_empty());
        // Sans `known`, les renvois ne sont pas touchés.
        let (kept, _) = repair("Un fait [7].", &corpus(), None);
        assert_eq!(kept, "Un fait [7].");
    }

    #[test]
    fn the_bibliography_lists_only_the_cited_sources() {
        let sources = [
            source(1, "doc.md", None, ""),
            source(2, "Page A", Some("https://exemple.org/a"), ""),
            source(3, "Page B", Some("https://exemple.org/b"), ""),
        ];
        let text = "# Titre\n\nUn fait [3]. Un autre [1].";
        assert_eq!(
            bibliography(text, &sources, "fr").unwrap(),
            "## Sources\n\n- [1] doc.md\n- [3] Page B — https://exemple.org/b"
        );
        assert!(
            bibliography(text, &sources, "es")
                .unwrap()
                .starts_with("## Fuentes")
        );
        assert!(bibliography("# Titre\n\nRien.", &sources, "fr").is_none());
        // Une liste écrite par le modèle est retirée (remplacée).
        let own = "# Titre\n\nUn fait [3].\n\n## Références\n\n- [3] inventé";
        assert_eq!(without_own_list(own), "# Titre\n\nUn fait [3].");
        let kept = "# Titre\n\n## Sources d'énergie\n\nTexte.";
        assert_eq!(without_own_list(kept), kept);
    }
}
