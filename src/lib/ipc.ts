// Appels au backend Rust. Le reste du frontend passe par ces fonctions plutôt
// que par invoke(), pour garder un seul endroit où noms de commandes et types
// (générés depuis Rust dans src/bindings) se rencontrent.
import { type Channel, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AppError } from "@/bindings/AppError";
import type { BugReport } from "@/bindings/BugReport";
import type { Chat } from "@/bindings/Chat";
import type { ChatEvent } from "@/bindings/ChatEvent";
import type { ChatInfo } from "@/bindings/ChatInfo";
import type { CloseButtonStatus } from "@/bindings/CloseButtonStatus";
import type { Compaction } from "@/bindings/Compaction";
import type { DatabaseProblem } from "@/bindings/DatabaseProblem";
import type { DictationInfo } from "@/bindings/DictationInfo";
import type { MicrophoneList } from "@/bindings/MicrophoneList";
import type { DictationPatch } from "@/bindings/DictationPatch";
import type { DictationSettings } from "@/bindings/DictationSettings";
import type { DictationStatus } from "@/bindings/DictationStatus";
import type { EraseReport } from "@/bindings/EraseReport";
import type { HubDownload } from "@/bindings/HubDownload";
import type { HubDownloadRequest } from "@/bindings/HubDownloadRequest";
import type { HubFilters } from "@/bindings/HubFilters";
import type { HubHardware } from "@/bindings/HubHardware";
import type { MachineMemory } from "@/bindings/MachineMemory";
import type { HubHome } from "@/bindings/HubHome";
import type { HubInstalled } from "@/bindings/HubInstalled";
import type { HubList } from "@/bindings/HubList";
import type { HubReadme } from "@/bindings/HubReadme";
import type { HubRepoResult } from "@/bindings/HubRepoResult";
import type { HubScope } from "@/bindings/HubScope";
import type { HubSearch } from "@/bindings/HubSearch";
import type { MenuEntryStatus } from "@/bindings/MenuEntryStatus";
import type { ModelDetails } from "@/bindings/ModelDetails";
import type { ChatModel } from "@/bindings/ChatModel";
import type { EngineRunningModel } from "@/bindings/EngineRunningModel";
import type { ColibriFailure } from "@/bindings/ColibriFailure";
import type { ColibriStatus } from "@/bindings/ColibriStatus";
import type { ModelEngine } from "@/bindings/ModelEngine";
import type { ModelEnginePreference } from "@/bindings/ModelEnginePreference";
import type { CudaStatus } from "@/bindings/CudaStatus";
import type { ToolsStatus } from "@/bindings/ToolsStatus";
import type { TranscriptionDetail } from "@/bindings/TranscriptionDetail";
import type { TranscriptionExportFormat } from "@/bindings/TranscriptionExportFormat";
import type { TranscriptionItem } from "@/bindings/TranscriptionItem";
import type { TranscriptionOptions } from "@/bindings/TranscriptionOptions";
import type { TranscriptionProbe } from "@/bindings/TranscriptionProbe";
import type { TranscriptionRequest } from "@/bindings/TranscriptionRequest";
import type { TranscriptionStatus } from "@/bindings/TranscriptionStatus";
import type { SynthesisStatus } from "@/bindings/SynthesisStatus";
import type { EngineStatus } from "@/bindings/EngineStatus";
import type { EngineModelsDir } from "@/bindings/EngineModelsDir";
import type { FolderEvent } from "@/bindings/FolderEvent";
import type { FolderMoved } from "@/bindings/FolderMoved";
import type { ImportOrigin } from "@/bindings/ImportOrigin";
import type { ImportSource } from "@/bindings/ImportSource";
import type { ImportState } from "@/bindings/ImportState";
import type { Leftovers } from "@/bindings/Leftovers";
import type { CleanupReport } from "@/bindings/CleanupReport";
import type { RemoteProvider } from "@/bindings/RemoteProvider";
import type { RemoteProviderInput } from "@/bindings/RemoteProviderInput";
import type { RemoteCheck } from "@/bindings/RemoteCheck";
import type { WebSearchCheck } from "@/bindings/WebSearchCheck";
import type { WebSearchEngine } from "@/bindings/WebSearchEngine";
import type { WebSearchEngineChoice } from "@/bindings/WebSearchEngineChoice";
import type { ProofreadEvent } from "@/bindings/ProofreadEvent";
import type { ProofreadMode } from "@/bindings/ProofreadMode";
import type { Lang } from "@/bindings/Lang";
import type { RecommendedModel } from "@/bindings/RecommendedModel";
import type { ResourcesView } from "@/bindings/ResourcesView";
import type { SelectionResult } from "@/bindings/SelectionResult";
import type { SendRequest } from "@/bindings/SendRequest";
import type { Settings } from "@/bindings/Settings";
import type { SettingsPatch } from "@/bindings/SettingsPatch";
import type { ShortcutsStatus } from "@/bindings/ShortcutsStatus";
import type { SpeechDownload } from "@/bindings/SpeechDownload";
import type { SpeechModelInfo } from "@/bindings/SpeechModelInfo";
import type { StageResult } from "@/bindings/StageResult";
import type { Think } from "@/bindings/Think";
import type { AnswerValue } from "@/bindings/AnswerValue";
import type { Answered } from "@/bindings/Answered";
import type { Course } from "@/bindings/Course";
import type { CourseSummary } from "@/bindings/CourseSummary";
import type { NewCourse } from "@/bindings/NewCourse";
import type { StudyStreamEvent } from "@/bindings/StudyStreamEvent";
import type { StudyUpdated } from "@/bindings/StudyUpdated";
import type { AppVersions } from "@/bindings/AppVersions";
import type { UpdateStatus } from "@/bindings/UpdateStatus";
import type { ReadAloudOutcome } from "@/bindings/ReadAloudOutcome";
import type { ReadAloudState } from "@/bindings/ReadAloudState";
import type { VoiceModelInfo } from "@/bindings/VoiceModelInfo";
import type { ImageMachine } from "@/bindings/ImageMachine";
import type { ImageModelInfo } from "@/bindings/ImageModelInfo";
import type { ImageSettings } from "@/bindings/ImageSettings";
import type { ImageSettingsView } from "@/bindings/ImageSettingsView";
import type { ImageRepoDetail } from "@/bindings/ImageRepoDetail";
import type { ImageSearchResult } from "@/bindings/ImageSearchResult";
import type { VoiceModeInfo } from "@/bindings/VoiceModeInfo";
import type { VoiceModeLevel } from "@/bindings/VoiceModeLevel";
import type { VoiceModeRequirements } from "@/bindings/VoiceModeRequirements";
import type { VoiceModeSettings } from "@/bindings/VoiceModeSettings";
import type { VoiceModeSettingsPatch } from "@/bindings/VoiceModeSettingsPatch";
import type { VoiceModeState } from "@/bindings/VoiceModeState";
import type { VoiceModeUtterance } from "@/bindings/VoiceModeUtterance";
import type { Platform } from "@/bindings/Platform";
import type { ShortcutKeys } from "@/bindings/ShortcutKeys";
import type { ChatsUpdated } from "@/bindings/ChatsUpdated";
import type { BridgeState } from "@/bindings/BridgeState";
import type { OfferPull } from "@/bindings/OfferPull";
import type { EasyLinkPlatform } from "@/bindings/EasyLinkPlatform";
import type { EasyLinkState } from "@/bindings/EasyLinkState";
import type { ReportOutcome } from "@/bindings/ReportOutcome";
import type { ModelCheck } from "@/bindings/ModelCheck";
import type { NewProjectRequest } from "@/bindings/NewProjectRequest";
import type { ProjectDetail } from "@/bindings/ProjectDetail";
import type { ProjectSummary } from "@/bindings/ProjectSummary";
import type { WorkshopAnswer } from "@/bindings/WorkshopAnswer";
import type { WorkshopEvent } from "@/bindings/WorkshopEvent";
import type { WorkshopNotice } from "@/bindings/WorkshopNotice";
import type { WorkshopPart } from "@/bindings/WorkshopPart";
import type { WorkshopPartSummary } from "@/bindings/WorkshopPartSummary";
import type { WorkshopSettings } from "@/bindings/WorkshopSettings";
import type { WorkshopSettingsPatch } from "@/bindings/WorkshopSettingsPatch";
import type { WorkshopSource } from "@/bindings/WorkshopSource";
import type { WorkshopSourceKind } from "@/bindings/WorkshopSourceKind";
import type { WorkshopSpec } from "@/bindings/WorkshopSpec";

/** Problème rencontré à l'ouverture de la base au démarrage, ou null. */
export function databaseProblem(): Promise<DatabaseProblem | null> {
  return invoke<DatabaseProblem | null>("database_problem");
}

/**
 * Nouvel essai d'ouverture de la base ; avec `fresh`, l'ancien fichier est mis
 * de côté et une base neuve créée. Renvoie le problème restant, ou null.
 */
export function recoverDatabase(
  fresh: boolean,
): Promise<DatabaseProblem | null> {
  return invoke<DatabaseProblem | null>("recover_database", { fresh });
}

/**
 * Base d'une version plus récente : la dernière copie d'avant migration que
 * cette version sait ouvrir prend sa place (la base actuelle est gardée à
 * côté). Renvoie le problème restant, ou null.
 */
export function restoreDatabaseBackup(): Promise<DatabaseProblem | null> {
  return invoke<DatabaseProblem | null>("restore_database_backup");
}

/**
 * Langue de l'interface (réglée, sinon celle du bureau), lue avant le premier
 * affichage ; répond aussi quand la base est illisible.
 */
export function uiLanguage(): Promise<Lang> {
  return invoke<Lang>("ui_language");
}

/**
 * Système sur lequel tourne l'app, lu avant le premier affichage comme la
 * langue (src/lib/platform.ts).
 */
export function appPlatform(): Promise<Platform> {
  return invoke<Platform>("app_platform");
}

