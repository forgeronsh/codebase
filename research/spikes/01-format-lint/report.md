# Spike 01 : formateurs et linters interchangeables

> Rapport rendu en texte par l'agent du spike (l'écriture du fichier lui a été refusée) et versé ici par l'orchestrateur, sans modification de fond.

## 1. Question posée
Peut-on rendre interchangeables des formateurs (Prettier, Biome, oxfmt, rustfmt) et des linters (ESLint, Biome lint, Oxlint, clippy) derrière une intention unique (`format` / `lint`, modes check et fix), avec un résultat normalisé et une configuration écrite une seule fois ?

## 2. Ce qui a été fait
Machine : 4 cœurs Xeon 2,3 GHz, partagée avec les autres spikes (charge moyenne de 7 à 29 pendant les measures). Bun 1.4.4, Node 22.23.5, Rust stable 1.97 (rustfmt 1.9.0-stable, clippy 0.1.97, 2026-07-07).

Versions épinglées exactement (`tools/package.json`, `npm i --save-exact`) : Prettier 3.10.2, @biomejs/biome 2.6.10, oxfmt 0.82.0, oxlint 1.97.0, eslint 10.16.0, @eslint/js 10.0.1, typescript-eslint 8.75.0, typescript 5.9.3. oxfmt s'installe sans difficulté.

- Fixtures : `fixtures/ts` (sample.ts, legacy.js : mauvais format, 2 imports inutilisés, variable inutilisée, `==`, `x == null`, `debugger`), `fixtures/rust` (format, variable inutilisée, `flag == true`, `&Vec`), et trois bancs : ts-suppress, ts-portability, ts-unicode.
- `codebase.toml` : config centrale (`line_width=100`, `quote="double"`, `semicolons=true`, indentation 2, virgules finales, 4 règles, motif `^_`). `adapter/gen-config.ts` la traduit en `.prettierrc.json`, `.oxfmtrc.json`, `biome.json`, `eslint.config.mjs`, `.oxlintrc.json`, `rustfmt.toml` et drapeaux clippy (dans `generated/`).
- `adapter/run.ts` : `bun adapter/run.ts <motor> <check|fix> <project> [--format=internal|sarif] [--fixes]`, 8 motors. Sortie interne `{tool, rule, severity, file, range, message, fix?}` plus `central`, convertisseur SARIF 2.1.0 dans `adapter/sarif.ts`, table d'identifiants dans `adapter/rules.ts`. `fix` appelle la commande native de correction puis relance le check ; `--fixes` ajoute pour les formateurs un `fix` fichier entier obtenu via stdin.
- `adapter/compare-sarif.ts` compare le SARIF natif au SARIF converti. `adapter/bench.ts` measure natif contre adaptateur.

## 3. Matrice de capacités
| Adaptateur | check | fix | sortie machine native | SARIF natif | plage | id de règle | `fix` lisible en sortie | config par chemin |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Prettier | oui (`--list-different`) | oui | non (chemins) | non | non | non | non (via stdin) | oui |
| oxfmt | oui (`--list-different`) | oui | non (chemins) | non | non | non | non (via stdin) | oui |
| Biome format | oui | oui | particle (json expérimental, pas de diff, pos 0:0) | oui | non | `format` | non | oui (dossier) |
| rustfmt | oui | oui | non (diff texte) | non | particle (ligne du bloc) | non | non (via stdin) | oui |
| ESLint | oui | oui (correctifs sûrs seulement) | oui (json) | non (`-f sarif` échoue en 10.16.0) | oui | oui | oui (fix et suggestions, offsets) | oui |
| Biome lint | oui | oui (`--write`, `--unsafe`) | oui (json expérimental) | oui | oui | oui | non (`advices` vide) | oui |
| Oxlint | oui | oui (`--fix`, `--fix-suggestions`, `--fix-dangerously`) | oui | oui | début + longueur en octets | oui | non | oui |
| clippy | oui | oui (`--fix`) | oui (JSON lignes cargo) | non | oui | oui | oui | non (drapeaux `-D` après `--`) |

SARIF natif : Biome (lint et format) et Oxlint seulement. Round-trip Biome lint et Oxlint : 8 résultats natifs = 8 converts (`samples/sarif-compare.txt`). Le SARIF natif de Biome met des chemins absolus ; aucun des deux n'émet de `fixes`.

Traduction de config : exacte pour `line_width`, indentation, `quote`, `semicolons`, `trailing_commas` (Prettier, oxfmt, Biome) ; rustfmt n'a ni `quote` ni `semicolons` (indentation Rust fixée à 4). Règles `no-unused-vars`, `eqeqeq`, `no-debugger` : exactes pour ESLint, Oxlint, Biome (avec `ignoreNull:false` et une règle Biome de plus) ; clippy : `unused_variables` exact, `dbg_macro` approximatif, pas d'équivalent d'`eqeqeq`. Motif `^_` : exact ESLint et Oxlint, Biome ignore `_` en dur (autre motif non traduisible).

