# Poules (`round_robin`)

Chaque participant rencontre tous les autres membres de son groupe, une fois ou en aller-retour. Une seule poule donne un championnat.

## Configuration

| Champ | Défaut | Sens |
|---|---|---|
| `groups` | 1 | nombre de poules |
| `legs` | 1 | 1 = simple, 2 = aller-retour |
| `best_of` | celui du ruleset | pair autorisé |
| `points` | `{win: 3, draw: 1, loss: 0, forfeit: 0}` | barème ; `forfeit` s'applique au camp forfait |
| `tie_breakers` | `points, head_to_head, game_diff, score_diff, wins` | voir [README](README.md#4-classement-et-départage) |
| `on_withdrawal` | `forfeit_remaining` | ou `void_all` |

Le legacy utilise 3/2/1/0 et départage par points puis différence de score. Cette configuration reste exprimable, et l'import l'emploie.

## Génération

1. Répartir les seeds en serpentin.
2. Dans chaque poule, ranger les participants par seed dans une liste `t` de longueur m. Si m est impair, ajouter une place vide à la fin.
3. Il y a m − 1 journées. À chaque journée, le match i (de 1 à m/2) oppose `t[i]` à `t[m + 1 − i]`.
4. Entre deux journées, `t[1]` reste fixe et les autres tournent d'un cran : le dernier passe en position 2.
5. **Côté** : au match 1, `t[1]` est en place 1 aux journées impaires et en place 2 aux journées paires. Aux autres matchs, `t[i]` est en place 1.
6. Un match contre la place vide n'est pas créé : le participant est exempt. Les matchs restants de la journée sont renumérotés à partir de 1.
7. Le retour (`legs = 2`) reprend les mêmes journées, places inversées, numérotées à la suite.

Exemple à 4 : J1 1–4, 2–3 · J2 3–1, 4–2 · J3 1–2, 3–4.

## Classement

- Une exemption ne rapporte rien et ne compte pas comme match joué.
- Une victoire par forfait rapporte `win` et compte le score de forfait dans `game_diff` ; elle ne change pas `score_diff`.
- Le camp forfait compte une défaite et la différence de manches correspondante.
- Un double forfait donne `forfeit` et une défaite aux deux, sans effet sur `game_diff`.
- `void_all` retire toutes les rencontres du participant du calcul ; il est classé dernier.

## États et fin

Toutes les rencontres sont `ready` dès la génération : l'ordre des journées est indicatif. L'étape est terminée quand toutes sont `completed` ou `cancelled`.

## Cas limites

- Poule de 2 : une seule journée.
- Trois ex æquo en triangle (A bat B, B bat C, C bat A) : `head_to_head` ne sépare rien, on passe à `game_diff`.
- Poules de tailles inégales : la comparaison entre groupes se fait par match joué.
