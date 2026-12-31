// Onglet « Models » des réglages face au simulateur : durée avant
// déchargement (curseur), préchargement (interrupteur), modèles en mémoire
// (résumé, détails, Unload, Unload all), chargement d'un modèle installé,
// erreurs, relecture toutes les 2 s tant que l'onglet est affiché ; pastille
// « Colibrì » du modèle que le pack sert, moteur choisi par modèle.

import {
  act,
  configure,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ColibriStatus } from "@/bindings/ColibriStatus";
import type { Settings } from "@/bindings/Settings";
import type { SettingsPatch } from "@/bindings/SettingsPatch";
import { forgetPreloads } from "@/hooks/usePreloadModel";
import { machineMemoryKey } from "@/hooks/useMachineMemory";
import { runningModelsKey } from "@/hooks/useRunningModels";
import { setLanguage } from "@/i18n";
import { colibriStatusKey } from "@/lib/engine";
import {
  type FakeBackend,
  fakeBackend,
  RUNNING_SIZE,
  runningModel,
} from "@/test/backend";
import { untranslatedTexts, usePseudoLanguage } from "@/test/i18n";
import { renderApp } from "@/test/renderApp";
import { installSimulator, type Simulator } from "@/test/simulator";

configure({ asyncUtilTimeout: 5000 });
vi.setConfig({ testTimeout: 30_000 });

afterEach(() => {
  forgetPreloads();
});

const KEEP_DESCRIPTION =
  "How long a model stays in memory after its last use. Default: 5 minutes. A model larger than this computer's memory stays 30 minutes by default.";
const PRELOAD_DESCRIPTION =
  "Load the model selected in the chat as soon as you choose it and when ChatonLM starts, so your first message doesn't wait.";

const MINUTE = 60_000;

/** Onglet Models affiché, après `prepare` du faux backend. */
function setup(
  prepare: (backend: FakeBackend) => void = () => {},
  settings: Partial<Settings> = {},
) {
  const simulator = installSimulator();
  const backend = fakeBackend(simulator, {
    models: ["qwen3:0.6b", "qwen3.5:0.8b", "gemma3:270m"],
  });
  Object.assign(backend.settings, settings);
  prepare(backend);
  const app = renderApp("/settings?section=models");
  return { simulator, backend, app };
}

/** Promesse tenue par le test. */
function deferred() {
  let resolve: () => void = () => {};
  let reject: (error: unknown) => void = () => {};
  const promise = new Promise<null>((ok, fail) => {
    resolve = () => ok(null);
    reject = fail;
  });
  return { promise, resolve, reject };
}

const patches = (simulator: Simulator) =>
  simulator
    .callsTo("update_settings")
    .map((args) => args.patch as SettingsPatch);

const keepSlider = () =>
  screen.getByRole("slider", { name: "Keep models loaded" });
const preloadSwitch = () =>
  screen.getByRole<HTMLButtonElement>("switch", {
    name: "Preload the chosen model",
  });
const uncensoredSwitch = () =>
  screen.getByRole<HTMLButtonElement>("switch", {
    name: "Show uncensored models",
  });

/** Carte « Loaded models », liste lue. */
async function loadedCard() {
  const card = await screen.findByTestId("loaded-models");
  await waitFor(() =>
    expect(within(card).queryByTestId("loaded-models-loading")).toBeNull(),
  );
  return card;
}

/** Lignes des modèles en mémoire : [nom, détails]. */
function rows() {
  return screen
    .queryAllByTestId("loaded-model")
    .map((row) => [
      row.getAttribute("data-model"),
      row.querySelector("p")?.textContent,
    ]);
}

/**
 * Bouton inactif pendant une action, mais focalisable (aria-disabled) : il
 * garde le focus.
 */
const inactive = (button: HTMLElement) =>
  button.getAttribute("aria-disabled") === "true" &&
  !(button as HTMLButtonElement).disabled;

const loadSelect = () =>
  screen.getByLabelText<HTMLSelectElement>("Load a model");
const optionTexts = (select: HTMLSelectElement) =>
  [...select.options].map((option) => option.text);