export function getSettings(): Promise<Settings> {
  return invoke<Settings>("get_settings");
}

export function updateSettings(patch: SettingsPatch): Promise<Settings> {
  return invoke<Settings>("update_settings", { patch });
}

/**
 * « Erase my data » (propre à ChatonLM) : efface les données de
 * l'utilisateur, jamais les modèles ; l'app reste ouverte. Rejet : rien n'a
 * été effacé.
 */
export function eraseUserData(): Promise<EraseReport> {
  return invoke<EraseReport>("erase_user_data");
}

/**
 * Croix de la fenêtre (Settings › General) : réglage enregistré (masquer dans
 * la zone de notification, ou quitter) et présence de la zone.
 */
export function closeButtonStatus(): Promise<CloseButtonStatus> {
  return invoke<CloseButtonStatus>("close_button_status");
}

/** Enregistre le choix de la croix ; il vaut dès la prochaine fermeture. */
export function setCloseToTray(enabled: boolean): Promise<CloseButtonStatus> {
  return invoke<CloseButtonStatus>("set_close_to_tray", { enabled });
}

/**
 * Entrée du menu des applications d'une AppImage (Settings › General) :
 * `available` seulement sous AppImage ; réglage enregistré.
 */
export function menuEntryStatus(): Promise<MenuEntryStatus> {
  return invoke<MenuEntryStatus>("menu_entry_status");
}

/**
 * Montre ou retire ChatonLM du menu des applications (fichier .desktop et
 * icône écrits ou supprimés aussitôt) ; le choix est enregistré même si le
 * fichier n'a pas pu changer (erreur renvoyée).
 */
export function setMenuEntry(enabled: boolean): Promise<MenuEntryStatus> {
  return invoke<MenuEntryStatus>("set_menu_entry", { enabled });
}

/**
 * Diagnostic qui serait joint à un signalement de bug (versions, système,
 * moteur, fin du journal de l'app ; dossier personnel masqué).
 */
export function bugReportDiagnostic(): Promise<string> {
  return invoke<string>("bug_report_diagnostic");
}

/** Envoie un signalement de bug par le service de chatonlm.com. */
export function sendBugReport(report: BugReport): Promise<ReportOutcome> {
  return invoke<ReportOutcome>("send_bug_report", { report });
}

/** Ouvre le dossier des journaux de l'app. */
export function openAppLogs(): Promise<void> {
  return invoke<void>("open_app_logs");
}

/**
 * Sélecteur de dossier natif « Select Model Directory » ; null si
 * l'utilisateur annule. Seul le dossier remis ici peut ensuite être vérifié
 * et utilisé.
 */
export function pickModelsFolder(): Promise<string | null> {
  return invoke<string | null>("pick_models_folder");
}

/** Ouvre un lien http(s) dans le navigateur par défaut ; rejette si l'ouverture échoue. */
export function openExternal(url: string): Promise<void> {
  return invoke<void>("open_external", { url });
}

/**
 * Modèles du sélecteur : installés (du plus récent au plus ancien), puis
 * distants (`origin: "remote"`) si le réglage `remoteModels` les permet.
 */
export function listModels(): Promise<ChatModel[]> {
  return invoke<ChatModel[]>("list_models");
}

/**
 * Capacités et réglages de la réflexion d'un modèle (lus dans son GGUF).
 * Rejette (`notFound`) si le modèle est absent.
 */
export function modelDetails(model: string): Promise<ModelDetails> {
  return invoke<ModelDetails>("model_details", { model });
}

/**
 * Modèles recommandés (identifiants Hugging Face), avec la mémoire qu'il
 * leur faut et leur place dans la machine ; liste vide s'il n'y en a pas.
 */
export function recommendedModels(): Promise<RecommendedModel[]> {
  return invoke<RecommendedModel[]>("recommended_models");
}

/**
 * Parmi `models`, les modèles installés dont Hugging Face a une version plus
 * récente, dans l'ordre reçu ; Hugging Face injoignable : rien.
 */
export function outdatedModels(models: string[]): Promise<string[]> {
  return invoke<string[]>("outdated_models", { models });
}

/** Modèles du moteur (chargés ou en chargement), du plus récemment servi au plus ancien. */
export function runningModels(): Promise<EngineRunningModel[]> {
  return invoke<EngineRunningModel[]>("running_models");
}

/** Événement du moteur : la liste complète de ses modèles à chaque changement. */
export const ENGINE_MODELS_EVENT = "engine-models";

export function listenEngineModels(
  onChange: (models: EngineRunningModel[]) => void,
): Promise<UnlistenFn> {
  return listen<EngineRunningModel[]>(ENGINE_MODELS_EVENT, (event) =>
    onChange(event.payload),
  );
}

/** État du moteur de texte : version de llama.cpp, accélération, repli sur le processeur. */
export function engineStatus(): Promise<EngineStatus> {
  return invoke<EngineStatus>("engine_status");
}

/** Ouvre le dossier des journaux du moteur (`llama-*.log`). */
export function openEngineLogs(): Promise<void> {
  return invoke<void>("open_engine_logs");
}

/**
 * Pack CUDA facultatif (cartes NVIDIA) : état, cartes détectées de nouveau
 * si `fresh`.
 */
export function cudaStatus(fresh = false): Promise<CudaStatus> {
  return invoke<CudaStatus>("cuda_status", { fresh });
}

/** Télécharge et installe le pack ; refusé sans la licence de NVIDIA acceptée. */
export function cudaInstall(acceptLicense: boolean): Promise<void> {
  return invoke<void>("cuda_install", { acceptLicense });
}

/** Arrête le téléchargement ou l'installation du pack. */
export function cudaCancel(): Promise<void> {
  return invoke<void>("cuda_cancel");
}

/** Réglage « utiliser CUDA » (prochains chargements). */
export function cudaSetEnabled(enabled: boolean): Promise<void> {
  return invoke<void>("cuda_set_enabled", { enabled });
}

/** Retire le pack (modèles chargés d'abord déchargés). */
export function cudaRemove(): Promise<void> {
  return invoke<void>("cuda_remove");
}

/** Événement du pack CUDA : son état complet à chaque changement. */
export const CUDA_STATUS_EVENT = "engine-cuda";

export function listenCudaStatus(
  onChange: (status: CudaStatus) => void,
): Promise<UnlistenFn> {
  return listen<CudaStatus>(CUDA_STATUS_EVENT, (event) =>
    onChange(event.payload),
  );
}

/**
 * Pack Colibrì facultatif (moteur tiers pour les modèles plus gros que la
 * mémoire) : état.
 */
export function colibriStatus(): Promise<ColibriStatus> {
  return invoke<ColibriStatus>("colibri_status");
}

/**
 * Échecs de Colibrì de cette session : modèles qu'il n'a pas pu lancer,
 * servis par le moteur intégré depuis (détail technique du moteur).
 */
export function colibriFailures(): Promise<ColibriFailure[]> {
  return invoke<ColibriFailure[]>("colibri_failures");
}

/**
 * Télécharge et installe le pack Colibrì ; refusé sans l'accord de
 * l'utilisateur (logiciel tiers, binaires non signés). La suite vient par
 * l'événement.
 */
export function colibriInstall(accept: boolean): Promise<void> {
  return invoke<void>("colibri_install", { accept });
}

/** Arrête le téléchargement ou l'installation du pack Colibrì. */
export function colibriCancel(): Promise<void> {
  return invoke<void>("colibri_cancel");
}

/** Réglage « utiliser Colibrì ». */
export function colibriSetEnabled(enabled: boolean): Promise<void> {
  return invoke<void>("colibri_set_enabled", { enabled });
}

/** Retire le pack Colibrì. */
export function colibriRemove(): Promise<void> {
  return invoke<void>("colibri_remove");
}

/** Événement du pack Colibrì : son état complet à chaque changement. */
export const COLIBRI_STATUS_EVENT = "engine-colibri";

export function listenColibriStatus(
  onChange: (status: ColibriStatus) => void,
): Promise<UnlistenFn> {
  return listen<ColibriStatus>(COLIBRI_STATUS_EVENT, (event) =>
    onChange(event.payload),
  );
}

/**
 * Outils de la Transcription téléchargés à la demande (yt-dlp et Deno) :
 * état ; `check` relève la dernière version si le relevé est dû (au plus une
 * fois par jour pour yt-dlp, par semaine pour Deno ; jamais pendant une
 * transcription), résultat par l'événement.
 */
export function toolsStatus(check = false): Promise<ToolsStatus> {
  return invoke<ToolsStatus>("tools_status", { check });
}

/**
 * Télécharge et installe les outils absents ; refusé sans les licences de
 * yt-dlp (et de ses composants) et de Deno acceptées.
 */
export function toolsInstall(acceptLicenses: boolean): Promise<void> {
  return invoke<void>("tools_install", { acceptLicenses });
}

/** Relève la dernière version et installe les plus récentes. */
export function toolsUpdate(): Promise<void> {
  return invoke<void>("tools_update");
}

/** Arrête les téléchargements et installations des outils en cours. */
export function toolsCancel(): Promise<void> {
  return invoke<void>("tools_cancel");
}

/** Retire les deux outils, leurs archives et leurs caches. */
export function toolsRemove(): Promise<void> {
  return invoke<void>("tools_remove");
}

/** Événement des outils : leur état complet à chaque changement. */
export const TOOLS_STATUS_EVENT = "tools-status";

export function listenToolsStatus(
  onChange: (status: ToolsStatus) => void,
): Promise<UnlistenFn> {
  return listen<ToolsStatus>(TOOLS_STATUS_EVENT, (event) =>
    onChange(event.payload),
  );
}

/**
 * Transcription : sélecteur natif d'un fichier audio ou vidéo ; le chemin
 * choisi (seul transcriptible, avec ceux d'un dépôt natif), ou `null`.
 */
export function transcriptionPickFile(): Promise<string | null> {
  return invoke<string | null>("transcription_pick_file");
}

