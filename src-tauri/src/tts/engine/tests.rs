//! Essais du moteur : boucle avec de fausses sessions (fin, plafond, arrêt,
//! enchaînement des morceaux, fondu d'entrée, garde des arrêts prématurés,
//! état par morceau), bruit ; contrats `tts_contract_*` avec les vrais
//! fichiers (`CHATONLM_VOICE_MODELS_DIR`).

use std::collections::VecDeque;
use std::sync::Mutex;

use super::*;
use crate::tts::tokenizer::tests::{fixture, from_fixture};
use crate::tts::voice::tests::synthetic;

/// Un appel de `FakeFlow::step`.
#[derive(Clone, Debug)]
struct Step {
    /// Essai (un par `condition`).
    attempt: usize,
    /// Numéro global du pas : valeur de son latent, et de son `next_embeds`
    /// à `EMBEDS_BASE` près.
    total: usize,
    rows: usize,
    positions: usize,
    /// Première valeur de chaque ligne d'entrée.
    heads: Vec<f32>,
    noise: f32,
}

#[derive(Default)]
struct FlowLog {
    steps: Vec<Step>,
    attempts: usize,
    /// Jetons reçus par le conditionneur, par essai.
    tokens: Vec<usize>,
}

impl FlowLog {
    fn of(&self, attempt: usize) -> Vec<&Step> {
        self.steps.iter().filter(|s| s.attempt == attempt).collect()
    }
}

/// Lignes du texte et de BOS rendues par le faux conditionneur.
const TEXT_ROW: f32 = 1.0;
const BOS_ROW: f32 = 2.0;
/// `next_embeds` du pas global n : `EMBEDS_BASE + n`.
const EMBEDS_BASE: f32 = 1000.0;

/// FlowLM simulé : la fin arrive au pas choisi pour chaque essai (`None` :
/// jamais) ; le latent porte le numéro global du pas.
struct FakeFlow {
    log: Arc<Mutex<FlowLog>>,
    eos_at: VecDeque<Option<usize>>,
    current: Option<usize>,
    step: usize,
    total: usize,
    /// Durée d'un pas.
    delay: Duration,
    /// Cache de la voix, attendu en tête de chaque cache reçu.
    voice: Vec<f32>,
    /// Pas (numéro global) qui échoue, une fois.
    fail_at: Option<usize>,
}

impl FakeFlow {
    fn new(eos_at: &[Option<usize>]) -> (Self, Arc<Mutex<FlowLog>>) {
        let log = Arc::new(Mutex::new(FlowLog::default()));
        (
            Self {
                log: log.clone(),
                eos_at: eos_at.iter().copied().collect(),
                current: None,
                step: 0,
                total: 0,
                delay: Duration::ZERO,
                voice: Vec::new(),
                fail_at: None,
            },
            log,
        )
    }
}

impl FlowModel for FakeFlow {
    fn condition(&mut self, tokens: &[i64]) -> Result<(Vec<f32>, Vec<f32>), String> {
        let mut log = self.log.lock().unwrap();
        log.attempts += 1;
        log.tokens.push(tokens.len());
        self.current = self.eos_at.pop_front().unwrap_or(Some(10));
        self.step = 0;
        Ok((vec![TEXT_ROW; tokens.len() * EMBED], vec![BOS_ROW; EMBED]))
    }

    fn step(
        &mut self,
        inputs: &[f32],
        rows: usize,
        past: &[f32],
        positions: usize,
        noise: &[f32; LATENT],
    ) -> Result<StepOutput, String> {
        assert_eq!(inputs.len(), rows * EMBED);
        assert_eq!(past.len(), positions * KV_ROW);
        // Le cache repart de la voix à chaque morceau, puis grandit des
        // sorties des pas de cet essai (valeur = numéro du pas).
        assert_eq!(&past[..self.voice.len()], &self.voice[..]);
        if self.step > 0 {
            let last = &past[past.len() - KV_ROW..];
            assert!(last.iter().all(|v| *v == (self.step - 1) as f32));
        }
        std::thread::sleep(self.delay);
        if self.fail_at == Some(self.total) {
            self.fail_at = None;
            self.total += 1;
            return Err("flow broke".into());
        }
        let mut log = self.log.lock().unwrap();
        let attempt = log.attempts;
        log.steps.push(Step {
            attempt,
            total: self.total,
            rows,
            positions,
            heads: inputs.chunks(EMBED).map(|row| row[0]).collect(),
            noise: noise[0],
        });
        let eos = self.current.is_some_and(|at| self.step >= at);
        let output = StepOutput {
            mimi_latent: [self.total as f32; LATENT],
            eos_logit: if eos { 0.0 } else { -10.0 },
            next_embeds: vec![EMBEDS_BASE + self.total as f32; EMBED],
            new_kv: vec![self.step as f32; rows * KV_ROW],
        };
        self.step += 1;
        self.total += 1;
        Ok(output)
    }
}

/// Un appel du faux Mimi : offset reçu, première valeur de chaque latent.
#[derive(Clone, Debug, PartialEq)]
struct MimiCall {
    offset: i64,
    values: Vec<f32>,
}

/// Mimi simulé : 1920 échantillons valant le numéro du latent ; note
/// l'offset et les latents de chaque lot.
struct FakeMimi {
    calls: Arc<Mutex<Vec<MimiCall>>>,
    fail: bool,
    /// Panne déclenchée par l'essai en cours de route.
    broken: Arc<AtomicBool>,
}

impl MimiModel for FakeMimi {
    fn decode(&mut self, latents: &[f32], state: &mut MimiState) -> Result<Vec<f32>, String> {
        if self.fail || self.broken.load(Ordering::Acquire) {
            return Err("mimi broke".into());
        }
        let frames = latents.len() / LATENT;
        self.calls.lock().unwrap().push(MimiCall {
            offset: state.offset,
            values: latents.chunks(LATENT).map(|latent| latent[0]).collect(),
        });
        state.offset += MIMI_STEPS_PER_FRAME * frames as i64;
        Ok(latents
            .chunks(LATENT)
            .flat_map(|latent| std::iter::repeat_n(latent[0], SAMPLES_PER_FRAME))
            .collect())
    }
}

struct Counter(f32);

impl Noise for Counter {
    fn sample(&mut self, out: &mut [f32; LATENT]) {
        self.0 += 1.0;
        out.fill(self.0);
    }
}

const VOICE_POSITIONS: usize = 3;

struct Rig {
    synthesizer: Synthesizer,
    flow: Arc<Mutex<FlowLog>>,
    mimi: Arc<Mutex<Vec<MimiCall>>>,
    mimi_broken: Arc<AtomicBool>,
}

fn rig(eos_at: &[Option<usize>], mimi_fails: bool) -> Rig {
    rig_with(eos_at, mimi_fails, Duration::ZERO)
}

fn rig_with(eos_at: &[Option<usize>], mimi_fails: bool, delay: Duration) -> Rig {
    let tokenizer = from_fixture(&fixture("en"));
    let voice = Voice::parse(&synthetic(4, VOICE_POSITIONS, 0)).unwrap();
    let (mut flow, log) = FakeFlow::new(eos_at);
    flow.delay = delay;
    flow.voice = voice.kv.clone();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mimi_broken = Arc::new(AtomicBool::new(false));
    let mimi = FakeMimi {
        calls: calls.clone(),
        fail: mimi_fails,
        broken: mimi_broken.clone(),
    };
    let synthesizer = Synthesizer::from_parts(
        VoiceLanguage::En,
        tokenizer,
        voice,
        Box::new(flow),
        Box::new(mimi),
        Box::new(Counter(0.0)),
    )
    .unwrap();
    Rig {
        synthesizer,
        flow: log,
        mimi: calls,
        mimi_broken,
    }
}

const SHORT: &str = "Hello! How are you?";
const LONG: &str = "First sentence. Second sentence! Third sentence? Fourth sentence. Fifth sentence, a little longer than the others. Sixth. Seventh sentence to end the paragraph, with a few more words.";

/// Morceaux de `text` tels que le moteur les dit : 25 jetons, chacun
/// enchaîné au précédent.
fn chunks_of(text: &str) -> Vec<Chunk> {
    let tokenizer = from_fixture(&fixture("en"));
    prompt::plan(
        &tokenizer,
        text,
        prompt::MAX_TOKENS,
        true,
        &PromptConfig::for_language(VoiceLanguage::En),
    )
}

/// Numéros des latents entendus, une fois par trame (la fin de la trame :
/// le début de la première d'une lecture porte le fondu d'entrée).
fn frames_heard(audio: &[f32]) -> Vec<f32> {
    assert_eq!(audio.len() % SAMPLES_PER_FRAME, 0);
    audio
        .chunks(SAMPLES_PER_FRAME)
        .map(|frame| {
            let value = frame[SAMPLES_PER_FRAME - 1];
            assert!(frame[FADE_SAMPLES..].iter().all(|sample| *sample == value));
            value
        })
        .collect()
}

fn speak(rig: &mut Rig, text: &str) -> Vec<f32> {
    speak_next(rig, text, true)
}

/// `first_sound` faux : suite de la lecture en cours.
fn speak_next(rig: &mut Rig, text: &str, first_sound: bool) -> Vec<f32> {
    let stop = AtomicBool::new(false);
    let mut audio = Vec::new();
    rig.synthesizer
        .speak_with(text, first_sound, &stop, &mut |samples| {
            audio.extend_from_slice(samples)
        })
        .unwrap();
    audio
}

