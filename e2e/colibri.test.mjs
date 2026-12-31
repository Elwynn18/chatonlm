// Conditions réelles : le pack Colibrì (moteur tiers, à la demande) installé
// par l'app depuis ses VRAIES archives épinglées (packaging/colibri.env),
// servies par un petit serveur HTTP local du test (`CHATONLM_COLIBRI_URL` :
// rien n'est téléchargé de GitHub), puis un vrai petit modèle (Qwen3 0.6B,
// architecture `qwen3`, celui de e2e/real-llama.test.mjs) servi par Colibrì
// dans une conversation. Archives lues dans `.tools/colibri-proof/dl` (ou
// `CHATONLM_COLIBRI_TEST_ARCHIVES`) : absentes, le test le dit et se termine
// sans échec. Un seul vrai serveur à la fois (verrou llama-real.lock).
// Sur la carte par défaut, comme l'app ; `CHATONLM_LLAMA_TEST_CPU=1` :
// processeur seulement (`--gpu none` pour Colibrì), bien plus lent.
//
// Sécurité : les programmes du pack ne sont pas signés. Le test n'en lance
// AUCUN : seule l'app le fait, par son lancement confiné (environnement vidé,
// écritures sous le dossier de données), ce que le test contrôle sur les
// processus mêmes (/proc).
//
// - Settings › General, ligne Engine, section Colibrì : « Install… », accord
//   (case à cocher), « Install » : progression vue (jauge), puis pack
//   installé et activé ; les deux archives sont venues du serveur du test ;
// - Settings › Models, carte « Engine » : le modèle y est (architecture
//   servie), choix « Colibrì » enregistré ;
// - conversation : un message tapé au clavier, réponse non vide ; le modèle
//   est servi par Colibrì (`running_models`, pastille « Colibrì » de la carte
//   « Loaded models ») ; ses processus sont des descendants de l'app, lancés
//   depuis le dossier du pack, sans variable de la session, et n'écrivent que
//   sous le dossier de données ;
// - choix « llama.cpp » : le modèle est déchargé, les processus de Colibrì
//   sont arrêtés ; l'envoi suivant est servi par llama.cpp (plus de
//   pastille) ;
// - « Remove » : section revenue à l'offre, dossier du pack effacé, carte
//   « Engine » disparue ;
// - à la fin : aucun processus lancé depuis le dossier du pack, journal de
//   Colibrì sous `<données>/logs`, rien de Colibrì hors du dossier de données
//   (HOME de la session, `colibri-logs` du vrai HOME, dossier temporaire).
// Les réponses d'un vrai modèle varient : seule leur forme est vérifiée.
import assert from "node:assert/strict";
import {
  createReadStream,
  existsSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  statSync,
} from "node:fs";
import { createServer } from "node:http";
import { userInfo } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { ROOT, descendantsOf, withApp } from "./lib/app.mjs";
import { holdRealLock, mainRootOf, startRealEngine } from "./lib/fake.mjs";
import { chordsOf, pressKeys } from "./lib/keyboard.mjs";

const binary = process.argv[2];

/** Épingles du pack (packaging/colibri.env) : `CLÉ=valeur`. */
const pins = Object.fromEntries(
  readFileSync(join(ROOT, "packaging/colibri.env"), "utf8")
    .split("\n")
    .filter((line) => /^[A-Z_0-9]+=/.test(line))
    .map((line) => [
      line.slice(0, line.indexOf("=")),
      line.slice(line.indexOf("=") + 1),
    ]),
);
const ARCHIVES = [
  {
    file: pins.COLIBRI_TERMINAL_LINUX_FILE,
    size: Number(pins.COLIBRI_TERMINAL_LINUX_SIZE),
  },
  {
    file: pins.COLIBRI_ENGINE_LINUX_FILE,
    size: Number(pins.COLIBRI_ENGINE_LINUX_SIZE),
  },
];

