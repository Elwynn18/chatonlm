-- Moteur choisi par modèle (onglet Models des réglages, pack Colibrì) :
-- « auto » (la règle de l'app), « llama » (toujours llama.cpp) ou
-- « colibri » (Colibrì dès qu'il sait servir le modèle). La préférence peut
-- exister sans réglage du raisonnement : `think` devient facultatif, ce
-- qu'ALTER TABLE ne sait pas faire, d'où la table refaite.

CREATE TABLE model_prefs_new (
    -- Nom affiché du modèle (sans le suffixe « :latest »).
    model  TEXT PRIMARY KEY,
    -- Dernier réglage du raisonnement, en JSON : true, false ou un niveau
    -- (« "high" »...) ; NULL : aucun réglage mémorisé.
    think  TEXT
           CHECK (think IS NULL
                  OR (json_valid(think) AND json_type(think) IN ('true', 'false', 'text'))),
    engine TEXT NOT NULL DEFAULT 'auto'
           CHECK (engine IN ('auto', 'llama', 'colibri'))
);

INSERT INTO model_prefs_new (model, think)
SELECT model, think FROM model_prefs;

DROP TABLE model_prefs;

ALTER TABLE model_prefs_new RENAME TO model_prefs;