/// Numéros globaux des trames gardées d'un essai fini par la fin détectée
/// (le pas qui constate la fin n'est pas gardé) ou par son plafond.
fn kept(log: &FlowLog, attempt: usize, ended: bool) -> Vec<f32> {
    let steps = log.of(attempt);
    let count = steps.len() - usize::from(ended);
    steps[..count].iter().map(|s| s.total as f32).collect()
}

/// Lignes forcées du premier appel d'un essai : numéros globaux des trames
/// redonnées derrière le texte et BOS.
fn forced(log: &FlowLog, attempt: usize) -> Vec<f32> {
    let first = log.of(attempt)[0];
    let text = log.tokens[attempt - 1];
    assert!(first.heads[..text].iter().all(|v| *v == TEXT_ROW));
    assert_eq!(first.heads[text], BOS_ROW);
    first.heads[text + 1..]
        .iter()
        .map(|v| v - EMBEDS_BASE)
        .collect()
}

#[test]
fn a_chunk_ends_a_few_frames_after_the_end_logit() {
    let chunk = &chunks_of(SHORT)[0];
    assert_eq!(chunks_of(SHORT).len(), 1);
    let mut rig = rig(&[Some(12)], false);
    let audio = speak(&mut rig, SHORT);
    // Fin vue au pas 12, puis `frames_after_eos` trames ; le pas qui
    // constate la fin ne produit pas de son.
    let expected = 12 + chunk.frames_after_eos;
    let heard = frames_heard(&audio);
    assert_eq!(heard, (0..expected).map(|i| i as f32).collect::<Vec<_>>());
    assert_eq!(rig.flow.lock().unwrap().steps.len(), expected + 1);
}

#[test]
fn the_end_is_ignored_before_the_sixth_frame() {
    let chunk = &chunks_of(SHORT)[0];
    let mut rig = rig(&[Some(0)], false);
    let audio = speak(&mut rig, SHORT);
    assert_eq!(
        frames_heard(&audio).len(),
        MIN_FRAMES_BEFORE_EOS + chunk.frames_after_eos
    );
}

/// Morceau enchaîné : la fin se compte sur ses trames nouvelles (pas avant
/// la sixième), et son plafond est celui du texte double.
#[test]
fn a_chained_chunk_counts_its_own_frames() {
    let chunks = chunks_of(LONG);
    assert_eq!(chunks.len(), 3, "{chunks:?}");
    // Deuxième morceau : fin annoncée dès le premier pas, aux deux essais
    // (trop court pour la garde : refait une fois) ; troisième : jamais.
    let mut rig = rig(&[Some(40), Some(0), Some(0), None], false);
    speak(&mut rig, LONG);
    let log = rig.flow.lock().unwrap();
    assert_eq!(log.attempts, 4);
    // Fin ignorée avant le sixième pas nouveau, quel que soit le nombre de
    // trames forcées.
    assert!(forced(&log, 2).len() > 40);
    for attempt in [2, 3] {
        assert_eq!(
            log.of(attempt).len(),
            MIN_FRAMES_BEFORE_EOS + chunks[1].frames_after_eos + 1
        );
    }
    // Sans fin : le plafond, compté sur le texte double.
    assert_eq!(log.of(4).len(), chunks[2].max_frames);
    assert_eq!(
        chunks[2].max_frames,
        prompt::max_frames(chunks[2].tokens.len())
    );
    assert!(chunks[2].max_frames > prompt::max_frames(chunks[2].own_tokens));
}

#[test]
fn a_chunk_without_end_stops_at_its_cap() {
    let chunk = &chunks_of(SHORT)[0];
    let mut rig = rig(&[None], false);
    let audio = speak(&mut rig, SHORT);
    assert_eq!(frames_heard(&audio).len(), chunk.max_frames);
    assert_eq!(rig.flow.lock().unwrap().steps.len(), chunk.max_frames);
}

/// Premier pas : texte puis BOS, depuis l'état de la voix ; ensuite un
/// latent à la fois, le cache grandissant d'autant ; bruit neuf à chaque
/// pas. Un morceau qui en suit un autre reçoit en plus, au premier pas, les
/// `next_embeds` de toutes les trames gardées du précédent, dans l'ordre,
/// derrière le texte double et BOS.
#[test]
fn each_chunk_continues_the_previous_one() {
    let chunks = chunks_of(LONG);
    assert!(chunks.len() >= 3, "{chunks:?}");
    let mut rig = rig(&[Some(30), Some(30), Some(30), Some(30), Some(30)], false);
    let audio = speak(&mut rig, LONG);
    let log = rig.flow.lock().unwrap();
    assert_eq!(log.attempts, chunks.len());
    for (index, chunk) in chunks.iter().enumerate() {
        let steps = log.of(index + 1);
        // Texte donné au conditionneur : celui du plan (double dès le
        // deuxième morceau).
        assert_eq!(log.tokens[index], chunk.tokens.len());
        let previous = if index == 0 {
            Vec::new()
        } else {
            kept(&log, index, true)
        };
        assert_eq!(forced(&log, index + 1), previous, "chunk {index}");
        assert_eq!(steps[0].rows, chunk.tokens.len() + 1 + previous.len());
        assert_eq!(steps[0].positions, VOICE_POSITIONS);
        for pair in steps.windows(2) {
            assert_eq!(pair[1].rows, 1);
            assert_eq!(pair[1].positions, pair[0].positions + pair[0].rows);
            assert_eq!(pair[1].heads, [EMBEDS_BASE + pair[0].total as f32]);
            assert_ne!(pair[1].noise, pair[0].noise);
        }
    }
    // Chaque trame gardée s'entend une fois, dans l'ordre ; rien des trames
    // forcées ni du réchauffement.
    let spoken: Vec<f32> = (1..=chunks.len())
        .flat_map(|attempt| kept(&log, attempt, true))
        .collect();
    assert_eq!(frames_heard(&audio), spoken);
}

/// Mimi repart de zéro à chaque essai ; un morceau enchaîné décode
/// d'abord, en un appel, les 12 dernières trames du précédent (toutes s'il
/// en a moins ; son jeté), et son offset avance d'autant.
#[test]
fn mimi_warms_up_on_the_last_frames_of_the_previous_chunk() {
    let chunks = chunks_of(LONG);
    assert_eq!(chunks.len(), 3, "{chunks:?}");
    // Deuxième morceau court aux deux essais (9 trames, le second est
    // retenu) : le troisième se réchauffe sur ces 9 trames seulement.
    let short = MIN_FRAMES_BEFORE_EOS + chunks[1].frames_after_eos;
    assert!(short < WARMUP_FRAMES);
    let mut rig = rig(&[Some(30), Some(6), Some(6), Some(30)], false);
    let audio = speak(&mut rig, LONG);
    let log = rig.flow.lock().unwrap();
    assert_eq!(log.attempts, 4);
    let calls = rig.mimi.lock().unwrap();
    let starts: Vec<usize> = (0..calls.len()).filter(|i| calls[*i].offset == 0).collect();
    assert_eq!(starts.len(), 4, "{calls:?}");
    // Essai sur lequel chaque essai s'enchaîne.
    let follows = [None, Some(1), Some(1), Some(3)];
    for (index, &start) in starts.iter().enumerate() {
        let attempt = index + 1;
        let own = kept(&log, attempt, true);
        let end = starts.get(index + 1).copied().unwrap_or(calls.len());
        let mut decoded = Vec::new();
        let mut offset = 0;
        for call in &calls[start..end] {
            assert_eq!(call.offset, offset, "attempt {attempt}");
            offset += MIMI_STEPS_PER_FRAME * call.values.len() as i64;
            decoded.push(call.values.clone());
        }
        let Some(previous) = follows[index] else {
            // Rien avant le premier morceau.
            assert_eq!(decoded.concat(), own);
            continue;
        };
        let previous = kept(&log, previous, true);
        let warmup = &previous[previous.len().saturating_sub(WARMUP_FRAMES)..];
        assert_eq!(warmup.len(), WARMUP_FRAMES.min(previous.len()));
        // Le réchauffement, seul dans son appel, puis les trames nouvelles.
        assert_eq!(decoded[0], warmup, "attempt {attempt}");
        assert_eq!(decoded[1..].concat(), own, "attempt {attempt}");
    }
    assert_eq!(kept(&log, 3, true).len(), short);
    // Le son du réchauffement ne s'entend pas : chaque trame une fois.
    let spoken: Vec<f32> = [1, 3, 4]
        .into_iter()
        .flat_map(|attempt| kept(&log, attempt, true))
        .collect();
    assert_eq!(frames_heard(&audio), spoken);
}

/// Fondu d'entrée de 5 ms au début d'une lecture, et là seulement : un
/// morceau enchaîné continue le son du précédent tel quel.
#[test]
fn only_the_start_of_a_reading_fades_in() {
    let chunks = chunks_of(LONG);
    let mut rig = rig(&[Some(30); 4], false);
    speak(&mut rig, SHORT);
    let audio = speak(&mut rig, LONG);
    let log = rig.flow.lock().unwrap();
    // Première trame de la deuxième lecture (latent non nul).
    let value = kept(&log, 2, true)[0];
    assert!(value > 0.0);
    assert_eq!(audio[0], 0.0);
    for (index, sample) in audio[..FADE_SAMPLES].iter().enumerate() {
        assert_eq!(*sample, value * (index as f32 / 119.0), "sample {index}");
    }
    assert_eq!(audio[FADE_SAMPLES - 1], value);
    assert!(
        audio[FADE_SAMPLES..SAMPLES_PER_FRAME]
            .iter()
            .all(|s| *s == value)
    );
    // Morceaux suivants : première trame entière, sans rampe.
    let mut start = 0;
    for attempt in 2..=chunks.len() {
        start += kept(&log, attempt, true).len() * SAMPLES_PER_FRAME;
        let first = kept(&log, attempt + 1, true)[0];
        assert!(
            audio[start..start + SAMPLES_PER_FRAME]
                .iter()
                .all(|sample| *sample == first),
            "chunk of attempt {}",
            attempt + 1
        );
    }
}

