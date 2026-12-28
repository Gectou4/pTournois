<?php

declare(strict_types=1);

namespace App\Auth;

use App\Db\Db;
use Psr\Log\LoggerInterface;

/**
 * Remplacement d'un mot de passe oublié. L'envoi du lien n'est pas prévu par le projet : la demande est
 * journalisée, sans secret, et un administrateur crée le code avec `app:password-reset`.
 */
final readonly class PasswordReset
{
    private const int HOURS = 24;

    public function __construct(private Db $db, private LoggerInterface $logger)
    {
    }

    public function request(string $email): void
    {
        $row = $this->account($email);
        if (null !== $row) {
            $this->logger->warning(\sprintf('Réinitialisation du mot de passe demandée pour le compte %s.', $row));
        }
    }

    /** @return string|null code à transmettre, montré une seule fois */
    public function create(string $email): ?string
    {
        $account = $this->account($email);
        if (null === $account) {
            return null;
        }
        $secret = Authentication::secret();
        $this->db->atomic(function () use ($account, $secret): void {
            $this->db->run('DELETE FROM password_resets WHERE account_id = :id', ['id' => $account]);
            $this->db->run(
                "INSERT INTO password_resets (token_hash, account_id, expires_at)
                 VALUES (decode(:hash, 'hex'), :id, now() + make_interval(hours => :hours))",
                ['hash' => Authentication::hash($secret), 'id' => $account, 'hours' => self::HOURS],
            );
        });

        return $secret;
    }

    /** Ferme toutes les sessions et révoque tous les jetons : le compte a pu être compromis (ADR 0009). */
    public function confirm(#[\SensitiveParameter] string $secret, #[\SensitiveParameter] string $password): bool
    {
        return $this->db->atomic(function () use ($secret, $password): bool {
            $code = ['hash' => Authentication::hash($secret)];
            // Le compte d'abord, comme tout changement de mot de passe : l'ordre inverse finirait en interblocage.
            $row = $this->db->one(
                "SELECT a.id FROM accounts a JOIN password_resets r ON r.account_id = a.id
                 WHERE r.token_hash = decode(:hash, 'hex') AND a.status = 'active' FOR UPDATE OF a",
                $code,
            );
            if (null === $row || 0 === $this->db->run(
                "UPDATE password_resets SET used_at = now()
                 WHERE token_hash = decode(:hash, 'hex') AND used_at IS NULL AND expires_at > now()",
                $code,
            )) {
                return false;
            }
            $account = $row->string('id');
            $this->replace($account, Login::hash($password), null);
            $this->db->run('DELETE FROM api_tokens WHERE account_id = :id', ['id' => $account]);

            return true;
        });
    }

    /** Ferme les autres sessions et annule les codes en attente. */
    public function replace(string $account, string $hash, ?string $session): void
    {
        $this->db->update('accounts', ['password_hash' => $hash, 'password_algo' => 'argon2id'], ['id' => $account]);
        $this->db->run(
            'DELETE FROM sessions WHERE account_id = :id AND id IS DISTINCT FROM CAST(:session AS uuid)',
            ['id' => $account, 'session' => $session],
        );
        $this->db->run('UPDATE password_resets SET used_at = now() WHERE account_id = :id AND used_at IS NULL', ['id' => $account]);
    }

    private function account(string $email): ?string
    {
        return $this->db->one("SELECT id FROM accounts WHERE lower(email) = lower(:email) AND status = 'active'", ['email' => $email])?->string('id');
    }
}
