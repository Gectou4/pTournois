# Système suisse (`swiss`)

À chaque tour, on oppose des participants de bilan proche qui ne se sont pas encore rencontrés. Personne n'est éliminé avant la fin, sauf avec un seuil de défaites.

## Configuration

| Champ | Défaut | Sens |
|---|---|---|
| `rounds` | `ceil(log2(n))` | nombre de tours ; sans valeur choisie, absent de la configuration jusqu'à la génération, faute d'effectif connu ; au plus N / 2 où N est l'effectif arrondi au pair supérieur ; ignoré avec des seuils |
| `wins_to_advance`, `losses_to_eliminate` | absents | seuils, à donner ensemble (CS2 : 3 et 3) |
| `first_round` | `slide` | `slide` : 1–9, 2–10… pour 16 ; `fold` : 1–16, 2–15… |
| `points` | `{win: 2, draw: 1, loss: 0, forfeit: 0}` | entiers |
| `best_of` | ruleset | impair avec des seuils |
| `best_of_decisive` | absent | série des matchs où un camp peut se qualifier ou être éliminé |
| `tie_breakers` | `points, losses, buchholz, head_to_head, game_diff, score_diff` | |

## Appariement

Un tour n'est généré que si toutes les rencontres du précédent sont terminées. Les participants **en course** sont ceux qui n'ont ni abandonné ni atteint un seuil.

1. **Ordre.** Classer les participants en course par points, puis moins de défaites, puis Buchholz, puis seed.
2. **Bye.** Si l'effectif est impair, le dernier de cet ordre parmi ceux qui ont reçu le moins de byes est exempté. Il marque `win`.
3. **Tour 1.** Pour N participants restants : en `slide`, le i-ème joue contre le (i + N/2)-ème ; en `fold`, contre le (N + 1 − i)-ème. Fin.
4. **Tours suivants, paquets.** Grouper par bilan (points, défaites), du meilleur au moins bon. Si un paquet est impair, son dernier participant passe en tête du paquet suivant. Le décalage se propage.
5. **Candidats.** Pour un participant, dans l'ordre : les autres membres de son paquet **du dernier au premier**, puis ceux des paquets suivants, paquet par paquet, du premier au dernier.
6. **Choix.** Parcourir l'ordre global issu des paquets. Le premier participant libre prend son premier candidat libre jamais rencontré. S'il n'en reste aucun, ou si la suite échoue, revenir en arrière et essayer le candidat suivant.
7. **Revanches.** Si aucun appariement complet n'existe sans revanche, recommencer en autorisant une revanche, puis deux, etc. Les adversaires déjà rencontrés se placent après tous les autres candidats.

Le résultat est donc défini sans ambiguïté : **le moins de revanches possible, puis le premier appariement dans l'ordre des candidats**. Une implémentation peut élaguer la recherche (test d'existence d'un couplage parfait) tant qu'elle rend ce résultat. Les matchs sont numérotés dans l'ordre où ils sont formés, le mieux classé en place 1.

## Correction

Un résultat se corrige tant que le tour suivant n'est pas généré (`downstream-started` ensuite).

## Buchholz

Somme des points d'étape **actuels** des adversaires réellement rencontrés, forfaits compris. Un bye n'apporte rien au Buchholz. Il compte comme une victoire dans `points`, mais pas dans `game_diff` ni `score_diff`.

## États et fin

- Sans seuils : terminée après `rounds` tours.
- Avec seuils : terminée quand il n'y a plus personne en course. Un participant est `advanced` à `wins_to_advance` victoires, `eliminated` à `losses_to_eliminate` défaites. Le nul est interdit.
- Tous les qualifiés précèdent les éliminés au classement : 3–0, 3–1, 3–2, puis 2–3, 1–3, 0–3.

## Cas limites

- **Un seul participant en course** (seuils, effectif qui n'est pas une puissance de 2) : il reçoit des byes jusqu'à atteindre un seuil.
- **Nombre de qualifiés** : avec des seuils, il dépend des résultats si l'effectif n'est pas une puissance de 2. La qualification prend alors « tous les `advanced` ».
- **Forfait** : compte comme une défaite ; en double forfait, une défaite pour chacun.
- **Abandon** : le participant n'est plus apparié ; ses points restent dans le Buchholz de ses adversaires.