/// Le service donne les phrases une à une : la suite d'une lecture
/// s'enchaîne sur le dernier morceau de l'appel précédent ; une nouvelle
/// lecture repart de la voix seule.
#[test]
fn the_next_call_of_a_reading_continues_the_previous_call() {
    let tokenizer = from_fixture(&fixture("en"));
    let config = PromptConfig::for_language(VoiceLanguage::En);
    let mut rig = rig(&[Some(20); 4], false);
    let first = speak(&mut rig, SHORT);
    let second = speak_next(&mut rig, "Yes.", false);
    let third = speak(&mut rig, "Yes.");
    let log = rig.flow.lock().unwrap();
    assert_eq!(log.attempts, 3);
    // Suite : texte double, trames de l'appel précédent forcées, pas de
    // fondu ; seules les trames nouvelles s'entendent.
    let previous = prompt::split(&tokenizer, SHORT, prompt::MAX_TOKENS, &config);
    let chained = prompt::chunk(&tokenizer, "Yes.", Some(&previous[0]), &config).unwrap();
    assert_eq!(chained.text, "Hello! How are you? Yes.");
    assert_eq!(log.tokens[1], chained.tokens.len());
    assert_eq!(forced(&log, 2), kept(&log, 1, true));
    assert_eq!(frames_heard(&first), kept(&log, 1, true));
    assert_eq!(frames_heard(&second), kept(&log, 2, true));
    assert_eq!(second[0], second[SAMPLES_PER_FRAME - 1]);
    let calls = rig.mimi.lock().unwrap();
    let warmup = &kept(&log, 1, true)[kept(&log, 1, true).len() - WARMUP_FRAMES..];
    assert!(
        calls
            .iter()
            .any(|call| call.offset == 0 && call.values == warmup)
    );
    // Nouvelle lecture : le morceau seul, rien de forcé, fondu d'entrée.
    let alone = prompt::chunk(&tokenizer, "Yes.", None, &config).unwrap();
    assert_eq!(log.tokens[2], alone.tokens.len());
    assert_eq!(forced(&log, 3), Vec::<f32>::new());
    assert_eq!(third[0], 0.0);
    assert!(third[SAMPLES_PER_FRAME - 1] > 0.0);
}

/// Après un arrêt, la suite ne s'enchaîne ni sur le morceau interrompu (son
/// son a été coupé : rien à continuer) ni sur celui d'avant.
#[test]
fn nothing_continues_a_stopped_chunk() {
    let mut rig = rig(&[Some(20), None, Some(20)], false);
    speak(&mut rig, SHORT);
    let stop = AtomicBool::new(false);
    rig.synthesizer
        .speak_with(SHORT, false, &stop, &mut |_| {
            stop.store(true, Ordering::Release)
        })
        .unwrap();
    let audio = speak_next(&mut rig, "Yes.", false);
    let log = rig.flow.lock().unwrap();
    assert_eq!(log.attempts, 3);
    // Le morceau arrêté s'enchaînait bien sur le premier.
    assert_eq!(forced(&log, 2), kept(&log, 1, true));
    assert!(log.of(2).len() < chunks_of(SHORT)[0].max_frames);
    assert_eq!(forced(&log, 3), Vec::<f32>::new());
    // Reparti de la voix seule : fondu d'entrée.
    assert_eq!(audio[0], 0.0);
}

/// Arrêt levé avant même le premier pas d'une suite : rien n'est généré, et
/// l'appel d'après ne s'enchaîne sur rien.
#[test]
fn a_stop_before_a_chained_chunk_drops_what_it_followed() {
    let mut rig = rig(&[Some(20), Some(20)], false);
    speak(&mut rig, SHORT);
    let stop = AtomicBool::new(true);
    let mut heard = 0;
    rig.synthesizer
        .speak_with("Yes.", false, &stop, &mut |samples| heard += samples.len())
        .unwrap();
    assert_eq!(heard, 0);
    assert_eq!(rig.flow.lock().unwrap().attempts, 1);
    let audio = speak_next(&mut rig, "Yes.", false);
    let log = rig.flow.lock().unwrap();
    assert_eq!(log.attempts, 2);
    assert_eq!(forced(&log, 2), Vec::<f32>::new());
    assert_eq!(audio[0], 0.0);
}

/// Un appel sans rien à dire (phrase vide après prétraitement) ne rompt pas
/// l'enchaînement de la lecture.
#[test]
fn an_empty_call_keeps_the_chain() {
    let mut rig = rig(&[Some(20), Some(20)], false);
    speak(&mut rig, SHORT);
    assert!(speak_next(&mut rig, "  ", false).is_empty());
    let audio = speak_next(&mut rig, "Yes.", false);
    let log = rig.flow.lock().unwrap();
    assert_eq!(log.attempts, 2);
    assert_eq!(forced(&log, 2), kept(&log, 1, true));
    assert_eq!(audio[0], audio[SAMPLES_PER_FRAME - 1]);
}

/// Mimi en panne dès le réchauffement d'une suite : erreur, rien d'entendu,
/// puis le moteur sert encore, sans s'enchaîner sur le morceau perdu.
#[test]
fn a_mimi_failure_at_the_warmup_is_an_error_and_breaks_the_chain() {
    let mut rig = rig(&[Some(20), Some(20), Some(20)], false);
    speak(&mut rig, SHORT);
    rig.mimi_broken.store(true, Ordering::Release);
    let stop = AtomicBool::new(false);
    let mut heard = 0;
    let result = rig
        .synthesizer
        .speak_with("Yes.", false, &stop, &mut |samples| heard += samples.len());
    assert!(result.is_err());
    assert_eq!(heard, 0);
    rig.mimi_broken.store(false, Ordering::Release);
    let audio = speak_next(&mut rig, "Yes.", false);
    let log = rig.flow.lock().unwrap();
    assert_eq!(log.attempts, 3);
    assert_eq!(forced(&log, 3), Vec::<f32>::new());
    assert_eq!(frames_heard(&audio), kept(&log, 3, true));
    assert_eq!(audio[0], 0.0);
}

#[test]
fn stopping_ends_the_reading_at_the_next_frame() {
    let mut rig = rig(&[None, None, None], false);
    let stop = AtomicBool::new(false);
    let mut calls_after_stop = 0;
    rig.synthesizer
        .speak(LONG, &stop, &mut |_| {
            if stop.load(Ordering::Acquire) {
                calls_after_stop += 1;
            }
            stop.store(true, Ordering::Release);
        })
        .unwrap();
    assert_eq!(calls_after_stop, 0);
    let log = rig.flow.lock().unwrap();
    // Un seul morceau commencé, arrêté bien avant son plafond.
    assert_eq!(log.attempts, 1);
    assert!(
        log.steps.len() < chunks_of(LONG)[0].max_frames / 2,
        "{}",
        log.steps.len()
    );
}

/// Un morceau fini bien avant sa durée attendue est refait, et seul le
/// second essai s'entend.
#[test]
fn an_early_stop_is_retried_once() {
    let chunk = &chunks_of(LONG)[0];
    let guard = guard_frames(chunk, VoiceLanguage::En);
    assert!(guard > 6 + chunk.frames_after_eos, "{guard}");
    let mut rig = rig(&[Some(6), Some(guard + 5), Some(40), Some(40)], false);
    let audio = speak(&mut rig, LONG);
    let heard = frames_heard(&audio);
    let first_attempt = (6 + chunk.frames_after_eos + 1) as f32;
    // Rien du premier essai (latents 0 à first_attempt - 2).
    assert_eq!(heard[0], first_attempt);
    assert!(heard.iter().all(|frame| *frame >= first_attempt));
    let log = rig.flow.lock().unwrap();
    assert_eq!(log.attempts, chunks_of(LONG).len() + 1);
}

/// Deux arrêts prématurés de suite : le plus long des deux essais, pas de
/// troisième.
#[test]
fn a_second_early_stop_keeps_the_longer_attempt() {
    let chunks = chunks_of(LONG);
    let chunk = &chunks[0];
    let mut eos = vec![Some(9), Some(6)];
    eos.extend(std::iter::repeat_n(Some(40), chunks.len()));
    let mut rig = rig(&eos, false);
    let audio = speak(&mut rig, LONG);
    let heard = frames_heard(&audio);
    let first = 9 + chunk.frames_after_eos;
    assert_eq!(
        heard[..first],
        (0..first).map(|i| i as f32).collect::<Vec<_>>()
    );
    assert!(heard[first] > (first + 6 + chunk.frames_after_eos) as f32);
    let log = rig.flow.lock().unwrap();
    assert_eq!(log.attempts, chunks.len() + 1);
    // Le morceau suivant s'enchaîne sur l'essai entendu (le premier, plus
    // long), pas sur le dernier fait.
    assert_eq!(forced(&log, 3), kept(&log, 1, true));
    let calls = rig.mimi.lock().unwrap();
    let warmup = &kept(&log, 1, true)[first - WARMUP_FRAMES..];
    assert!(
        calls
            .iter()
            .any(|call| call.offset == 0 && call.values == warmup),
        "{calls:?}"
    );
}

