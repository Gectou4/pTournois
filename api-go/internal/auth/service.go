package auth

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"errors"
	"log/slog"
	"net/http"
	"net/netip"
	"strconv"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

const (
	SessionLifetime = 30 * 24 * time.Hour
	resetLifetime   = 24 * time.Hour
	window          = 15 // minutes, pour compter les essais
)

// Limits borne les essais de connexion et les inscriptions, par quart d'heure.
type Limits struct{ PerIdentifier, PerIP int }

type Service struct {
	store  *db.Store
	limits Limits
}

func NewService(store *db.Store, limits Limits) *Service { return &Service{store, limits} }

// Client est l'origine d'une connexion.
type Client struct {
	IP        netip.Addr
	UserAgent string
}

func newSecret() string {
	secret := make([]byte, 32)
	_, _ = rand.Read(secret) // ne rend jamais d'erreur
	return base64.RawURLEncoding.EncodeToString(secret)
}

// digest : la base ne garde jamais un secret en clair.
func digest(secret string) []byte {
	sum := sha256.Sum256([]byte(secret))
	return sum[:]
}

func refused() error {
	return problem.New(http.StatusUnauthorized, "invalid-credentials", "")
}

func limited(seconds int) error {
	e := problem.New(http.StatusTooManyRequests, "rate-limited", "")
	e.Header = map[string]string{"Retry-After": strconv.Itoa(max(1, seconds))}
	return e
}

// ── Reconnaissance ──────────────────────────────────────────────────────────