/** Modèles proposés (installés ou non), modèle et langue d'office. */
export function transcriptionOptions(): Promise<TranscriptionOptions> {
  return invoke<TranscriptionOptions>("transcription_options");
}

/** Durée annoncée d'un fichier remis, ou pourquoi il ne sera pas lu. */
export function transcriptionProbe(path: string): Promise<TranscriptionProbe> {
  return invoke<TranscriptionProbe>("transcription_probe", { path });
}

/**
 * Lance une transcription (refusée si une autre tourne) ; son identifiant.
 * Les échecs (modèle absent, fichier illisible, yt-dlp…) arrivent par l'état.
 */
export function transcriptionStart(
  request: TranscriptionRequest,
): Promise<string> {
  return invoke<string>("transcription_start", { request });
}

/** Annule la transcription en cours. */
export function transcriptionCancel(): Promise<void> {
  return invoke<void>("transcription_cancel");
}

/** Transcription en cours (ou la dernière), avec tous ses passages. */
export function transcriptionStatus(): Promise<TranscriptionStatus> {
  return invoke<TranscriptionStatus>("transcription_status");
}

/** Historique, du plus récent au plus ancien. */
export function transcriptionList(): Promise<TranscriptionItem[]> {
  return invoke<TranscriptionItem[]>("transcription_list");
}

export function transcriptionGet(id: string): Promise<TranscriptionDetail> {
  return invoke<TranscriptionDetail>("transcription_get", { id });
}

export function transcriptionDelete(id: string): Promise<void> {
  return invoke<void>("transcription_delete", { id });
}

export function transcriptionRename(id: string, title: string): Promise<void> {
  return invoke<void>("transcription_rename", { id, title });
}

/**
 * Texte d'une transcription en `.txt`, `.md` ou `.srt` (`timestamps` :
 * horodatage des paragraphes de `.txt` et `.md`), à enregistrer par
 * `save_document`.
 */
export function transcriptionExport(
  id: string,
  format: TranscriptionExportFormat,
  timestamps: boolean,
): Promise<string> {
  return invoke<string>("transcription_export", { id, format, timestamps });
}

/**
 * Événement de la transcription : étape et progression, et seulement les
 * passages nouveaux (à partir de `segmentsFrom` ; relire l'état si ce
 * n'est pas le nombre déjà reçu).
 */
export const TRANSCRIPTION_STATUS_EVENT = "transcription-status";

export function listenTranscriptionStatus(
  onChange: (status: TranscriptionStatus) => void,
): Promise<UnlistenFn> {
  return listen<TranscriptionStatus>(TRANSCRIPTION_STATUS_EVENT, (event) =>
    onChange(event.payload),
  );
}

/** Dossier des modèles du moteur (réglé, ou celui par défaut). */
export function engineModelsDir(): Promise<EngineModelsDir> {
  return invoke<EngineModelsDir>("engine_models_dir");
}

/**
 * Change le dossier des modèles du moteur (choisi par pickModelsFolder), en
 * y déplaçant les modèles si `moveModels` ; progression sur `onEvent`.
 */
export function changeEngineModelsDir(
  path: string,
  moveModels: boolean,
  onEvent: Channel<FolderEvent>,
): Promise<FolderMoved> {
  return invoke<FolderMoved>("change_engine_models_dir", {
    path,
    moveModels,
    onEvent,
  });
}

/** État de la reprise des modèles d'Ollama (ChatonLM 0.9.x). */
export function modelImportState(): Promise<ImportState> {
  return invoke<ImportState>("model_import_state");
}

/** Dossiers d'Ollama de cette origine et leurs modèles. */
export function modelImportScan(origin: ImportOrigin): Promise<ImportSource[]> {
  return invoke<ImportSource[]>("model_import_scan", { origin });
}

/** Reprend `names` du dossier `dir` ; progression par l'événement `model-import`. */
export function modelImportStart(
  origin: ImportOrigin,
  dir: string,
  names: string[],
): Promise<void> {
  return invoke<void>("model_import_start", { origin, dir, names });
}

/** Arrête la reprise (ou le déplacement du dossier) en cours. */
export function modelImportCancel(): Promise<void> {
  return invoke<void>("model_import_cancel");
}

/** Ce qui reste de l'Ollama intégré après sa reprise ; null si rien. */
export function modelImportLeftovers(): Promise<Leftovers | null> {
  return invoke<Leftovers | null>("model_import_leftovers");
}

/** Supprime ce qui reste de l'Ollama intégré (après confirmation). */
export function modelImportCleanup(): Promise<CleanupReport> {
  return invoke<CleanupReport>("model_import_cleanup");
}

/** Événement du moteur : l'état de la reprise à chaque changement. */
export const MODEL_IMPORT_EVENT = "model-import";

export function listenModelImport(
  onChange: (state: ImportState) => void,
): Promise<UnlistenFn> {
  return listen<ImportState>(MODEL_IMPORT_EVENT, (event) =>
    onChange(event.payload),
  );
}

/** Fournisseurs des modèles distants (jamais la clé, seulement son indice). */
export function remoteProviders(): Promise<RemoteProvider[]> {
  return invoke<RemoteProvider[]>("remote_providers");
}

/** Ajoute ou modifie un fournisseur (la clé ne repart jamais vers la page). */
export function saveRemoteProvider(
  input: RemoteProviderInput,
): Promise<RemoteProvider> {
  return invoke<RemoteProvider>("save_remote_provider", { input });
}

/** Retire un fournisseur et sa clé. */
export function deleteRemoteProvider(id: string): Promise<void> {
  return invoke<void>("delete_remote_provider", { id });
}

/** Vérifie la clé et l'adresse d'un fournisseur. */
export function checkRemoteProvider(id: string): Promise<RemoteCheck> {
  return invoke<RemoteCheck>("check_remote_provider", { id });
}

/**
 * Moteur de la recherche web (DuckDuckGo par défaut, ou moteur personnel) et
 * secrets configurés (oui ou non : les clés ne reviennent jamais).
 */
export function webSearchEngine(): Promise<WebSearchEngineChoice> {
  return invoke<WebSearchEngineChoice>("web_search_engine");
}

/**
 * Choisit le moteur de la recherche web ; `secret` (clé, ou adresse de
 * l'instance SearXNG) remplace celui de ce moteur s'il est donné.
 */
export function setWebSearchEngine(
  engine: WebSearchEngine,
  secret: string | null = null,
): Promise<WebSearchEngineChoice> {
  return invoke<WebSearchEngineChoice>("set_web_search_engine", {
    engine,
    secret,
  });
}

/** Oublie la clé (ou l'adresse) d'un moteur ; choisi, DuckDuckGo le remplace. */
export function forgetWebSearchSecret(
  engine: WebSearchEngine,
): Promise<WebSearchEngineChoice> {
  return invoke<WebSearchEngineChoice>("forget_web_search_secret", { engine });
}

/** Essaie un moteur seul, tel qu'il est configuré. */
export function checkWebSearchEngine(
  engine: WebSearchEngine,
): Promise<WebSearchCheck> {
  return invoke<WebSearchCheck>("check_web_search_engine", { engine });
}

/**
 * Modèle que prend « Auto » (pages Proofread et Study, rien de choisi) en ce
 * moment : le meilleur modèle en mémoire, sinon celui du chat ; null si aucun.
 */
export function autoModel(): Promise<string | null> {
  return invoke<string | null>("auto_model");
}

/**
 * Charge un modèle avec le contexte et la durée des réglages ; résout une
 * fois le modèle chargé, rejette avec l'erreur du moteur (modèle absent,
 * mémoire insuffisante...).
 */
export function loadModel(model: string): Promise<void> {
  return invoke<void>("load_model", { model });
}

/** Décharge un modèle (sans effet s'il n'est pas chargé). */
export function unloadModel(model: string): Promise<void> {
  return invoke<void>("unload_model", { model });
}

/** Décharge tous les modèles en mémoire. */
export function unloadAllModels(): Promise<void> {
  return invoke<void>("unload_all_models");
}

/** Réglage du raisonnement mémorisé pour un modèle, ou null. */
export function getThinkPref(model: string): Promise<Think | null> {
  return invoke<Think | null>("get_think_pref", { model });
}

/** Mémorise le réglage du raisonnement choisi pour un modèle. */
export function setThinkPref(model: string, think: Think): Promise<void> {
  return invoke<void>("set_think_pref", { model, think });
}

/**
 * Modèles installés que le pack Colibrì sait servir, avec le moteur choisi
 * pour chacun (onglet Models des réglages, choix « Engine »).
 */
export function modelEngines(): Promise<ModelEngine[]> {
  return invoke<ModelEngine[]>("model_engines");
}

/**
 * Mémorise le moteur choisi pour un modèle ; le modèle, s'il est en mémoire
 * et libre, est déchargé (relancé par le bon moteur à la prochaine demande).
 */
export function setModelEngine(
  model: string,
  engine: ModelEnginePreference,
): Promise<void> {
  return invoke<void>("set_model_engine", { model, engine });
}

/** Historique, de la conversation la plus récemment active à la plus ancienne. */
export function listChats(): Promise<ChatInfo[]> {
  return invoke<ChatInfo[]>("list_chats");
}

export function getChat(id: string): Promise<Chat> {
  return invoke<Chat>("get_chat", { id });
}

/**
 * Envoie un message ; les événements arrivent sur `onEvent`, et la promesse
 * se résout après l'événement final. Rejette si l'envoi est refusé d'emblée
 * (message vide, conversation occupée...).
 */
export function sendMessage(
  request: SendRequest,
  onEvent: Channel<ChatEvent>,
): Promise<void> {
  return invoke<void>("send_message", { request, onEvent });
}

/**
 * Compacte la conversation tout de suite (propre à ChatonLM) : le modèle
 * `model` (celui de la zone de saisie) résume tout ce qui suit le dernier
 * compactage. Rejette si la conversation répond, s'il n'y a rien à
 * compacter, ou si le moteur ou le modèle échoue (message du moteur traduit).
 */
