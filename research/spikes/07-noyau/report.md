# Spike 07 : le noyau (intention, adaptateur en données, exécution, résultat normalisé, hooks, rendu)

Date : 2026-12-10. Machine : 4 cœurs, Linux 6.18.44, **chargée par d'autres sessions (load average 20 à 25 pendant les measures)** : les temps ci-dessous sont indicatifs.

## 1. Question posée

Le noyau (intention, adaptateur décrit en données, exécution, résultat normalisé, hooks, rendu terminal et JSON pour agents) est-il simple à construire, et tient-il en combien de code ?

## 2. Ce qui a été fait

Un crate binaire `cb` (`cb/`, édition 2024, `unsafe` interdit, mêmes lints clippy que `/home/user/codebase` : pas de `unwrap`, `expect`, `panic`, indexation, `let _ =`, `#[allow]`, `match` à joker). `cargo clippy -- -D warnings` est propre sure le code ; 6 tests d'intégration passent (`cb/tests/e2e.rs`, faux outils en shell, sans npm ni réseau). Les tests eux-mêmes utilisent `expect` et l'indexation JSON, donc ne passent pas ces lints (non appliqués aux tests dans ce prototype).

Dépendances (versions exactes ; licences MIT/Apache-2.0 non revérifiées une à une, aucune GPL/AGPL/LGPL attendue) :
- `serde =1.0.230` (+ derive) : config, adaptateurs, charges utiles de hooks.
- `serde_json =1.0.157` : le résultat, les hooks, la lecture JSON/SARIF des outils.
- `toml =1.2.2` : `config.toml` et adaptateurs.
- 19 crates au total dans l'arbre (`cargo tree`, `cb` compris). Pas de clap (arguments lus à la main, ~35 lignes), pas de regex, pas de crate de couleur (ANSI écrit à la main, TTY par `std::io::IsTerminal`).

Outils de la fixture, installés par npm à version exacte (`fixture/package.json`, `package-lock.json`) : oxlint 1.97.0, eslint 10.16.0, prettier 3.10.2, @biomejs/biome 2.6.10, @microsoft/eslint-formatter-sarif 3.1.0.

