// Package problem décrit les erreurs rendues au client (RFC 9457), avec les codes stables du contrat.
package problem

import (
	"errors"
	"net/http"

	"github.com/jackc/pgx/v5/pgconn"

	"github.com/Gectou4/pTournois/api-go/internal/engine"
)

type Field struct {
	Pointer string `json:"pointer"`
	Detail  string `json:"detail"`
}

// Error est le corps `application/problem+json` d'une réponse d'erreur.
type Error struct {
	Type   string            `json:"type"`
	Title  string            `json:"title"`
	Status int               `json:"status"`
	Code   string            `json:"code"`
	Detail string            `json:"detail,omitempty"`
	Fields []Field           `json:"errors,omitempty"`
	Header map[string]string `json:"-"`
}

func (e *Error) Error() string {
	if e.Detail != "" {
		return e.Code + " : " + e.Detail
	}
	return e.Code
}

var titles = map[string]string{
	"account-suspended":       "Compte suspendu",
	"already-exists":          "Existe déjà",
	"challenge-already-open":  "Défi déjà ouvert",
	"challenge-limit-reached": "Trop de défis ouverts",
	"downstream-started":      "Une rencontre suivante a commencé",
	"draw-not-allowed":        "Nul interdit",
	"forbidden":               "Droits insuffisants",
	"internal-error":          "Erreur interne",
	"invalid-config":          "Configuration invalide",
	"invalid-credentials":     "Identifiants refusés",
	"invalid-result":          "Résultat invalide",
	"invalid-transition":      "Changement d'état impossible",
	"invitation-required":     "Invitation nécessaire",
	"match-not-ready":         "Rencontre pas prête",
	"method-not-allowed":      "Méthode non prise en charge",
	"not-enough-entries":      "Pas assez de participants",
	"not-found":               "Ressource absente",
	"not-your-turn":           "Ce n'est pas votre tour",
	"origin-not-allowed":      "Origine non autorisée",
	"owner-cannot-leave":      "Le propriétaire ne peut pas partir",
	"player-already-entered":  "Joueur déjà inscrit",
	"rate-limited":            "Trop de tentatives",
	"rating-gap-too-large":    "Écart de cote trop grand",
	"registration-closed":     "Inscriptions fermées",
	"rematch-too-soon":        "Revanche trop rapprochée",
	"round-not-complete":      "Tour en cours",
	"stage-complete":          "Étape terminée",
	"stage-locked":            "Étape verrouillée",
	"stage-not-complete":      "Étape non terminée",
	"stale-version":           "Version dépassée",
	"tournament-locked":       "Tournoi verrouillé",
	"unauthenticated":         "Authentification requise",
	"unavailable":             "Service indisponible",
	"validation-failed":       "Requête invalide",
}

func New(status int, code, detail string) *Error {
	return &Error{Type: "/problems/" + code, Title: titles[code], Status: status, Code: code, Detail: detail}
}

func NotFound() *Error                { return New(http.StatusNotFound, "not-found", "") }
func Forbidden() *Error               { return New(http.StatusForbidden, "forbidden", "") }
func Unauthenticated() *Error         { return New(http.StatusUnauthorized, "unauthenticated", "") }
func Conflict(code string) *Error     { return New(http.StatusConflict, code, "") }
func Transition(detail string) *Error { return New(http.StatusConflict, "invalid-transition", detail) }

// Invalid signale des champs refusés.
func Invalid(fields ...Field) *Error {
	e := New(http.StatusUnprocessableEntity, "validation-failed", "")
	e.Fields = fields
	return e
}

func At(pointer, detail string) *Error { return Invalid(Field{pointer, detail}) }

// From traduit une erreur quelconque ; unexpected est vrai si elle mérite un journal.
func From(err error) (problem *Error, unexpected bool) {
	var known *Error
	if errors.As(err, &known) {
		return known, known.Status >= http.StatusInternalServerError
	}
	var refusal engine.Error
	if errors.As(err, &refusal) {
		switch refusal {
		case engine.ErrInvalidConfig, engine.ErrInvalidResult, engine.ErrDrawNotAllowed:
			return New(http.StatusUnprocessableEntity, string(refusal), ""), false
		}
		return New(http.StatusConflict, string(refusal), ""), false
	}
	var refused *pgconn.PgError
	if errors.As(err, &refused) {
		if refused.Code == "23505" { // unique_violation
			return New(http.StatusConflict, "already-exists", ""), false
		}
		switch refused.Code[:2] {
		case "08", "40", "53", "57":
			return New(http.StatusServiceUnavailable, "unavailable", ""), true
		case "22":
			// Valeur que PostgreSQL ne sait pas représenter, comme une date hors limites.
			return Invalid(), false
		}
	}
	var connection *pgconn.ConnectError
	if errors.As(err, &connection) {
		return New(http.StatusServiceUnavailable, "unavailable", ""), true
	}
	return New(http.StatusInternalServerError, "internal-error", ""), true
}
