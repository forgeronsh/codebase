# Inventaire de `/home/user/codebase` (ancien dépôt)

Measures du 2026-12-10, rustc/cargo 1.93.0 (toolchain du dépôt), machine 4 cœurs partagée, `-j2`, cible hors dépôt. Commit de tête de l'ancien dépôt : `8a1fce8` (2026-12-07). Sorties brutes : `out/`.

Méthode des lignes : `wc -l` des `.rs` de `src/` (colonne « source », elle contient les modules `#[cfg(test)]` en ligne, dans 38 fichiers) et de `tests/` (colonne « tests »). Tests : some des lignes `test result` de `cargo test --workspace -j2 --no-fail-fast`, rattachées à leur crate via `cargo test --no-run --message-format=json` (`out/bin2pkg.json`, `out/test-by-crate.json`). Durée = some des durées affichées par les binaires de test (pas le temps mural). Clippy : `cargo clippy -p <crate> -j2 -- -D warnings`.

## Tableau par crate

| Crate | Source | Tests (lignes) | Compile | Tests passés / échoués / ignorés | Durée tests | Clippy | Verdict de reprise |
|---|---:|---:|---|---|---:|---|---|
| codebase-diagnostic | 2 224 | 1 399 | oui | 65 / 0 / 0 | 0,03 s | 0 avert. | Reprendre tel quel (découpler `Severity` et `Finding`) |
| codebase-junit | 284 | 365 | oui | 10 / 0 / 0 | 0,01 s | 0 | Reprendre tel quel |
| codebase-github | 757 | 1 039 | oui | 27 / 0 / 0 | 0,22 s | 0 | Reprendre tel quel (optionnel : annotations CI) |
| codebase-broker | 1 355 | 1 812 | oui | 38 / **1** / 0 | 5,5 s | 0 | Reprendre tel quel, après correction d'un test instable |
| codebase-cache | 4 248 | 3 986 | oui | 107 / 0 / 0 | 7,3 s | 0 | Reprendre tel quel (provider cache) |
| codebase-remote | 1 018 | 925 | oui | 18 / 0 / 1 | 2,0 s | 0 | Reprendre tel quel (client REAPI ; lourd en dépendances) |
| codebase-observe | 1 243 | 599 | oui | 17 / 0 / 0 | 1,1 s | 0 | Reprendre tel quel (déplacer `glob_matches`) |
| codebase-run | 3 339 | 4 241 | oui | 92 / 0 / 0 | 0,2 s | 0 | Reprendre tel quel (ordonnanceur) |
| codebase-vcs | 1 791 | 1 209 | oui | 40 / 0 / 0 | 0,5 s | 0 | Reprendre tel quel (déplacer le trait `FileSource`) |
| codebase-plan | 4 732 | 3 772 | oui | 74 / 0 / 0 | 16,7 s | 0 | Reprendre en adaptant (CEL `when`, vocabulaire contrat) |
| codebase-fetch | 3 372 | 4 745 | oui | 80 / 0 / 2 | 28,9 s | 0 | Reprendre en adaptant (types de manifeste d'outil) |
| codebase-store | 3 410 | 2 092 | oui | 64 / 0 / 0 | 8,2 s | 0 | Reprendre en adaptant |
| codebase-tools | 3 167 | 1 860 | oui | 70 / 0 / 0 | 0,07 s | 0 | Reprendre en adaptant (manifests d'outil, `codebase.lock`) |
| codebase-template | 4 864 | 2 157 | oui | 87 / 0 / 0 | 0,3 s | 0 | Reprendre en adaptant (« layers » à renommer) |
| codebase-update | 4 399 | 4 601 | oui | 171 / 0 / 1 | 0,7 s | 0 | Reprendre en adaptant (idem) |
| codebase-ecosystems | 1 363 | 980 | oui | 28 / 0 / 4 | 0,02 s | 0 | Reprendre en adaptant (lectures npm et Cargo) |
| codebase-model | 1 009 | 0 (3 tests en ligne) | oui | 3 / 0 / 0 | 0 s | 0 | Reprendre en adaptant lourdement (project → facette) |
| codebase-report | 1 921 | 2 115 | oui | 63 / 0 / 0 | 3,4 s | 0 | Reprendre en adaptant (`Finding` → `Diagnostic`) |
| codebase-status | 610 | 464 | oui | 11 / 0 / 0 | 0,03 s | 0 | S'en inspirer seulement |
| codebase-contract | 7 115 | 3 433 | oui | 172 / 0 / 0 | 0,17 s | 0 | S'en inspirer ; extraire cinq utilitaires |
| codebase-rules | 6 037 | 4 593 | oui | 130 / 0 / 2 | 4,0 s | 0 | Abandonner le motor CEL et les règles ; récupérer à la pièce |
| codebase (binaire) | 25 865 | 45 381 | oui | 1 068 / 0 / 3 | 268 s | 0 | S'en inspirer ; piller `run/`, `cache/`, `hooks.rs` |
| xtask | 3 223 | 6 657 | oui | 134 / **1** / 0 | 34,8 s | 0 | S'en inspirer ; le corpus différentiel vaut une reprise |
| **Total** | **87 346** | **98 425** | oui | **2 569 / 2 / 13** | 382 s cumulées (9 min 42 s murales) | 0 | |

Notes sure les chiffres :
- « Source » du binaire `codebase` : 25 865 lignes, pas 71 000 ; 71 246 est source plus tests (25 865 + 45 381).
- Les 13 tests ignorés : 3 `codebase`, 4 `ecosystems`, 2 `fetch`, 2 `rules`, 1 `remote`, 1 `update`. Les `bazel_remote` et autres sont `#[ignore]` (serveur externe) : non lancés.
- Les 4 tests `*_real` (`bun_real`, `node_real`, `oxfmt_real`, `prettier_real`, dans `crates/codebase/tests/`) sont comptés « passés » mais **sortent immédiatement sans rien tester** tant que `CODEBASE_NETWORK_TESTS=1` n'est pas posé (lu dans `tests/support/ts_format.rs`, `node_real.rs`). Aucun test réseau n'a été lancé : leur état réel n'est pas vérifié.
- Build : `cargo build --workspace -j2` en 1 min 27 s (profil dev, dépendances comprises), 0 avertissement. `cargo clippy --workspace --all-targets -j2 -- -D warnings` : 0 erreur, 1 min 11 s.

## Échecs observés

1. `xtask --test j2` : `cargo_deny_check_passes`. Cause lue dans la sortie : `error[yanked]` sure `serde`, `serde_core` et `serde_derive` 1.0.229 (Cargo.lock lignes 168 à 170), version retirée de crates.io. Les 15 dépendants l'épinglent à `=1.0.229`. Le même épinglage avait déjà été relevé par le spike 07. Correction attendue : trois lignes de version (non faite, lecture seule). Les autres avis de `cargo deny` sont des avertissements (doublons `base64`, `foldhash`, `getrandom`, `hashbrown`, `syn`, `windows-sys`).
2. `codebase-broker --test slots` : `the_holder_file_tells_pid_task_and_time_and_is_ignored_when_its_lock_is_free` (assertion ligne 339 : « a released slot has a holder »). Échoue dans le run complete, échoue une fois sure deux relances isolées, passe une fois (3 essais au total : 2 échecs, 1 succès). Instable ; cause non investiguée.

## Écritures dans l'arbre de l'ancien dépôt (à noter)

Les tests ont écrit dans `/home/user/codebase`, malgré `CARGO_TARGET_DIR` :
- `/home/user/codebase/target/` (1,7 Go : `debug/`, `lint-selftest/`, `tmp/`), produit par les tests de `xtask` (auto-test des lints, qui compile dans le `target` de l'escape de travail) ;
- `/home/user/codebase/.codebase/engines/rustfmt/<hash>/rustfmt.toml`, produit par un test du binaire `codebase`.

Ni l'un ni l'autre n'existait avant (comparison du listing de 3 127 fichiers). `target/` est dans le `.gitignore` du dépôt. J'ai tenté de les supprimer, la suppression a été refusée par le système de permissions ; ils sont donc encore là, à effacer par l'orchestrateur (`rm -rf /home/user/codebase/target /home/user/codebase/.codebase`). Les tests n'ont pas été relancés après ce constant.

## Dépendances

### Graphe des crates internes (dépend de →)

```
codebase-tools      → (rien)
codebase-contract   → tools
codebase-model      → contract
codebase-ecosystems → model
codebase-vcs        → model
codebase-observe    → model
codebase-report     → model
codebase-rules      → model
codebase-diagnostic → contract, model
codebase-plan       → model, rules, ecosystems
codebase-template   → model, tools
codebase-update     → model, template
codebase-fetch      → tools
codebase-store      → fetch, tools
codebase-run        → diagnostic
codebase-remote     → cache
codebase-broker, cache, github, junit, status, xtask → (rien d'interne)
codebase (binaire)  → les 21 autres
```

La chaîne `tools ← contract ← model` est le tronc : 12 crates passent par `contract` ou `model`, donc par le vocabulaire du contrat `codebase.toml`.

### Dépendances externes directs (`cargo tree -e normal --depth 1`, fichiers `out/tree1-*.txt`)

| Crate | Externes directs |
|---|---|
| broker | aucune |
| junit | roxmltree |
| github | serde_json, ureq |
| status | schemars, serde, serde_json |
| cache | prost, schemars, serde, serde_json, sha2 |
| remote | prost, tonic, tonic-prost, tokio |
| tools | schemars, serde, serde_json, sha2, toml |
| contract | schemars, serde, serde_json, toml |
| model | schemars, serde, serde_json, toml |
| observe | schemars, serde, serde_json |
| vcs | aucune (appelle le binaire `git`) |
| diagnostic | regex, schemars, serde, serde_json |
| ecosystems | toml |
| report | schemars, serde, serde_json, sha2 |
| rules | cel, regex, serde, serde_json, toml |
| plan | schemars, serde, serde_json, toml |
| run | schemars, serde, serde_json |
| fetch | sha2, ureq, flat2, tar, zip |
| store | serde, serde_json |
| template | jsonc-parser, minijinja, regex, serde, sha2, toml, toml_edit |
| update | imara-diff, schemars, serde, serde_json |
| codebase | clap, ctrlc, rustix, serde_json, toml |
| xtask | schemars, serde, serde_json, sha2, toml |

Versions exactes : `out/tree1-*.txt`.

### Ce qui vient avec une crate seule (fermeture transitive, `cargo tree -e normal`, `out/closure.txt`)

| Crate reprise seule | Crates internes embarquées (soi compris) | Paquets externes transitifs |
|---|---:|---:|
| broker | 1 | 0 |
| junit | 1 | 2 |
| status | 1 | 17 |
| github | 1 | 26 |
| tools | 1 | 30 |
| cache | 1 | 32 |
| diagnostic | 4 (+ contract, model, tools) | 34 |
| run | 5 (+ diagnostic, contract, model, tools) | 34 |
| ecosystems, vcs, observe, report | 4 | 30 à 33 |
| contract | 2 | 30 |
| template | 4 | 41 |
| update | 5 | 44 |
| plan | 5 | 55 |
| rules | 4 | 55 |
| fetch | 2 | 66 |
| store | 3 | 66 |
| remote | 2 (+ cache) | 89 |
| binaire `codebase` | 22 | 149 |

Lecture : reprendre `diagnostic` ou `run` seul embarque `contract`, `model` et `tools`, soit le vocabulaire de contrat, sauf à remplacer `Severity` (7 usages) et `Finding` (2 usages) par des types propres. `broker`, `cache`, `junit`, `github`, `status`, `tools` sont autonomes.

## Dette visible

- `unwrap`, `expect`, `panic`, indexation, `todo`, `dbg` : **interdits en `deny`** par `[workspace.lints.clippy]` (`Cargo.toml`), avec exception dans les tests (`clippy.toml`). Clippy ne trouve aucune violation, y compris avec `--all-targets` : 0 hors tests. `unsafe_code = forbid` : 0 `unsafe`. Un décompte `grep` brut (jusqu'à 36 dans `codebase`) ne vaut rien : il compte les modules de test en ligne.
- `#[allow]` : 16 occurrences, toutes `#![allow(dead_code)]` dans des modules d'appui de tests (`crates/codebase/tests/support/*.rs` ×12, `codebase-plan/tests/support/generate.rs`, `codebase-update/tests/common/mod.rs`, `codebase-run/tests/common/mod.rs`) ; la seizième est une chaîne dans `xtask/src/selftest.rs`. 0 en code de production. `#[expect(..., reason)]` : 12 en code de production, surtout `wildcard_enum_match_arm` et `too_many_arguments`.
- TODO/FIXME : 0 (deux occurrences du mot « TODO » dans des données de test de `rules_primitives.rs`).
- Fichiers de plus de 1 500 lignes : **7**, dont **1 seul en production** : `crates/codebase/src/hooks.rs` (1 548). Les six autres sont des tests : `codebase-fetch/tests/extract.rs` 2 466, `codebase/tests/cache_run.rs` 2 411, `codebase/tests/explain_hash.rs` 1 991, `codebase/tests/hooks_cli.rs` 1 658, `codebase/tests/rust_layer_tasks.rs` 1 648, `xtask/tests/corpus_workflow.rs` 1 627. Aucun « module énorme » de 71 000 lignes : le binaire est découpé en 51 fichiers de source, plus gros `main.rs` 1 312, `run/process.rs` 1 283, `run/cache.rs` 1 133.
- Couplage au vocabulaire ancien (`grep -i`, `.rs` sous `crates/` et `xtask/`) : « layer » 2 201 lignes dans 173 fichiers (binaire 82 fichiers, `update` 25, `template` 21, `plan` 16, `status` 14, `contract` 11) ; « codebase.toml » 477 lignes ; « certif » 64 lignes (surtout « versions certifiées » des motors, pas le contrat « certifier » du nouveau vocabulaire) ; CEL : `rules` (`expr.rs` 839, `when.rs` 535 lignes), `plan`, `contract`, `cache/gather.rs`. Fichiers `cel_*.rs` de tests : `codebase-rules/tests/cel.rs`, `bounds.rs`, `cel_speed.rs`, `codebase/tests/cel_bounds.rs`.

## Tests et fixtures réutilisables à part du code

Dans `/home/user/codebase` :

| Chemin | Contenu | Taille mesurée | Réutilisable pour |
|---|---|---|---|
| `crates/codebase-diagnostic/tests/fixtures/` | sorties réelles capturées : Prettier 3.10.2, oxfmt 0.82.0, rustfmt 1.8.0, Biome 2.6.10, ESLint 10.16.0, Oxlint 1.96.0 (JSON et SARIF), clippy 0.1.93, avec fichiers `*.golden.json` et un `README.md` qui donne la commande et les retouches de chaque capture | 20 fichiers, 128 Ko | Adaptateurs format et lint (spikes 01, 07). À rejouer avec les versions plus récentes (note du spike 01) |
| `tests/fixtures/ts-format`, `tests/fixtures/diagnostic-rust` | petits projects d'essai pour les formateurs/linters | 6 fichiers | idem |
| `tests/corpus/` (15 dépôts publics épinglés : commander.js, fd, hyperfine, markdown-it, marked, mdx, ripgrep, sd, toml, tree-sitter-*, uuid) et `tests/fixtures/corpus` | pins `corpus.toml` + contrat de recouvrement ; sert à valider cache et « affecté » en différentiel (`docs/corpus.md`) | 31 fichiers, 260 Ko (+ 58 fichiers de fixtures) | Validation du provider workflow/cache maison |
| `tests/fixtures/plan` (128 fichiers), `cache` (65), `run` (4) | escapes de travail d'essai du planificateur, des clés de tâche, de l'ordonnanceur | ~1,4 Mo | Provider workflow maison |
| `tests/fixtures/merge` (208 fichiers), `update` (129), `migrations` (74), `layers` (32) | cas de fusion à trois voies, de mise à jour, de migrations | ~2,6 Mo | Provider template maison (spike 03) |
| `tests/fixtures/tools` (23), `fetch` (7), `store` (3), `registry` (2), `registry/tools/*.toml` (bun, node, oxfmt, prettier) | manifests d'outils, archives hostiles | ~0,3 Mo | Provider toolchain maison |
| `tests/fixtures/rules` (198 fichiers, 1,6 Mo), `model` (45), `contract` (55), `shop-violations` (12) | cas de règles et de contrat | ~2,3 Mo | Peu : vocabulaire ancien |
| `tests/golden/` (6 cas : `add-package-core`, `ci`, `polyglot`, `simple`, `ts-format`, `update`), `tests/expect/` (198 fichiers, 1 Mo, sorties attendues de commands) | arbres et sorties dorés | 352 Ko + 1 Mo | Modèles de tests dorés ; sorties liées à l'ancienne CLI |
| `schema/*.json` (19 schémas : `codebase-diagnostic-1`, `codebase-plan-1`, `codebase-run-1`, `codebase-key-1`, `codebase-findings-1`, `codebase-tool-manifest-1`...) | JSON Schema générés par `schemars` | 240 Ko | Modèles pour le modèle central d'entrée/sortie |
| `layers/` (base, rust, ts), `shapes/`, `examples/` | gabarits de dépôt | 2,9 Mo, 211 fichiers | Matière d'un future template maison, à repenser |
| `crates/codebase-fetch/tests/extract.rs` | 2 466 lignes de tests d'archives hostiles (voir cargo test : 80 tests `fetch`) | | Extraction sûre d'archives |
| `crates/codebase-cache/tests/*` (10 fichiers), `codebase-contract/tests/matrix.rs` | tests de propriétés sure la clé de tâche | | Provider cache |

Les `snapshots/` insta sont dans `codebase-template`, `codebase-update`, `codebase-report`.

## Documentation lue

`docs/capabilities.md` (modèle capacité/motor du dépôt ancien : `capabilities/<nom>.toml`, `engines/<nom>.toml`, `[<capacité>.<mode>]` avec `run`, `parse` parmi `sarif`, `cargo-json`, `regex`, `json-path`, `unified-diff`) : c'est déjà, sous d'autres noms, le modèle « intention + adaptateur déclaratif » du nouveau dépôt. `docs/hooks.md` : les « hooks » de l'ancien dépôt sont des hooks **git** (dispatcher `pre-commit` / `commit-msg`), pas les hooks « n'importe quel exécutable, JSON sure stdin/stdout » du nouveau modèle. `docs/corpus.md`, `docs/cache.md`, `docs/plan.md`, `docs/run.md` et les `README` ne sont lus qu'en tête, ainsi que `design/` (non lu au-delà de l'index).