describe("Settings: Models", () => {
  describe("loading settings", () => {
    it("shows the keep-alive steps and the preload switch, off by default", async () => {
      setup();
      await screen.findByTestId("models-settings");
      expect(
        screen.getByTestId("settings-tab-models").getAttribute("aria-current"),
      ).toBe("page");
      const slider = keepSlider();
      expect(slider.getAttribute("aria-valuetext")).toBe("Default");
      const description = document.getElementById(
        slider.getAttribute("aria-describedby")!,
      );
      expect(description?.textContent).toBe(KEEP_DESCRIPTION);
      const steps = slider.closest("[class*=justify-between]")!;
      expect(
        [...steps.querySelectorAll(".text-xs")].map(
          (label) => label.textContent,
        ),
      ).toEqual([
        "Default",
        "1 min",
        "5 min",
        "15 min",
        "30 min",
        "1 hour",
        "4 hours",
        "Always",
      ]);
      expect(preloadSwitch().getAttribute("aria-checked")).toBe("false");
      expect(
        document.getElementById(
          preloadSwitch().getAttribute("aria-describedby")!,
        )?.textContent,
      ).toBe(PRELOAD_DESCRIPTION);
      expect(screen.getByText("Keep models loaded")).toBeTruthy();
      expect(screen.getByText("Preload the chosen model")).toBeTruthy();
      // Rien de General ici (Reset n'y touche pas).
      expect(screen.queryByRole("button", { name: "Reset to defaults" })).toBe(
        null,
      );
    });

    it.each([
      [-1, "Always"],
      [3600, "1 hour"],
      [14400, "4 hours"],
    ])("shows the saved keep alive %i as %s", async (keepAlive, label) => {
      setup(() => {}, { keepAlive });
      await screen.findByTestId("models-settings");
      expect(keepSlider().getAttribute("aria-valuetext")).toBe(label);
    });

    it("saves each step with its value in seconds, then shows Saved", async () => {
      const { simulator, backend } = setup();
      await screen.findByTestId("models-settings");
      act(() => keepSlider().focus());
      fireEvent.keyDown(keepSlider(), { key: "ArrowRight" });
      await screen.findByText("Saved");
      await waitFor(() =>
        expect(keepSlider().getAttribute("aria-valuetext")).toBe("1 min"),
      );
      fireEvent.keyDown(keepSlider(), { key: "End" });
      await waitFor(() =>
        expect(keepSlider().getAttribute("aria-valuetext")).toBe("Always"),
      );
      fireEvent.keyDown(keepSlider(), { key: "ArrowLeft" });
      await waitFor(() =>
        expect(keepSlider().getAttribute("aria-valuetext")).toBe("4 hours"),
      );
      expect(patches(simulator)).toEqual([
        { keepAlive: 60 },
        { keepAlive: -1 },
        { keepAlive: 14400 },
      ]);
      expect(backend.settings.keepAlive).toBe(14400);
    });

    it("keeps the chosen step while it is saved, and goes back on an error", async () => {
      const { simulator, backend } = setup(() => {}, { keepAlive: 300 });
      const held = deferred();
      simulator.handle("update_settings", () => held.promise);
      await screen.findByTestId("models-settings");
      act(() => keepSlider().focus());
      fireEvent.keyDown(keepSlider(), { key: "ArrowRight" });
      await waitFor(() => expect(patches(simulator)).toHaveLength(1));
      expect(keepSlider().getAttribute("aria-valuetext")).toBe("15 min");
      await act(async () =>
        held.reject({ kind: "database", message: "disk full" }),
      );
      expect((await screen.findByRole("alert")).textContent).toBe(
        "Couldn't save this setting: disk full",
      );
      expect(keepSlider().getAttribute("aria-valuetext")).toBe("5 min");
      expect(screen.queryByText("Saved")).toBeNull();
      expect(backend.settings.keepAlive).toBe(300);
    });

    it("turns preloading on and off", async () => {
      const { simulator } = setup();
      await screen.findByTestId("models-settings");
      await userEvent.click(preloadSwitch());
      await screen.findByText("Saved");
      await waitFor(() =>
        expect(preloadSwitch().getAttribute("aria-checked")).toBe("true"),
      );
      await userEvent.click(preloadSwitch());
      await waitFor(() =>
        expect(preloadSwitch().getAttribute("aria-checked")).toBe("false"),
      );
      expect(patches(simulator)).toEqual([
        { preloadModel: true },
        { preloadModel: false },
      ]);
    });

    it("shows the uncensored section of ModelHub on demand, hidden by default", async () => {
      const { simulator, backend } = setup();
      await screen.findByTestId("models-settings");
      expect(uncensoredSwitch().getAttribute("aria-checked")).toBe("false");
      expect(
        document.getElementById(
          uncensoredSwitch().getAttribute("aria-describedby")!,
        )?.textContent,
      ).toBe(
        "Adds an “Uncensored” section to ModelHub: community versions of official models that no longer refuse to answer. They can write offensive or dangerous content, and ChatonLM doesn't check them.",
      );
      await userEvent.click(uncensoredSwitch());
      await screen.findByText("Saved");
      await waitFor(() =>
        expect(uncensoredSwitch().getAttribute("aria-checked")).toBe("true"),
      );
      expect(backend.settings.showUncensored).toBe(true);
      await userEvent.click(uncensoredSwitch());
      await waitFor(() =>
        expect(uncensoredSwitch().getAttribute("aria-checked")).toBe("false"),
      );
      expect(patches(simulator)).toEqual([
        { showUncensored: true },
        { showUncensored: false },
      ]);
    });

    it("has no switch for unloading when quitting nor for remote models", async () => {
      setup();
      const card = await screen.findByTestId("models-settings");
      // Le moteur s'arrête avec l'app ; les modèles distants se règlent dans
      // leur propre carte (RemoteModels.tsx), pas dans celle-ci.
      expect(
        within(card)
          .getAllByRole("switch")
          .map((s) => s.ariaLabel ?? s.getAttribute("aria-label")),
      ).toEqual(["Preload the chosen model", "Show uncensored models"]);
    });

    it("shows why the switch was not saved", async () => {
      const { backend } = setup();
      backend.settingsErrors.update = { kind: "database", message: "locked" };
      await screen.findByTestId("models-settings");
      await userEvent.click(preloadSwitch());
      expect((await screen.findByRole("alert")).textContent).toBe(
        "Couldn't save this setting: locked",
      );
      expect(preloadSwitch().getAttribute("aria-checked")).toBe("false");
    });
  });

  describe("loaded models", () => {
    it("says when no model is loaded, without Unload all", async () => {
      setup();
      const card = await loadedCard();
      expect(within(card).getByRole("heading").textContent).toBe(
        "Loaded models",
      );
      expect(within(card).getByText("No models are loaded.")).toBeTruthy();
      expect(within(card).queryByRole("button", { name: "Unload all" })).toBe(
        null,
      );
      expect(rows()).toEqual([]);
    });

    it("lists each model with its size, processor, context and unloading time", async () => {
      const now = Date.now();
      setup((backend) => {
        backend.running = [
          runningModel("qwen3:0.6b", {
            expiresAt: now + 4 * MINUTE + 30_000,
          }),
          runningModel("big-split:8b", {
            sizeBytes: 4 * RUNNING_SIZE,
            vramBytes: 3 * RUNNING_SIZE,
            gpuLayers: 21,
            totalLayers: 28,
            contextLength: 32768,
            expiresAt: null,
            kept: true,
          }),
          runningModel("cpu-only:1b", {
            vramBytes: 0,
            cpuOnly: true,
            gpuLayers: null,
            contextLength: 8000,
            expiresAt: now - MINUTE,
          }),
          runningModel("odd:1b", {
            gpuLayers: null,
            totalLayers: null,
            contextLength: 0,
            expiresAt: null,
          }),
          runningModel("starting:1b", {
            state: "loading",
            vramBytes: 0,
            expiresAt: null,
          }),
        ];
      });
      await loadedCard();
      expect(rows()).toEqual([
        ["qwen3:0.6b", "1.0 GB · 100% GPU · 4k context · Unloads in 4 minutes"],
        [
          "big-split:8b",
          "4.0 GB · 25%/75% CPU/GPU · 32k context · Stays loaded",
        ],
        ["cpu-only:1b", "1.0 GB · 100% CPU · 8000 context · Unloads soon"],
        ["odd:1b", "1.0 GB"],
        ["starting:1b", "Loading into memory…"],
      ]);
      expect(screen.getByTestId("loaded-models-summary").textContent).toBe(
        "5 models loaded · 8.0 GB in memory",
      );
      // Escargot : le seul modèle partagé avec le processeur.
      const snails = screen.getAllByTestId("slow-model");
      expect(snails.map((snail) => snail.getAttribute("aria-label"))).toEqual([
        "Slower replies: 25% of big-split:8b runs on the processor (not enough graphics memory)",
      ]);
      expect(
        snails[0]
          .closest("[data-testid=loaded-model]")
          ?.getAttribute("data-model"),
      ).toBe("big-split:8b");
    });

    it("says 1 model loaded, and shows a Hugging Face name like the picker", async () => {
      setup((backend) => {
        backend.running = [
          runningModel("bartowski/SmolLM2-135M-Instruct-GGUF:Q4_K_M", {
            expiresAt: Date.now() + 90_000,
          }),
        ];
      });
      await loadedCard();
      expect(screen.getByTestId("loaded-models-summary").textContent).toBe(
        "1 model loaded · 1.0 GB in memory",
      );
      const row = screen.getByTestId("loaded-model");
      // Titre et pastille d'étiquette, comme le sélecteur.
      expect(row.querySelector("[title]")?.textContent).toBe(
        "SmolLM2-135M-InstructQ4_K_M",
      );
      expect(row.querySelector("p")?.textContent).toBe(
        "1.0 GB · 100% GPU · 4k context · Unloads in 1 minute",
      );
    });

    it("unloads a model: Unloading… until the list is read again", async () => {
      const { simulator, backend } = setup((backend) => {
        backend.running = [
          runningModel("qwen3:0.6b"),
          runningModel("gemma3:270m"),
        ];
      });
      const held = deferred();
      simulator.handle("unload_model", (args) =>
        held.promise.then(() => {
          backend.running = backend.running.filter((m) => m.id !== args.model);
          return null;
        }),
      );
      await loadedCard();
      const row = screen
        .getAllByTestId("loaded-model")
        .find((r) => r.getAttribute("data-model") === "qwen3:0.6b")!;
      await userEvent.click(
        within(row).getByRole("button", { name: "Unload" }),
      );
      const busy = within(row).getByRole<HTMLButtonElement>("button", {
        name: "Unloading…",
      });
      expect(inactive(busy)).toBe(true);
      expect(inactive(screen.getByRole("button", { name: "Unload all" }))).toBe(
        true,
      );
      expect(simulator.callsTo("unload_model")).toEqual([
        { model: "qwen3:0.6b" },
      ]);
      // Inactif : un second clic ne relance rien.
      await userEvent.click(busy);
      expect(simulator.callsTo("unload_model")).toHaveLength(1);
      // Déchargé, liste pas encore relue : la ligne attend toujours.
      const list = deferred();
      const read = simulator.callsTo("running_models").length;
      simulator.handle("running_models", () =>
        list.promise.then(() => backend.running),
      );
      await act(async () => held.resolve());
      await waitFor(() =>
        expect(simulator.callsTo("running_models").length).toBeGreaterThan(
          read,
        ),
      );
      expect(within(row).getByRole("button").textContent).toBe("Unloading…");
      await act(async () => list.resolve());
      await waitFor(() =>
        expect(rows().map(([name]) => name)).toEqual(["gemma3:270m"]),
      );
      expect(screen.queryByText("Unloading…")).toBeNull();
      expect(screen.getByTestId("loaded-models-summary").textContent).toBe(
        "1 model loaded · 1.0 GB in memory",
      );
    });

    it("says why a model could not be unloaded", async () => {
      setup((backend) => {
        backend.running = [runningModel("qwen3:0.6b")];
        backend.runningErrors.unload = {
          kind: "engine",
          message: "the text engine is shutting down",
        };
      });
      await loadedCard();
      await userEvent.click(screen.getByRole("button", { name: "Unload" }));
      expect((await screen.findByRole("alert")).textContent).toBe(
        "Couldn't unload qwen3:0.6b: the text engine is shutting down",
      );
      expect(rows().map(([name]) => name)).toEqual(["qwen3:0.6b"]);
      expect(screen.getByRole("button", { name: "Unload" })).toBeTruthy();
    });

    it("unloads every model with Unload all", async () => {
      const { simulator, backend } = setup((backend) => {
        backend.running = [
          runningModel("qwen3:0.6b"),
          runningModel("gemma3:270m"),
        ];
      });
      const held = deferred();
      simulator.handle("unload_all_models", () =>
        held.promise.then(() => {
          backend.running = [];
          return null;
        }),
      );
      await loadedCard();
      await userEvent.click(screen.getByRole("button", { name: "Unload all" }));
      // Le bouton et chaque ligne attendent.
      const busy = screen.getAllByRole<HTMLButtonElement>("button", {
        name: "Unloading…",
      });
      expect(busy).toHaveLength(3);
      expect(busy.every(inactive)).toBe(true);
      expect(
        within(
          screen.getByTestId("loaded-models-summary").parentElement!,
        ).getByRole("button").textContent,
      ).toBe("Unloading…");
      await act(async () => held.resolve());
      await screen.findByText("No models are loaded.");
      expect(simulator.callsTo("unload_all_models")).toHaveLength(1);
      expect(simulator.callsTo("unload_model")).toEqual([]);
    });

    it("loads an installed model that is not in memory", async () => {
      const { simulator, backend } = setup(
        (backend) => {
          backend.models.push("@remote/mistral/mistral-small-latest");
          backend.running = [runningModel("qwen3:0.6b")];
        },
        {
          selectedModel: "gemma3:270m",
          contextLength: 8192,
          keepAlive: -1,
          remoteModels: true,
        },
      );
      const held = deferred();
      simulator.handle("load_model", async (args) => {
        await held.promise;
        backend.running.push(
          runningModel(args.model as string, {
            contextLength: 8192,
            expiresAt: null,
            kept: true,
          }),
        );
        return null;
      });
      await loadedCard();
      // Ni ceux déjà en mémoire, ni les distants ; le modèle choisi d'abord.
      await waitFor(() =>
        expect(optionTexts(loadSelect())).toEqual([
          "qwen3.5:0.8b",
          "gemma3:270m",
        ]),
      );
      expect(loadSelect().value).toBe("gemma3:270m");
      await userEvent.selectOptions(loadSelect(), "qwen3.5:0.8b");
      await userEvent.click(screen.getByRole("button", { name: "Load" }));
      const busy = screen.getByRole<HTMLButtonElement>("button", {
        name: "Loading…",
      });
      expect(inactive(busy)).toBe(true);
      expect(loadSelect().disabled).toBe(true);
      expect(simulator.callsTo("load_model")).toEqual([
        { model: "qwen3.5:0.8b" },
      ]);
      await act(async () => held.resolve());
      await waitFor(() =>
        expect(rows()).toEqual([
          [
            "qwen3:0.6b",
            "1.0 GB · 100% GPU · 4k context · Unloads in 4 minutes",
          ],
          ["qwen3.5:0.8b", "1.0 GB · 100% GPU · 8k context · Stays loaded"],
        ]),
      );
      expect(screen.getByRole("button", { name: "Load" })).toBeTruthy();
      expect(optionTexts(loadSelect())).toEqual(["gemma3:270m"]);
    });

    it("says why a model could not be loaded", async () => {
      setup((backend) => {
        backend.runningErrors.load.set("qwen3:0.6b", {
          kind: "engine",
          message:
            "model requires more system memory (64.0 GiB) than is available (8.0 GiB)",
        });
      });
      await loadedCard();
      await waitFor(() => expect(loadSelect().value).toBe("qwen3:0.6b"));
      await userEvent.click(screen.getByRole("button", { name: "Load" }));
      expect((await screen.findByRole("alert")).textContent).toBe(
        "Couldn't load qwen3:0.6b: model requires more system memory (64.0 GiB) than is available (8.0 GiB)",
      );
      expect(screen.getByText("No models are loaded.")).toBeTruthy();
      expect(inactive(screen.getByRole("button", { name: "Load" }))).toBe(
        false,
      );
    });

    it("names the models by their short name, never by their raw id", async () => {
      const OLLAMA = "@ollama/qwen3:0.6b";
      const HF = "unsloth/Qwen3.5-9B-GGUF:Q4_K_M";
      const { simulator } = setup(
        (backend) => {
          backend.models = [OLLAMA, HF, "@ollama/gemma3:270m"];
          backend.running = [runningModel("@ollama/gemma3:270m")];
          backend.runningErrors.load.set(OLLAMA, {
            kind: "engine",
            message: "out of memory",
          });
          backend.runningErrors.unload = {
            kind: "engine",
            message: "the text engine is shutting down",
          };
        },
        { selectedModel: OLLAMA },
      );
      await loadedCard();
      await waitFor(() =>
        expect(optionTexts(loadSelect())).toEqual([
          "qwen3:0.6b",
          "Qwen3.5-9B:Q4_K_M",
        ]),
      );
      expect([...loadSelect().options].map((option) => option.value)).toEqual([
        OLLAMA,
        HF,
      ]);
      await userEvent.click(screen.getByRole("button", { name: "Load" }));
      expect(simulator.callsTo("load_model")).toEqual([{ model: OLLAMA }]);
      expect((await screen.findByRole("alert")).textContent).toBe(
        "Couldn't load qwen3:0.6b: out of memory",
      );
      await userEvent.click(screen.getByRole("button", { name: "Unload" }));
      await waitFor(() =>
        expect(screen.getByTestId("unload-error").textContent).toBe(
          "Couldn't unload gemma3:270m: the text engine is shutting down",
        ),
      );
    });

    it("has nothing to load once every model is in memory", async () => {
      const { simulator } = setup((backend) => {
        backend.models = ["unsloth/Qwen3-0.6B-GGUF:Q4_K_M"];
        // Même modèle, quantification sous une autre casse (comme le
        // moteur compare les identifiants).
        backend.running = [runningModel("unsloth/Qwen3-0.6B-GGUF:q4_k_m")];
      });
      await loadedCard();
      await waitFor(() =>
        expect(optionTexts(loadSelect())).toEqual(["No other model installed"]),
      );
      expect(loadSelect().disabled).toBe(true);
      const load = screen.getByRole("button", { name: "Load" });
      expect(inactive(load)).toBe(true);
      await userEvent.click(load);
      expect(simulator.callsTo("load_model")).toEqual([]);
    });

    it("says when the engine's models can't be read, and tries again", async () => {
      const { backend } = setup((backend) => {
        backend.runningErrors.list = {
          kind: "internal",
          message: "the engine is gone",
        };
      });
      const card = await screen.findByTestId("loaded-models");
      expect((await within(card).findByRole("alert")).textContent).toBe(
        "Couldn't read the engine's models: the engine is gone",
      );
      expect(within(card).queryByLabelText("Load a model")).toBeNull();
      backend.runningErrors.list = null;
      backend.running = [runningModel("qwen3:0.6b")];
      await userEvent.click(
        within(card).getByRole("button", { name: "Try again" }),
      );
      await waitFor(() =>
        expect(rows().map(([name]) => name)).toEqual(["qwen3:0.6b"]),
      );
      expect(within(card).queryByRole("alert")).toBeNull();
    });

    it("reads the list again every 2 seconds, unloading times included, only while the tab is shown", async () => {
      const { simulator, backend } = setup((backend) => {
        backend.running = [
          runningModel("qwen3:0.6b", { expiresAt: Date.now() + 61_500 }),
        ];
      });
      await loadedCard();
      expect(rows()[0][1]).toContain("Unloads in 1 minute");
      // Même réponse relue : l'échéance est recalculée.
      await waitFor(
        () => expect(rows()[0][1]).toMatch(/Unloads in 5\d seconds$/),
        { timeout: 4000 },
      );
      // Un modèle chargé ailleurs (chat) apparaît sans action ici.
      backend.running.push(runningModel("gemma3:270m"));
      await waitFor(() => expect(rows()).toHaveLength(2), { timeout: 4000 });

      await userEvent.click(screen.getByTestId("settings-tab-general"));
      await screen.findByText("Model location");
      const reads = simulator.callsTo("running_models").length;
      await act(() => new Promise((resolve) => setTimeout(resolve, 2500)));
      expect(simulator.callsTo("running_models")).toHaveLength(reads);
    });
  });

  describe("focus and errors", () => {
    const unloadButton = (model: string) =>
      within(
        screen
          .getAllByTestId("loaded-model")
          .find((row) => row.dataset.model === model)!,
      ).getByRole("button");
    const title = () => screen.getByRole("heading", { name: "Loaded models" });

    it("an unloaded row gives the focus to the row in its place, then the previous one, then the title", async () => {
      setup((backend) => {
        backend.running = ["a:1b", "b:1b", "c:1b"].map((name) =>
          runningModel(name),
        );
      });
      await loadedCard();
      await userEvent.click(unloadButton("b:1b"));
      await waitFor(() =>
        expect(rows().map(([name]) => name)).toEqual(["a:1b", "c:1b"]),
      );
      expect(document.activeElement).toBe(unloadButton("c:1b"));
      // Dernière ligne : la précédente.
      await userEvent.keyboard("{Enter}");
      await waitFor(() =>
        expect(rows().map(([name]) => name)).toEqual(["a:1b"]),
      );
      expect(document.activeElement).toBe(unloadButton("a:1b"));
      // Plus de ligne : le titre de la carte.
      await userEvent.keyboard("{Enter}");
      await screen.findByText("No models are loaded.");
      expect(document.activeElement).toBe(title());
    });

    it("Unload all and Try again leave the focus on the card title", async () => {
      const { backend } = setup((backend) => {
        backend.running = [runningModel("a:1b"), runningModel("b:1b")];
      });
      await loadedCard();
      await userEvent.click(screen.getByRole("button", { name: "Unload all" }));
      await screen.findByText("No models are loaded.");
      expect(document.activeElement).toBe(title());

      backend.runningErrors.list = { kind: "engine", message: "down" };
      await screen.findByTestId("loaded-models-error", undefined, {
        timeout: 4000,
      });
      backend.runningErrors.list = null;
      await userEvent.click(screen.getByRole("button", { name: "Try again" }));
      await waitFor(() =>
        expect(screen.queryByTestId("loaded-models-error")).toBeNull(),
      );
      expect(document.activeElement).toBe(title());
    });

    it("Try again stays available while the list is read again by itself", async () => {
      const { simulator, backend } = setup((backend) => {
        backend.runningErrors.list = { kind: "engine", message: "down" };
      });
      await screen.findByTestId("loaded-models-error");
      // Relecture automatique retenue.
      let answer: () => void = () => {};
      simulator.handle(
        "running_models",
        () =>
          new Promise((resolve) => {
            answer = () => resolve(backend.running);
          }),
      );
      const reads = simulator.callsTo("running_models").length;
      await waitFor(
        () =>
          expect(simulator.callsTo("running_models").length).toBeGreaterThan(
            reads,
          ),
        { timeout: 4000 },
      );
      const retry = screen.getByRole<HTMLButtonElement>("button", {
        name: "Try again",
      });
      expect(retry.disabled).toBe(false);
      expect(retry.getAttribute("aria-disabled")).toBeNull();
      // Le clic rejoint la relecture en cours.
      await userEvent.click(retry);
      expect(simulator.callsTo("running_models")).toHaveLength(reads + 1);
      backend.running = [runningModel("qwen3:0.6b")];
      await act(async () => answer());
      await waitFor(() =>
        expect(rows().map(([name]) => name)).toEqual(["qwen3:0.6b"]),
      );
    });

    it("Try again joins a re-read in progress, also after a list was shown", async () => {
      const { simulator, backend } = setup((backend) => {
        backend.running = [runningModel("qwen3:0.6b")];
      });
      await loadedCard();
      backend.runningErrors.list = { kind: "engine", message: "down" };
      await screen.findByTestId("loaded-models-error", undefined, {
        timeout: 4000,
      });
      let answer: () => void = () => {};
      simulator.handle(
        "running_models",
        () =>
          new Promise((resolve) => {
            answer = () => resolve(backend.running);
          }),
      );
      const reads = simulator.callsTo("running_models").length;
      await waitFor(
        () =>
          expect(simulator.callsTo("running_models").length).toBeGreaterThan(
            reads,
          ),
        { timeout: 4000 },
      );
      await userEvent.click(screen.getByRole("button", { name: "Try again" }));
      // Pas de lecture de plus : la relecture en cours n'est pas annulée.
      expect(simulator.callsTo("running_models")).toHaveLength(reads + 1);
      await act(async () => answer());
      await waitFor(() =>
        expect(screen.queryByTestId("loaded-models-error")).toBeNull(),
      );
      expect(rows().map(([name]) => name)).toEqual(["qwen3:0.6b"]);
    });

    it("a new action clears the last error", async () => {
      const { backend } = setup((backend) => {
        backend.running = [runningModel("gemma3:270m")];
        backend.runningErrors.load.set("qwen3:0.6b", {
          kind: "engine",
          message: "out of memory",
        });
      });
      await loadedCard();
      await waitFor(() => expect(loadSelect().value).toBe("qwen3:0.6b"));
      await userEvent.click(screen.getByRole("button", { name: "Load" }));
      expect((await screen.findByTestId("load-error")).textContent).toBe(
        "Couldn't load qwen3:0.6b: out of memory",
      );
      // Unload d'une autre ligne : l'échec du chargement disparaît.
      backend.runningErrors.unload = { kind: "engine", message: "busy" };
      await userEvent.click(unloadButton("gemma3:270m"));
      expect((await screen.findByTestId("unload-error")).textContent).toBe(
        "Couldn't unload gemma3:270m: busy",
      );
      expect(screen.queryByTestId("load-error")).toBeNull();
      // Load de nouveau : l'échec du déchargement disparaît.
      backend.runningErrors.load.clear();
      await userEvent.click(screen.getByRole("button", { name: "Load" }));
      await waitFor(() =>
        expect(rows().map(([name]) => name)).toEqual([
          "qwen3:0.6b",
          "gemma3:270m",
        ]),
      );
      expect(screen.queryByTestId("unload-error")).toBeNull();
      // Unload all : l'échec d'un chargement disparaît aussi.
      backend.runningErrors.load.set("qwen3.5:0.8b", {
        kind: "engine",
        message: "out of memory",
      });
      await waitFor(() => expect(loadSelect().value).toBe("qwen3.5:0.8b"));
      await userEvent.click(screen.getByRole("button", { name: "Load" }));
      await screen.findByTestId("load-error");
      await userEvent.click(screen.getByRole("button", { name: "Unload all" }));
      expect((await screen.findByTestId("unload-error")).textContent).toBe(
        "Couldn't unload the models: busy",
      );
      expect(screen.queryByTestId("load-error")).toBeNull();
    });

    it("an error goes once the list shows it no longer applies", async () => {
      const { app, backend } = setup((backend) => {
        backend.running = [runningModel("gemma3:270m")];
        backend.runningErrors.load.set("qwen3:0.6b", {
          kind: "engine",
          message: "out of memory",
        });
        backend.runningErrors.unload = { kind: "engine", message: "busy" };
      });
      const reread = () =>
        act(() =>
          app.queryClient.invalidateQueries({ queryKey: runningModelsKey }),
        );
      await loadedCard();
      await waitFor(() => expect(loadSelect().value).toBe("qwen3:0.6b"));
      await userEvent.click(screen.getByRole("button", { name: "Load" }));
      await screen.findByTestId("load-error");
      // Chargé ailleurs (chat) : l'échec n'a plus lieu d'être.
      backend.running.push(runningModel("qwen3:0.6b"));
      await reread();
      await waitFor(() => expect(rows()).toHaveLength(2));
      expect(screen.queryByTestId("load-error")).toBeNull();

      // Déchargement raté, puis le modèle quitte la mémoire de lui-même.
      await userEvent.click(unloadButton("gemma3:270m"));
      await screen.findByTestId("unload-error");
      backend.running = backend.running.filter((m) => m.id !== "gemma3:270m");
      await reread();
      await waitFor(() => expect(rows()).toHaveLength(1));
      expect(screen.queryByTestId("unload-error")).toBeNull();

      // Unload all raté, puis plus rien en mémoire.
      await userEvent.click(screen.getByRole("button", { name: "Unload all" }));
      await screen.findByTestId("unload-error");
      backend.running = [];
      await reread();
      await screen.findByText("No models are loaded.");
      expect(screen.queryByTestId("unload-error")).toBeNull();
    });
  });
});