export function compactChat(
  chatId: string,
  model: string,
): Promise<Compaction> {
  return invoke<Compaction>("compact_chat", { chatId, model });
}

/**
 * Prépare des fichiers choisis par leur chemin (sélecteur natif, dépôt), dans
 * l'ordre : chacun est validé, lu et son texte extrait une fois. Un dossier
 * donne ses fichiers de premier niveau, triés par nom. Un fichier refusé
 * porte le texte officiel (« File type not supported »...).
 */
export function stagePaths(paths: string[]): Promise<StageResult[]> {
  return invoke<StageResult[]>("stage_paths", { paths });
}

/**
 * Ouvre le sélecteur de fichiers natif (« Select Files », extensions
 * acceptées) ; chemins choisis, liste vide si l'utilisateur annule.
 */
export function pickFiles(): Promise<string[]> {
  return invoke<string[]>("pick_files");
}

/**
 * Prépare un fichier collé : son contenu part en octets bruts, son nom dans
 * l'en-tête `x-filename`. `size` (taille réelle) permet au backend de refuser
 * un fichier trop gros envoyé sans ses octets.
 */
export function stageBytes(
  filename: string,
  data: Uint8Array,
  size?: number,
): Promise<StageResult> {
  return invoke<StageResult>("stage_bytes", data, {
    headers: {
      "x-filename": encodeURIComponent(filename),
      ...(size !== undefined && { "x-size": String(size) }),
    },
  });
}

/**
 * Prépare l'image du presse-papiers (capture d'écran collée, que WebKitGTK
 * ne donne pas à la page) sous le nom « image.png » ; null s'il n'y en a pas.
 */
export function stageClipboardImage(): Promise<StageResult | null> {
  return invoke<StageResult | null>("stage_clipboard_image");
}

/** Retire des fichiers préparés ; sans effet pour un identifiant inconnu. */
export function unstage(ids: string[]): Promise<void> {
  return invoke<void>("unstage", { ids });
}

/**
 * Enregistre l'image créée d'une réponse (pièce jointe `attachmentId`) par le
 * dialogue natif « Enregistrer » (nom proposé : celui de la pièce jointe) ;
 * vrai si elle est écrite, faux si l'utilisateur annule.
 */
export function saveImage(attachmentId: number): Promise<boolean> {
  return invoke<boolean>("save_image", { attachmentId });
}

/** Arrête une réponse en cours. */
export function cancelMessage(streamId: string): Promise<void> {
  return invoke<void>("cancel_message", { streamId });
}

export function renameChat(id: string, title: string): Promise<void> {
  return invoke<void>("rename_chat", { id, title });
}

/**
 * Range une conversation dans les favoris ou l'en retire (sa date d'activité
 * ne change pas) ; rejette si elle n'existe plus.
 */
export function setChatFavorite(id: string, favorite: boolean): Promise<void> {
  return invoke<void>("set_chat_favorite", { id, favorite });
}

export function deleteChat(id: string): Promise<void> {
  return invoke<void>("delete_chat", { id });
}

/**
 * Conversation éphémère quittée (propre à ChatonLM) : effacée, réponse en
 * cours arrêtée ; rien pour une conversation gardée entre-temps, ordinaire ou
 * inconnue.
 */
export function forgetChat(id: string): Promise<void> {
  return invoke<void>("forget_chat", { id });
}

/**
 * « Keep » (propre à ChatonLM) : la conversation éphémère passe dans
 * l'historique ; rejette si elle n'existe plus.
 */
export function keepChat(id: string): Promise<void> {
  return invoke<void>("keep_chat", { id });
}

/**
 * Événement du moteur quand il crée ou modifie une conversation hors de la
 * page (message reçu par un bot d'Easy Link).
 */
export const CHATS_UPDATED_EVENT = "chats-updated";

export function listenChatsUpdated(
  onChange: (update: ChatsUpdated) => void,
): Promise<UnlistenFn> {
  return listen<ChatsUpdated>(CHATS_UPDATED_EVENT, (event) =>
    onChange(event.payload),
  );
}

// ModelHub (src-tauri/src/commands/hub.rs). Les problèmes de Hugging Face
// (hors ligne, panne, limite de requêtes...) arrivent dans `status.problem`
// des réponses ; une commande ne rejette que pour une vraie panne interne,
// ou un nom invalide.

/** Accueil : rubriques (6 dépôts au plus) et familles, filtrées. */
export function hubHome(filters: HubFilters): Promise<HubHome> {
  return invoke<HubHome>("hub_home", { filters });
}

/** Liste complète d'une rubrique ou d'une famille, filtrée. */
export function hubBrowse(
  scope: HubScope,
  filters: HubFilters,
): Promise<HubList> {
  return invoke<HubList>("hub_browse", { scope, filters });
}

/** Recherche libre sur Hugging Face ; page suivante par `search.cursor`. */
export function hubSearch(search: HubSearch): Promise<HubList> {
  return invoke<HubList>("hub_search", { search });
}

/**
 * Fiche d'un dépôt (`id` = « auteur/dépôt »). `version` : libellé de la
 * version choisie, dont le moteur précise la mémoire au besoin (version
 * `refinable` : tenseur lu à la demande cherché dans ses morceaux) ; sans
 * elle, celle de la version conseillée.
 */
export function hubRepo(id: string, version?: string): Promise<HubRepoResult> {
  return invoke<HubRepoResult>("hub_repo", { id, version: version ?? null });
}

/** README d'un dépôt à une révision (`sha` de la fiche, sinon « main »). */
export function hubReadme(id: string, revision: string): Promise<HubReadme> {
  return invoke<HubReadme>("hub_readme", { id, revision });
}

/** Mémoire de la machine du serveur ; null pour un serveur distant. */
export function hubHardware(): Promise<HubHardware | null> {
  return invoke<HubHardware | null>("hub_hardware");
}

/**
 * Mémoire de la machine du serveur pour la jauge de VRAM des réglages,
 * détectée depuis au plus une seconde ; null pour un serveur distant.
 */
export function machineMemory(): Promise<MachineMemory | null> {
  return invoke<MachineMemory | null>("machine_memory");
}

/**
 * Ce qui occupe la machine hors modèles de texte (vue des ressources, près
 * de la jauge de VRAM des réglages) : modèle de transcription chargé et
 * moteur d'images lancé, où ils calculent et la VRAM qu'ils prennent.
 */
export function resourcesView(): Promise<ResourcesView> {
  return invoke<ResourcesView>("resources_view");
}

/**
 * Lance (ou met en file) un téléchargement ; sans effet s'il est déjà en
 * cours ou en file. Rejette pour un nom invalide.
 */
export function hubDownload(request: HubDownloadRequest): Promise<void> {
  return invoke<void>("hub_download", { request });
}

/** Arrête un téléchargement en cours ou en file. */
export function hubCancelDownload(model: string): Promise<void> {
  return invoke<void>("hub_cancel_download", { model });
}

/**
 * Met en pause un téléchargement en file ou en cours : ce qui est reçu est
 * gardé, la reprise repart de là.
 */
export function hubPauseDownload(model: string): Promise<void> {
  return invoke<void>("hub_pause_download", { model });
}

/** Reprend un téléchargement en pause (de nouveau en file, à sa place). */
export function hubResumeDownload(model: string): Promise<void> {
  return invoke<void>("hub_resume_download", { model });
}

/**
 * Fait passer un téléchargement en premier : il démarre tout de suite, le
 * dernier en cours retournant en file si les places sont prises.
 */
export function hubPrioritizeDownload(model: string): Promise<void> {
  return invoke<void>("hub_prioritize_download", { model });
}

/** Téléchargements en cours, en file et terminés, dans l'ordre de demande. */
export function hubDownloads(): Promise<HubDownload[]> {
  return invoke<HubDownload[]>("hub_downloads");
}

/** Retire de la liste un téléchargement terminé, échoué ou arrêté. */
export function hubDismissDownload(model: string): Promise<void> {
  return invoke<void>("hub_dismiss_download", { model });
}

/** Tous les modèles installés (embeddings compris), du plus récent au plus ancien. */
export function hubInstalled(): Promise<HubInstalled[]> {
  return invoke<HubInstalled[]>("hub_installed");
}

/** Supprime un modèle du serveur. */
export function hubDeleteModel(model: string): Promise<void> {
  return invoke<void>("hub_delete_model", { model });
}

/** Événement du moteur à chaque changement des téléchargements (hub::DOWNLOADS_EVENT). */
export const HUB_DOWNLOADS_EVENT = "hub-downloads";

/** Écoute la liste complète des téléchargements, émise à chaque changement. */
export function listenHubDownloads(
  onChange: (downloads: HubDownload[]) => void,
): Promise<UnlistenFn> {
  return listen<HubDownload[]>(HUB_DOWNLOADS_EVENT, (event) =>
    onChange(event.payload),
  );
}

// Dictée (étape 17, propre à ChatonLM).

/** Réglages de la dictée. */
export function getDictationSettings(): Promise<DictationSettings> {
  return invoke<DictationSettings>("get_dictation_settings");
}

/**
 * Enregistre puis applique (raccourci lié ou délié selon `enabled`) ; renvoie
 * les réglages à jour.
 */
export function updateDictationSettings(
  patch: DictationPatch,
): Promise<DictationSettings> {
  return invoke<DictationSettings>("update_dictation_settings", { patch });
}

/** Consignes par défaut du nettoyage et langues proposées. */
export function dictationInfo(): Promise<DictationInfo> {
  return invoke<DictationInfo>("dictation_info");
}

/** Micros branchés et nom de l'entrée par défaut, relus à chaque appel. */
export function dictationMicrophones(): Promise<MicrophoneList> {
  return invoke<MicrophoneList>("dictation_microphones");
}

/** Phase, raccourci, zone de notification et dernier résultat. */
export function dictationStatus(): Promise<DictationStatus> {
  return invoke<DictationStatus>("dictation_status");
}

