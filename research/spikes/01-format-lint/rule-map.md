# Table de correspondence : règles et commentaries de suppression

Versions : Prettier 3.10.2, Biome 2.6.10, oxfmt 0.82.0, ESLint 10.16.0 (+ typescript-eslint 8.75.0), Oxlint 1.97.0, rustfmt 1.9.0-stable, clippy 0.1.97 (Rust stable du 2026-07-07). Tout ce qui est marqué « vérifié » l'a été par exécution dans ce dossier (`samples/`) ; « non vérifié » vient de la documentation ou de la mémoire de l'outil et n'a pas été exécuté.

## 1. Identifiants de règles

Les règles centrales sont cells de `codebase.toml` (`[lint.rules]`). Les identifiants natifs sont ceux observés dans la sortie machine de chaque outil.

| Règle centrale | ESLint | Biome | Oxlint | clippy / rustc | Équivalence |
| --- | --- | --- | --- | --- | --- |
| `no-unused-vars` | `@typescript-eslint/no-unused-vars` (la règle de base `no-unused-vars` donne des faux positifs sure les types TS) | `correctness/noUnusedVariables` **et** `correctness/noUnusedFunctionParameters` | `eslint(no-unused-vars)` | `unused_variables` (rustc, remonté par clippy) | Partielle : 1 règle centrale = 2 règles Biome ; options `^_` portées par le générateur sauf pour Biome (voir §3) |
| `no-unused-imports` | (couvert par `no-unused-vars`, pas de règle séparée) | `correctness/noUnusedImports` | (couvert par `no-unused-vars`) | `unused_imports` (rustc, non testé) | Partielle : un seul identifiant côté Biome, fusionné chez les autres |
| `eqeqeq` | `eqeqeq` | `suspicious/noDoubleEquals` (option `ignoreNull: false` requise) | `eslint(eqeqeq)` (catégorie `pedantic`) | aucun (le plus proche, `clippy::bool_comparison`, vise `x == true` et n'est pas la même règle) | Exacte pour les trois linters TS une fois `ignoreNull` aligné ; absente en Rust |
| `no-debugger` | `no-debugger` | `suspicious/noDebugger` | `eslint(no-debugger)` | `clippy::dbg_macro` (macro `dbg!`, pas un mot-clé) | Exacte en TS ; approximative en Rust |

Forme de l'identifiant : ESLint `règle` ou `plugin/règle` ; Biome `groupe/règle` (le préfixe `lint/` n'apparaît que dans `category` du JSON et dans `ruleId` du SARIF natif) ; Oxlint `plugin(règle)` ; clippy `clippy::règle` ou `lint_rustc`. La table exécutable est `adapter/rules.ts` ; elle remplit `central` dans la sortie normalisée.

### Détection du même défaut par les trois linters (fixture `fixtures/ts`, `samples/normalized/`)

| Défaut | ESLint | Biome | Oxlint |
| --- | --- | --- | --- |
| import inutilisé (2 lignes) | oui, `no-unused-vars` | oui, `noUnusedImports` | oui, `no-unused-vars` |
| variable inutilisée | oui | oui | oui |
| `==` (`a == b`) | oui | oui | oui |
| `x == null` | oui (option `always`) | **non par défaut** (`ignoreNull` vaut `true`) ; oui avec l'option | oui |
| `debugger` | oui | oui | oui |

Total sure `fixtures/ts` : 8 diagnostics pour chacun des trois, une fois la configuration alignée. Avant l'alignment de `ignoreNull`, Biome en rendait 7.

### Divergences relevées sure `fixtures/ts-portability` (`samples/portability.txt`)

Résultat final : ESLint 6, Biome 6, Oxlint 6 diagnostics, mêmes lignes sauf une. Mais pour y arriver :

- Paramètre inutilisé (`b`) : ESLint et Oxlint le disent via `no-unused-vars` (option `args: after-used` par défaut) ; Biome ne le dit que via une règle distinctive, `noUnusedFunctionParameters`. Le générateur active les deux.
- Préfixe `_` : par défaut ESLint signale `_ignored`, Oxlint et Biome l'ignorant. Une option centrale `unused_ignore_pattern = "^_"` est traduite en `varsIgnorePattern`, `argsIgnorePattern`, `caughtErrorsIgnorePattern`, `destructuredArrayIgnorePattern` pour ESLint et Oxlint (mêmes noms). Biome ignore `_` sans option de motif (vérifié : ligne `_ignored` non signalée) ; son option `ignore` de `noUnusedVariables` (schéma 2.6.10) prend un object par construction de language, pas une expression régulière : non explorée. Le motif central n'est donc honoré que s'il vaut `^_` ; tout autre motif est « non traduisible » pour Biome.
- Position : pour `let n = 0; n = 1;`, ESLint désigne l'affectation (ligne 28), Biome et Oxlint la déclaration (ligne 27). Un rapprochement entre motors par ligne exacte est donc impossible ; seul « même fichier, même règle centrale, lignes proches » tient.
- `import type` inutilisé : les trois le signalent.
- Messages : tous différents ; seule la règle centrale permet de les rapprocher.

### Unité des colonnes (fixture `fixtures/ts-unicode`, `é😀` avant le défaut)

| Outil | Colonne du défaut | Unité |
| --- | --- | --- |
| ESLint | 25 | unités UTF-16 |
| Biome | 24 | points de code |
| Oxlint | 28 | octets UTF-8 |

Le convertisseur ramène tout en points de code (`adapter/run.ts`, `normalizeColumns`).

## 2. Commentaries de suppression

### Linters

