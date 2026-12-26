// Nouveau projet de l'Atelier face au simulateur : curseur d'autonomie (niveau
// des réglages d'abord, Maj+Tab dans la tâche passe au suivant, aussi sous
// WebKitGTK qui donne la touche « Unidentified », Tab seul ne le change pas),
// modèle (Auto et modèle retenu, avertissements montrés, refus qui empêche le
// lancement), stratégies « bientôt » grisées, nom du dossier proposé puis
// modifié, pièces jointes (sélecteur natif, image refusée), création (requête
// envoyée, vue du projet ouverte), refus du moteur ; liens (nature proposée
// par le moteur, pastille modifiable, retrait, adresse refusée dite en clair,
// doublon, huit au plus, lien resté dans le champ), fichiers audio et vidéo
// (sélecteur de la Transcription, dépôt : jamais envoyés à la zone de
// préparation), recherche documentée grisée web coupé ; textes traduits.

import {
  act,
  configure,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { setLanguage } from "@/i18n";
import { setSidebarOpen } from "@/lib/sidebar";
import { type FakeBackend, fakeBackend } from "@/test/backend";
import { untranslatedTexts, usePseudoLanguage } from "@/test/i18n";
import { renderApp } from "@/test/renderApp";
import { installSimulator } from "@/test/simulator";

configure({ asyncUtilTimeout: 5000 });
vi.setConfig({ testTimeout: 30_000 });

function setup(prepare: (backend: FakeBackend) => void = () => {}) {
  const simulator = installSimulator();
  const backend = fakeBackend(simulator, {
    files: {
      "/docs/notes.md": {},
      "/docs/brief.pdf": {},
      "/docs/photo.png": {},
    },
  });
  prepare(backend);
  act(() => setSidebarOpen(true));
  const app = renderApp("/workshop/new");
  return { simulator, backend, workshop: backend.workshop, app };
}

const task = () =>
  screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "What should the Workshop do?",
  });
const level = () =>
  screen.getByTestId("workshop-autonomy").getAttribute("data-level");
const help = () => screen.getByTestId("workshop-autonomy-help").textContent;
const startButton = () =>
  screen.getByRole<HTMLButtonElement>("button", { name: "Start the project" });

async function ready() {
  await screen.findByTestId("workshop-form");
  // Réglages lus (autonomie proposée) et modèle vérifié.
  await screen.findByTestId("workshop-model-check");
}