## 4. Ce qui se normalise bien / ce qui perd de l'information
Bien : fichier, règle, sévérité, message, début de plage pour les outils à sortie structurée ; formatage identique à l'octet sure les 3 formateurs (`samples/formatted/`) ; les 3 linters TS trouvent les 8 mêmes défauts une fois la config alignée (Biome en trouvait 7 avant l'alignment de `ignoreNull`) ; clippy trouve ses 3.

Perd : formateurs sans plage ni règle (plage « fichier entier » fabriquée) ; sévérité de format (Biome `error`, Prettier sans : imposée à `warning`) ; `fix` lisible seulement chez ESLint et clippy ; frontière sûr/suggestion/dangereux différente selon l'outil ; trois unités de colonne ; position différente (ESLint désigne la dernière affectation d'une variable inutilisée, Biome et Oxlint la déclaration) ; messages tous différents (seul l'id central rapproche) ; commentaries de suppression non portables. Non évalué : règles type-aware, plugins, languages hors TS/JS/Rust.

## 5. Surprises et pièges
1. Commentaries de suppression : ESLint ne lit que `eslint-disable` ; Biome que `biome-ignore` (ignore `eslint-disable`, vérifié) ; Oxlint lit `oxlint-disable` et `eslint-disable`, pas `biome-ignore`. Formateurs : `prettier-ignore` lu par Prettier et oxfmt, pas par Biome (`biome-ignore format: raison`). Changer de motor casse les suppressions, sauf d'ESLint vers Oxlint. Principal obstacle.
2. Colonnes (`é😀` avant le défaut) : ESLint 25 (UTF-16), Biome 24 (points de code), Oxlint 28 (octets). Normalisé en points de code.
3. Options par défaut divergentes : `x == null` ignoré par Biome (`ignoreNull=true`) ; `_ignored` signalé par ESLint seulement ; paramètres inutilisés = règle Biome distinctive. Une règle centrale doit porter ses options.
4. Le schéma de config bouge dans une même majeure : Biome 2.6.10 déprécie `linter.rules.recommended` au profit de `preset`.
5. ESLint résout les plugins depuis l'emplacement de la config (config générée dans `generated/` : `typescript-eslint` introuvable) ; pas de SARIF natif en 10.16.0.
6. Correctifs : `--fix` ESLint, `--write` Biome, `--fix` Oxlint n'appliquent rien sure la fixture (tout est suggestion/dangereux). Biome `--write --unsafe` supprime imports et `debugger`, renomme en `_unusedValue`, change `==`. Oxlint tous niveaux a supprimé `readFileSync` mais laissé `path` (second passage). ESLint ne peut pas appliquer ses suggestions en CLI. clippy `--fix` a appliqué `bool_comparison` et renommé en `_unused`. Le « fix » doit exposer niveaux de sûreté et passes.
7. Pas de sortie machine pour Prettier, oxfmt, rustfmt (diff texte ; cargo fmt refuse `--check` avec `--message-format json`). Biome format JSON/SARIF sans diff, position 0:0.
8. Reporters JSON de Biome annoncés expérimentaux.
9. clippy dépend de la chaîne : 0.1.97 ici, 0.1.93 dans les fixtures du dépôt ; cargo rejoue les diagnostics du cache (distinguer froid et chaud).
10. Oxlint : `eqeqeq` est en catégorie `pedantic`, les deux autres en `correctness` ; la config coupe `correctness` et active règle par règle.
11. Codes de sortie : 1 quand il y a des diagnostics ; ESLint 2 sure plantage de config (stdout vide). Vérifier que la sortie est du JSON attendu.
12. Machine chargée : charge 25 à 29 au premier banc (conservé dans `samples/bench-load-eleve.*`), 7,5 au second. Chiffres = ordres de grandeur.

Measures. Méthode : `adapter/bench.ts`, 1 tour de chauffe puis 7 exécutions (5 gros corpus, 3 clippy), natif direct contre adaptateur Bun, `spawnSync`, médiane en ms ; hyperfine absent. Démarrage Bun seul 8 ms, Node seul 44 ms. Corpus : small = fixture (2 fichiers) ; x200 = 400 fichiers ; pkg = `lib/` d'eslint 10.16.0 lu depuis node_modules (390 fichiers JS, 100 027 lignes) ; rsmall = 1 fichier Rust, rx200 = 201 modules.

| Motor | small natif/adaptateur | x200 | pkg |
| --- | --- | --- | --- |
| Prettier | 213 / 254 | 2061 / 2163 | 6144 / 6208 |
| Biome format | 97 / 148 | 176 / 251 | 765 / 861 |
| oxfmt | 126 / 185 | 171 / 202 | 229 / 339 |
| ESLint | 584 / 690 | 1536 / 1610 | 5166 / 5384 |
| Biome lint | 67 / 103 | 123 / 146 | 134 / 162 |
| Oxlint | 53 / 84 | 71 / 136 | 87 / 123 |
| rustfmt (rsmall / rx200) | 195 / 231 | 209 / 259 | - |
| clippy cache chaud (rsmall / rx200) | 138 / 147 | 375 / 427 | - |

Surcoût de l'adaptateur : médiane 9 à 218 ms, le plus souvent 30 à 100 ms, surtout fixe. Une sonde `--version` coûtait 70 à 110 ms par appel ; elle est maintenance mise en cache (`generated/.versions.json`, à invalider quand l'outil change). Pour un petit project le surcoût dépasse le temps d'Oxlint (53 contre 84 ms) ; sure gros corpus il disparaît dans le bruit. Surcoût d'un adaptateur Rust ou purement déclaratif : non mesuré. clippy à froid (touch de lib.rs, target déjà construct) : 208 à 248 ms (1 fichier), 335 à 456 ms (rx200), measure manuelle à charge ~7 ; rejeu de cache 76 à 84 ms. Rapports de vitesse indicatifs seulement (machine chargée, un corpus JS, règles non équivalentes).

