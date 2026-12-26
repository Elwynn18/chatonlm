// Sources d'un projet de l'Atelier face au simulateur (lot 4) : collecte
// vivante (frise, activité, panneau « Sources » : numéro, nature, nom, lien
// ouvert par le moteur, taille ; source pas encore lue, source en échec avec
// sa raison en clair, modèle de dictée à installer), prêt de la carte à la
// transcription, pages trouvées par la recherche, question des recherches
// web à permettre (une requête par ligne), rapport (sources citées ou non,
// lecture par notes, citations et nombres vérifiés, avertissements,
// vérifications des sources), échecs propres aux sources ; aucun code du
// moteur montré ; textes traduits.

import {
  act,
  configure,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Report } from "@/bindings/Report";
import type { WorkshopSourceReport } from "@/bindings/WorkshopSourceReport";
import { setLanguage } from "@/i18n";
import { setSidebarOpen } from "@/lib/sidebar";
import { type FakeBackend, fakeBackend } from "@/test/backend";
import { untranslatedTexts, usePseudoLanguage } from "@/test/i18n";
import { renderApp } from "@/test/renderApp";
import { installSimulator } from "@/test/simulator";
import { check, DEMO_REPORT } from "@/test/workshop";

configure({ asyncUtilTimeout: 5000 });
vi.setConfig({ testTimeout: 30_000 });

const PAGE = "https://example.org/article";
const VIDEO = "https://www.youtube.com/watch?v=abc";

/** Projet au travail avec une pièce jointe, deux liens et un fichier audio. */
function setup(
  prepare: (backend: FakeBackend) => void = () => {},
  path = "/workshop/1",
) {
  const simulator = installSimulator();
  const backend = fakeBackend(simulator);
  simulator.handle("open_external", () => null);
  const project = backend.workshop.seed({
    task: "What do studies say about compost?",
    state: "running",
    strategy: "research",
  });
  project.attachments = ["notes.md"];
  project.links = [
    { url: PAGE, kind: "page" },
    { url: VIDEO, kind: "media" },
  ];
  project.media = ["talk.mp4"];
  prepare(backend);
  act(() => setSidebarOpen(true));
  const app = renderApp(path);
  return { simulator, backend, workshop: backend.workshop, app };
}

const view = () => screen.getByTestId("workshop-project-view");
const activity = () => screen.getByTestId("workshop-activity-text").textContent;
const sources = () =>
  screen
    .getAllByTestId("workshop-source")
    .map((row) => [
      row.getAttribute("data-source"),
      row.getAttribute("data-state"),
      row.textContent,
    ]);
const source = (n: number) =>
  screen
    .getAllByTestId("workshop-source")
    .find((row) => row.getAttribute("data-source") === String(n))!;

function sourceReport(
  n: number,
  patch: Partial<WorkshopSourceReport> = {},
): WorkshopSourceReport {
  return {
    n,
    kind: "page",
    name: `Source ${n}`,
    url: null,
    chars: 4000,
    chunks: 0,
    notes: 0,
    quotesDropped: 0,
    landmarks: 0,
    landmarksMissing: 0,
    cited: false,
    ...patch,
  };
}

const RESEARCH_REPORT: Report = {
  ...DEMO_REPORT,
  strategy: "research",
  notChecked: [],
  checks: [
    check("uncited", false),
    check("quote", false, {
      evidence: "notFound",
      where: "compost always heats to seventy degrees",
    }),
    check("citation", false, { evidence: "unknown", where: "[9]" }),
    check("figure", false, {
      evidence: "87 %",
      where: "87 %",
      blocking: false,
    }),
    check("quoteRemoved", false, {
      evidence: "worms never sleep at night",
      where: "worms never sleep at night",
      blocking: false,
    }),
    check("citationRemoved", false, {
      evidence: "[12]",
      where: "[12]",
      blocking: false,
    }),
  ],
  bricks: [],
  warnings: [
    "sourceFailed",
    "pageSkipped",
    "pageCut",
    "searchFailed",
    "fewSources",
    "quotesDropped",
    "notesCapped",
  ],
  doubtful: 0,
  toReview: 3,
  sources: [
    sourceReport(1, { kind: "file", name: "notes.md", cited: true }),
    sourceReport(2, {
      name: "An article",
      url: PAGE,
      chunks: 3,
      notes: 41,
      quotesDropped: 2,
      landmarks: 30,
      landmarksMissing: 4,
      cited: true,
    }),
    sourceReport(4, { kind: "media", name: "talk.mp4", chunks: 1, notes: 1 }),
  ],
  quotesChecked: 5,
  quotesFound: 4,
  figuresChecked: 12,
  figuresMissing: 1,
  readByNotes: true,
  sourcesFailed: [VIDEO],
};

