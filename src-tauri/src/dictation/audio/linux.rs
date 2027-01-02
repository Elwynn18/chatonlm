//! Micro et sortie sous Linux : cpal sur ALSA (donc PipeWire par
//! pipewire-alsa). L'ouverture répond toujours, et un changement de
//! périphérique est suivi par PipeWire sans que le flux le voie.
//!
//! Un micro choisi dans les réglages passe par le serveur de son lui-même
//! (protocole de PulseAudio, que PipeWire parle aussi) : ALSA n'en montre que
//! l'entrée par défaut, et l'ouverture directe d'une carte la disputerait au
//! serveur.

use std::time::Duration;

/// Attente de l'ouverture d'un périphérique par son fil : sans limite.
pub(crate) const OPEN_WAIT: Option<Duration> = None;

/// Hôte de l'entrée et de la sortie par défaut : toujours ALSA (avec sa
/// fonctionnalité `pulseaudio`, `cpal::default_host` changerait de chemin).
pub(crate) fn default_host() -> cpal::Host {
    cpal::host_from_id(cpal::HostId::Alsa).unwrap_or_else(|_| cpal::default_host())
}

/// Hôte qui nomme chaque micro ; `None` sans serveur de son joignable.
pub(crate) fn named_host() -> Option<cpal::Host> {
    cpal::host_from_id(cpal::HostId::PulseAudio).ok()
}

/// Vrai pour le retour d'une sortie, que le serveur compte comme une entrée.
pub(crate) fn is_output_monitor(id: &str) -> bool {
    id.ends_with(".monitor")
}

/// Blocs d'un micro choisi : 20 ms. Par défaut, le serveur en garde jusqu'à
/// deux secondes avant de les rendre : fin de la dictée perdue, mode vocal
/// inutilisable.
pub(crate) fn named_buffer(rate: u32) -> cpal::BufferSize {
    cpal::BufferSize::Fixed((rate / 50).max(1))
}

/// Vrai si `error` est un refus du système à expliquer à l'utilisateur :
/// jamais ici (l'erreur d'ALSA est montrée telle quelle).
pub(crate) fn blocked(_error: &cpal::Error) -> bool {
    false
}

/// Vrai si le micro est à rouvrir après cette erreur du flux : jamais ici.
pub(crate) fn reopens(_kind: cpal::ErrorKind) -> bool {
    false
}
