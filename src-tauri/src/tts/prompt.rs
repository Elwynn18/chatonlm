// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: Kyutai
// SPDX-FileCopyrightText: 2026 Elwynn18 and ChatonLM contributors
//
// Translated to Rust from pocket-tts 4.0.2
// (https://github.com/kyutai-labs/pocket-tts), file
// pocket_tts/models/text_chunking.py, the per-language settings of
// pocket_tts/config/{french,spanish,english}.yaml, and the text given to a
// chunk that continues the previous one (TTSModel.generate_audio_stream,
// teacher_force_previous_chunk, in pocket_tts/models/tts_model.py).
// Modified for ChatonLM: an empty text gives no chunk instead of an error;
// special tokens are never matched in the text (see tokenizer.rs); no
// warning for a chunk longer than the limit; a segment without punctuation
// of more than twice the limit is cut between words (bounded memory).

//! Préparation du texte pour Pocket TTS, portée de pocket-tts 4.0.2
//! (`models/text_chunking.py` : `prepare_text_prompt`,
//! `split_into_best_sentences` ; MIT, Kyutai) : remplacements de caractères
//! de la langue, `;` -> `,`, majuscule initiale (après les guillemets et
//! parenthèses ouvrants), ponctuation finale, puis découpage en morceaux
//! d'au plus 25 jetons sur les fins de phrase (et sur `,;:` pour une phrase
//! trop longue). Un point ou une virgule à l'intérieur d'un mot ou d'un
//! nombre (« 3,14 », « www.kyutai.org », « 5 p.m. ») ou après un titre
//! (« Dr. ») ne coupe pas ; les fermants restent avec leur phrase ; un
//! segment qui finit sur un nombre décimal reste avec le suivant (un morceau
//! peut alors dépasser la limite).
//!
//! Enchaînement (`teacher_force_previous_chunk` du paquet) : un morceau qui
//! suit un autre est donné au modèle précédé du texte de ce dernier
//! (« précédent + espace + courant », préparé de nouveau) ; le moteur force
//! les trames déjà dites (`engine`). Le délai après la fin et le seuil de la
//! garde se comptent sur le morceau courant seul, le plafond de trames sur
//! le texte double.
//!
//! Le texte reçu est déjà prétraité (crate `speech-text`) : rien d'autre ici.

use super::VoiceLanguage;
use super::tokenizer::Tokenizer;

/// Jetons au plus par morceau (`MAX_TOKEN_PER_CHUNK_TEACHER_FORCED` : les
/// morceaux s'enchaînent ; 50 sans enchaînement dans le paquet).
pub const MAX_TOKENS: usize = 25;
/// Au-delà, un segment sans ponctuation est coupé entre deux mots (écart au
/// paquet, qui le garde entier : 50 est sa limite sans enchaînement).
pub const HARD_MAX_TOKENS: usize = 2 * MAX_TOKENS;
/// Estimation de la longueur maximale d'un morceau (`_estimate_max_gen_len`).
const TOKENS_PER_SECOND: f64 = 3.0;
const SECONDS_PADDING: f64 = 2.0;
/// Trames par seconde (12,5 Hz).
pub const FRAME_RATE: f64 = 12.5;

const TERMINAL: &str = ".!?\u{2026}";
const WEAK: &str = ",;:-\u{2013}\u{2014}";
const CLOSERS: &str = "\"'\u{201d}\u{2019})]\u{bb}";
const OPENERS: &str = "\"'\u{201c}\u{2018}([\u{ab}";
/// Abréviations toujours suivies d'un nom ou d'un exemple (`_TITLES`).
const TITLES: [&str; 9] = [
    "Mr.", "Mrs.", "Ms.", "Dr.", "Prof.", "Rev.", "vs.", "e.g.", "i.e.",
];
/// Un fermant peut tenir en plusieurs jetons d'octets (`_MAX_CLOSER_TOKENS`).
const MAX_CLOSER_TOKENS: usize = 8;

/// Options de la configuration de la langue (`config/<langue>.yaml` de
/// pocket-tts 4.0.2) ; les autres valent leur défaut pour les trois langues
/// (pas d'espaces de remplissage, ponctuation finale, majuscule).
pub struct PromptConfig {
    pub remove_semicolons: bool,
    pub replace_characters: &'static [(char, &'static str)],
}

