# Manches FFA à points (`ffa_points`)

Plusieurs participants s'affrontent en même temps, dans des **heats**. Chaque course ou partie rapporte des points selon la place. Un tour peut éliminer une partie des participants.

## Configuration

```json
{
  "heat_size": 8,
  "points_table": [10, 8, 6, 5, 4, 3, 2, 1],
  "carry_points": false,
  "rounds": [
    { "games": 5, "advance_per_heat": 4, "best_next": 0 },
    { "games": 7 }
  ]
}
```

| Champ | Défaut | Sens |
|---|---|---|
| `heat_size` | – | effectif maximal d'un heat, au moins 2 ; modifiable par tour |
| `points_table` | – | points de la 1re place, de la 2e… ; décroissante ; 0 au-delà |
| `carry_points` | `false` | reporte les points d'un tour sur l'autre |
| `rounds[].games` | 1 | nombre de courses |
| `rounds[].advance_per_heat`, `best_next` | – | qualifiés vers le tour suivant ; interdits au dernier tour |
| `tie_breakers` | `points, countback, last_game` | |

L'**élimination par paliers** s'écrit avec un heat unique et des tours qui se réduisent : 16, puis 12, 8 et 4 participants.

## Génération

1. Au tour 1, l'ordre est celui des seeds. Ensuite, c'est l'ordre des qualifiés du tour précédent.
2. Nombre de heats : `ceil(effectif / heat_size)`.
3. Répartition en serpentin. Les places d'un heat suivent cet ordre.
4. Le tour suivant est généré quand tous les heats du tour sont terminés.

## Résultat d'une course

Chaque place reçoit un temps, un score ou une position, ou le statut `dnf` (non classé).

- Les places se déduisent des valeurs : le plus petit temps ou le plus grand score gagne.
- À valeur égale, les participants partagent la place **et ses points** ; la place suivante est sautée (1, 1, 3).
- Un `dnf` marque 0 point et se classe après tous les autres.
- Un forfait vaut `dnf` à chaque course restante.

## Classement

- **Dans un heat** : points cumulés sur les courses du heat (et des tours précédents avec `carry_points`), puis `countback`, puis place à la dernière course, puis ordre d'entrée dans le tour.
- **Qualifiés d'un tour** : ordre commun du [README](README.md#6-qualification-vers-létape-suivante), chaque heat jouant le rôle d'un groupe. Les différences de manches et de score sont remplacées par le nombre de premières places.
- **Dans l'étape** : d'abord ceux qui ont atteint le tour le plus avancé. À tour égal, on compare le rang dans le heat, puis les points par course, puis le seed.

`countback` compare le nombre de premières places, puis de deuxièmes, et ainsi de suite. Une course `dnf` n'y compte pas.

Vers une étape suivante, `per_group: N` prend les N premiers du classement de l'étape ; `best_next` n'a pas de sens ici.

## Coop contre le jeu

Chaque groupe est un participant et joue la même épreuve séparément. On utilise un seul tour avec `structure = score_attack`. `countback` ordonne tout le monde, même avec un barème réduit à la première place. Un heat réunit tous les groupes comparés : il n'y a pas d'interaction entre eux, seulement un classement.

## États et fin

Un heat est `completed` quand toutes ses courses ont un résultat pour chaque place. L'étape est terminée à la fin du dernier tour, ou plus tôt si un tour ne laisse aucun qualifié (tous retirés).

## Cas limites

- Effectif inférieur à `advance_per_heat` dans un heat : tout le heat passe.
- Heats de tailles inégales : l'écart est d'au plus 1. Les qualifiés se comparent par course jouée.
- Tous `dnf` : 0 point chacun, départage par ordre d'entrée.
