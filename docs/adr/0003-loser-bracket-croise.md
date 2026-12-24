# 0003 : Un loser bracket à croisement variable

Statut : accepté, 2026-12-24

## Contexte

Le legacy inverse l'ordre des perdants au premier tour repêché, puis les fait tomber en face, dans le même ordre. À 64 participants, deux joueurs déjà opposés peuvent se retrouver dès le quatrième tour du loser bracket.

## Décision

L'ordre de descente change à chaque tour, selon un cycle de quatre permutations décrit dans [double-elimination.md](../../contract/formats/double-elimination.md).

## Conséquences

- À 64 participants, la première revanche possible recule du tour 4 au tour 7. `contract/vectors/check.py` le vérifie.
- Un tournoi importé garde ses propres liens et ne suit pas ce croisement.
- La grande finale se joue en un match. Le second match (`grand_final: reset`) est une option.
