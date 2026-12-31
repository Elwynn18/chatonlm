// Section « Colibrì » de la ligne « Engine » face au faux moteur : cachée
// sur un système sans pack, offre (taille lue dans l'état, logiciel tiers,
// lien du projet), accord demandé avant l'installation, progression et
// annulation, vérification, retrait en cours, pack installé (interrupteur,
// retrait), échecs par code, pack périmé, erreurs des commandes, langues ;
// échecs de Colibrì pendant la session (modèles rendus au moteur intégré).

import { QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  cleanup,
  configure,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, onTestFinished, vi } from "vitest";
import type { ColibriError } from "@/bindings/ColibriError";
import type { ColibriStatus } from "@/bindings/ColibriStatus";
import type { CudaStatus } from "@/bindings/CudaStatus";
import { setLanguage } from "@/i18n";
import { colibriStatusKey } from "@/lib/engine";
import { createQueryClient } from "@/lib/queryClient";
import {
  COLIBRI_DOWNLOAD_BYTES,
  ENGINE_GPU,
  fakeEngine,
  noColibri,
} from "@/test/engine";
import { untranslatedTexts, usePseudoLanguage } from "@/test/i18n";
import { installSimulator } from "@/test/simulator";
import { EngineRow } from "./Engine";

configure({ asyncUtilTimeout: 5000 });
vi.setConfig({ testTimeout: 30_000 });

const MIB = 1024 ** 2;

/** Système avec pack, pas installé. */
const SUPPORTED: ColibriStatus = { ...noColibri(), supported: true };

const THIRD_PARTY =
  "Colibrì is third-party software by Vincenzo Fornaro, under the Apache-2.0 license. ChatonLM downloads it from its author's release page on GitHub and checks its fingerprints. Its programs are not signed.";

/** La ligne « Engine » ; `colibri` retouche l'état du pack Colibrì. */
function renderRow(
  colibri: Partial<ColibriStatus> = {},
  cuda: Partial<CudaStatus> = {},
) {
  const simulator = installSimulator();
  const engine = fakeEngine(simulator);
  Object.assign(engine.colibri, SUPPORTED, colibri);
  Object.assign(engine.cuda, cuda);
  simulator.handle("open_external", () => null);
  const queryClient = createQueryClient();
  const view = render(
    <QueryClientProvider client={queryClient}>
      <EngineRow descriptionId="engine-description" />
    </QueryClientProvider>,
  );
  onTestFinished(() => {
    cleanup();
    queryClient.clear();
  });
  return { simulator, engine, queryClient, ...view };
}

const section = () => within(screen.getByTestId("engine-colibri"));