Pièces :
- `.codebase/config.toml` : `[core]` (délais), puis une table par intention (`[format] provider = "prettier"`, `[lint] provider = "oxlint"`) avec les réglages communs `paths`, `fail_on`, `extra_args` (passé tel quel à l'outil, donc non portable). Le noyau ne connaît aucune intention : toute table avec `provider` en est une. Une clé inconnue est refusée.
- Adaptateurs en données : `cb/adapters/{eslint,oxlint,prettier,biome}.toml` embarqués (`include_str!`), plus un adaptateur local `fixture/.codebase/adapters/eslint-sarif.toml` (le local l'emporte sure l'embarqué). Un adaptateur déclare : binaire et dossiers où le chercher (`node_modules/.bin`), commands `check` et `fix` avec `{files}`, extensions, capacités, et `[output]` : format `json`, `lines` ou `sarif`, flux, codes de sortie valides, chemins JSON `a.b[*].c` (avec `^` pour lire sure le parent), table de sévérités, dépouillement du préfixe de règle d'Oxlint.
- Refus : avant toute exécution, `--fix`, `--staged` ou une liste de fichiers explicite sont refusés si la capacité est fausse ; le message cite les providers de la même intention qui savent le faire. Un adaptateur qui déclare `fix = true` sans commande `[fix]` (ou l'inverse) est refusé au chargement.
- Résultat normalisé `cb-result/1` : `{tool, rule, severity, file, line, col, message, fix, fix_command}` par constant, plus `summary`, `ok`, `exit_code`, `commands` (pour reproduire), `hooks`. Sorties : `--json` (le résultat tel quel), `--sarif` (SARIF 2.1.0, **validé contre le schéma OASIS** `https://www.schemastore.org/sarif-2.1.0.json` avec ajv 8.17.1, sure la sortie oxlint et sure la sortie eslint qui contient un correctif), et humaine.
- Hooks : `.codebase/hooks/<intention>.<before|after>`, n'importe quel exécutable. `before` reçoit `{intention, provider, mode, files}` et peut renvoyer `{"files": [...]}`. `after` reçoit le résultat et peut le réécrire ; `summary`, `ok` et `exit_code` sont **recalculés** par le noyau depuis les constants, donc un hook ne peut pas les désynchroniser. Sortie non nulle = blocage ; délai dépassé, JSON invalid ou fichier non exécutable = erreur de hook ; tout cela en code 5.
- Codes de sortie : 0 ok, 1 constants au-dessus de `fail_on`, 2 usage ou config, 3 option non supportée par le provider, 4 outil absent, en échec, sortie illisible ou délai, 5 hook. Avec `--json` ou `--sarif`, une erreur est aussi écrite sure stdout (`cb-error/1` : `kind`, `exit_code`, `message`, `hints`).

Commands : `cargo build`, `cargo test`, `cargo clippy -- -D warnings` pendant le développement ; un seul `cargo build --release` à la fin ; `./demo.sh` (toutes les démonstrations sure une copie de la fixture, sorties dans `outputs/`) ; `./bench.sh 40`. Ensuite `cargo clean` et suppression de `fixture/node_modules` (`npm ci` dans `fixture/` pour rejouer).

Changement de provider (`outputs/12-provider-swap.txt`) : seule la ligne `provider = ...` de `config.toml` change ; la commande reste `cb lint --json` ou `cb format --json`.
- lint : oxlint, eslint et eslint-sarif donnent les mêmes `{rule, severity, file, line, col}` (comparés avec `cmp` après projection) ; seuls `message` et `fix` diffèrent.
- format : prettier et biome donnent les mêmes `{rule, severity, file, line, col, message}`.
- Les quatre résultats ont les mêmes clés de premier niveau et de constant (`fix` et `fix_command` toujours présents, `null` si absents).

## 3. Matrice de capacités (déclarées par les adaptateurs)

| Capacité | oxlint | eslint | prettier | biome |
|---|---|---|---|---|
| `fix` (`--fix`) | oui | oui | oui | oui |
| `staged` (liste de fichiers calculée par le noyau) | oui | oui | oui | oui |
| `files` (liste explicite de fichiers) | oui | oui | oui | oui |
| `position` (ligne et colonne) | oui | oui | non | non (0:0 pour le format) |
| `rule_id` | oui | oui | non | particle (la seule valeur est `format`) |
| `fix_in_output` (le résultat porte l'édition) | non | oui (1 constant sure 5 dans la fixture) | non | non |
| `fix_all` (tout constant est corrigé par `--fix`) | non | non | oui | oui |
| SARIF natif | oui (`--format sarif`, vu dans `--help`, non utilisé par l'adaptateur) | particle (formateur tiers, utilisé par l'adaptateur local `eslint-sarif`) | non | non |

Notes :
- `staged` est une capacité du noyau, déclarée vraie pour les quatre : le noyau lit `git diff --cached`, filtre par les extensions de l'adaptateur et passe la liste. Les options `--staged` natives des outils ne sont pas testées (non vérifié).
- Cinquième adaptateur, local : `eslint-sarif` (lit du SARIF, déclare `fix = false`). Il sert de cas de refus : `cb lint --provider eslint-sarif --fix` sort en code 3.
- Seules `fix`, `staged` et `files` sont contrôlées par le noyau ; `fix_all` décide si un constant reçoit un `fix_command` ; les autres sont informatives.

## 4. Ce qui se normalise bien, ce qui perd de l'information

Se normalise bien : fichier (relatif à la racine, séparateurs `/`, chemins absolus d'ESLint et URI `file://` ramenés), ligne et colonne (1-based, 0 = absent), sévérité (nombres d'ESLint, mots d'Oxlint, niveaux SARIF vers `error|warning|info`), identifiant de règle (`eslint(no-var)` d'Oxlint devient `no-var`, les autres plugins `plugin/règle`), message, et l'édition de correctif d'ESLint (offsets de caractères), qui ressort aussi en SARIF `fixes`.

Perd de l'information :
- **Formateurs** : prettier `--check` ne donne que des noms de fichiers (stderr, lignes `[warn] chemin`) ; biome JSON donne `line 0, column 0` et « Formatter would have printed the following content: » sans le diff. Le résultat est « fichier non formaté », sans ligne ni édition. `codebase-diagnostic/src/unified_diff.rs` (diff unifié vers un diagnostic par hunk, avec éditions) viserait ce manque ; non essayé ici.
- **Oxlint** : son JSON ne porte aucune proposition de correctif ; `fix` est `null` et `fixable` vaut 0, alors que `--fix` en corrige peut-être. Le noyau ne peut pas le savoir.
- **Mode `--fix`** : le noyau lance la commande de correction puis cell de contrôle ; le résultat décrit ce qui reste. On ne sait pas combien de constants ont été corrigés, et la durée double (eslint : 684 ms en `--fix` contre ~380 ms en contrôle, une measure unique sous charge).
- **Fin de plage, texte d'aide** (`help` et `url` d'Oxlint) : non repris, `Finding` n'a ni fin de plage ni détail.
- **Règles** : changer de provider ne traduit pas les règles. `.oxlintrc.json` et `eslint.config.js` sont deux fichiers distincts, alignés à la main dans la fixture ; les messages diffèrent (`Identifier 'fs' is imported but never used.` contre `'fs' is defined but never used.`). La forme du résultat est stable, pas son contenu.

Examples de sorties (tous dans `outputs/`) :

Humaine (`01-lint-human.txt` ; couleurs sure TTY ou avec `--color=always`, voir `02-lint-human-color.txt` ; `NO_COLOR` respecté) :
```
src/app.js
  1:8   warning  Identifier 'fs' is imported but never used.  no-unused-vars
  3:7   warning  Variable 'unused' is declared but never used. ...  no-unused-vars
  6:3   error    Unexpected var, use let or const instead.  no-var
  7:12  error    Expected === and instead saw ==  eqeqeq
  10:3  error    `debugger` statement is not allowed  no-debugger

✖ 5 problems (3 errors, 2 warnings) in 1 file  oxlint · check · 116 ms
  fix: cb lint --fix
```
(message de `3:7` abrégé ici ; complete dans le fichier.)

Format (`05-format-human.txt`) :
```
src/app.js
  -  error    File is not formatted  format

✖ 2 problems (2 errors, 0 warnings) in 2 files  prettier · check · 465 ms
  fix: cb format --fix  (2 fixable)
```
(un seul des deux fichiers est montré ici.)

JSON pour agent (`03-lint.json` complete ; `10-lint-eslint.json` pour un constant avec correctif) :
```json
{"tool":"eslint","rule":"no-var","severity":"error","file":"src/app.js","line":6,"col":3,
 "message":"Unexpected var, use let or const instead.",
 "fix":{"start":78,"end":108,"text":"let message = \"Hello, \" + name"},
 "fix_command":"cb lint --fix src/app.js"}
```
Champs de tête : `schema, intention, provider, mode, ok, exit_code, summary{errors,warnings,infos,files,fixable}, findings, fix_command, duration_ms, hooks, commands`. Pour un formateur : `"line":null,"col":null,"fix":null,"fix_command":"cb format --fix src/app.js"` (`--provider X` est répété dans la commande seulement si l'option a été passée).

Erreur pour agent (`21-refuse-fix.json`, code de sortie 3) :
```json
{"schema":"cb-error/1","error":{"kind":"capability_unsupported","exit_code":3,
 "message":"lint: provider `eslint-sarif` does not support --fix (capability `fix` is false)",
 "hints":["providers of `lint` that do: eslint, oxlint",
          "set `provider` in the [lint] table of .codebase/config.toml, or pass --provider <name>"]}}
```
La même erreur en texte (`20-refuse-fix.txt`) va sure stderr avec les indications préfixées par `->`.

SARIF (`04-lint.sarif`) : un `run` par provider, `tool.driver.name` = provider, `results[]` avec `ruleId`, `level`, `message.text`, `locations[0].physicalLocation` (uri relative, `region.startLine` et `startColumn` si connus), et `fixes[0].artifactChanges[0].replacements[0]` (`deletedRegion.charOffset` et `charLength`, `insertedContent.text`) quand l'outil a donné une édition.

Hooks (`30` à `34`) : le hook `lint.after` de la fixture (bash + jq) rabaisse `eqeqeq` en warning (sans hook : 3 erreurs et 2 warnings, `31-no-hook.txt` ; avec : 2 erreurs et 3 warnings, `30-hook-after-rewrites.txt`). `format.before` bloque les fichiers « generated » : `cb: hook format.before: blocked the run (exit 1): generated files are never formatted by hand...`, code 5. Délai : `hook lint.after: timed out after 3000 ms`. JSON invalid et fichier non exécutable : code 5, avec `chmod +x <chemin>` en indication.

## 5. Surprises et pièges

- **`serde =1.0.229`, épinglé par `/home/user/codebase/Cargo.toml`, est yanked sure crates.io** à la date du jour : un nouveau project qui l'exige échoue (`version 1.0.229 is yanked`). J'ai pris 1.0.230. Un `Cargo.lock` existent le tolère ; je n'ai pas essayé de régénérer le lock de l'ancien dépôt (non vérifié).
- **Biome** : le reporter JSON est annoncé expérimental (« may change in patch releases », message vu à l'exécution). Avec `2>&1`, un message humain d'erreur apparaît après le JSON ; stdout seul est du JSON valid (c'est ce que parse `cb`). Sortie non nulle quand il y a des constants : `ok_codes = [0, 1]` ; tout autre code est une panne d'outil, pas un constant.
- **Prettier** : le contrat est du texte (`[warn] chemin` sure stderr), fragile si le libellé change (non vérifié hors 3.10.2). Une erreur de syntax sort en code 2, séparé des constants par `ok_codes`.
- **ESLint** : chemins absolus, sévérité numérique, correctif en offsets. L'unité exacte (UTF-16 ou points de code) n'est pas vérifiée ; à tester sure un fichier non ASCII avant d'appliquer des éditions. `codebase-diagnostic/src/columns.rs` (convertisseur d'unités) vise ce sujet.
- **Oxlint** : `code` vaut `eslint(no-unused-vars)` ; sans `rule_unwrap` les règles ne se comparent pas entre providers.
- **Délai de hook et petits-enfants** : un hook bash qui lance `sleep 30` laisse le tube ouvert après le `kill` du shell ; joindre les threads de lecture bloquerait 30 s. Au délai, `cb` abandonne donc les lectures et rend la main (testé : `cb` sort après 3,07 s pour un délai de 3 s). Le processus petit-enfant survit : pas de kill du groupe de processus (il faut `rustix` ou `unsafe`). Même limit pour les outils.
- Un hook qui ne lit pas son stdin ferme le tube : l'écriture est faite dans un thread dont l'erreur est ignorée.
- Racine : `cb` remonte jusqu'au dossier qui contient `.codebase/config.toml`, s'y place, et les chemins passés en argument sont relatifs à cette racine, pas au dossier courant. Un vrai produit devra les réécrire.
- Les erreurs TOML perdent ligne et colonne (seul `e.message()` est repris) : à corriger pour une bonne DX.
- Une option refusée par un adaptateur est détectée avant tout lancement d'outil (aucun effect de bord) ; en revanche `cb adapters` et le message de refus rechargent tous les adaptateurs, ce qui reste négligeable ici (5 fichiers).

Measures (`outputs/bench.txt`, `bench.sh`) : 40 paires alternées « outil direct » puis « `cb` », temps mural en ms, binaire release, copie de la fixture sans hooks (sauf la dernière ligne), **load average ~24 au démarrage**. hyperfine n'est pas installé : boucle bash avec `EPOCHREALTIME`.

| Cas | direct (médiane) | via `cb` (médiane) | delta (médiane des écarts par paire) |
|---|---|---|---|
| lint oxlint | 123,8 | 137,5 | +7,7 |
| lint eslint | 374,7 | 400,2 | +9,2 |
| format prettier | 260,5 | 284,2 | +1,7 |
| format biome | 142,5 | 156,5 | +24,3 |
| lint oxlint + hook `lint.after` (bash + jq) | 117,3 | 143,7 | +17,6 |

`cb` seul, sans lancer d'outil (option refusée : config, balayage des adaptateurs, contrôle de capacité) : médiane 5,9 ms, minimum 2,6 ms (n=40). Le surcoût du noyau est du même ordre que le bruit de la machine (les deltas vont de +2 à +24 ms, les minima des deux colonnes sont proches) : je ne conclus pas plus fin que « quelques ms à une vingtaine de ms ». Le hook ajoute de l'ordre de 10 ms (bash + jq), measure peu fiable.

Taille du code (hors tests, `wc -l` sure `cb/src/*.rs`, formaté par `cargo fmt`) :

| Module | lignes |
|---|---|
| `main.rs` (arguments, orchestration, refus, exécution, `cb adapters`) | 452 |
| `config.rs` (config, schéma d'adaptateur, chargement) | 284 |
| `parse.rs` (JSON par chemins, lignes, SARIF en lecture) | 219 |
| `render.rs` (humain, SARIF en écriture) | 179 |
| `model.rs` (résultat normalisé) | 108 |
| `hooks.rs` | 88 |
| `run.rs` (processus avec délai) | 77 |
| `error.rs` | 62 |
| **Total** | **1 469** (1 308 hors lignes vides et commentaries) |

Plus 145 lignes de TOML pour les 4 adaptateurs embarqués (30 à 42 chacun) et 132 lignes de tests d'intégration. Binaire release : **827 224 octets** (`opt-level = "s"`, LTO, `codegen-units = 1`, `panic = "abort"`, `strip`) ; compilation release à froid : 35 s sure la machine chargée.

## 6. Effort estimé pour un adaptateur de ce type

Estimations, pas des measures :
- Outil qui sort du JSON ou du SARIF avec positions (oxlint, eslint) : un fichier TOML de 30 à 45 lignes, une demi-heure à une heure, surtout à lire la sortie réelle pour trouver les chemins, la table de sévérités et les codes de sortie valides. Aucun code Rust.
- Outil qui ne sort que des noms de fichiers (prettier) : 30 lignes de TOML, rapide, mais résultat pauvre (pas de position). Ligne et correctif demandent un analyseur de diff : du code Rust côté noyau, pas de la donnée.
- Un format hors des trois modèles (chemins JSON, préfixe de ligne, SARIF) : un parseur nommé de plus dans le noyau. Ordre de grandeur d'après les modules équivalents de l'ancien dépôt : `regex_lines.rs` 185 lignes, `json_path.rs` 431, `sarif.rs` 300, `unified_diff.rs` 410 (tests inline éventuels compris, non séparés).
- Un outil qui n'accept pas une liste de fichiers, ou qu'il faut piloter par script : adaptateur appelant un script maison.

Ce qui serait repris de l'ancien dépôt (lu en tête de fichier, non exécuté) :
- `codebase-diagnostic` : un `Diagnostic` plus riche que mon `Finding` (plage avec fin, `Edit` avec chemin et plage, tag de schéma `codebase-diagnostic/1`, colonnes en points de code Unicode), des parseurs déjà écrits (`json_path` est la même idée que mon `[output]` avec `^` pour le parent ; `sarif`, `regex_lines`, `unified_diff`, `cargo_json`) et un convertisseur d'unités de colonne. J'ai refait en ~220 lignes une version réduite de `json_path` + `sarif` + `lines`. Je n'ai pas trouvé d'écriture SARIF dans ce crate (recherche par mot-clé ; `codebase/src/main.rs` mentionne SARIF et n'a pas été lu) : mon `render::sarif` (~60 lignes, validé par schéma) serait alors neuf.
- `codebase-run` : l'ordonnanceur (machine à états, tentatives, délais, Ctrl-C), l'analyseur de commands sans shell, le document JSON d'un run (`codebase-run/1`). Mon `run.rs` (77 lignes) est le strict minimum et ne tue pas le groupe de processus ; il serait remplacé.

## 7. Verdict

**Réaliste** : le noyau complete (config, adaptateurs en données, refus de capacité, résultat normalisé, SARIF 2.1.0 valid au schéma, hooks avec délai et blocage, rendu humain et JSON pour agent) tient en environ 1 300 lignes de Rust avec 3 dépendances directs (binaire de 827 Ko), changer de provider ne change ni la commande ni la forme du résultat sure 2 outils de lint et 2 de format, et le surcoût mesuré est dans le bruit ; la difficulté n'est pas le noyau mais la qualité des données exposées par chaque outil (formateurs sans position ni correctif, règles non traduites entre providers, arrêt des processus petits-enfants).
