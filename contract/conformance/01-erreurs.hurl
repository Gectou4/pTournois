# Service disponible
GET {{base}}/health
HTTP 200

# Ressource absente
GET {{base}}/tournaments/01990000-0000-7000-8000-000000000000
HTTP 404
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 404
jsonpath "$.code" == "not-found"

# Identifiant mal formé : refusé, sans erreur interne
GET {{base}}/tournaments/pas-un-uuid
HTTP 404
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 404
jsonpath "$.code" == "not-found"

# Écriture sans authentification
POST {{base}}/teams
Content-Type: application/json
{
  "name": "X",
  "tag": "X"
}
HTTP 401
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 401
jsonpath "$.code" == "unauthenticated"

# Limite de page hors bornes
GET {{base}}/games
[Query]
limit: 0
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Curseur illisible
GET {{base}}/games
[Query]
cursor: invalide
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Champ inconnu
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "x-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "X-{{run}}",
  "role": "admin"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"
jsonpath "$.errors[*].pointer" contains "/role"

# Mot de passe trop court
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "y-{{run}}@conformite.test",
  "password": "court",
  "handle": "Y-{{run}}"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"
jsonpath "$.errors[*].pointer" contains "/password"
