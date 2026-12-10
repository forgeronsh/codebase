# Charte de l'interface console de `cb`

Statut : proposition issue du spike 08 (prototype `cb-ui`, données factices). Les captures sont dans `screens/`, la galerie dans `gallery.html`. Les textes affichés par l'outil sont en anglais (comme le reste du dépôt Codebase) ; cette charte est en français.

## 1. Principes

1. **Une information, une place.** Résultat sure stdout, progression et suggestions sure stderr. `cb lint > out.txt` ne contient jamais de spinner ni de « Next: ».
2. **Sobre par défaut.** En cas de succès, une ligne. Le détail est demandé (`-v`) ou affiché seulement en cas d'échec.
3. **Ne jamais compter sure la couleur seule.** Chaque état a un symbol *et* un mot (`✓ cached`, `✗ failed`).
4. **Le même contenu pour l'humain et l'agent.** La première ligne d'un diagnostic (`severity[rule]: message`) et la second (`--> path:line:col`) sont stables et greppables ; tout le reste est du comfort. Un agent qui veut de la structure prend `--json`.
5. **Toute erreur dit quoi, où, pourquoi, comment corriger, quelle commande lancer.**
6. **Le résumé et la suite à donner sont en dernier**, là où l'œil s'arrête.

## 2. Palette

Seulement les couleurs ANSI de base du thème de l'utilisateur, plus gras et estompé. Aucune couleur RVB, aucun fond coloré.

| Rôle | Style | Usage |
| --- | --- | --- |
| Erreur | rouge, gras pour la tête de diagnostic | `error[...]`, `✗`, soulignement `^^^`, lignes supprimées `-` |
| Avertissement | jaune | `warning[...]`, `▲`, soulignement d'un avertissement |
| Succès | vert | `✓`, `cached`, lignes ajoutées `+`, « safe » |
| Information / action | cyan | chemins `fichier:l:c`, commands à lancer, libellé secondaire `---`, tâche en course `●` |
| Secondaire | estompé | durées, versions, numéros de ligne, gouttières, méta-données, `Next:` |
| Titre | gras | titre de section, nom de tâche en échec, version suivante |

À éviter : bleu et magenta (mal lisibles selon le thème : cargo et Ruff utilisent le bleu vif, mesuré le 2026-12-10), gris « clair » 90-97 pour du texte (invisible en thème clair), fond coloré, 256 couleurs, RVB. Les captures sont faites avec deux palettes de terminal usuelles (sombre et clair, `screens/*.light.png`) : la hiérarchie reste lisible dans les deux.

La couleur n'est pas le seul porteur de sens : si tout est monochrome (`NO_COLOR`), le texte reste complete (`screens/14-lint-nocolor.png`).

## 3. Symbols

| Sens | Unicode | Repli ASCII | Couleur |
| --- | --- | --- | --- |
| Succès | `✓` | `ok` | vert |
| Échec | `✗` | `x` | rouge |
| Avertissement | `▲` | `!` | jaune |
| En course | `●` | `*` | cyan |
| En attente | `○` | `.` | estompé |
| Ignoré | `–` | `-` | estompé |
| Flèche de version | `→` | `->` | estompé |
| Séparateur d'info | `·` | `-` | estompé |
| Rail et questions | `┌ │ └ ◇ ◆ ◼ ◻` | `T | - o * [x] [ ]` | rail estompé, question active cyan, répondue verte |

Choix de `▲` plutôt que `⚠` : `⚠` (U+26A0) peut s'afficher en emoji large selon le terminal (non vérifié), ce qui décale l'alignment ; `▲` est celui de @clack/prompts (code lu le 2026-12-10, avec le repli `!`). Aucun emoji dans la sortie.

Chaque symbol fait une cellule de large, ce qui permet de calculer l'alignment sans table de largeurs Unicode.

## 4. Mise en page