/// Morceau enchaîné refait : le second essai repart du même préfixe (mêmes
/// trames forcées du morceau précédent, même texte double, même
/// réchauffement de Mimi), et le morceau d'après s'enchaîne sur l'essai
/// retenu.
#[test]
fn a_retried_chunk_keeps_its_prefix() {
    let chunks = chunks_of(LONG);
    assert!(chunks.len() >= 3, "{chunks:?}");
    let guard = guard_frames(&chunks[1], VoiceLanguage::En);
    assert!(guard > 6 + chunks[1].frames_after_eos, "{guard}");
    // Deuxième morceau : arrêt prématuré, puis un essai normal.
    let mut eos = vec![Some(40), Some(6), Some(guard + 5)];
    eos.extend(std::iter::repeat_n(Some(40), chunks.len()));
    let mut rig = rig(&eos, false);
    let audio = speak(&mut rig, LONG);
    let log = rig.flow.lock().unwrap();
    assert_eq!(log.attempts, chunks.len() + 1);
    let first_chunk = kept(&log, 1, true);
    for attempt in [2, 3] {
        assert_eq!(log.tokens[attempt - 1], chunks[1].tokens.len());
        assert_eq!(forced(&log, attempt), first_chunk, "attempt {attempt}");
        assert_eq!(
            log.of(attempt)[0].rows,
            chunks[1].tokens.len() + 1 + first_chunk.len()
        );
    }
    // Mimi : le même réchauffement avant chacun des deux essais.
    let warmup = &first_chunk[first_chunk.len() - WARMUP_FRAMES..];
    let calls = rig.mimi.lock().unwrap();
    let warmups = calls
        .iter()
        .filter(|call| call.offset == 0 && call.values == warmup)
        .count();
    assert_eq!(warmups, 2, "{calls:?}");
    // Rien de l'essai écarté ne s'entend, et la suite part de l'essai
    // retenu.
    let retained = kept(&log, 3, true);
    let dropped = kept(&log, 2, true);
    let heard = frames_heard(&audio);
    assert!(dropped.iter().all(|frame| !heard.contains(frame)));
    assert_eq!(
        heard[first_chunk.len()..first_chunk.len() + retained.len()],
        retained[..]
    );
    assert_eq!(forced(&log, 4), retained);
    assert_eq!(log.tokens[3], chunks[2].tokens.len());
}

/// Le seuil de la garde se compte sur les jetons du morceau courant : le
/// texte du morceau précédent, redonné au modèle, n'allonge pas la durée
/// attendue.
#[test]
fn the_guard_counts_the_tokens_of_the_chunk_alone() {
    let tokenizer = from_fixture(&fixture("en"));
    let config = PromptConfig::for_language(VoiceLanguage::En);
    let pieces = prompt::split(&tokenizer, LONG, prompt::MAX_TOKENS, &config);
    let alone = prompt::chunk(&tokenizer, &pieces[1], None, &config).unwrap();
    let chained = prompt::chunk(&tokenizer, &pieces[1], Some(&pieces[0]), &config).unwrap();
    assert!(chained.tokens.len() > alone.tokens.len() + 5);
    assert_eq!(
        guard_frames(&chained, VoiceLanguage::En),
        guard_frames(&alone, VoiceLanguage::En)
    );
    let expected = (0.5 * alone.tokens.len() as f64 * 0.18 * 12.5).ceil() as usize;
    assert_eq!(guard_frames(&chained, VoiceLanguage::En), expected);
}

/// Le son d'un morceau n'est envoyé qu'une fois le seuil de la garde
/// atteint (rien à reprendre si l'essai est refait).
#[test]
fn audio_waits_for_the_guard_threshold() {
    let chunk = &chunks_of(LONG)[0];
    let guard = guard_frames(chunk, VoiceLanguage::En);
    let mut rig = rig(&[Some(guard + 10), Some(40), Some(40)], false);
    let flow = rig.flow.clone();
    let stop = AtomicBool::new(false);
    let mut first_call = None;
    rig.synthesizer
        .speak(LONG, &stop, &mut |_| {
            first_call.get_or_insert_with(|| flow.lock().unwrap().steps.len());
        })
        .unwrap();
    assert!(first_call.unwrap() >= guard, "{first_call:?} < {guard}");
}

/// Premier morceau sur un processeur lent : son envoyé à l'échéance du
/// premier son, avant le seuil de la garde ; déjà entendu, il n'est pas
/// refait même s'il finit trop tôt.
#[test]
fn the_first_sound_is_not_held_beyond_its_budget() {
    let chunks = chunks_of(LONG);
    let guard = guard_frames(&chunks[0], VoiceLanguage::En);
    let mut eos = vec![Some(guard - 8)];
    eos.extend(std::iter::repeat_n(Some(60), chunks.len()));
    let mut rig = rig_with(&eos, false, Duration::from_millis(2));
    rig.synthesizer.first_sound_budget = Duration::from_millis(8);
    let flow = rig.flow.clone();
    let stop = AtomicBool::new(false);
    let mut first_call = None;
    rig.synthesizer
        .speak(LONG, &stop, &mut |_| {
            first_call.get_or_insert_with(|| flow.lock().unwrap().steps.len());
        })
        .unwrap();
    let first_call = first_call.unwrap();
    assert!(first_call < guard - 8, "{first_call} / {guard}");
    assert_eq!(rig.flow.lock().unwrap().attempts, chunks.len());
}

/// Suite d'une lecture (`first_sound` faux) : pas d'échéance, la garde
/// entière s'applique même sur un processeur lent, et un arrêt prématuré
/// est refait.
#[test]
fn the_rest_of_a_reading_keeps_the_whole_guard() {
    let chunks = chunks_of(LONG);
    let guard = guard_frames(&chunks[0], VoiceLanguage::En);
    let mut eos = vec![Some(guard - 8)];
    eos.extend(std::iter::repeat_n(Some(60), chunks.len()));
    let mut rig = rig_with(&eos, false, Duration::from_millis(2));
    rig.synthesizer.first_sound_budget = Duration::from_millis(30);
    let flow = rig.flow.clone();
    let stop = AtomicBool::new(false);
    let mut first_call = None;
    rig.synthesizer
        .speak_with(LONG, false, &stop, &mut |_| {
            first_call.get_or_insert_with(|| flow.lock().unwrap().steps.len());
        })
        .unwrap();
    // Premier essai entier (fini avant le seuil) puis le second jusqu'au
    // seuil, avant le premier son.
    let first_call = first_call.unwrap();
    assert!(first_call >= guard, "{first_call} / {guard}");
    assert_eq!(rig.flow.lock().unwrap().attempts, chunks.len() + 1);
}

/// Erreur de FlowLM au milieu d'un morceau : la lecture suivante, avec le
/// même moteur, n'entend rien de l'ancienne et Mimi repart de zéro.
#[test]
fn an_error_leaves_the_engine_usable() {
    let chunk = &chunks_of(SHORT)[0];
    let tokenizer = from_fixture(&fixture("en"));
    let voice = Voice::parse(&synthetic(4, VOICE_POSITIONS, 0)).unwrap();
    let (mut flow, log) = FakeFlow::new(&[None, Some(12)]);
    flow.voice = voice.kv.clone();
    flow.fail_at = Some(15);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mimi = FakeMimi {
        calls: calls.clone(),
        fail: false,
        broken: Arc::default(),
    };
    let mut synthesizer = Synthesizer::from_parts(
        VoiceLanguage::En,
        tokenizer,
        voice,
        Box::new(flow),
        Box::new(mimi),
        Box::new(Counter(0.0)),
    )
    .unwrap();
    let stop = AtomicBool::new(false);
    let mut heard = Vec::new();
    assert!(
        synthesizer
            .speak(SHORT, &stop, &mut |s| heard.extend_from_slice(s))
            .is_err()
    );
    let before = calls.lock().unwrap().len();
    // Suite de la lecture demandée : rien ne s'enchaîne pourtant sur le
    // morceau en erreur.
    let mut audio = Vec::new();
    synthesizer
        .speak_with(SHORT, false, &stop, &mut |s| audio.extend_from_slice(s))
        .unwrap();
    assert_eq!(forced(&log.lock().unwrap(), 2), Vec::<f32>::new());
    assert_eq!(audio[0], 0.0, "fade in");
    // Latents 16 et suivants seulement (le pas 15 a échoué).
    let expected: Vec<f32> = (16..16 + 12 + chunk.frames_after_eos)
        .map(|i| i as f32)
        .collect();
    assert_eq!(frames_heard(&audio), expected);
    assert_eq!(
        calls.lock().unwrap()[before].offset,
        0,
        "Mimi starts from zero"
    );
    assert_eq!(log.lock().unwrap().attempts, 2);
}

#[test]
fn a_mimi_failure_is_an_error() {
    let mut rig = rig(&[Some(10)], true);
    let stop = AtomicBool::new(false);
    let result = rig.synthesizer.speak(SHORT, &stop, &mut |_| {});
    assert!(result.is_err());
    // Le fil de Mimi reste utilisable.
    assert!(rig.synthesizer.mimi.send(ToMimi::End).is_ok());
}

#[test]
fn nothing_to_say_gives_no_audio() {
    let mut rig = rig(&[], false);
    assert!(speak(&mut rig, "  ").is_empty());
    assert_eq!(rig.flow.lock().unwrap().attempts, 0);
}