// FromSession rend nil si la session est inconnue ou expirée.
func (s *Service) FromSession(ctx context.Context, secret string) (*Identity, error) {
	row, err := s.store.SessionIdentity(ctx, digest(secret))
	if errors.Is(err, pgx.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	identity := &Identity{Account: row.AccountID, Player: row.PlayerID, CanWrite: true, Session: &row.ID}
	if row.GlobalRole != nil {
		identity.Role = Role(*row.GlobalRole)
	}
	if row.Stale {
		err = s.store.TouchSession(ctx, row.ID)
	}
	return identity, err
}

// FromToken rend nil si le jeton d'API est inconnu ou expiré.
func (s *Service) FromToken(ctx context.Context, secret string) (*Identity, error) {
	row, err := s.store.TokenIdentity(ctx, digest(secret))
	if errors.Is(err, pgx.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	identity := &Identity{Account: row.AccountID, Player: row.PlayerID, CanWrite: row.CanWrite}
	if row.GlobalRole != nil {
		identity.Role = Role(*row.GlobalRole)
	}
	if row.Stale {
		err = s.store.TouchToken(ctx, row.ID)
	}
	return identity, err
}

// ── Connexion ───────────────────────────────────────────────────────────────

func open(ctx context.Context, q *db.Queries, account uuid.UUID, client Client) (string, error) {
	secret := newSecret()
	agent := []rune(strings.ReplaceAll(strings.ToValidUTF8(client.UserAgent, "?"), "\x00", ""))
	text := string(agent[:min(len(agent), 500)])
	if err := q.CreateSession(ctx, db.CreateSessionParams{
		ID: db.NewID(), AccountID: account, TokenHash: digest(secret), Ip: &client.IP, UserAgent: &text, ExpiresAt: time.Now().Add(SessionLifetime),
	}); err != nil {
		return "", err
	}
	return secret, q.PurgeSessions(ctx, account)
}

type Registration struct {
	Email    string `json:"email"`
	Password string `json:"password"`
	Handle   string `json:"handle"`
	Locale   string `json:"locale"`
}

// Register crée un compte et son joueur, puis ouvre une session.
func (s *Service) Register(ctx context.Context, input Registration, client Client) (account uuid.UUID, session string, err error) {
	// Avant de hacher, puis de nouveau sous verrou.
	if err := s.throttleRegistration(ctx, s.store.Queries, client); err != nil {
		return uuid.Nil, "", err
	}
	if input.Locale == "" {
		input.Locale = "fr"
	}
	account = db.NewID()
	hash := hashPassword(input.Password)
	err = s.store.Atomic(ctx, func(q *db.Queries) error {
		if err := q.LockAttempts(ctx, client.IP); err != nil {
			return err
		}
		if err := s.throttleRegistration(ctx, q, client); err != nil {
			return err
		}
		if err := q.ForgetRegistrations(ctx, window); err != nil {
			return err
		}
		if err := q.RecordRegistration(ctx, client.IP); err != nil {
			return err
		}
		if err := q.CreateAccount(ctx, db.CreateAccountParams{ID: account, Email: &input.Email, PasswordHash: &hash, Locale: input.Locale}); err != nil {
			return err
		}
		if _, err := q.CreatePlayer(ctx, db.CreatePlayerParams{
			ID: db.NewID(), AccountID: &account, Handle: input.Handle, GameAccounts: []byte(`{}`),
		}); err != nil {
			return err
		}
		session, err = open(ctx, q, account, client)
		return err
	})
	return account, session, err
}

// throttleRegistration compte les comptes créés, que leur session soit fermée ou non (ADR 0009).
func (s *Service) throttleRegistration(ctx context.Context, q *db.Queries, client Client) error {
	count, err := q.CountRegistrations(ctx, db.CountRegistrationsParams{Ip: client.IP, Minutes: window})
	if err == nil && count >= s.limits.PerIP {
		err = limited(window * 60)
	}
	return err
}

// Login ouvre une session avec un courriel ou un pseudo.
func (s *Service) Login(ctx context.Context, identifier, password string, client Client) (account uuid.UUID, session string, err error) {
	key := db.RecordLoginFailureParams{Ip: client.IP, Identifier: strings.ToLower(identifier)}
	if err := s.reserve(ctx, key); err != nil {
		return uuid.Nil, "", err
	}
	row, err := s.store.FindLogin(ctx, identifier)
	if err != nil && !errors.Is(err, pgx.ErrNoRows) {
		return uuid.Nil, "", err
	}
	valid, renew := matches(row.PasswordHash, row.PasswordAlgo, password)
	if !valid {
		return uuid.Nil, "", refused()
	}
	if row.Status != "active" {
		if err := s.store.ClearLoginFailures(ctx, db.ClearLoginFailuresParams(key)); err != nil {
			return uuid.Nil, "", err
		}
		return uuid.Nil, "", problem.New(http.StatusForbidden, "account-suspended", "")
	}
	hash := *row.PasswordHash
	if renew {
		hash = hashPassword(password)
	}
	err = s.store.Atomic(ctx, func(q *db.Queries) error {
		if err := hold(ctx, q, row.ID, *row.PasswordHash); err != nil {
			return err
		}
		if err := q.RenewLogin(ctx, db.RenewLoginParams{ID: row.ID, PasswordHash: hash}); err != nil {
			return err
		}
		if err := q.ClearLoginFailures(ctx, db.ClearLoginFailuresParams(key)); err != nil {
			return err
		}
		session, err = open(ctx, q, row.ID, client)
		return err
	})
	return row.ID, session, err
}

// hold verrouille le compte, et refuse si le mot de passe a été remplacé depuis sa vérification.
func hold(ctx context.Context, q *db.Queries, account uuid.UUID, verified string) error {
	_, err := q.HoldPassword(ctx, db.HoldPasswordParams{ID: account, PasswordHash: verified})
	if errors.Is(err, pgx.ErrNoRows) {
		return refused()
	}
	return err
}

func matches(hash, algorithm *string, password string) (valid, renew bool) {
	if hash == nil || algorithm == nil {
		_, _ = verify(password, dummy, "argon2id")
		return false, false
	}
	return verify(password, *hash, *algorithm)
}

// reserve compte l'essai comme un échec avant de vérifier le mot de passe ; un succès l'efface.
func (s *Service) reserve(ctx context.Context, key db.RecordLoginFailureParams) error {
	return s.store.Atomic(ctx, func(q *db.Queries) error {
		if err := q.LockAttempts(ctx, key.Ip); err != nil {
			return err
		}
		if err := q.PurgeLoginFailures(ctx, key.Ip); err != nil {
			return err
		}
		row, err := q.CountLoginFailures(ctx, db.CountLoginFailuresParams{Ip: key.Ip, Identifier: key.Identifier, Minutes: window})
		if err != nil {
			return err
		}
		if row.Same >= s.limits.PerIdentifier || row.Total >= s.limits.PerIP {
			return limited(row.Wait)
		}
		return q.RecordLoginFailure(ctx, key)
	})
}

// Close ferme la session de l'auteur ; un jeton d'API n'en a pas.
func (s *Service) Close(ctx context.Context, me *Identity) error {
	if me.Session == nil {
		return nil
	}
	return s.store.DeleteSession(ctx, *me.Session)
}

// ── Profil ──────────────────────────────────────────────────────────────────

type ProfilePatch struct {
	Email           *string `json:"email"`
	Locale          *string `json:"locale"`
	Password        *string `json:"password"`
	CurrentPassword *string `json:"current_password"`
}

// UpdateProfile demande le mot de passe actuel pour changer de courriel ou de mot de passe.
func (s *Service) UpdateProfile(ctx context.Context, me *Identity, patch ProfilePatch) error {
	var verified *string
	if patch.Password != nil || patch.Email != nil {
		if patch.CurrentPassword == nil {
			return problem.At("/current_password", "Champ obligatoire.")
		}
		row, err := s.store.GetAccount(ctx, me.Account)
		if err != nil {
			return err
		}
		if valid, _ := matches(row.PasswordHash, row.PasswordAlgo, *patch.CurrentPassword); !valid {
			return refused()
		}
		verified = row.PasswordHash
	}
	var hash string
	if patch.Password != nil {
		hash = hashPassword(*patch.Password)
	}
	return s.store.Atomic(ctx, func(q *db.Queries) error {
		if verified != nil {
			if err := hold(ctx, q, me.Account, *verified); err != nil {
				return err
			}
		}
		if patch.Email != nil || patch.Locale != nil {
			if err := q.UpdateProfile(ctx, db.UpdateProfileParams{ID: me.Account, Email: patch.Email, Locale: patch.Locale}); err != nil {
				return err
			}
		}
		if patch.Password == nil {
			return nil
		}
		return replacePassword(ctx, q, me.Account, hash, me.Session)
	})
}

// replacePassword ferme les autres sessions et annule les codes de réinitialisation.
func replacePassword(ctx context.Context, q *db.Queries, account uuid.UUID, hash string, session *uuid.UUID) error {
	if err := q.SetPassword(ctx, db.SetPasswordParams{ID: account, PasswordHash: hash}); err != nil {
		return err
	}
	if err := q.DeleteSessions(ctx, db.DeleteSessionsParams{AccountID: account, Except: session}); err != nil {
		return err
	}
	return q.VoidPasswordResets(ctx, account)
}

// CreateToken rend le jeton et son secret, qui ne sera plus jamais montré.
func (s *Service) CreateToken(ctx context.Context, me *Identity, name string, scopes []string, expires *time.Time) (db.ApiToken, string, error) {
	secret := newSecret()
	row, err := s.store.CreateToken(ctx, db.CreateTokenParams{
		ID: db.NewID(), AccountID: me.Account, Name: name, TokenHash: digest(secret), Scopes: scopes, ExpiresAt: expires,
	})
	return row, secret, err
}

// ── Mot de passe oublié ─────────────────────────────────────────────────────

// RequestReset prévient l'administrateur, sans révéler au client si le compte existe.
func (s *Service) RequestReset(ctx context.Context, email string) error {
	account, err := s.store.ActiveAccountByEmail(ctx, email)
	if errors.Is(err, pgx.ErrNoRows) {
		return nil
	}
	if err == nil {
		slog.WarnContext(ctx, "Réinitialisation du mot de passe demandée", "compte", account)
	}
	return err
}

// CreateReset rend un code à usage unique ; pgx.ErrNoRows si aucun compte actif n'a ce courriel.
func (s *Service) CreateReset(ctx context.Context, email string) (string, error) {
	account, err := s.store.ActiveAccountByEmail(ctx, email)
	if err != nil {
		return "", err
	}
	secret := newSecret()
	return secret, s.store.Atomic(ctx, func(q *db.Queries) error {
		if err := q.DeletePasswordResets(ctx, account); err != nil {
			return err
		}
		return q.CreatePasswordReset(ctx, db.CreatePasswordResetParams{TokenHash: digest(secret), AccountID: account, ExpiresAt: time.Now().Add(resetLifetime)})
	})
}

// ConfirmReset change le mot de passe, ferme les sessions et révoque les jetons (ADR 0009).
func (s *Service) ConfirmReset(ctx context.Context, secret, password string) error {
	return s.store.Atomic(ctx, func(q *db.Queries) error {
		account, err := q.LockResetAccount(ctx, digest(secret))
		if err == nil {
			_, err = q.UsePasswordReset(ctx, digest(secret))
		}
		if errors.Is(err, pgx.ErrNoRows) {
			return problem.At("/token", "Lien inconnu, déjà utilisé ou expiré.")
		}
		if err != nil {
			return err
		}
		if err := replacePassword(ctx, q, account, hashPassword(password), nil); err != nil {
			return err
		}
		return q.DeleteTokens(ctx, account)
	})
}
