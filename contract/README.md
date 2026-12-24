# Contrat commun

Source de vérité partagée par les trois API et le front.

| Chemin | Contenu |
|---|---|
| [domain.md](domain.md) | vocabulaire, états, droits et correspondance avec le legacy |
| [formats/](formats/README.md) | règles des six formats |
| [openapi.yaml](openapi.yaml) | API HTTP (OpenAPI 3.1) |
| [db/](db/README.md) | schéma PostgreSQL, migrations et données de base |
| [vectors/](vectors/README.md) | cas de test JSON des moteurs de formats |
| [conformance/](conformance/README.md) | tests HTTP joués contre chaque API |

En cas de contradiction, `domain.md` et `formats/` font foi. Les choix structurants sont expliqués dans [docs/adr](../docs/adr/README.md).

Valider l'OpenAPI, depuis `contract/` :

```powershell
npx -y @redocly/cli@2 lint openapi.yaml
```
