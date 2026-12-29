package httpapi

import (
	"encoding/json"
	"errors"
	"net/http"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Gectou4/pTournois/api-go/internal/auth"
	"github.com/Gectou4/pTournois/api-go/internal/competition"
	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

func (s *Server) getHealth(c *call) (*reply, error) {
	if err := s.store.Ping(c.ctx()); err != nil {
		return nil, errors.Join(problem.New(http.StatusServiceUnavailable, "unavailable", ""), err)
	}
	return ok(map[string]string{"status": "ok", "implementation": "go", "contract_version": s.contract.Version})
}

type accountView struct {
	ID               uuid.UUID `json:"id"`
	Email            *string   `json:"email"`
	Locale           string    `json:"locale"`
	GlobalRole       *string   `json:"global_role"`
	Status           string    `json:"status"`
	SuspensionReason *string   `json:"suspension_reason"`
	CreatedAt        time.Time `json:"created_at"`
}

func viewAccount(row db.Account) accountView {
	return accountView{row.ID, row.Email, row.Locale, row.GlobalRole, row.Status, row.SuspensionReason, row.CreatedAt.UTC()}
}

type profileView struct {
	Account accountView `json:"account"`
	Player  *playerView `json:"player"`
}

func (c *call) profile(account uuid.UUID) (*reply, error) {
	row, err := c.store.GetAccount(c.ctx(), account)
	if err != nil {
		return nil, err
	}
	profile := profileView{Account: viewAccount(row)}
	player, err := c.store.PlayerOfAccount(c.ctx(), account)
	if err == nil {
		view := viewPlayer(player)
		profile.Player = &view
	} else if !errors.Is(err, pgx.ErrNoRows) {
		return nil, err
	}
	return ok(profile)
}

func sessionCookie(secret string) *http.Cookie {
	cookie := &http.Cookie{Name: cookieName, Value: secret, Path: "/", HttpOnly: true, Secure: true, SameSite: http.SameSiteLaxMode}
	if secret == "" {
		cookie.MaxAge = -1
	} else {
		cookie.MaxAge = int(auth.SessionLifetime.Seconds())
		cookie.Expires = time.Now().Add(auth.SessionLifetime)
	}
	return cookie
}

func (s *Server) register(c *call) (*reply, error) {
	var input auth.Registration
	if err := c.body(&input); err != nil {
		return nil, err
	}
	account, session, err := s.auth.Register(c.ctx(), input, c.client())
	if err != nil {
		return nil, err
	}
	response, err := c.profile(account)
	if err != nil {
		return nil, err
	}
	response.status, response.cookie = http.StatusCreated, sessionCookie(session)
	return response, nil
}

func (s *Server) login(c *call) (*reply, error) {
	var input struct {
		Identifier string `json:"identifier"`
		Password   string `json:"password"`
	}
	if err := c.body(&input); err != nil {
		return nil, err
	}
	account, session, err := s.auth.Login(c.ctx(), input.Identifier, input.Password, c.client())
	if err != nil {
		return nil, err
	}
	response, err := c.profile(account)
	if err != nil {
		return nil, err
	}
	response.cookie = sessionCookie(session)
	return response, nil
}

func (s *Server) logout(c *call) (*reply, error) {
	if err := s.auth.Close(c.ctx(), c.me); err != nil {
		return nil, err
	}
	response := &reply{status: http.StatusNoContent}
	if c.me.Session != nil {
		response.cookie = sessionCookie("")
	}
	return response, nil
}

func (s *Server) requestPasswordReset(c *call) (*reply, error) {
	var input struct {
		Email string `json:"email"`
	}
	if err := c.body(&input); err != nil {
		return nil, err
	}
	if err := s.auth.RequestReset(c.ctx(), input.Email); err != nil {
		return nil, err
	}
	return none(http.StatusAccepted)
}

func (s *Server) confirmPasswordReset(c *call) (*reply, error) {
	var input struct {
		Token    string `json:"token"`
		Password string `json:"password"`
	}
	if err := c.body(&input); err != nil {
		return nil, err
	}
	if err := s.auth.ConfirmReset(c.ctx(), input.Token, input.Password); err != nil {
		return nil, err
	}
	return none(http.StatusNoContent)
}

func (s *Server) getMe(c *call) (*reply, error) { return c.profile(c.me.Account) }

func (s *Server) updateMe(c *call) (*reply, error) {
	var input auth.ProfilePatch
	if err := c.body(&input); err != nil {
		return nil, err
	}
	if err := s.auth.UpdateProfile(c.ctx(), c.me, input); err != nil {
		return nil, err
	}
	return c.profile(c.me.Account)
}

type tokenView struct {
	ID         uuid.UUID  `json:"id"`
	Name       string     `json:"name"`
	Scopes     []string   `json:"scopes"`
	CreatedAt  time.Time  `json:"created_at"`
	LastUsedAt *time.Time `json:"last_used_at"`
	ExpiresAt  *time.Time `json:"expires_at"`
}

func viewToken(row db.ApiToken) tokenView {
	return tokenView{row.ID, row.Name, row.Scopes, row.CreatedAt.UTC(), utc(row.LastUsedAt), utc(row.ExpiresAt)}
}

func (s *Server) listTokens(c *call) (*reply, error) {
	rows, err := s.store.ListTokens(c.ctx(), c.me.Account)
	if err != nil {
		return nil, err
	}
	return ok(list[tokenView]{each(rows, viewToken)})
}

func (s *Server) createToken(c *call) (*reply, error) {
	var input struct {
		Name      string     `json:"name"`
		Scopes    []string   `json:"scopes"`
		ExpiresAt *time.Time `json:"expires_at"`
	}
	if err := c.body(&input); err != nil {
		return nil, err
	}
	row, secret, err := s.auth.CreateToken(c.ctx(), c.me, input.Name, input.Scopes, input.ExpiresAt)
	if err != nil {
		return nil, err
	}
	return &reply{status: http.StatusCreated, body: struct {
		tokenView
		Token string `json:"token"`
	}{viewToken(row), secret}}, nil
}

func (s *Server) deleteToken(c *call) (*reply, error) {
	return deleted(s.store.DeleteToken(c.ctx(), db.DeleteTokenParams{ID: c.id("token_id"), AccountID: c.me.Account}))
}

// deleted répond 404 si rien n'a été supprimé.
func deleted(rows int64, err error) (*reply, error) {
	if err != nil {
		return nil, err
	}
	if rows == 0 {
		return nil, problem.NotFound()
	}
	return none(http.StatusNoContent)
}

func (s *Server) listAccounts(c *call) (*reply, error) {
	if err := c.requireRole(auth.CommunityManager); err != nil {
		return nil, err
	}
	if err := c.readQuery(); err != nil {
		return nil, err
	}
	filter := db.ListAccountsParams{Q: c.search(), Rows: c.limit() + 1}
	after, err := c.after(1)
	if err != nil {
		return nil, err
	}
	if after != nil {
		id, err := uuid.Parse(after[0])
		if err != nil {
			return nil, badCursor()
		}
		filter.AfterID = &id
	}
	rows, err := s.store.ListAccounts(c.ctx(), filter)
	if err != nil {
		return nil, err
	}
	return ok(paginate(rows, c.limit(), viewAccount, func(row db.Account) []string { return []string{row.ID.String()} }))
}

func (s *Server) updateAccount(c *call) (*reply, error) {
	if err := c.requireRole(auth.CommunityManager); err != nil {
		return nil, err
	}
	var row db.Account
	err := s.store.Atomic(c.ctx(), func(q *db.Queries) (err error) {
		if row, err = q.LockAccount(c.ctx(), c.id("account_id")); err != nil {
			return competition.NotFound(err)
		}
		var input struct {
			GlobalRole       optional[*string] `json:"global_role"`
			Status           *string           `json:"status"`
			SuspensionReason optional[*string] `json:"suspension_reason"`
		}
		if err := c.body(&input); err != nil {
			return err
		}
		// Un compte qui porte un rôle ne se modifie que par un administrateur.
		if (input.GlobalRole.given || row.GlobalRole != nil) && !c.me.Is(auth.Admin) {
			return problem.Forbidden()
		}
		if input.Status != nil {
			row.Status = *input.Status
		}
		// L'instance ne perd pas ainsi son dernier administrateur.
		role := row.GlobalRole
		input.GlobalRole.apply(&role)
		demoted := role == nil != (row.GlobalRole == nil) || role != nil && *role != *row.GlobalRole
		if row.ID == c.me.Account && (demoted || row.Status == "suspended") {
			return problem.Forbidden()
		}
		if row.Status == "active" {
			if input.SuspensionReason.value != nil {
				return problem.At("/suspension_reason", "Un motif ne vaut que pour un compte suspendu.")
			}
			row.SuspensionReason = nil
		}
		input.SuspensionReason.apply(&row.SuspensionReason)
		row.GlobalRole = role
		row, err = q.UpdateAccount(c.ctx(), db.UpdateAccountParams{
			ID: row.ID, Status: row.Status, SuspensionReason: row.SuspensionReason, GlobalRole: row.GlobalRole,
		})
		if err != nil || row.Status != "suspended" {
			return err
		}
		if err := q.DeleteSessions(c.ctx(), db.DeleteSessionsParams{AccountID: row.ID}); err != nil {
			return err
		}
		return q.DeleteTokens(c.ctx(), row.ID)
	})
	if err != nil {
		return nil, err
	}
	return ok(viewAccount(row))
}

// ── Joueurs ─────────────────────────────────────────────────────────────────

type playerView struct {
	ID           uuid.UUID       `json:"id"`
	Handle       string          `json:"handle"`
	Country      *string         `json:"country"`
	GameAccounts json.RawMessage `json:"game_accounts"`
	HasAccount   bool            `json:"has_account"`
}

func viewPlayer(row db.Player) playerView {
	return playerView{row.ID, row.Handle, row.Country, row.GameAccounts, row.AccountID != nil}
}

type playerRef struct {
	ID     uuid.UUID `json:"id"`
	Handle string    `json:"handle"`
}

func (s *Server) listPlayers(c *call) (*reply, error) {
	if err := c.readQuery(); err != nil {
		return nil, err
	}
	after, id, err := c.afterName()
	if err != nil {
		return nil, err
	}
	rows, err := s.store.ListPlayers(c.ctx(), db.ListPlayersParams{Q: c.search(), After: after, AfterID: id, Rows: c.limit() + 1})
	if err != nil {
		return nil, err
	}
	return ok(paginate(rows, c.limit(),
		func(row db.ListPlayersRow) playerView { return viewPlayer(row.Player) },
		func(row db.ListPlayersRow) []string { return []string{row.Sort, row.Player.ID.String()} }))
}

type playerInput struct {
	Handle       *string           `json:"handle"`
	Country      optional[*string] `json:"country"`
	GameAccounts map[string]string `json:"game_accounts"`
}

func (s *Server) createPlayer(c *call) (*reply, error) {
	if err := c.requireRole(auth.TournamentAdmin, auth.CommunityManager); err != nil {
		return nil, err
	}
	input := playerInput{GameAccounts: map[string]string{}}
	if err := c.body(&input); err != nil {
		return nil, err
	}
	accounts, err := json.Marshal(input.GameAccounts)
	if err != nil {
		return nil, err
	}
	row, err := s.store.CreatePlayer(c.ctx(), db.CreatePlayerParams{ID: db.NewID(), Handle: *input.Handle, Country: input.Country.value, GameAccounts: accounts})
	return created(&reply{body: viewPlayer(row)}, err, "/players/"+row.ID.String())
}

func (s *Server) getPlayer(c *call) (*reply, error) {
	row, err := s.store.GetPlayer(c.ctx(), c.id("player_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	return ok(viewPlayer(row))
}

func (s *Server) updatePlayer(c *call) (*reply, error) {
	var row db.Player
	err := s.store.Atomic(c.ctx(), func(q *db.Queries) (err error) {
		if row, err = q.LockPlayer(c.ctx(), c.id("player_id")); err != nil {
			return competition.NotFound(err)
		}
		if !c.me.Plays(row.ID) {
			if err := c.requireRole(auth.CommunityManager); err != nil {
				return err
			}
		}
		var input playerInput
		if err := json.Unmarshal(row.GameAccounts, &input.GameAccounts); err != nil {
			return err
		}
		// Les comptes de jeu fournis s'ajoutent à ceux déjà connus.
		if err := c.body(&input); err != nil {
			return err
		}
		if input.Handle != nil {
			row.Handle = *input.Handle
		}
		input.Country.apply(&row.Country)
		accounts, err := json.Marshal(input.GameAccounts)
		if err != nil {
			return err
		}
		row, err = q.UpdatePlayer(c.ctx(), db.UpdatePlayerParams{ID: row.ID, Handle: row.Handle, Country: row.Country, GameAccounts: accounts})
		return err
	})
	if err != nil {
		return nil, err
	}
	return ok(viewPlayer(row))
}
