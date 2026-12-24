# 0005 : Un appariement suisse défini par son résultat

Statut : accepté, 2026-12-24

## Contexte

Les algorithmes suisses usuels dépendent de détails d'implémentation. Trois langages donneraient trois appariements différents.

## Décision

L'appariement est défini comme la première solution dans un ordre de préférence total, avec le moins de revanches possible. Le contrat décrit le résultat attendu et laisse libre la façon de l'obtenir. Voir [swiss.md](../../contract/formats/swiss.md).

## Conséquences

- Jusqu'à 10 participants, le contrôleur compare chaque appariement à une énumération complète.
- Au-delà, seule l'absence de revanche est vérifiée indépendamment, et seulement sans seuils de victoires et de défaites.
- Une recherche naïve est exponentielle. Chaque moteur doit mesurer son temps de calcul sur de grands effectifs.
