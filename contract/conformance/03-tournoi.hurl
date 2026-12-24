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

# Inscription : joueur 1
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "j1-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "J1-{{run}}"
}
HTTP 201
[Captures]
j1_cookie: cookie "ptournois_session"
j1_player: jsonpath "$.player.id"

# Jeton : joueur 1
POST {{base}}/me/tokens
Cookie: ptournois_session={{j1_cookie}}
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
j1: jsonpath "$.token"

# Inscription : joueur 2
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "j2-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "J2-{{run}}"
}
HTTP 201
[Captures]
j2_cookie: cookie "ptournois_session"
j2_player: jsonpath "$.player.id"

# Jeton : joueur 2
POST {{base}}/me/tokens
Cookie: ptournois_session={{j2_cookie}}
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
j2: jsonpath "$.token"

# Inscription : joueur 3
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "j3-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "J3-{{run}}"
}
HTTP 201
[Captures]
j3_cookie: cookie "ptournois_session"
j3_player: jsonpath "$.player.id"

# Jeton : joueur 3
POST {{base}}/me/tokens
Cookie: ptournois_session={{j3_cookie}}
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
j3: jsonpath "$.token"

# Inscription : joueur 4
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "j4-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "J4-{{run}}"
}
HTTP 201
[Captures]
j4_cookie: cookie "ptournois_session"
j4_player: jsonpath "$.player.id"

# Jeton : joueur 4
POST {{base}}/me/tokens
Cookie: ptournois_session={{j4_cookie}}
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
j4: jsonpath "$.token"

# Catalogue réservé à l'administrateur
POST {{base}}/games
Authorization: Bearer {{j1}}
Content-Type: application/json
{
  "name": "Jeu {{run}}",
  "maps": [],
  "options": []
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Jeu
POST {{base}}/games
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Jeu {{run}}",
  "maps": [
    "Carte A",
    "Carte B"
  ],
  "options": []
}
HTTP 201
[Captures]
game: jsonpath "$.id"
[Asserts]
header "Location" exists
jsonpath "$.maps" count == 2

# Configuration de format invalide
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Non",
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
        "wins_to_advance": 3
      }
    }
  ]
}
HTTP 422
[Asserts]
jsonpath "$.code" matches "^(validation-failed|invalid-config)$"

# Tournoi en brouillon
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Coupe {{run}}",
  "slug": "coupe-{{run}}",
  "game_id": "{{game}}",
  "participation": "solo",
  "registration_mode": "open",
  "ruleset": {
    "structure": "duel",
    "roster_size": 1,
    "best_of": 1,
    "decision": "games",
    "result_unit": "score",
    "confirmation": "opponent"
  },
  "stages": [
    {
      "name": "Finales",
      "type": "single_elimination",
      "config": {
        "best_of": 1
      }
    }
  ]
}
HTTP 201
[Captures]
tournament: jsonpath "$.id"
stage: jsonpath "$.stages[0].id"
etag: header "ETag"
[Asserts]
header "Location" exists
jsonpath "$.state" == "draft"

# Adresse déjà prise
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Bis",
  "slug": "coupe-{{run}}",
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
      "name": "F",
      "type": "single_elimination"
    }
  ]
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "already-exists"

# Brouillon invisible du public
GET {{base}}/tournaments/{{tournament}}
HTTP 404
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 404
jsonpath "$.code" == "not-found"

# Modification avec la version lue
PATCH {{base}}/tournaments/{{tournament}}
Authorization: Bearer {{admin}}
If-Match: {{etag}}
Content-Type: application/merge-patch+json
{
  "capacity": 4
}
HTTP 200
[Asserts]
jsonpath "$.capacity" == 4
header "ETag" != "{{etag}}"

# Version dépassée
PATCH {{base}}/tournaments/{{tournament}}
Authorization: Bearer {{admin}}
If-Match: {{etag}}
Content-Type: application/merge-patch+json
{
  "capacity": 8
}
HTTP 412
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 412
jsonpath "$.code" == "stale-version"

# Transition impossible
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "invalid-transition"

# Un joueur ne pilote pas le tournoi
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{j1}}
Content-Type: application/json
{
  "to": "registration_open"
}
HTTP *
[Asserts]
status >= 403
status <= 404

# Inscriptions fermées
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{j1_player}}"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "registration-closed"

# Ouverture
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_open"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_open"

# Participant 1
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{j1}}
Content-Type: application/json
{
  "player_id": "{{j1_player}}"
}
HTTP 201
[Captures]
e1: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant 2
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{j2}}
Content-Type: application/json
{
  "player_id": "{{j2_player}}"
}
HTTP 201
[Captures]
e2: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant 3
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{j3}}
Content-Type: application/json
{
  "player_id": "{{j3_player}}"
}
HTTP 201
[Captures]
e3: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant 4
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{j4}}
Content-Type: application/json
{
  "player_id": "{{j4_player}}"
}
HTTP 201
[Captures]
e4: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Double inscription
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{j1}}
Content-Type: application/json
{
  "player_id": "{{j1_player}}"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "player-already-entered"

# Inscrire quelqu'un d'autre
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{j1}}
Content-Type: application/json
{
  "player_id": "{{j2_player}}"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Fermeture
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_closed"
}
HTTP 200

