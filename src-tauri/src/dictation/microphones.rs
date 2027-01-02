//! Micros du système : la liste montrée dans les réglages et l'ouverture de
//! celui qui y est choisi, pour la dictée et le mode vocal.
//!
//! Sous Linux, ALSA (l'hôte de l'entrée par défaut) ne montre que l'entrée par
//! défaut de PipeWire ou de PulseAudio : les micros sont donc nommés et ouverts
//! par le serveur de son lui-même (voir `audio/linux.rs`). Sous Windows, tout
//! passe par WASAPI.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::audio::{NoAnswer, could_not_open, os, wait_opened};
use crate::i18n::t;

/// Réponse du serveur de son attendue au plus (il peut être figé).
const LIST_WAIT: Duration = Duration::from_secs(8);

/// Un micro. `id` vide : l'entrée par défaut du système.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export)]
pub struct MicrophoneDevice {
    /// Identifiant stable donné par le système.
    pub id: String,
    /// Nom montré.
    pub name: String,
}

impl MicrophoneDevice {
    pub fn is_default(&self) -> bool {
        self.id.is_empty()
    }
}

/// Micros branchés, dans l'ordre du système.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MicrophoneList {
    /// Nom de l'entrée par défaut, s'il y en a une.
    pub default_name: Option<String>,
    pub devices: Vec<MicrophoneDevice>,
}

/// Lit les micros branchés (bloquant). Liste vide si le système ne sait pas
/// les nommer (ALSA seul, sans serveur de son) : reste l'entrée par défaut.
pub fn list() -> Result<MicrophoneList, String> {
    #[cfg(feature = "e2e")]
    if let Some(value) = std::env::var_os("CHATONLM_E2E_MICROPHONES") {
        return Ok(from_test(&value.to_string_lossy()));
    }
    // Sur son propre fil : un serveur de son figé ne retient pas l'appelant.
    let (answer, answered) = mpsc::channel();
    thread::Builder::new()
        .name("chatonlm-microphones".into())
        .spawn(move || {
            let _ = answer.send(read());
        })
        .map_err(|error| could_not_open(&error))?;
    wait_opened(&answered, Some(LIST_WAIT)).map_err(|reason| {
        could_not_open(&match reason {
            NoAnswer::Stopped => "the audio thread stopped",
            NoAnswer::Late => "the audio server did not answer",
        })
    })?
}

/// Essais e2e : « default=Nom », puis un « identifiant=Nom » par ligne.
#[cfg(feature = "e2e")]
fn from_test(value: &str) -> MicrophoneList {
    let mut list = MicrophoneList::default();
    for (id, name) in value.lines().filter_map(|line| line.split_once('=')) {
        if id == "default" {
            list.default_name = Some(name.into());
        } else {
            list.devices.push(MicrophoneDevice {
                id: id.into(),
                name: name.into(),
            });
        }
    }
    list
}

fn read() -> Result<MicrophoneList, String> {
    let Some(host) = os::named_host() else {
        return Ok(MicrophoneList::default());
    };
    let devices = host
        .input_devices()
        .map_err(|error| could_not_open(&error))?
        .filter_map(|device| describe(&device));
    Ok(MicrophoneList {
        default_name: host.default_input_device().and_then(|device| name(&device)),
        devices: distinct(devices),
    })
}