describe("Settings: Models, system prompt", () => {
  const DESCRIPTION =
    "Sent to the model at the start of every chat, voice messages and Easy Link bots included, and never shown in the chat. It takes the place of the model's built-in system prompt. Leave empty to send none.";
  const field = () =>
    screen.getByRole<HTMLTextAreaElement>("textbox", { name: "System prompt" });

  it("shows the saved prompt and saves a change when the field is left", async () => {
    const { simulator, backend } = setup(() => {}, {
      systemPrompt: "Be brief.",
    });
    await screen.findByRole("heading", { name: "Instructions" });
    expect(field().value).toBe("Be brief.");
    expect(field().placeholder).toBe(
      "For example: Answer in French, briefly and plainly.",
    );
    expect(
      document.getElementById(field().getAttribute("aria-describedby")!)
        ?.textContent,
    ).toBe(DESCRIPTION);

    await userEvent.clear(field());
    await userEvent.type(field(), "Answer in French.");
    // Rien d'envoyé pendant la frappe.
    expect(patches(simulator)).toEqual([]);
    await userEvent.tab();
    await waitFor(() =>
      expect(patches(simulator)).toEqual([
        { systemPrompt: "Answer in French." },
      ]),
    );
    expect(backend.settings.systemPrompt).toBe("Answer in French.");
    await screen.findByText("Saved");

    // Quitté sans changement : rien de renvoyé.
    await userEvent.click(field());
    await userEvent.tab();
    expect(patches(simulator)).toHaveLength(1);
  });

  it("saves a prompt made of spaces as empty, and Clear empties it", async () => {
    const { simulator, backend } = setup(() => {}, {
      systemPrompt: "Be brief.",
    });
    await screen.findByRole("heading", { name: "Instructions" });
    await userEvent.clear(field());
    await userEvent.type(field(), "   ");
    await userEvent.tab();
    await waitFor(() =>
      expect(patches(simulator)).toEqual([{ systemPrompt: "" }]),
    );
    const clear = screen.getByRole<HTMLButtonElement>("button", {
      name: "Clear",
    });
    await waitFor(() => expect(clear.disabled).toBe(true));

    backend.settings.systemPrompt = "Be brief.";
    await userEvent.type(field(), "x");
    await userEvent.tab();
    await waitFor(() => expect(field().value).toBe("x"));
    await userEvent.click(clear);
    await waitFor(() =>
      expect(patches(simulator).at(-1)).toEqual({
        systemPrompt: "",
      }),
    );
    expect(field().value).toBe("");
    expect(backend.settings.systemPrompt).toBe("");
  });

  it("keeps a refused prompt in the field, under its error", async () => {
    const { backend } = setup();
    await screen.findByRole("heading", { name: "Instructions" });
    backend.settingsErrors.update = { kind: "internal", message: "disk full" };
    await userEvent.type(field(), "Answer in French.");
    await userEvent.tab();
    const card = screen.getByTestId("system-prompt-settings");
    expect((await within(card).findByRole("alert")).textContent).toContain(
      "disk full",
    );
    expect(field().value).toBe("Answer in French.");
  });
});