| Intention | ESLint | Biome | Oxlint |
| --- | --- | --- | --- |
| Ignorer la ligne suivante | `// eslint-disable-next-line règle` | `// biome-ignore lint/groupe/règle: raison` (la raison est obligatoire, sinon erreur) | `// oxlint-disable-next-line règle` |
| Ignorer la ligne courante | `// eslint-disable-line règle` | non (seulement la ligne suivante ; non vérifié pour les variantes de bloc de Biome 2) | `// oxlint-disable-line règle` (non vérifié) |
| Ignorer un bloc / le fichier | `/* eslint-disable règle */` ... `/* eslint-enable */` | `// biome-ignore-all lint/...: raison`, `biome-ignore-start` / `biome-ignore-end` (non vérifié) | `/* oxlint-disable règle */` (non vérifié) |
| Honore les commentaries de l'autre outil ? | seulement `eslint-` | seulement `biome-ignore` : **ignore** `eslint-disable` et `oxlint-disable` (vérifié) | `oxlint-` **et** `eslint-disable` (vérifié) ; pas `biome-ignore` (vérifié) |
| Directive inutile signalée ? | oui, par défaut, en avertissement sans `ruleId` (vérifié : « Unused eslint-disable directive ») | une suppression `biome-ignore` inutile est signalée (non vérifié : non testé) | seulement avec `--report-unused-disable-directives` (non activé dans le test, donc rien signalé : vérifié) |

Banc : `fixtures/ts-suppress/src/s.ts` (3 `debugger` et 3 `==`, chacun précédé d'un commentaire de l'un des trois outils, plus 1 de chaque sans commentaire). Résultat (`samples/suppress/`) : ESLint ne laisse passer que les lignes `eslint-disable` ; Biome que `biome-ignore` ; Oxlint les lignes `eslint-` et `oxlint-`.

Conséquence : un commentaire de suppression est du code source de l'utilisateur, pas de la configuration. Le générateur ne peut pas le réécrire en passant d'un motor à l'autre. Un motor remplaçable exige soit de ne jamais en écrire (la suppression passe par un fichier de configuration central, ce que ces outils font mal), soit un hook de migration qui réécrit les commentaries, soit d'accepter que changer de motor de lint casse les suppressions. Oxlint est le seul à lire les commentaries d'ESLint, ce qui fait de la migration ESLint vers Oxlint la seule indolore.

### Formateurs

| Intention | Prettier | oxfmt | Biome format | rustfmt |
| --- | --- | --- | --- | --- |
| Ne pas formatter le nœud suivant | `// prettier-ignore` | `// prettier-ignore` (vérifié) | `// biome-ignore format: raison` (vérifié) | `#[rustfmt::skip]` (vérifié) |
| Honore l'autre ? | oui pour oxfmt (vérifié) | oui pour Prettier ; **ignore** `biome-ignore format` (vérifié) | ignore `prettier-ignore` (vérifié) | sans object |

### Rust (lint)

`#[allow(clippy::règle)]` ou `#[expect(clippy::règle, reason = "...")]` sure l'élément, `#![allow(...)]` pour le module ou la crate. Vérifié : `#[allow(clippy::bool_comparison)]` supprime le diagnostic et laisse celui de la function voisine non annotée (cargo clippy 0.1.97).

## 3. Ce qui se traduit depuis la config centrale (formatage)

| Clé centrale | Prettier | oxfmt | Biome | rustfmt | Qualité |
| --- | --- | --- | --- | --- | --- |
| `line_width` | `printWidth` | `printWidth` | `formatter.lineWidth` | `max_width` | exacte |
| `indent_style` | `useTabs` | `useTabs` | `formatter.indentStyle` | `hard_tabs` | exacte |
| `indent_width` | `tabWidth` | `tabWidth` | `formatter.indentWidth` | `tab_spaces` | exacte, mais le générateur fixe 4 en Rust (convention) : la valeur centrale `2` ne s'applique pas à Rust |
| `quote = "double"` | `singleQuote: false` | `singleQuote: false` | `javascript.formatter.quoteStyle` | aucune option | exacte en TS ; sans object en Rust |
| `semicolons` | `semi` | `semi` | `javascript.formatter.semicolons` (`always`/`asNeeded`) | aucune option | exacte en TS ; sans object en Rust |
| `trailing_commas = "all"` | `trailingComma` | `trailingComma` | `javascript.formatter.trailingCommas` | `trailing_comma` (valeurs différentes : `Vertical`...) | exacte en TS ; Rust non traduit (laissé au défaut) |

Preuve de portabilité du formatage : sure `fixtures/ts`, Prettier, Biome et oxfmt produisent un résultat **identique à l'octet** (diff vide entre `samples/formatted/prettier`, `biome-format` et `oxfmt`) avec la config générée. Cela n'est pas garanti en général (voir report.md : cas non testés).

## 4. Ce qui ne se traduit pas

- Plugin de règles propres à un motor (ESLint `import/*`, Biome `nursery`, clippy `pedantic`) : aucun équivalent central ; échappatoire native requise.
- Sévérité par règle : traduite (`error`/`warn`/`off`), mais Biome affiche les fichiers non formatés en `error` là où Prettier les liste sans sévérité : le convertisseur impose `warning` pour tout diagnostic de format.
- Options propres d'une règle (`ignoreNull`, `args: after-used`) : traduites au cas par cas ; aucun vocabulaire central.
- Règles qui exigent les types (`--type-aware` d'Oxlint, ESLint `parserOptions.project`) : hors du spike.
- Découverte de config : Biome et clippy lisent leur config dans l'arbre ; ESLint, Prettier, oxfmt et Oxlint acceptent un chemin explicite (flag `-c`/`--config`), Biome via `--config-path` (dossier), rustfmt via `--config-path`. Clippy n'a pas de fichier de niveaux de lint : on passe des drapeaux `-D` après `--`.