describe("Colibrì pack", () => {
  it("is hidden on a system without a pack, and without the engine", async () => {
    const { simulator } = renderRow({ supported: false });
    await waitFor(() =>
      expect(simulator.callsTo("colibri_status")).toHaveLength(1),
    );
    await screen.findByTestId("engine-acceleration");
    expect(screen.queryByTestId("engine-colibri")).toBeNull();
    cleanup();
    // Moteur absent de l'installation : aucune section de pack.
    const simulator2 = installSimulator();
    const engine = fakeEngine(simulator2);
    Object.assign(engine.colibri, SUPPORTED);
    engine.status.available = false;
    const queryClient = createQueryClient();
    render(
      <QueryClientProvider client={queryClient}>
        <EngineRow descriptionId="engine-description" />
      </QueryClientProvider>,
    );
    onTestFinished(() => queryClient.clear());
    await screen.findByRole("alert");
    expect(screen.queryByTestId("engine-colibri")).toBeNull();
  });

  it("says what the pack is for, its size from the state, and that it is third-party", async () => {
    const { simulator } = renderRow();
    expect(
      (await screen.findByTestId("engine-colibri-offer")).textContent,
    ).toBe(
      "Runs models larger than this computer's memory by reading their experts from the disk. Optional download of about 114 MB.",
    );
    // Ce qu'un modèle servi par Colibrì ne fait pas, dit avant d'installer.
    expect(screen.getByTestId("engine-colibri-limits").textContent).toBe(
      "A model run by Colibrì only answers conversations: no Workshop, Study, Proofread, attached images or autocomplete.",
    );
    expect(section().getByRole("heading").textContent).toBe(
      "Models larger than memory (Colibrì)",
    );
    expect(screen.getByTestId("engine-colibri-third-party").textContent).toBe(
      THIRD_PARTY,
    );
    expect(screen.queryByRole("alert")).toBeNull();
    await userEvent.click(
      screen.getByRole("button", { name: "Colibrì on GitHub" }),
    );
    expect(simulator.callsTo("open_external")).toEqual([
      { url: "https://github.com/JustVugg/colibri" },
    ]);
    // La taille suit l'état (jamais en dur).
    await simulator.emitEvent("engine-colibri", {
      ...SUPPORTED,
      downloadBytes: 98_590_185,
    } satisfies ColibriStatus);
    await waitFor(() =>
      expect(screen.getByTestId("engine-colibri-offer").textContent).toContain(
        "about 94 MB.",
      ),
    );
    expect(COLIBRI_DOWNLOAD_BYTES).toBe(119_302_790);
  });

  it("comes under the NVIDIA section", async () => {
    renderRow(
      {},
      {
        compat: "compatible",
        gpuName: ENGINE_GPU,
        driver: "615.78.08",
        compute: "8.6",
      },
    );
    const colibri = await screen.findByTestId("engine-colibri");
    const cuda = await screen.findByTestId("engine-cuda");
    expect(
      cuda.compareDocumentPosition(colibri) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("asks for the user's agreement before installing", async () => {
    const { simulator } = renderRow();
    await userEvent.click(
      await screen.findByRole("button", { name: "Install…" }),
    );
    const consent = within(screen.getByTestId("engine-colibri-consent"));
    expect(
      consent.getByText(
        "Installing the Colibrì pack adds programs to this computer that the authors of ChatonLM did not write and that are not signed.",
      ),
    ).toBeTruthy();
    // Tiers, source et binaires non signés redits sur l'écran de l'accord.
    expect(consent.getByText(THIRD_PARTY)).toBeTruthy();
    const confirm = consent.getByRole("button", { name: "Install" });
    expect((confirm as HTMLButtonElement).disabled).toBe(true);
    await userEvent.click(confirm);
    expect(simulator.callsTo("colibri_install")).toEqual([]);
    await userEvent.click(
      consent.getByRole("checkbox", {
        name: "I want to install this third-party software",
      }),
    );
    await userEvent.click(confirm);
    await waitFor(() =>
      expect(simulator.callsTo("colibri_install")).toEqual([{ accept: true }]),
    );
    // Retour à l'offre (l'état suivant vient de l'événement), accord oublié.
    await screen.findByTestId("engine-colibri-offer");
    await userEvent.click(screen.getByRole("button", { name: "Install…" }));
    expect((screen.getByRole("checkbox") as HTMLInputElement).checked).toBe(
      false,
    );
    // « Cancel » revient sans rien installer.
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByTestId("engine-colibri-consent")).toBeNull();
    expect(simulator.callsTo("colibri_install")).toHaveLength(1);
  });

  it("follows the download, the check and the removal", async () => {
    const { simulator } = renderRow();
    await screen.findByTestId("engine-colibri-offer");
    await simulator.emitEvent("engine-colibri", {
      ...SUPPORTED,
      phase: "downloading",
      completedBytes: 25 * MIB,
      totalBytes: 100 * MIB,
      // Une erreur d'avant n'est pas montrée pendant le travail.
      error: "network",
    } satisfies ColibriStatus);
    const bar = await screen.findByRole("progressbar", {
      name: "Download of the Colibrì pack",
    });
    expect(bar.getAttribute("aria-valuenow")).toBe("25");
    expect(screen.getByTestId("engine-colibri-progress").textContent).toContain(
      "Downloading: 25 MB of 100 MB (25%)",
    );
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("button", { name: "Install…" })).toBeNull();
    await userEvent.click(section().getByRole("button", { name: "Cancel" }));
    await waitFor(() =>
      expect(simulator.callsTo("colibri_cancel")).toHaveLength(1),
    );

    await simulator.emitEvent("engine-colibri", {
      ...SUPPORTED,
      phase: "verifying",
    } satisfies ColibriStatus);
    await waitFor(() =>
      expect(
        screen.getByTestId("engine-colibri-progress").textContent,
      ).toContain("Checking and installing…"),
    );
    expect(screen.queryByRole("progressbar")).toBeNull();
    await userEvent.click(section().getByRole("button", { name: "Cancel" }));
    await waitFor(() =>
      expect(simulator.callsTo("colibri_cancel")).toHaveLength(2),
    );

    // Retrait en cours : rien à annuler.
    await simulator.emitEvent("engine-colibri", {
      ...SUPPORTED,
      phase: "removing",
    } satisfies ColibriStatus);
    await waitFor(() =>
      expect(screen.getByTestId("engine-colibri-progress").textContent).toBe(
        "Removing…",
      ),
    );
    expect(section().queryByRole("button")).toBeNull();
  });

  it("shows the installed pack, turns it off and removes it", async () => {
    const { simulator } = renderRow({
      phase: "installed",
      installedBytes: 354 * MIB,
      active: true,
    });
    expect(
      (await screen.findByTestId("engine-colibri-state")).textContent,
    ).toBe(
      "On: models larger than memory can run with Colibrì. Version 2.5.0 installed (354 MB).",
    );
    // Toujours dit : logiciel tiers.
    expect(screen.getByTestId("engine-colibri-third-party")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Install…" })).toBeNull();
    const toggle = screen.getByRole("switch", { name: "Use Colibrì" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    await userEvent.click(toggle);
    await waitFor(() =>
      expect(simulator.callsTo("colibri_set_enabled")).toEqual([
        { enabled: false },
      ]),
    );
    await simulator.emitEvent("engine-colibri", {
      ...SUPPORTED,
      phase: "installed",
      installedBytes: 354 * MIB,
      enabled: false,
    } satisfies ColibriStatus);
    await waitFor(() =>
      expect(screen.getByTestId("engine-colibri-state").textContent).toBe(
        "Off: Colibrì is not used. Version 2.5.0 installed (354 MB).",
      ),
    );
    expect(
      screen
        .getByRole("switch", { name: "Use Colibrì" })
        .getAttribute("aria-checked"),
    ).toBe("false");
    await userEvent.click(screen.getByRole("switch", { name: "Use Colibrì" }));
    await waitFor(() =>
      expect(simulator.callsTo("colibri_set_enabled")).toEqual([
        { enabled: false },
        { enabled: true },
      ]),
    );
    await userEvent.click(section().getByRole("button", { name: "Remove" }));
    await waitFor(() =>
      expect(simulator.callsTo("colibri_remove")).toHaveLength(1),
    );
  });

  it("turns off the switch and Remove while the engine answers an action, so a second click starts nothing", async () => {
    const { simulator } = renderRow({
      phase: "installed",
      installedBytes: 354 * MIB,
      active: true,
    });
    await screen.findByTestId("engine-colibri-state");
    const toggle = () =>
      screen.getByRole<HTMLButtonElement>("switch", { name: "Use Colibrì" });
    const remove = () =>
      section().getByRole<HTMLButtonElement>("button", { name: "Remove" });
    // Le retrait attend le moteur (déchargement du modèle servi).
    const calls: (() => void)[] = [];
    simulator.handle(
      "colibri_remove",
      () => new Promise<null>((resolve) => calls.push(() => resolve(null))),
    );
    expect(toggle().disabled || remove().disabled).toBe(false);
    await userEvent.click(remove());
    await waitFor(() => expect(remove().disabled).toBe(true));
    expect(toggle().disabled).toBe(true);
    // Second clic, et l'interrupteur : rien de plus ne part.
    await userEvent.click(remove());
    await userEvent.click(toggle());
    expect(calls).toHaveLength(1);
    expect(simulator.callsTo("colibri_set_enabled")).toEqual([]);
    // Le lien du projet n'est pas une action du pack : il reste ouvert.
    await userEvent.click(
      screen.getByRole("button", { name: "Colibrì on GitHub" }),
    );
    expect(simulator.callsTo("open_external")).toHaveLength(1);
    // Réponse du moteur : tout redevient actif.
    act(() => calls[0]());
    await waitFor(() => expect(remove().disabled).toBe(false));
    expect(toggle().disabled).toBe(false);
  });

  it("turns off Install while the engine answers, so a second click installs once", async () => {
    const { simulator } = renderRow();
    await userEvent.click(await screen.findByTestId("engine-colibri-download"));
    await userEvent.click(screen.getByRole("checkbox"));
    const calls: (() => void)[] = [];
    simulator.handle(
      "colibri_install",
      () => new Promise<null>((resolve) => calls.push(() => resolve(null))),
    );
    const confirm = () =>
      screen.getByRole<HTMLButtonElement>("button", { name: "Install" });
    await userEvent.click(confirm());
    await waitFor(() => expect(confirm().disabled).toBe(true));
    await userEvent.click(confirm());
    expect(calls).toHaveLength(1);
    act(() => calls[0]());
    await waitFor(() =>
      expect(screen.queryByTestId("engine-colibri-consent")).toBeNull(),
    );
    expect(
      screen.getByTestId<HTMLButtonElement>("engine-colibri-download").disabled,
    ).toBe(false);
  });

  it("says each failure from its code, with the engine's detail apart", async () => {
    const { simulator } = renderRow();
    await screen.findByTestId("engine-colibri-offer");
    const cases: [ColibriError, string | null, string][] = [
      [
        "network",
        "HTTP 404",
        "The download of the Colibrì pack failed. Check your internet connection, then try again: the download resumes where it stopped.",
      ],
      [
        "checksum",
        "colibri-engine.tar.gz",
        "A file received isn't the one ChatonLM expects: nothing was installed. Try again; update ChatonLM if this keeps happening.",
      ],
      ["space", null, "Not enough free disk space for the Colibrì pack."],
      [
        "extraction",
        "unsafe path: ../x",
        "The Colibrì pack couldn't be unpacked safely: nothing was installed.",
      ],
      [
        "verification",
        "qwen36: wrong SHA-256",
        "The Colibrì pack doesn't match its own file list: nothing was installed.",
      ],
      ["io", "disk error", "The Colibrì pack couldn't be written to the disk."],
    ];
    for (const [error, errorDetail, text] of cases) {
      await simulator.emitEvent("engine-colibri", {
        ...SUPPORTED,
        error,
        errorDetail,
      } satisfies ColibriStatus);
      await waitFor(() =>
        expect(screen.getByRole("alert").firstChild?.textContent).toBe(text),
      );
      if (errorDetail === null) {
        expect(screen.queryByTestId("engine-colibri-detail")).toBeNull();
      } else {
        expect(screen.getByTestId("engine-colibri-detail").textContent).toBe(
          `Details: ${errorDetail}`,
        );
      }
      // L'offre reste là : on peut réessayer.
      expect(screen.getByRole("button", { name: "Install…" })).toBeTruthy();
    }
    // Bibliothèque absente : nommée dans la phrase, pas en détail.
    await simulator.emitEvent("engine-colibri", {
      ...SUPPORTED,
      error: "missingLibrary",
      errorDetail: "libgomp.so.1",
    } satisfies ColibriStatus);
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toBe(
        "Colibrì needs the system library libgomp.so.1, which is missing on this computer. Install it (package libgomp1 or libgomp, depending on the distribution), then try again.",
      ),
    );
    // Arrêt demandé : dit, sans alerte.
    await simulator.emitEvent("engine-colibri", {
      ...SUPPORTED,
      error: "cancelled",
    } satisfies ColibriStatus);
    expect(
      (await screen.findByTestId("engine-colibri-cancelled")).textContent,
    ).toBe("Installation stopped. Starting it again resumes where it stopped.");
    expect(screen.queryByRole("alert")).toBeNull();
    // Échec alors qu'un pack est installé : dit sous le pack.
    await simulator.emitEvent("engine-colibri", {
      ...SUPPORTED,
      phase: "installed",
      installedBytes: MIB,
      error: "network",
    } satisfies ColibriStatus);
    await screen.findByTestId("engine-colibri-state");
    expect(screen.getByRole("alert").textContent).toContain(
      "The download of the Colibrì pack failed.",
    );
  });

  it("shows a stale pack and the refusal of a command", async () => {
    const { engine } = renderRow({ stale: true });
    expect(
      (await screen.findByTestId("engine-colibri-offer")).textContent,
    ).toBe(
      "The Colibrì pack on this computer is for another version. Install it again to use Colibrì.",
    );
    engine.failures.set("colibri_install", {
      kind: "invalid",
      message: "this computer can't use the Colibrì pack",
    });
    await userEvent.click(screen.getByRole("button", { name: "Install…" }));
    await userEvent.click(screen.getByRole("checkbox"));
    await userEvent.click(screen.getByRole("button", { name: "Install" }));
    expect((await screen.findByRole("alert")).textContent).toBe(
      "The Colibrì pack couldn't be changed: this computer can't use the Colibrì pack",
    );
    // L'accord reste affiché : rien n'a été lancé.
    expect(screen.getByTestId("engine-colibri-consent")).toBeTruthy();
  });

  it("says when its state can't be read", async () => {
    const simulator = installSimulator();
    const engine = fakeEngine(simulator);
    engine.failures.set("colibri_status", {
      kind: "internal",
      message: "boom",
    });
    const queryClient = createQueryClient();
    render(
      <QueryClientProvider client={queryClient}>
        <EngineRow descriptionId="engine-description" />
      </QueryClientProvider>,
    );
    onTestFinished(() => {
      cleanup();
      queryClient.clear();
    });
    expect((await screen.findByRole("alert")).textContent).toBe(
      "Could not read the state of the Colibrì pack: boom",
    );
  });

  describe("failures of this session", () => {
    const INSTALLED: Partial<ColibriStatus> = {
      phase: "installed",
      installedBytes: 120 * MIB,
      active: true,
    };
    const BIG = "unsloth/Qwen3.8-Flash-Next-GGUF:UD-IQ2_XS";
    const died = {
      model: BIG,
      code: "died",
      detail: "exit code 1: RuntimeError: Vulkan device lost",
    };
    const failures = () =>
      screen
        .queryAllByTestId("engine-colibri-failure")
        .map((line) => line.textContent);

    it("shows nothing when Colibrì never failed", async () => {
      const { simulator } = renderRow(INSTALLED);
      await screen.findByTestId("engine-colibri-state");
      await waitFor(() =>
        expect(simulator.callsTo("colibri_failures")).toHaveLength(1),
      );
      expect(screen.queryByTestId("engine-colibri-failures")).toBeNull();
    });

    it("says why Colibrì gave a model back to the built-in engine, with the engine's detail as is", async () => {
      const { engine } = renderRow(INSTALLED);
      engine.colibriFailures = [
        died,
        // Sans détail : la phrase sans raison, jamais le code du moteur.
        { model: "unsloth/Qwen3-8B-GGUF:Q4_K_M", code: "notOurs", detail: "" },
      ];
      const block = await screen.findByTestId("engine-colibri-failures");
      expect(failures()).toEqual([
        "Colibrì could not start during this session (Qwen3.8-Flash-Next:UD-IQ2_XS): exit code 1: RuntimeError: Vulkan device lost",
        "Colibrì could not start during this session (Qwen3-8B:Q4_K_M).",
      ]);
      expect(block.textContent).not.toContain("notOurs");
      expect(
        within(block).getByText(/^The built-in engine runs/).textContent,
      ).toBe(
        "The built-in engine runs these models until ChatonLM restarts, or until Colibrì is turned off and on again.",
      );
      // Une information de la session, pas une alerte.
      expect(screen.queryByRole("alert")).toBeNull();
      // Sous la section du pack.
      expect(section().getByTestId("engine-colibri-failures")).toBe(block);
    });

    it("reads them again when the models of the engine change, and when the pack changes", async () => {
      const { simulator, engine } = renderRow(INSTALLED);
      await screen.findByTestId("engine-colibri-state");
      await waitFor(() =>
        expect(simulator.callsTo("colibri_failures")).toHaveLength(1),
      );
      expect(failures()).toEqual([]);
      // Colibrì échoue : le moteur annonce ses modèles (repli sur le
      // moteur intégré).
      engine.colibriFailures = [died];
      await simulator.emitEvent("engine-models", []);
      await waitFor(() => expect(failures()).toHaveLength(1));
      // Pack désactivé puis réactivé : le moteur oublie les échecs.
      engine.colibriFailures = [];
      await simulator.emitEvent("engine-colibri", {
        ...SUPPORTED,
        ...INSTALLED,
      } satisfies ColibriStatus);
      await waitFor(() => expect(failures()).toEqual([]));
      expect(screen.queryByTestId("engine-colibri-failures")).toBeNull();
    });

    it("stays silent when they can't be read", async () => {
      const simulator = installSimulator();
      const engine = fakeEngine(simulator);
      Object.assign(engine.colibri, SUPPORTED, INSTALLED);
      engine.failures.set("colibri_failures", {
        kind: "internal",
        message: "boom",
      });
      const queryClient = createQueryClient();
      render(
        <QueryClientProvider client={queryClient}>
          <EngineRow descriptionId="engine-description" />
        </QueryClientProvider>,
      );
      onTestFinished(() => {
        cleanup();
        queryClient.clear();
      });
      await screen.findByTestId("engine-colibri-state");
      await waitFor(() =>
        expect(simulator.callsTo("colibri_failures")).toHaveLength(1),
      );
      expect(screen.queryByTestId("engine-colibri-failures")).toBeNull();
      expect(screen.queryByRole("alert")).toBeNull();
    });

    it("is written from the catalogs", async () => {
      const { engine } = renderRow(INSTALLED);
      engine.colibriFailures = [died];
      await screen.findByTestId("engine-colibri-failures");
      usePseudoLanguage();
      await waitFor(() => expect(failures()[0]).toMatch(/^⟦/));
      expect(
        untranslatedTexts(screen.getByTestId("engine-colibri-failures"), [
          "Qwen3.8-Flash-Next",
          "UD-IQ2_XS",
          died.detail,
        ]),
      ).toEqual([]);
    });

    it("speaks French and Spanish", async () => {
      const { engine } = renderRow(INSTALLED);
      engine.colibriFailures = [died];
      await screen.findByTestId("engine-colibri-failures");
      act(() => setLanguage("fr"));
      expect(failures()).toEqual([
        "Colibrì n'a pas pu démarrer pendant cette session (Qwen3.8-Flash-Next:UD-IQ2_XS)\u00a0: exit code 1: RuntimeError: Vulkan device lost",
      ]);
      act(() => setLanguage("es"));
      expect(failures()).toEqual([
        "Colibrì no pudo iniciarse durante esta sesión (Qwen3.8-Flash-Next:UD-IQ2_XS): exit code 1: RuntimeError: Vulkan device lost",
      ]);
    });

    it("says a failure without detail in the three languages, from the catalogs", async () => {
      const { engine } = renderRow(INSTALLED);
      engine.colibriFailures = [
        { model: BIG, code: "readyTimeout", detail: "" },
      ];
      await screen.findByTestId("engine-colibri-failures");
      act(() => setLanguage("fr"));
      expect(failures()).toEqual([
        "Colibrì n'a pas pu démarrer pendant cette session (Qwen3.8-Flash-Next:UD-IQ2_XS).",
      ]);
      act(() => setLanguage("es"));
      expect(failures()).toEqual([
        "Colibrì no pudo iniciarse durante esta sesión (Qwen3.8-Flash-Next:UD-IQ2_XS).",
      ]);
      usePseudoLanguage();
      await waitFor(() => expect(failures()[0]).toMatch(/^⟦/));
      expect(
        untranslatedTexts(screen.getByTestId("engine-colibri-failures"), [
          "Qwen3.8-Flash-Next",
          "UD-IQ2_XS",
        ]),
      ).toEqual([]);
    });
  });

  it("speaks French and Spanish", async () => {
    renderRow();
    await screen.findByTestId("engine-colibri-offer");
    act(() => setLanguage("fr"));
    expect(screen.getByTestId("engine-colibri-offer").textContent).toBe(
      "Fait tourner des modèles plus gros que la mémoire de cet ordinateur en lisant leurs experts sur le disque. Téléchargement facultatif d'environ 114\u00a0Mo.",
    );
    expect(screen.getByRole("button", { name: "Installer…" })).toBeTruthy();
    act(() => setLanguage("es"));
    expect(screen.getByRole("button", { name: "Instalar…" })).toBeTruthy();
    expect(
      screen.getByTestId("engine-colibri-third-party").textContent,
    ).toContain("programa de terceros de Vincenzo Fornaro");
  });

  it("has every text translated", async () => {
    usePseudoLanguage();
    const { container, simulator, queryClient } = renderRow({
      error: "verification",
      errorDetail: "qwen36: wrong SHA-256",
    });
    await userEvent.click(await screen.findByTestId("engine-colibri-download"));
    await screen.findByTestId("engine-colibri-consent");
    const allowed = ["v0.9.0", ENGINE_GPU, "qwen36: wrong SHA-256"];
    expect(untranslatedTexts(container, allowed)).toEqual([]);
    for (const status of [
      { phase: "downloading", completedBytes: MIB, totalBytes: 4 * MIB },
      { phase: "verifying" },
      { phase: "removing" },
      { phase: "installed", installedBytes: MIB, error: "cancelled" },
      { stale: true, error: "missingLibrary", errorDetail: "libgomp.so.1" },
      { error: "network" },
      { error: "checksum" },
      { error: "space" },
      { error: "extraction" },
      { error: "io" },
    ] satisfies Partial<ColibriStatus>[]) {
      const emitted = { ...SUPPORTED, ...status } satisfies ColibriStatus;
      await simulator.emitEvent("engine-colibri", emitted);
      await waitFor(() =>
        expect(queryClient.getQueryData(colibriStatusKey)).toEqual(emitted),
      );
      await act(async () => {});
      expect(untranslatedTexts(container, allowed)).toEqual([]);
    }
  });
});
