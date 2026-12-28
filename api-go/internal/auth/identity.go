// Package auth reconnaît les comptes : sessions, jetons d'API et mots de passe (ADR 0009).
package auth

import "github.com/google/uuid"

type Role string

const (
	Admin            Role = "admin"
	TournamentAdmin  Role = "tournament_admin"
	CommunityManager Role = "community_manager"
)

func (r Role) Valid() bool { return r == Admin || r == TournamentAdmin || r == CommunityManager }

// Identity est l'auteur d'une requête. Nil : visiteur anonyme.
type Identity struct {
	Account  uuid.UUID
	Player   *uuid.UUID
	Role     Role
	CanWrite bool
	Session  *uuid.UUID // nil pour un jeton d'API
}

// Is est vrai si l'auteur a l'un de ces rôles ; un administrateur les a tous.
func (i *Identity) Is(roles ...Role) bool {
	if i == nil {
		return false
	}
	for _, role := range append(roles, Admin) {
		if i.Role == role {
			return true
		}
	}
	return false
}

// Plays est vrai si l'auteur est ce joueur.
func (i *Identity) Plays(player uuid.UUID) bool {
	return i != nil && i.Player != nil && *i.Player == player
}

func (i *Identity) account() *uuid.UUID {
	if i == nil {
		return nil
	}
	return &i.Account
}

// AccountID vaut nil pour un visiteur anonyme.
func AccountID(i *Identity) *uuid.UUID { return i.account() }
