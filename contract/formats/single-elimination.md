# Élimination simple (`single_elimination`)

Une défaite élimine. La source de chaque place est explicite.

## Configuration

| Champ | Défaut | Sens |
|---|---|---|
| `best_of`, `best_of_overrides` | ruleset | impair, sauf décision par score cumulé |
| `third_place_match` | `false` | petite finale entre les perdants des demi-finales |
| `stop_at` | 1 | arrête l'arbre quand il reste 1, 2, 4… participants |

## Génération

Soit n participants et P la plus petite puissance de 2 supérieure ou égale à n. L'arbre a log2(P) tours.

**Ordre des seeds.** On part de `[1]`. Tant que la liste a moins de P éléments, avec m = 2 × longueur + 1, chaque seed s est remplacé par `s, m − s`.

| P | Ordre |
|---|---|
| 4 | 1 4 2 3 |
| 8 | 1 8 4 5 2 7 3 6 |
| 16 | 1 16 8 9 4 13 5 12 2 15 7 10 3 14 6 11 |

Le match k du tour 1 oppose les éléments 2k − 1 et 2k. Au tour r > 1, le match k reçoit les vainqueurs des matchs 2k − 1 (place 1) et 2k (place 2) du tour précédent.

Les seeds 1 et 2 ne peuvent se rencontrer qu'en finale, et les quatre premiers qu'en demi-finale. Le legacy oppose les mêmes seeds au premier tour, mais range les matchs autrement (pour 8 : 1–8, 5–4, 3–6, 7–2).

**Byes.** Un seed supérieur à n donne une place `empty`. Le match est aussitôt `completed` avec l'issue `bye` et son vainqueur avance. Les P − n meilleurs seeds sont donc exemptés, et aucun match n'a deux places vides au tour 1.

**Petite finale.** `P-R1-M1` reçoit les perdants des deux demi-finales. Elle demande au moins 4 participants et `stop_at = 1`.

## Classement

| Sortie | `placement` |
|---|---|
| Finale | 1 et 2 |
| Demi-finales | 3 et 4 avec petite finale, sinon 3–4 partagé |
| Quarts | 5–8, et ainsi de suite |

Le `rank` ordonne les ex æquo par seed. `qualifiers` n'accepte qu'un nombre qui tombe sur une limite de palier (1, 2, 4, 8…, ou 3 avec petite finale).

## États et fin

Une rencontre passe à `ready` quand ses deux places sont connues. L'étape est terminée quand la finale, la petite finale éventuelle ou tous les matchs du tour `stop_at` sont `completed`.

## Cas limites

- **Double forfait** : la place suivante devient `empty` et l'adversaire attendu avance par bye. En finale, il n'y a pas de vainqueur : `placement` 2 partagé.
- **Disqualification du vainqueur d'un match terminé** : il reste dans l'arbre et perd par forfait le match suivant. Repêcher l'adversaire demande une correction de résultat.
- n = 2 : une finale seule.