const FRENCH: [(char, &str); 14] = [
    ('"', ""),
    ('\u{201c}', ""),
    ('\u{201d}', ""),
    ('\u{201e}', ""),
    ('\u{ab}', ""),
    ('\u{bb}', ""),
    ('\u{2019}', "'"),
    ('\u{2018}', "'"),
    (':', ","),
    ('(', ""),
    (')', ""),
    ('[', ""),
    (']', ""),
    ('\u{2013}', ","),
];

const SPANISH: [(char, &str); 15] = [
    ('"', ""),
    ('\u{201c}', ""),
    ('\u{201d}', ""),
    ('\u{201e}', ""),
    ('\u{ab}', ""),
    ('\u{bb}', ""),
    ('\u{2019}', "'"),
    ('\u{2018}', "'"),
    ('(', ""),
    (')', ""),
    ('[', ""),
    (']', ""),
    ('\u{a1}', ""),
    ('\u{bf}', ""),
    ('\u{2013}', ","),
];

const ENGLISH: [(char, &str); 4] = [
    ('\u{2019}', "'"),
    ('\u{2018}', "'"),
    ('\u{201c}', "\""),
    ('\u{201d}', "\""),
];

impl PromptConfig {
    pub fn for_language(language: VoiceLanguage) -> Self {
        match language {
            VoiceLanguage::Fr => Self {
                remove_semicolons: true,
                replace_characters: &FRENCH,
            },
            VoiceLanguage::Es => Self {
                remove_semicolons: false,
                replace_characters: &SPANISH,
            },
            VoiceLanguage::En => Self {
                remove_semicolons: false,
                replace_characters: &ENGLISH,
            },
        }
    }
}

/// Morceau prêt pour la génération.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    /// Texte donné au modèle : celui du morceau, précédé de celui du morceau
    /// précédent s'il s'enchaîne.
    pub text: String,
    pub tokens: Vec<u32>,
    /// Trames générées après la fin détectée (morceau courant seul).
    pub frames_after_eos: usize,
    /// Plafond de trames nouvelles (compté sur `tokens`).
    pub max_frames: usize,
    /// Jetons du morceau courant seul (`tokens.len()` sans enchaînement) :
    /// ce que la garde des arrêts prématurés attend comme durée.
    pub own_tokens: usize,
}

/// Espace au sens de Python (`str.isspace`, `str.split()`).
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_space).filter(|word| !word.is_empty())
}

/// `re.split(r"(?<=\.)(?=[,;:])", text)` : une virgule écrite juste après un
/// point appartient à une abréviation (« 5 p.m., et ») ; chaque côté est
/// nettoyé à part.
fn abbreviation_parts(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    for index in 1..bytes.len() {
        if bytes[index - 1] == b'.' && matches!(bytes[index], b',' | b';' | b':') {
            parts.push(&text[start..index]);
            start = index;
        }
    }
    parts.push(&text[start..]);
    parts
}

/// `prepare_text_prompt` : texte préparé et estimation des trames après la
/// fin (avant le +2 de l'appelant) ; `None` pour un texte vide.
pub fn prepare(text: &str, config: &PromptConfig) -> Option<(String, usize)> {
    let mut text = text.trim_matches(is_space).to_owned();
    if !config.replace_characters.is_empty() {
        let mut tidy = String::with_capacity(text.len());
        for part in abbreviation_parts(&text) {
            let mut translated = String::with_capacity(part.len());
            for c in part.chars() {
                match config
                    .replace_characters
                    .iter()
                    .find(|(from, _)| *from == c)
                {
                    Some((_, to)) => translated.push_str(to),
                    None => translated.push(c),
                }
            }
            tidy.push_str(&drop_marks_after_sentence_end(&translated));
        }
        text = words(&tidy).collect::<Vec<_>>().join(" ");
    }
    if text.is_empty() {
        return None;
    }
    text = text.replace(['\n', '\r'], " ").replace("  ", " ");
    if config.remove_semicolons {
        text = text.replace(';', ",");
    }
    let guess = if words(&text).count() <= 4 { 3 } else { 1 };
    // Majuscule à la première lettre, après les guillemets et parenthèses
    // ouvrants (« "hello," she said » -> « "Hello," she said »).
    let start = text.len() - text.trim_start_matches(|c| OPENERS.contains(c)).len();
    if let Some(first) = text[start..].chars().next() {
        let upper: String = first.to_uppercase().collect();
        text.replace_range(start..start + first.len_utf8(), &upper);
    }
    Some((ensure_terminal_punctuation(&text), guess))
}