/** Dossier des vraies archives : variable, cet arbre, puis l'arbre principal. */
const archivesDir = [
  process.env.CHATONLM_COLIBRI_TEST_ARCHIVES,
  join(ROOT, ".tools/colibri-proof/dl"),
  join(mainRootOf(ROOT), ".tools/colibri-proof/dl"),
]
  .filter(Boolean)
  .find((dir) =>
    ARCHIVES.every(({ file, size }) => {
      const path = join(dir, file);
      return existsSync(path) && statSync(path).size === size;
    }),
  );
if (!archivesDir) {
  // Comme les autres essais réels sans leurs fichiers : dit, sans échec. Les
  // archives ne sont récupérées par aucun script (jamais réhébergées).
  console.log(
    `Archives de Colibrì ${pins.COLIBRI_VERSION} absentes (.tools/colibri-proof/dl, ou CHATONLM_COLIBRI_TEST_ARCHIVES ; ` +
      `${ARCHIVES.map(({ file }) => file).join(", ")} depuis ${pins.COLIBRI_URL}) : essai non lancé.`,
  );
  process.exit(0);
}

await holdRealLock();

const DATA = process.env.CHATONLM_DATA_DIR;
const PACK = join(DATA, "engine", "colibri");
const engine = startRealEngine(["text"]);
if (!engine) {
  throw new Error(
    "Vrai moteur ou modèle absent : scripts/build-llama-server.sh, scripts/test-llama.sh fetch",
  );
}
const MODEL = engine.ids[0];

// --- Serveur des archives : les deux fichiers épinglés, rien d'autre ;
// reprise par `Range` ; débit borné (un Mo toutes les 15 ms) pour que la
// progression se voie.
const served = [];
const server = createServer((request, response) => {
  const name = decodeURIComponent(request.url.split("?")[0]).replace(/^\//, "");
  served.push({ method: request.method, name, range: request.headers.range });
  const archive = ARCHIVES.find(({ file }) => file === name);
  if (!archive || !["GET", "HEAD"].includes(request.method)) {
    response.writeHead(404).end();
    return;
  }
  const range = /^bytes=(\d+)-$/.exec(request.headers.range ?? "");
  const start = range ? Number(range[1]) : 0;
  if (start >= archive.size) {
    response
      .writeHead(416, { "content-range": `bytes */${archive.size}` })
      .end();
    return;
  }
  response.writeHead(range ? 206 : 200, {
    "content-type": "application/octet-stream",
    "content-length": archive.size - start,
    "accept-ranges": "bytes",
    ...(range
      ? {
          "content-range": `bytes ${start}-${archive.size - 1}/${archive.size}`,
        }
      : {}),
  });
  if (request.method === "HEAD") {
    response.end();
    return;
  }
  const stream = createReadStream(join(archivesDir, name), {
    start,
    highWaterMark: 1 << 20,
  });
  stream.on("data", (chunk) => {
    stream.pause();
    response.write(chunk, () => setTimeout(() => stream.resume(), 15));
  });
  stream.on("end", () => response.end());
  stream.on("error", () => response.destroy());
  response.on("close", () => stream.destroy());
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const ARCHIVES_URL = `http://127.0.0.1:${server.address().port}/`;

async function waitUntil(check, what, timeoutMs = 10000) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() > deadline) {
      throw new Error(
        `Délai dépassé : ${typeof what === "function" ? what() : what}`,
      );
    }
    await delay(100);
  }
}

const exists = (driver, css) =>
  driver.execute("return document.querySelector(arguments[0]) !== null", [css]);

const textOf = (driver, css) =>
  driver.execute(
    "return document.querySelector(arguments[0])?.textContent ?? null",
    [css],
  );

async function showSidebar(driver) {
  if (await exists(driver, "button[aria-label='Show sidebar']")) {
    await driver.click(await driver.find("button[aria-label='Show sidebar']"));
  }
}