## 6. Effort estimé (jugement, non mesuré, avec `codebase-diagnostic` existent)
Adaptateur de lint à sortie JSON/SARIF : une demi-journée à une journée par motor (l'essentiel est dans les options de règles et la table d'ids). Adaptateur de format sans sortie machine : une demi-journée, résultat pauvre. Rendu de la config : une demi-journée par motor pour le format ; une journée ou plus pour les règles (table versionnée). Niveaux de sûreté des correctifs : une journée de conception. Certification par version d'outil : à chaque montée de version. Le spike a écrit les 8 motors en environ 250 lignes TypeScript, plus 60 de génération de config et 40 de SARIF.

## 7. Existent dans /home/user/codebase (lecture seule)
- `crates/codebase-diagnostic` couvre déjà l'essentiel : parseurs `sarif`, `json-path`, `cargo-json`, `unified-diff`, `regex-lines` ; type `Diagnostic` (`codebase-diagnostic/1`) avec `normalized_rule` (équivalent du champ `central`) et `edits` ; conversion d'unité de colonne (`ColumnUnit` scalar/utf16/utf8). Fixtures et résultats dorés pour Prettier 3.10.2, oxfmt 0.82.0, rustfmt 1.8.0, Biome 2.6.10, ESLint 10.16.0, Oxlint 1.96.0 (JSON et SARIF), clippy 0.1.93 ; mappings JSON d'ESLint, Biome, Oxlint dans `tests/parsers_text.rs`. Réutilisable tel quel, à rejouer avec Oxlint 1.97.0, clippy 0.1.97, rustfmt 1.9.0.
- Réserves constatées (non testées dans le crate) : le mapping Oxlint ne déclare pas d'unité de colonne alors qu'Oxlint compte en octets ; le mapping Biome lit `advices[*].text` pour le correctif, vide dans la sortie observée.
- `layers/ts/engines/` : seulement prettier.toml et oxfmt.toml ; `layers/rust/engines/` : clippy.toml et rustfmt.toml. Aucun engine pour Biome, ESLint, Oxlint ; le format de données est directement utilisable.
- `crates/codebase-contract/src/render.rs` rend `format` vers `rustfmt-toml`, `oxfmt-json`, `prettier-json` (vocabulaire `line_width`, `indent.style`, `indent.width`, `quotes`, `line_endings`). Absents : `semicolons`, `trailing_commas`, tout rendu des règles de lint, tout renderer Biome. Cohérent avec ce spike : le formatage se traduit bien, les règles non.
- Seul ajout nécessaire du spike par rapport à l'existent : conversion des offsets des correctifs ESLint en ligne/colonne, et la table de règles (`adapter/rules.ts`, `rule-map.md`).

## 8. Verdict
Réaliste sous conditions : le formatage est interchangeable en pratique et les diagnostics se normalisent bien en SARIF et en format interne, mais l'interchangeabilité des règles demande une table de correspondence versionnée avec options, et cell des commentaries de suppression et des correctifs automatiques n'est pas acquise : il faut déclarer ces pertes dans les capacités de chaque adaptateur plutôt que les cacher.
