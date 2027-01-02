-- Micro de la dictée et du mode vocal : identifiant donné par le système
-- (PipeWire ou PulseAudio, WASAPI) ; vide = entrée par défaut du système. Son
-- nom est gardé pour le montrer quand il n'est plus branché.
ALTER TABLE dictation_settings ADD COLUMN microphone TEXT NOT NULL DEFAULT '';
ALTER TABLE dictation_settings ADD COLUMN microphone_name TEXT NOT NULL DEFAULT '';