/// `re.sub(r"([.!?…])\s*[,;:]", r"\1", text)`.
fn drop_marks_after_sentence_end(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        out.push(c);
        index += 1;
        if TERMINAL.contains(c) {
            let mut next = index;
            while next < chars.len() && is_space(chars[next]) {
                next += 1;
            }
            if next < chars.len() && ",;:".contains(chars[next]) {
                index = next + 1;
            }
        }
    }
    out
}

/// `_ensure_terminal_punctuation` : une marque faible finale (virgule,
/// deux-points, tiret) devient un point, sauf si ce qui la précède finit
/// déjà une phrase (« 5 p.m., »).
fn ensure_terminal_punctuation(text: &str) -> String {
    let core = text.trim_end_matches(|c: char| c == ' ' || CLOSERS.contains(c));
    let closers = text[core.len()..].trim_matches(is_space);
    match core.chars().last() {
        None => text.to_owned(),
        Some(last) if TERMINAL.contains(last) => text.to_owned(),
        Some(last) if WEAK.contains(last) => {
            let stripped = core.trim_end_matches(|c: char| c == ' ' || WEAK.contains(c));
            let ends_sentence = stripped
                .trim_end_matches(|c: char| CLOSERS.contains(c))
                .ends_with(|c: char| TERMINAL.contains(c));
            let period = if ends_sentence { "" } else { "." };
            format!("{stripped}{period}{closers}")
        }
        Some(_) => format!("{text}."),
    }
}

/// `_marker_tokens` : jetons des marques, seules ou soudées à un fermant
/// (les tokenizers anglais ont un jeton « ." »).
fn marker_tokens(tokenizer: &Tokenizer, marks: &[&str]) -> Vec<u32> {
    let mut tokens = Vec::new();
    for mark in marks {
        let closers = std::iter::once(String::new()).chain(CLOSERS.chars().map(String::from));
        for closer in closers {
            let piece = format!("{mark}{closer}");
            for token in tokenizer.encode(&piece) {
                if tokenizer.decode(&[token]) == piece {
                    tokens.push(token);
                }
            }
        }
    }
    tokens
}

/// `_is_inner_punctuation` : la marque juste avant `index` ne finit ni une
/// phrase ni une proposition : elle est suivie sans espace d'une lettre ou
/// d'un chiffre (« 3.14 », « 3,14 », « www.kyutai.org »), ou elle finit un
/// titre qui précède un nom (« Dr. Miller »). Seuls les jetons voisins sont
/// décodés.
fn is_inner_punctuation(tokens: &[u32], index: usize, tokenizer: &Tokenizer) -> bool {
    let after = tokenizer.decode(&tokens[index - 1..=index]);
    if after.chars().nth(1).is_some_and(char::is_alphanumeric) {
        return true;
    }
    let window_start = index.saturating_sub(6);
    let window = tokenizer.decode(&tokens[window_start..index]);
    let words: Vec<&str> = words(&window).collect();
    // Le premier mot de la fenêtre peut être coupé, sauf au début du texte.
    words.last().is_some_and(|word| TITLES.contains(word)) && (words.len() > 1 || window_start == 0)
}

/// `_skip_closers` : début réel du segment qui commencerait à `index`, après
/// les fermants collés à la marque (« “Stop.” », « (quietly.) »), qui restent
/// avec leur phrase. `None` si `,`, `;` ou `:` suit sans espace (« 5 p.m.,
/// and ») : la phrase continue. Un fermant fait de jetons d'octets se décode
/// en U+FFFD tant qu'il est incomplet : le début n'avance qu'après un
/// fermant entier.
fn skip_closers(tokens: &[u32], index: usize, tokenizer: &Tokenizer) -> Option<usize> {
    let punctuation = tokenizer.decode(&tokens[index - 1..index]).chars().count();
    let mut start = index;
    let stop = tokens.len().min(index + MAX_CLOSER_TOKENS);
    for end in index + 1..=stop {
        let window = tokenizer.decode(&tokens[index - 1..end]);
        let after: String = window.chars().skip(punctuation).collect();
        if after
            .trim_start_matches(|c| CLOSERS.contains(c))
            .starts_with([',', ';', ':'])
        {
            return None;
        }
        if after.is_empty()
            || after
                .chars()
                .any(|c| c != '\u{fffd}' && !CLOSERS.contains(c))
        {
            break;
        }
        if !after.contains('\u{fffd}') {
            start = end;
        }
    }
    Some(start)
}

