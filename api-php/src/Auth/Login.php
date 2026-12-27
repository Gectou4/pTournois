<?php

declare(strict_types=1);

namespace App\Auth;

use App\Db\Db;
use App\Http\Problem;
use Symfony\Component\DependencyInjection\Attribute\Autowire;

/** Vérifie un mot de passe, empreintes du legacy comprises (ADR 0007), et freine les essais répétés. */
final readonly class Login
{
    /** Empreinte sans compte : un compte inconnu demande ainsi le même temps qu'un mauvais mot de passe. */
    private const string DUMMY = '$argon2id$v=19$m=65536,t=4,p=1$bHJjL2VQdTloY3pOWkhwZw$d7Jhm2HG+Xc1QKWLErVZpQgOXVeHbN0xdAqxxutaarU';
    private const int MINUTES = 15;

    public function __construct(
        private Db $db,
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

    /** Mot de passe actuel, exigé pour changer de courriel ou de mot de passe. */
    public function confirm(string $account, #[\SensitiveParameter] string $password): void
    {
        $row = $this->db->one('SELECT password_hash, password_algo FROM accounts WHERE id = :id', ['id' => $account]);
        if (!self::matches($row?->optionalString('password_hash'), $row?->optionalString('password_algo'), $password)) {
            throw Problem::unauthenticated('invalid-credentials');
        }
    }

    /** Limite les inscriptions depuis une même adresse ; chacune ouvre une session, qui garde cette adresse. */
    public function throttleRegistration(string $ip): void
    {
        $row = $this->db->one(
            'SELECT count(DISTINCT a.id) AS total FROM sessions s JOIN accounts a ON a.id = s.account_id
             WHERE s.ip = CAST(:ip AS inet) AND a.created_at > now() - make_interval(mins => :minutes)',
            ['ip' => $ip, 'minutes' => self::MINUTES],
        );
        if (null !== $row && $row->int('total') >= $this->maxPerIp) {
            throw new Problem(429, 'rate-limited', headers: ['Retry-After' => (string) (60 * self::MINUTES)]);
        }
    }

    /** @return string identifiant du compte */
    public function check(string $identifier, #[\SensitiveParameter] string $password, string $ip): string
    {
        $key = ['ip' => $ip, 'identifier' => mb_strtolower($identifier)];
        $this->throttle($key);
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
            $this->db->run('INSERT INTO login_failures (ip, identifier) VALUES (CAST(:ip AS inet), :identifier)', $key);
            throw Problem::unauthenticated('invalid-credentials');
        }
        if ('active' !== $row->string('status')) {
            throw Problem::forbidden('account-suspended');
        }
        $this->db->run('DELETE FROM login_failures WHERE ip = CAST(:ip AS inet) AND identifier = :identifier', $key);
        $renewed = 'argon2id' !== $algorithm || password_needs_rehash($hash, \PASSWORD_ARGON2ID) ? self::hash($password) : $hash;
        $this->db->run(
            "UPDATE accounts SET last_login_at = now(), password_hash = :hash, password_algo = 'argon2id' WHERE id = :id",
            ['id' => $row->string('id'), 'hash' => $renewed],
        );

        return $row->string('id');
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