# Seeds
PUT {{base}}/tournaments/{{tournament}}/seeds
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "method": "manual",
  "entry_ids": [
    "{{e1}}",
    "{{e2}}",
    "{{e3}}",
    "{{e4}}"
  ]
}
HTTP 200
[Asserts]
jsonpath "$.items[0].entry.id" == "{{e1}}"
jsonpath "$.items[3].seed" == 4

# Démarrage
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "in_progress"
}
HTTP 200
[Asserts]
jsonpath "$.stages[0].state" == "ready"

# Règlement figé
PATCH {{base}}/tournaments/{{tournament}}
Authorization: Bearer {{admin}}
Content-Type: application/merge-patch+json
{
  "participation": "team"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "tournament-locked"

# Arbre de 4, lisible par tous
GET {{base}}/stages/{{stage}}/matches
[Query]
limit: 200
HTTP 200
[Captures]
m1: jsonpath "$.items[0].id"
m2: jsonpath "$.items[1].id"
m3: jsonpath "$.items[2].id"
[Asserts]
jsonpath "$.items" count == 3
jsonpath "$.next_cursor" == null
jsonpath "$.items[0].key" == "W-R1-M1"
jsonpath "$.items[0].slots[0].entry.id" == "{{e1}}"
jsonpath "$.items[0].slots[1].entry.id" == "{{e4}}"
jsonpath "$.items[1].slots[0].entry.id" == "{{e2}}"
jsonpath "$.items[1].slots[1].entry.id" == "{{e3}}"
jsonpath "$.items[2].state" == "pending"
jsonpath "$.items[2].slots[0].source.type" == "winner"
jsonpath "$.items[2].slots[0].source.match_key" == "W-R1-M1"
jsonpath "$.items[2].slots[0].entry" == null

# Finale pas encore prête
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
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "match-not-ready"

# Lancement
POST {{base}}/matches/{{m1}}/start
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.state" == "live"

# Un tiers ne déclare pas de score
POST {{base}}/matches/{{m1}}/reports
Authorization: Bearer {{j2}}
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
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Le nul est refusé en arbre
POST {{base}}/matches/{{m1}}/reports
Authorization: Bearer {{j1}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        5,
        5
      ]
    }
  ]
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "draw-not-allowed"

# Premier score
POST {{base}}/matches/{{m1}}/reports
Authorization: Bearer {{j1}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        10,
        7
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "reported"

# Score différent : litige
POST {{base}}/matches/{{m1}}/reports
Authorization: Bearer {{j4}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        7,
        10
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "disputed"

# Arbitrage réservé
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{j4}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        7,
        10
      ]
    }
  ]
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Décision de l'arbitre
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        10,
        7
      ]
    }
  ],
  "reason": "Captures d'écran"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"
jsonpath "$.outcome" == "played"
jsonpath "$.slots[0].result" == "win"
jsonpath "$.slots[0].score" == 1

# Correction sans motif
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        7,
        10
      ]
    }
  ]
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Forfait
PUT {{base}}/matches/{{m2}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "forfeits": [
    1
  ]
}
HTTP 200
[Asserts]
jsonpath "$.outcome" == "forfeit"
jsonpath "$.slots[0].forfeited" == true
jsonpath "$.slots[1].result" == "win"

# Finale remplie
GET {{base}}/matches/{{m3}}
HTTP 200
[Asserts]
jsonpath "$.state" == "ready"
jsonpath "$.slots[0].entry.id" == "{{e1}}"
jsonpath "$.slots[1].entry.id" == "{{e3}}"

# Classement provisoire
GET {{base}}/stages/{{stage}}/standings
HTTP 200
[Asserts]
jsonpath "$.final" == false

# Clore trop tôt
POST {{base}}/stages/{{stage}}/transitions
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

# Finale lancée
POST {{base}}/matches/{{m3}}/start
Authorization: Bearer {{admin}}
HTTP 200

# Correction impossible en amont
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        7,
        10
      ]
    }
  ],
  "reason": "Erreur"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "downstream-started"

# Score du premier camp
POST {{base}}/matches/{{m3}}/reports
Authorization: Bearer {{j1}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        3,
        8
      ]
    }
  ]
}
HTTP 200

# Même score de l'autre camp : terminé
POST {{base}}/matches/{{m3}}/reports
Authorization: Bearer {{j3}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        3,
        8
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"
jsonpath "$.slots[1].result" == "win"

# Clôture de l'étape
POST {{base}}/stages/{{stage}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Classement final
GET {{base}}/stages/{{stage}}/standings
HTTP 200
[Asserts]
jsonpath "$.final" == true
jsonpath "$.groups[0].rows[0].entry.id" == "{{e3}}"
jsonpath "$.groups[0].rows[1].entry.id" == "{{e1}}"
jsonpath "$.groups[0].rows[2].entry.id" == "{{e2}}"
jsonpath "$.groups[0].rows[3].entry.id" == "{{e4}}"
jsonpath "$.groups[0].rows[2].placement.from" == 3
jsonpath "$.groups[0].rows[2].placement.to" == 4

# Fin du tournoi
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"
jsonpath "$.completed_at" != null

# Vainqueur
GET {{base}}/entries/{{e3}}
HTTP 200
[Asserts]
jsonpath "$.final_rank" == 1

# Seul un brouillon se supprime
DELETE {{base}}/tournaments/{{tournament}}
Authorization: Bearer {{admin}}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "tournament-locked"
