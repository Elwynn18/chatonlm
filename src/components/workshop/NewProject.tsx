// Nouveau projet de l'Atelier (propre à ChatonLM) : grande zone de la tâche,
// pièces jointes (documents texte, par le sélecteur natif ou un dépôt sur la
// fenêtre, comme les documents de Study), fichiers audio et vidéo (sélecteur
// de la Transcription ou dépôt ; reconnus par leur extension, liste du
// moteur ; envoyés par leur chemin, jamais par la zone de préparation, qui
// les refuserait), liens (page à lire ou vidéo à transcrire : le moteur
// propose la nature, la pastille la change ; une adresse refusée est dite
// avec le texte du moteur), curseur d'autonomie (Maj+Tab dans
// la tâche le fait passer au niveau suivant, comme dans Claude Code ; sous
// WebKitGTK Maj+Tab donne la touche « Unidentified », d'où `isTabKey` ;
// Échap puis Maj+Tab quitte la zone comme d'habitude, une fois),
// modèle (Auto, ou un modèle installé, vérifié par `workshop_model_check` :
// modèle retenu, avertissements, refus), stratégie (Auto, ou une de celles
// que le moteur sait mener ; les autres « bientôt » ; la recherche
// documentée grisée, avec sa raison, quand le web est coupé dans les
// réglages de l'Atelier), nom du sous-dossier
// (celui que prendrait le moteur, modifiable). « Start the project » crée le
// projet (pièces jointes reprises par le moteur) et ouvre sa vue.

