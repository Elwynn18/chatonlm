#!/usr/bin/env bash
# Essai réel du choix du micro (src-tauri/src/dictation/microphones.rs) : un
# serveur de son à part (PipeWire, WirePlumber sans matériel, pipewire-pulse),
# dans son propre bus et ses propres dossiers, avec deux micros virtuels qui
# jouent 440 et 880 Hz. Ni le serveur de son ni les appareils de la machine ne
# sont touchés, rien n'est joué ni enregistré pour de vrai. Une dizaine de
# secondes, compilation à part.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [ "${1:-}" != --inside ]; then
  # shellcheck source=../activate.sh
  source "$root/activate.sh"
  for tool in pipewire wireplumber pipewire-pulse pactl pw-play ffmpeg dbus-run-session; do
    command -v "$tool" >/dev/null || { echo "Outil absent : $tool" >&2; exit 2; }
  done
  cargo test --manifest-path "$root/src-tauri/Cargo.toml" --locked -p chatonlm --lib --no-run
  # Sockets hors du vrai /run/user : un client mal réglé échoue.
  work="$(mktemp -d /tmp/chatonlm-microphones.XXXXXX)"
  trap 'rm -rf "$work"' EXIT
  mkdir -m 700 "$work/run"
  mkdir "$work/home"
  env -u PULSE_SERVER -u PIPEWIRE_REMOTE -u PIPEWIRE_RUNTIME_DIR -u DISPLAY -u WAYLAND_DISPLAY \
    -u XDG_CONFIG_HOME -u XDG_STATE_HOME -u XDG_DATA_HOME -u XDG_CACHE_HOME \
    HOME="$work/home" XDG_RUNTIME_DIR="$work/run" CHATONLM_TEST_WORK="$work" \
    dbus-run-session -- "${BASH_SOURCE[0]}" --inside
  exit
fi

work="$CHATONLM_TEST_WORK"
case "$XDG_RUNTIME_DIR" in "$work"/*) ;; *) echo "Serveur de son non isolé." >&2; exit 2 ;; esac
export PULSE_SERVER="unix:$XDG_RUNTIME_DIR/pulse/native"
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true; wait 2>/dev/null || true' EXIT

wait_for() {
  for _ in $(seq 50); do
    if "$@" >/dev/null 2>&1; then return; fi
    sleep 0.1
  done
  echo "Sans réponse : $*" >&2
  tail -n 20 "$work"/*.log >&2
  exit 1
}

pipewire >"$work/pipewire.log" 2>&1 & pids+=($!)
wait_for test -S "$XDG_RUNTIME_DIR/pipewire-0"
# « policy » : liens et entrée par défaut, aucun appareil de la machine.
wireplumber -p policy >"$work/wireplumber.log" 2>&1 & pids+=($!)
pipewire-pulse >"$work/pulse.log" 2>&1 & pids+=($!)
wait_for pactl info

# Une sortie ordinaire : son retour (« .monitor ») ne doit pas être listé.
pactl load-module module-null-sink sink_name=speakers >/dev/null
for number in 1 2; do
  pactl load-module module-null-sink sink_name="tone$number" >/dev/null
  pactl load-module module-remap-source master="tone$number.monitor" source_name="input$number" \
    channels=1 channel_map=mono "source_properties=device.description=\"Input\ $number\"" >/dev/null
  ffmpeg -loglevel error -f lavfi -i "sine=frequency=$((440 * number)):sample_rate=48000:duration=40" \
    -ac 2 "$work/$number.wav"
  pw-play --target "tone$number" "$work/$number.wav" >"$work/play$number.log" 2>&1 & pids+=($!)
done
wait_for pactl set-default-source input2
sleep 1
pactl list short sources

cd "$root"
CHATONLM_TEST_MICROPHONES=1 cargo test --manifest-path src-tauri/Cargo.toml --locked -p chatonlm --lib \
  -- --ignored --exact dictation::microphones::tests::the_chosen_microphone_is_the_one_recorded
