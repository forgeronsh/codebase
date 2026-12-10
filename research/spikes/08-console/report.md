# Spike 08 : interface console de `cb`

Date : 2026-12-10. Toutes les données affichées sont factices. Aucune écriture hors de `08-console/`.

## 1. Question posée

Peut-on donner à `cb` une interface terminal agréable (colorée sans excès, inspirée des CLI réputées), lisible par un humain **et** par un agent IA, avec un petit nombre de dépendances, et qui reste correcte en `NO_COLOR`, hors terminal et en CI ? Et la charte tient-elle sure tous les écrans prévus (lint, format, workflow, release, new, deps, status, erreur de configuration, JSON) ?

## 2. Ce qui a été fait

**Inspiration** (détail et sources datées dans `inspiration.md`) : installés dans un dossier de travail temporaire, puis lancés avec couleurs forcées : Biome 2.6.10, Oxlint 1.97.0, Turborepo 2.11.14 (npm, versions exactes), Ruff 0.16.9 (`uvx`), cargo 1.97.0, uv 0.11.32, Bun 1.4.4, gh 2.89.0. Sorties brutes dans `inspiration-captures/`. Pages lues le 2026-12-10 : clig.dev, no-color.org, README de clack, miette, gum ; le code de `@clack/prompts` 1.9.0 installé a été lu pour ses symbols. Non lancés : Deno (absent), Vercel CLI (absent), pnpm (présent, non exécuté) : marqués « non vérifié ».

