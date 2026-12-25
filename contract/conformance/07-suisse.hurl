# Suisse : tours générés, annulés et classés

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

# Joueur sans compte : p1
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Sp1-{{run}}"
}
HTTP 201
[Captures]
p1_player: jsonpath "$.id"

# Joueur sans compte : p2
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Sp2-{{run}}"
}
HTTP 201
[Captures]
p2_player: jsonpath "$.id"

# Joueur sans compte : p3
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Sp3-{{run}}"
}
HTTP 201
[Captures]
p3_player: jsonpath "$.id"

# Joueur sans compte : p4
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Sp4-{{run}}"
}
HTTP 201
[Captures]
p4_player: jsonpath "$.id"

# Jeu
POST {{base}}/games
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Jeu suisse {{run}}",
  "maps": [
    "Carte A",
    "Carte B",
    "Carte C"
  ],
  "options": []
}
HTTP 201
[Captures]
game: jsonpath "$.id"
map1: jsonpath "$.maps[0].id"
map2: jsonpath "$.maps[1].id"
map3: jsonpath "$.maps[2].id"

# Tournoi
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "suisse {{run}}",
  "slug": "suisse-{{run}}",
  "game_id": "{{game}}",
  "participation": "solo",
  "ruleset": {
    "structure": "duel",
    "roster_size": 1,
    "best_of": 1,
    "decision": "games",
    "result_unit": "score"
  },
  "stages": [
    {
      "name": "Suisse",
      "type": "swiss",
      "config": {
        "rounds": 2
      }
    }
  ]
}
HTTP 201
[Captures]
tournament: jsonpath "$.id"
stage1: jsonpath "$.stages[0].id"

# Tournoi : registration_open
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_open"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_open"

# Participant : p1
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{p1_player}}"
}
HTTP 201
[Captures]
e_p1: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : p2
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{p2_player}}"
}
HTTP 201
[Captures]
e_p2: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : p3
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{p3_player}}"
}
HTTP 201
[Captures]
e_p3: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : p4
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{p4_player}}"
}
HTTP 201
[Captures]
e_p4: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Seeds
PUT {{base}}/tournaments/{{tournament}}/seeds
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "method": "manual",
  "entry_ids": [
    "{{e_p1}}",
    "{{e_p2}}",
    "{{e_p3}}",
    "{{e_p4}}"
  ]
}
HTTP 200
[Asserts]
jsonpath "$.items" count == 4

# Tournoi : registration_closed
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_closed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_closed"

# Tournoi : in_progress
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "in_progress"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "in_progress"

# Rencontres
GET {{base}}/stages/{{stage1}}/matches
Authorization: Bearer {{admin}}
HTTP 200
[Captures]
m1: jsonpath "$.items[0].id"
m2: jsonpath "$.items[1].id"
[Asserts]
jsonpath "$.items" count == 2

# Tour suivant trop tôt
POST {{base}}/stages/{{stage1}}/rounds
Authorization: Bearer {{admin}}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "round-not-complete"

# Résultat : m1
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        1,
        0
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Résultat : m2
PUT {{base}}/matches/{{m2}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        1,
        0
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Deuxième tour
POST {{base}}/stages/{{stage1}}/rounds
Authorization: Bearer {{admin}}
HTTP 201
[Captures]
m3: jsonpath "$.items[0].id"
m4: jsonpath "$.items[1].id"
[Asserts]
jsonpath "$.items" count == 2
jsonpath "$.items[0].round" == 2

# Annuler un tour non commencé
DELETE {{base}}/stages/{{stage1}}/rounds/2
Authorization: Bearer {{admin}}
HTTP 204

# Le tour 1 a commencé
DELETE {{base}}/stages/{{stage1}}/rounds/1
Authorization: Bearer {{admin}}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "invalid-transition"

# Deuxième tour, de nouveau
POST {{base}}/stages/{{stage1}}/rounds
Authorization: Bearer {{admin}}
HTTP 201
[Captures]
m3: jsonpath "$.items[0].id"
m4: jsonpath "$.items[1].id"

# Clore trop tôt
POST {{base}}/stages/{{stage1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "stage-not-complete"

# Résultat : m3
PUT {{base}}/matches/{{m3}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        1,
        0
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Résultat : m4
PUT {{base}}/matches/{{m4}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        1,
        0
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Classement
GET {{base}}/stages/{{stage1}}/standings
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.final" == false
jsonpath "$.groups[0].rows" count == 4
jsonpath "$.groups[0].rows[0].wins" == 2

# Étape 1 : completed
POST {{base}}/stages/{{stage1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Tournoi : completed
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"
