# Inspiration : ce que font les CLI réputées

Date des relevés : 2026-12-10. « Mesuré » = lancé sure cette machine (Linux, 4 cœurs) avec la version indiquée, sortie brute dans `inspiration-captures/`. « Lu » = page web consultée ce jour. « Non vérifié » = connaissance de mémoire ou outil non lancé.

## 1. Relevé par outil

| Outil (version) | Statut | Ce qui est bien fait | Ce qu'on n'en retient pas |
| --- | --- | --- | --- |
| **cargo / rustc** 1.97.0 | mesuré (`cargo-build-error.ansi`) | `error[E0308]: message`, ligne `--> fichier:l:c`, extrait avec gouttière, `---` secondaire et `^^^` principal avec libellé sure la ligne soulignée, `help:` avec le correctif montré (`++++` sous le texte inséré), fin `For more information ... rustc --explain E0308`. Verbe aligné à droite (`Compiling`, `Finished`) sure les lignes de progression. | La gouttière est en bleu vif (`ESC[94m`, mesuré) : illisible sure certain thèmes clairs. |
| **uv** 0.11.32 | mesuré (`uv-add.ansi`, `uv-sync.ansi`) | Aucun en-tête, aucune bannière. Trois lignes : `Resolved 6 packages in 350ms`, `Prepared ... in 78ms`, `Installed ... in 35ms`, puis une liste `+ nom==version`. Temps toujours affichés, avec l'unité. Rien du tout d'autre. | Aucun symbol de statut : le succès se lit à l'absence d'erreur. |
| **Ruff** 0.16.9 | mesuré (`ruff.ansi`) | `F401 [*] message` : le code d'abord, `[*]` = correctif automatique disponible, extrait souligné, `help:` avec un mini-diff. `1 file would be reformatted` pour `format --check` (le diff montre les lignes ajoutées avec `+`). | Gouttière en bleu vif (`ESC[94m`). Le résumé final (`Found 4 errors.` puis `[*] 3 fixable with the --fix option (1 hidden fix can be enabled with the --unsafe-fixes option)`) distingue correctifs sûrs et non sûrs : repris tel quel par `cb`. |
| **Biome** 2.6.10 | mesuré (`biome-lint.ansi`) | Séparateur plein largeur `fichier:l:c règle ━━━━`, lien hypertexte OSC 8 sure le nom de règle (mesuré : `ESC]8;;https://biomejs.dev/...`), étiquette `FIXABLE`, symbols `✖ ⚠ ℹ`, la ligne fautive marquée par `>` dans la gouttière, explication `ℹ` puis `Unsafe fix:` avec diff `-`/`+` et points médians pour les escapes. Résumé final `Checked 1 file in 6ms. Found 1 error.` | Verbeux : chaque diagnostic prend 15 lignes ; le même extrait est répété jusqu'à trois fois pour une erreur de syntax. Fond blanc (`ESC[47m`, 6 occurrences, probablement l'étiquette `FIXABLE`, non vérifié) : fort contraste dans un thème sombre. |
| **Oxlint** 1.97.0 | mesuré (`oxlint.ansi`) | Une ligne par diagnostic quand la sortie n'est pas un terminal : `c.js:3:7: warning eslint(no-unused-vars): ... help: ...`. Greppable. | Cette forme compacte est cell de la sortie redirigée ; cause exacte non vérifiée (option ou détection TTY). |
| **Turborepo** 2.11.14 | mesuré (`turbo-miss.ansi`, `turbo-hit.ansi`) | Préfixe `paquet:tâche:` sure chaque ligne de journal, une ligne `cache miss, executing <hash>` ou `cache hit, replaying logs <hash>` par tâche, bloc final `Tasks: 2 successful, 2 total / Cached: 2 cached, 2 total / Time: 33ms >>> FULL TURBO`. Sure échec : `Failed: b#test` et une ligne `ERROR run failed`. | Le journal complete de chaque tâche réussie est rejoué (bruit) ; pas de symbol par tâche en mode `stream`. Palette large : jaune, vert, cyan, magenta (`ESC[35m`, mesuré). |
| **Bun** 1.4.4 | mesuré (`bun-install.ansi`) | `bun install v1.4.4 (hash)`, liste `+ nom@version`, indication `(v4.6.7 available)` à côté de la ligne, fin `2 packages installed [173.00ms]`. Très court. | Emoji (🔍 🚚 🔒) pendant la progression, dépendants de la police. |
| **gh** 2.89.0 (2026-03-26) | mesuré (`gh-help.txt`, `gh-auth.ansi`) | Aide groupée en `CORE COMMANDS`, `ADDITIONAL COMMANDS`... ; statuts en ASCII (`X`, `-`) quand le terminal ne garantit pas l'Unicode. | Sortie JSON non explorée ici. |
| **pnpm** (installé) | non lancé | Non vérifié : sortie de progression en place (barre) et résumé de paquets ajoutés/retirés. | |
| **Deno**, **Vercel CLI** | non installés | Non vérifié. Pas retenus comme sources. | |
| **@clack/prompts** 1.9.0 (npm, modifié le 2026-11-09) | mesuré en lisant le code installé (`dist/index.mjs`) + README lu | Symbols de la charte : `◆` actif, `◇` répondu, `■` annulé, `▲` avertissement/erreur de saisie, `●` info, `◻ ◼` cases, `┌ │ └` pour le rail ; chaque symbol a un repli ASCII (`*`, `o`, `x`, `!`, `[ ]`, `[+]`, `T`, `|`, `—`). Components : `intro`, `outro`, `text`, `select`, `multiselect`, `confirm`, `spinner`, `taskLog` (sortie d'un sous-processus effacée en cas de succès), `log.info/success/step/warn/error`, `cancel`. | README muet sure le comportement hors TTY : non vérifié. |
| **Charm gum** | lu (README, sans version ni date) | Commands `choose`, `confirm`, `input`, `spin`, `table`, `log`, `style`... ; options de style par variables `GUM_*` ; `confirm` rend le code 0/1 ; `log --structured`. Bubbles et Lip Gloss en dessous. | Pas de mode non interactif décrit sure la page. |
| **miette** (Rust) | lu (README, sans version ni date) | Diagnostic = code + url + aide + étiquettes sure un extrait ; rendu graphique en option (`fancy`) et rendu « narratif » pour lectures d'écran, choisi avec `NO_COLOR`, `CLICOLOR` ou la CI selon le README. | Pas de rendu JSON confirmé dans le README lu. |
| **clig.dev** | lu (sans date de page) | Voir §3. | |
| **no-color.org** | lu (page mise à jour le 2026-12-10) | `NO_COLOR` : variable présente et non vide, quelle que soit sa valeur, = pas de couleur ANSI. Les options et fichiers de configuration de l'utilisateur priment. Ne concerne que la couleur : gras, souligné, italique restent permis. | |

## 2. Motifs récurrents (matrice motif × CLI)

« ● » = observé (mesuré ou lu), « ○ » = non observé, « ? » = non vérifié.

| Motif | cargo | uv | Ruff | Biome | Oxlint | Turbo | Bun | gh | clack | miette |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Extrait de code + soulignement | ● | ○ | ● | ● | ○ | ○ | ○ | ○ | ○ | ● |
| Code de règle / d'erreur en tête | ● | ○ | ● | ● | ● | ○ | ○ | ○ | ○ | ● |
| Correctif proposé montré en diff | ● | ○ | ● | ● | ○ | ○ | ○ | ○ | ○ | ○ |
| Marque « corrigeable automatiquement » | ○ | ○ | ● `[*]` (+ résumé sûr / non sûr) | ● `FIXABLE` | ○ | ○ | ○ | ○ | ○ | ○ |
| Lien vers la doc de la règle | ○ (commande `--explain`) | ○ | ? | ● OSC 8 | ○ | ○ | ○ | ○ | ○ | ● |
| Symbols de statut (✓ ✗ ⚠ ●) | ○ | ○ | ○ | ● | ○ | ○ | ○ | ● (ASCII) | ● | ? |
| Hiérarchie par gras / estompé | ● | ● | ● | ● | ○ | ● | ● | ○ | ● | ● |
| Durées affichées | ● | ● | ○ | ● | ○ | ● | ● | ○ | ○ | ○ |
| Résumé final une ligne | ● | ● | ● | ● | ○ | ● | ● | ○ | ● (`outro`) | ○ |
| Cache hit / miss par tâche | ○ | ○ | ○ | ○ | ○ | ● | ○ | ○ | ○ | ○ |
| Suggestion de prochaine commande | ● (`rustc --explain`) | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ |
| Rail vertical `│` pour les questions | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ● | ○ |
| Repli ASCII | ○ | ○ | ○ | ? | ○ | ○ | ○ | ● | ● | ● (narratif) |
| Sortie compacte hors TTY | ○ | ○ | ? | ○ | ● | ○ | ○ | ? | ? | ● (narratif) |
| Bruit de journaux de tâches réussies masqué | ○ | ● | ○ | ○ | ○ | ○ (rejoue tout) | ● | ○ | ● (`taskLog`) | ○ |

Lecture : aucune CLI n'a tous les motifs. La charte de `cb` assemble : le diagnostic de rustc/Ruff, la sobriété d'uv, le bloc de fin et le cache de Turborepo, le rail de clack pour les questions, le repli ASCII de clack et de gh.

## 3. Pratiques recommandées (clig.dev, lu le 2026-12-10)

- Couleur avec intention, rouge réservé aux erreurs, désactivée si la sortie n'est pas un terminal, si `NO_COLOR` est posé et non vide, si `TERM=dumb` ou avec `--no-color` ; `FORCE_COLOR` pour forcer.
- Pas d'animation si stdout n'est pas un terminal ; invites seulement si stdin est un terminal.
- Répondre en moins de 100 ms ; spinner ou barre pour les opérations longues ; en cas de succès masquer les journaux, en cas d'erreur les montrer.
- Erreurs réécrites pour l'humain avec la marche à suivre ; regrouper les erreurs de même type ; l'information la plus important en fin de sortie ; ne pas écrire de libellés `ERR`/`WARN` par défaut.
- `--json` pour la sortie structurée, `--plain` pour du texte tabulaire stable.
- Suggérer la commande suivante.
- `-q` pour le silence utile aux scripts, `-d` pour le débogage ; éviter `-v` ambigu.

## 4. Pièges relevés au passage

1. **Bleu vif** : cargo et Ruff dessinent la gouttière en `ESC[94m` (mesuré). Selon le thème, c'est peu lisible. Le jeu de `cb` n'emploie ni bleu ni magenta.
2. **Estompé (SGR 2)** : pas rendu par tous les terminaux (non vérifié sure macOS Terminal) ; la hiérarchie ne doit pas dépendre de lui seul.
3. **Emoji** : Bun utilise 🔍 🚚 🔒 ; la largeur d'affichage dépend de la police et casse l'alignment. `cb` n'en met aucun.
4. **`⚠` (U+26A0)** : peut s'afficher en emoji large selon le terminal (non vérifié) ; clack utilise `▲` avec le repli `!`. `cb` fait de même.
5. **Rejeu des journaux** : Turborepo rejoue les journaux des tâches en cache (mesuré, `cache hit, replaying logs`), ce qui noie le résumé ; `cb` ne montre que le journal de la tâche en échec.