**Charte** : `style-guide.md` (palette, symbols, mise en page, anatomie d'un diagnostic, modes, `NO_COLOR` / non-TTY / CI, JSON, erreurs, questions).

**Prototype** : crate binaire `cb-ui` (binaire `cb`, édition 2024), 1 046 lignes de Rust en 4 fichiers (`ui.rs` primitives, `diag.rs` diagnostics, `screens.rs` écrans, `main.rs` options). Dépendances directs, toutes `MIT OR Apache-2.0` (vérifié avec `cargo metadata`, 17 crates au total, aucune GPL/AGPL/LGPL ; `foldhash` est Zlib) :

| Crate | Version | Raison |
| --- | --- | --- |
| `anstyle` | `=1.0.15` | styles comme données, rendus par `Display` |
| `anstream` | `=1.0.1` | retire ou garde l'ANSI à l'écriture selon `NO_COLOR`, `CLICOLOR_FORCE`, TTY, `TERM` : aucun écran ne teste « la couleur est-elle active » |
| `serde_json` (`preserve_order`) | `=1.0.157` | les documents `--json`, `schema` et `ok` en tête |

Non retenus : `indicatif` (aucun spinner réel dans un rendu figé), `clap` (analyse d'arguments à la main suffisante pour 9 écrans simulés ; le vrai `cb` aura son propre analyseur), `unicode-width` (tous les symbols font une cellule), `owo-colors` (`anstyle` suffit). Les variantes de style comparées sont deux dispositions (`rich`, `gutter`) et un repli `--ascii`, via `--style=` et `--ascii`.

Écrans (tous dans `screens/` et `gallery.html`) : `cb lint`, `format --check`, `workflow run check` (en course, en échec, CI), `release plan`, `new`, `deps`, `status`, erreur de configuration, `--json` (format et lint), `--quiet`, `NO_COLOR`, `--ascii`, aide.

**Rendu** (`render/`) : `capture.mjs` lance le binaire (colonnes 100, couleurs forcées), `ansi2html.mjs` convertit l'ANSI en HTML (SGR : gras, estompé, italique, souligné, 8+8 couleurs), `render.mjs` habille en fenêtre de terminal (thème sombre ; thème clair pour `01`, `04`, `07`, `09`) et photographie avec Playwright 1.63.0 (`deviceScaleFactor` 2) ; polices JetBrains Mono, repli DejaVu Sans Mono. Les palettes sont cells par défaut de VS Code (sombre et claire). Reproduire : `cd cb-ui && cargo build --release && cd ../render && node capture.mjs ../cb-ui/target/release/cb && node render.mjs`.

**Measures** (cette machine, 4 cœurs) : `cargo build --release` une fois, 16,8 s ; binaire 551 840 octets (`opt-level = "s"`, `lto`, `strip`) ; 2,4 ms par exécution de `cb lint --json` (moyenne de 200 lancements depuis Python, démarrage du processus inclus). Puis `cargo clean` (192 Mo retirés).

**Vérification visuelle** : lu les PNG `01` (sombre et clair), `02`, `03`, `04`, `05`, `06`, `07` (clair), `08`, `09`, `10`, `15` ; défauts trouvés et corrigés (voir §5) : rail `│` interrompu, bande noire sous la capture claire, en-têtes redondants avec la commande, chiffres de `format --check` incohérents avec le diff affiché, ligne de suggestion plus large que 100 colonnes. Non relus individuellement : `11`, `12`, `13`, `14`, `16`, `17` (sortie texte vérifiée en ligne de commande).

## 3. Matrice de capacités (motif × CLI qui l'utilise)

La matrice complète, avec 15 motifs et 10 outils, est dans `inspiration.md` §2. Résumé des motifs retenus et de leur origine :

| Motif | Observé chez (mesuré, sauf mention) | Dans `cb` |
| --- | --- | --- |
| `severity[rule]: message` puis `--> fichier:l:c` et extrait souligné | cargo, Ruff, Biome ; miette (lu) | oui, lint et erreur de configuration |
| Correctif montré en diff, marque « corrigeable » | cargo, Ruff, Biome | oui, `fix (safe/unsafe)` avec `-`/`+` |
| Résumé « n corrigeables, m non sûrs » | Ruff | oui |
| Pas d'en-tête, durées avec unité, une ligne de fin | uv, Bun | oui |
| Hit / miss de cache par tâche, résumé `Tasks / Cached / Time` | Turborepo | oui, avec `saved` |
| Rail `┌ │ └`, `◇ ◆ ◼ ◻`, replis ASCII | clack (code lu) | oui, pour `cb new` |
| Statuts ASCII hors Unicode | gh (`X`, `-`), clack | oui, `--ascii` |
| Ligne compacte hors terminal | Oxlint | oui, `--quiet` (et comme forme de `--plain` à définir) |
| Rendu « narratif » pour lectures d'écran | miette (lu) | particle : `--ascii --color=never` |
| Suggestion de commande suivante | cargo (`rustc --explain`), clig.dev | oui, `Next:` sure stderr |

Ce que le prototype fait, écran par écran :

| Écran | Terminal | Redirigé / `NO_COLOR` | `--json` | `--quiet` | `--ascii` |
| --- | --- | --- | --- | --- | --- |
| lint | oui | oui | oui | oui | oui |
| format --check | oui | oui | oui | oui | oui |
| workflow run | oui (en course / final) | oui (flux d'événements) | oui (document et `--json=lines`) | oui | oui |
| release plan | oui | oui | oui | oui | oui |
| new | rendu figé | oui | oui (liste des questions) | non | oui |
| deps | oui | oui | oui | oui | oui |
| status | oui | oui | oui | oui | oui |
| erreur de configuration | oui | oui | oui (`cb.error/v1`) | oui | oui |

« Oui » = testé en lançant la commande (sortie lue ou capturée) ; le mode `--ascii` n'a été relu en image que pour `status`.

## 4. Ce qui se normalise bien, ce qui perd de l'information

**Se normalise bien**
- Le diagnostic : un seul modèle (règle, sévérité, message, emplacement, étiquettes, correctif sûr ou non, provider) rend les sorties de Biome, Oxlint et Ruff comparables ; la sortie humaine et le JSON en dérivent de la même structure (`Diag`).
- Les états de tâche (cached, done, failed, skipped, running, waiting) et leurs durées.
- Le tableau de capacités des providers.

**Perd de l'information (à décider avec le spike 07)**
- Les functions propres à un outil : le lien OSC 8 de Biome, les sous-règles `style/useConst` (conservées seulement dans `provider.rule`), les diagnostics multi-étiquettes que Oxlint ne fournit pas toujours.
- Le journal complete d'une tâche : l'écran n'en montre que la fin d'une tâche en échec ; le reste doit rester accessible par `cb workflow log` (commande **proposée**, non prototypée au-delà de son nom).
- Le correctif : seul un diff d'une ligne est modélisé (`old` / `new`). Les correctifs multi-fichiers ou multi-lignes ne sont pas représentés dans ce prototype.
- Pas de measure sure de vrais outils : les diagnostics sont écrits à la main, sans passer par SARIF. La correspondence SARIF → `Diag` n'est pas testée ici.

## 5. Surprises et pièges

1. **`FORCE_COLOR` n'est pas lu par `anstream` 1.0.1** (mesuré : 0 séquence d'échappement avec `FORCE_COLOR=1`, 15 avec `CLICOLOR_FORCE=1`). Une ligne dans `main.rs` l'ajoute. À garder en test.
2. **`NO_COLOR` l'emporte sure `CLICOLOR_FORCE`** dans `anstream` (mesuré). `no-color.org` dit que les options de l'utilisateur priment sure la variable ; ici `--color=always` passe devant (`ColorChoice::Always`).
3. **Les caractères de rail `│ ┌ └` laissent des trous** dès que l'interligne dépasse 1 dans la capture HTML (les terminaux réels les joignent). Corrigé dans le convertisseur en les dessinant en CSS ; ce n'est pas un défaut de la sortie de `cb`.
4. **Stdout et stderr** : la progression (stderr) doit apparaître avant les résultats et les suggestions après ; la capture reconstitute cet ordre. Dans un vrai terminal, ils s'entrelacent dans l'ordre d'écriture.
5. **`⚠`** : remplacé par `▲` pour éviter une largeur ambiguë (non vérifié sure un terminal réel). `▲` aussi est « ambigu » en largeur Unicode d'Asie de l'Est : à tester dans un terminal CJK.
6. **Largeur** : pas de gestion de caractères larges (CJK, emoji) dans les chemins : l'alignment du tableau et du soulignement se base sure un caractère = une cellule. Un nom de fichier avec des caractères larges décalerait le `^^^`. La vraie implémentation devra utiliser `unicode-width`.
7. **`serde_json` trie les clés** par défaut : sans la fonctionnalité `preserve_order`, `diagnostics` passait avant `schema`. Le coût est une dépendance de plus (`indexmap`).
8. **Redondance** : répéter la commande saisie en en-tête (comme le faisaient mes premiers écrans) double la ligne d'invite. Le titre nomme maintenance l'écran.
9. **Le diff de `format --check`** : le décompte `+2 -1` ne correspondait pas aux lignes montrées (`+2 -2`). Données et captures corrigées ; dans le vrai motor, le décompte doit être calculé depuis le diff, jamais saisi.
10. Les correctifs finaux de données (point 9) ont été appliqués au source **et** aux captures `02` et `11` sans relancer la compilation (consigne : une seule compilation release). La source et les captures concordent, mais ces deux captures n'ont pas été régénérées par le binaire.

## 6. Effort estimé pour intégrer cette interface au vrai motor

Estimation, non mesurée :

- Module de rendu (primitives, tableaux, diagnostics, largeur Unicode) : 3 à 4 jours d'un agent, à partir de ce prototype (1 000 lignes).
- Flux vivant du workflow (mise à jour en place, repli CI, `--json=lines`), avec `indicatif` ou équivalent : 2 à 3 jours.
- Questions interactives réelles (`cb new`) : 2 à 3 jours avec une bibliothèque d'invites (non évaluée ici : `inquire`, `cliclack`, `dialoguer`) ou à la main ; le rendu figé de ce spike ne prouve pas la saisie.
- Tests : instantanés (`insta`) de chaque écran en couleur et en `NO_COLOR`, test d'égalité après retrait de l'ANSI, test des quatre variables d'environment, schémas JSON versionnés : 2 jours.
- Conversion SARIF → modèle de diagnostic : relève du spike 07.

Total plausible : 9 à 12 jours d'agent, hors SARIF.

## 7. Verdict

**Réaliste.** Une charte sobre (8 couleurs ANSI, gras, estompé, six symbols avec repli ASCII) s'applique aux neuf écrans, reste complète en `NO_COLOR` et hors terminal, et produit à partir d'un même modèle une sortie humaine et un JSON stable avec trois dépendances directs ; les points non éprouvés (saisie interactive réelle, caractères larges, rendu dans de vrais terminaux autres que des captures HTML) sont listés et ne remettent pas la charte en cause.

## Fichiers

- `style-guide.md`, `inspiration.md`, `report.md`
- `cb-ui/` (sources : `Cargo.toml`, `Cargo.lock`, `src/`)
- `render/` (`screens.json`, `capture.mjs`, `ansi2html.mjs`, `render.mjs`)
- `screens/*.png` (21 images), `screens/ansi/` (sorties brutes), `gallery.html`
- `inspiration-captures/` (sorties brutes des outils tiers)