/// `_find_boundary_indices` : début de chaque segment (après une suite de
/// jetons de coupe), puis la longueur.
fn boundaries(tokens: &[u32], marks: &[u32], tokenizer: &Tokenizer) -> Vec<usize> {
    let mut indices = vec![0];
    let mut after_mark = false;
    for (index, token) in tokens.iter().enumerate() {
        if marks.contains(token) {
            after_mark = true;
            continue;
        }
        if after_mark {
            after_mark = false;
            if is_inner_punctuation(tokens, index, tokenizer) {
                continue;
            }
            if let Some(start) = skip_closers(tokens, index, tokenizer)
                && start < tokens.len()
            {
                indices.push(start);
            }
        }
    }
    indices.push(tokens.len());
    indices
}

/// `_segments_from_boundaries` : (nombre de jetons, texte décodé).
fn segments(tokens: &[u32], indices: &[usize], tokenizer: &Tokenizer) -> Vec<(usize, String)> {
    indices
        .windows(2)
        .map(|pair| {
            (
                pair[1] - pair[0],
                tokenizer.decode(&tokens[pair[0]..pair[1]]),
            )
        })
        .collect()
}

/// Caractère de mot au sens de `\w` de Python.
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `_ENDS_WITH_DECIMAL_NUMBER` (`\d[.,]\d+\W*$`) : le segment finit sur un
/// nombre décimal (« … de 822,95 €, »).
fn ends_with_decimal_number(text: &str) -> bool {
    let chars: Vec<char> = text
        .trim_end_matches(|c| !is_word(c))
        .chars()
        .rev()
        .collect();
    let decimals = chars.iter().take_while(|c| c.is_numeric()).count();
    decimals >= 1
        && chars.get(decimals).is_some_and(|c| matches!(c, '.' | ','))
        && chars.get(decimals + 1).is_some_and(|c| c.is_numeric())
}

/// Coupe `sentence` (`count` jetons, sans ponctuation où couper) en parts
/// à peu près égales d'au plus `limit` jetons, entre deux mots ; un mot plus
/// long que la limite à lui seul est coupé tous les `limit` caractères.
fn cut_between_words(
    tokenizer: &Tokenizer,
    sentence: &str,
    count: usize,
    limit: usize,
) -> Vec<(usize, String)> {
    let target = count.div_ceil(count.div_ceil(limit));
    let size = |text: &str| tokenizer.encode(text).len();
    let mut parts: Vec<(usize, String)> = Vec::new();
    let mut current = String::new();
    let close = |current: &mut String, parts: &mut Vec<(usize, String)>| {
        if !current.is_empty() {
            parts.push((size(current), std::mem::take(current)));
        }
    };
    for word in words(sentence) {
        if size(word) > limit {
            close(&mut current, &mut parts);
            let chars: Vec<char> = word.chars().collect();
            for piece in chars.chunks(limit) {
                let piece: String = piece.iter().collect();
                parts.push((size(&piece), piece));
            }
            continue;
        }
        if current.is_empty() {
            current.push_str(word);
            continue;
        }
        let candidate = format!("{current} {word}");
        if size(&candidate) > target {
            close(&mut current, &mut parts);
            current.push_str(word);
        } else {
            current = candidate;
        }
    }
    close(&mut current, &mut parts);
    parts
}

