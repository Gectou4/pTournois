# Formats de compétition

> Statut : **validé le 2026-12-24**.

Un fichier par type d'étape :

| `type` | Fichier | Fin naturelle | Nul possible |
|---|---|---|---|
| `round_robin` | [round-robin.md](round-robin.md) | oui | oui |
| `single_elimination` | [single-elimination.md](single-elimination.md) | oui | non |
| `double_elimination` | [double-elimination.md](double-elimination.md) | oui | non |
| `swiss` | [swiss.md](swiss.md) | oui | selon la configuration |
| `ffa_points` | [ffa-points.md](ffa-points.md) | oui | ex æquo possibles |
| `ladder` | [ladder.md](ladder.md) | non | oui |

## 1. Contrat commun du moteur

Une étape est une fonction pure de trois entrées : sa **configuration**, ses **participants ordonnés par seed** et le **journal ordonné des résultats**. Chaque langage exprime ces cinq opérations à sa façon :

| Opération | Entrée | Sortie |
|---|---|---|
| `generate` | configuration, seeds, résultats acquis | rencontres à créer. Poules et arbres rendent tout au premier appel ; suisse et FFA rendent un tour à la fois ; ladder ne rend jamais rien |
| `record` | état, résultat d'une rencontre ou retrait d'un participant | rencontres modifiées (places remplies, byes avancés), ou une erreur |
| `standings` | état | classement complet et ordonné |
| `is_complete` | état | booléen |
| `qualifiers` | état, règle | liste ordonnée des qualifiés |

`qualifiers` échoue si l'étape n'est pas terminée. Les erreurs communes sont `invalid-config`, `not-enough-entries`, `match-not-ready`, `invalid-result`, `draw-not-allowed`, `downstream-started`, `round-not-complete`, `stage-complete` et `stage-not-complete`. Une opération refusée ne change pas l'état.

Le journal contient aussi les **retraits** (abandon ou disqualification). Les rencontres terminées au moment du retrait restent acquises. Enregistrer à nouveau le résultat d'une rencontre le corrige ; c'est refusé (`downstream-started`) en arbre si une rencontre en aval a déjà un résultat, et en suisse ou en FFA si le tour suivant est généré.

## 2. Identité et ordre des rencontres

Une rencontre se désigne dans son étape par une clé stable, que les vecteurs de test utilisent :

| Clé | Rencontre |
|---|---|
| `G2-R3-M1` | poule 2, journée 3, match 1 |
| `W-R1-M4` | arbre principal, tour 1, match 4 |
| `L-R2-M1` | loser bracket, tour 2, match 1 |
| `F-R1-M1`, `F-R2-M1` | grande finale et son reset |
| `P-R1-M1` | petite finale |
| `S-R3-M5` | suisse, tour 3, match 5 |
| `H-R2-M3` | FFA, tour 2, heat 3 |
| `D-M12` | ladder, 12e rencontre créée ; l'ordre de validation est un numéro à part |

Tours et matchs commencent à 1. `generate` rend les rencontres par groupe, puis tour, puis match.

## 3. Seeds

- Les seeds d'une étape vont de 1 à n, sans trou ni doublon.
- La première étape les reçoit de l'organisateur : ordre manuel, cote, ou tirage. Le tirage a lieu **hors du moteur** et l'ordre obtenu est enregistré.
- **Répartition en serpentin** de n seeds dans g groupes : les seeds sont distribués par rangées de g, de gauche à droite puis de droite à gauche. Pour 8 seeds et 2 groupes : {1, 4, 5, 8} et {2, 3, 6, 7}. Les tailles diffèrent d'au plus 1.

## 4. Classement et départage

`tie_breakers` est une liste ordonnée de critères. L'algorithme est le même pour toutes les étapes :

1. Partir d'un seul bloc contenant tous les participants.
2. Appliquer le premier critère au bloc : il le découpe en sous-blocs de valeur égale, du meilleur au moins bon.
3. Appliquer les critères suivants à chaque sous-bloc d'au moins deux participants.
4. Le critère `seed` est toujours ajouté à la fin : l'ordre est donc total.