#[test]
fn the_noise_is_normal_with_the_model_temperature() {
    let mut noise = Gaussian::new();
    let mut values = Vec::new();
    let mut block = [0.0f32; LATENT];
    for _ in 0..2_000 {
        noise.sample(&mut block);
        values.extend(block.iter().map(|v| f64::from(*v)));
    }
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64;
    assert!(mean.abs() < 0.02, "{mean}");
    assert!((variance - TEMPERATURE).abs() < 0.02, "{variance}");
    // Queues de la loi normale (|z| > 3σ rare mais présent).
    let sigma = TEMPERATURE.sqrt();
    let tails = values.iter().filter(|v| v.abs() > 3.0 * sigma).count();
    assert!((5..=500).contains(&tails), "{tails}");
}

/// Seuil de la garde contre les durées mesurées des morceaux de 25 jetons
/// enchaînés (rapport 116 § 2, modèles de pocket-tts 4.0.2, FlowLM int8, 6
/// textes français, 2 anglais, 2 espagnols) : (langue, jetons du morceau
/// seul, trames).
#[test]
fn the_guard_sits_below_measured_durations() {
    use VoiceLanguage::{En, Es, Fr};
    let measured = [
        (Fr, 19, 30),
        (Fr, 21, 23),
        (Fr, 23, 37),
        (Fr, 16, 27),
        (Fr, 21, 41),
        (Fr, 20, 38),
        (Fr, 23, 43),
        (Fr, 15, 30),
        (Fr, 22, 37),
        (Fr, 17, 28),
        (Fr, 17, 29),
        (Fr, 12, 18),
        (Fr, 24, 40),
        (Fr, 13, 26),
        (Fr, 13, 25),
        (Fr, 17, 32),
        (Fr, 25, 47),
        (Fr, 22, 37),
        (Fr, 8, 20),
        (Fr, 25, 45),
        (Fr, 9, 22),
        (Fr, 23, 42),
        (En, 14, 31),
        (En, 13, 40),
        (En, 9, 19),
        (En, 21, 29),
        (En, 17, 36),
        (En, 9, 20),
        (Es, 25, 65),
        (Es, 25, 80),
        (Es, 22, 50),
        (Es, 8, 24),
    ];
    for (language, tokens, frames) in measured {
        let chunk = Chunk {
            text: String::new(),
            // Enchaîné : le modèle reçoit aussi le texte du précédent.
            tokens: vec![0; 2 * tokens],
            frames_after_eos: 3,
            max_frames: prompt::max_frames(2 * tokens),
            own_tokens: tokens,
        };
        let guard = guard_frames(&chunk, language) as f64;
        // Pas de faux arrêt : marge d'au moins 20 % sous la mesure.
        assert!(
            1.2 * guard <= frames as f64,
            "{language:?} {tokens}: {guard}"
        );
        // Un morceau coupé au tiers est rattrapé.
        assert!(
            guard > frames as f64 / 3.0,
            "{language:?} {tokens}: {guard}"
        );
    }
}

/// Contrats : vrais fichiers des voix (`scripts/tts/assemble.py`), dossier
/// donné par `CHATONLM_VOICE_MODELS_DIR` (sautés sans lui).
///
/// Références (`scripts/tts/fixtures.py reference` et
/// `scripts/tts/reference_chained.py reference`, même bruit) : le FlowLM
/// livré est quantifié en int8, et ses nombres dépendent du processeur
/// (produit u8 × s8 exact avec VNNI, saturé sans) et de la version d'ONNX
/// Runtime ; une référence int8 ne vaut que dans les conditions qui l'ont
/// produite (champs `int8_kernel` et `onnxruntime` du fichier). Les contrats
/// vérifient donc partout ce qui ne dépend pas de l'int8 (découpage, jetons,
/// conditionneur, forme des appels, Mimi rejoué sur les latents de la
/// référence, réchauffement, fondu), et ne comparent de près les nombres de
/// FlowLM que dans ces mêmes conditions ; ailleurs, la comparaison est
/// structurelle (premier pas à grosse maille, nombre de trames voisin, fin
/// trouvée) et le dit. `CHATONLM_TTS_INT8_REFERENCE=numbers` ou `structure`
/// force l'un ou l'autre.
mod contract {
    use std::time::Instant;

    use super::*;

    fn models() -> Option<std::path::PathBuf> {
        let dir = std::env::var_os("CHATONLM_VOICE_MODELS_DIR").filter(|v| !v.is_empty());
        if dir.is_none() {
            eprintln!("skipped: CHATONLM_VOICE_MODELS_DIR is not set");
        }
        dir.map(std::path::PathBuf::from)
    }

    /// (langue, référence à un morceau, référence à trois morceaux
    /// enchaînés).
    fn languages() -> [(VoiceLanguage, &'static str, &'static str); 3] {
        [
            (
                VoiceLanguage::Fr,
                include_str!("../fixtures/reference-fr.json"),
                include_str!("../fixtures/chained-fr.json"),
            ),
            (
                VoiceLanguage::En,
                include_str!("../fixtures/reference-en.json"),
                include_str!("../fixtures/chained-en.json"),
            ),
            (
                VoiceLanguage::Es,
                include_str!("../fixtures/reference-es.json"),
                include_str!("../fixtures/chained-es.json"),
            ),
        ]
    }

    fn floats(value: &serde_json::Value) -> Vec<f32> {
        serde_json::from_value(value.clone()).unwrap()
    }

    fn rows(value: &serde_json::Value) -> Vec<Vec<f32>> {
        serde_json::from_value(value.clone()).unwrap()
    }

    fn worst(actual: &[f32], expected: &[f32], what: &str) -> f32 {
        assert_eq!(actual.len(), expected.len(), "{what}");
        actual
            .iter()
            .zip(expected)
            .map(|(a, e)| (a - e).abs() / (1.0 + e.abs()))
            .fold(0.0f32, f32::max)
    }

    fn close(actual: &[f32], expected: &[f32], tolerance: f32, what: &str) {
        let worst = worst(actual, expected, what);
        assert!(worst <= tolerance, "{what}: écart {worst}");
    }