/** Ouvre un onglet des réglages (`general`, `models`). */
async function openSettings(driver, tab) {
  await showSidebar(driver);
  await driver.click(await driver.waitFor("nav a[href='/settings']"));
  await driver.click(await driver.waitFor(`[data-testid=settings-tab-${tab}]`));
  await driver.waitFor(
    tab === "models" ? "[data-testid=loaded-models]" : "[data-testid=settings]",
  );
}

async function toChat(driver) {
  await showSidebar(driver);
  await driver.click(await driver.waitFor("nav a[href$='/c/new']"));
  await driver.waitFor("[data-testid=new-chat]");
}

/** Clique le bouton de texte exact `label` dans `scope`. */
async function clickButton(driver, scope, label) {
  const clicked = await driver.execute(
    `const button = [...document.querySelectorAll(arguments[0] + " button")]
       .find((b) => b.textContent.trim() === arguments[1] && !b.disabled);
     button?.click();
     return Boolean(button);`,
    [scope, label],
  );
  assert.ok(clicked, `bouton « ${label} » de ${scope}`);
}

/** Montre `css` (défilement) et capture la page. */
async function shot(driver, css, name) {
  await driver.execute(
    "document.querySelector(arguments[0])?.scrollIntoView({ block: 'center' })",
    [css],
  );
  await delay(300);
  await driver.screenshot(`.tools/shots/${name}.png`);
}

const replies = (driver) =>
  driver.execute(
    "return [...document.querySelectorAll('[data-role=assistant]')].map((e) => e.textContent)",
  );

/** Tape un message au clavier et l'envoie (Entrée), puis attend la fin. */
async function ask(driver, text, count) {
  await driver.click(await driver.waitFor("textarea[aria-label='Message']"));
  await pressKeys([...chordsOf(text), "enter"]);
  await waitUntil(
    async () =>
      (await exists(driver, "button[aria-label='Stop']")) ||
      (await replies(driver)).length >= count,
    `envoi du message ${count}`,
  );
  // Fin : plus de bouton Stop pendant une seconde entière. Délai large :
  // import du modèle par Colibrì, chargement et calcul sur le processeur.
  let since = null;
  await waitUntil(
    async () => {
      if (await exists(driver, "button[aria-label='Stop']")) since = null;
      else since ??= Date.now();
      return since !== null && Date.now() - since > 1000;
    },
    `fin de la réponse ${count}`,
    600_000,
  );
  const alert = await textOf(driver, "[data-testid=chat] [role=alert]");
  assert.equal(alert, null, `erreur affichée dans la conversation : ${alert}`);
  const texts = await replies(driver);
  assert.equal(texts.length, count, "une réponse par message");
  assert.ok(texts.at(-1).trim().length > 0, "réponse vide");
  return texts.at(-1);
}

const runningModel = async (driver) =>
  (await driver.invoke("running_models")).find((m) => m.id === MODEL) ?? null;

/** Choisit le moteur du modèle dans la carte « Engine » (liste native). */
async function chooseEngine(driver, value) {
  const select = `[data-testid=model-engine][data-model='${MODEL}'] [data-testid=model-engine-select]`;
  await driver.waitFor(select);
  await driver.execute(
    `const select = document.querySelector(arguments[0]);
     select.value = arguments[1];
     select.dispatchEvent(new Event("change", { bubbles: true }));`,
    [select, value],
  );
  await waitUntil(
    async () =>
      (await driver.invoke("model_engines")).find((m) => m.model === MODEL)
        ?.engine === value,
    `moteur « ${value} » enregistré`,
    60_000,
  );
  // La liste montre le choix enregistré, de nouveau active.
  await waitUntil(
    () =>
      driver.execute(
        `const select = document.querySelector(arguments[0]);
         return select && !select.disabled && select.value === arguments[1];`,
        [select, value],
      ),
    `liste revenue sur « ${value} »`,
    60_000,
  );
  assert.equal(
    await exists(driver, "[data-testid=model-engine-error]"),
    false,
    "choix du moteur refusé",
  );
}

