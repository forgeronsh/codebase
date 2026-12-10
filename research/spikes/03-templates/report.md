# Spike 03 : l'intention « template » via un provider (Copier), 2026-12-10

> Rapport rendu en texte par l'agent du spike (l'écriture du fichier lui a été refusée) et versé ici par l'orchestrateur, sans modification de fond.

## 1. Question posée
L'intention `template` (créer depuis un modèle à questions, puis mettre à jour) peut-elle passer par un provider, avec questions et réponses dans nos fichiers sous `.codebase/` et notre interface, Copier d'abord, notre motor Rust ensuite sans changer les fichiers du dépôt ?

## 2. Ce qui a été fait
- Copier 9.14.0 (`uv tool install copier==9.14.0`), Python 3.13.18. Machine Xeon 2,3 GHz, 4 cœurs, partagée.
- `template/` : questions `project_name` (validator), `licence` (choix), `language` (choix), `with_ci` (bool, exclut `.github/`), plus `security_contact` en v1.1.0 (défaut Jinja). v1.1.0 ajoute `SECURITY.md` et modifie `CONTRIBUTING.md` et `README.md`. Une tâche post-génération.
- `wrapper/cbk_template.py` : `questions`, `new`, `update`, `check-update`, `status`, sortie JSON. Appelle `copier.run_copy` et `copier.run_update`. Réponses lues dans `.codebase/template.toml`.
- Scénarios : conflicts, changement de réponses, fichier supprimé, update no-op, repo sale, réponses manquantes/invalides/inconnues, template non approuvé.
- Ancien motor : un seul build release de `/home/user/codebase` (rustc 1.93.0, 11 min, cible dans le dossier du spike, supprimée), mesuré sure une copie locale de ses layers. L'original n'a pas été touché.

## 3. Matrice de capacités
| Capacité | Copier 9.14.0 | Cookiecutter | Yeoman | Ancien motor Rust |
|---|---|---|---|---|
| Questions typées | oui (vérifié) | oui (non vérifié) | oui (non vérifié) | oui (`layer.toml`) |
| Défauts dynamiques, validators | oui (Jinja, vérifié) | défauts Jinja (non vérifié) ; validation par hook | par code (non vérifié) | oui |
| Questions conditionnelles | oui (`when`, doc 2026-12-10) | non natif (non vérifié) | par code (non vérifié) | `ask=false`, `when` sure fichiers |
| Exclusion de fichiers | oui (`_exclude`, vérifié) | via hook post-génération (doc 2026-12-10) | par code (non vérifié) | oui |
| Tâches post-génération | oui, exige `--trust` (vérifié) | hooks pre/post (doc) | par code | non (migrations en données) |
| Mise à jour 3 voies | oui (vérifié) | non natif ; cruft tiers (non vérifié) | non (page lue muette) | oui, propriété par fichier + hachages |
| Non interactif | oui | `--no-input` (non vérifié) | options CLI (non vérifié) | oui |
| Réponses dans nos fichiers | particle (cache interne) | non (non vérifié) | non | oui |
| Questions extractibles | particle (API interne ou YAML) | JSON simple | non | oui |
| Sortie machine | non (texte, `ValueError`) | non (non vérifié) | non | oui (`--status --json`) |
| Conflicts pour un agent | particle (marqueurs/.rej) | sans object | sans object | oui (`--handoff`, `--continue`, `--abort`) |

## 4. Ce qui se normalise bien, ce qui perd de l'information
- Réponses ailleurs que `.copier-answers.yml` : le nom est configurable (`_answers_file`, `-a`), mais Copier relit ce fichier à l'update. Un sous-dossier échoue avec le template standard : `{{ _copier_conf.answers_file }}.jinja` aplatit le chemin, le fichier est écrit à la racine et l'update échoue (« cannot obtain old template references »). Ça marche seulement si le template code `.codebase/copier-answers.yml.jinja` en dur (non neutre). Solution retenue : notre TOML fait foi, le fichier Copier est un cache. Toutes nos réponses repassent par `data` à chaque update (elles priment). Le wrapper refuse si cache et TOML divergent (`drift`). Changer licence ou language dans notre TOML puis mettre à jour fonctionne (vérifié).
- Extraire les questions : oui, via `copier._template.Template(...).questions_data`, classe interne non publique. Les défauts et `when` restent des expressions Jinja non évaluées. Alternative : lire le YAML soi-même.
- API Python : `run_copy` et `run_update` sont utilisables. Pas de sortie machine : exceptions `ValueError` traduites en `missing-answer`, `invalid-answer`, `untrusted-template`. Résultat reconstruit par hachages avant/après. `data_file` n'est pas supporté par l'API (doc 2026-12-10).
- Conflicts : marqueurs `<<<<<<< before updating` / `=======` / `>>>>>>> after updating`, sans section base, exit 0 même en conflict. En mode `.rej`, le fichier contient la modification locale non appliquée. Le wrapper les parse en JSON (exit 3), reconstruit la base par un rendu de l'ancienne version et écrit `.codebase/update/{state.json,GUIDE.md,conflicts/*.base}`. Un agent peut résoudre en suivant ce guide.
- Bien normalisé : questions, réponses, fichiers changés, conflicts localisés, `check-update` par tags (exit 10/11 ajoutés par nous). Perdu : défauts et `when` non évalués, distinction managed/seeded, erreurs structurées, section base des marqueurs, abort/continue.

