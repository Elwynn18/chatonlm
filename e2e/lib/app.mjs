// Lancement de l'app réelle pour un test : environnement choisi par le test,
// serveur WebDriver sur un port libre, journal dans .tools/logs/.
import { spawn } from "node:child_process";
import { openSync, readFileSync, readdirSync } from "node:fs";
import { createServer } from "node:net";
import { fileURLToPath } from "node:url";
import { WebDriver } from "./webdriver.mjs";

/** Racine du dépôt. */
export const ROOT = fileURLToPath(new URL("../../", import.meta.url));

/**
 * Faux `llama-server` (crate fake-llama, construit par scripts/e2e-build.sh) :
 * moteur de texte imposé à l'app par défaut (`CHATONLM_LLAMA_SERVER_BIN`) ;
 * un test du vrai moteur donne le sien (e2e/lib/fake.mjs, `startRealEngine`).
 */
export const FAKE_LLAMA = `${ROOT}.tools/e2e-target/debug/fake-llama`;

/** Variables de l'environnement du développeur à ne pas transmettre. */
const DROPPED_ENV = [
  // Ollama de la machine (reprise de ses modèles) : jamais celui du
  // développeur ; un test de la reprise donne ses dossiers.
  "OLLAMA_HOST",
  "OLLAMA_MODELS",
  // Moteur de texte : binaire, modèles inscrits au démarrage et réglages du
  // faux, donnés par le test (e2e/lib/fake.mjs, `startEngine`) ; variables
  // de llama.cpp et des essais Rust du vrai moteur.
  "CHATONLM_LLAMA_SERVER_BIN",
  "CHATONLM_E2E_MODELS",
  "FAKE_LLAMA_MODE",
  "FAKE_LLAMA_LOAD_MS",
  "FAKE_LLAMA_STOP_MS",
  "FAKE_LLAMA_REGISTRY",
  "LLAMA_CACHE",
  "LLAMA_ARG_API_KEY_FILE",
  "LLAMA_API_KEY",
  "CHATONLM_LLAMA_TEST_BIN",
  "CHATONLM_LLAMA_TEST_MODELS",
  "CHATONLM_LLAMA_TEST_CPU",
  // Pack NVIDIA : clé de manifeste et preuves des essais Rust.
  "CHATONLM_CUDA_PUBKEY",
  "CHATONLM_CUDA_PROOF_DIR",
  "CHATONLM_CUDA_PROOF_VERSION",
  // Outils de la Transcription (yt-dlp, Deno) : clé d'essai des sommes,
  // donnée par un test qui se sert du faux GitHub (fake-services github).
  "CHATONLM_TOOLS_PUBKEY",
  // Processeur seulement (builds d'essai) : donné par `startRealEngine`
  // quand `CHATONLM_LLAMA_TEST_CPU=1`.
  "CHATONLM_LLAMA_CPU_ONLY",
  "CHATONLM_SEED_DEMO",
  "CHATONLM_E2E_HOST_FACTS",
  // Moteur d'images (binaire de .tools/runtimes ou faux fake-sd-server) :
  // de même, donné par le test qui s'en sert.
  "CHATONLM_SD_SERVER_BIN",
  "CHATONLM_HF_URL",
  "CHATONLM_HF_STATUS_URL",
  "CHATONLM_E2E_HARDWARE",
  "CHATONLM_E2E_MICROPHONE",
  "CHATONLM_E2E_MICROPHONES",
  "CHATONLM_E2E_SETUP_DELAY_MS",
  "CHATONLM_SPEECH_MODELS_URL",
  "CHATONLM_VOICE_MODELS_URL",
  "CHATONLM_E2E_AUDIO_OUT",
  // Serveur des mises à jour (builds e2e) : un test qui s'en sert le donne
  // lui-même.
  "CHATONLM_UPDATE_URL",
  // Mode conversation vocale : faux micro et mesures, donnés par un test qui
  // s'en sert.
  "CHATONLM_E2E_VOICE_MIC",
  "CHATONLM_VOICE_TIMINGS",
  // Atelier : déroulé écrit à la place du pipeline, donné par un test qui
  // s'en sert (e2e/workshop.test.mjs).
  "CHATONLM_E2E_WORKSHOP",
  // Easy Link : messageries, données par un test qui s'en sert (faux
  // serveurs).
  "CHATONLM_TELEGRAM_URL",
  "CHATONLM_DISCORD_URL",
  // Signaler un bug : service du site, donné par un test qui s'en sert.
  "CHATONLM_REPORT_URL",
  // Moteurs de la recherche web, fournisseurs des modèles distants : donnés
  // par un test qui s'en sert.
  "CHATONLM_DUCKDUCKGO_URL",
  "CHATONLM_BRAVE_URL",
  "CHATONLM_MOJEEK_URL",
  "CHATONLM_REMOTE_URL",
];