- **Largeur** : on lit `COLUMNS`, puis on plafonne à 100 colonnes (minimum 60). Jamais de ligne tronquée en silence : un chemin long déborde plutôt qu'il ne disparaît.
- **Indentation** : 0 pour les titres et résumés, 2 pour les listed et tableaux. Pas de bordures de tableau : colonnes alignées par escapes, en-tête estompé.
- **Alignment** : texte à gauche, durées et nombres à droite, en une même colonne.
- **Durées** : `0ms`, `412ms`, `1.2s`, `1m 04s`. Toujours avec l'unité (comme uv, mesuré).
- **Ligne blanche** entre blocs ; jamais deux de suite.
- **Deux dispositions** (comparées, option `--style`) :
  - *rich* (par défaut) : titre en gras puis méta estompée, corps indenté de 2, résumé sous une ligne blanche (`screens/04-workflow-failed.png`) ;
  - *gutter* : un rail `┌ │ └` autour de la commande, comme clack et Charm (`screens/15-workflow-gutter.png`). Plus décoratif, il coûte 3 colonnes et complique le copier-coller. Retenu pour **les questions interactives seulement** (`cb new`), où il structure un dialogue ; rejeté pour les résultats.
- **Hyperliens OSC 8** : permis sure les chemins et les codes de règle, uniquement si stdout est un terminal qui les gère ; jamais comme seule forme (le chemin et le code restent écrits en clair).

## 5. Anatomie d'un diagnostic

```text
error[eqeqeq]: use `===` instead of `==`
  --> packages/api/src/handler.ts:42:10  (biome)
   │
41 │   const id = req.params.id;
42 │   if (id == "0") {
   │          ^^ loose equality coerces both sides
43 │     return notFound();
   │
   = fix (safe): replace `==` with `===`
       -   if (id == "0") {
       +   if (id === "0") {
   = why: `id` is a string; `==` would also match `0`, `[]` and `false`
```

1. Ligne 1 : `error` ou `warning`, `[règle]`, message d'une ligne, sujet d'abord.
2. Ligne 2 : `--> chemin:ligne:colonne` puis le provider entre parenthèses. Cliquable dans la plupart des terminaux et éditeurs.
3. Extrait : la ligne fautive plus un ou deux voisins ; `^^^` rouge ou jaune sous la cause principale avec une étiquette courte ; `---` cyan pour un lieu lié (« returns a Promise »). Les lignes non contiguës sont séparées par `…`.
4. `= fix (safe|unsafe):` ce que ferait le correctif ; pour un correctif non sûr, la raison. Un mini-diff `-`/`+` est montré pour l'erreur la plus utile et pour tout correctif non sûr.
5. `= why:` seulement si le message ne suffit pas. `= docs:` seulement avec `-v` (le lien est dans le JSON).
6. Pas de regroupement par fichier : l'ordre est celui des chemins, un fichier gardé est contigu.

Sous les diagnostics, un résumé en deux lignes :

```text
✗ 3 errors, 2 warnings in 4 files  · 142 files checked in 0.41s
  fixable: 3 safe, 1 unsafe  · biome 2 · oxlint 2 · ruff 1
Next: cb lint --fix
      cb lint --fix --unsafe   (review the diff first)
```

La distinction correctif sûr / non sûr est cell du résumé de Ruff (mesuré).

## 6. Modes de sortie

| Mode | Déclenchement | Effect |
| --- | --- | --- |
| Normal | défaut | Voir ci-dessus. |
| `-q`, `--quiet` | option | Seulement les échecs, une ligne chacun : `path:line:col: error[rule] message (provider)`. Rien si tout va bien. Pas de progression, pas de `Next:`. |
| `-v`, `--verbose` | option | Ajoute : tableau des providers (version, périmètre, durée, résultat), lien de doc par diagnostic, clé de cache par tâche. |
| `--json` | option | Un seul document JSON sure stdout, rien d'autre (§8). |
| `--json=lines` | option | Un événement JSON par ligne, au fil de l'eau (pour `workflow`). |
| `--color=auto|always|never` | option | Prime sure toute variable d'environment. |
| `--ascii` | option | Symbols ASCII. |
| `--plain` | option | `--color=never --ascii` et aucune mise à jour en place. |

