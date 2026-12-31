// Textes du moteur pour « ce modèle ne sert qu'à la conversation » (modèle
// servi par le pack Colibrì, demandé pour autre chose : `LlmError::
// ConversationOnly`, `llm.conversationOnly`), tels que chaque page les
// reçoit, lus dans le catalogue anglais du moteur (les essais suivent un
// changement de texte). Chaque page montre ce texte tel quel, sans le
// comparer : un essai par page le prouve.

import backend from "@/locales/en/backend.json";

/** Phrase du moteur. */
export const CONVERSATION_ONLY: string = backend.llm.conversationOnly;

const within = (sentence: string) =>
  sentence.replace("{detail}", CONVERSATION_ONLY);

/** Correction (`proofread.failed`, code `failed`). */
export const PROOFREAD_CONVERSATION_ONLY = within(backend.proofread.failed);

/** Étude (`study.failed`, code `failed`). */
export const STUDY_CONVERSATION_ONLY = within(backend.study.failed);

/** Synthèse d'une transcription (`synthesis.failed`, code `failed`). */
export const SYNTHESIS_CONVERSATION_ONLY = within(backend.synthesis.failed);

/** Image jointe à un modèle servi par Colibrì (`llm.inference`). */
export const IMAGE_UNSUPPORTED: string = backend.llm.inference.imageUnsupported;
