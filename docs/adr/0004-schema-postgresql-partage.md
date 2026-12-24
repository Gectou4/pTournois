# 0004 : Un seul schéma PostgreSQL, sans migrations par API

Statut : accepté, 2026-12-24

## Contexte

Les API doivent être interchangeables sur la même base. Laisser l'outil de migration de chacune gérer le schéma créerait trois sources de vérité.

## Décision

Le schéma vit dans `contract/db`, en SQL, appliqué par `migrate.sh`. Les énumérations sont en `text` avec `CHECK`, plus simples à faire évoluer qu'un type `ENUM`. Les règlements et configurations de format sont en `jsonb`. Les identifiants sont des UUID v7 générés par l'application.

## Conséquences

- Les ORM lisent le schéma mais ne le modifient pas : leur génération de migrations doit être désactivée.
- La base garantit l'intégrité locale. Les transitions d'état et les capacités restent à la charge des API.
- La forme des colonnes `jsonb` est définie par l'OpenAPI, pas par la base.
