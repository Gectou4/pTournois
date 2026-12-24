# 0006 : Une cote Elo entière et symétrique

Statut : accepté, 2026-12-24

## Contexte

Le barème du ladder legacy dépend de nombreux réglages et compte certains frags deux fois. Une cote en virgule flottante peut différer d'un langage à l'autre.

## Décision

Elo seul en v1, avec K = 32 et une cote de départ de 1000. La variation d'un camp est arrondie à l'entier, moitié vers l'extérieur ; l'autre camp reçoit l'opposé. Glicko-2 reste réservé dans le contrat.

## Conséquences

- La somme des cotes est constante, ce qui rend une erreur visible.
- Hors des cas exacts (écart nul ou de 400), aucune valeur ne s'approche assez d'une moitié pour qu'un `double` se trompe.
- Les points legacy deviennent la cote de départ. Les anciens matchs restent consultables avec `rated = false`.