| Critère | Valeur (plus grand = meilleur, sauf mention) |
|---|---|
| `points` | points de l'étape |
| `head_to_head` | points obtenus dans les seules rencontres **entre membres du bloc** |
| `game_diff` | manches gagnées − manches perdues |
| `score_diff` | somme des scores pour − contre ; signe inversé avec `result_unit` = `time` ou `placement`, où le plus petit gagne |
| `score_for` | somme des scores pour ; même inversion |
| `wins` | rencontres gagnées |
| `losses` | rencontres perdues (plus petit = meilleur) |
| `buchholz` | somme des points des adversaires rencontrés ([swiss.md](swiss.md)) |
| `countback` | nombre de 1res places, puis de 2es, etc. ([ffa-points.md](ffa-points.md)) |
| `last_game` | place à la dernière course (plus petit = meilleur) |
| `seed` | seed dans l'étape (plus petit = meilleur) |

`head_to_head` : si ce critère découpe un bloc, il est recalculé dans chaque sous-bloc d'au moins deux membres avec les seules rencontres de ce sous-bloc, jusqu'à ne plus rien séparer. On passe alors au critère suivant. Si certains membres du bloc ne se sont pas tous rencontrés (suisse), le critère est ignoré pour ce bloc.

Le `rank` publié est la position dans l'ordre total, à partir de 1. Les arbres publient en plus un `placement` partagé (3–4, 5–8).

## 5. Longueur des séries

`best_of` se règle par étape, puis par exception. La première exception applicable l'emporte :

```json
{ "best_of": 3, "best_of_overrides": [ { "bracket": "final", "best_of": 5 }, { "bracket": "winners", "rounds_from_end": 1, "best_of": 5 } ] }
```

`rounds_from_end: 1` désigne le dernier tour de l'arbre visé. Un arbre n'accepte que des `best_of` impairs, sauf avec `decision = aggregate` ou `games_then_aggregate`.

## 6. Qualification vers l'étape suivante

```json
{ "per_group": 2, "best_next": 0, "avoid_same_group": true }
```

- `per_group` : les N premiers de chaque groupe. Pour une étape à groupe unique, les N premiers du classement.
- `best_next` : M participants de plus, choisis parmi le suivant de chaque groupe (les « meilleurs troisièmes »). M ne dépasse pas le nombre de groupes.
- `avoid_same_group` : évite de rejouer un match de poule au premier tour de l'arbre.

Un suisse à seuils utilise `{ "all_advanced": true }` : tous les participants `advanced`, dans l'ordre du classement.

Un participant retiré n'est pas qualifié. En poules, suisse et FFA, le suivant prend sa place ; en arbre, il n'est pas remplacé.

**Ordre des qualifiés.** On prend tous les premiers de groupe, puis tous les deuxièmes, etc., puis les `best_next`. À rang égal, on compare des groupes de tailles éventuellement différentes : points par match joué, différence de manches par match, différence de score par match, puis numéro de groupe. Les fractions sont comparées par **produit en croix d'entiers**, jamais en virgule flottante.

**Séparation des groupes.** Elle s'applique quand l'étape suivante est un arbre. Pour chaque match du premier tour, par meilleur seed croissant, si les deux participants viennent du même groupe :

1. on essaie d'échanger le moins bien classé avec un participant de même rang de poule, par distance de seed croissante (à distance égale, le seed le plus grand d'abord) ;
2. le premier échange qui laisse les deux matchs concernés sans conflit est retenu ;
3. si aucun ne convient, l'ordre reste inchangé.

## 7. Effectifs

| Type | Minimum | Maximum v1 |
|---|---|---|
| `round_robin` | 2 par groupe | 32 par groupe |
| `single_elimination` | 2 | 256 |
| `double_elimination` | 3 | 128 |
| `swiss` | 4 | 256 |
| `ffa_points` | 2 | 256 |
| `ladder` | 0 | illimité |