/** Commence ou arrête une dictée (comme le raccourci en mode bascule). */
export function dictationToggle(): Promise<void> {
  return invoke<void>("dictation_toggle");
}

/** Abandonne la dictée en cours sans rien copier. */
export function dictationCancel(): Promise<void> {
  return invoke<void>("dictation_cancel");
}

/**
 * Bouton Stop du bandeau « VS Code utilise le micro » : abandonne la dictée
 * tenue par l'extension VS Code (rien ne lui est rendu).
 */
export function dictationStopEditor(): Promise<void> {
  return invoke<void>("dictation_stop_editor");
}

/**
 * Copie le texte du dernier résultat dans le presse-papiers (copie
 * automatique coupée) ; `lastResult.copied` passe à vrai. Erreur « Nothing to
 * copy » sans texte.
 */
export function dictationCopyLast(): Promise<void> {
  return invoke<void>("dictation_copy_last");
}

/** Nouvel essai de liaison du raccourci global. */
export function dictationBindShortcut(): Promise<void> {
  return invoke<void>("dictation_bind_shortcut");
}

/** Ouvre la boîte du bureau qui choisit la touche du raccourci. */
export function dictationConfigureShortcut(): Promise<void> {
  return invoke<void>("dictation_configure_shortcut");
}

/** Événement du moteur à chaque changement du statut (dictation::STATUS_EVENT). */
export const DICTATION_STATUS_EVENT = "dictation-status";

export function listenDictationStatus(
  onChange: (status: DictationStatus) => void,
): Promise<UnlistenFn> {
  return listen<DictationStatus>(DICTATION_STATUS_EVENT, (event) =>
    onChange(event.payload),
  );
}

/**
 * Corrige ou reformule `text` avec le modèle de la correction (réglage
 * `proofreadModel`, sinon celui du chat) ; les évènements arrivent sur
 * `onEvent` (Started, Delta, PartDone, puis Done ou Error) et la promesse se
 * résout après le dernier. `jobId`, choisi par la page, sert à l'arrêter.
 */
export function proofreadRun(
  jobId: string,
  text: string,
  mode: ProofreadMode,
  onEvent: Channel<ProofreadEvent>,
): Promise<void> {
  return invoke<void>("proofread_run", { jobId, text, mode, onEvent });
}

/** Arrête une correction ; sans effet si elle est déjà finie. */
export function proofreadCancel(jobId: string): Promise<void> {
  return invoke<void>("proofread_cancel", { jobId });
}

/**
 * Arrête toutes les corrections en cours : au chargement de la page, celles
 * d'une page rechargée (plus personne ne lit leurs évènements).
 */
export function proofreadCancelAll(): Promise<void> {
  return invoke<void>("proofread_cancel_all");
}

/** Dernière correction du raccourci global (action « Show »), ou null. */
export function proofreadLastSelection(): Promise<SelectionResult | null> {
  return invoke<SelectionResult | null>("proofread_last_selection");
}

/** Raccourcis globaux (dictée, correction de la sélection). */
export function shortcutsStatus(): Promise<ShortcutsStatus> {
  return invoke<ShortcutsStatus>("shortcuts_status");
}

/** Nouvel essai de liaison des raccourcis globaux demandés. */
export function shortcutsBind(): Promise<void> {
  return invoke<void>("shortcuts_bind");
}

/** Ouvre la boîte du bureau qui choisit les touches des raccourcis. */
export function shortcutsConfigure(): Promise<void> {
  return invoke<void>("shortcuts_configure");
}

/** Raccourci global que l'app fait choisir (Windows). */
export type GlobalShortcutId = "dictation" | "proofread" | "readAloud";

/**
 * Combinaison saisie dans l'app pour un raccourci global (Windows, où
 * ChatonLM enregistre lui-même les touches : `chooser` vaut « app ») : le
 * moteur la contrôle, l'enregistre et relie. Rejette avec un message traduit
 * (touche refusée, modificateur manquant, même combinaison que l'autre
 * raccourci) ; une combinaison tenue par une autre application est gardée,
 * et le statut rendu le dit (`taken`).
 */
export function shortcutsSetTrigger(
  id: GlobalShortcutId,
  keys: ShortcutKeys,
): Promise<ShortcutsStatus> {
  return invoke<ShortcutsStatus>("shortcuts_set_trigger", { id, keys });
}

/** Oublie la combinaison choisie : retour à celle par défaut. */
export function shortcutsResetTrigger(
  id: GlobalShortcutId,
): Promise<ShortcutsStatus> {
  return invoke<ShortcutsStatus>("shortcuts_reset_trigger", { id });
}

/**
 * Saisie d'une combinaison ouverte ou fermée : ouverte, les raccourcis
 * globaux sont suspendus (la combinaison actuelle arrive à la page au lieu de
 * lancer la dictée).
 */
export function shortcutsRecording(active: boolean): Promise<void> {
  return invoke<void>("shortcuts_recording", { active });
}

/** Événement du moteur à chaque changement (desktop::SHORTCUTS_EVENT). */
export const SHORTCUTS_STATUS_EVENT = "shortcuts-status";

export function listenShortcutsStatus(
  onChange: (status: ShortcutsStatus) => void,
): Promise<UnlistenFn> {
  return listen<ShortcutsStatus>(SHORTCUTS_STATUS_EVENT, (event) =>
    onChange(event.payload),
  );
}

/** Cours (onglet Study), du plus récemment actif au plus ancien. */
export function studyList(): Promise<CourseSummary[]> {
  return invoke<CourseSummary[]>("study_list");
}

/**
 * Cours complet ; le moteur relance la génération de ce qui manque.
 * Erreur `notFound` s'il n'existe pas (supprimé).
 */
export function studyGet(courseId: string): Promise<Course> {
  return invoke<Course>("study_get", { courseId });
}

/**
 * Crée un cours et lance la préparation du plan ; renvoie son identifiant.
 * Les documents (`documentIds`, fichiers préparés par `pickFiles` /
 * `stagePaths`) sont repris par le cours.
 */
export function studyCreate(course: NewCourse): Promise<string> {
  return invoke<string>("study_create", { course });
}

/** Sens choisi d'un sujet ambigu (`null` : garder le sujet tel quel). */
export function studyClarify(
  courseId: string,
  choice: string | null,
): Promise<void> {
  return invoke<void>("study_clarify", { courseId, choice });
}

/** Nouveau plan (cours pas encore commencé). */
export function studyReplan(courseId: string): Promise<void> {
  return invoke<void>("study_replan", { courseId });
}

/** Commence le cours (plan prêt). */
export function studyStart(courseId: string): Promise<void> {
  return invoke<void>("study_start", { courseId });
}

/**
 * Corrige une réponse ; une question déjà répondue renvoie sa première
 * réponse, inchangée.
 */
export function studyAnswer(
  courseId: string,
  questionId: string,
  answer: AnswerValue,
): Promise<Answered> {
  return invoke<Answered>("study_answer", { courseId, questionId, answer });
}

/** Enregistre l'étape et le temps passé (sans `study-updated`). */
export function studyProgress(
  courseId: string,
  position: string,
  elapsedMs: number,
): Promise<void> {
  return invoke<void>("study_progress", { courseId, position, elapsedMs });
}

/** « Explain differently » : nouvelle explication et nouvelles questions. */
export function studyRemedy(courseId: string, level: number): Promise<void> {
  return invoke<void>("study_remedy", { courseId, level });
}

/** « Continue anyway » : palier marqué à revoir. */
export function studySkip(courseId: string, level: number): Promise<void> {
  return invoke<void>("study_skip", { courseId, level });
}

/** Refait un palier (réponses du palier effacées). */
export function studyRegenerate(
  courseId: string,
  level: number,
): Promise<void> {
  return invoke<void>("study_regenerate", { courseId, level });
}

/** Relance les parties en échec ; `withoutWeb` : sans recherche web. */
export function studyRetry(
  courseId: string,
  withoutWeb = false,
): Promise<void> {
  return invoke<void>("study_retry", { courseId, withoutWeb });
}

/**
 * « I don't understand » sur une section : explication en flux sur
 * `onEvent` (Delta, puis Done ou Error), enregistrée à la fin.
 */
export function studyExplain(
  courseId: string,
  level: number,
  section: number,
  streamId: string,
  onEvent: Channel<StudyStreamEvent>,
): Promise<void> {
  return invoke<void>("study_explain", {
    courseId,
    level,
    section,
    streamId,
    onEvent,
  });
}

/** « Ask a question » sur un palier : réponse en flux, enregistrée. */
export function studyAsk(
  courseId: string,
  level: number,
  question: string,
  streamId: string,
  onEvent: Channel<StudyStreamEvent>,
): Promise<void> {
  return invoke<void>("study_ask", {
    courseId,
    level,
    question,
    streamId,
    onEvent,
  });
}

/** Arrête une réponse en flux ; sans effet si elle est finie. */
export function studyStreamCancel(streamId: string): Promise<void> {
  return invoke<void>("study_stream_cancel", { streamId });
}

/** Fiche du cours en Markdown (à copier). */
export function studyNotes(courseId: string): Promise<string> {
  return invoke<string>("study_notes", { courseId });
}

/** Enregistre la fiche (boîte native) ; `false` si annulé. */
export function studySaveNotes(courseId: string): Promise<boolean> {
  return invoke<boolean>("study_save_notes", { courseId });
}

/** Supprime un cours. */
export function studyDelete(courseId: string): Promise<void> {
  return invoke<void>("study_delete", { courseId });
}

/**
 * Met en pause (`paused`) ou reprend la génération d'un cours : en pause,
 * sa partie en cours d'écriture est arrêtée et plus rien n'est écrit pour
 * lui (les autres cours continuent) ; enregistré par le moteur.
 */
export function studyPause(courseId: string, paused: boolean): Promise<void> {
  return invoke<void>("study_pause", { courseId, paused });
}

/** Événement du moteur à chaque changement d'un cours (study::UPDATED_EVENT). */
export const STUDY_UPDATED_EVENT = "study-updated";