import {
  ArrowLeftIcon,
  ArrowRightIcon,
  DocumentArrowUpIcon,
  ExclamationTriangleIcon,
  FilmIcon,
  LinkIcon,
  PaperClipIcon,
  XMarkIcon,
} from "@heroicons/react/20/solid";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import {
  type FormEvent,
  type KeyboardEvent,
  useId,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import type { Autonomy } from "@/bindings/Autonomy";
import type { Strategy } from "@/bindings/Strategy";
import type { WorkshopLink } from "@/bindings/WorkshopLink";
import type { WorkshopSourceKind } from "@/bindings/WorkshopSourceKind";
import { PRIMARY_BUTTON, QUIET_BUTTON } from "@/components/study/ui";
import {
  useMediaExtensions,
  useWorkshopSettings,
  workshopListKey,
} from "@/components/workshop/queries";
import { AutonomyPicker } from "@/components/workshop/AutonomyPicker";
import { release, useComposerFiles } from "@/hooks/useComposerFiles";
import { useFileDrop } from "@/hooks/useFileDrop";
import { useModels } from "@/hooks/useModels";
import { useT } from "@/i18n";
import {
  errorMessage,
  pickFiles,
  transcriptionPickFile,
  workshopCreate,
  workshopLinkKind,
  workshopModelCheck,
} from "@/lib/ipc";
import { shortModelName } from "@/lib/modelNames";
import { isTabKey } from "@/lib/shortcuts";
import {
  fileNameOf,
  isMediaPath,
  MAX_ATTACHMENTS,
  MAX_FOLDER_CHARS,
  MAX_LINKS,
  MAX_MEDIA,
  MAX_TASK_CHARS,
  modelWarningKey,
  nextAutonomy,
  STRATEGIES,
  strategyAvailable,
} from "@/lib/workshop";

const FIELD =
  "rounded-lg border border-neutral-300 bg-white px-2 text-sm text-neutral-900 outline-none focus-visible:border-accent-fg focus-visible:ring-2 focus-visible:ring-accent-fg/40 disabled:opacity-50 dark:border-neutral-700 dark:bg-neutral-800 dark:text-neutral-100";
const SELECT = `${FIELD} h-8 max-w-64 min-w-0 pr-7`;
const LABEL = "text-sm font-medium text-neutral-700 dark:text-neutral-300";

/** Refus de `workshop_model_check` traduits ; les autres : texte commun. */
const MODEL_ERRORS = [
  "noModel",
  "modelNotFound",
  "remoteOff",
  "contextTooSmall",
] as const;

/**
 * Refus d'un lien ou d'un fichier audio ou vidéo, gardé en données : sa
 * phrase est écrite au rendu et suit un changement de langue (`engine` :
 * texte du moteur, déjà dans la langue du moment).
 */
type LinkProblem =
  | { kind: "duplicate" }
  | { kind: "tooMany" }
  | { kind: "engine"; message: string };
type MediaProblem =
  | { kind: "tooMany" }
  | { kind: "notMedia"; name: string }
  | { kind: "pick"; message: string };

export function NewProject() {
  const t = useT();
  const navigate = useNavigate();
  const client = useQueryClient();
  const ids = {
    task: useId(),
    model: useId(),
    strategy: useId(),
    folder: useId(),
    link: useId(),
    linkHint: useId(),
    help: useId(),
    shortcut: useId(),
  };
  // Échap vient d'être tapé dans la tâche : le Maj+Tab suivant garde son
  // rôle habituel (sortir de la zone), une fois.
  const escaped = useRef(false);
  const settings = useWorkshopSettings();
  const [task, setTask] = useState("");
  // Choix de l'utilisateur ; null : l'autonomie des réglages.
  const [chosenAutonomy, setAutonomy] = useState<Autonomy | null>(null);
  const autonomy = chosenAutonomy ?? settings.data?.autonomy ?? "ask";
  const [model, setModel] = useState("");
  const [strategy, setStrategy] = useState<Strategy | "">("");
  // Nom donné par l'utilisateur ; vide : le projet se nomme lui-même au
  // cadrage (jamais d'après le texte de la tâche).
  const [folder, setFolder] = useState("");
  const [creating, setCreating] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const files = useComposerFiles();
  const extensions = useMediaExtensions();
  // Fichiers audio ou vidéo (chemins remis par le sélecteur ou un dépôt).
  const [media, setMedia] = useState<string[]>([]);
  const [mediaError, setMediaError] = useState<MediaProblem | null>(null);
  const [links, setLinks] = useState<WorkshopLink[]>([]);
  const [linkText, setLinkText] = useState("");
  const [linkError, setLinkError] = useState<LinkProblem | null>(null);
  const [checkingLink, setCheckingLink] = useState(false);

  const addMedia = (paths: string[]) => {
    const fresh = [...new Set(paths)].filter((path) => !media.includes(path));
    if (fresh.length === 0) return;
    const room = MAX_MEDIA - media.length;
    setMediaError(fresh.length > room ? { kind: "tooMany" } : null);
    if (room > 0) setMedia([...media, ...fresh.slice(0, room)]);
  };
  // Chemins déposés (remis par le moteur à la zone de préparation et à la
  // Transcription) : les fichiers audio et vidéo sont gardés par leur
  // chemin, le reste part à la zone de préparation.
  const addPaths = (paths: string[]) => {
    const found = paths.filter((path) => isMediaPath(path, extensions));
    addMedia(found);
    const others = paths.filter((path) => !found.includes(path));
    if (others.length > 0) files.addPaths(others);
  };
  const dragging = useFileDrop(addPaths);
  const check = useQuery({
    queryKey: ["workshop", "modelCheck", model],
    queryFn: () => workshopModelCheck(model),
    retry: false,
  });

  const documents = files.files.filter((file) => file.kind !== "image");
  const images = files.files.filter((file) => file.kind === "image");
  const tooMany = documents.length > MAX_ATTACHMENTS;
  const modelRefused = check.data !== undefined && check.data.error !== null;
  const disabled =
    task.trim() === "" ||
    tooMany ||
    files.busy ||
    creating ||
    modelRefused ||
    checkingLink ||
    !check.data;
  // Web coupé dans les réglages de l'Atelier : pas de recherche documentée.
  const webOff = settings.data !== undefined && !settings.data.web;
  const chosenStrategy = strategy === "research" && webOff ? "" : strategy;
  const noSource =
    documents.length === 0 &&
    media.length === 0 &&
    links.length === 0 &&
    linkText.trim() === "";

  /**
   * Nature proposée par le moteur pour `url` (null : adresse refusée, dite
   * près du champ avec le texte du moteur).
   */
  const kindOf = (url: string): Promise<WorkshopSourceKind | null> => {
    setCheckingLink(true);
    setLinkError(null);
    return workshopLinkKind(url).then(
      (kind) => {
        setCheckingLink(false);
        return kind;
      },
      (cause: unknown) => {
        setCheckingLink(false);
        setLinkError({ kind: "engine", message: errorMessage(cause) });
        return null;
      },
    );
  };

  /** Lien du champ, s'il peut être ajouté (sinon la raison est dite). */
  const pendingLink = (): string | null => {
    const url = linkText.trim();
    if (url === "") return null;
    if (links.some((link) => link.url === url)) {
      setLinkError({ kind: "duplicate" });
      return null;
    }
    if (links.length >= MAX_LINKS) {
      setLinkError({ kind: "tooMany" });
      return null;
    }
    return url;
  };

  const addLink = () => {
    if (checkingLink) return;
    const url = pendingLink();
    if (url === null) return;
    void kindOf(url).then((kind) => {
      if (kind === null) return;
      setLinks((current) =>
        current.some((link) => link.url === url)
          ? current
          : [...current, { url, kind }],
      );
      setLinkText("");
    });
  };

  const send = (allLinks: WorkshopLink[]) => {
    setCreating(true);
    setError(null);
    const name = folder.trim();
    workshopCreate({
      task: task.trim(),
      attachmentIds: documents.map((file) => file.id),
      links: allLinks,
      mediaPaths: media,
      autonomy,
      ...(chosenStrategy ? { strategy: chosenStrategy } : {}),
      ...(model ? { model } : {}),
      ...(name ? { folderName: name } : {}),
    }).then(
      (id) => {
        // Documents repris par le moteur : ne pas les libérer au départ de
        // la page ; les images refusées, qui ne sont pas parties, si.
        release(
          files
            .take()
            .filter((file) => file.kind === "image")
            .map((file) => file.id),
        );
        void client.invalidateQueries({ queryKey: workshopListKey });
        void navigate({
          to: "/workshop/$projectId",
          params: { projectId: String(id) },
        });
      },
      (cause: unknown) => {
        setCreating(false);
        setError(errorMessage(cause));
      },
    );
  };

  const create = () => {
    if (disabled) return;
    // Un lien resté dans le champ part avec le projet (ou dit pourquoi
    // il est refusé, sans rien lancer).
    if (linkText.trim() === "") {
      send(links);
      return;
    }
    const url = pendingLink();
    if (url === null) return;
    void kindOf(url).then((kind) => {
      if (kind === null) return;
      const all = [...links, { url, kind }];
      setLinks(all);
      setLinkText("");
      send(all);
    });
  };

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    create();
  };

  // Maj+Tab dans la tâche : niveau d'autonomie suivant (le focus reste) ;
  // après Échap, il sort de la zone (une fois).
  const onTaskKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Escape") {
      escaped.current = true;
      return;
    }
    // Maj seule (enfoncée avant Tab) ne compte pas comme une autre touche.
    if (event.key === "Shift") return;
    const wasEscaped = escaped.current;
    escaped.current = false;
    if (!event.shiftKey || !isTabKey(event.nativeEvent)) return;
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    if (wasEscaped) return;
    event.preventDefault();
    setAutonomy(nextAutonomy(autonomy));
  };

  // Sélecteur des documents : ses chemins ne sont remis qu'à la zone de
  // préparation (un fichier audio ou vidéo passe par l'autre bouton, dont
  // le sélecteur remet le chemin à la Transcription).
  const attach = () => {
    pickFiles().then(files.addPaths, (cause: unknown) =>
      setError(errorMessage(cause)),
    );
  };

  const attachMedia = () => {
    transcriptionPickFile().then(
      (path) => {
        if (path === null) return;
        // Liste du moteur pas encore lue : le sélecteur a déjà filtré, et
        // le moteur vérifie à la création.
        if (extensions.length > 0 && !isMediaPath(path, extensions)) {
          setMediaError({ kind: "notMedia", name: fileNameOf(path) });
          return;
        }
        addMedia([path]);
      },
      (cause: unknown) =>
        setMediaError({ kind: "pick", message: errorMessage(cause) }),
    );
  };

  return (
    <main
      data-testid="workshop-new-project"
      className="flex min-h-0 w-full flex-1 flex-col overflow-y-auto dark:bg-neutral-900"
    >
      <div className="mx-auto flex w-full max-w-3xl flex-col gap-4 p-6 pt-2">
        <Link
          to="/workshop"
          className={`${QUIET_BUTTON} self-start`}
          data-testid="workshop-back"
        >
          <ArrowLeftIcon aria-hidden="true" className="h-4 w-4" />
          {t("workshop.new.back")}
        </Link>
        <form
          onSubmit={onSubmit}
          aria-label={t("workshop.new.title")}
          data-testid="workshop-form"
          className="flex flex-col gap-5 rounded-3xl border border-neutral-200 bg-white p-5 shadow-sm dark:border-neutral-700/70 dark:bg-neutral-800"
        >
          <div>
            <label
              htmlFor={ids.task}
              className="mb-2 block font-rounded text-lg font-medium text-neutral-900 dark:text-white"
            >
              {t("workshop.new.task")}
            </label>
            <textarea
              id={ids.task}
              rows={7}
              value={task}
              maxLength={MAX_TASK_CHARS}
              onChange={(event) => setTask(event.target.value)}
              onKeyDown={onTaskKeyDown}
              onBlur={() => {
                escaped.current = false;
              }}
              placeholder={t("workshop.new.taskPlaceholder")}
              aria-describedby={`${ids.help} ${ids.shortcut}`}
              spellCheck
              data-testid="workshop-task"
              className="w-full resize-y rounded-xl border border-neutral-200 bg-neutral-50 px-3 py-2 text-base text-neutral-900 outline-none placeholder:text-neutral-400 focus-visible:border-accent-fg focus-visible:ring-2 focus-visible:ring-accent-fg/40 dark:border-neutral-700 dark:bg-neutral-900 dark:text-neutral-100 dark:placeholder:text-neutral-500"
            />
            {task.length > MAX_TASK_CHARS - 200 && (
              <p className="mt-1 text-right text-xs text-neutral-500 tabular-nums dark:text-neutral-400">
                {t("workshop.new.characters", {
                  count: task.length,
                  max: MAX_TASK_CHARS,
                })}
              </p>
            )}
            <Attachments files={files} />
            {tooMany && (
              <p
                role="alert"
                className="mt-2 text-sm text-red-600 dark:text-red-400"
              >
                {t("workshop.new.tooMany", { count: MAX_ATTACHMENTS })}
              </p>
            )}
            {images.length > 0 && (
              <ul className="mt-2 space-y-1">
                {images.map((file) => (
                  <li
                    key={file.id}
                    role="alert"
                    className="flex items-center gap-2 text-sm text-red-600 dark:text-red-400"
                  >
                    <span className="min-w-0 truncate">
                      {t("workshop.new.imageRefused", { name: file.filename })}
                    </span>
                    <button
                      type="button"
                      className="rounded-full p-0.5 outline-none hover:bg-red-50 focus-visible:ring-2 focus-visible:ring-accent-fg dark:hover:bg-red-950/40"
                      aria-label={t("workshop.new.removeAttachment", {
                        name: file.filename,
                      })}
                      title={t("workshop.new.removeAttachment", {
                        name: file.filename,
                      })}
                      onClick={() => files.remove(file.id)}
                    >
                      <XMarkIcon aria-hidden="true" className="h-4 w-4" />
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <MediaFiles
              paths={media}
              onRemove={(path) => {
                setMedia(media.filter((other) => other !== path));
                setMediaError(null);
              }}
            />
            {mediaError && (
              <p
                role="alert"
                data-testid="workshop-media-error"
                className="mt-2 text-sm break-words text-red-600 dark:text-red-400"
              >
                {mediaError.kind === "tooMany"
                  ? t("workshop.new.tooManyMedia", { count: MAX_MEDIA })
                  : mediaError.kind === "notMedia"
                    ? t("workshop.new.notMedia", { name: mediaError.name })
                    : t("workshop.new.mediaPickError", {
                        message: mediaError.message,
                      })}
              </p>
            )}
            <div className="mt-3 flex flex-wrap items-center gap-2">
              <button
                type="button"
                className={QUIET_BUTTON}
                onClick={attach}
                disabled={documents.length >= MAX_ATTACHMENTS}
                data-testid="workshop-attach"
              >
                <PaperClipIcon aria-hidden="true" className="h-4 w-4" />
                {t("workshop.new.attach")}
              </button>
              <span className="text-xs text-neutral-500 dark:text-neutral-400">
                {t("workshop.new.attachHint")}
              </span>
            </div>
            <div className="mt-2 flex flex-wrap items-center gap-2">
              <button
                type="button"
                className={QUIET_BUTTON}
                onClick={attachMedia}
                disabled={media.length >= MAX_MEDIA}
                data-testid="workshop-attach-media"
              >
                <FilmIcon aria-hidden="true" className="h-4 w-4" />
                {t("workshop.new.attachMedia")}
              </button>
              <span className="text-xs text-neutral-500 dark:text-neutral-400">
                {t("workshop.new.mediaHint")}
              </span>
            </div>
          </div>

          <div className="flex flex-col gap-1.5">
            <label htmlFor={ids.link} className={LABEL}>
              {t("workshop.new.link")}
            </label>
            <Links
              links={links}
              onKind={(url, kind) =>
                setLinks(
                  links.map((link) =>
                    link.url === url ? { url, kind } : link,
                  ),
                )
              }
              onRemove={(url) => {
                setLinks(links.filter((link) => link.url !== url));
                setLinkError(null);
              }}
            />
            <div className="flex flex-wrap items-center gap-2">
              <input
                id={ids.link}
                type="text"
                inputMode="url"
                value={linkText}
                placeholder={t("workshop.new.linkPlaceholder")}
                aria-describedby={ids.linkHint}
                aria-invalid={linkError !== null || undefined}
                disabled={links.length >= MAX_LINKS}
                onChange={(event) => {
                  setLinkText(event.target.value);
                  setLinkError(null);
                }}
                onKeyDown={(event) => {
                  // Entrée ajoute le lien, sans lancer le projet.
                  if (event.key !== "Enter") return;
                  event.preventDefault();
                  addLink();
                }}
                data-testid="workshop-link-input"
                className={`${FIELD} h-8 min-w-0 flex-1 placeholder:text-neutral-400 dark:placeholder:text-neutral-500`}
              />
              <button
                type="button"
                className={QUIET_BUTTON}
                onClick={addLink}
                disabled={
                  linkText.trim() === "" ||
                  checkingLink ||
                  links.length >= MAX_LINKS
                }
                data-testid="workshop-link-add"
              >
                <LinkIcon aria-hidden="true" className="h-4 w-4" />
                {t("workshop.new.linkAdd")}
              </button>
            </div>
            <p
              id={ids.linkHint}
              className="text-xs text-neutral-500 dark:text-neutral-400"
            >
              {links.length >= MAX_LINKS
                ? t("workshop.new.tooManyLinks", { count: MAX_LINKS })
                : t("workshop.new.linkHint")}
            </p>
            {linkError && (
              <p
                role="alert"
                data-testid="workshop-link-error"
                className="text-sm break-words text-red-600 dark:text-red-400"
              >
                {linkError.kind === "duplicate"
                  ? t("workshop.new.linkDuplicate")
                  : linkError.kind === "tooMany"
                    ? t("workshop.new.tooManyLinks", { count: MAX_LINKS })
                    : linkError.message}
              </p>
            )}
          </div>

          <AutonomyPicker
            value={autonomy}
            onChange={setAutonomy}
            helpId={ids.help}
            shortcutId={ids.shortcut}
          />

          <div className="flex flex-col gap-1.5">
            <div className="flex flex-wrap items-center gap-2">
              <label htmlFor={ids.model} className={LABEL}>
                {t("workshop.new.model")}
              </label>
              <ModelSelect id={ids.model} value={model} onChange={setModel} />
            </div>
            <ModelCheckLine
              model={model}
              checking={check.isPending}
              data={check.data}
              error={check.isError ? errorMessage(check.error) : null}
            />
          </div>

          <div className="flex flex-col gap-1.5">
            <div className="flex flex-wrap items-center gap-2">
              <label htmlFor={ids.strategy} className={LABEL}>
                {t("workshop.new.strategy")}
              </label>
              <select
                id={ids.strategy}
                className={SELECT}
                value={chosenStrategy}
                data-testid="workshop-strategy-select"
                onChange={(event) =>
                  setStrategy(event.target.value as Strategy | "")
                }
              >
                <option value="">{t("workshop.new.strategyAuto")}</option>
                {STRATEGIES.map((value) =>
                  value === "research" && webOff ? (
                    <option key={value} value={value} disabled>
                      {t("workshop.new.researchWebOff", {
                        strategy: t(`workshop.strategies.${value}`),
                      })}
                    </option>
                  ) : strategyAvailable(value) ? (
                    <option key={value} value={value}>
                      {t(`workshop.strategies.${value}`)}
                    </option>
                  ) : (
                    <option key={value} value={value} disabled>
                      {t("workshop.new.soon", {
                        strategy: t(`workshop.strategies.${value}`),
                      })}
                    </option>
                  ),
                )}
              </select>
            </div>
            {webOff && (
              <p
                data-testid="workshop-strategy-web-off"
                className="text-xs text-neutral-500 dark:text-neutral-400"
              >
                {t("workshop.new.researchWebOffHint")}
              </p>
            )}
            {chosenStrategy === "documents" && noSource && (
              <p
                data-testid="workshop-strategy-no-source"
                className="flex items-start gap-1.5 text-sm text-accent-fg"
              >
                <ExclamationTriangleIcon
                  aria-hidden="true"
                  className="mt-0.5 h-4 w-4 flex-none"
                />
                {t("workshop.new.documentsNeedSource")}
              </p>
            )}
          </div>

          <div className="flex flex-col gap-1.5">
            <label htmlFor={ids.folder} className={LABEL}>
              {t("workshop.new.folder")}
            </label>
            <input
              id={ids.folder}
              type="text"
              value={folder}
              maxLength={MAX_FOLDER_CHARS}
              placeholder={t("workshop.new.folderPlaceholder")}
              onChange={(event) => setFolder(event.target.value)}
              data-testid="workshop-folder"
              className={`${FIELD} h-8 w-full max-w-md`}
            />
            {settings.data && settings.data.dir !== "" && (
              <p className="text-xs break-all text-neutral-500 dark:text-neutral-400">
                {t("workshop.new.folderIn", { dir: settings.data.dir })}
              </p>
            )}
          </div>

          <div className="flex justify-end">
            <button
              type="submit"
              className={PRIMARY_BUTTON}
              disabled={disabled}
              data-testid="workshop-create"
            >
              {creating ? t("workshop.new.creating") : t("workshop.new.create")}
              <ArrowRightIcon aria-hidden="true" className="h-4 w-4" />
            </button>
          </div>
          {error && (
            <p
              role="alert"
              data-testid="workshop-create-error"
              className="rounded-lg bg-red-50 px-3 py-2 text-sm break-words text-red-700 dark:bg-red-950/40 dark:text-red-300"
            >
              {error}
            </p>
          )}
        </form>
      </div>
      {dragging && <DropVeil />}
    </main>
  );
}

/** Modèle du projet : Auto, puis les modèles installés (noms courts). */
function ModelSelect({
  id,
  value,
  onChange,
}: {
  id: string;
  value: string;
  onChange: (model: string) => void;
}) {
  const t = useT();
  const models = useModels();
  const names = (models.data ?? []).map((model) => model.id);
  return (
    <select
      id={id}
      className={SELECT}
      value={value}
      data-testid="workshop-model"
      onChange={(event) => onChange(event.target.value)}
    >
      <option value="">{t("workshop.new.modelAuto")}</option>
      {value !== "" && !names.includes(value) && (
        <option value={value}>{shortModelName(value)}</option>
      )}
      {names.map((name) => (
        <option key={name} value={name}>
          {shortModelName(name)}
        </option>
      ))}
    </select>
  );
}

/** Modèle retenu, avertissements montrés avant le lancement, ou refus. */
function ModelCheckLine({
  model,
  checking,
  data,
  error,
}: {
  model: string;
  checking: boolean;
  data: Awaited<ReturnType<typeof workshopModelCheck>> | undefined;
  error: string | null;
}) {
  const t = useT();
  if (error !== null) {
    return (
      <p role="alert" className="text-sm text-red-600 dark:text-red-400">
        {t("workshop.new.modelCheckError", { message: error })}
      </p>
    );
  }
  if (checking || !data) {
    return (
      <p className="text-sm text-neutral-500 dark:text-neutral-400">
        {t("workshop.new.modelChecking")}
      </p>
    );
  }
  if (data.error !== null || data.model === null) {
    const code = data.error ?? "";
    return (
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <p
          role="alert"
          data-testid="workshop-model-error"
          data-code={code}
          className="text-sm text-red-600 dark:text-red-400"
        >
          {(MODEL_ERRORS as readonly string[]).includes(code)
            ? t(
                `workshop.new.modelErrors.${code as (typeof MODEL_ERRORS)[number]}`,
              )
            : t("workshop.new.modelErrors.unknown")}
        </p>
        {code === "noModel" && (
          <Link
            to="/hub"
            data-testid="workshop-open-hub"
            className="text-sm font-medium text-accent-fg underline underline-offset-2"
          >
            {t("workshop.new.openHub")}
          </Link>
        )}
      </div>
    );
  }
  const name = shortModelName(data.model);
  const warnings = data.warnings.flatMap((code) => {
    const key = modelWarningKey(code);
    return key ? [{ code, text: t(key) }] : [];
  });
  return (
    <div data-testid="workshop-model-check" data-model={data.model}>
      <p className="text-sm text-neutral-600 dark:text-neutral-300">
        {model === "" && data.auto
          ? t("workshop.new.modelAutoChosen", { model: name })
          : t("workshop.new.modelChosen", { model: name })}
      </p>
      {warnings.length > 0 && (
        <ul className="mt-1 flex flex-col gap-1">
          {warnings.map((warning) => (
            <li
              key={warning.code}
              data-testid="workshop-model-warning"
              data-code={warning.code}
              className="flex items-start gap-1.5 text-sm text-accent-fg"
            >
              <ExclamationTriangleIcon
                aria-hidden="true"
                className="mt-0.5 h-4 w-4 flex-none"
              />
              {warning.text}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** Documents joints (nom, retirer), en lecture, refusés. */
function Attachments({
  files,
}: {
  files: ReturnType<typeof useComposerFiles>;
}) {
  const t = useT();
  const documents = files.files.filter((file) => file.kind !== "image");
  if (
    documents.length === 0 &&
    files.reading.length === 0 &&
    files.errors.length === 0
  ) {
    return null;
  }
  return (
    <ul
      aria-label={t("workshop.new.attachments")}
      className="mt-3 flex flex-wrap gap-2"
    >
      {documents.map((file) => (
        <li
          key={file.id}
          data-testid="workshop-attachment"
          className="flex max-w-64 items-center gap-1.5 rounded-full border border-neutral-200 bg-neutral-50 py-1 pr-1 pl-3 text-sm text-neutral-800 dark:border-neutral-700 dark:bg-neutral-900 dark:text-neutral-100"
        >
          <span className="min-w-0 truncate">{file.filename}</span>
          <button
            type="button"
            className="rounded-full p-0.5 text-neutral-500 outline-none hover:bg-neutral-200 hover:text-neutral-900 focus-visible:ring-2 focus-visible:ring-accent-fg dark:text-neutral-400 dark:hover:bg-neutral-700 dark:hover:text-white"
            aria-label={t("workshop.new.removeAttachment", {
              name: file.filename,
            })}
            title={t("workshop.new.removeAttachment", { name: file.filename })}
            onClick={() => files.remove(file.id)}
          >
            <XMarkIcon aria-hidden="true" className="h-4 w-4" />
          </button>
        </li>
      ))}
      {files.reading.map((file) => (
        <li
          key={file.key}
          aria-busy="true"
          className="max-w-64 truncate rounded-full border border-dashed border-neutral-300 px-3 py-1 text-sm text-neutral-500 dark:border-neutral-600 dark:text-neutral-400"
        >
          {file.filename}
        </li>
      ))}
      {files.errors.map((failure, index) => (
        <li
          key={`${failure.filename}-${index}`}
          role="alert"
          className="flex max-w-80 items-center gap-1.5 rounded-full border border-red-200 bg-red-50 py-1 pr-1 pl-3 text-sm text-red-700 dark:border-red-900 dark:bg-red-950/40 dark:text-red-300"
        >
          <span className="min-w-0 truncate">
            {t("workshop.new.fileError", {
              name: failure.filename,
              error: failure.error ?? t("workshop.new.readError"),
            })}
          </span>
          <button
            type="button"
            className="rounded-full p-0.5 outline-none hover:bg-red-100 focus-visible:ring-2 focus-visible:ring-accent-fg dark:hover:bg-red-900"
            aria-label={t("workshop.new.removeAttachment", {
              name: failure.filename,
            })}
            title={t("workshop.new.removeAttachment", {
              name: failure.filename,
            })}
            onClick={() => files.removeError(index)}
          >
            <XMarkIcon aria-hidden="true" className="h-4 w-4" />
          </button>
        </li>
      ))}
    </ul>
  );
}

/** Pastille d'un fichier ou d'un lien joint. */
const CHIP =
  "flex items-center gap-1.5 rounded-full border border-neutral-200 bg-neutral-50 py-1 pr-1 pl-3 text-sm text-neutral-800 dark:border-neutral-700 dark:bg-neutral-900 dark:text-neutral-100";
const CHIP_REMOVE =
  "rounded-full p-0.5 text-neutral-500 outline-none hover:bg-neutral-200 hover:text-neutral-900 focus-visible:ring-2 focus-visible:ring-accent-fg dark:text-neutral-400 dark:hover:bg-neutral-700 dark:hover:text-white";

/** Fichiers audio et vidéo joints (nom, retirer). */
function MediaFiles({
  paths,
  onRemove,
}: {
  paths: readonly string[];
  onRemove: (path: string) => void;
}) {
  const t = useT();
  if (paths.length === 0) return null;
  return (
    <ul
      aria-label={t("workshop.new.mediaList")}
      className="mt-3 flex flex-wrap gap-2"
    >
      {paths.map((path) => {
        const name = fileNameOf(path);
        return (
          <li
            key={path}
            title={path}
            data-testid="workshop-media"
            className={`${CHIP} max-w-64`}
          >
            <FilmIcon
              aria-hidden="true"
              className="h-4 w-4 flex-none text-neutral-500 dark:text-neutral-400"
            />
            <span className="min-w-0 truncate">{name}</span>
            <button
              type="button"
              className={CHIP_REMOVE}
              aria-label={t("workshop.new.removeAttachment", { name })}
              title={t("workshop.new.removeAttachment", { name })}
              onClick={() => onRemove(path)}
            >
              <XMarkIcon aria-hidden="true" className="h-4 w-4" />
            </button>
          </li>
        );
      })}
    </ul>
  );
}

const LINK_KINDS = ["page", "media"] as const;

/** Liens ajoutés : adresse, nature (pastille modifiable), retirer. */
function Links({
  links,
  onKind,
  onRemove,
}: {
  links: readonly WorkshopLink[];
  onKind: (url: string, kind: WorkshopSourceKind) => void;
  onRemove: (url: string) => void;
}) {
  const t = useT();
  if (links.length === 0) return null;
  return (
    <ul
      aria-label={t("workshop.new.linksList")}
      className="flex flex-col gap-2"
    >
      {links.map((link) => (
        <li
          key={link.url}
          data-testid="workshop-link"
          data-kind={link.kind}
          className={`${CHIP} max-w-full self-start`}
        >
          <span title={link.url} className="min-w-0 truncate">
            {link.url}
          </span>
          <select
            value={link.kind}
            aria-label={t("workshop.new.linkKind", { url: link.url })}
            data-testid="workshop-link-kind"
            onChange={(event) =>
              onKind(link.url, event.target.value as WorkshopSourceKind)
            }
            className="h-6 flex-none rounded-full border border-neutral-300 bg-white pr-7 pl-2 text-xs font-medium text-neutral-700 outline-none focus-visible:border-accent-fg focus-visible:ring-2 focus-visible:ring-accent-fg/40 dark:border-neutral-600 dark:bg-neutral-800 dark:text-neutral-200"
          >
            {LINK_KINDS.map((kind) => (
              <option key={kind} value={kind}>
                {t(`workshop.new.linkKinds.${kind}`)}
              </option>
            ))}
          </select>
          <button
            type="button"
            className={CHIP_REMOVE}
            aria-label={t("workshop.new.removeLink", { url: link.url })}
            title={t("workshop.new.removeLink", { url: link.url })}
            onClick={() => onRemove(link.url)}
          >
            <XMarkIcon aria-hidden="true" className="h-4 w-4" />
          </button>
        </li>
      ))}
    </ul>
  );
}

/** Voile du dépôt de documents sur la fenêtre. */
function DropVeil() {
  const t = useT();
  return createPortal(
    <div
      data-testid="workshop-drop"
      className="pointer-events-none fixed inset-0 z-[9999] flex items-center justify-center bg-neutral-50 dark:bg-neutral-900"
    >
      <div className="mx-4 max-w-sm rounded-2xl border border-neutral-200 bg-white p-10 text-center shadow-2xl dark:border-neutral-700 dark:bg-neutral-800">
        <DocumentArrowUpIcon
          aria-hidden="true"
          className="mx-auto mb-2 h-8 w-8 text-neutral-900 dark:text-white"
        />
        <p className="text-sm font-medium text-neutral-600 dark:text-neutral-300">
          {t("workshop.new.drop")}
        </p>
      </div>
    </div>,
    document.body,
  );
}
