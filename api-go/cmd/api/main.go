// Commande api : l'API Go de pTournois et ses outils d'administration.
package main

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/signal"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/Gectou4/pTournois/api-go/internal/auth"
	"github.com/Gectou4/pTournois/api-go/internal/competition"
	"github.com/Gectou4/pTournois/api-go/internal/contract"
	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/httpapi"
)

const usage = `Usage :
  api serve                         sert l'API (par défaut)
  api healthcheck                   vérifie que l'API locale répond
  api grant-role <courriel> [rôle]  donne un rôle global : admin (par défaut), tournament_admin, community_manager
  api password-reset <courriel>     crée un code à usage unique pour choisir un nouveau mot de passe`

func main() {
	slog.SetDefault(slog.New(slog.NewJSONHandler(os.Stderr, nil)))
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	if err := run(ctx, os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, err)
		stop()
		os.Exit(1) //nolint:gocritic // stop vient d'être appelé
	}
}

func run(ctx context.Context, args []string) error {
	if len(args) == 0 {
		args = []string{"serve"}
	}
	switch {
	case args[0] == "healthcheck" && len(args) == 1:
		return healthcheck(ctx)
	case args[0] == "serve" && len(args) == 1:
		return withStore(ctx, serve)
	case args[0] == "grant-role" && (len(args) == 2 || len(args) == 3):
		role := auth.Admin
		if len(args) == 3 {
			role = auth.Role(args[2])
		}
		if !role.Valid() {
			return misuse()
		}
		return withStore(ctx, func(ctx context.Context, store *db.Store) error {
			changed, err := store.GrantRole(ctx, db.GrantRoleParams{Email: args[1], Role: string(role)})
			if err == nil && changed == 0 {
				err = errors.New("aucun compte n'a ce courriel")
			}
			return err
		})
	case args[0] == "password-reset" && len(args) == 2:
		return withStore(ctx, func(ctx context.Context, store *db.Store) error {
			secret, err := auth.NewService(store, auth.Limits{}).CreateReset(ctx, args[1])
			if errors.Is(err, pgx.ErrNoRows) {
				return errors.New("aucun compte actif n'a ce courriel")
			}
			if err != nil {
				return err
			}
			fmt.Println(secret)
			return nil
		})
	}
	return misuse()
}

func misuse() error {
	fmt.Fprintln(os.Stderr, usage)
	return errors.New("commande non reconnue")
}

func env(name, fallback string) string {
	if value := os.Getenv(name); value != "" {
		return value
	}
	return fallback
}

func number(name string, fallback int) (int, error) {
	value, err := strconv.Atoi(env(name, strconv.Itoa(fallback)))
	if err != nil || value < 1 {
		return 0, fmt.Errorf("%s : entier positif attendu", name)
	}
	return value, nil
}

func withStore(ctx context.Context, work func(context.Context, *db.Store) error) error {
	url := os.Getenv("DATABASE_URL")
	if url == "" {
		return errors.New("DATABASE_URL absent")
	}
	pool, err := pgxpool.New(ctx, url)
	if err != nil {
		return fmt.Errorf("DATABASE_URL : %w", err)
	}
	defer pool.Close()
	return work(ctx, db.NewStore(pool))
}

func serve(ctx context.Context, store *db.Store) error {
	doc, err := contract.Load(env("CONTRACT_PATH", "/contract/openapi.yaml"))
	if err != nil {
		return err
	}
	var limits auth.Limits
	if limits.PerIdentifier, err = number("LOGIN_MAX_PER_IDENTIFIER", 10); err != nil {
		return err
	}
	if limits.PerIP, err = number("LOGIN_MAX_PER_IP", 100); err != nil {
		return err
	}
	var origins []string
	for origin := range strings.SplitSeq(os.Getenv("ALLOWED_ORIGINS"), ",") {
		if origin = strings.TrimSpace(origin); origin != "" {
			origins = append(origins, origin)
		}
	}
	api, err := httpapi.New(store, auth.NewService(store, limits), competition.NewService(store), doc, origins)
	if err != nil {
		return err
	}
	server := &http.Server{
		Addr: env("LISTEN", ":8080"), Handler: api,
		ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 30 * time.Second, WriteTimeout: 60 * time.Second, IdleTimeout: 2 * time.Minute,
	}
	stopped := make(chan error, 1)
	go func() {
		<-ctx.Done()
		// Laisse finir les requêtes en cours.
		grace, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		stopped <- server.Shutdown(grace)
	}()
	slog.Info("API prête", "adresse", server.Addr, "contrat", doc.Version)
	if err := server.ListenAndServe(); !errors.Is(err, http.ErrServerClosed) {
		return err
	}
	return <-stopped
}

func healthcheck(ctx context.Context) error {
	ctx, cancel := context.WithTimeout(ctx, 4*time.Second)
	defer cancel()
	_, port, err := net.SplitHostPort(env("LISTEN", ":8080"))
	if err != nil {
		return err
	}
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, "http://127.0.0.1:"+port+"/v1/health", nil)
	if err != nil {
		return err
	}
	response, err := http.DefaultClient.Do(request)
	if err != nil {
		return err
	}
	defer func() { _ = response.Body.Close() }()
	if response.StatusCode != http.StatusOK {
		return fmt.Errorf("l'API répond %d", response.StatusCode)
	}
	return nil
}