describe("New Workshop project", () => {
  it("starts at the settings' autonomy and moves to the next level with Shift+Tab in the task", async () => {
    const user = userEvent.setup();
    setup((b) => {
      b.workshop.settings.autonomy = "acceptActions";
    });
    await ready();
    await waitFor(() => expect(level()).toBe("acceptActions"));
    expect(help()).toBe(
      "It asks you to approve the plan only; then it works on its own, web included.",
    );
    // Le niveau actif est en aplat roux, texte encre.
    const active = screen
      .getAllByTestId("workshop-autonomy-level")
      .find((label) => label.getAttribute("data-level") === "acceptActions")!;
    expect(active.className).toContain("bg-accent");
    expect(active.className).toContain("text-neutral-900");

    await user.click(task());
    await user.keyboard("{Shift>}{Tab}{/Shift}");
    expect(level()).toBe("autonomous");
    expect(document.activeElement).toBe(task());
    expect(help()).toBe(
      "It asks nothing: its questions become written assumptions, and it approves its own plan.",
    );
    // WebKitGTK : Maj+Tab arrive en « Unidentified », code « Tab ».
    const event = fireEvent.keyDown(task(), {
      key: "Unidentified",
      code: "Tab",
      shiftKey: true,
    });
    expect(event).toBe(false); // empêché : le focus ne part pas
    expect(level()).toBe("plan");
    await user.keyboard("{Shift>}{Tab}{/Shift}");
    expect(level()).toBe("ask");
    // Tab seul : le focus suit son cours, le niveau ne change pas.
    await user.keyboard("{Tab}");
    expect(level()).toBe("ask");
    expect(document.activeElement).not.toBe(task());
    // Le niveau se choisit aussi à la souris.
    await user.click(screen.getByRole("radio", { name: "Plan" }));
    expect(level()).toBe("plan");
  });

  it("describes the shortcut to the task, and lets Escape then Shift+Tab leave the task once", async () => {
    const user = userEvent.setup();
    setup();
    await ready();
    const shortcut = screen.getByTestId("workshop-autonomy-shortcut");
    expect(shortcut.textContent).toBe(
      "Shift+Tab in the task changes it; Esc then Shift+Tab leaves the task.",
    );
    expect(task().getAttribute("aria-describedby")?.split(" ")).toEqual([
      screen.getByTestId("workshop-autonomy-help").id,
      shortcut.id,
    ]);

    await user.click(task());
    await waitFor(() => expect(level()).toBe("ask"));
    await user.keyboard("{Escape}{Shift>}{Tab}{/Shift}");
    expect(level()).toBe("ask");
    expect(document.activeElement).not.toBe(task());
    // Une fois seulement : de retour dans la tâche, Maj+Tab change le niveau.
    await user.click(task());
    await user.keyboard("{Shift>}{Tab}{/Shift}");
    expect(level()).toBe("acceptActions");
    expect(document.activeElement).toBe(task());
    // Échap puis une autre touche : Maj+Tab change de nouveau le niveau.
    await user.keyboard("{Escape}a{Shift>}{Tab}{/Shift}");
    expect(level()).toBe("autonomous");
    expect(document.activeElement).toBe(task());
  });

  it("shows the model the Workshop will use, its warnings, and refuses a model that can't be used", async () => {
    const user = userEvent.setup();
    const { simulator } = setup((b) => {
      b.workshop.modelCheck = (model) =>
        model === ""
          ? { model: "qwen3:0.6b", auto: true, warnings: [], error: null }
          : model === "qwen3.5:0.8b"
            ? {
                model,
                auto: false,
                warnings: ["tooSmall", "noThinking"],
                error: null,
              }
            : {
                model: null,
                auto: false,
                warnings: [],
                error: "contextTooSmall",
              };
    });
    await ready();
    expect(screen.getByTestId("workshop-model-check").textContent).toBe(
      "The Workshop will use qwen3:0.6b, chosen automatically.",
    );
    await user.type(task(), "Write a guide");
    expect(startButton().disabled).toBe(false);

    const model = screen.getByRole<HTMLSelectElement>("combobox", {
      name: "Model",
    });
    expect([...model.options].map((option) => option.value)).toEqual([
      "",
      "qwen3:0.6b",
      "qwen3.5:0.8b",
    ]);
    await user.selectOptions(model, "qwen3.5:0.8b");
    await waitFor(() =>
      expect(
        screen
          .getAllByTestId("workshop-model-warning")
          .map((item) => item.getAttribute("data-code")),
      ).toEqual(["tooSmall", "noThinking"]),
    );
    expect(screen.getByTestId("workshop-model-check").textContent).toContain(
      "This model is very small: the result will likely be poor.",
    );
    expect(simulator.callsTo("workshop_model_check")).toEqual([
      { model: null },
      { model: "qwen3.5:0.8b" },
    ]);
    // Avertissement seulement : le lancement reste permis.
    expect(startButton().disabled).toBe(false);

    await user.selectOptions(model, "qwen3:0.6b");
    const refusal = await screen.findByTestId("workshop-model-error");
    expect(refusal.textContent).toBe(
      "This model can't hold enough context for a project (at least 16,384 tokens).",
    );
    expect(screen.queryByTestId("workshop-open-hub")).toBeNull();
    expect(startButton().disabled).toBe(true);
  });

  it("says no model is installed and leads to the ModelHub", async () => {
    const user = userEvent.setup();
    const { app } = setup((b) => {
      b.workshop.modelCheck = () => ({
        model: null,
        auto: true,
        warnings: [],
        error: "noModel",
      });
    });
    const refusal = await screen.findByTestId("workshop-model-error");
    expect(refusal.textContent).toBe(
      "No model is installed. Download one in the ModelHub first.",
    );
    await user.type(task(), "Write a guide");
    expect(startButton().disabled).toBe(true);
    await user.click(screen.getByRole("link", { name: "Open the ModelHub" }));
    await waitFor(() => expect(app.path()).toBe("/hub"));
  });

  it("creates the project with the task, documents, autonomy, model, strategy and folder, then opens it", async () => {
    const user = userEvent.setup();
    const { simulator, backend, app } = setup((b) => {
      b.picks.push(["/docs/notes.md", "/docs/photo.png", "/docs/brief.pdf"]);
    });
    await ready();
    expect(startButton().disabled).toBe(true);
    await user.type(task(), "Guide : la permaculture ?{Enter}Pour débutants.");
    // Aucun nom tiré de la tâche : le projet se nomme au cadrage.
    const folder = screen.getByRole<HTMLInputElement>("textbox", {
      name: "Folder name",
    });
    expect(folder.value).toBe("");
    expect(folder.placeholder).toBe("Automatic: named after its subject");
    expect(screen.getByTestId("workshop-form").textContent).toContain(
      "Created in /home/user/Documents/ChatonLM",
    );

    await user.click(screen.getByRole("button", { name: "Attach documents" }));
    await waitFor(() =>
      expect(
        screen.getAllByTestId("workshop-attachment").map((c) => c.textContent),
      ).toEqual(["notes.md", "brief.pdf"]),
    );
    expect(
      screen.getByText("photo.png: a project can't use images"),
    ).toBeTruthy();

    // Stratégies que le moteur ne sait pas encore mener : grisées.
    const strategy = screen.getByRole<HTMLSelectElement>("combobox", {
      name: "Strategy",
    });
    expect(
      [...strategy.options].map((o) => [o.value, o.disabled, o.textContent]),
    ).toEqual([
      ["", false, "Auto (chosen for the task)"],
      ["generic", false, "General"],
      ["longForm", false, "Long-form writing"],
      ["research", false, "Documented research"],
      ["documents", false, "Document analysis"],
      ["code", true, "Code (soon)"],
    ]);
    await user.selectOptions(strategy, "longForm");
    await user.type(folder, "Permaculture");
    await user.click(task());
    await user.keyboard("{Shift>}{Tab}{/Shift}");
    expect(level()).toBe("acceptActions");

    await user.click(startButton());
    await waitFor(() => expect(app.path()).toBe("/workshop/1"));
    expect(simulator.callsTo("workshop_create")).toEqual([
      {
        project: {
          task: "Guide : la permaculture ?\nPour débutants.",
          attachmentIds: ["staged-1", "staged-3"],
          links: [],
          mediaPaths: [],
          autonomy: "acceptActions",
          strategy: "longForm",
          folderName: "Permaculture",
        },
      },
    ]);
    // Documents repris par le moteur ; l'image refusée, libérée.
    expect(backend.staged.size).toBe(0);
    expect(simulator.callsTo("unstage")).toEqual([{ ids: ["staged-2"] }]);
    await screen.findByTestId("workshop-project-view");
    expect(screen.getByTestId("workshop-project-title").textContent).toBe(
      "Guide : la permaculture ?",
    );
  });

  it("leaves the folder name to the engine when it isn't changed, and shows a refusal", async () => {
    const user = userEvent.setup();
    const { simulator, workshop } = setup();
    await ready();
    await user.type(task(), "Write a report");
    workshop.failures.set("workshop_create", {
      kind: "invalid",
      message: "The projects folder can't be created.",
    });
    await user.click(startButton());
    const error = await screen.findByTestId("workshop-create-error");
    expect(error.textContent).toBe("The projects folder can't be created.");
    expect(simulator.callsTo("workshop_create")[0].project).toEqual({
      task: "Write a report",
      attachmentIds: [],
      links: [],
      mediaPaths: [],
      autonomy: "ask",
    });
    expect(startButton().disabled).toBe(false);
  });

  it("adds links with the kind the engine proposes, lets it change, refuses a bad address in words, and sends them", async () => {
    const user = userEvent.setup();
    const { simulator, app } = setup();
    await ready();
    await user.type(task(), "Sum up these pages");
    const field = () =>
      screen.getByRole<HTMLInputElement>("textbox", { name: "Add a link" });
    const add = () =>
      screen.getByRole<HTMLButtonElement>("button", { name: "Add" });
    const shown = () =>
      screen
        .queryAllByTestId("workshop-link")
        .map((link) => [
          link.querySelector("span")!.textContent,
          link.getAttribute("data-kind"),
        ]);
    expect(add().disabled).toBe(true);

    // Une page : le moteur propose « page ».
    await user.type(field(), "  https://example.org/article ");
    await user.click(add());
    await waitFor(() =>
      expect(shown()).toEqual([["https://example.org/article", "page"]]),
    );
    expect(field().value).toBe("");
    // Une vidéo connue, ajoutée par Entrée, sans lancer le projet.
    await user.type(field(), "https://www.youtube.com/watch?v=abc{Enter}");
    await waitFor(() =>
      expect(shown()).toEqual([
        ["https://example.org/article", "page"],
        ["https://www.youtube.com/watch?v=abc", "media"],
      ]),
    );
    expect(simulator.callsTo("workshop_create")).toEqual([]);
    expect(simulator.callsTo("workshop_link_kind")).toEqual([
      { url: "https://example.org/article" },
      { url: "https://www.youtube.com/watch?v=abc" },
    ]);

    // La pastille se change : cette page est en fait une vidéo.
    const kind = screen.getByRole<HTMLSelectElement>("combobox", {
      name: "Kind of https://example.org/article",
    });
    expect([...kind.options].map((o) => o.textContent)).toEqual([
      "Web page",
      "Video or audio",
    ]);
    await user.selectOptions(kind, "media");
    expect(shown()[0]).toEqual(["https://example.org/article", "media"]);

    // Adresse refusée : la raison du moteur, le texte reste à corriger.
    await user.type(field(), "ftp://example.org/file");
    await user.click(add());
    const error = await screen.findByTestId("workshop-link-error");
    expect(error.textContent).toBe(
      "ftp://example.org/file: this is not a web address (it must start with http:// or https://)",
    );
    expect(error.getAttribute("role")).toBe("alert");
    expect(field().value).toBe("ftp://example.org/file");
    expect(shown()).toHaveLength(2);
    // Corriger efface le message ; un doublon est dit sans rien demander.
    await user.clear(field());
    expect(screen.queryByTestId("workshop-link-error")).toBeNull();
    await user.type(field(), "https://example.org/article");
    await user.click(add());
    expect(screen.getByTestId("workshop-link-error").textContent).toBe(
      "This link is already in the list.",
    );
    expect(simulator.callsTo("workshop_link_kind")).toHaveLength(3);
    await user.clear(field());

    // Retrait.
    await user.click(
      screen.getByRole("button", {
        name: "Remove https://www.youtube.com/watch?v=abc",
      }),
    );
    expect(shown()).toEqual([["https://example.org/article", "media"]]);

    // Un lien resté dans le champ part avec le projet.
    await user.type(field(), "https://example.org/other");
    await user.click(startButton());
    await waitFor(() => expect(app.path()).toBe("/workshop/1"));
    expect(simulator.callsTo("workshop_create")[0].project).toEqual({
      task: "Sum up these pages",
      attachmentIds: [],
      links: [
        { url: "https://example.org/article", kind: "media" },
        { url: "https://example.org/other", kind: "page" },
      ],
      mediaPaths: [],
      autonomy: "ask",
    });
  });

  it("doesn't start the project when the link left in the field is refused, and stops at eight links", async () => {
    const user = userEvent.setup();
    const { simulator } = setup();
    await ready();
    await user.type(task(), "Sum up these pages");
    const field = () =>
      screen.getByRole<HTMLInputElement>("textbox", { name: "Add a link" });
    await user.type(field(), "not an address");
    await user.click(startButton());
    expect(
      (await screen.findByTestId("workshop-link-error")).textContent,
    ).toContain("not an address: this is not a web address");
    expect(simulator.callsTo("workshop_create")).toEqual([]);
    await user.clear(field());

    for (let n = 1; n <= 8; n += 1) {
      await user.type(field(), `https://example.org/${n}{Enter}`);
      await waitFor(() =>
        expect(screen.getAllByTestId("workshop-link")).toHaveLength(n),
      );
    }
    // Huit liens : le champ se ferme et dit pourquoi.
    expect(field().disabled).toBe(true);
    expect(screen.getByTestId("workshop-form").textContent).toContain(
      "At most 8 links",
    );
    await user.click(
      screen.getByRole("button", { name: "Remove https://example.org/8" }),
    );
    expect(field().disabled).toBe(false);
  });

  it("takes audio and video files by their path, from the picker or a drop, never through the staging area", async () => {
    const user = userEvent.setup();
    let picked: string | null = "/videos/talk.mp4";
    const { simulator, app } = setup();
    simulator.handle("transcription_pick_file", () => picked);
    await ready();
    await user.type(task(), "Sum up this talk");
    const media = () =>
      screen.queryAllByTestId("workshop-media").map((chip) => chip.textContent);

    await user.click(
      screen.getByRole("button", { name: "Add audio or video" }),
    );
    await waitFor(() => expect(media()).toEqual(["talk.mp4"]));
    // Choisi deux fois : une seule pastille. Sélecteur annulé : rien.
    await user.click(
      screen.getByRole("button", { name: "Add audio or video" }),
    );
    picked = null;
    await user.click(
      screen.getByRole("button", { name: "Add audio or video" }),
    );
    await waitFor(() =>
      expect(simulator.callsTo("transcription_pick_file")).toHaveLength(3),
    );
    expect(media()).toEqual(["talk.mp4"]);
    // Un fichier qui n'est ni audio ni vidéo est refusé en clair.
    picked = "/docs/table.xlsx";
    await user.click(
      screen.getByRole("button", { name: "Add audio or video" }),
    );
    expect(
      (await screen.findByTestId("workshop-media-error")).textContent,
    ).toBe(
      "table.xlsx isn't an audio or video file the Workshop can transcribe.",
    );
    expect(media()).toEqual(["talk.mp4"]);

    // Dépôt : le document part à la zone de préparation, le son non.
    await waitFor(() =>
      expect(simulator.listening("tauri://drag-drop")).toBe(1),
    );
    await simulator.emitEvent("tauri://drag-drop", {
      paths: ["/docs/notes.md", "/music/Interview.MP3"],
      position: { x: 10, y: 20 },
    });
    await waitFor(() => expect(media()).toEqual(["talk.mp4", "Interview.MP3"]));
    await waitFor(() =>
      expect(
        screen.getAllByTestId("workshop-attachment").map((c) => c.textContent),
      ).toEqual(["notes.md"]),
    );
    expect(simulator.callsTo("stage_paths")).toEqual([
      { paths: ["/docs/notes.md"] },
    ]);
    expect(screen.queryByTestId("workshop-media-error")).toBeNull();

    await user.click(screen.getByRole("button", { name: "Remove talk.mp4" }));
    expect(media()).toEqual(["Interview.MP3"]);

    await user.click(startButton());
    await waitFor(() => expect(app.path()).toBe("/workshop/1"));
    expect(simulator.callsTo("workshop_create")[0].project).toEqual({
      task: "Sum up this talk",
      attachmentIds: ["staged-1"],
      links: [],
      mediaPaths: ["/music/Interview.MP3"],
      autonomy: "ask",
    });
  });

  it("greys documented research out with its reason when the web is off, and says document analysis needs a source", async () => {
    const user = userEvent.setup();
    const { simulator } = setup((b) => {
      b.workshop.settings.web = false;
    });
    await ready();
    const strategy = screen.getByRole<HTMLSelectElement>("combobox", {
      name: "Strategy",
    });
    await waitFor(() =>
      expect(
        [...strategy.options].map((o) => [o.value, o.disabled, o.textContent]),
      ).toEqual([
        ["", false, "Auto (chosen for the task)"],
        ["generic", false, "General"],
        ["longForm", false, "Long-form writing"],
        ["research", true, "Documented research (web search is off)"],
        ["documents", false, "Document analysis"],
        ["code", true, "Code (soon)"],
      ]),
    );
    expect(screen.getByTestId("workshop-strategy-web-off").textContent).toBe(
      "Documented research needs the web: turn on “Web search” in the Workshop settings to use it.",
    );

    // Analyse de documents sans rien de joint : prévenu ; un lien suffit.
    expect(screen.queryByTestId("workshop-strategy-no-source")).toBeNull();
    await user.selectOptions(strategy, "documents");
    expect(screen.getByTestId("workshop-strategy-no-source").textContent).toBe(
      "Document analysis needs at least one source: attach a document, an audio or video file, or add a link.",
    );
    await user.type(
      screen.getByRole("textbox", { name: "Add a link" }),
      "https://example.org/a{Enter}",
    );
    await screen.findByTestId("workshop-link");
    expect(screen.queryByTestId("workshop-strategy-no-source")).toBeNull();
    await user.type(task(), "Analyse this page");
    await user.click(startButton());
    await waitFor(() =>
      expect(simulator.callsTo("workshop_create")).toHaveLength(1),
    );
    expect(simulator.callsTo("workshop_create")[0].project).toMatchObject({
      strategy: "documents",
      links: [{ url: "https://example.org/a", kind: "page" }],
    });
  });

  it("offers documented research when the web is on", async () => {
    const user = userEvent.setup();
    const { simulator } = setup();
    await ready();
    expect(screen.queryByTestId("workshop-strategy-web-off")).toBeNull();
    await user.selectOptions(
      screen.getByRole("combobox", { name: "Strategy" }),
      "research",
    );
    await user.type(task(), "What do studies say about compost?");
    await user.click(startButton());
    await waitFor(() =>
      expect(simulator.callsTo("workshop_create")).toHaveLength(1),
    );
    expect(simulator.callsTo("workshop_create")[0].project).toMatchObject({
      strategy: "research",
    });
  });

  it("is translated: French, Spanish, no text outside the catalogs", async () => {
    const user = userEvent.setup();
    const { simulator } = setup((b) => {
      b.workshop.settings.web = false;
    });
    simulator.handle("transcription_pick_file", () => "/videos/talk.mp4");
    await ready();
    act(() => setLanguage("fr"));
    await waitFor(() =>
      expect(screen.getByRole("heading", { level: 1 }).textContent).toBe(
        "Atelier",
      ),
    );
    expect(help()).toBe(
      "Il vous demande d'approuver le plan, et avant chaque action qui a un effet (une recherche web, la lecture d'une page).",
    );
    expect(screen.getByTestId("workshop-autonomy").textContent).toContain(
      "Maj+Tab",
    );
    act(() => setLanguage("es"));
    await waitFor(() =>
      expect(screen.getByRole("heading", { level: 1 }).textContent).toBe(
        "Taller",
      ),
    );
    act(() => setLanguage("en"));
    await user.type(task(), "Write a guide");
    // Liens, fichier audio ou vidéo, refus et avertissements montrés.
    await user.type(
      screen.getByRole("textbox", { name: "Add a link" }),
      "https://example.org/a{Enter}",
    );
    await screen.findByTestId("workshop-link");
    await user.click(
      screen.getByRole("button", { name: "Add audio or video" }),
    );
    await screen.findByTestId("workshop-media");
    simulator.handle("transcription_pick_file", () => "/docs/table.xlsx");
    await user.click(
      screen.getByRole("button", { name: "Add audio or video" }),
    );
    await screen.findByTestId("workshop-media-error");
    await user.type(
      screen.getByRole("textbox", { name: "Add a link" }),
      "https://example.org/a",
    );
    await user.click(screen.getByRole("button", { name: "Add" }));
    await screen.findByTestId("workshop-link-error");
    act(() => setLanguage("fr"));
    await waitFor(() =>
      expect(screen.getByTestId("workshop-link-error").textContent).toBe(
        "Ce lien est déjà dans la liste.",
      ),
    );
    expect(screen.getByTestId("workshop-strategy-web-off").textContent).toBe(
      "La recherche documentée a besoin du web\u00a0: activez «\u00a0Recherche web\u00a0» dans les réglages de l'Atelier pour vous en servir.",
    );
    act(() => setLanguage("en"));

    usePseudoLanguage();
    const form = screen.getByTestId("workshop-form");
    expect(
      untranslatedTexts(form, [
        "Write a guide",
        "https://example.org/a",
        "/videos/talk.mp4",
        "talk.mp4",
        "table.xlsx",
        "qwen3:0.6b",
        "qwen3.5:0.8b",
        "/home/user/Documents/ChatonLM",
        ".txt, .md, .pdf, .docx",
      ]),
    ).toEqual([]);
    expect(within(form).getAllByRole("radio")).toHaveLength(4);
  });
});
