<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
use ApiPlatform\Metadata\Delete;
use ApiPlatform\Metadata\Get;
use ApiPlatform\Metadata\Patch;
use ApiPlatform\Metadata\Post;
use App\Auth\Authentication;
use App\Auth\Login;
use App\Auth\PasswordReset;
use App\Db\Db;
use App\Fields;
use App\Http\Call;
use App\Http\Problem;
use App\Http\Reply;
use Symfony\Component\HttpFoundation\Response;

#[ApiResource(operations: [
    new Post('/auth/register', name: 'register'),
    new Post('/auth/login', name: 'login'),
    new Post('/auth/logout', name: 'logout'),
    new Post('/auth/password-resets', name: 'requestPasswordReset'),
    new Post('/auth/password-resets/confirm', name: 'confirmPasswordReset'),
    new Get('/me', name: 'getMe'),
    new Patch('/me', name: 'updateMe'),
    new Get('/me/tokens', name: 'listTokens'),
    new Post('/me/tokens', name: 'createToken'),
    new Delete('/me/tokens/{token_id}', name: 'deleteToken'),
])]
final class Session extends Endpoints
{
    private const string TOKEN = 'SELECT id, name, to_json(scopes)::text AS scopes, created_at, last_used_at, expires_at FROM api_tokens';

    public function __construct(
        private readonly Db $db,
        private readonly Authentication $authentication,
        private readonly Login $login,
        private readonly PasswordReset $resets,
    ) {
    }

    public function register(Call $call): Response
    {
        $input = $call->body();
        $ip = $call->request->getClientIp() ?? '0.0.0.0';
        // Avant de hacher, puis de nouveau sous verrou.
        $this->login->throttleRegistration($ip);
        $account = Db::id();
        $hash = Login::hash($input->string('password'));
        $cookie = $this->db->atomic(function () use ($call, $input, $account, $hash, $ip) {
            $this->login->lockAttempts($ip);
            $this->login->throttleRegistration($ip);
            $this->login->countRegistration($ip);
            $this->db->insert('accounts', [
                'id' => $account,
                'email' => $input->string('email'),
                'password_hash' => $hash,
                'password_algo' => 'argon2id',
                'locale' => $input->optionalString('locale') ?? 'fr',
            ]);
            $this->db->run('UPDATE accounts SET last_login_at = now() WHERE id = :id', ['id' => $account]);
            $this->db->insert('players', ['id' => Db::id(), 'account_id' => $account, 'handle' => $input->string('handle')]);

            return $this->authentication->open($account, $call->request);
        });
        $response = Reply::ok($this->profile($account), 201);
        $response->headers->setCookie($cookie);

        return $response;
    }

    public function login(Call $call): Response
    {
        $input = $call->body();
        [$account, $cookie] = $this->login->open($input->string('identifier'), $input->string('password'), $call->request);
        $response = Reply::ok($this->profile($account));
        $response->headers->setCookie($cookie);

        return $response;
    }

    public function logout(Call $call): Response
    {
        $response = Reply::none();
        if (null !== $call->me()->session) {
            $response->headers->setCookie($this->authentication->close($call->me()));
        }

        return $response;
    }

    public function requestPasswordReset(Call $call): Response
    {
        $this->resets->request($call->body()->string('email'));

        return Reply::none(202);
    }

    public function confirmPasswordReset(Call $call): Response
    {
        $input = $call->body();
        if (!$this->resets->confirm($input->string('token'), $input->string('password'))) {
            throw Problem::field('/token', 'Lien inconnu, déjà utilisé ou expiré.');
        }

        return Reply::none();
    }

    public function updateMe(Call $call): Response
    {
        $me = $call->me();
        $input = $call->body();
        $columns = array_filter([
            'email' => $input->optionalString('email'),
            'locale' => $input->optionalString('locale'),
        ], static fn (?string $value): bool => null !== $value);
        $password = $input->optionalString('password');
        $verified = null;
        if (null !== $password || isset($columns['email'])) {
            $current = $input->optionalString('current_password') ?? throw Problem::field('/current_password', 'Champ obligatoire.');
            $verified = $this->login->confirm($me->account, $current);
        }
        $hash = null === $password ? null : Login::hash($password);
        $this->db->atomic(function () use ($me, $columns, $verified, $hash): void {
            if (null !== $verified) {
                $this->login->hold($me->account, $verified);
            }
            if ([] !== $columns) {
                $this->db->update('accounts', $columns, ['id' => $me->account]);
            }
            if (null !== $hash) {
                $this->resets->replace($me->account, $hash, $me->session);
            }
        });

        return Reply::ok($this->profile($me->account));
    }

    public function getMe(Call $call): Response
    {
        return Reply::ok($this->profile($call->me()->account));
    }

    public function listTokens(Call $call): Response
    {
        $rows = $this->db->all(self::TOKEN.' WHERE account_id = :account ORDER BY id DESC', ['account' => $call->me()->account]);

        return Reply::ok(['items' => array_map(self::token(...), $rows)]);
    }

    public function createToken(Call $call): Response
    {
        $input = $call->body();
        $id = Db::id();
        $secret = Authentication::secret();
        $this->db->run(
            "INSERT INTO api_tokens (id, account_id, name, token_hash, scopes, expires_at)
             VALUES (:id, :account, :name, decode(:hash, 'hex'), string_to_array(:scopes, ','), CAST(:expires AS timestamptz))",
            [
                'id' => $id,
                'account' => $call->me()->account,
                'name' => $input->string('name'),
                'hash' => Authentication::hash($secret),
                'scopes' => implode(',', $input->strings('scopes')),
                'expires' => $input->optionalString('expires_at'),
            ],
        );
        $row = $this->db->one(self::TOKEN.' WHERE id = :id', ['id' => $id]) ?? throw Problem::notFound();

        return Reply::ok([...self::token($row), 'token' => $secret], 201);
    }

    public function deleteToken(Call $call): Response
    {
        $deleted = $this->db->run(
            'DELETE FROM api_tokens WHERE id = :id AND account_id = :account',
            ['id' => $call->id('token_id'), 'account' => $call->me()->account],
        );

        return $deleted > 0 ? Reply::none() : throw Problem::notFound();
    }

    /** @return array<string, mixed> */
    private function profile(string $account): array
    {
        $row = $this->db->one('SELECT * FROM accounts WHERE id = :id', ['id' => $account]) ?? throw Problem::unauthenticated();
        $player = $this->db->one('SELECT * FROM players WHERE account_id = :id', ['id' => $account]);

        return ['account' => View::account($row), 'player' => null === $player ? null : View::player($player)];
    }

    /** @return array<string, mixed> */
    private static function token(Fields $row): array
    {
        return [
            'id' => $row->string('id'),
            'name' => $row->string('name'),
            'scopes' => $row->json('scopes')->values,
            'created_at' => $row->time('created_at'),
            'last_used_at' => $row->optionalTime('last_used_at'),
            'expires_at' => $row->optionalTime('expires_at'),
        ];
    }
}