/**
 * Machine du serveur imposée par défaut (ModelHub : pastilles de place,
 * rubrique « Best for your machine ») : un GPU de 24 Gio, 32 Gio de RAM, pour
 * des essais identiques sur toute machine (sans lancer nvidia-smi). Un test la
 * remplace par `env.CHATONLM_E2E_HARDWARE` (JSON d'un `HubHardware` sans
 * `context`, ou `none` : serveur jugé distant).
 */
export const E2E_HARDWARE = JSON.stringify({
  gpus: [
    {
      name: "NVIDIA GeForce RTX 3090",
      vramTotal: 24 * 2 ** 30,
      vramFree: 22 * 2 ** 30,
    },
  ],
  ramTotal: 32 * 2 ** 30,
  ramAvailable: 24 * 2 ** 30,
});

/** Un port TCP libre sur 127.0.0.1 (rien n'y écoute au retour). */
export function freePort() {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Vrai si `promise` se termine dans le délai. */
const settlesWithin = (promise, ms) =>
  Promise.race([promise.then(() => true), delay(ms).then(() => false)]);

/** Descendants d'un processus (processus de WebKit), d'après /proc. */
export function descendantsOf(root) {
  const children = new Map();
  for (const entry of readdirSync("/proc")) {
    if (!/^\d+$/.test(entry)) continue;
    try {
      const stat = readFileSync(`/proc/${entry}/stat`, "utf8");
      // Le nom du programme, entre parenthèses, peut contenir des espaces.
      const ppid = Number(stat.slice(stat.lastIndexOf(")") + 2).split(" ")[1]);
      if (!children.has(ppid)) children.set(ppid, []);
      children.get(ppid).push(Number(entry));
    } catch {
      // Processus terminé entre-temps.
    }
  }
  const found = [];
  const pending = [root];
  while (pending.length > 0) {
    for (const child of children.get(pending.pop()) ?? []) {
      found.push(child);
      pending.push(child);
    }
  }
  return found;
}

const isAlive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

/**
 * Ferme l'app comme un utilisateur (fermeture de la fenêtre, ou commande
 * `quit_app` comme Ctrl+Q si `quit` vaut "command"), avec SIGTERM puis SIGKILL
 * en dernier recours. Ses processus WebKit sont ensuite attendus, puis tués
 * s'ils traînent : arrêtée brutalement, l'app peut laisser un WebKitWebProcess
 * dont le thread de rendu GPU ne finit pas (NVIDIA).
 */
async function shutDown(app, exited, driver, quit, name) {
  const helpers = descendantsOf(app.pid);
  if (quit === "command") {
    // Sans attendre la réponse : l'app se termine pendant l'appel.
    await driver
      .execute("window.__TAURI_INTERNALS__.invoke('quit_app'); return true")
      .catch(() => {});
  } else {
    // Le plugin WebDriver détruit la fenêtre (sans CloseRequested) : l'app
    // quitte même quand une zone de notification la garderait.
    await driver.closeWindow().catch(() => {});
  }
  if (!(await settlesWithin(exited, 5000))) {
    app.kill("SIGTERM");
    if (!(await settlesWithin(exited, 3000))) {
      app.kill("SIGKILL");
      await exited;
    }
  }
  for (let i = 0; i < 30 && helpers.some(isAlive); i++) await delay(100);
  for (const pid of helpers.filter(isAlive)) {
    let program = "?";
    try {
      program = readFileSync(`/proc/${pid}/cmdline`, "utf8").split("\0")[0];
    } catch {
      // Terminé entre-temps.
    }
    console.error(
      `Processus de l'app encore actif 3 s après sa fin, tué : ${pid} (${program}, ${name})`,
    );
    try {
      process.kill(pid, "SIGKILL");
    } catch {
      // Déjà terminé.
    }
  }
}

/**
 * Lance l'app, ouvre une session WebDriver, exécute `fn(driver, app)`, puis
 * ferme tout. Échoue si la fenêtre a été affichée par le filet de secours du
 * backend plutôt que par le frontend. Options : `args` (arguments de l'app,
 * ex. ["--dictate"]), `quit` ("window" par défaut, ou "command" : fermeture
 * par la commande `quit_app`, comme Ctrl+Q ou « Quit ChatonLM » du menu de la
 * zone de notification). `app` donne `exited` (promesse du code de sortie)
 * et `pid`, pour un test qui fait quitter l'app lui-même.
 */
export async function withApp(
  binary,
  { name, env = {}, args = [], quit = "window" },
  fn,
) {
  const log = `${ROOT}.tools/logs/e2e-${name}.log`;
  const port = await freePort();
  const output = openSync(log, "w");
  const inherited = { ...process.env };
  for (const key of DROPPED_ENV) delete inherited[key];
  const app = spawn(binary, args, {
    env: {
      ...inherited,
      // Moteur de texte : le faux binaire, sans modèle ; un test qui envoie
      // des messages inscrit les siens (`startEngine`, qui donne aussi
      // `CHATONLM_E2E_MODELS`), ou donne le vrai moteur (`startRealEngine`).
      CHATONLM_LLAMA_SERVER_BIN: FAKE_LLAMA,
      // Reprise des modèles d'Ollama : aucun dossier de l'Ollama de la machine
      // (ni service interrogé, ni ~/.ollama lu) ; un test de la reprise donne
      // les siens (séparés comme PATH).
      CHATONLM_OLLAMA_MACHINE_DIRS: "",
      // Hugging Face et sa page d'état fermés (ModelHub hors ligne) ; un test
      // du ModelHub donne l'adresse du faux Hugging Face (startFakeHf) aux
      // deux.
      CHATONLM_HF_URL: "http://127.0.0.1:1",
      CHATONLM_HF_STATUS_URL: "http://127.0.0.1:1",
      CHATONLM_E2E_HARDWARE: E2E_HARDWARE,
      // Modèles de transcription (Hugging Face) fermés ; un test de la
      // dictée copie un modèle dans le dossier des données.
      CHATONLM_SPEECH_MODELS_URL: "http://127.0.0.1:1",
      // Voix de la lecture à voix haute (release GitHub, Hugging Face)
      // fermées ; un test de la lecture lie les voix de .tools/voice-models
      // dans le dossier des données. Sortie audio factice : la session de
      // test n'a pas de carte son.
      CHATONLM_VOICE_MODELS_URL: "http://127.0.0.1:1",
      CHATONLM_E2E_AUDIO_OUT: "null",
      // Mode conversation vocale sans micro : jamais celui de la machine ; un
      // test du mode vocal donne son faux micro (liste de WAV en JSON).
      CHATONLM_E2E_VOICE_MIC: "none",
      // Easy Link : Telegram et Discord fermés (aucun jeton ne part vers les
      // vraies messageries) ; un test d'Easy Link donne ses faux serveurs
      // (startFakeMessenger).
      CHATONLM_TELEGRAM_URL: "http://127.0.0.1:1",
      CHATONLM_DISCORD_URL: "http://127.0.0.1:1",
      // Signaler un bug : chatonlm.com fermé (aucun signalement d'essai ne
      // part vers la vraie boîte).
      CHATONLM_REPORT_URL: "http://127.0.0.1:1",
      // Moteurs de la recherche web (DuckDuckGo, Brave, Mojeek) fermés : la
      // recherche part de la machine, jamais vers un vrai moteur ; un test
      // qui s'en sert donne ses faux (startFakeSearch). Fournisseurs des
      // modèles distants fermés aussi (ollama.com, OpenRouter, Mistral).
      CHATONLM_DUCKDUCKGO_URL: "http://127.0.0.1:1",
      CHATONLM_BRAVE_URL: "http://127.0.0.1:1",
      CHATONLM_MOJEEK_URL: "http://127.0.0.1:1",
      // Pack NVIDIA (CUDA) : notre Release et les fichiers de NVIDIA fermés ;
      // clé du manifeste celle de l'app (variable retirée ci-dessus).
      CHATONLM_CUDA_PACK_URL: "http://127.0.0.1:1",
      CHATONLM_NVIDIA_REDIST_URL: "http://127.0.0.1:1",
      CHATONLM_CUDA_QUEUE_URL: "http://127.0.0.1:1",
      // Pack Colibrì : la Release de son auteur fermée (rien n'est
      // téléchargé de GitHub) ; un test du pack donne son faux serveur.
      CHATONLM_COLIBRI_URL: "http://127.0.0.1:1",
      // Outils de la Transcription : Releases de yt-dlp et de Deno fermées
      // (rien n'est téléchargé de GitHub) ; un test de la Transcription
      // donne le faux GitHub (fake-services github).
      CHATONLM_YTDLP_RELEASES_URL: "http://127.0.0.1:1",
      CHATONLM_DENO_RELEASES_URL: "http://127.0.0.1:1",
      CHATONLM_TOOLS_QUEUE_URL: "http://127.0.0.1:1",
      CHATONLM_REMOTE_URL: "http://127.0.0.1:1",
      // Interface en anglais (langue « System » des essais), quelle que soit
      // la langue du bureau du développeur ; un test des langues donne la
      // sienne (LANG, LANGUAGE).
      LANG: "en_US.UTF-8",
      LANGUAGE: "",
      LC_ALL: "",
      LC_MESSAGES: "",
      // Premier démarrage (langue, présentation de l'app) passé : chaque
      // essai part de données neuves et le verrait. L'essai qui le regarde
      // donne une valeur vide.
      CHATONLM_ONBOARDING: "skip",
      ...env,
      TAURI_WEBDRIVER_PORT: String(port),
    },
    stdio: ["ignore", output, output],
  });
  // Code de sortie, ou nom du signal qui a arrêté l'app.
  const exited = new Promise((resolve) => {
    app.once("exit", (code, signal) => resolve(code ?? signal));
    app.once("error", () => resolve(null));
  });
  const crashed = exited.then((code) => {
    throw new Error(`L'app s'est arrêtée (code ${code}) ; voir ${log}`);
  });
  crashed.catch(() => {});

  const driver = new WebDriver(port);
  try {
    await Promise.race([driver.start(), crashed]);
    await fn(driver, { exited, pid: app.pid });
  } catch (error) {
    // Une demande au pilote refusée (« fetch failed ») ne dit pas pourquoi :
    // l'arrêt de l'app, s'il a eu lieu, est ajouté au message.
    const code = await Promise.race([exited, delay(500).then(() => undefined)]);
    if (
      code !== undefined &&
      error instanceof Error &&
      !error.message.startsWith("L'app s'est arrêtée")
    ) {
      error.message += ` (l'app s'est arrêtée, code ${code} ; voir ${log})`;
    }
    throw error;
  } finally {
    await shutDown(app, exited, driver, quit, name);
  }
  if (readFileSync(log, "utf8").includes("startup fallback")) {
    throw new Error(`Fenêtre affichée par le filet de secours ; voir ${log}`);
  }
}