export function listenStudyUpdated(
  onChange: (update: StudyUpdated) => void,
): Promise<UnlistenFn> {
  return listen<StudyUpdated>(STUDY_UPDATED_EVENT, (event) =>
    onChange(event.payload),
  );
}

/**
 * Atelier (moteur de tâches longues, propre à ChatonLM) : projets, du plus
 * récent au plus ancien (rang dans la file compris).
 */
export function workshopList(): Promise<ProjectSummary[]> {
  return invoke<ProjectSummary[]>("workshop_list");
}

/** Projet complet : tâche, pièces jointes, question en attente, rapport. */
export function workshopGet(id: number): Promise<ProjectDetail> {
  return invoke<ProjectDetail>("workshop_get", { id });
}

/**
 * Crée un projet (sous-dossier du dossier des projets) et le met en file ;
 * les pièces jointes préparées (`attachmentIds`) sont reprises par le
 * moteur. Rend son identifiant.
 */
export function workshopCreate(project: NewProjectRequest): Promise<number> {
  return invoke<number>("workshop_create", { project });
}

/** Événements après `sinceSeq` (0 : depuis le début), au plus 1 000. */
export function workshopEvents(
  id: number,
  sinceSeq: number,
): Promise<WorkshopEvent[]> {
  return invoke<WorkshopEvent[]>("workshop_events", { id, sinceSeq });
}

/** Parties du plan, état relu de ce que le moteur a sauvé. */
export function workshopParts(id: number): Promise<WorkshopPartSummary[]> {
  return invoke<WorkshopPartSummary[]>("workshop_parts", { id });
}

/** Une partie (0 : version d'un seul jet) : texte sauvé et vérifications. */
export function workshopPart(
  id: number,
  brickId: number,
): Promise<WorkshopPart> {
  return invoke<WorkshopPart>("workshop_part", { id, brickId });
}

/** Réponse à la question en attente (« J'ai besoin de toi »). */
export function workshopAnswer(
  id: number,
  questionId: number,
  answer: WorkshopAnswer,
): Promise<void> {
  return invoke<void>("workshop_answer", {
    id,
    answer: { questionId, answer },
  });
}

/** Pause : l'état est gardé, la reprise ne refait rien. */
export function workshopPause(id: number): Promise<void> {
  return invoke<void>("workshop_pause", { id });
}

/** Reprise d'un projet en pause, échoué, ou qui attendait au lancement. */
export function workshopResume(id: number): Promise<void> {
  return invoke<void>("workshop_resume", { id });
}

export function workshopCancel(id: number): Promise<void> {
  return invoke<void>("workshop_cancel", { id });
}

/** Supprime le projet ; `deleteFiles` : son dossier aussi. */
export function workshopDelete(
  id: number,
  deleteFiles: boolean,
): Promise<void> {
  return invoke<void>("workshop_delete", { id, deleteFiles });
}

/** Ouvre le dossier du projet dans le gestionnaire de fichiers. */
export function workshopOpenFolder(id: number): Promise<void> {
  return invoke<void>("workshop_open_folder", { id });
}

/** Ouvre le livrable avec l'application par défaut (refusé avant la livraison). */
export function workshopOpenFile(id: number): Promise<void> {
  return invoke<void>("workshop_open_file", { id });
}

/**
 * Nature proposée d'un lien : « media » (vidéo ou audio connus, à
 * transcrire), sinon « page ». Refus (texte traduit par le moteur) si ce
 * n'est pas une adresse http(s). Sans réseau.
 */
export function workshopLinkKind(url: string): Promise<WorkshopSourceKind> {
  return invoke<WorkshopSourceKind>("workshop_link_kind", { url });
}

/**
 * Extensions des fichiers audio et vidéo qu'un projet sait transcrire
 * (minuscules, sans point).
 */
export function workshopMediaExtensions(): Promise<string[]> {
  return invoke<string[]>("workshop_media_extensions");
}

/**
 * Sources lues d'un projet, par numéro : pièces jointes en texte, puis
 * liens, médias et pages trouvées une fois lus (une source en échec n'y
 * est pas : événement `sourceFailed` du journal).
 */
export function workshopSources(id: number): Promise<WorkshopSource[]> {
  return invoke<WorkshopSource[]>("workshop_sources", { id });
}

/** Spécification retenue (critères numérotés), ou `null` avant. */
export function workshopSpec(id: number): Promise<WorkshopSpec | null> {
  return invoke<WorkshopSpec | null>("workshop_spec", { id });
}

/**
 * Sélecteur de dossier natif du dossier des projets ; `null` si
 * l'utilisateur annule. Seul le dossier rendu est accepté ensuite par
 * `workshopSetSettings`.
 */
export function workshopPickDir(): Promise<string | null> {
  return invoke<string | null>("workshop_pick_dir");
}

export function workshopSettings(): Promise<WorkshopSettings> {
  return invoke<WorkshopSettings>("workshop_settings");
}

export function workshopSetSettings(
  patch: WorkshopSettingsPatch,
): Promise<WorkshopSettings> {
  return invoke<WorkshopSettings>("workshop_set_settings", { patch });
}

/**
 * Modèle qu'un nouveau projet prendrait (`model` vide : choisi par
 * l'Atelier) et ses avertissements.
 */
export function workshopModelCheck(model: string): Promise<ModelCheck> {
  return invoke<ModelCheck>("workshop_model_check", {
    model: model === "" ? null : model,
  });
}

/** Événement du moteur : un projet a changé (débit borné : relire). */
export const WORKSHOP_EVENT = "workshop-event";

export function listenWorkshop(
  onChange: (notice: WorkshopNotice) => void,
): Promise<UnlistenFn> {
  return listen<WorkshopNotice>(WORKSHOP_EVENT, (event) =>
    onChange(event.payload),
  );
}

/** Catalogue des modèles de transcription, avec leur présence sur le disque. */
export function speechModels(): Promise<SpeechModelInfo[]> {
  return invoke<SpeechModelInfo[]>("speech_models");
}

/** Téléchargements des modèles de transcription. */
export function speechDownloads(): Promise<SpeechDownload[]> {
  return invoke<SpeechDownload[]>("speech_downloads");
}

/** Met un modèle de transcription en file (sans effet s'il y est déjà). */
export function speechDownload(id: string): Promise<void> {
  return invoke<void>("speech_download", { id });
}

export function speechCancelDownload(id: string): Promise<void> {
  return invoke<void>("speech_cancel_download", { id });
}

/** Retire de la liste un téléchargement fini, échoué ou annulé. */
export function speechDismissDownload(id: string): Promise<void> {
  return invoke<void>("speech_dismiss_download", { id });
}

/** Supprime les fichiers d'un modèle de transcription. */
export function speechDeleteModel(id: string): Promise<void> {
  return invoke<void>("speech_delete_model", { id });
}

/** Événement du moteur à chaque changement des téléchargements (dictation::downloads::DOWNLOADS_EVENT). */
export const SPEECH_DOWNLOADS_EVENT = "speech-downloads";

export function listenSpeechDownloads(
  onChange: (downloads: SpeechDownload[]) => void,
): Promise<UnlistenFn> {
  return listen<SpeechDownload[]>(SPEECH_DOWNLOADS_EVENT, (event) =>
    onChange(event.payload),
  );
}

// Lecture à voix haute (propre à ChatonLM, src-tauri/src/tts).

/**
 * Lit la réponse `messageId` de `chatId` (une seule lecture dans l'app : la
 * précédente s'arrête). Voix absente : `needsVoice`, sauf avec `download`
 * (accord donné) : la voix est téléchargée, puis la lecture démarre.
 */
export function readAloud(
  chatId: string,
  messageId: number,
  download: boolean,
): Promise<ReadAloudOutcome> {
  return invoke<ReadAloudOutcome>("read_aloud", {
    chatId,
    messageId,
    download,
  });
}

/**
 * Lit le passage `passage` du cours `courseId` (onglet Study ; clés dans
 * src-tauri/src/study/passage.rs), comme `readAloud`.
 */
export function readAloudStudy(
  courseId: string,
  passage: string,
  download: boolean,
): Promise<ReadAloudOutcome> {
  return invoke<ReadAloudOutcome>("read_aloud_study", {
    courseId,
    passage,
    download,
  });
}

/** Arrête la lecture en cours (sans effet au repos). */
export function readAloudStop(): Promise<void> {
  return invoke<void>("read_aloud_stop");
}

/** État de la lecture (lu au montage, puis tenu à jour par l'événement). */
export function readAloudState(): Promise<ReadAloudState> {
  return invoke<ReadAloudState>("read_aloud_state");
}

/** Événement du moteur à chaque changement de la lecture (tts::READ_ALOUD_EVENT). */
export const READ_ALOUD_EVENT = "read-aloud";

export function listenReadAloud(
  onChange: (state: ReadAloudState) => void,
): Promise<UnlistenFn> {
  return listen<ReadAloudState>(READ_ALOUD_EVENT, (event) =>
    onChange(event.payload),
  );
}

/** Catalogue des voix, avec leur présence sur le disque. */
export function voiceModels(): Promise<VoiceModelInfo[]> {
  return invoke<VoiceModelInfo[]>("voice_models");
}

/** Téléchargements des voix. */
export function voiceDownloads(): Promise<SpeechDownload[]> {
  return invoke<SpeechDownload[]>("voice_downloads");
}

/** Met une voix en file (sans effet si elle y est déjà). */
export function voiceDownload(id: string): Promise<void> {
  return invoke<void>("voice_download", { id });
}

export function voiceCancelDownload(id: string): Promise<void> {
  return invoke<void>("voice_cancel_download", { id });
}

/** Retire de la liste un téléchargement fini, échoué ou annulé. */
export function voiceDismissDownload(id: string): Promise<void> {
  return invoke<void>("voice_dismiss_download", { id });
}

