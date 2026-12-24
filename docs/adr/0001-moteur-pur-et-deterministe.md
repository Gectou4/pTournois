# 0001 : Un moteur de formats pur et déterministe

Statut : accepté, 2026-12-24

## Contexte

Trois moteurs (PHP, Rust, Go) doivent produire les mêmes arbres, appariements et classements. Un tirage au sort ou une lecture de l'horloge dans le moteur rendrait la comparaison impossible.

## Décision

Le moteur est une bibliothèque sans base de données, sans horloge et sans hasard. Il expose cinq opérations : `generate`, `record`, `standings`, `is_complete` et `qualifiers`. Le seed tranche toute égalité restante. Un tirage au sort se fait hors du moteur, qui reçoit l'ordre obtenu. L'état se reconstruit en rejouant le journal des résultats et des retraits.

## Conséquences

- Les vecteurs JSON suffisent à vérifier l'équivalence des trois moteurs.
- La cote d'un ladder est recalculée en rejouant la saison : une correction coûte plus qu'un simple ajout.
- L'heure limite, l'expiration d'un défi et l'inactivité reçoivent leur date en paramètre.
