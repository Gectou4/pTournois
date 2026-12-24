# Connexion : administrateur
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "admin@conformite.test",
  "password": "conformite-admin"
}
HTTP 200
[Captures]
admin_cookie: cookie "ptournois_session"

# Jeton : administrateur
POST {{base}}/me/tokens
Cookie: ptournois_session={{admin_cookie}}
Content-Type: application/json
{
  "name": "conformité",
  "scopes": [
    "read",
    "write"
  ]
}
HTTP 201
[Captures]
admin: jsonpath "$.token"

# Équipe A
POST {{base}}/teams
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Page {{run}} A",
  "tag": "A"
}
HTTP 201

# Équipe B
POST {{base}}/teams
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Page {{run}} B",
  "tag": "B"
}
HTTP 201

# Équipe C
POST {{base}}/teams
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Page {{run}} C",
  "tag": "C"
}
HTTP 201

# Première page
GET {{base}}/teams
[Query]
q: Page {{run}}
limit: 2
HTTP 200
[Captures]
suite: jsonpath "$.next_cursor"
premier: jsonpath "$.items[0].id"
second: jsonpath "$.items[1].id"
[Asserts]
jsonpath "$.items" count == 2
jsonpath "$.next_cursor" isString

# Dernière page, sans doublon
GET {{base}}/teams
[Query]
q: Page {{run}}
limit: 2
cursor: {{suite}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 1
jsonpath "$.next_cursor" == null
jsonpath "$.items[0].id" != "{{premier}}"
jsonpath "$.items[0].id" != "{{second}}"

# Nom déjà pris, sans tenir compte de la casse
POST {{base}}/teams
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "PAGE {{run}} a",
  "tag": "A"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "already-exists"
