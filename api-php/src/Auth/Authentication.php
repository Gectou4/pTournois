<?php

declare(strict_types=1);

namespace App\Auth;

use App\Db\Db;
use App\Fields;
use Symfony\Component\HttpFoundation\Request;

/** Sessions du navigateur et jetons personnels (ADR 0009). La base n'en garde que l'empreinte SHA-256. */
final readonly class Authentication
{
    private const int DAYS = 30;

    public function __construct(private Db $db)
    {
    }

    public static function bearer(Request $request): ?string
    {
        return 1 === preg_match('/^Bearer +(\S+)$/iD', $request->headers->get('Authorization') ?? '', $match) ? $match[1] : null;
    }

    public static function secret(): string
    {
        return rtrim(strtr(base64_encode(random_bytes(32)), '+/', '-_'), '=');
    }

    public static function hash(string $secret): string
    {
        return hash('sha256', $secret);
    }

    public function identify(Request $request): ?Identity
    {
        $token = self::bearer($request);
        if (null !== $token) {
            return $this->fromToken($token);
        }
        $cookie = $request->cookies->all()[SessionCookie::NAME] ?? null;

        return \is_string($cookie) && '' !== $cookie ? $this->fromSession($cookie) : null;
    }

    public function open(string $account, Request $request): SessionCookie
    {
        $secret = self::secret();
        $this->db->run(
            "INSERT INTO sessions (id, account_id, token_hash, ip, user_agent, expires_at)
             VALUES (:id, :account, decode(:hash, 'hex'), CAST(:ip AS inet), :agent, now() + make_interval(days => :days))",
            [
                'id' => Db::id(),
                'account' => $account,
                'hash' => self::hash($secret),
                'ip' => $request->getClientIp(),
                'agent' => mb_substr(mb_scrub(str_replace("\0", '', $request->headers->get('User-Agent') ?? ''), 'UTF-8'), 0, 500),
                'days' => self::DAYS,
            ],
        );
        $this->db->run('DELETE FROM sessions WHERE account_id = :account AND expires_at < now()', ['account' => $account]);

        return new SessionCookie($secret, new \DateTimeImmutable(\sprintf('+%d days', self::DAYS)));
    }

    public function close(Identity $identity): SessionCookie
    {
        $this->db->run('DELETE FROM sessions WHERE id = CAST(:id AS uuid)', ['id' => $identity->session]);

        return new SessionCookie('', 1);
    }

    private function fromSession(string $secret): ?Identity
    {
        $row = $this->db->one(
            "SELECT s.id, s.last_seen_at < now() - interval '5 min' AS stale, a.id AS account_id, a.global_role, p.id AS player_id
             FROM sessions s JOIN accounts a ON a.id = s.account_id LEFT JOIN players p ON p.account_id = a.id
             WHERE s.token_hash = decode(:hash, 'hex') AND s.expires_at > now() AND a.status = 'active'",
            ['hash' => self::hash($secret)],
        );
        if (null !== $row && $row->bool('stale')) {
            $this->db->run('UPDATE sessions SET last_seen_at = now() WHERE id = :id', ['id' => $row->string('id')]);
        }

        return null === $row ? null : self::identity($row, true, $row->string('id'));
    }

    private function fromToken(string $secret): ?Identity
    {
        $row = $this->db->one(
            "SELECT t.id, 'write' = ANY (t.scopes) AS can_write, a.id AS account_id, a.global_role, p.id AS player_id,
                    t.last_used_at IS NULL OR t.last_used_at < now() - interval '5 min' AS stale
             FROM api_tokens t JOIN accounts a ON a.id = t.account_id LEFT JOIN players p ON p.account_id = a.id
             WHERE t.token_hash = decode(:hash, 'hex') AND (t.expires_at IS NULL OR t.expires_at > now()) AND a.status = 'active'",
            ['hash' => self::hash($secret)],
        );
        if (null !== $row && $row->bool('stale')) {
            $this->db->run('UPDATE api_tokens SET last_used_at = now() WHERE id = :id', ['id' => $row->string('id')]);
        }

        return null === $row ? null : self::identity($row, $row->bool('can_write'), null);
    }

    private static function identity(Fields $row, bool $canWrite, ?string $session): Identity
    {
        return new Identity(
            $row->string('account_id'),
            $row->optionalString('player_id'),
            Role::tryFrom($row->optionalString('global_role') ?? ''),
            $canWrite,
            $session,
        );
    }
}
