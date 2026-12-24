# 0008 : Des vecteurs produits par un modèle de référence

Statut : accepté, 2026-12-24

## Contexte

Écrire à la main les arbres de 3 à 64 participants serait long et source d'erreurs. Produire les vecteurs avec un des trois moteurs ferait passer ses défauts pour la règle.

## Décision

Un modèle court en Python, sans dépendance, produit les vecteurs. Un second programme les contrôle sans utiliser le premier : propriétés mathématiques, recalcul par une autre méthode et énumération complète quand elle est possible.

## Conséquences

- En cas de désaccord, `contract/formats/` fait foi, puis les vecteurs, puis le modèle.
- Toute évolution d'une règle passe par le document, le modèle et le contrôleur.
- Python sert au contrat seulement, jamais à l'exécution des API.