`-v` n'est pas « version » (clig.dev, lu le 2026-12-10, déconseille l'ambiguïté) : la version est `cb --version`.

## 7. NO_COLOR, non-TTY, CI

Ordre de décision pour la couleur (testé sure le prototype le 2026-12-10) :

1. `--color=always|never` explicite.
2. `NO_COLOR` posé et non vide : pas de couleur (no-color.org : n'affecte que la couleur, pas le gras ni le souligné).
3. `CLICOLOR_FORCE` ou `FORCE_COLOR` (sauf `0`) : couleur forcée. **Piège** : la bibliothèque `anstream` 1.0.1 lit `NO_COLOR` et `CLICOLOR_FORCE` mais pas `FORCE_COLOR` (mesuré) ; le prototype l'ajoute à la main.
4. stdout n'est pas un terminal, ou `TERM=dumb` : pas de couleur.
5. Sinon : couleur.

Le caractère de couleur se décide par flux (stdout et stderr séparément).

| Contexte | Couleur | Symbols | Spinner / mise à jour en place | Contenu |
| --- | --- | --- | --- | --- |
| Terminal interactif | oui | Unicode | oui, 4 Hz au plus | Normal |
| Sortie redirigée (`> f`, `\| cat`) | non | Unicode (UTF-8 supposé) | non | Identique ; stderr (progression) séparé |
| `NO_COLOR=1` | non | Unicode | oui | Identique, sans couleur (`screens/14-lint-nocolor.png`) |
| `TERM=dumb`, locale non UTF-8, `--ascii` | selon les règles | ASCII | non | Identique (`screens/16-status-ascii.png`) |
| `CI` posé | non | Unicode | non | Les écrans « vivants » (workflow) passent en flux d'événements, un par ligne, mots à la place des symbols (`screens/05-workflow-ci.png`) |
| `GITHUB_ACTIONS` | non | | non | Ajoute `::group::` autour du journal d'une tâche en échec et une annotation `::error file=,line=,col=::` |

Les écrans statiques (lint, format, deps, release, status) sont **identiques** dans tous les contexts : seuls les écrans vivants changent de forme. À prévoir dans le vrai motor (non fait dans le prototype) : un test qui compare la sortie `NO_COLOR` avec la sortie colorée dont on retire les séquences ANSI ; elles doivent être égales.

Questions interactives : seulement si stdin est un terminal. Sinon `cb new` échoue en code 2 avec une erreur qui donne la commande non interactive complète et, en `--json`, la liste des questions (type, choix, défaut).

## 8. Sortie `--json`

Règles de stabilité :

- Un document par commande, sure stdout seulement ; erreurs et avertissements d'usage restent dans le même document (`ok: false`, `error`), jamais de texte mélangé.
- Envelope commune : `schema` (`cb.<commande>/v1`, versionné), `tool`, `ok`, `exit`. Les champs existants ne changent pas de sens dans une version ; on ajoute, on ne retire pas sans `v2`.
- Clés en `snake_case`, ordre stable (schéma d'abord), durées en `*_ms`, chemins relatifs à la racine du dépôt, lignes et colonnes à partir de 1.
- Pas d'horodatage ni de chemin absolu par défaut : la sortie est reproducible et comparable.
- Toujours un champ `next` (commands suggérées) et, pour un échec, la commande de correction.
- Les diagnostics se projettent sure SARIF 2.1.0 (champ `rule`, `location`, `severity`, `fix`) ; le JSON de `cb` est plus plat et ajoute `fix.safe` et `provider`. Le détail de la correspondence relève du spike 07, non fait ici.

Example (extrait de `cb lint --json`, voir `screens/12-lint-json.png`) :

```json
{
  "schema": "cb.lint/v1",
  "tool": { "name": "cb", "version": "0.0.0" },
  "ok": false,
  "exit": 1,
  "summary": { "errors": 3, "warnings": 2, "files_with_findings": 4, "files_checked": 142,
               "fixable": { "safe": 3, "unsafe": 1 }, "duration_ms": 410 },
  "providers": [ { "name": "biome", "version": "2.6.10", "files": 51, "duration_ms": 210, "findings": 2, "status": "ok" } ],
  "diagnostics": [ {
    "id": "eqeqeq:packages/api/src/handler.ts:42:10",
    "rule": "eqeqeq",
    "severity": "error",
    "message": "use `===` instead of `==`",
    "provider": { "name": "biome", "rule": "suspicious/noDoubleEquals" },
    "location": { "path": "packages/api/src/handler.ts", "line": 42, "column": 10, "end_line": 42, "end_column": 12 },
    "labels": [ { "line": 42, "column": 10, "length": 2, "text": "loose equality coerces both sides", "primary": true } ],
    "fix": { "available": true, "safe": true, "summary": "replace `==` with `===`", "command": "cb lint --fix",
             "edits": [ { "path": "packages/api/src/handler.ts", "line": 42, "old": "  if (id == \"0\") {", "new": "  if (id === \"0\") {" } ] },
    "why": "`id` is a string; `==` would also match `0`, `[]` and `false`",
    "docs": "https://example.test/r/eqeqeq"
  } ],
  "next": [ "cb lint --fix", "cb explain eqeqeq" ]
}
```

Erreur de configuration (`cb.error/v1`) : `error.code`, `kind`, `message`, `why`, `location`, `fix[]` (description + modification exacte), `commands[]`, `docs`. Événements en flux (`--json=lines`) : `run_start`, `task_start`, `task_cached`, `task_end`, `task_skipped`, `run_end`, chacun avec `schema`, `t_ms`, `task`, `detail`.

## 9. Messages d'erreur

Chaque erreur a :

1. un **code** stable `CBK-nnnn` (zone par centaine) ;
2. **quoi** : une ligne, sujet d'abord ;
3. **où** : `--> fichier:ligne:colonne` avec l'extrait quand il existe ;
4. **pourquoi** : la règle ou l'invariant, une ligne (`= why:`) ;
5. **comment corriger** : la modification exacte en `-`/`+` ou la commande ; plusieurs options introduites par « either / or » ;
6. **commande à lancer** (`= try:`) et lien de doc (`= docs:`) ;
7. une ligne de clôture qui dit si quelque chose a été exécuté ou modifié et le code de sortie (`✗ configuration error · nothing was run, no file was changed · exit 2`).

Example complete : `screens/10-config-error.png` (un provider qui ne sait pas faire `--fix`). Pas de « consider » : une commande ou une modification précise, parce que l'agent comme l'humain doit pouvoir l'appliquer sans interpréter.

Codes de sortie : 0 tout va bien ; 1 constants (lint, format, tâche en échec) ; 2 erreur d'usage ou de configuration, rien n'a été exécuté ; réservé : 10/11 pour « mise à jour disponible » (déjà prévu au design de l'ancien dépôt, fichier `design/10-developer-experience.md`).

## 10. Questions interactives

- `┌ cb new`, une question par bloc, `◇` vert pour répondue (réponse estompée dessous), `◆` cyan pour la question active, `◼`/`◻` pour les cases, `→` pour le curseur.
- Chaque question a un défaut ; au plus 6 ; la ligne de fin announce ce qui reste (`then: licence · commit convention · CI`).
- La suggestion de fin donne l'équivalent non interactif (`cb new acme-tools --lang ts,py --yes`).
- Ctrl-C annule proprement, sans écriture partielle (non montré dans le prototype : rendu figé).
- Le rendu figé de `screens/07-new.png` n'est pas une interface réellement interactive : voir `report.md`.

## 11. Pas de décor inutile

- Pas de bannière, pas de logo, pas d'emoji, pas de boîte autour des résultats.
- Pas de « Done! » ni de point d'exclamation. Le résumé donne des nombres.
- Pas de répétition de la commande saisie en tête de sortie ; le titre de section nomme ce que l'écran montre (`Workflow check`, `Release plan`).
- Un avertissement qui ne change pas le résultat reste une ligne ; il n'est jamais mis dans la couleur d'une erreur.