## 5. Surprises et pièges
- `_exclude` s'évalue sure le chemin de destination, pas sure la source `.jinja`.
- `_src_path` relatif conservé tel quel. `_commit` est un `git describe`, pas un sha.
- Arbre propre exigé : `.codebase/update/` doit être git-ignoré, sinon il bloque l'update suivant (arrivé pendant l'essai).
- Un fichier supprimé localement n'est jamais recréé à l'update, même modifié côté template.
- Les réponses inconnues de `--data` sont ignorées en silence. Le wrapper les refuse.
- Sans `--trust`, un template avec `_tasks` est refusé (tout ou rien). L'exit code CLI n'a pas été isolé : non vérifié.
- Copier n'enregistre aucun hachage de base : un rendu ancien non reproducible n'est pas détecté.

Chronométrage (ms, 5 passages, machine partagée et chargée, `outputs/bench-result.txt`) :

| Opération | Passages | Médiane |
|---|---|---|
| Copier `copy` | 1264 1113 1108 1085 1068 | 1108 |
| wrapper `new` | 1273 1364 1058 1023 988 | 1058 |
| Copier `update` (2 conflicts) | 2583 2526 2805 2496 2828 | 2583 |
| wrapper `update` (+handoff) | 3724 2997 2431 2832 2383 | 2832 |
| Ancien motor `new` (git local, 23 fichiers) | 139 152 140 168 113 | 140 |
| Ancien motor `update` (1 conflict) | 246 303 309 262 343 | 303 |

Un passage préalable sure machine plus calme donnait copy 0,42-0,55 s et update 1,1-1,6 s ; démarrage Python seul 0,33 s. Les contenus rendus diffèrent (23 fichiers contre 7), donc seul l'ordre de grandeur compte : Copier est 5 à 10 fois plus lent.

Ancien motor (design/04, DEC-0013, DEC-0014, et constaté) : MiniJinja déterministe, propriété par fichier, hachages dans `answers.toml`, lock par commit et arbre, migrations en données, `--status --json`, `--handoff`, `--continue`, `--abort`. Pièges constatés : sans `--to <layer>@…` pour chaque layer, il exige des tags `X.Y.Z` (CBK-0407) ; le dossier `conflicts/` du handoff est resté vide dans l'essai (cause non investiguée).

## 6. Effort estimé
- Adaptateur Copier : prototype = le wrapper (~350 lignes Python, 1 jour). Production : 3 à 5 jours (évaluation des défauts et `when` Jinja, rendu des questions, tests sure de vrais templates, git-ignore de `.codebase/update/`).
- Dépendance Python et API interne à épingler, avec un test de contrat. Alternative : CLI en sous-processus.
- Cookiecutter et Yeoman : adaptateurs de création seule, non évalués au-delà de la doc. Pages lues le 2026-12-10 (copier.readthedocs.io configuring, cookiecutter hooks, yeoman.io authoring) : elles ne couvrent pas prompts, update ni non-interactif, d'où les « non vérifié ».

Esquisse d'interface provider « template » neutre (non implémentée) :

```text
capabilities() -> { questions, render, exclude, tasks, update_3way, migrations, conflict_formats[], machine_output }
questions(source, ref) -> [{ id, type, choices?, default?, when?, validate?, help?, secret? }]  # expressions + drapeau « à évaluer »
plan(source, ref, answers) -> { files[], tasks[], unknown_answers[], missing[] }
render(source, ref, answers, dest, trust) -> { files[], answers_resolved, base_ref }
update(dest, from, to, answers, conflict_style) -> { files[{path,status}], conflicts[{path,kind,hunks[]}], new_answers }
state(dest) -> { pending, conflicts[] }   # abort/continue natifs ou émulés (stash + vérification)
check_update(dest) -> { current, latest, behind, breaking }
```

Restent chez Codebase quel que soit le provider : fichier de réponses, verrou sha/arbre, détection de dérive, hachages des fichiers générés, handoff agent, politique de confiance sure les tâches.

## 7. Verdict
Réaliste sous conditions : Copier se pilote entièrement en non interactif avec nos fichiers comme source de vérité (vérifié : création, update, conflicts en JSON, changement de réponses), à condition de garder son fichier de réponses en cache interne, d'épingler version et API interne, et de porter nous-mêmes sortie machine, abandon/reprise et propriété par fichier, que l'ancien motor fournit déjà, 5 à 10 fois plus vite.
