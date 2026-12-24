# 0002 : Des places à source explicite

Statut : accepté, 2026-12-24

## Contexte

phpTournois retrouve le match suivant par calcul sur `(type, finale, numero)`. La règle est dispersée dans le code, invisible en base et propre à un seul format d'arbre.

## Décision

À la génération, chaque place enregistre d'où vient son occupant : `seed`, `winner`, `loser`, `entry` ou `empty`. La base impose qu'une issue alimente au plus une place.

## Conséquences

- Avancer un arbre revient à suivre un lien. L'API et le front dessinent l'arbre sans connaître le format.
- L'import traduit la numérotation legacy en liens (`tools/legacy-import/src/Bracket.php`).
- Un arbre est créé en entier dès le départ, byes compris.