// --- Processus (/proc), sans rien lancer ni tuer.

const readProc = (pid, name) => {
  try {
    return readFileSync(`/proc/${pid}/${name}`, "utf8");
  } catch {
    return null;
  }
};
const exeOf = (pid) => {
  try {
    return readlinkSync(`/proc/${pid}/exe`);
  } catch {
    return null;
  }
};
const isAlive = (pid) => existsSync(`/proc/${pid}`);

/** Descendants de l'app dont le programme est un fichier du pack. */
const colibriChildren = (appPid) =>
  descendantsOf(appPid).filter((pid) => exeOf(pid)?.startsWith(`${PACK}/`));

/** Tout processus de la machine lancé depuis le dossier du pack de cet essai. */
function packProcesses() {
  const found = [];
  for (const entry of readdirSync("/proc")) {
    if (!/^\d+$/.test(entry)) continue;
    const exe = exeOf(entry);
    const line = readProc(entry, "cmdline")?.replaceAll("\0", " ") ?? "";
    if (exe?.startsWith(`${PACK}/`) || line.includes(`${PACK}/`)) {
      found.push(`${entry}: ${line.trim()}`);
    }
  }
  return found;
}

/** Variables de la session qu'un processus de Colibrì ne doit pas recevoir. */
const LEAKED = [
  "CHATONLM_DATA_DIR",
  "CHATONLM_COLIBRI_URL",
  "CHATONLM_E2E_SESSION",
  "TAURI_WEBDRIVER_PORT",
  "DBUS_SESSION_BUS_ADDRESS",
  "WAYLAND_DISPLAY",
  "XDG_RUNTIME_DIR",
  "XDG_STATE_HOME",
];
/** Dossiers de l'environnement de Colibrì : tous sous le dossier du pack. */
const CONFINED = [
  "HOME",
  "TMPDIR",
  "XDG_CACHE_HOME",
  "XDG_CONFIG_HOME",
  "XDG_DATA_HOME",
];

/**
 * Confinement d'un processus de Colibrì, lu dans /proc : environnement (rien
 * de la session, dossiers sous le pack), dossier courant, et fichiers
 * ordinaires ouverts en écriture (sous le dossier de données).
 */
function confinement(pid) {
  const problems = [];
  const environ = readProc(pid, "environ");
  if (environ === null) return { problems: ["processus disparu"], keys: [] };
  const env = Object.fromEntries(
    environ
      .split("\0")
      .filter(Boolean)
      .map((entry) => [
        entry.slice(0, entry.indexOf("=")),
        entry.slice(entry.indexOf("=") + 1),
      ]),
  );
  for (const key of LEAKED) {
    if (key in env) problems.push(`variable de la session : ${key}`);
  }
  for (const key of CONFINED) {
    if (!env[key]?.startsWith(`${PACK}/`)) {
      problems.push(`${key}=${env[key]} hors du pack`);
    }
  }
  try {
    const cwd = readlinkSync(`/proc/${pid}/cwd`);
    if (!cwd.startsWith(`${DATA}/`)) problems.push(`dossier courant ${cwd}`);
  } catch {
    // Terminé entre-temps.
  }
  let fds;
  try {
    fds = readdirSync(`/proc/${pid}/fd`);
  } catch {
    // Terminé entre-temps.
    fds = [];
  }
  for (const fd of fds) {
    let target;
    try {
      target = readlinkSync(`/proc/${pid}/fd/${fd}`);
    } catch {
      continue;
    }
    // Tubes, sockets, périphériques, mémoire anonyme (`/memfd:…`, tampons
    // du pilote graphique) : pas des fichiers du disque.
    if (
      !target.startsWith("/") ||
      target.startsWith("/dev/") ||
      target.startsWith("/memfd:")
    ) {
      continue;
    }
    const flags = /^flags:\s+(\d+)/m.exec(
      readProc(pid, `fdinfo/${fd}`) ?? "",
    )?.[1];
    // O_WRONLY (1) ou O_RDWR (2).
    const writable = flags !== undefined && (parseInt(flags, 8) & 3) !== 0;
    if (writable && !target.startsWith(`${DATA}/`)) {
      problems.push(`écriture ouverte hors des données : ${target}`);
    }
  }
  return { problems, keys: Object.keys(env).sort() };
}