/// `split_into_best_sentences` : morceaux d'au plus `max_tokens` jetons
/// (sauf phrase sans virgule, jusqu'à `HARD_MAX_TOKENS`, ou segments
/// recollés autour d'un nombre décimal).
pub fn split(
    tokenizer: &Tokenizer,
    text: &str,
    max_tokens: usize,
    config: &PromptConfig,
) -> Vec<String> {
    let Some((text, _)) = prepare(text, config) else {
        return Vec::new();
    };
    let tokens = tokenizer.encode(text.trim_matches(is_space));
    let end_marks = marker_tokens(tokenizer, &[".", "!", "...", "?"]);
    let indices = boundaries(&tokens, &end_marks, tokenizer);
    let sentences = segments(&tokens, &indices, tokenizer);

    // Phrase trop longue : coupée sur les virgules, points-virgules et
    // deux-points.
    let fallback = marker_tokens(tokenizer, &[",", ";", ":"]);
    let mut refined = Vec::new();
    for (count, sentence) in sentences {
        if count <= max_tokens {
            refined.push((count, sentence));
            continue;
        }
        let sub_tokens = tokenizer.encode(sentence.trim_matches(is_space));
        let sub_indices = boundaries(&sub_tokens, &fallback, tokenizer);
        let parts = segments(&sub_tokens, &sub_indices, tokenizer);
        if parts.len() > 1 {
            refined.extend(parts);
        } else {
            refined.push((count, sentence));
        }
    }
    // Écart au paquet : un segment sans ponctuation resté au-delà du double
    // de la limite (longue énumération, adresse) est coupé entre deux mots,
    // pour borner le texte donné au modèle et la mémoire d'un morceau.
    let hard = HARD_MAX_TOKENS;
    let refined: Vec<(usize, String)> = refined
        .into_iter()
        .flat_map(|(count, sentence)| {
            if count <= hard {
                vec![(count, sentence)]
            } else {
                cut_between_words(tokenizer, &sentence, count, hard)
            }
        })
        .collect();

    // Jamais de morceau fini sur un nombre décimal (« … 822,95 €, » lu comme
    // une fin de phrase au point des décimales) : ce segment reste avec le
    // suivant.
    let mut glued: Vec<(usize, String)> = Vec::new();
    for (count, sentence) in refined {
        match glued.last_mut() {
            Some((previous_count, previous)) if ends_with_decimal_number(previous) => {
                *previous_count += count;
                previous.truncate(previous.trim_end_matches(is_space).len());
                previous.push(' ');
                previous.push_str(sentence.trim_matches(is_space));
            }
            _ => glued.push((count, sentence)),
        }
    }

    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_count = 0;
    for (count, sentence) in glued {
        if current.is_empty() {
            current = sentence;
            current_count = count;
        } else if current_count + count > max_tokens {
            chunks.push(current.trim_matches(is_space).to_owned());
            current = sentence;
            current_count = count;
        } else {
            current.push(' ');
            current.push_str(&sentence);
            current_count += count;
        }
    }
    if !current.is_empty() {
        chunks.push(current.trim_matches(is_space).to_owned());
    }
    chunks
}

/// Plafond de trames d'un morceau de `tokens` jetons.
pub fn max_frames(tokens: usize) -> usize {
    ((tokens as f64 / TOKENS_PER_SECOND + SECONDS_PADDING) * FRAME_RATE).ceil() as usize
}

/// Morceau à générer pour `current` (rendu par [`split`]), comme
/// `generate_audio_stream` : préparé de nouveau, puis découpé en jetons.
/// `previous` : texte du morceau précédent (rendu par `split` lui aussi)
/// quand celui-ci s'enchaîne ; le modèle reçoit alors « précédent + espace +
/// courant », le délai après la fin restant celui du morceau courant seul.
/// `None` : rien à dire.
pub fn chunk(
    tokenizer: &Tokenizer,
    current: &str,
    previous: Option<&str>,
    config: &PromptConfig,
) -> Option<Chunk> {
    let (own, guess) = prepare(current, config)?;
    let own_tokens = tokenizer.encode(&own);
    let own_count = own_tokens.len();
    let (text, tokens) = match previous {
        Some(previous) => {
            let (text, _) = prepare(&format!("{previous} {current}"), config)?;
            let tokens = tokenizer.encode(&text);
            (text, tokens)
        }
        None => (own, own_tokens),
    };
    Some(Chunk {
        frames_after_eos: guess + 2,
        max_frames: max_frames(tokens.len()),
        own_tokens: own_count,
        tokens,
        text,
    })
}

