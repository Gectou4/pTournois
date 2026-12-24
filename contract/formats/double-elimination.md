# Double élimination (`double_elimination`)

Deux défaites éliminent. Les perdants de l'arbre principal (`W`) descendent dans le loser bracket (`L`) ; les vainqueurs des deux arbres jouent la grande finale (`F`).

## Configuration

| Champ | Défaut | Sens |
|---|---|---|
| `best_of`, `best_of_overrides` | ruleset | `bracket` vaut `winners`, `losers` ou `final` |
| `grand_final` | `single` | `single` : un match. `reset` : un second si le finaliste venu de `L` gagne le premier |
| `losers_from_round` | 1 | premier tour de `W` dont les perdants sont repêchés |

`losers_from_round > 1` reproduit la **double élimination partielle** du legacy (`looser` plus petit que `winner`) : les perdants des tours précédents sont éliminés dès leur première défaite. Avec k tours dans `W`, la valeur va de 1 à k − 1. La correspondance est `losers_from_round = log2(winner / looser) + 1`.

## Arbre principal

Identique à l'[élimination simple](single-elimination.md) : même ordre des seeds, mêmes byes, avec P ≥ 4.

## Loser bracket

Soit q le tour `losers_from_round`. Le tour q de `W` compte M = P / 2^q matchs. `L` alterne deux sortes de tours :

| Tour de `L` | Nature | Matchs | Places |
|---|---|---|---|
| 1 | entrée | M / 2 | perdants du tour q de `W`, entre eux |
| 2, 4, 6… | majeur | comme le tour précédent | place 1 : perdant descendant de `W` ; place 2 : vainqueur du tour précédent de `L` |
| 3, 5, 7… | mineur | moitié du précédent | vainqueurs des matchs 2k − 1 et 2k |

Le tour majeur 2j reçoit les perdants du tour q + j de `W`. `L` compte 2 × (k − q) tours.

**Croisement des descentes.** Descendre tout droit ferait se retrouver trop tôt deux joueurs qui se sont déjà affrontés. Le perdant du match i d'un tour de `W` à m matchs prend la place d'arrivée `d(i)`, selon le rang de descente j (0 pour le tour q, puis 1, 2, 3…) :

| j modulo 4 | `d(i)`, i de 1 à m | Effet |
|---|---|---|
| 0 | i | tout droit |
| 1 | m + 1 − i | ordre inversé |
| 2 | i + m/2 si i ≤ m/2, sinon i − m/2 | moitiés échangées |
| 3 | m/2 + 1 − i si i ≤ m/2, sinon 3m/2 + 1 − i | chaque moitié inversée |

Si m = 1, `d(1) = 1`. Au tour d'entrée (j = 0), les arrivées 2k − 1 et 2k forment le match k. Aux tours majeurs, l'arrivée k rejoint le match k.

Premier tour de `L` où une revanche devient possible, calculé pour un arbre plein avec `losers_from_round = 1` :

| Participants | Tours de `L` | Règle legacy | Cette règle |
|---|---|---|---|
| 8 | 4 | 3 | 3 |
| 16 | 6 | 4 | 4 |
| 32 | 8 | 4 | **5** |
| 64 | 10 | 4 | **7** |
| 128 | 12 | 4 | **8** |

## Byes

- Un match de `W` gagné par bye n'a pas de perdant : sa place dans `L` est `empty`.
- Un match de `L` à une place vide est un `bye`. À deux places vides, il est `cancelled` et sa sortie est `empty`, propagée de la même façon.

## Grande finale

- `F-R1-M1` : vainqueur de `W` en place 1, vainqueur de `L` en place 2.
- `single` : le vainqueur gagne l'étape, même si l'autre finaliste n'a qu'une défaite. C'est le comportement du legacy.
- `reset` : si la place 2 gagne, `F-R2-M1` est jouée, avec `loser(F-R1-M1)` en place 1 et `winner(F-R1-M1)` en place 2. Sinon elle est `cancelled`.

## Classement

1 et 2 : grande finale. 3 : perdant de la finale de `L`. 4 : perdant du tour précédent de `L`. Ensuite, un palier partagé par tour de `L` en remontant (5–6, 7–8, 9–12, 13–16…), puis les éliminés directs de `W` si `losers_from_round > 1`. `rank` ordonne les ex æquo par seed.

## États et fin

L'étape est terminée quand `F-R1-M1` est `completed` et `F-R2-M1` absente, `cancelled` ou `completed`.

## Cas limites

- **3 participants** : P = 4, un bye dans `W` et un match de `L` gagné par bye.
- **Disqualifié dans `W`** : il descend dans `L` et y perd par forfait, ce qui garde la trace du parcours.
- **Double forfait dans `W`** : la suite de `W` reçoit `empty` ; dans `L`, la place est `empty` aussi. Les deux camps sont classés au palier du tour de `L` qu'ils auraient rejoint.
- **Double forfait en grande finale** : pas de vainqueur, `placement` 2 partagé.