// --- Traces de Colibrì hors du dossier de données.

/** Chemins de `dir` dont le nom évoque Colibrì (parcours borné). */
function colibriNames(dir, depth = 4) {
  const found = [];
  let entries;
  try {
    entries = readdirSync(dir, { withFileTypes: true });
  } catch {
    return found;
  }
  for (const entry of entries) {
    const path = join(dir, entry.name);
    if (/coli/i.test(entry.name)) found.push(path);
    if (entry.isDirectory() && depth > 0) {
      found.push(...colibriNames(path, depth - 1));
    }
  }
  return found;
}
/** Le vrai HOME du compte (passwd), où Colibrì écrit d'habitude ses journaux. */
const realHomeLogs = join(userInfo().homedir, "colibri-logs");
const outside = () => ({
  home: colibriNames(process.env.HOME).sort(),
  tmp: colibriNames(process.env.TMPDIR ?? "/tmp", 0).sort(),
  realHomeLogs: existsSync(realHomeLogs),
});
const outsideBefore = outside();

let colibriPids = [];
try {
  await withApp(
    binary,
    {
      name: "colibri",
      env: { ...engine.env, CHATONLM_COLIBRI_URL: ARCHIVES_URL },
    },
    async (driver, app) => {
      await driver.waitFor("[data-testid=new-chat]");

      // --- b. Installation du pack par la section Colibrì.
      await openSettings(driver, "general");
      await driver.waitFor("[data-testid=engine-colibri]", {
        timeoutMs: 30000,
      });
      const before = await driver.invoke("colibri_status");
      assert.equal(before.supported, true);
      assert.equal(before.phase, "absent");
      assert.equal(before.version, pins.COLIBRI_VERSION);
      assert.equal(
        before.downloadBytes,
        ARCHIVES.reduce((sum, { size }) => sum + size, 0),
      );
      assert.equal(existsSync(join(PACK, "current")), false);
      await driver.execute(
        `window.__colibriSeen = { progress: false, bar: false, verifying: false };
         new MutationObserver(() => {
           const seen = window.__colibriSeen;
           const block = document.querySelector("[data-testid=engine-colibri-progress]");
           if (block) seen.progress = true;
           if (block?.querySelector("[role=progressbar]")) seen.bar = true;
           if (block && !block.querySelector("[role=progressbar]")) seen.verifying = true;
         }).observe(document.body, { subtree: true, childList: true, characterData: true });`,
      );
      await driver.click(
        await driver.waitFor("[data-testid=engine-colibri-download]"),
      );
      // Accord : « Install » reste éteint tant que la case n'est pas cochée.
      const consent = "[data-testid=engine-colibri-consent]";
      await driver.waitFor(consent);
      assert.equal(
        await driver.execute(
          `return [...document.querySelectorAll(arguments[0] + " button")]
             .find((b) => b.textContent.trim() === "Install").disabled`,
          [consent],
        ),
        true,
        "« Install » éteint avant l'accord",
      );
      assert.equal(served.length, 0, "rien demandé avant l'accord");
      await driver.click(await driver.find(`${consent} input[type=checkbox]`));
      await clickButton(driver, consent, "Install");
      // Téléchargement, vérification des empreintes, extraction (disque
      // lent : délai large), puis pack installé et activé.
      await waitUntil(
        async () => {
          const status = await driver.invoke("colibri_status");
          assert.equal(
            status.error,
            null,
            `installation en échec : ${status.error} ${status.errorDetail}`,
          );
          return status.phase === "installed";
        },
        "pack Colibrì installé",
        600_000,
      );
      const state = await waitUntil(
        () => textOf(driver, "[data-testid=engine-colibri-state]"),
        "état « installé » montré",
      );
      assert.match(
        state,
        new RegExp(
          `^On: .+ Version ${pins.COLIBRI_VERSION.replaceAll(".", "\\.")} installed \\(.+\\)\\.$`,
        ),
      );
      const seen = await driver.execute("return window.__colibriSeen");
      assert.equal(seen.progress, true, "progression montrée");
      assert.equal(seen.bar, true, "jauge du téléchargement montrée");
      assert.equal(seen.verifying, true, "« Checking and installing… » montré");
      const installed = await driver.invoke("colibri_status");
      assert.equal(installed.enabled, true);
      assert.equal(installed.active, true);
      assert.ok(installed.installedBytes > 100 * 2 ** 20, "taille du pack");
      // Les deux archives, du serveur du test, et rien d'autre.
      assert.deepEqual(
        [...new Set(served.map((request) => request.name))].sort(),
        ARCHIVES.map(({ file }) => file).sort(),
      );
      // Rien du pack n'a été lancé par l'installation.
      assert.deepEqual(packProcesses(), []);
      await shot(driver, "[data-testid=engine-colibri]", "colibri-installed");

      // --- c. Carte « Engine » de l'onglet Models : Colibrì pour le modèle.
      await openSettings(driver, "models");
      await driver.waitFor("[data-testid=model-engines]");
      assert.deepEqual(await driver.invoke("model_engines"), [
        { model: MODEL, engine: "auto" },
      ]);
      await chooseEngine(driver, "colibri");
      await shot(
        driver,
        "[data-testid=model-engines]",
        "colibri-engine-choice",
      );

      // --- d. Conversation servie par Colibrì.
      await toChat(driver);
      await driver.click(await driver.find("[title='Select model']"));
      await waitUntil(
        () =>
          driver.execute(
            `const option = [...document.querySelectorAll("[role=option]")]
               .find((o) => o.dataset.modelId === arguments[0]);
             option?.click();
             return Boolean(option);`,
            [MODEL],
          ),
        `${MODEL} dans le sélecteur`,
      );
      await waitUntil(
        async () =>
          (await driver.invoke("get_settings")).selectedModel === MODEL,
        `${MODEL} enregistré`,
      );
      const first = await ask(
        driver,
        "Name the color of the sky in one short sentence.",
        1,
      );
      console.log(`  Colibrì (${MODEL}) : ${JSON.stringify(first)}`);
      const byColibri = await runningModel(driver);
      assert.equal(byColibri?.servedBy, "colibri", JSON.stringify(byColibri));
      assert.deepEqual(await driver.invoke("colibri_failures"), []);
      // Ses processus : descendants de l'app, programmes du pack, confinés.
      colibriPids = colibriChildren(app.pid);
      assert.ok(colibriPids.length > 0, "processus de Colibrì sous l'app");
      for (const pid of colibriPids) {
        const { problems, keys } = confinement(pid);
        console.log(
          `  processus ${pid} (${exeOf(pid)?.slice(PACK.length + 1)}) : ${keys.join(" ")}`,
        );
        assert.deepEqual(problems, [], `confinement du processus ${pid}`);
      }
      // Pastille « Colibrì » de la carte « Loaded models ».
      await openSettings(driver, "models");
      const row = `[data-testid=loaded-model][data-model='${MODEL}']`;
      await driver.waitFor(row);
      assert.equal(
        await textOf(driver, `${row} [data-testid=served-by-colibri]`),
        "Colibrì",
      );
      await shot(driver, row, "colibri-loaded");

      // --- e. Retour à llama.cpp : déchargé, puis servi par llama.cpp.
      await chooseEngine(driver, "llama");
      await waitUntil(
        async () => (await runningModel(driver)) === null,
        "modèle déchargé au changement de moteur",
        60_000,
      );
      await waitUntil(
        () => !colibriPids.some(isAlive) && packProcesses().length === 0,
        () => `processus de Colibrì arrêtés (${packProcesses().join(" ; ")})`,
        60_000,
      );
      await waitUntil(
        async () => !(await exists(driver, row)),
        "ligne du modèle retirée",
      );
      // La conversation se rouvre par la barre latérale (la plus récente).
      await showSidebar(driver);
      const chatId = (await driver.invoke("list_chats"))[0].id;
      await driver.click(await driver.waitFor(`nav a[href$='/c/${chatId}']`));
      await waitUntil(
        async () => (await replies(driver)).length === 1,
        "conversation rouverte",
      );
      const second = await ask(
        driver,
        "Now name the color of grass in one short sentence.",
        2,
      );
      console.log(`  llama.cpp (${MODEL}) : ${JSON.stringify(second)}`);
      const byLlama = await runningModel(driver);
      assert.equal(byLlama?.servedBy, "llamaCpp", JSON.stringify(byLlama));
      assert.deepEqual(colibriChildren(app.pid), []);
      await openSettings(driver, "models");
      await driver.waitFor(row);
      assert.equal(
        await exists(driver, `${row} [data-testid=served-by-colibri]`),
        false,
        "plus de pastille Colibrì",
      );
      const chat = await driver.invoke("get_chat", { id: chatId });
      assert.deepEqual(
        chat.messages.map((m) => m.role),
        ["user", "assistant", "user", "assistant"],
      );

      // --- f. Retrait du pack.
      await openSettings(driver, "general");
      const section = "[data-testid=engine-colibri]";
      await driver.waitFor("[data-testid=engine-colibri-state]");
      await clickButton(driver, section, "Remove");
      await waitUntil(
        async () => (await driver.invoke("colibri_status")).phase === "absent",
        "pack retiré",
        300_000,
      );
      await driver.waitFor("[data-testid=engine-colibri-offer]");
      await driver.waitFor("[data-testid=engine-colibri-download]");
      const removed = await driver.invoke("colibri_status");
      assert.equal(removed.error, null);
      assert.equal(removed.installedBytes, null);
      assert.equal(removed.active, false);
      assert.equal(existsSync(PACK), false, `${PACK} effacé`);
      await openSettings(driver, "models");
      await waitUntil(
        async () => !(await exists(driver, "[data-testid=model-engines]")),
        "carte « Engine » disparue",
      );
      // Le modèle chargé par llama.cpp n'est pas touché par le retrait.
      assert.equal((await runningModel(driver))?.servedBy, "llamaCpp");
      await driver.invoke("unload_model", { model: MODEL });

      // --- g. Plus aucun processus du pack ; journal de Colibrì gardé.
      assert.deepEqual(packProcesses(), []);
      const logs = readdirSync(join(DATA, "logs")).filter((name) =>
        name.startsWith("colibri-"),
      );
      assert.ok(logs.length > 0, "journal de Colibrì sous <données>/logs");
      assert.ok(
        logs.some((name) =>
          readFileSync(join(DATA, "logs", name), "utf8").includes(
            "listening on",
          ),
        ),
        "le journal dit le serveur prêt",
      );
    },
  );
} finally {
  server.close();
  server.closeAllConnections();
}

// --- g (suite), app fermée : rien ne reste, rien hors du dossier de données.
assert.deepEqual(
  colibriPids.filter(isAlive),
  [],
  "processus de Colibrì après la fermeture",
);
assert.deepEqual(packProcesses(), []);
assert.deepEqual(
  outside(),
  outsideBefore,
  "traces de Colibrì hors du dossier de données",
);
console.log("colibri : OK");