/// Morceaux de `text` à `max_tokens` jetons, chacun enchaîné au précédent
/// si `chained` (essais : le moteur les prépare un à un, voir [`chunk`]).
#[cfg(test)]
pub fn plan(
    tokenizer: &Tokenizer,
    text: &str,
    max_tokens: usize,
    chained: bool,
    config: &PromptConfig,
) -> Vec<Chunk> {
    let pieces = split(tokenizer, text, max_tokens, config);
    let mut previous: Option<&str> = None;
    let mut chunks = Vec::new();
    for piece in &pieces {
        if let Some(chunk) = chunk(tokenizer, piece, previous.filter(|_| chained), config) {
            chunks.push(chunk);
        }
        previous = Some(piece);
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::super::tokenizer::tests::{fixture, from_fixture};
    use super::*;

    fn language(code: &str) -> VoiceLanguage {
        match code {
            "fr" => VoiceLanguage::Fr,
            "en" => VoiceLanguage::En,
            _ => VoiceLanguage::Es,
        }
    }

    #[test]
    fn preparation_matches_the_python_package() {
        for code in ["fr", "en", "es"] {
            let fixture = fixture(code);
            let config = PromptConfig::for_language(language(code));
            for case in fixture["prepare"].as_array().unwrap() {
                let text = case[0].as_str().unwrap();
                let expected = (
                    case[1].as_str().unwrap().to_owned(),
                    case[2].as_u64().unwrap() as usize,
                );
                assert_eq!(prepare(text, &config), Some(expected), "{code}: {text:?}");
            }
        }
    }

    fn expected_chunks(case: &serde_json::Value) -> Vec<Chunk> {
        case.as_array()
            .unwrap()
            .iter()
            .map(|item| {
                let tokens: Vec<u32> = serde_json::from_value(item["tokens"].clone()).unwrap();
                Chunk {
                    text: item["text"].as_str().unwrap().to_owned(),
                    frames_after_eos: item["frames_after_eos"].as_u64().unwrap() as usize,
                    max_frames: item["max_gen_len"].as_u64().unwrap() as usize,
                    own_tokens: item["own_tokens"]
                        .as_u64()
                        .map_or(tokens.len(), |count| count as usize),
                    tokens,
                }
            })
            .collect()
    }

    /// Jetons de coupe du paquet (`_marker_tokens`) : la marque seule ou
    /// soudée à un fermant (« ." » en anglais).
    #[test]
    fn cut_marks_match_the_python_package() {
        for code in ["fr", "en", "es"] {
            let fixture = fixture(code);
            let tokenizer = from_fixture(&fixture);
            let end: Vec<u32> = serde_json::from_value(fixture["eos_tokens"].clone()).unwrap();
            let fallback: Vec<u32> =
                serde_json::from_value(fixture["fallback_tokens"].clone()).unwrap();
            assert_eq!(
                marker_tokens(&tokenizer, &[".", "!", "...", "?"]),
                end,
                "{code}"
            );
            assert_eq!(
                marker_tokens(&tokenizer, &[",", ";", ":"]),
                fallback,
                "{code}"
            );
        }
        // L'anglais a des marques soudées à un guillemet.
        let english: Vec<u32> =
            serde_json::from_value(fixture("en")["eos_tokens"].clone()).unwrap();
        assert!(english.len() > 4, "{english:?}");
    }

    /// Morceaux de 50 jetons (sans enchaînement dans le paquet), de 25, et
    /// de 25 enchaînés (texte double).
    #[test]
    fn chunks_match_the_python_package() {
        for code in ["fr", "en", "es"] {
            let fixture = fixture(code);
            let tokenizer = from_fixture(&fixture);
            let config = PromptConfig::for_language(language(code));
            for (key, max_tokens, chained) in [
                ("chunks", 50, false),
                ("chunks_25", MAX_TOKENS, false),
                ("chained_25", MAX_TOKENS, true),
            ] {
                let mut long = 0;
                for case in fixture[key].as_array().unwrap() {
                    let text = case[0].as_str().unwrap();
                    let expected = expected_chunks(&case[1]);
                    long += usize::from(expected.len() > 1);
                    assert_eq!(
                        plan(&tokenizer, text, max_tokens, chained, &config),
                        expected,
                        "{code} {key}: {text:?}"
                    );
                }
                // Le corpus coupe bien des textes en plusieurs morceaux.
                assert!(long >= 2, "{code} {key}");
            }
        }
    }

    /// Enchaînement : le modèle reçoit « précédent + espace + courant » ; le
    /// délai après la fin et les jetons de la garde restent ceux du morceau
    /// courant, le plafond de trames suit le texte double.
    #[test]
    fn a_chained_chunk_carries_the_previous_text() {
        let tokenizer = from_fixture(&fixture("en"));
        let config = PromptConfig::for_language(VoiceLanguage::En);
        let alone = chunk(&tokenizer, "Yes.", None, &config).unwrap();
        assert_eq!(alone.text, "Yes.");
        assert_eq!(alone.own_tokens, alone.tokens.len());
        assert_eq!(alone.frames_after_eos, 5);
        let previous = "First sentence. Second sentence!";
        let chained = chunk(&tokenizer, "Yes.", Some(previous), &config).unwrap();
        assert_eq!(chained.text, "First sentence. Second sentence! Yes.");
        assert_eq!(chained.tokens, tokenizer.encode(&chained.text));
        assert!(chained.tokens.len() > alone.tokens.len());
        assert_eq!(chained.own_tokens, alone.tokens.len());
        // Un mot : 3 + 2 trames après la fin, même derrière un long texte.
        assert_eq!(chained.frames_after_eos, 5);
        assert_eq!(chained.max_frames, max_frames(chained.tokens.len()));
        assert!(chained.max_frames > alone.max_frames);
        // Rien à dire : pas de morceau, même avec un précédent.
        assert_eq!(chunk(&tokenizer, "  ", Some(previous), &config), None);
    }

    /// Un texte sans ponctuation ne donne jamais un morceau sans borne : au
    /// plus le double de la limite, coupé entre deux mots, sans rien perdre.
    #[test]
    fn a_long_text_without_punctuation_is_cut_between_words() {
        let tokenizer = from_fixture(&fixture("fr"));
        let config = PromptConfig::for_language(VoiceLanguage::Fr);
        let size = |text: &str| tokenizer.encode(text).len();
        let said: Vec<String> = (0..400).map(|index| format!("mot{}", index % 7)).collect();
        let text = said.join(" ");
        let pieces = split(&tokenizer, &text, MAX_TOKENS, &config);
        assert!(pieces.len() > 4, "{}", pieces.len());
        for piece in &pieces {
            assert!(size(piece) <= 2 * MAX_TOKENS + 1, "{piece}");
        }
        // Parts à peu près égales : aucune miette en fin de texte.
        let smallest = pieces.iter().map(|piece| size(piece)).min().unwrap();
        assert!(smallest > MAX_TOKENS, "{smallest}");
        // Les mêmes mots, dans l'ordre (à la majuscule et au point près).
        let heard: Vec<String> = pieces
            .join(" ")
            .to_lowercase()
            .split_whitespace()
            .map(|word| word.trim_end_matches('.').to_owned())
            .collect();
        assert_eq!(heard, said);
        // Un mot sans fin : borné lui aussi.
        let word = "a".repeat(600);
        let pieces = split(&tokenizer, &word, MAX_TOKENS, &config);
        assert!(pieces.len() >= 6, "{}", pieces.len());
        assert!(pieces.iter().all(|piece| size(piece) <= 2 * MAX_TOKENS + 1));
        // Une phrase sans virgule sous le double de la limite reste entière.
        let sentence = (0..12).map(|_| "bonjour").collect::<Vec<_>>().join(" ") + ".";
        let count = size(&sentence);
        assert!(count > MAX_TOKENS && count <= 2 * MAX_TOKENS, "{count}");
        assert_eq!(split(&tokenizer, &sentence, MAX_TOKENS, &config).len(), 1);
    }

    /// Règles du découpeur de la 4.0.2 (rapport 116 § 5).
    #[test]
    fn inner_punctuation_and_closers_do_not_cut() {
        let split_in = |code: &str, text: &str, max_tokens: usize| {
            split(
                &from_fixture(&fixture(code)),
                text,
                max_tokens,
                &PromptConfig::for_language(language(code)),
            )
        };
        // Point dans un nom de site, titre, nombre décimal.
        assert_eq!(
            split_in("fr", "Voir www.kyutai.org pour la suite. Merci.", 50),
            ["Voir www.kyutai.org pour la suite. Merci."]
        );
        assert_eq!(
            split_in("en", "Use e.g. this one. Or that one.", 50),
            ["Use e.g. this one. Or that one."]
        );
        assert_eq!(
            split_in("en", "Meet me at 5 p.m., and bring Dr. Miller. Thanks.", 50),
            ["Meet me at 5 p.m., and bring Dr. Miller. Thanks."]
        );
        // Un titre reste avec le nom qui le suit, même quand la limite
        // force à couper partout où c'est permis.
        assert_eq!(
            split_in("en", "Meet me at 5 p.m., and bring Dr. Miller. Thanks.", 3),
            ["Meet me at 5 p.m.,", "and bring Dr. Miller.", "Thanks."]
        );
        // Un point suivi d'une espace finit bien la phrase.
        assert_eq!(
            split_in("en", "I counted to 3. 14 people were there.", 5),
            ["I counted to 3.", "14 people were there."]
        );
        // Fermants gardés avec leur phrase.
        assert_eq!(
            split_in("en", "She said “Stop.” Then she left.", 8),
            ["She said \"Stop.\"", "Then she left."]
        );
        assert_eq!(
            split_in("en", "He whispered (quietly.) Nobody heard.", 50),
            ["He whispered (quietly.) Nobody heard."]
        );
        // Segment fini sur un nombre décimal : recollé au suivant (chaque
        // morceau est ensuite préparé de nouveau : majuscule, point final).
        assert_eq!(
            split_in(
                "fr",
                "Le prix – élevé – est de 822,95 €, taxes comprises, et il augmente encore cette année.",
                MAX_TOKENS
            ),
            [
                "Le prix , élevé ,",
                "est de 822,95 €, taxes comprises,",
                "et il augmente encore cette année."
            ]
        );
    }

    #[test]
    fn a_segment_ending_on_a_decimal_number_is_recognized() {
        for text in ["de 822,95 €,", "is 3.14.", "a fee of $822.95,", "1,000"] {
            assert!(ends_with_decimal_number(text), "{text}");
        }
        for text in ["I counted to 3.", "in 2026,", "3. 14", "", "..."] {
            assert!(!ends_with_decimal_number(text), "{text}");
        }
    }

    #[test]
    fn terminal_punctuation_and_capital() {
        let config = PromptConfig::for_language(VoiceLanguage::En);
        let prepared = |text| prepare(text, &config).unwrap().0;
        assert_eq!(prepared("hello"), "Hello.");
        assert_eq!(prepared("hello,"), "Hello.");
        assert_eq!(prepared("hello —"), "Hello.");
        assert_eq!(prepared("hello!"), "Hello!");
        // Majuscule après les ouvrants.
        assert_eq!(prepared("\"hello\""), "\"Hello\".");
        assert_eq!(prepared("\"hello,\" she said"), "\"Hello,\" she said.");
        assert_eq!(prepared("(hello) there"), "(Hello) there.");
        assert_eq!(prepared("‘hi’ there"), "'Hi' there.");
        assert_eq!(prepared("(she said it.)"), "(She said it.)");
        assert_eq!(prepared("ßa"), "SSa.");
        // Table anglaise de la 4.0.2 : guillemets et apostrophes droits.
        assert_eq!(prepared("It’s ‘fine’, really."), "It's 'fine', really.");
        // Pas de second point après une marque faible retirée.
        assert_eq!(prepared("He left at 5 p.m.,"), "He left at 5 p.m.");
        assert_eq!(prepared("It ended.” –"), "It ended.\"");
        // Virgule gardée après le point d'une abréviation, retirée après une
        // vraie fin de phrase.
        assert_eq!(
            prepared("Meet at 5 p.m., and not later."),
            "Meet at 5 p.m., and not later."
        );
        assert_eq!(prepared("“Why?”, he asked."), "\"Why?\", he asked.");
        assert_eq!(prepare("   ", &config), None);
        let french = PromptConfig::for_language(VoiceLanguage::Fr);
        let prepared = |text| prepare(text, &french).unwrap().0;
        // Tiret demi-cadratin : une virgule, en français et en espagnol.
        assert_eq!(
            prepared("Il arrive entre 10 h – 12 h."),
            "Il arrive entre 10 h , 12 h."
        );
        assert_eq!(prepared("tiret – final –"), "Tiret , final.");
        assert_eq!(prepared("Oui ?, dit-il"), "Oui ? dit-il.");
        assert_eq!(
            prepared("Rendez-vous à 5 p.m., et pas plus tard."),
            "Rendez-vous à 5 p.m., et pas plus tard."
        );
        let spanish = PromptConfig::for_language(VoiceLanguage::Es);
        assert_eq!(
            prepare("raya – final –", &spanish).unwrap().0,
            "Raya , final."
        );
        // Seulement des caractères retirés : rien à lire.
        assert_eq!(prepare("« »", &french), None);
        assert!(split(&from_fixture(&fixture("fr")), "« »", MAX_TOKENS, &french).is_empty());
    }

    #[test]
    fn marks_after_a_sentence_end_are_dropped() {
        assert_eq!(
            drop_marks_after_sentence_end("Oui ?, dit-il"),
            "Oui ? dit-il"
        );
        assert_eq!(drop_marks_after_sentence_end("Non.  ; puis"), "Non. puis");
        assert_eq!(drop_marks_after_sentence_end("?,,"), "?,");
        assert_eq!(drop_marks_after_sentence_end(".?,"), ".?");
    }

    #[test]
    fn the_frame_cap_follows_the_package() {
        assert_eq!(max_frames(0), 25);
        assert_eq!(max_frames(10), 67);
        assert_eq!(max_frames(25), 130);
        assert_eq!(max_frames(50), 234);
    }
}