/** Supprime les fichiers d'une voix (refusé pendant son téléchargement). */
export function voiceDeleteModel(id: string): Promise<void> {
  return invoke<void>("voice_delete_model", { id });
}

/** Événement du moteur à chaque changement des téléchargements des voix (tts::VOICE_DOWNLOADS_EVENT). */
export const VOICE_DOWNLOADS_EVENT = "voice-downloads";

export function listenVoiceDownloads(
  onChange: (downloads: SpeechDownload[]) => void,
): Promise<UnlistenFn> {
  return listen<SpeechDownload[]>(VOICE_DOWNLOADS_EVENT, (event) =>
    onChange(event.payload),
  );
}

// Modèles d'images (propre à ChatonLM, src-tauri/src/image_models ; contrat
// .tools/research/83-image-models-contract.md) : choisis sur Hugging Face,
// téléchargés par ChatonLM avec les pièces annexes de leur famille.

/** Installés et en cours, puis recommandations non installées. */
export function imageModels(): Promise<ImageModelInfo[]> {
  return invoke<ImageModelInfo[]>("image_models");
}

/** Ce que la machine permet (moteur, carte graphique, processeur, place). */
export function imageMachine(): Promise<ImageMachine> {
  return invoke<ImageMachine>("image_machine");
}

/**
 * Dépôts d'images sur Hugging Face ; texte vide : les plus téléchargés. Sans
 * `showUnsupported`, les dépôts non pris en charge ou restreints sont retirés
 * (et comptés dans `hiddenUnsupported`).
 */
export function imageSearch(
  query: string,
  showUnsupported: boolean,
): Promise<ImageSearchResult> {
  return invoke<ImageSearchResult>("image_search", { query, showUnsupported });
}

/** Fiche d'un dépôt (`auteur/nom`) : fichiers, pièces annexes, révision. */
export function imageRepo(repo: string): Promise<ImageRepoDetail> {
  return invoke<ImageRepoDetail>("image_repo", { repo });
}

/**
 * Met en file un fichier d'un dépôt à cette révision, avec les pièces de sa
 * famille qui manquent ; rejette (texte traduit) faute de place, pour un
 * dépôt restreint, une famille inconnue...
 */
export function imageDownload(
  repo: string,
  file: string,
  revision: string,
): Promise<void> {
  return invoke<void>("image_download", { repo, file, revision });
}

/** Téléchargements des modèles d'images (identifiant : celui du modèle). */
export function imageDownloads(): Promise<SpeechDownload[]> {
  return invoke<SpeechDownload[]>("image_downloads");
}

export function imageCancelDownload(id: string): Promise<void> {
  return invoke<void>("image_cancel_download", { id });
}

/** Retire de la liste un téléchargement fini, échoué ou annulé. */
export function imageDismissDownload(id: string): Promise<void> {
  return invoke<void>("image_dismiss_download", { id });
}

/**
 * Supprime un modèle (les pièces qu'un autre modèle cite restent) ; refusé
 * pendant son téléchargement.
 */
export function imageDeleteModel(id: string): Promise<void> {
  return invoke<void>("image_delete_model", { id });
}

/** Choisit le modèle de la génération d'images (`""` : aucun). */
export function imageUseModel(id: string): Promise<void> {
  return invoke<void>("image_use_model", { id });
}

/**
 * Réglages avancés du modèle d'images choisi (étapes, CFG, prompt négatif,
 * graine) et valeurs de sa famille ; `null` : aucun modèle choisi.
 */
export function imageSettings(): Promise<ImageSettingsView | null> {
  return invoke<ImageSettingsView | null>("image_settings");
}

/** Enregistre les réglages avancés du modèle `id` (vides : valeurs du modèle). */
export function imageSetSettings(
  id: string,
  settings: ImageSettings,
): Promise<void> {
  return invoke<void>("image_set_settings", { id, settings });
}

/** Événement du moteur à chaque changement des téléchargements des modèles d'images. */
export const IMAGE_DOWNLOADS_EVENT = "image-downloads";

export function listenImageDownloads(
  onChange: (downloads: SpeechDownload[]) => void,
): Promise<UnlistenFn> {
  return listen<SpeechDownload[]>(IMAGE_DOWNLOADS_EVENT, (event) =>
    onChange(event.payload),
  );
}

// Mode conversation vocale (propre à ChatonLM, src-tauri/src/voice_mode) : une
// seule séance dans l'app ; la page qui l'a lancée envoie les phrases reçues.

/**
 * Ce qui manque avant de démarrer : modèle de transcription et voix de la
 * langue attendue (tailles des téléchargements), ou ce qui rend la machine
 * incapable (`unavailable`, texte traduit).
 */
export function voiceModeRequirements(): Promise<VoiceModeRequirements> {
  return invoke<VoiceModeRequirements>("voice_mode_requirements");
}

/**
 * Démarre la séance (sans effet si elle est déjà active) ; rejette avec un
 * texte traduit si un prérequis manque, si une dictée est en cours ou si le
 * micro ne s'ouvre pas.
 */
export function voiceModeStart(): Promise<void> {
  return invoke<void>("voice_mode_start");
}

/** Termine la séance (la voix s'arrête ; la réponse écrite continue). */
export function voiceModeStop(): Promise<void> {
  return invoke<void>("voice_mode_stop");
}

/**
 * Bouton Stop du bandeau « VS Code utilise le micro » : termine la séance
 * tenue par l'extension VS Code (sans effet sur une séance de la page).
 */
export function voiceModeStopEditor(): Promise<void> {
  return invoke<void>("voice_mode_stop_editor");
}

/** Ferme (`true`) ou rouvre le micro ; une réponse en cours reste lue. */
export function voiceModeMute(muted: boolean): Promise<void> {
  return invoke<void>("voice_mode_mute", { muted });
}

/** Coupe la voix et la réponse en cours (Responding, Speaking), puis écoute. */
export function voiceModeInterrupt(): Promise<void> {
  return invoke<void>("voice_mode_interrupt");
}

/** « J'ai fini » : la phrase en cours (Hearing) part tout de suite. */
export function voiceModeEndTurn(): Promise<void> {
  return invoke<void>("voice_mode_end_turn");
}

/**
 * Push-to-talk : appui (`true`, la réponse en cours est d'abord coupée) puis
 * relâche (`false`, fin du tour).
 */
export function voiceModeHold(pressed: boolean): Promise<void> {
  return invoke<void>("voice_mode_hold", { pressed });
}

/** Reprend l'écoute après la pause (2 min sans parole). */
export function voiceModeResume(): Promise<void> {
  return invoke<void>("voice_mode_resume");
}

/**
 * L'envoi de la phrase du tour `turn` a été refusé d'emblée par la page :
 * avis `failed` avec `message` (déjà traduit), puis nouvelle écoute.
 */
export function voiceModeReplyFailed(
  turn: number,
  message: string,
): Promise<void> {
  return invoke<void>("voice_mode_reply_failed", { turn, message });
}

/** État de la séance (lu au montage, puis tenu à jour par l'événement). */
export function voiceModeState(): Promise<VoiceModeState> {
  return invoke<VoiceModeState>("voice_mode_state");
}

/** Consigne vocale par défaut. */
export function voiceModeInfo(): Promise<VoiceModeInfo> {
  return invoke<VoiceModeInfo>("voice_mode_info");
}

export function getVoiceModeSettings(): Promise<VoiceModeSettings> {
  return invoke<VoiceModeSettings>("get_voice_mode_settings");
}

/** Enregistre et applique aussitôt à une séance en cours. */
export function updateVoiceModeSettings(
  patch: VoiceModeSettingsPatch,
): Promise<VoiceModeSettings> {
  return invoke<VoiceModeSettings>("update_voice_mode_settings", { patch });
}

/** Événement du moteur à chaque changement de la séance. */
export const VOICE_MODE_EVENT = "voice-mode";
/** Niveaux du micro et de la voix, ~15 fois par seconde pendant une séance. */
export const VOICE_MODE_LEVEL_EVENT = "voice-mode-level";
/** Phrase transcrite, à envoyer par la page de la séance. */
export const VOICE_MODE_UTTERANCE_EVENT = "voice-mode-utterance";

export function listenVoiceMode(
  onChange: (state: VoiceModeState) => void,
): Promise<UnlistenFn> {
  return listen<VoiceModeState>(VOICE_MODE_EVENT, (event) =>
    onChange(event.payload),
  );
}

export function listenVoiceModeLevel(
  onLevel: (level: VoiceModeLevel) => void,
): Promise<UnlistenFn> {
  return listen<VoiceModeLevel>(VOICE_MODE_LEVEL_EVENT, (event) =>
    onLevel(event.payload),
  );
}

export function listenVoiceModeUtterance(
  onUtterance: (utterance: VoiceModeUtterance) => void,
): Promise<UnlistenFn> {
  return listen<VoiceModeUtterance>(VOICE_MODE_UTTERANCE_EVENT, (event) =>
    onUtterance(event.payload),
  );
}

// Mises à jour de ChatonLM (étape 18c, src-tauri/src/updater).

/** État des mises à jour et réglage Auto-download. */
export function updateStatus(): Promise<UpdateStatus> {
  return invoke<UpdateStatus>("update_status");
}

/**
 * Vérifie tout de suite (« Check for updates », Retry) ; pendant une autre
 * vérification, attend sa fin. Renvoie l'état d'après ; la suite
 * (téléchargement en fond) arrive par l'évènement « update-status ».
 */
export function checkForUpdates(): Promise<UpdateStatus> {
  return invoke<UpdateStatus>("check_for_updates");
}

/**
 * Télécharge en fond la mise à jour annoncée (Auto-download coupé) ;
 * rejette s'il n'y en a pas.
 */
export function downloadUpdate(): Promise<UpdateStatus> {
  return invoke<UpdateStatus>("download_update");
}

/**
 * Arrête les services, installe la mise à jour prête (boîte de mot de passe
 * du système pour un .deb) et relance ChatonLM ; rejette, sans rien arrêter,
 * si elle n'est pas prête ou si le dossier de l'AppImage n'est pas
 * inscriptible.
 */
