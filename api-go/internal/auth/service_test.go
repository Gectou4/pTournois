package auth

import (
	"context"
	"errors"
	"net/http"
	"net/netip"
	"os"
	"sync"
	"testing"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

func TestServiceInDatabase(t *testing.T) {
	url := os.Getenv("TEST_DATABASE_URL")
	if url == "" {
		t.Skip("TEST_DATABASE_URL absent : lancer scripts/conformance.sh")
	}
	pool, err := pgxpool.New(t.Context(), url)
	if err != nil {
		t.Fatal(err)
	}
	defer pool.Close()
	t.Run("limites", func(t *testing.T) { testLimits(t, pool) })
	t.Run("mot de passe remplacé", func(t *testing.T) { testReplacedPassword(t, pool) })
	t.Run("réinitialisation pendant un changement", func(t *testing.T) { testResetDuringChange(t, pool) })
}

// testReplacedPassword : un mot de passe vérifié puis remplacé avant l'écriture ne donne plus aucun droit.
func testReplacedPassword(t *testing.T, pool *pgxpool.Pool) {
	const old, stolen = "ancien mot de passe", "mot de passe du voleur"
	service := NewService(db.NewStore(pool), Limits{PerIdentifier: 5, PerIP: 5})
	hash, replaced := hashPassword(old), hashPassword("nouveau mot de passe")
	client := Client{IP: netip.AddrFrom16(db.NewID())}
	password, current := stolen, old
	update := func(ctx context.Context, account uuid.UUID, patch ProfilePatch) error {
		patch.CurrentPassword = &current
		return service.UpdateProfile(ctx, &Identity{Account: account}, patch)
	}
	for name, try := range map[string]func(ctx context.Context, account uuid.UUID, email string) error{
		"connexion": func(ctx context.Context, _ uuid.UUID, email string) error {
			_, _, err := service.Login(ctx, email, old, client)
			return err
		},
		"changement de mot de passe": func(ctx context.Context, account uuid.UUID, _ string) error {
			return update(ctx, account, ProfilePatch{Password: &password})
		},
		"changement de courriel": func(ctx context.Context, account uuid.UUID, email string) error {
			other := "voleur-" + email
			return update(ctx, account, ProfilePatch{Email: &other})
		},
	} {
		t.Run(name, func(t *testing.T) {
			ctx, cancel := context.WithTimeout(t.Context(), 30*time.Second)
			defer cancel()
			account := db.NewID()
			email := account.String() + "@remplace.test"
			if err := service.store.CreateAccount(ctx, db.CreateAccountParams{ID: account, Email: &email, PasswordHash: &hash, Locale: "fr"}); err != nil {
				t.Fatal(err)
			}
			defer func() {
				if _, err := pool.Exec(ctx, "DELETE FROM accounts WHERE id = $1", account); err != nil {
					t.Error(err)
				}
			}()
			tx, err := pool.Begin(ctx)
			if err != nil {
				t.Fatal(err)
			}
			defer func() { _ = tx.Rollback(ctx) }() // sans effet une fois validée
			if err := db.New(tx).SetPassword(ctx, db.SetPasswordParams{ID: account, PasswordHash: replaced}); err != nil {
				t.Fatal(err)
			}
			done := make(chan error, 1)
			go func() { done <- try(ctx, account, email) }()
			// L'ancienne empreinte est lue et vérifiée ; l'écriture attend cette transaction.
			for waiting := false; !waiting; time.Sleep(20 * time.Millisecond) {
				select {
				case err := <-done:
					t.Fatalf("requête finie sans attendre : %v", err)
				default:
				}
				if err := pool.QueryRow(ctx, "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE NOT granted AND $1::int = ANY (pg_blocking_pids(pid)))",
					int32(tx.Conn().PgConn().PID())).Scan(&waiting); err != nil { //nolint:gosec // numéro de processus
					t.Fatal(err)
				}
			}
			if err := tx.Commit(ctx); err != nil {
				t.Fatal(err)
			}
			if refusal := (*problem.Error)(nil); !errors.As(<-done, &refusal) || refusal.Status != http.StatusUnauthorized {
				t.Errorf("attendu 401, reçu %v", refusal)
			}
			row, err := service.store.GetAccount(ctx, account)
			if err != nil {
				t.Fatal(err)
			}
			if *row.PasswordHash != replaced || *row.Email != email {
				t.Error("compte modifié malgré le refus")
			}
			var sessions int
			if err := pool.QueryRow(ctx, "SELECT count(*) FROM sessions WHERE account_id = $1", account).Scan(&sessions); err != nil || sessions != 0 {
				t.Errorf("%d session ouverte (%v)", sessions, err)
			}
		})
	}
	var failures int
	if err := pool.QueryRow(t.Context(), "SELECT count(*) FROM login_failures WHERE ip = $1", client.IP).Scan(&failures); err != nil || failures != 1 {
		t.Errorf("%d échec compté au lieu de 1 (%v)", failures, err)
	}
}

// testResetDuringChange : la réinitialisation attend le changement en cours, puis trouve son code annulé.
func testResetDuringChange(t *testing.T, pool *pgxpool.Pool) {
	ctx, cancel := context.WithTimeout(t.Context(), 30*time.Second)
	defer cancel()
	service := NewService(db.NewStore(pool), Limits{})
	current, password, account := "ancien mot de passe", "nouveau mot de passe", db.NewID()
	email, hash := account.String()+"@croise.test", hashPassword(current)
	if err := service.store.CreateAccount(ctx, db.CreateAccountParams{ID: account, Email: &email, PasswordHash: &hash, Locale: "fr"}); err != nil {
		t.Fatal(err)
	}
	defer func() {
		if _, err := pool.Exec(ctx, "DELETE FROM accounts WHERE id = $1", account); err != nil {
			t.Error(err)
		}
	}()
	code, err := service.CreateReset(ctx, email)
	if err != nil {
		t.Fatal(err)
	}
	tx, err := pool.Begin(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = tx.Rollback(ctx) }() // sans effet une fois validée
	if _, err := tx.Exec(ctx, "LOCK TABLE sessions IN SHARE MODE"); err != nil {
		t.Fatal(err)
	}
	// blocked attend une requête arrêtée par ce processus, et rend le sien.
	blocked := func(by int32) (pid int32) {
		for pid == 0 {
			time.Sleep(20 * time.Millisecond)
			if err := pool.QueryRow(ctx, "SELECT COALESCE(max(pid), 0) FROM pg_locks WHERE NOT granted AND $1::int = ANY (pg_blocking_pids(pid))", by).Scan(&pid); err != nil {
				t.Fatal(err)
			}
		}
		return pid
	}
	changed, reset := make(chan error, 1), make(chan error, 1)
	go func() {
		changed <- service.UpdateProfile(ctx, &Identity{Account: account}, ProfilePatch{Password: &password, CurrentPassword: &current})
	}()
	change := blocked(int32(tx.Conn().PgConn().PID())) //nolint:gosec // numéro de processus
	go func() { reset <- service.ConfirmReset(ctx, code, current) }()
	blocked(change)
	if err := tx.Commit(ctx); err != nil {
		t.Fatal(err)
	}
	if err := <-changed; err != nil {
		t.Errorf("changement : %v", err)
	}
	if err, refusal := <-reset, (*problem.Error)(nil); !errors.As(err, &refusal) || refusal.Status != http.StatusUnprocessableEntity {
		t.Errorf("réinitialisation : attendu 422, reçu %v", err)
	}
}

// testLimits : des essais simultanés ne dépassent pas la limite.
func testLimits(t *testing.T, pool *pgxpool.Pool) {
	const limit, tries = 3, 12
	service := NewService(db.NewStore(pool), Limits{PerIdentifier: limit, PerIP: limit})
	id := db.NewID()
	name := id.String()
	client := Client{IP: netip.AddrFrom16(id)} // une adresse neuve à chaque passage

	statuses := func(try func(context.Context, string) error) map[int]int {
		var lock sync.Mutex
		var group sync.WaitGroup
		seen := map[int]int{}
		for n := range tries {
			group.Go(func() {
				status := http.StatusOK
				if err := try(t.Context(), string(rune('a'+n))); err != nil {
					status = http.StatusInternalServerError
					if refusal := (*problem.Error)(nil); errors.As(err, &refusal) {
						status = refusal.Status
					} else {
						t.Error(err)
					}
				}
				lock.Lock()
				defer lock.Unlock()
				seen[status]++
			})
		}
		group.Wait()
		return seen
	}
	logins := statuses(func(ctx context.Context, _ string) error {
		_, _, err := service.Login(ctx, name, "faux", client)
		return err
	})
	if logins[http.StatusUnauthorized] != limit || logins[http.StatusTooManyRequests] != tries-limit {
		t.Errorf("connexions : %v", logins)
	}
	registrations := statuses(func(ctx context.Context, suffix string) error {
		handle := suffix + name[24:]
		_, _, err := service.Register(ctx, Registration{Email: handle + "@limites.test", Password: "mot de passe", Handle: handle}, client)
		return err
	})
	if registrations[http.StatusOK] != limit || registrations[http.StatusTooManyRequests] != tries-limit {
		t.Errorf("inscriptions : %v", registrations)
	}
	// Fermer les sessions ne remet pas la limite à zéro.
	if _, err := pool.Exec(t.Context(), "DELETE FROM sessions WHERE ip = $1", client.IP); err != nil {
		t.Fatal(err)
	}
	again := func() error {
		_, _, err := service.Register(t.Context(), Registration{Email: "z" + name[24:] + "@limites.test", Password: "mot de passe", Handle: "z" + name[24:]}, client)
		return err
	}
	if refusal := (*problem.Error)(nil); !errors.As(again(), &refusal) || refusal.Status != http.StatusTooManyRequests {
		t.Error("la limite d'inscriptions a oublié les sessions fermées")
	}
	if _, err := pool.Exec(t.Context(), "UPDATE registrations SET created_at = created_at - interval '15 minutes' WHERE ip = $1", client.IP); err != nil {
		t.Fatal(err)
	}
	if err := again(); err != nil {
		t.Errorf("inscription après le délai : %v", err)
	}
}