fn name(device: &cpal::Device) -> Option<String> {
    let name = device.description().ok()?.name().trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// `None` : pas un micro (retour d'une sortie), ou périphérique disparu.
fn describe(device: &cpal::Device) -> Option<MicrophoneDevice> {
    let id = device.id().ok()?.id().to_owned();
    if id.is_empty() || os::is_output_monitor(&id) {
        return None;
    }
    let name = name(device).unwrap_or_else(|| id.clone());
    Some(MicrophoneDevice { id, name })
}

/// Deux micros du même nom (deux casques identiques) : numérotés, pour
/// pouvoir choisir.
fn distinct(devices: impl Iterator<Item = MicrophoneDevice>) -> Vec<MicrophoneDevice> {
    let mut kept: Vec<MicrophoneDevice> = Vec::new();
    for mut device in devices {
        let same = |name: &str| kept.iter().any(|other| other.name == name);
        if same(&device.name) {
            let numbered = (2..)
                .map(|number| format!("{} ({number})", device.name))
                .find(|name| !same(name));
            device.name = numbered.unwrap_or(device.name);
        }
        kept.push(device);
    }
    kept
}

/// Le micro choisi, s'il est branché. Pas de repli sur l'entrée par défaut :
/// un autre micro que celui choisi enregistrerait sans que rien ne le dise.
pub(crate) fn find(chosen: &MicrophoneDevice) -> Result<cpal::Device, String> {
    os::named_host()
        .and_then(|host| {
            host.input_devices()
                .ok()?
                .find(|device| device.id().is_ok_and(|id| id.id() == chosen.id))
        })
        .ok_or_else(|| missing(chosen))
}

/// Micro choisi mais absent (texte montré).
pub(crate) fn missing(chosen: &MicrophoneDevice) -> String {
    let name = if chosen.name.is_empty() {
        &chosen.id
    } else {
        &chosen.name
    };
    t!("dictation.microphoneMissing", name = name)
}

/// Nom du micro écouté avec ce choix (bloquant pour l'entrée par défaut).
pub(crate) fn heard(chosen: &MicrophoneDevice) -> Option<String> {
    if chosen.is_default() {
        list().ok()?.default_name
    } else {
        Some(chosen.name.clone()).filter(|name| !name.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str) -> MicrophoneDevice {
        MicrophoneDevice {
            id: id.into(),
            name: name.into(),
        }
    }

    #[test]
    fn microphones_of_the_same_name_are_numbered() {
        let list = [
            device("a", "Headset"),
            device("b", "Headset"),
            device("c", "Webcam"),
            device("d", "Headset"),
        ];
        let names: Vec<_> = distinct(list.into_iter())
            .into_iter()
            .map(|device| (device.id, device.name))
            .collect();
        let expected = [
            ("a", "Headset"),
            ("b", "Headset (2)"),
            ("c", "Webcam"),
            ("d", "Headset (3)"),
        ];
        assert_eq!(
            names,
            expected.map(|(id, name)| (id.to_owned(), name.to_owned()))
        );
    }

    /// Un micro débranché est nommé, jamais remplacé par l'entrée par défaut.
    #[test]
    fn a_missing_microphone_is_named() {
        let gone = device("chatonlm-test-no-such-microphone", "Scarlett Input 1");
        let error = find(&gone).err().unwrap();
        assert!(error.contains("Scarlett Input 1"), "{error}");
        // Sans nom gardé : l'identifiant.
        let error = find(&device("chatonlm-test-no-such-microphone", ""))
            .err()
            .unwrap();
        assert!(
            error.contains("chatonlm-test-no-such-microphone"),
            "{error}"
        );
    }

    #[test]
    fn a_chosen_microphone_is_heard_under_its_own_name() {
        assert_eq!(
            heard(&device("id", "Scarlett Input 1")).as_deref(),
            Some("Scarlett Input 1")
        );
        assert_eq!(heard(&device("id", "")), None);
    }

    /// Les retours de sortie de PipeWire et PulseAudio ne sont pas des micros.
    #[cfg(target_os = "linux")]
    #[test]
    fn output_monitors_are_not_microphones() {
        assert!(os::is_output_monitor(
            "alsa_output.usb-Focusrite.HiFi__Line__sink.monitor"
        ));
        assert!(!os::is_output_monitor(
            "alsa_input.usb-Focusrite.HiFi__Mic1__source"
        ));
    }

    /// Contre le serveur de son désigné par `PULSE_SERVER`, jamais celui de la
    /// machine : `scripts/test-microphones.sh`, qui en lance un à part avec
    /// deux micros (440 et 880 Hz), le second par défaut.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs the private audio server of scripts/test-microphones.sh"]
    fn the_chosen_microphone_is_the_one_recorded() {
        use crate::dictation::audio::{Microphone, SystemMicrophone};
        assert!(std::env::var_os("CHATONLM_TEST_MICROPHONES").is_some());

        let list = list().unwrap();
        assert_eq!(list.default_name.as_deref(), Some("Input 2"));
        let mut names: Vec<_> = list.devices.iter().map(|d| d.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Input 1", "Input 2"], "no output monitor");

        for (name, expected) in [("Input 1", 440.0), ("Input 2", 880.0)] {
            let chosen = list.devices.iter().find(|d| d.name == name).unwrap();
            let recording = SystemMicrophone.open(chosen).unwrap();
            thread::sleep(Duration::from_secs(2));
            let captured = recording.finish();
            let seconds = captured.samples.len() as f32 / captured.rate as f32;
            // Rien de gardé par le serveur à l'arrêt (fragments courts).
            assert!((1.7..2.3).contains(&seconds), "{name}: {seconds} s");
            // Passages par zéro du milieu : la fréquence, donc le bon micro,
            // sans trou ni coupure.
            let middle = &captured.samples[captured.samples.len() / 4..][..captured.rate as usize];
            let crossings = middle
                .windows(2)
                .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
                .count();
            let heard = crossings as f32 / 2.0;
            assert!((heard - expected).abs() < 5.0, "{name}: {heard} Hz");
        }
    }
}