export function restartToUpdate(): Promise<void> {
  return invoke<void>("restart_to_update");
}

/** Réglage « Auto-download updates » ; renvoie l'état d'après. */
export function setAutoDownload(enabled: boolean): Promise<UpdateStatus> {
  return invoke<UpdateStatus>("set_auto_download", { enabled });
}

/** Versions installées : ChatonLM, et le moteur llama.cpp s'il est livré. */
export function appVersions(): Promise<AppVersions> {
  return invoke<AppVersions>("app_versions");
}

/** Événement du moteur à chaque changement de l'état des mises à jour. */
export const UPDATE_STATUS_EVENT = "update-status";

export function listenUpdateStatus(
  onChange: (status: UpdateStatus) => void,
): Promise<UnlistenFn> {
  return listen<UpdateStatus>(UPDATE_STATUS_EVENT, (event) =>
    onChange(event.payload),
  );
}

// Easy Link (propre à ChatonLM) : bots Telegram et Discord tenus par le
// moteur ; la page règle et montre leur état. Chaque commande renvoie l'état
// d'après ; le jeton d'un bot ne revient jamais.

/** Bots (Telegram, puis Discord), comptes liés et code d'appairage en cours. */
export function easyLinkState(): Promise<EasyLinkState> {
  return invoke<EasyLinkState>("easy_link_state");
}

/**
 * Vérifie le jeton auprès de la messagerie, l'enregistre et active le bot ;
 * rejette (message du moteur, déjà traduit) si le jeton est refusé ou la
 * messagerie injoignable.
 */
export function easyLinkConnect(
  platform: EasyLinkPlatform,
  token: string,
): Promise<EasyLinkState> {
  return invoke<EasyLinkState>("easy_link_connect", { platform, token });
}

/** Oublie le jeton du bot et délie les comptes de cette messagerie. */
export function easyLinkDisconnect(
  platform: EasyLinkPlatform,
): Promise<EasyLinkState> {
  return invoke<EasyLinkState>("easy_link_disconnect", { platform });
}

/**
 * « Let VS Code notify me through Easy Link » (coupé par défaut) : l'extension
 * peut faire envoyer un court message aux comptes liés à la fin d'une tâche.
 */
export function easyLinkSetVscodeNotify(
  enabled: boolean,
): Promise<EasyLinkState> {
  return invoke<EasyLinkState>("easy_link_set_vscode_notify", { enabled });
}

/** Active ou désactive un bot, sans oublier son jeton ni ses comptes. */
export function easyLinkSetEnabled(
  platform: EasyLinkPlatform,
  enabled: boolean,
): Promise<EasyLinkState> {
  return invoke<EasyLinkState>("easy_link_set_enabled", { platform, enabled });
}

/**
 * Nouveau code d'appairage (six chiffres, dix minutes) pour cette
 * messagerie ; il remplace celui en cours, quel qu'il soit.
 */
export function easyLinkPair(
  platform: EasyLinkPlatform,
): Promise<EasyLinkState> {
  return invoke<EasyLinkState>("easy_link_pair", { platform });
}

/** Abandonne le code d'appairage en cours. */
export function easyLinkCancelPairing(): Promise<EasyLinkState> {
  return invoke<EasyLinkState>("easy_link_cancel_pairing");
}

/** Délie un compte : le bot ne lui répond plus. */
export function easyLinkUnlink(accountId: number): Promise<EasyLinkState> {
  return invoke<EasyLinkState>("easy_link_unlink", { accountId });
}

/**
 * Événement du moteur à chaque changement d'Easy Link : état d'une liaison,
 * compte lié par un bot, code consommé ou expiré.
 */
export const EASY_LINK_EVENT = "easy-link";

export function listenEasyLink(
  onChange: (state: EasyLinkState) => void,
): Promise<UnlistenFn> {
  return listen<EasyLinkState>(EASY_LINK_EVENT, (event) =>
    onChange(event.payload),
  );
}

// Pont de l'extension ChatonLM pour VS Code (propre à ChatonLM) : point
// d'accès local tenu par le moteur ; la page l'ouvre ou le ferme, montre le
// code d'appairage et les éditeurs appairés. Chaque commande renvoie l'état
// d'après ; le secret d'un éditeur ne sort jamais du moteur.

/** Pont ouvert ou non, son état, les éditeurs appairés, le code en cours. */
export function bridgeState(): Promise<BridgeState> {
  return invoke<BridgeState>("bridge_state");
}

/** Ouvre ou ferme le pont (les éditeurs appairés restent appairés). */
export function bridgeSetEnabled(enabled: boolean): Promise<BridgeState> {
  return invoke<BridgeState>("bridge_set_enabled", { enabled });
}

/**
 * Nouveau code d'appairage (six chiffres, dix minutes), qui remplace le
 * précédent ; rejette (message du moteur, déjà traduit) si le pont est fermé.
 */
export function bridgePair(): Promise<BridgeState> {
  return invoke<BridgeState>("bridge_pair");
}

/** Abandonne le code d'appairage en cours. */
export function bridgeCancelPairing(): Promise<BridgeState> {
  return invoke<BridgeState>("bridge_cancel_pairing");
}

/** Oublie un éditeur appairé et ferme ses connexions. */
export function bridgeUnlink(clientId: string): Promise<BridgeState> {
  return invoke<BridgeState>("bridge_unlink", { clientId });
}

/**
 * Événement du moteur à chaque changement du pont : éditeur appairé,
 * connecté ou déconnecté, code consommé ou expiré, pont ouvert ou en échec.
 */
export const BRIDGE_EVENT = "bridge";

export function listenBridge(
  onChange: (state: BridgeState) => void,
): Promise<UnlistenFn> {
  return listen<BridgeState>(BRIDGE_EVENT, (event) => onChange(event.payload));
}

/**
 * Événement du moteur : l'extension VS Code demande un modèle
 * d'autocomplétion (`models.offerPull`) ; la page propose de le télécharger.
 */
export const OFFER_PULL_EVENT = "vscode-offer-pull";

export function listenOfferPull(
  onOffer: (offer: OfferPull) => void,
): Promise<UnlistenFn> {
  return listen<OfferPull>(OFFER_PULL_EVENT, (event) => onOffer(event.payload));
}

/** Quitte l'app (Ctrl+Q, menu de la zone de notification). */
export function quitApp(): Promise<void> {
  return invoke<void>("quit_app");
}

/**
 * Événement du moteur qui demande d'afficher une page (menu de la zone de
 * notification : « Dictation settings… ») ; charge utile : chemin de l'app
 * avec ses paramètres, « /settings?section=dictation ».
 */
export const NAVIGATE_EVENT = "navigate";

export function listenNavigate(
  onNavigate: (path: string) => void,
): Promise<UnlistenFn> {
  return listen<string>(NAVIGATE_EVENT, (event) => onNavigate(event.payload));
}

/** Erreur renvoyée par une commande du backend. */
export function isAppError(error: unknown): error is AppError {
  return (
    typeof error === "object" &&
    error !== null &&
    "kind" in error &&
    "message" in error
  );
}

/** Message lisible d'une erreur quelconque. */
export function errorMessage(error: unknown): string {
  if (isAppError(error)) return error.message;
  if (error instanceof Error) return error.message;
  return String(error);
}

/** Format d'un document exporté (src/lib/export). */
export type ExportKind = "md" | "docx" | "pdf";

/**
 * Enregistre un document exporté (src/lib/export) : boîte « Enregistrer
 * sous » native, filtrée sur le format, nom proposé `name` (sans extension,
 * nettoyé par le moteur, qui ajoute l'extension) ; le contenu part en octets
 * bruts. Chemin écrit, ou null si l'utilisateur annule. Aussi le texte
 * d'une transcription (`.txt`, `.md`, `.srt` de `transcriptionExport`).
 */
export function saveExport(
  data: Uint8Array,
  kind: ExportKind | TranscriptionExportFormat,
  name: string,
): Promise<string | null> {
  return invoke<string | null>("save_document", data, {
    headers: {
      "x-filename": encodeURIComponent(name),
      "x-kind": kind,
    },
  });
}

/**
 * « Synthétiser » la transcription `id` : document de lecture en Markdown
 * écrit par `model` (absent : « Auto », le plus grand modèle prêt, sinon
 * celui du chat). Refusée (AppError) si une synthèse tourne déjà, si la
 * transcription est en cours ou n'a pas de texte, ou si aucun modèle n'est
 * disponible ; la suite arrive par `listenTranscriptionSynthesis`.
 */
export function transcriptionSynthesize(
  id: string,
  model?: string,
): Promise<void> {
  return invoke<void>("transcription_synthesize", { id, model: model ?? null });
}

/** Annule la synthèse de la transcription `id` (sans effet sinon). */
export function transcriptionSynthesisCancel(id: string): Promise<void> {
  return invoke<void>("transcription_synthesis_cancel", { id });
}

/**
 * Synthèse en cours, ou la dernière depuis le lancement (document entier) ;
 * pour une page rechargée.
 */
export function transcriptionSynthesisStatus(): Promise<SynthesisStatus | null> {
  return invoke<SynthesisStatus | null>("transcription_synthesis_status");
}

/**
 * Événement de la synthèse : étape et document entier tel qu'il est (il
 * grandit pendant l'écriture ; vide pendant les notes d'une transcription
 * longue). Une fois `done`, il est aussi rendu par `transcriptionGet`.
 * `null` : plus de synthèse à montrer (« Erase my data »).
 */
export const TRANSCRIPTION_SYNTHESIS_EVENT = "transcription-synthesis";

export function listenTranscriptionSynthesis(
  onChange: (status: SynthesisStatus | null) => void,
): Promise<UnlistenFn> {
  return listen<SynthesisStatus | null>(
    TRANSCRIPTION_SYNTHESIS_EVENT,
    (event) => onChange(event.payload),
  );
}