    /// Comme [`close`], pour un nombre sorti du FlowLM int8 : l'échec dit
    /// de quoi ces nombres dépendent.
    fn close_int8(actual: &[f32], expected: &[f32], tolerance: f32, what: &str) {
        let worst = worst(actual, expected, what);
        assert!(
            worst <= tolerance,
            "{what}: écart {worst} (tolérance {tolerance}). Les nombres du FlowLM int8 dépendent \
             du processeur et de la version d'ONNX Runtime : si le moteur n'a pas changé, \
             régénérer les références sur cette machine (scripts/tts/README.md, étape 6), ou \
             lancer avec CHATONLM_TTS_INT8_REFERENCE=structure."
        );
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| f64::from(s * s)).sum::<f64>() / samples.len().max(1) as f64).sqrt()
            as f32
    }

    /// Famille des noyaux int8 d'ONNX Runtime sur ce processeur (comme
    /// `int8_kernel` de `scripts/tts/fixtures.py`).
    fn int8_kernel() -> &'static str {
        #[cfg(target_arch = "x86_64")]
        {
            if std::arch::is_x86_feature_detected!("avx512vnni")
                || std::arch::is_x86_feature_detected!("avxvnni")
            {
                "vnni"
            } else {
                "no-vnni"
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            "unknown"
        }
    }

    /// Version d'ONNX Runtime que l'app charge (`packaging/onnxruntime.env`).
    fn onnxruntime_version() -> &'static str {
        include_str!("../../../../packaging/onnxruntime.env")
            .lines()
            .find_map(|line| line.strip_prefix("ORT_VERSION="))
            .expect("ORT_VERSION")
            .trim()
    }

    /// Pourquoi les nombres int8 de `reference` ne valent pas ici (`None` :
    /// ils valent, comparaison de près).
    fn int8_differs(reference: &serde_json::Value) -> Option<String> {
        let reason = match std::env::var("CHATONLM_TTS_INT8_REFERENCE").as_deref() {
            Ok("numbers") => None,
            Ok("structure") => Some("CHATONLM_TTS_INT8_REFERENCE=structure".to_owned()),
            _ => {
                let kernel = reference["int8_kernel"].as_str().unwrap_or("?");
                let version = reference["onnxruntime"].as_str().unwrap_or("?");
                if reference["flow"] != "int8" {
                    None
                } else if kernel != int8_kernel() {
                    Some(format!(
                        "référence faite sur un processeur « {kernel} », celui-ci est « {} »",
                        int8_kernel()
                    ))
                } else if version != onnxruntime_version() {
                    Some(format!(
                        "référence faite avec ONNX Runtime {version}, l'app charge {}",
                        onnxruntime_version()
                    ))
                } else {
                    None
                }
            }
        };
        if let Some(reason) = &reason {
            eprintln!(
                "FlowLM int8 : comparaison structurelle seulement ({reason}) ; les nombres de \
                 l'int8 dépendent du processeur et de la version d'ONNX Runtime. Pour la \
                 comparaison de près, régénérer les références ici (scripts/tts/README.md)."
            );
        }
        reason
    }

    /// Nombre de trames voisin de la référence quand les nombres de l'int8
    /// ne valent pas ici (écarts mesurés entre int8 et fp32, ou entre deux
    /// versions d'ONNX Runtime : 0 à 4 trames par morceau, rapport 116).
    fn frames_nearby(frames: usize, expected: usize) -> bool {
        frames.abs_diff(expected) <= 4.max(expected / 5)
    }

    /// Premier pas d'un morceau qui ne suit rien, entrées exactes : écart
    /// permis quand les nombres de l'int8 ne valent pas ici (0,06 mesuré
    /// d'un processeur à l'autre, 0,12 entre int8 et fp32 ; une entrée
    /// fausse donne un écart de l'ordre de 1).
    const INT8_ELSEWHERE: f32 = 0.25;

    /// Mimi (fp32, mêmes nombres partout) rejoué sur les latents de la
    /// référence : réchauffement sur les 12 dernières trames du morceau
    /// précédent, fondu d'entrée d'un morceau qui ne suit rien, premiers
    /// blocs décodés un à un.
    fn replay_mimi(
        mimi: &mut OnnxMimi,
        chunk: &serde_json::Value,
        latents: &[Vec<f32>],
        previous: Option<&[Vec<f32>]>,
        what: &str,
    ) {
        let mut state = MimiState::new();
        let chained = chunk["chained"].as_bool().unwrap_or(false);
        assert_eq!(chained, previous.is_some(), "{what}");
        if let Some(previous) = previous {
            let warmup = &previous[previous.len().saturating_sub(WARMUP_FRAMES)..];
            assert_eq!(
                warmup.len() as u64,
                chunk["warmup_frames"].as_u64().unwrap(),
                "{what}"
            );
            let audio = mimi.decode(&warmup.concat(), &mut state).unwrap();
            assert_eq!(state.offset, MIMI_STEPS_PER_FRAME * warmup.len() as i64);
            close(
                &audio[audio.len() - 32..],
                &floats(&chunk["warmup_audio_tail"]),
                1e-3,
                &format!("{what} warm-up tail"),
            );
            let expected = chunk["warmup_audio_rms"].as_f64().unwrap() as f32;
            close(
                &[rms(&audio)],
                &[expected],
                1e-3,
                &format!("{what} warm-up"),
            );
        }
        // Références à un morceau : blocs bruts (pas de champ `fade_in`).
        let fades = chunk["fade_in"].as_bool().unwrap_or(false);
        assert_eq!(fades, !chained && !chunk["fade_in"].is_null(), "{what}");
        for (index, block) in chunk["mimi_blocks"].as_array().unwrap().iter().enumerate() {
            let mut samples = mimi.decode(&latents[index], &mut state).unwrap();
            if fades && index == 0 {
                fade_in(&mut samples);
                assert_eq!(samples[0], 0.0);
            }
            let what = format!("{what} mimi block {index}");
            close(&samples[..32], &floats(&block["head"]), 1e-3, &what);
            if !block["at_120"].is_null() {
                // Juste après la rampe : son brut.
                close(
                    &samples[FADE_SAMPLES..FADE_SAMPLES + 32],
                    &floats(&block["at_120"]),
                    1e-3,
                    &what,
                );
            }
            let expected = block["rms"].as_f64().unwrap() as f32;
            close(&[rms(&samples)], &[expected], 1e-3, &what);
        }
    }

    /// Rejeu pas à pas de la boucle de référence à un morceau, sans
    /// enchaînement (numpy + ONNX Runtime, `scripts/tts/fixtures.py
    /// reference`, même bruit) : jetons, voix, conditionneur, premiers pas
    /// de FlowLM, premiers blocs de Mimi, fin.
    #[test]
    #[ignore = "needs the voice models (CHATONLM_VOICE_MODELS_DIR)"]
    fn tts_contract_replays_the_python_reference() {
        let Some(root) = models() else { return };
        crate::dictation::onnx::ensure().expect("ONNX Runtime");
        for (language, reference, _) in languages() {
            let reference: serde_json::Value = serde_json::from_str(reference).unwrap();
            let elsewhere = int8_differs(&reference);
            let dir = root.join(format!("pocket-tts-{}", language.code()));
            let tokenizer = Tokenizer::from_file(&dir.join(TOKENIZER_FILE)).unwrap();
            let tokens: Vec<u32> = serde_json::from_value(reference["tokens"].clone()).unwrap();
            let text = reference["text"].as_str().unwrap();
            assert_eq!(tokenizer.encode(text), tokens, "{language:?}");
            let config = PromptConfig::for_language(language);
            let chunk = prompt::chunk(&tokenizer, text, None, &config).unwrap();
            assert_eq!(chunk.tokens, tokens);
            assert_eq!(
                chunk.frames_after_eos as u64,
                reference["frames_after_eos"].as_u64().unwrap()
            );
            assert_eq!(
                chunk.max_frames as u64,
                reference["max_gen_len"].as_u64().unwrap()
            );
            let voice_name = reference["voice"].as_str().unwrap();
            let voice = Voice::load(&dir.join(format!("{voice_name}.safetensors"))).unwrap();
            assert_eq!(
                voice.positions as u64,
                reference["voice_positions"].as_u64().unwrap()
            );
            let mut flow = OnnxFlow {
                text: session(&dir.join(TEXT_FILE)).unwrap(),
                step: session(&dir.join(FLOW_FILE)).unwrap(),
            };
            let mut mimi = OnnxMimi {
                session: session(&dir.join(MIMI_FILE)).unwrap(),
            };

            // Conditionneur.
            let ids: Vec<i64> = tokens.iter().map(|&id| i64::from(id)).collect();
            let (text_embeds, bos) = flow.condition(&ids).unwrap();
            let conditioner = &reference["conditioner"];
            for (row, head) in conditioner["text_head"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
            {
                close(
                    &text_embeds[row * EMBED..row * EMBED + 8],
                    &floats(head),
                    1e-5,
                    "text_embeds",
                );
            }
            let sums: Vec<f32> = text_embeds
                .chunks(EMBED)
                .map(|row| row.iter().sum())
                .collect();
            close(&sums, &floats(&conditioner["text_sums"]), 1e-4, "text sums");
            close(&bos[..32], &floats(&conditioner["bos_head"]), 1e-5, "bos");

            // FlowLM pas à pas, même bruit.
            let noise = rows(&reference["noise"]);
            let mut inputs = text_embeds;
            inputs.extend_from_slice(&bos);
            let mut rows = tokens.len() + 1;
            let mut kv = voice.kv.clone();
            let mut positions = voice.positions;
            let mut latents = Vec::new();
            let mut eos_step = None;
            let steps = reference["steps"].as_array().unwrap();
            for step in 0..chunk.max_frames {
                // Hors des conditions de la référence, la trajectoire peut
                // durer plus que le bruit gardé.
                let row = if elsewhere.is_some() {
                    step % noise.len()
                } else {
                    step
                };
                let noise: [f32; LATENT] = noise[row].clone().try_into().unwrap();
                let output = flow.step(&inputs, rows, &kv, positions, &noise).unwrap();
                if let Some(expected) = steps.get(step) {
                    let what = format!("{language:?} step {step}");
                    assert_eq!(
                        (output.new_kv.len() / KV_ROW) as u64,
                        expected["new_kv_rows"].as_u64().unwrap(),
                        "{what}"
                    );
                    let latent = floats(&expected["mimi_latent"]);
                    if elsewhere.is_none() {
                        close_int8(&output.mimi_latent, &latent, 2e-3, &what);
                        let eos = expected["eos_logit"].as_f64().unwrap() as f32;
                        close_int8(&[output.eos_logit], &[eos], 2e-2, &what);
                        let last = &output.new_kv[(rows - 1) * KV_ROW..(rows - 1) * KV_ROW + 16];
                        close_int8(last, &floats(&expected["new_kv_head"]), 2e-3, &what);
                        close_int8(
                            &output.next_embeds[..16],
                            &floats(&expected["next_embeds_head"]),
                            2e-3,
                            &what,
                        );
                    } else if step == 0 {
                        close(&output.mimi_latent, &latent, INT8_ELSEWHERE, &what);
                    }
                }
                kv.extend_from_slice(&output.new_kv);
                positions += rows;
                if output.eos_logit > EOS_THRESHOLD
                    && eos_step.is_none()
                    && step >= MIN_FRAMES_BEFORE_EOS
                {
                    eos_step = Some(step);
                }
                if eos_step.is_some_and(|eos| step >= eos + chunk.frames_after_eos) {
                    break;
                }
                inputs = output.next_embeds;
                rows = 1;
                latents.extend_from_slice(&output.mimi_latent);
            }
            let frames = latents.len() / LATENT;
            let expected_frames = reference["frames"].as_u64().unwrap() as usize;
            eprintln!(
                "{language:?}: {frames} frames (reference {expected_frames}), end at {eos_step:?} (reference {})",
                reference["eos_step"]
            );
            assert!(eos_step.is_some(), "{language:?}: no end found");
            if elsewhere.is_none() {
                assert_eq!(frames, expected_frames, "{language:?}");
                assert_eq!(
                    eos_step.map(|step| step as u64),
                    reference["eos_step"].as_u64(),
                    "{language:?}"
                );
            } else {
                assert!(frames_nearby(frames, expected_frames), "{language:?}");
            }

            // Mimi sur les latents de la référence (premiers pas), un par un.
            let reference_latents: Vec<Vec<f32>> = steps
                .iter()
                .map(|step| floats(&step["mimi_latent"]))
                .collect();
            let what = format!("{language:?}");
            replay_mimi(&mut mimi, &reference, &reference_latents, None, &what);
            // Puis sur ceux de cette boucle : tout le son.
            let audio = mimi.decode(&latents, &mut MimiState::new()).unwrap();
            assert_eq!(audio.len(), frames * SAMPLES_PER_FRAME);
            let expected = reference["audio_rms"].as_f64().unwrap() as f32;
            let tolerance = if elsewhere.is_none() { 0.02 } else { 0.3 };
            eprintln!("{language:?}: RMS {} (reference {expected})", rms(&audio));
            assert!(
                (rms(&audio) - expected).abs() < tolerance * expected,
                "{language:?}"
            );
        }
    }

    /// Un pas de FlowLM vu par le moteur.
    struct StepTrace {
        rows: usize,
        positions: usize,
        mimi_latent: [f32; LATENT],
        eos_logit: f32,
        next_embeds: Vec<f32>,
        /// 16 premières valeurs de la dernière ligne du cache rendu.
        kv_head: Vec<f32>,
    }

    /// Un essai de morceau vu par le moteur.
    #[derive(Default)]
    struct ChunkTrace {
        tokens: Vec<i64>,
        text_embeds: Vec<f32>,
        bos: Vec<f32>,
        steps: Vec<StepTrace>,
        /// Appels de Mimi : offset reçu, trames, son brut.
        mimi: Vec<(i64, usize, Vec<f32>)>,
    }

    type Trace = Arc<Mutex<Vec<ChunkTrace>>>;

    /// Vrai FlowLM, dont chaque appel est noté.
    struct SpyFlow {
        inner: OnnxFlow,
        trace: Trace,
    }

    impl FlowModel for SpyFlow {
        fn condition(&mut self, tokens: &[i64]) -> Result<(Vec<f32>, Vec<f32>), String> {
            let (text, bos) = self.inner.condition(tokens)?;
            self.trace.lock().unwrap().push(ChunkTrace {
                tokens: tokens.to_vec(),
                text_embeds: text.clone(),
                bos: bos.clone(),
                ..ChunkTrace::default()
            });
            Ok((text, bos))
        }

        fn step(
            &mut self,
            inputs: &[f32],
            rows: usize,
            past: &[f32],
            positions: usize,
            noise: &[f32; LATENT],
        ) -> Result<StepOutput, String> {
            let output = self.inner.step(inputs, rows, past, positions, noise)?;
            let last = (rows - 1) * KV_ROW;
            self.trace
                .lock()
                .unwrap()
                .last_mut()
                .unwrap()
                .steps
                .push(StepTrace {
                    rows,
                    positions,
                    mimi_latent: output.mimi_latent,
                    eos_logit: output.eos_logit,
                    next_embeds: output.next_embeds.clone(),
                    kv_head: output.new_kv[last..last + 16].to_vec(),
                });
            Ok(output)
        }
    }

    /// Vrai Mimi, dont chaque appel est noté (réchauffement compris).
    struct SpyMimi {
        inner: OnnxMimi,
        trace: Trace,
    }

    impl MimiModel for SpyMimi {
        fn decode(&mut self, latents: &[f32], state: &mut MimiState) -> Result<Vec<f32>, String> {
            let offset = state.offset;
            let audio = self.inner.decode(latents, state)?;
            self.trace.lock().unwrap().last_mut().unwrap().mimi.push((
                offset,
                latents.len() / LATENT,
                audio.clone(),
            ));
            Ok(audio)
        }
    }

    /// Bruit de la référence : la ligne du pas en cours du morceau en cours.
    struct Replay {
        /// Par morceau, une ligne par pas.
        noise: Vec<Vec<Vec<f32>>>,
        trace: Trace,
        /// Hors des conditions de la référence, une trajectoire peut durer
        /// plus que le bruit gardé : il est alors repris du début.
        wrap: bool,
    }

    impl Noise for Replay {
        fn sample(&mut self, out: &mut [f32; LATENT]) {
            let trace = self.trace.lock().unwrap();
            let chunk = &self.noise[(trace.len() - 1).min(self.noise.len() - 1)];
            let step = trace.last().unwrap().steps.len();
            let row = if self.wrap { step % chunk.len() } else { step };
            out.copy_from_slice(&chunk[row]);
        }
    }

    /// Le moteur entier (découpage, enchaînement, fils de Mimi, garde) sur
    /// le texte de trois phrases de la référence enchaînée
    /// (`scripts/tts/reference_chained.py reference`, même bruit) : texte
    /// double, trames forcées au premier appel, réchauffement de Mimi, fondu
    /// d'entrée du premier morceau seulement, son rendu ; nombres de FlowLM
    /// pas à pas dans les conditions de la référence.
    #[test]
    #[ignore = "needs the voice models (CHATONLM_VOICE_MODELS_DIR)"]
    fn tts_contract_chains_the_chunks_like_the_reference() {
        let Some(root) = models() else { return };
        crate::dictation::onnx::ensure().expect("ONNX Runtime");
        for (language, _, reference) in languages() {
            let reference: serde_json::Value = serde_json::from_str(reference).unwrap();
            let elsewhere = int8_differs(&reference);
            let strict = elsewhere.is_none();
            let expected = reference["chunks"].as_array().unwrap();
            assert_eq!(reference["max_tokens"], prompt::MAX_TOKENS as u64);
            assert_eq!(reference["warmup_frames_max"], WARMUP_FRAMES as u64);
            assert_eq!(reference["fade_samples"], FADE_SAMPLES as u64);
            let dir = root.join(format!("pocket-tts-{}", language.code()));
            let voice_name = reference["voice"].as_str().unwrap();
            let voice = Voice::load(&dir.join(format!("{voice_name}.safetensors"))).unwrap();
            let voice_positions = voice.positions;
            assert_eq!(
                voice_positions as u64,
                reference["voice_positions"].as_u64().unwrap()
            );
            let trace: Trace = Arc::default();
            let mut synthesizer = Synthesizer::from_parts(
                language,
                Tokenizer::from_file(&dir.join(TOKENIZER_FILE)).unwrap(),
                voice,
                Box::new(SpyFlow {
                    inner: OnnxFlow {
                        text: session(&dir.join(TEXT_FILE)).unwrap(),
                        step: session(&dir.join(FLOW_FILE)).unwrap(),
                    },
                    trace: trace.clone(),
                }),
                Box::new(SpyMimi {
                    inner: OnnxMimi {
                        session: session(&dir.join(MIMI_FILE)).unwrap(),
                    },
                    trace: trace.clone(),
                }),
                Box::new(Replay {
                    noise: expected.iter().map(|chunk| rows(&chunk["noise"])).collect(),
                    trace: trace.clone(),
                    wrap: !strict,
                }),
            )
            .unwrap();
            let mut heard = Vec::new();
            synthesizer
                .speak(
                    reference["input"].as_str().unwrap(),
                    &AtomicBool::new(false),
                    &mut |samples| heard.extend_from_slice(samples),
                )
                .unwrap();
            drop(synthesizer);
            let trace = trace.lock().unwrap();
            assert_eq!(
                trace.len(),
                expected.len(),
                "{language:?}: un essai par morceau (un de plus : la garde des arrêts prématurés en a refait un)"
            );
            let mut mimi = OnnxMimi {
                session: session(&dir.join(MIMI_FILE)).unwrap(),
            };
            let mut start = 0;
            let mut previous_frames = 0;
            for (index, (chunk, expected)) in trace.iter().zip(expected).enumerate() {
                let what = format!("{language:?} chunk {index}");
                let chained = index > 0;
                assert_eq!(expected["chained"], chained, "{what}");

                // Texte donné au modèle (double dès le deuxième morceau).
                let tokens: Vec<i64> = serde_json::from_value(expected["tokens"].clone()).unwrap();
                assert_eq!(chunk.tokens, tokens, "{what}");
                let conditioner = &expected["conditioner"];
                let sums: Vec<f32> = chunk
                    .text_embeds
                    .chunks(EMBED)
                    .map(|row| row.iter().sum())
                    .collect();
                close(&sums, &floats(&conditioner["text_sums"]), 1e-4, &what);
                close(
                    &chunk.bos[..32],
                    &floats(&conditioner["bos_head"]),
                    1e-5,
                    &what,
                );

                // Premier appel : texte, BOS, puis toutes les trames gardées
                // du morceau précédent, depuis le cache de la voix ; ensuite
                // une ligne par pas.
                let frames = chunk
                    .mimi
                    .iter()
                    .skip(usize::from(chained))
                    .map(|call| call.1)
                    .sum::<usize>();
                let ended = chunk.steps.len() == frames + 1;
                assert!(ended, "{what}: no end found");
                assert_eq!(chunk.steps[0].rows, tokens.len() + 1 + previous_frames);
                assert_eq!(chunk.steps[0].positions, voice_positions, "{what}");
                for pair in chunk.steps.windows(2) {
                    assert_eq!(pair[1].rows, 1, "{what}");
                    assert_eq!(pair[1].positions, pair[0].positions + pair[0].rows);
                }
                let expected_frames = expected["frames"].as_u64().unwrap() as usize;
                eprintln!("{what}: {frames} frames (reference {expected_frames})");

                // Mimi : réchauffement seul dans son appel, puis les trames
                // nouvelles ; offsets à la suite depuis zéro.
                let mut offset = 0;
                for call in &chunk.mimi {
                    assert_eq!(call.0, offset, "{what}");
                    offset += MIMI_STEPS_PER_FRAME * call.1 as i64;
                }
                if chained {
                    assert_eq!(chunk.mimi[0].1, WARMUP_FRAMES.min(previous_frames));
                }

                // Son rendu : celui de Mimi, sans le réchauffement ; fondu
                // d'entrée sur le premier morceau seulement.
                let mut raw: Vec<f32> = chunk
                    .mimi
                    .iter()
                    .skip(usize::from(chained))
                    .flat_map(|call| call.2.iter().copied())
                    .collect();
                assert_eq!(raw.len(), frames * SAMPLES_PER_FRAME, "{what}");
                assert_eq!(expected["fade_in"], !chained, "{what}");
                if !chained {
                    assert!(raw[0] != 0.0, "{what}");
                    fade_in(&mut raw);
                }
                let audio = &heard[start..start + raw.len()];
                assert!(audio == raw, "{what}: son rendu différent de celui de Mimi");
                start += raw.len();

                if strict {
                    assert_eq!(frames, expected_frames, "{what}");
                    assert_eq!(
                        chunk.steps[0].rows as u64,
                        expected["prefill_rows"].as_u64().unwrap()
                    );
                    assert_eq!(
                        previous_frames as u64,
                        expected["forced_frames"].as_u64().unwrap()
                    );
                    for (number, (step, reference)) in chunk
                        .steps
                        .iter()
                        .zip(expected["steps"].as_array().unwrap())
                        .enumerate()
                    {
                        let what = format!("{what} step {number}");
                        close_int8(
                            &step.mimi_latent,
                            &floats(&reference["mimi_latent"]),
                            2e-3,
                            &what,
                        );
                        close_int8(
                            &step.kv_head,
                            &floats(&reference["new_kv_head"]),
                            2e-3,
                            &what,
                        );
                        close_int8(
                            &step.next_embeds[..16],
                            &floats(&reference["next_embeds_head"]),
                            2e-3,
                            &what,
                        );
                    }
                    // Tous les pas, celui de l'arrêt compris.
                    let logits: Vec<f32> = chunk.steps.iter().map(|step| step.eos_logit).collect();
                    close_int8(&logits, &floats(&expected["eos_logits"]), 2e-2, &what);
                    // Toutes les trames gardées, et ce qui en est redonné au
                    // morceau suivant.
                    let latents: Vec<f32> = chunk.steps[..frames]
                        .iter()
                        .flat_map(|step| step.mimi_latent)
                        .collect();
                    let reference_latents = rows(&expected["mimi_latents"]).concat();
                    close_int8(&latents, &reference_latents, 2e-3, &what);
                    let sums: Vec<f32> = chunk.steps[..frames]
                        .iter()
                        .map(|step| step.next_embeds.iter().sum())
                        .collect();
                    close_int8(&sums, &floats(&expected["next_embeds_sums"]), 5e-3, &what);
                    // Son : réchauffement jeté, premiers blocs, total.
                    if chained {
                        let warmup = &chunk.mimi[0].2;
                        close(
                            &warmup[warmup.len() - 32..],
                            &floats(&expected["warmup_audio_tail"]),
                            1e-3,
                            &what,
                        );
                    }
                    for (number, block) in expected["mimi_blocks"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .enumerate()
                    {
                        let samples =
                            &audio[number * SAMPLES_PER_FRAME..(number + 1) * SAMPLES_PER_FRAME];
                        let what = format!("{what} block {number}");
                        close(&samples[..32], &floats(&block["head"]), 1e-3, &what);
                        let expected = block["rms"].as_f64().unwrap() as f32;
                        close(&[rms(samples)], &[expected], 1e-3, &what);
                    }
                    assert_eq!(
                        audio.len() as u64,
                        expected["audio_samples"].as_u64().unwrap()
                    );
                    let expected = expected["audio_rms"].as_f64().unwrap() as f32;
                    close(&[rms(audio)], &[expected], 1e-3, &what);
                } else {
                    if !chained {
                        // Entrées exactes : seul l'int8 sépare les nombres.
                        close(
                            &chunk.steps[0].mimi_latent,
                            &floats(&expected["steps"][0]["mimi_latent"]),
                            INT8_ELSEWHERE,
                            &what,
                        );
                    }
                    assert!(frames_nearby(frames, expected_frames), "{what}");
                }

                // Mimi rejoué sur les latents de la référence : mêmes
                // nombres sur tout processeur.
                let reference_latents = rows(&expected["mimi_latents"]);
                let before = index
                    .checked_sub(1)
                    .map(|before| rows(&reference["chunks"][before]["mimi_latents"]));
                replay_mimi(
                    &mut mimi,
                    expected,
                    &reference_latents,
                    before.as_deref(),
                    &what,
                );
                previous_frames = frames;
            }
            assert_eq!(heard.len(), start, "{language:?}");
            if strict {
                assert_eq!(
                    heard.len() as u64,
                    reference["audio_samples"].as_u64().unwrap()
                );
            }
        }
    }

    /// Mémoire résidente maximale du processus (Mo).
    fn peak_rss_mb() -> u64 {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| {
                status
                    .lines()
                    .find(|line| line.starts_with("VmHWM:"))
                    .and_then(|line| line.split_whitespace().nth(1)?.parse::<u64>().ok())
            })
            .map_or(0, |kb| kb / 1024)
    }

    const TEXTS: [(VoiceLanguage, &str); 3] = [
        (
            VoiceLanguage::Fr,
            "Bonne question ! La lecture à voix haute fonctionne entièrement sur votre ordinateur. Elle découpe la réponse en phrases, puis les lit les unes après les autres, sans attendre la fin du texte.",
        ),
        (
            VoiceLanguage::En,
            "Good question! Reading aloud runs entirely on your computer. It splits the answer into sentences, then reads them one after another, without waiting for the end of the text.",
        ),
        (
            VoiceLanguage::Es,
            "¡Buena pregunta! La lectura en voz alta funciona por completo en tu ordenador. Divide la respuesta en frases y las lee una tras otra, sin esperar al final del texto.",
        ),
    ];

    /// Une phrase par langue, en vrai : durée et énergie plausibles, vitesse
    /// et premier son rapportés (lancer sous `taskset -c 0,1` pour 2 cœurs).
    #[test]
    #[ignore = "needs the voice models (CHATONLM_VOICE_MODELS_DIR)"]
    fn tts_contract_speaks_each_language() {
        let Some(root) = models() else { return };
        for (language, text) in TEXTS {
            let dir = root.join(format!("pocket-tts-{}", language.code()));
            let started = Instant::now();
            let mut synthesizer = Synthesizer::load(&dir, language).unwrap();
            let loaded = started.elapsed();
            // Préchauffage (premières exécutions d'ORT plus lentes).
            synthesizer
                .speak("Bonjour.", &AtomicBool::new(false), &mut |_| {})
                .unwrap();
            // Jetons dits : ceux de chaque morceau seul (le texte du
            // précédent, redonné par l'enchaînement, n'est pas redit).
            let tokens: usize = prompt::plan(
                &synthesizer.tokenizer,
                text,
                prompt::MAX_TOKENS,
                true,
                &PromptConfig::for_language(language),
            )
            .iter()
            .map(|chunk| chunk.own_tokens)
            .sum();
            let stop = AtomicBool::new(false);
            let mut audio = Vec::new();
            let mut first = None;
            let started = Instant::now();
            synthesizer
                .speak(text, &stop, &mut |samples| {
                    first.get_or_insert_with(|| started.elapsed());
                    audio.extend_from_slice(samples);
                })
                .unwrap();
            let wall = started.elapsed().as_secs_f64();
            let seconds = audio.len() as f64 / f64::from(SAMPLE_RATE);
            let rms =
                (audio.iter().map(|s| f64::from(s * s)).sum::<f64>() / audio.len() as f64).sqrt();
            let peak = audio.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            let expected = tokens as f64 * seconds_per_token(language);
            eprintln!(
                "{language:?}: {tokens} tokens, {seconds:.2} s of audio (expected {expected:.2} s) in {wall:.2} s = {:.1}x real time, first sound {:?}, load {loaded:?}, RMS {rms:.3}, peak {peak:.2}, peak RSS {} MB",
                seconds / wall,
                first.unwrap(),
                peak_rss_mb()
            );
            assert!(audio.iter().all(|s| s.is_finite()));
            assert!(
                seconds > 0.6 * expected && seconds < 2.0 * expected + 2.0,
                "{language:?}: {seconds} s"
            );
            assert!((0.02..0.3).contains(&rms), "{language:?}: RMS {rms}");
            assert!(peak < 1.5, "{language:?}: peak {peak}");
            // Plus vite que le temps réel, avec de la marge.
            assert!(seconds / wall > 2.0, "{language:?}: {:.2}x", seconds / wall);
        }
    }

    /// Arrêt en vrai : `speak` rend la main vite.
    #[test]
    #[ignore = "needs the voice models (CHATONLM_VOICE_MODELS_DIR)"]
    fn tts_contract_stops_quickly() {
        let Some(root) = models() else { return };
        let mut synthesizer =
            Synthesizer::load(&root.join("pocket-tts-en"), VoiceLanguage::En).unwrap();
        let stop = AtomicBool::new(false);
        let mut stopped_at = None;
        synthesizer
            .speak(TEXTS[1].1, &stop, &mut |_| {
                if stopped_at.is_none() {
                    stop.store(true, Ordering::Release);
                    stopped_at = Some(Instant::now());
                }
            })
            .unwrap();
        let delay = stopped_at.unwrap().elapsed();
        eprintln!("stop: speak returned {delay:?} after the stop");
        assert!(delay < Duration::from_millis(200), "{delay:?}");
    }
}