describe("Workshop sources", () => {
  it("shows the collection live: sources by number, read, waiting or failed with the reason in words", async () => {
    const user = userEvent.setup();
    const { simulator, workshop } = setup();
    await screen.findByTestId("workshop-project-view");
    // Rien de lu encore : la pièce jointe est là, le reste attend.
    await waitFor(() =>
      expect(sources()).toEqual([
        ["1", "ready", "[1]notes.mdDocument · 1200 characters"],
        ["2", "pending", `[2]${PAGE}Web page · Not read yet`],
        ["3", "pending", `[3]${VIDEO}Audio or video · Not read yet`],
        ["4", "pending", "[4]talk.mp4Audio or video · Not read yet"],
      ]),
    );
    expect(within(source(1)).getByLabelText("Source 1").textContent).toBe(
      "[1]",
    );

    await workshop.emit(1, { type: "phaseStarted", phase: "collect" });
    await workshop.emit(1, {
      type: "activity",
      activity: { code: "readingPage", url: PAGE },
    });
    await waitFor(() => expect(activity()).toBe(`Reading ${PAGE}…`));
    expect(
      screen
        .getAllByTestId("workshop-phase")
        .find((phase) => phase.getAttribute("data-phase") === "collect")!
        .getAttribute("data-mark"),
    ).toBe("current");

    // Page lue : son titre, sa taille, et un lien ouvert par le moteur.
    await workshop.emit(1, {
      type: "sourceReady",
      source: {
        n: 2,
        kind: "page",
        name: "An article",
        url: PAGE,
        chars: 15400,
      },
    });
    await waitFor(() =>
      expect(source(2).textContent).toBe(
        "[2]An articleWeb page · 15,400 characters",
      ),
    );
    const link = within(source(2)).getByRole("link", { name: "An article" });
    expect(link.getAttribute("title")).toBe(PAGE);
    await user.click(link);
    await waitFor(() =>
      expect(simulator.callsTo("open_external")).toEqual([{ url: PAGE }]),
    );

    // Transcription : la carte est prêtée, puis rendue.
    await workshop.emit(1, {
      type: "activity",
      activity: { code: "transcribing", name: VIDEO },
    });
    await waitFor(() => expect(activity()).toBe(`Transcribing “${VIDEO}”…`));
    await workshop.emit(1, { type: "gpuLent", to: "transcription" });
    await waitFor(() =>
      expect(activity()).toBe(
        "The text model lends the graphics card to the transcription…",
      ),
    );
    await workshop.emit(1, { type: "gpuBack" });
    await waitFor(() => expect(activity()).toBe(`Transcribing “${VIDEO}”…`));

    // Pas de modèle de dictée : dit en clair, avec où en installer un.
    await workshop.emit(1, {
      type: "sourceFailed",
      name: VIDEO,
      kind: "media",
      code: "transcription.noModel",
    });
    await waitFor(() =>
      expect(source(3).getAttribute("data-state")).toBe("failed"),
    );
    expect(source(3).textContent).toBe(
      `[3]${VIDEO}Audio or video · Couldn't be usedNo dictation model is installed, so nothing can be transcribed. Install a dictation model`,
    );
    expect(
      within(source(3))
        .getByRole("link", { name: "Install a dictation model" })
        .getAttribute("href"),
    ).toBe("/hub/transcription");
    await workshop.emit(1, {
      type: "sourceFailed",
      name: "talk.mp4",
      kind: "media",
      code: "transcription.noSpeech",
    });
    await waitFor(() =>
      expect(source(4).textContent).toBe(
        "[4]talk.mp4Audio or video · Couldn't be usedNo speech was heard in it.",
      ),
    );
    // Une autre raison n'offre pas d'installer un modèle.
    expect(within(source(4)).queryByRole("link")).toBeNull();
    // Le texte de la raison est en rouge des erreurs (lisible), pas estompé.
    expect(
      within(source(4)).getByTestId("workshop-source-failure").className,
    ).toContain("text-red-600");

    // Recherche : questions, recherches, pages trouvées, lecture par notes.
    await workshop.emit(1, { type: "phaseDone", phase: "collect" });
    await workshop.emit(1, {
      type: "activity",
      activity: { code: "writingQuestions" },
    });
    await waitFor(() =>
      expect(activity()).toBe("Writing the research questions…"),
    );
    await workshop.emit(1, {
      type: "activity",
      activity: { code: "searching", n: 2, total: 7 },
    });
    await waitFor(() =>
      expect(activity()).toBe("Searching the web (search 2 of 7)…"),
    );
    await workshop.emit(1, {
      type: "sourceReady",
      source: {
        n: 5,
        kind: "page",
        name: "Found page",
        url: "https://found.example/p",
        chars: 900,
      },
    });
    await waitFor(() => expect(sources()).toHaveLength(5));
    expect(source(5).textContent).toBe(
      "[5]Found pageWeb page · 900 characters",
    );
    await workshop.emit(1, {
      type: "activity",
      activity: { code: "readingSource", source: 5, chunk: 2, chunks: 9 },
    });
    await waitFor(() =>
      expect(activity()).toBe(
        "Reading source 5 and taking notes (passage 2 of 9)…",
      ),
    );
    await workshop.emit(1, {
      type: "activity",
      activity: { code: "completingNotes", source: 5, chunk: 2 },
    });
    await waitFor(() =>
      expect(activity()).toBe("Completing the notes on source 5 (passage 2)…"),
    );

    // Journal : les sources en clair ; la tâche rappelle liens et fichiers.
    await user.click(screen.getByTestId("workshop-log-toggle"));
    const log = screen.getByTestId("workshop-log").textContent ?? "";
    expect(log).toContain("Source 2 ready: An article.");
    expect(log).toContain(
      `Source not usable: ${VIDEO}. No dictation model is installed, so nothing can be transcribed.`,
    );
    expect(log).toContain("Graphics card lent to the transcription.");
    await user.click(screen.getByTestId("workshop-task-toggle"));
    const taskDetail = screen.getByTestId("workshop-task-detail").textContent;
    expect(taskDetail).toContain(`Links: ${PAGE}, ${VIDEO}`);
    expect(taskDetail).toContain("Audio and video: talk.mp4");
    // Aucun code du moteur à l'écran.
    for (const code of [
      "transcription.no",
      "noModel",
      "noSpeech",
      "sourceFailed",
    ]) {
      expect(view().textContent).not.toContain(code);
    }
  });

  it("says a source wasn't read once the project is over", async () => {
    const { workshop } = setup();
    await screen.findByTestId("workshop-sources");
    await workshop.update(1, { state: "cancelled" });
    await waitFor(() =>
      expect(source(2).textContent).toBe(`[2]${PAGE}Web page · Not read`),
    );
  });

  it("shows no sources panel for a project without any source", async () => {
    // Projet sans pièce jointe, lien ni fichier : pas de panneau vide.
    setup((b) => {
      b.workshop.seed({ task: "Guide", state: "running" });
    }, "/workshop/2");
    await waitFor(() => expect(view().getAttribute("data-project")).toBe("2"));
    await waitFor(() =>
      expect(screen.getByTestId("workshop-plan").textContent).toContain(
        "The plan isn't ready yet.",
      ),
    );
    await waitFor(() =>
      expect(
        // Sources lues (aucune) avant de conclure.
        screen.getByTestId("workshop-activity-text").textContent,
      ).toBe("Getting started…"),
    );
    expect(screen.queryByTestId("workshop-sources")).toBeNull();
  });

  it("asks before searching the web: one search per line, allow or refuse", async () => {
    const user = userEvent.setup();
    const { simulator, workshop } = setup();
    await screen.findByTestId("workshop-project-view");
    await workshop.ask(1, {
      type: "approveAction",
      value: {
        tool: "webSearch",
        target: "urban compost rules\nbalcony worm bin temperature\n",
      },
    });
    const action = await screen.findByTestId("workshop-question-action");
    expect(action.getAttribute("data-tool")).toBe("webSearch");
    expect(
      within(action)
        .getAllByTestId("workshop-action-query")
        .map((query) => query.textContent),
    ).toEqual(["urban compost rules", "balcony worm bin temperature"]);
    expect(within(action).getByRole("list", { name: "Searches to run" })).toBe(
      screen.getByTestId("workshop-action-queries"),
    );
    expect(action.textContent).toContain(
      "If you don't allow them, it stops: documented research can't be done without the web.",
    );
    await user.click(within(action).getByRole("button", { name: "Allow" }));
    await waitFor(() =>
      expect(simulator.callsTo("workshop_answer")[0].answer).toEqual({
        questionId: 1,
        answer: { type: "action", value: true },
      }),
    );
    await waitFor(() =>
      expect(screen.queryByTestId("workshop-need-you")).toBeNull(),
    );

    // Refus : la réponse part ; le projet échoue avec sa raison en clair.
    await workshop.ask(1, {
      type: "approveAction",
      value: { tool: "webSearch", target: "compost studies" },
    });
    await user.click(
      within(await screen.findByTestId("workshop-question-action")).getByRole(
        "button",
        { name: "Don't allow" },
      ),
    );
    await waitFor(() =>
      expect(simulator.callsTo("workshop_answer")[1].answer).toEqual({
        questionId: 2,
        answer: { type: "action", value: false },
      }),
    );
    await workshop.emit(1, { type: "error", code: "webDenied" });
    await workshop.update(1, { state: "failed", error: "webDenied" });
    await waitFor(() =>
      expect(activity()).toBe(
        "The web searches weren't allowed: documented research can't be done without them.",
      ),
    );
    await workshop.update(1, { state: "failed", error: "noSources" });
    await waitFor(() =>
      expect(activity()).toBe(
        "No source could be read: the project had nothing to work from.",
      ),
    );
    await workshop.update(1, { state: "failed", error: "webOff" });
    await waitFor(() =>
      expect(activity()).toBe(
        "Documented research needs the web, and web search is turned off in the Workshop settings.",
      ),
    );
  });

  it("reports the sources: cited or not, read whole or by notes, quotes and numbers checked, in words", async () => {
    const { workshop } = setup();
    await screen.findByTestId("workshop-project-view");
    await workshop.finish(1, RESEARCH_REPORT);
    const block = await screen.findByTestId("workshop-report-sources");
    expect(screen.getByTestId("workshop-report-by-notes").textContent).toBe(
      "The sources were too long to be given whole to the model: it read them passage by passage and worked from its notes.",
    );
    expect(screen.getByTestId("workshop-report-quotes").textContent).toBe(
      "Quoted passages looked up in the sources: 5; found word for word: 4.",
    );
    expect(screen.getByTestId("workshop-report-figures").textContent).toBe(
      "Numbers looked up in the sources: 12; absent from every source: 1.",
    );
    expect(
      within(block)
        .getAllByTestId("workshop-report-source")
        .map((row) => row.textContent),
    ).toEqual([
      "[1]notes.mdDocument · cited · given whole to the model",
      "[2]An articleWeb page · cited · read through notes, in 3 passages · 41 notes · 2 quotes removed from the notes (not found in their passage) · 4 of its 30 names and years appear in no note",
      "[4]talk.mp4Audio or video · not cited · read through notes, in 1 passage · 1 note",
    ]);
    expect(
      within(block)
        .getByRole("link", { name: "An article" })
        .getAttribute("href"),
    ).toBe(PAGE);

    // Sources données restées inutilisables : nommées.
    expect(
      screen.getByTestId("workshop-report-sources-failed").textContent,
    ).toBe(
      `Sources that couldn't be read or transcribed (the work was done without them):${VIDEO}`,
    );

    // Vérifications des sources : dites en clair, avec l'endroit fautif.
    const review = screen.getByTestId("workshop-report-review").textContent;
    expect(review).toContain("3 points to review");
    expect(review).toContain("No reference to any source");
    expect(review).toContain(
      "Quote not found word for word in the sourcesmeasured by the program · compost always heats to seventy degrees",
    );
    expect(review).toContain(
      "Reference to a source that doesn't existmeasured by the program · [9]",
    );
    const notes = screen.getByTestId("workshop-report-signals").textContent;
    expect(notes).toContain(
      "Number absent from the sourcesmeasured by the program · 87 %",
    );
    expect(notes).toContain(
      "Quotation marks removed: the passage isn't in the sourcesmeasured by the program · worms never sleep at night",
    );
    expect(notes).toContain(
      "Reference removed: no such sourcemeasured by the program · [12]",
    );
    expect(
      [
        ...screen
          .getByTestId("workshop-report-warnings")
          .querySelectorAll("li"),
      ].map((item) => item.textContent),
    ).toEqual([
      "A source couldn't be read or transcribed: the project went on without it.",
      "A page found by the search couldn't be read: it was skipped.",
      "A page was too long: only its first 200,000 characters were read.",
      "A web search failed: the project went on with the others.",
      "Few pages could be read: the research rests on fewer than four.",
      "Some quotes noted while reading weren't found in their passage: they were removed from the notes.",
      "A passage held more facts than the notes can take: some may be missing.",
    ]);
    // Aucun code du moteur dans le rapport.
    const report = screen.getByTestId("workshop-report").textContent ?? "";
    for (const code of [
      "notFound",
      "unknown",
      "uncited",
      "quoteRemoved",
      "citationRemoved",
      "fewSources",
      "pageSkipped",
    ]) {
      expect(report).not.toContain(code);
    }
  });

  it("doesn't say “cited” where the deliverable needn't cite, and shows no sources block without sources", async () => {
    const { workshop } = setup();
    await screen.findByTestId("workshop-project-view");
    await workshop.finish(1, {
      ...DEMO_REPORT,
      sources: [sourceReport(1, { kind: "file", name: "notes.md" })],
    });
    const row = await screen.findByTestId("workshop-report-source");
    expect(row.textContent).toBe(
      "[1]notes.mdDocument · given whole to the model",
    );
    expect(screen.queryByTestId("workshop-report-quotes")).toBeNull();
    expect(screen.queryByTestId("workshop-report-figures")).toBeNull();
    expect(screen.queryByTestId("workshop-report-by-notes")).toBeNull();
    expect(screen.queryByTestId("workshop-report-sources-failed")).toBeNull();
    // Rien de lu, une source en échec : le bloc la nomme quand même.
    await workshop.finish(1, { ...DEMO_REPORT, sourcesFailed: ["talk.mp4"] });
    await waitFor(() =>
      expect(
        screen.getByTestId("workshop-report-sources-failed").textContent,
      ).toContain("talk.mp4"),
    );
    expect(screen.queryByTestId("workshop-report-source")).toBeNull();
    await workshop.finish(1, DEMO_REPORT);
    await waitFor(() =>
      expect(screen.queryByTestId("workshop-report-sources")).toBeNull(),
    );
  });

  it("is translated: French, Spanish, no text outside the catalogs", async () => {
    const user = userEvent.setup();
    const { workshop } = setup();
    await screen.findByTestId("workshop-project-view");
    await workshop.emit(1, {
      type: "sourceReady",
      source: {
        n: 2,
        kind: "page",
        name: "An article",
        url: PAGE,
        chars: 15400,
      },
    });
    await workshop.emit(1, {
      type: "sourceFailed",
      name: VIDEO,
      kind: "media",
      code: "transcription.noModel",
    });
    await workshop.emit(1, {
      type: "activity",
      activity: { code: "readingSource", source: 2, chunk: 1, chunks: 3 },
    });
    await workshop.ask(1, {
      type: "approveAction",
      value: { tool: "webSearch", target: "urban compost rules" },
    });
    await screen.findByTestId("workshop-question-action");
    await waitFor(() =>
      expect(source(3).getAttribute("data-state")).toBe("failed"),
    );
    act(() => setLanguage("fr"));
    await waitFor(() =>
      expect(source(3).textContent).toBe(
        `[3]${VIDEO}Audio ou vidéo · InutilisableAucun modèle de dictée n'est installé\u00a0: rien ne peut être transcrit. Installer un modèle de dictée`,
      ),
    );
    expect(source(2).textContent).toBe(
      "[2]An articlePage web · 15\u202f400 caractères",
    );
    expect(
      screen.getByRole("list", { name: "Recherches à lancer" }),
    ).toBeTruthy();
    act(() => setLanguage("es"));
    await waitFor(() =>
      expect(source(3).textContent).toContain("Instalar un modelo de dictado"),
    );
    act(() => setLanguage("en"));
    await user.click(screen.getByTestId("workshop-action-allow"));
    await waitFor(() =>
      expect(screen.queryByTestId("workshop-need-you")).toBeNull(),
    );

    const allowed = [
      "What do studies say about compost?",
      PAGE,
      VIDEO,
      "notes.md",
      "talk.mp4",
      "An article",
      "urban compost rules",
      "urban-permaculture.md",
      "compost always heats to seventy degrees",
      "worms never sleep at night",
      "The soil section",
      "AM",
      "PM",
    ];
    // Question des recherches, sources et activité de lecture.
    await workshop.ask(1, {
      type: "approveAction",
      value: { tool: "webSearch", target: "urban compost rules" },
    });
    await screen.findByTestId("workshop-question-action");
    await user.click(screen.getByTestId("workshop-log-toggle"));
    await user.click(screen.getByTestId("workshop-task-toggle"));
    usePseudoLanguage();
    expect(untranslatedTexts(view(), allowed)).toEqual([]);
    act(() => setLanguage("en"));
    // Rapport des sources.
    await user.click(screen.getByTestId("workshop-action-allow"));
    await workshop.finish(1, RESEARCH_REPORT);
    await screen.findByTestId("workshop-report-sources");
    expect(untranslatedTexts(view(), allowed)).toEqual([]);
  });
});