describe("Settings: Models, VRAM gauge", () => {
  const GIB = 1024 ** 3;

  it("shows each loaded model, the other uses and the free VRAM", async () => {
    setup((backend) => {
      backend.running = [
        runningModel("qwen3:0.6b", { sizeBytes: 2 * GIB, vramBytes: 2 * GIB }),
        runningModel("gemma3:270m", {
          sizeBytes: GIB,
          vramBytes: GIB / 2,
          gpuLayers: 9,
          totalLayers: 18,
        }),
      ];
      backend.machine = {
        gpus: [
          { name: "Radeon RX 7600", vramTotal: 8 * GIB, vramFree: 4 * GIB },
        ],
        ramTotal: 32 * GIB,
        ramAvailable: 16 * GIB,
      };
    });
    const gauge = await screen.findByTestId("vram-gauge");
    expect(within(gauge).getByTestId("vram-gpus").textContent).toBe(
      "Radeon RX 7600",
    );
    // 4 Gio occupés : 2,5 pour les modèles, 1,5 pour le reste.
    expect(within(gauge).getByTestId("vram-usage").textContent).toBe(
      "4.0 GB of 8.0 GB used",
    );
    const meter = within(gauge).getByRole("meter", { name: "VRAM" });
    expect(meter.getAttribute("aria-valuenow")).toBe(String(4 * GIB));
    expect(meter.getAttribute("aria-valuemax")).toBe(String(8 * GIB));
    expect(meter.getAttribute("aria-valuetext")).toBe("4.0 GB of 8.0 GB used");
    const parts = within(gauge).getAllByTestId("vram-model");
    expect(parts.map((part) => [part.dataset.model, part.style.width])).toEqual(
      [
        ["qwen3:0.6b", "25%"],
        ["gemma3:270m", "6.25%"],
      ],
    );
    expect(within(gauge).getByTestId("vram-other").style.width).toBe("18.75%");
    expect(within(gauge).getByText("Other uses: 1.5 GB")).toBeTruthy();
    expect(within(gauge).getByTestId("vram-free").textContent).toBe(
      "Free: 4.0 GB",
    );
    expect(within(gauge).getByTestId("vram-spilled").textContent).toBe(
      "512 MB doesn't fit in VRAM: that part runs from system memory, more slowly.",
    );
    // La pastille de chaque ligne reprend la teinte de sa part.
    const swatches = screen
      .getAllByTestId("loaded-model")
      .map((row) => row.querySelector("[data-testid=vram-swatch]")?.className);
    expect(swatches.map((name) => name?.match(/bg-accent\S*/)?.[0])).toEqual([
      "bg-accent",
      "bg-accent/60",
    ]);
    expect(
      parts.map((part) => part.className.match(/bg-accent\S*/)?.[0]),
    ).toEqual(["bg-accent", "bg-accent/60"]);
  });

  it("without the free memory of a card, shows only the models", async () => {
    setup((backend) => {
      backend.running = [runningModel("qwen3:0.6b")];
    });
    const gauge = await screen.findByTestId("vram-gauge");
    expect(within(gauge).getByTestId("vram-usage").textContent).toBe(
      "1.0 GB of 24 GB used",
    );
    expect(within(gauge).queryByTestId("vram-other")).toBeNull();
    expect(within(gauge).queryByText(/Other uses/)).toBeNull();
    expect(within(gauge).getByTestId("vram-free").textContent).toBe(
      "Free: 23 GB",
    );
    expect(within(gauge).queryByTestId("vram-spilled")).toBeNull();
  });

  it("says so for an unreadable memory and for a computer without a graphics card", async () => {
    const { app, backend } = setup((backend) => {
      backend.machine = null;
    });
    expect((await screen.findByTestId("vram-unknown")).textContent).toBe(
      "VRAM usage can't be read on this computer.",
    );
    expect(screen.queryByRole("meter")).toBeNull();
    backend.machine = { gpus: [], ramTotal: 16 * GIB, ramAvailable: 8 * GIB };
    await act(() =>
      app.queryClient.invalidateQueries({ queryKey: machineMemoryKey }),
    );
    expect((await screen.findByTestId("vram-no-gpu")).textContent).toBe(
      "No graphics card detected: models run on the processor, in system memory.",
    );
    expect(screen.queryByRole("meter")).toBeNull();
  });

  it("reads the memory again with the list, and after an unload", async () => {
    const { simulator } = setup((backend) => {
      backend.running = [runningModel("qwen3:0.6b")];
    });
    await screen.findByTestId("vram-gauge");
    await waitFor(() =>
      expect(simulator.callsTo("machine_memory").length).toBeGreaterThan(0),
    );
    const before = simulator.callsTo("machine_memory").length;
    await userEvent.click(screen.getByRole("button", { name: "Unload" }));
    await waitFor(() =>
      expect(screen.queryAllByTestId("vram-model")).toEqual([]),
    );
    expect(simulator.callsTo("machine_memory").length).toBeGreaterThan(before);
    expect(screen.getByTestId("vram-usage").textContent).toBe(
      "0 B of 24 GB used",
    );
  });
});

