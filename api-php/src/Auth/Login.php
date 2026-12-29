<?php

declare(strict_types=1);

namespace App\Auth;

use App\Db\Db;
use App\Http\Problem;
use Symfony\Component\DependencyInjection\Attribute\Autowire;
use Symfony\Component\HttpFoundation\Request;

/** Vérifie un mot de passe, empreintes du legacy comprises (ADR 0007), et freine les essais répétés. */
final readonly class Login
{
    /** Empreinte sans compte : un compte inconnu demande ainsi le même temps qu'un mauvais mot de passe. */
    private const string DUMMY = '$argon2id$v=19$m=65536,t=4,p=1$bHJjL2VQdTloY3pOWkhwZw$d7Jhm2HG+Xc1QKWLErVZpQgOXVeHbN0xdAqxxutaarU';
    private const int MINUTES = 15;

    public function __construct(
        private Db $db,
        private Authentication $authentication,
        #[Autowire('%env(int:LOGIN_MAX_PER_IDENTIFIER)%')] private int $maxPerIdentifier,
        #[Autowire('%env(int:LOGIN_MAX_PER_IP)%')] private int $maxPerIp,
    ) {
    }

    public static function hash(#[\SensitiveParameter] string $password): string
    {
        return password_hash($password, \PASSWORD_ARGON2ID);
    }

    private static function matches(?string $hash, ?string $algorithm, #[\SensitiveParameter] string $password): bool
    {
        return 'legacy_md5' === $algorithm && null !== $hash
            ? hash_equals($hash, md5(addslashes($password)))
            : password_verify($password, $hash ?? self::DUMMY) && null !== $hash;
    }

    /**
     * Mot de passe actuel, exigé pour changer de courriel ou de mot de passe.
     *
     * @return string empreinte vérifiée, à passer à `hold` avant d'écrire
     */
    public function confirm(string $account, #[\SensitiveParameter] string $password): string
    {
        $row = $this->db->one('SELECT password_hash, password_algo FROM accounts WHERE id = :id', ['id' => $account]);
        $hash = $row?->optionalString('password_hash');
        if (null === $hash || !self::matches($hash, $row->optionalString('password_algo'), $password)) {
            throw Problem::unauthenticated('invalid-credentials');
        }

        return $hash;
    }

    /** Verrouille le compte, et refuse si le mot de passe a été remplacé depuis sa vérification. */
    public function hold(string $account, string $hash): void
    {
        $this->db->one(
            "SELECT 1 FROM accounts WHERE id = :id AND password_hash = :hash AND status = 'active' FOR UPDATE",
            ['id' => $account, 'hash' => $hash],
        ) ?? throw Problem::unauthenticated('invalid-credentials');
    }

    /** Une adresse à la fois, jusqu'à la fin de la transaction : des requêtes simultanées ne dépassent pas la limite. */
    public function lockAttempts(string $ip): void
    {
        $this->db->one('SELECT pg_advisory_xact_lock(hashtextextended(host(CAST(:ip AS inet)), 0))', ['ip' => $ip]);
    }

    /** Limite les comptes créés depuis une même adresse, que leur session soit fermée ou non (ADR 0009). */
    public function throttleRegistration(string $ip): void
    {
        $row = $this->db->one(
            'SELECT count(*) AS total FROM registrations WHERE ip = CAST(:ip AS inet) AND created_at > now() - make_interval(mins => :minutes)',
            ['ip' => $ip, 'minutes' => self::MINUTES],
        );
        if (null !== $row && $row->int('total') >= $this->maxPerIp) {
            throw new Problem(429, 'rate-limited', headers: ['Retry-After' => (string) (60 * self::MINUTES)]);
        }
    }

    /** Note une inscription, et efface celles qui ne comptent plus sans attendre une autre requête. */
    public function countRegistration(string $ip): void
    {
        $this->db->run(
            'DELETE FROM registrations WHERE id IN
                (SELECT id FROM registrations WHERE created_at <= now() - make_interval(mins => :minutes) FOR UPDATE SKIP LOCKED)',
            ['minutes' => self::MINUTES],
        );
        $this->db->run('INSERT INTO registrations (ip) VALUES (CAST(:ip AS inet))', ['ip' => $ip]);
    }

    /** @return array{string, SessionCookie} identifiant du compte et session ouverte */
    public function open(string $identifier, #[\SensitiveParameter] string $password, Request $request): array
    {
        $key = ['ip' => $request->getClientIp() ?? '0.0.0.0', 'identifier' => mb_strtolower($identifier)];
        $this->reserve($key);
        // Un pseudo peut ressembler au courriel d'un autre : le courriel l'emporte.
        $row = $this->db->one(
            'SELECT a.id, a.password_hash, a.password_algo, a.status
             FROM accounts a LEFT JOIN players p ON p.account_id = a.id
             WHERE lower(a.email) = lower(:identifier) OR lower(p.handle) = lower(:identifier)
             ORDER BY (lower(a.email) = lower(:identifier)) IS TRUE DESC LIMIT 1',
            ['identifier' => $identifier],
        );
        $hash = $row?->optionalString('password_hash');
        $algorithm = $row?->optionalString('password_algo');
        if (!self::matches($hash, $algorithm, $password) || null === $row || null === $hash) {
            throw Problem::unauthenticated('invalid-credentials');
        }
        if ('active' !== $row->string('status')) {
            $this->forget($key);
            throw Problem::forbidden('account-suspended');
        }
        $account = $row->string('id');
        $renewed = 'argon2id' !== $algorithm || password_needs_rehash($hash, \PASSWORD_ARGON2ID) ? self::hash($password) : $hash;
        $cookie = $this->db->atomic(function () use ($account, $hash, $renewed, $key, $request): SessionCookie {
            $this->hold($account, $hash);
            $this->db->run(
                "UPDATE accounts SET last_login_at = now(), password_hash = :hash, password_algo = 'argon2id' WHERE id = :id",
                ['id' => $account, 'hash' => $renewed],
            );
            $this->forget($key);

            return $this->authentication->open($account, $request);
        });

        return [$account, $cookie];
    }

    /** @param array{ip: string, identifier: string} $key */
    private function forget(array $key): void
    {
        $this->db->run('DELETE FROM login_failures WHERE ip = CAST(:ip AS inet) AND identifier = :identifier', $key);
    }

    /**
     * Compte l'essai comme un échec avant de vérifier le mot de passe, qui demande du temps ; un succès l'efface.
     *
     * @param array{ip: string, identifier: string} $key
     */
    private function reserve(array $key): void
    {
        $this->db->atomic(function () use ($key): void {
            $this->lockAttempts($key['ip']);
            $this->throttle($key);
            $this->db->run('INSERT INTO login_failures (ip, identifier) VALUES (CAST(:ip AS inet), :identifier)', $key);
        });
    }

    /** @param array{ip: string, identifier: string} $key */
    private function throttle(array $key): void
    {
        $this->db->run("DELETE FROM login_failures WHERE ip = CAST(:ip AS inet) AND failed_at < now() - interval '1 day'", ['ip' => $key['ip']]);
        $row = $this->db->one(
            'SELECT count(*) AS total, count(*) FILTER (WHERE identifier = :identifier) AS same,
                    COALESCE(ceil(extract(epoch FROM min(failed_at) + make_interval(mins => :minutes) - now())), 0)::int AS wait
             FROM login_failures WHERE ip = CAST(:ip AS inet) AND failed_at > now() - make_interval(mins => :minutes)',
            [...$key, 'minutes' => self::MINUTES],
        );
        if (null !== $row && ($row->int('same') >= $this->maxPerIdentifier || $row->int('total') >= $this->maxPerIp)) {
            throw new Problem(429, 'rate-limited', headers: ['Retry-After' => (string) max(1, $row->int('wait'))]);
        }
    }
}