describe("Settings: Models, Whisper and the image engine", () => {
  const GIB = 1024 ** 3;
  const MIB = 1024 ** 2;
  const resourceTexts = () =>
    within(screen.getByTestId("resources-list"))
      .getAllByRole("listitem")
      .map((item) => item.textContent);

  it("shows Whisper on the card and the image engine at work, out of the other uses", async () => {
    setup((backend) => {
      backend.running = [
        runningModel("qwen3:0.6b", { sizeBytes: 2 * GIB, vramBytes: 2 * GIB }),
      ];
      backend.machine = {
        gpus: [
          { name: "Radeon RX 7600", vramTotal: 8 * GIB, vramFree: 4 * GIB },
        ],
        ramTotal: 32 * GIB,
        ramAvailable: 16 * GIB,
      };
      backend.resources = {
        speech: {
          modelId: "whisper-large-v3-turbo",
          device: "card",
          vramBytes: 512 * MIB,
        },
        images: { busy: true, vramBytes: GIB },
      };
    });
    const list = await screen.findByTestId("resources-list");
    expect(list.getAttribute("aria-label")).toBe(
      "Where speech recognition and image creation run",
    );
    await waitFor(() =>
      expect(resourceTexts()).toEqual([
        "Whisper Large v3 Turbo — graphics card, 512 MB",
        "Image engine — graphics card, 1.0 GB, creating an image",
      ]),
    );
    const gauge = screen.getByTestId("vram-gauge");
    // 4 Gio occupés : 2 pour le modèle, 1 pour les images, 0,5 pour Whisper,
    // 0,5 pour le reste.
    expect(
      within(gauge)
        .getAllByTestId("vram-extra")
        .map((part) => [part.dataset.kind, part.style.width]),
    ).toEqual([
      ["images", "12.5%"],
      ["speech", "6.25%"],
    ]);
    expect(within(gauge).getByTestId("vram-other").style.width).toBe("6.25%");
    expect(within(gauge).getByText("Other uses: 512 MB")).toBeTruthy();
    expect(within(gauge).getByTestId("vram-speech-legend").textContent).toBe(
      "Whisper Large v3 Turbo: 512 MB",
    );
    expect(within(gauge).getByTestId("vram-images-legend").textContent).toBe(
      "Image engine: 1.0 GB",
    );
    expect(within(gauge).getByTestId("vram-usage").textContent).toBe(
      "4.0 GB of 8.0 GB used",
    );
  });

  it("says when Whisper runs on the processor and the image engine waits", async () => {
    setup((backend) => {
      backend.resources = {
        speech: {
          modelId: "whisper-small",
          device: "processor",
          vramBytes: null,
        },
        images: { busy: false, vramBytes: null },
      };
    });
    await screen.findByTestId("resources-list");
    await waitFor(() =>
      expect(resourceTexts()).toEqual([
        "Whisper Small — processor",
        "Image engine — waiting for the next image",
      ]),
    );
    // Rien sur la jauge : ni Whisper (processeur) ni images (VRAM inconnue).
    expect(screen.queryAllByTestId("vram-extra")).toEqual([]);
    expect(screen.queryByTestId("vram-speech-legend")).toBeNull();
    expect(screen.queryByTestId("vram-images-legend")).toBeNull();
  });

  it("shows the identifier of a model missing from the catalog", async () => {
    setup((backend) => {
      backend.resources = {
        speech: { modelId: "whisper-medium", device: "card", vramBytes: null },
        images: null,
      };
    });
    await screen.findByTestId("resources-list");
    expect(resourceTexts()).toEqual(["whisper-medium — graphics card"]);
  });

  it("says processor on a computer without a graphics card", async () => {
    setup((backend) => {
      backend.machine = { gpus: [], ramTotal: 16 * GIB, ramAvailable: 8 * GIB };
      backend.resources = {
        speech: { modelId: "whisper-small", device: "card", vramBytes: null },
        images: { busy: true, vramBytes: null },
      };
    });
    await screen.findByTestId("vram-no-gpu");
    await waitFor(() =>
      expect(resourceTexts()).toEqual([
        "Whisper Small — processor",
        "Image engine — processor, creating an image",
      ]),
    );
  });

  it("shows nothing when neither is loaded, and reads them again", async () => {
    const { backend } = setup((backend) => {
      backend.running = [runningModel("qwen3:0.6b")];
    });
    await screen.findByTestId("vram-gauge");
    expect(screen.queryByTestId("resources-list")).toBeNull();
    expect(screen.queryAllByTestId("vram-extra")).toEqual([]);
    // Whisper chargé entre deux lectures : il paraît à la suivante.
    backend.resources = {
      speech: {
        modelId: "whisper-large-v3-turbo",
        device: "card",
        vramBytes: GIB,
      },
      images: null,
    };
    await waitFor(
      () =>
        expect(screen.getByTestId("resources-speech").textContent).toBe(
          "Whisper Large v3 Turbo — graphics card, 1.0 GB",
        ),
      { timeout: 4000 },
    );
    expect(screen.getAllByTestId("vram-extra")).toHaveLength(1);
    // Puis déchargé : plus rien.
    backend.resources = { speech: null, images: null };
    await waitFor(
      () => expect(screen.queryByTestId("resources-list")).toBeNull(),
      { timeout: 4000 },
    );
    expect(screen.queryAllByTestId("vram-extra")).toEqual([]);
  });
});

describe("Settings: Models in other languages", () => {
  /** Noms des modèles (et leurs morceaux, montrés par ModelLabel) : des données. */
  const NAMES = [
    "qwen3:0.6b",
    "qwen3.5:0.8b",
    "gemma3:270m",
    "big-split:8b",
    "qwen3",
    "qwen3.5",
    "gemma3",
    "big-split",
    "0.6b",
    "0.8b",
    "270m",
    "8b",
    // Carte graphique du simulateur (jauge de la VRAM).
    "NVIDIA GeForce RTX 3090",
  ];
  const tab = () => screen.getByTestId("models-settings");

  /**
   * Langue réglée et affichée (chaque lecture des réglages rend celle du
   * moteur).
   */
  function speak(backend: FakeBackend, lang: "fr" | "es") {
    Object.assign(backend.settings, {
      language: lang,
      effectiveLanguage: lang,
    });
    act(() => setLanguage(lang));
  }

  it("writes every text of the tab from the catalogs: loaded models, errors", async () => {
    const now = Date.now();
    const { backend } = setup((backend) => {
      backend.running = [
        runningModel("qwen3:0.6b", { expiresAt: now + 4.5 * MINUTE }),
        runningModel("big-split:8b", {
          sizeBytes: 4 * RUNNING_SIZE,
          vramBytes: 3 * RUNNING_SIZE,
          gpuLayers: 21,
          totalLayers: 28,
          contextLength: 32768,
          kept: true,
        }),
        runningModel("gemma3:270m", {
          vramBytes: 0,
          cpuOnly: true,
          gpuLayers: null,
          expiresAt: now - MINUTE,
        }),
      ];
      backend.runningErrors.load.set("qwen3.5:0.8b", {
        kind: "engine",
        message: "out of memory",
      });
    });
    await loadedCard();
    usePseudoLanguage();
    await waitFor(() =>
      expect(screen.getByTestId("loaded-models-summary").textContent).toMatch(
        /^⟦/,
      ),
    );
    // Échec d'un enregistrement (ligne), puis d'un chargement.
    backend.settingsErrors.update = { kind: "database", message: "disk full" };
    await userEvent.click(
      screen.getByRole("switch", { name: "⟦Preload the chosen model⟧" }),
    );
    await screen.findByText("⟦Couldn't save this setting: disk full⟧");
    await userEvent.click(screen.getByTestId("load-model-button"));
    await screen.findByTestId("load-error");
    const allow = [...NAMES, "disk full", "out of memory"];
    expect(untranslatedTexts(tab(), allow)).toEqual([]);

    // Échec d'un déchargement, puis Unloading… pendant Unload all.
    backend.runningErrors.unload = { kind: "engine", message: "busy" };
    await userEvent.click(screen.getAllByTestId("unload-model")[0]);
    await screen.findByTestId("unload-error");
    expect(untranslatedTexts(tab(), [...allow, "busy"])).toEqual([]);
  });

  it("writes Whisper and the image engine from the catalogs", async () => {
    setup((backend) => {
      backend.machine = {
        gpus: [
          {
            name: "NVIDIA GeForce RTX 3090",
            vramTotal: 24 * 1024 ** 3,
            vramFree: 12 * 1024 ** 3,
          },
        ],
        ramTotal: 64 * 1024 ** 3,
        ramAvailable: 48 * 1024 ** 3,
      };
      backend.resources = {
        speech: {
          modelId: "whisper-large-v3-turbo",
          device: "card",
          vramBytes: 1024 ** 3,
        },
        images: { busy: false, vramBytes: 2 * 1024 ** 3 },
      };
    });
    usePseudoLanguage();
    await waitFor(() =>
      expect(screen.getByTestId("resources-speech").textContent).toMatch(
        /^⟦Whisper Large v3 Turbo/,
      ),
    );
    await screen.findByTestId("vram-speech-legend");
    await screen.findByTestId("vram-images-legend");
    expect(
      untranslatedTexts(tab(), [...NAMES, "Whisper Large v3 Turbo"]),
    ).toEqual([]);
  });

  it("writes the empty and unreachable states from the catalogs", async () => {
    const { backend } = setup((backend) => {
      backend.models = [];
    });
    usePseudoLanguage();
    const card = await loadedCard();
    await within(card).findByText("⟦No other model installed⟧");
    await screen.findByTestId("vram-gauge");
    expect(untranslatedTexts(tab(), NAMES)).toEqual([]);

    const message = "the engine is gone";
    backend.runningErrors.list = { kind: "engine", message };
    await within(card).findByRole("alert", undefined, { timeout: 4000 });
    expect(untranslatedTexts(tab(), [message])).toEqual([]);
  });

  describe("Colibrì", () => {
    const BIG = "unsloth/Qwen3.8-Flash-Next-GGUF:UD-IQ2_XS";
    const SMALL = "unsloth/Qwen3-8B-GGUF:Q4_K_M";
    const GIB = 1024 ** 3;
    /** Pack installé (et activé, sauf retouche). */
    const withPack =
      (pack: Partial<ColibriStatus> = {}) =>
      (backend: FakeBackend) => {
        Object.assign(backend.engine.colibri, {
          supported: true,
          phase: "installed",
          enabled: true,
          active: true,
          installedBytes: 120 * 1024 ** 2,
          ...pack,
        });
        backend.engine.modelEngines = [
          { model: BIG, engine: "auto" },
          { model: SMALL, engine: "llama" },
        ];
      };
    const engineRows = () =>
      screen.queryAllByTestId("model-engine").map((row) => {
        const select = within(row).getByTestId<HTMLSelectElement>(
          "model-engine-select",
        );
        return [row.dataset.model, select.value, select.disabled];
      });
    const engineSelect = (model: string) =>
      within(
        screen
          .getAllByTestId("model-engine")
          .find((row) => row.dataset.model === model)!,
      ).getByTestId<HTMLSelectElement>("model-engine-select");

    it("marks the loaded model that Colibrì runs, without a share it does not know", async () => {
      const now = Date.now();
      setup((backend) => {
        backend.running = [
          // Servi par Colibrì : taille sans le tenseur lu à la demande,
          // aucune couche connue, VRAM non mesurée.
          runningModel(BIG, {
            servedBy: "colibri",
            sizeBytes: 47 * GIB,
            vramBytes: 0,
            gpuLayers: null,
            totalLayers: null,
            contextLength: 32768,
            expiresAt: now + 29.5 * MINUTE,
          }),
          runningModel("qwen3:0.6b", { expiresAt: now + 4.5 * MINUTE }),
        ];
      });
      await loadedCard();
      const [big, small] = screen.getAllByTestId("loaded-model");
      const pill = within(big).getByTestId("served-by-colibri");
      expect(pill.textContent).toBe("Colibrì");
      expect(pill.title).toBe("Colibrì runs this model.");
      expect(within(small).queryByTestId("served-by-colibri")).toBeNull();
      // Ni « 0 % GPU » ni part inventée : la taille, le contexte, l'échéance.
      expect(rows()[0]).toEqual([
        BIG,
        "47 GB · 32k context · Unloads in 29 minutes",
      ]);
      // VRAM non mesurée : pas de pastille de teinte, pas de part sur la jauge.
      expect(within(big).queryByTestId("vram-swatch")).toBeNull();
      expect(within(small).queryByTestId("vram-swatch")).not.toBeNull();
    });

    it("offers no engine choice on a system without a pack", async () => {
      // Défaut du faux moteur : système sans pack, même avec un modèle
      // que Colibrì saurait servir.
      const { simulator } = setup((backend) => {
        backend.engine.modelEngines = [{ model: BIG, engine: "auto" }];
      });
      await loadedCard();
      await waitFor(() =>
        expect(simulator.callsTo("colibri_status").length).toBeGreaterThan(0),
      );
      expect(screen.queryByTestId("model-engines")).toBeNull();
      // Sans pack : la liste n'est même pas demandée.
      expect(simulator.callsTo("model_engines")).toEqual([]);
    });

    it("offers no engine choice while the pack is not installed", async () => {
      const { simulator } = setup(withPack({ phase: "absent", active: false }));
      await loadedCard();
      await waitFor(() =>
        expect(simulator.callsTo("colibri_status").length).toBeGreaterThan(0),
      );
      expect(screen.queryByTestId("model-engines")).toBeNull();
      expect(simulator.callsTo("model_engines")).toEqual([]);
    });

    it("hides the engine choice once the pack is no longer installed", async () => {
      const { app, backend } = setup(withPack());
      await screen.findByTestId("model-engines");
      // Pack retiré (Settings › General) : l'état relu le dit, la carte
      // part, même avec la liste déjà lue.
      Object.assign(backend.engine.colibri, {
        phase: "absent",
        active: false,
        installedBytes: null,
      });
      await act(() =>
        app.queryClient.invalidateQueries({ queryKey: colibriStatusKey }),
      );
      await waitFor(() =>
        expect(screen.queryByTestId("model-engines")).toBeNull(),
      );
    });

    it("offers no engine choice while the pack is installed but turned off", async () => {
      // Pack coupé : Colibrì ne sert aucun modèle, le choix serait sans effet.
      const { simulator } = setup(withPack({ enabled: false, active: false }));
      await loadedCard();
      await waitFor(() =>
        expect(simulator.callsTo("colibri_status").length).toBeGreaterThan(0),
      );
      expect(screen.queryByTestId("model-engines")).toBeNull();
      expect(simulator.callsTo("model_engines")).toEqual([]);
    });

    it("follows the pack turned off, on or removed elsewhere, from the event of the engine alone", async () => {
      // La section Colibrì (Settings › General) n'est pas montée ici :
      // l'onglet Models écoute lui-même l'événement du pack.
      const { simulator, backend } = setup(withPack());
      await screen.findByTestId("model-engines");
      const reads = simulator.callsTo("colibri_status").length;
      const emit = (pack: Partial<ColibriStatus>) =>
        simulator.emitEvent("engine-colibri", {
          ...backend.engine.colibri,
          ...pack,
        } satisfies ColibriStatus);
      await emit({ enabled: false, active: false });
      await waitFor(() =>
        expect(screen.queryByTestId("model-engines")).toBeNull(),
      );
      await emit({ enabled: true, active: true });
      await screen.findByTestId("model-engines");
      await emit({ phase: "absent", active: false, installedBytes: null });
      await waitFor(() =>
        expect(screen.queryByTestId("model-engines")).toBeNull(),
      );
      expect(simulator.callsTo("colibri_status")).toHaveLength(reads);
    });

    it("offers no engine choice without a model Colibrì can run", async () => {
      const { simulator } = setup((backend) => {
        withPack()(backend);
        backend.engine.modelEngines = [];
      });
      await loadedCard();
      await waitFor(() =>
        expect(simulator.callsTo("model_engines")).toHaveLength(1),
      );
      expect(screen.queryByTestId("model-engines")).toBeNull();
    });

    it("shows the engine of each model Colibrì can run, with what Auto means", async () => {
      setup(withPack());
      const card = await screen.findByTestId("model-engines");
      expect(within(card).getByRole("heading").textContent).toBe("Engine");
      expect(
        within(card).getByText(
          "Auto uses Colibrì only when the model does not fit in memory. Changing the engine of a loaded model unloads it; it is loaded again the next time you use it.",
        ),
      ).toBeTruthy();
      expect(engineRows()).toEqual([
        [BIG, "auto", false],
        [SMALL, "llama", false],
      ]);
      const select = engineSelect(BIG);
      expect(optionTexts(select)).toEqual(["Auto", "llama.cpp", "Colibrì"]);
      expect([...select.options].map((option) => option.value)).toEqual([
        "auto",
        "llama",
        "colibri",
      ]);
      // Nom accessible au nom court du modèle, description commune.
      expect(select.getAttribute("aria-label")).toBe(
        "Engine for Qwen3.8-Flash-Next:UD-IQ2_XS",
      );
      expect(
        document.getElementById(select.getAttribute("aria-describedby")!)
          ?.textContent,
      ).toContain("Auto uses Colibrì only when");
      // Le select garde la place de son chevron (WebKitGTK).
      expect(select.className).toContain("pr-7");
    });

    it("saves a choice at once, and reads the loaded models again (the model is unloaded)", async () => {
      const { simulator, backend } = setup((backend) => {
        withPack()(backend);
        backend.running = [runningModel(BIG, { servedBy: "llamaCpp" })];
      });
      await screen.findByTestId("model-engines");
      await loadedCard();
      expect(rows()).toHaveLength(1);
      // Le moteur décharge le modèle en enregistrant le choix.
      simulator.handle("set_model_engine", (args) => {
        backend.engine.engineChoices.push({
          model: args.model as string,
          engine: args.engine as "auto",
        });
        backend.engine.modelEngines = backend.engine.modelEngines.map((each) =>
          each.model === args.model
            ? { model: each.model, engine: args.engine as "auto" }
            : each,
        );
        backend.running = [];
        return null;
      });
      const reads = () => simulator.callsTo("running_models").length;
      const before = reads();
      await userEvent.selectOptions(engineSelect(BIG), "colibri");
      await screen.findByText("Saved");
      expect(backend.engine.engineChoices).toEqual([
        { model: BIG, engine: "colibri" },
      ]);
      // Choix relu du moteur, liste des modèles chargés relue aussitôt
      // (sans attendre la relecture des 2 s).
      await waitFor(() => expect(reads()).toBeGreaterThan(before), {
        timeout: 500,
      });
      await waitFor(() => expect(rows()).toHaveLength(0));
      await waitFor(() =>
        expect(engineRows()).toEqual([
          [BIG, "colibri", false],
          [SMALL, "llama", false],
        ]),
      );
      await userEvent.selectOptions(engineSelect(SMALL), "auto");
      await waitFor(() =>
        expect(backend.engine.engineChoices).toEqual([
          { model: BIG, engine: "colibri" },
          { model: SMALL, engine: "auto" },
        ]),
      );
    });

    it("keeps the choice while it is saved, and goes back with the reason when it is refused", async () => {
      const { simulator, backend } = setup(withPack());
      await screen.findByTestId("model-engines");
      const saving = deferred();
      simulator.handle("set_model_engine", () => saving.promise);
      await userEvent.selectOptions(engineSelect(BIG), "colibri");
      // En attente : le choix reste montré, le select attend.
      expect(engineRows()[0]).toEqual([BIG, "colibri", true]);
      expect(engineRows()[1]).toEqual([SMALL, "llama", false]);
      saving.reject({ kind: "database", message: "disk full" });
      const alert = await screen.findByTestId("model-engine-error");
      expect(alert.textContent).toBe(
        "Couldn't change the engine of Qwen3.8-Flash-Next:UD-IQ2_XS: disk full",
      );
      expect(alert.closest("[data-testid=model-engine]")).toBe(
        screen.getAllByTestId("model-engine")[0],
      );
      await waitFor(() =>
        expect(engineRows()[0]).toEqual([BIG, "auto", false]),
      );
      expect(screen.queryByText("Saved")).toBeNull();
      // Un nouveau choix efface l'échec.
      simulator.handle("set_model_engine", () => {
        backend.engine.modelEngines[0] = { model: BIG, engine: "llama" };
        return null;
      });
      await userEvent.selectOptions(engineSelect(BIG), "llama");
      await waitFor(() =>
        expect(screen.queryByTestId("model-engine-error")).toBeNull(),
      );
      await waitFor(() =>
        expect(engineRows()[0]).toEqual([BIG, "llama", false]),
      );
    });

    it("says when the engine of each model can't be read", async () => {
      setup((backend) => {
        withPack()(backend);
        backend.engine.failures.set("model_engines", {
          kind: "database",
          message: "locked",
        });
      });
      const alert = await screen.findByTestId("model-engines-error");
      expect(alert.textContent).toBe(
        "Couldn't read the engine of each model: locked",
      );
      expect(screen.queryAllByTestId("model-engine")).toEqual([]);
    });

    it("writes the pill and the engine card from the catalogs", async () => {
      const { simulator } = setup((backend) => {
        withPack()(backend);
        backend.running = [runningModel(BIG, { servedBy: "colibri" })];
      });
      await screen.findByTestId("model-engines");
      await loadedCard();
      usePseudoLanguage();
      await waitFor(() =>
        expect(screen.getByTestId("served-by-colibri").textContent).toBe(
          "⟦Colibrì⟧",
        ),
      );
      expect(screen.getByTestId("served-by-colibri").title).toBe(
        "⟦Colibrì runs this model.⟧",
      );
      expect(optionTexts(engineSelect(BIG))).toEqual([
        "⟦Auto⟧",
        "⟦llama.cpp⟧",
        "⟦Colibrì⟧",
      ]);
      expect(engineSelect(BIG).getAttribute("aria-label")).toBe(
        "⟦Engine for Qwen3.8-Flash-Next:UD-IQ2_XS⟧",
      );
      simulator.handle("set_model_engine", () => {
        throw { kind: "database", message: "disk full" };
      });
      await userEvent.selectOptions(engineSelect(BIG), "colibri");
      await screen.findByTestId("model-engine-error");
      expect(
        untranslatedTexts(screen.getByTestId("model-engines"), [
          BIG,
          SMALL,
          "Qwen3.8-Flash-Next",
          "Qwen3-8B",
          "UD-IQ2_XS",
          "Q4_K_M",
          "unsloth",
          "disk full",
        ]),
      ).toEqual([]);
    });

    it("speaks French and Spanish", async () => {
      const { backend } = setup((backend) => {
        withPack()(backend);
        backend.running = [runningModel(BIG, { servedBy: "colibri" })];
      });
      await screen.findByTestId("model-engines");
      await loadedCard();
      speak(backend, "fr");
      const card = () => within(screen.getByTestId("model-engines"));
      expect(card().getByRole("heading").textContent).toBe("Moteur");
      const description = () =>
        document.getElementById(
          engineSelect(BIG).getAttribute("aria-describedby")!,
        )?.textContent;
      expect(description()).toBe(
        "Auto n'utilise Colibrì que si le modèle ne tient pas en mémoire. Changer le moteur d'un modèle chargé le décharge\u00a0; il est rechargé à sa prochaine utilisation.",
      );
      expect(engineSelect(BIG).getAttribute("aria-label")).toBe(
        "Moteur de Qwen3.8-Flash-Next:UD-IQ2_XS",
      );
      expect(screen.getByTestId("served-by-colibri").title).toBe(
        "Colibrì fait tourner ce modèle.",
      );
      speak(backend, "es");
      expect(card().getByRole("heading").textContent).toBe("Motor");
      expect(description()).toBe(
        "Auto solo usa Colibrì cuando el modelo no cabe en memoria. Cambiar el motor de un modelo cargado lo libera; se vuelve a cargar la próxima vez que lo uses.",
      );
      expect(screen.getByTestId("served-by-colibri").title).toBe(
        "Colibrì ejecuta este modelo.",
      );
    });
  });

  it("speaks French and Spanish: steps, plural, sizes, details", async () => {
    const now = Date.now();
    const { backend } = setup((backend) => {
      backend.running = [
        runningModel("qwen3:0.6b", { expiresAt: now + 4.5 * MINUTE }),
        runningModel("gemma3:270m", { kept: true }),
      ];
    });
    await loadedCard();
    speak(backend, "fr");
    const slider = screen.getByRole("slider", {
      name: "Garder les modèles chargés",
    });
    expect(slider.getAttribute("aria-valuetext")).toBe("Par défaut");
    expect(
      [
        ...slider
          .closest("[class*=justify-between]")!
          .querySelectorAll(".text-xs"),
      ].map((label) => label.textContent),
    ).toEqual([
      "Par défaut",
      "1 min",
      "5 min",
      "15 min",
      "30 min",
      "1 heure",
      "4 heures",
      "Toujours",
    ]);
    expect(
      screen.getByRole("switch", { name: "Précharger le modèle choisi" }),
    ).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Modèles chargés" }));
    expect(screen.getByTestId("loaded-models-summary").textContent).toBe(
      "2 modèles chargés · 2,0 Go en mémoire",
    );
    expect(rows()).toEqual([
      [
        "qwen3:0.6b",
        "1,0 Go · 100 % GPU · contexte de 4k · Déchargement dans 4 minutes",
      ],
      ["gemma3:270m", "1,0 Go · 100 % GPU · contexte de 4k · Reste chargé"],
    ]);
    expect(screen.getByRole("button", { name: "Tout décharger" })).toBeTruthy();

    speak(backend, "es");
    await userEvent.click(
      within(
        screen
          .getAllByTestId("loaded-model")
          .find((row) => row.dataset.model === "gemma3:270m")!,
      ).getByRole("button", { name: "Liberar" }),
    );
    await waitFor(() =>
      expect(screen.getByTestId("loaded-models-summary").textContent).toBe(
        "1 modelo cargado · 1,0 GB en memoria",
      ),
    );
    expect(screen.getByLabelText("Cargar un modelo")).toBeTruthy();
  });
});
