<?php

declare(strict_types=1);

namespace App\Tests\Database;

use App\Auth\Authentication;
use App\Auth\Login;
use App\Auth\SessionCookie;
use App\Db\Db;
use Doctrine\DBAL\Connection;
use Doctrine\DBAL\DriverManager;
use Doctrine\DBAL\Tools\DsnParser;
use PHPUnit\Framework\Attributes\DataProvider;
use PHPUnit\Framework\TestCase;

/**
 * Requêtes complètes, dont certaines se croisent : le test tient un verrou, attend qu'elles soient
 * arrêtées dessus, change la base, puis les laisse finir. Rien n'est laissé dans la base.
 */
final class RequestsTest extends TestCase
{
    private const string OLD = 'ancien-mot-de-passe';
    private const string NEW = 'nouveau-mot-de-passe';
    private const int LIMIT = 3;
    private const int TRIES = 8;

    private string $url;
    private Connection $connection;
    private Db $db;
    /** Marque des lignes créées par ce test. */
    private string $mark;
    private string $ip;

    protected function setUp(): void
    {
        $url = getenv('TEST_DATABASE_URL');
        if (false === $url) {
            self::markTestSkipped('TEST_DATABASE_URL absent : voir tests/conformance.sh.');
        }
        $this->url = $url;
        $this->connection = DriverManager::getConnection(new DsnParser(['postgresql' => 'pdo_pgsql'])->parse($url));
        $this->db = new Db($this->connection);
        $this->mark = bin2hex(random_bytes(6));
        $this->ip = (string) inet_ntop("\xfd".random_bytes(15));
    }

    protected function tearDown(): void
    {
        if (!isset($this->connection)) {
            return;
        }
        if ($this->connection->isTransactionActive()) {
            $this->connection->rollBack();
        }
        $accounts = ['accounts' => '%@'.$this->mark.'.test'];
        $this->db->run('DELETE FROM tournaments WHERE slug = :slug', ['slug' => $this->mark]);
        $this->db->run('DELETE FROM players WHERE account_id IN (SELECT id FROM accounts WHERE email LIKE :accounts)', $accounts);
        $this->db->run('DELETE FROM accounts WHERE email LIKE :accounts', $accounts);
        $this->db->run('DELETE FROM login_failures WHERE ip = CAST(:ip AS inet)', ['ip' => $this->ip]);
        $this->db->run('DELETE FROM registrations WHERE ip = CAST(:ip AS inet)', ['ip' => $this->ip]);
        $this->connection->close();
    }

    public function testLoginDuringPasswordReset(): void
    {
        $account = $this->account();
        $replaced = Login::hash(self::NEW);
        [[$status, $body]] = $this->during(
            fn () => $this->db->update('accounts', ['password_hash' => $replaced], ['id' => $account]),
            fn () => [$this->login(self::OLD)],
        );
        self::assertSame(401, $status, $body);
        self::assertStringContainsString('invalid-credentials', $body);
        self::assertSame($replaced, $this->value('SELECT password_hash FROM accounts WHERE id = :id', $account));
        self::assertSame(0, $this->value('SELECT count(*) FROM sessions WHERE account_id = :id', $account));
        self::assertSame(1, $this->failures());
    }

    /** @return iterable<array{string}> */
    public static function protectedFields(): iterable
    {
        yield ['password'];
        yield ['email'];
    }

    #[DataProvider('protectedFields')]
    public function testProfileDuringPasswordReset(string $field): void
    {
        $account = $this->account();
        $session = $this->session($account);
        $replaced = Login::hash(self::NEW);
        [[$status, $body]] = $this->during(
            fn () => $this->db->update('accounts', ['password_hash' => $replaced], ['id' => $account]),
            fn () => [$this->start('PATCH', '/me', [$field => 'voleur@'.$this->mark.'.test', 'current_password' => self::OLD], $session)],
        );
        self::assertSame(401, $status, $body);
        self::assertSame($replaced, $this->value('SELECT password_hash FROM accounts WHERE id = :id', $account));
        self::assertSame('compte@'.$this->mark.'.test', $this->value('SELECT email FROM accounts WHERE id = :id', $account));
    }

    public function testProfileChangesPassword(): void
    {
        $account = $this->account();
        [$status, $body] = $this->finish($this->start('PATCH', '/me', ['password' => self::NEW, 'current_password' => self::OLD], $this->session($account)));
        self::assertSame(200, $status, $body);
        self::assertSame(401, $this->finish($this->login(self::OLD))[0]);
        self::assertSame(200, $this->finish($this->login(self::NEW))[0]);
        self::assertSame(0, $this->failures());
    }

    /** Le changement tient déjà le compte quand la réinitialisation arrive : elle attend, puis trouve son code annulé. */
    public function testPasswordResetDuringProfileChange(): void
    {
        $account = $this->account();
        $session = $this->session($account);
        $this->resetCode($account);
        [[$changed, $body], [$reset, $refusal]] = $this->during(
            fn () => $this->db->run('LOCK TABLE sessions IN SHARE MODE'),
            function () use ($session): array {
                $change = $this->start('PATCH', '/me', ['password' => self::NEW, 'current_password' => self::OLD], $session);
                $this->waitFor(1);

                return [$change, $this->start('POST', '/auth/password-resets/confirm', ['token' => $this->mark, 'password' => self::OLD])];
            },
        );
        self::assertSame([200, 422], [$changed, $reset], $body.$refusal);
        self::assertSame(200, $this->finish($this->login(self::NEW))[0]);
    }

    public function testSuspendedAccount(): void
    {
        $account = $this->account();
        $hash = $this->value('SELECT password_hash FROM accounts WHERE id = :id', $account);
        $this->resetCode($account);
        $this->db->update('accounts', ['status' => 'suspended'], ['id' => $account]);

        [$status, $body] = $this->finish($this->start('POST', '/auth/password-resets/confirm', ['token' => $this->mark, 'password' => self::NEW]));
        self::assertSame(422, $status, $body);
        self::assertSame($hash, $this->value('SELECT password_hash FROM accounts WHERE id = :id', $account));
        self::assertSame(1, $this->value('SELECT count(*) FROM password_resets WHERE account_id = :id AND used_at IS NULL', $account));

        [$status, $body] = $this->finish($this->login(self::OLD));
        self::assertSame(403, $status, $body);
        self::assertSame(0, $this->failures(), 'Un bon mot de passe n\'est pas un échec.');
    }

    public function testRoleRemovedWhileWaiting(): void
    {
        $account = $this->account();
        $tournament = $this->tournament('registration_open');
        $this->db->insert('tournament_staff', ['tournament_id' => $tournament, 'account_id' => $account, 'role' => 'organizer']);
        $session = $this->session($account);
        [[$status, $body]] = $this->during(
            function () use ($account, $tournament): void {
                $this->db->one('SELECT 1 FROM tournaments WHERE id = :id FOR UPDATE', ['id' => $tournament]);
                $this->db->run('DELETE FROM tournament_staff WHERE account_id = :id', ['id' => $account]);
            },
            fn () => [$this->start('PATCH', '/tournaments/'.$tournament, ['name' => 'Autre nom'], $session)],
        );
        self::assertSame(403, $status, $body);
        self::assertSame('Essai', $this->value('SELECT name FROM tournaments WHERE id = :id', $tournament));
    }

    public function testSimultaneousLogins(): void
    {
        $answers = $this->together('login_failures', fn () => $this->login('faux'));
        self::assertSame([401 => self::LIMIT, 429 => self::TRIES - self::LIMIT], $answers);
        self::assertSame(self::LIMIT, $this->failures());
    }

    public function testSimultaneousRegistrations(): void
    {
        $answers = $this->together('registrations', fn (int $i) => $this->start('POST', '/auth/register', [
            'email' => $i.'@'.$this->mark.'.test', 'password' => self::OLD, 'handle' => $i.$this->mark,
        ]));
        self::assertSame([201 => self::LIMIT, 429 => self::TRIES - self::LIMIT], $answers);
    }

    public function testClosedSessionsStillCount(): void
    {
        $register = fn (int $i) => $this->finish($this->start('POST', '/auth/register', [
            'email' => $i.'@'.$this->mark.'.test', 'password' => self::OLD, 'handle' => $i.$this->mark,
        ]))[0];
        for ($i = 1; $i <= self::LIMIT; ++$i) {
            self::assertSame(201, $register($i));
        }
        $this->db->run('DELETE FROM sessions WHERE account_id IN (SELECT id FROM accounts WHERE email LIKE :accounts)', ['accounts' => '%@'.$this->mark.'.test']);
        self::assertSame(429, $register(0));

        $this->db->run("UPDATE registrations SET created_at = created_at - interval '15 minutes' WHERE ip = CAST(:ip AS inet)", ['ip' => $this->ip]);
        self::assertSame(201, $register(0));
        self::assertSame(1, $this->connection->fetchOne('SELECT count(*) FROM registrations WHERE ip = CAST(:ip AS inet)', ['ip' => $this->ip]));
    }

    /** Qualifié puis disqualifié : seule l'annulation de la génération le ramène dans l'étape suivante. */
    public function testReinstatementInTheNextStage(): void
    {
        $tournament = $this->tournament('in_progress');
        $cookie = $this->organizer($tournament);
        $first = $this->stage($tournament, 1, 'completed');
        $next = $this->stage($tournament, 2, 'ready');
        $qualified = $this->entry($tournament, $first, 1, 'disqualified');
        $missed = $this->entry($tournament, $first, 2, 'disqualified');
        $this->db->run("UPDATE stage_entries SET status = 'advanced' WHERE entry_id = :id", ['id' => $qualified]);
        $this->entry($tournament, $next, 1, 'active');
        $reinstate = fn (string $entry) => $this->finish($this->start('POST', "/entries/$entry/transitions", ['to' => 'active'], $cookie));

        self::assertStringContainsString('stage-locked', $reinstate($qualified)[1]);
        self::assertStringContainsString('stage-complete', $reinstate($missed)[1]);
        [$status, $body] = $this->finish($this->start('POST', "/stages/$next/transitions", ['to' => 'pending'], $cookie));
        self::assertSame(200, $status, $body);
        [$status, $body] = $reinstate($qualified);
        self::assertSame(200, $status, $body);
        self::assertStringContainsString('stage-complete', $reinstate($missed)[1]);
        self::assertSame(2, $this->value("SELECT count(*) FROM stage_entries WHERE stage_id = :id AND status = 'active'", $next));
    }

    public function testReinstatementRespectsCapacity(): void
    {
        $tournament = $this->tournament('in_progress', 2);
        $cookie = $this->organizer($tournament);
        $stage = $this->stage($tournament);
        $this->entry($tournament, $stage, 1, 'active');
        $this->entry($tournament, $stage, 2, 'active');
        $entry = $this->entry($tournament, $stage, 3, 'disqualified');

        [$status, $body] = $this->finish($this->start('POST', "/entries/$entry/transitions", ['to' => 'active'], $cookie));
        self::assertSame(409, $status, $body);
        self::assertStringContainsString('invalid-transition', $body);
        self::assertSame('disqualified', $this->value('SELECT state FROM entries WHERE id = :id', $entry));

        $this->db->update('tournaments', ['capacity' => 3], ['id' => $tournament]);
        [$status, $body] = $this->finish($this->start('POST', "/entries/$entry/transitions", ['to' => 'active'], $cookie));
        self::assertSame(200, $status, $body);
    }

    /** @return iterable<array{string, int}> */
    public static function seedingStates(): iterable
    {
        yield ['in_progress', 200];
        yield ['completed', 409];
        yield ['cancelled', 409];
    }

    #[DataProvider('seedingStates')]
    public function testStageSeedsFollowTheTournament(string $state, int $expected): void
    {
        $tournament = $this->tournament($state);
        $stage = $this->stage($tournament);
        $this->entry($tournament, $stage, 1, 'active');
        $this->entry($tournament, $stage, 2, 'active');
        [$status, $body] = $this->finish($this->start('PUT', "/stages/$stage/seeds", ['method' => 'random'], $this->organizer($tournament)));
        self::assertSame($expected, $status, $body);
        if (409 === $expected) {
            self::assertStringContainsString('stage-locked', $body);
        }
    }

    // ── Données ─────────────────────────────────────────────────────────────

    private function account(): string
    {
        $id = Db::id();
        $this->db->insert('accounts', [
            'id' => $id, 'email' => 'compte@'.$this->mark.'.test', 'password_hash' => Login::hash(self::OLD), 'password_algo' => 'argon2id',
        ]);
        $this->db->insert('players', ['id' => Db::id(), 'account_id' => $id, 'handle' => $this->mark]);

        return $id;
    }

    /** Le code est la marque du test. */
    private function resetCode(string $account): void
    {
        $this->db->run(
            "INSERT INTO password_resets (token_hash, account_id, expires_at) VALUES (decode(:hash, 'hex'), :id, now() + interval '1 hour')",
            ['hash' => Authentication::hash($this->mark), 'id' => $account],
        );
    }

    /** @return string secret du cookie */
    private function session(string $account): string
    {
        $secret = Authentication::secret();
        $this->db->run(
            "INSERT INTO sessions (id, account_id, token_hash, expires_at) VALUES (:id, :account, decode(:hash, 'hex'), now() + interval '1 hour')",
            ['id' => Db::id(), 'account' => $account, 'hash' => Authentication::hash($secret)],
        );

        return $secret;
    }

    private function tournament(string $state, ?int $capacity = null): string
    {
        $id = Db::id();
        $game = $this->db->one('SELECT id FROM games LIMIT 1') ?? self::fail('Aucun jeu : lancer migrate.sh --seed.');
        $this->db->insert('tournaments', [
            'id' => $id, 'slug' => $this->mark, 'name' => 'Essai', 'game_id' => $game->string('id'), 'participation' => 'coop',
            'ruleset' => '{"structure":"duel","roster_size":1,"best_of":1,"decision":"games","result_unit":"score"}',
            'capacity' => $capacity, 'state' => $state, 'cancel_reason' => 'cancelled' === $state ? 'Essai' : null,
        ]);

        return $id;
    }

    /** @return string secret du cookie */
    private function organizer(string $tournament): string
    {
        $account = $this->account();
        $this->db->insert('tournament_staff', ['tournament_id' => $tournament, 'account_id' => $account, 'role' => 'organizer']);

        return $this->session($account);
    }

    private function stage(string $tournament, int $position = 1, string $state = 'pending'): string
    {
        $id = Db::id();
        $this->db->insert('stages', ['id' => $id, 'tournament_id' => $tournament, 'position' => $position, 'name' => 'Essai', 'type' => 'single_elimination', 'state' => $state]);

        return $id;
    }

    private function entry(string $tournament, string $stage, int $seed, string $state): string
    {
        $id = Db::id();
        $this->db->insert('entries', ['id' => $id, 'tournament_id' => $tournament, 'kind' => 'coop', 'display_name' => 'Groupe '.$seed, 'state' => $state]);
        $this->db->insert('stage_entries', [
            'stage_id' => $stage, 'entry_id' => $id, 'tournament_id' => $tournament, 'seed' => $seed, 'status' => 'active' === $state ? 'active' : 'withdrawn',
        ]);

        return $id;
    }

    private function value(string $sql, string $id): mixed
    {
        return $this->connection->fetchOne($sql, ['id' => $id]);
    }

    private function failures(): mixed
    {
        return $this->connection->fetchOne('SELECT count(*) FROM login_failures WHERE ip = CAST(:ip AS inet)', ['ip' => $this->ip]);
    }

    // ── Requêtes ────────────────────────────────────────────────────────────

    /** @return array{resource, resource} */
    private function login(string $password): array
    {
        return $this->start('POST', '/auth/login', ['identifier' => 'compte@'.$this->mark.'.test', 'password' => $password]);
    }

    /**
     * @param array<string, string> $body
     *
     * @return array{resource, resource} processus et sa sortie
     */
    private function start(string $method, string $path, array $body, ?string $session = null): array
    {
        $process = proc_open([\PHP_BINARY, __DIR__.'/request.php'], [['pipe', 'r'], ['pipe', 'w']], $pipes, null, [
            ...getenv(),
            'DATABASE_URL' => $this->url,
            'SHELL_VERBOSITY' => '-1',
            'LOGIN_MAX_PER_IDENTIFIER' => (string) self::LIMIT,
            'LOGIN_MAX_PER_IP' => (string) self::LIMIT,
        ]);
        self::assertIsResource($process);
        fwrite($pipes[0], json_encode([
            'uri' => '/v1'.$path,
            'method' => $method,
            'cookies' => null === $session ? [] : [SessionCookie::NAME => $session],
            'server' => ['REMOTE_ADDR' => $this->ip, 'CONTENT_TYPE' => 'PATCH' === $method ? 'application/merge-patch+json' : 'application/json'],
            'content' => json_encode($body, \JSON_THROW_ON_ERROR),
        ], \JSON_THROW_ON_ERROR));
        fclose($pipes[0]);

        return [$process, $pipes[1]];
    }

    /**
     * @param array{resource, resource} $request
     *
     * @return array{int, string} statut et corps
     */
    private function finish(array $request): array
    {
        [$process, $output] = $request;
        $answer = json_decode((string) stream_get_contents($output), true);
        proc_close($process);
        self::assertIsArray($answer, 'Requête sans réponse.');
        self::assertIsInt($answer[0] ?? null);
        self::assertIsString($answer[1] ?? null);

        return [$answer[0], $answer[1]];
    }

    /**
     * Change la base, sans valider avant que les requêtes ne soient toutes arrêtées par ce changement.
     *
     * @param \Closure(): mixed                             $change
     * @param \Closure(): list<array{resource, resource}> $start
     *
     * @return list<array{int, string}>
     */
    private function during(\Closure $change, \Closure $start): array
    {
        $this->connection->beginTransaction();
        $change();
        $requests = $start();
        $this->waitFor(\count($requests));
        $this->connection->commit();

        return array_map($this->finish(...), $requests);
    }

    /**
     * Lance toutes les requêtes en même temps : elles s'attendent devant cette table.
     *
     * @param \Closure(int): array{resource, resource} $start
     *
     * @return array<int, int> nombre de réponses par statut
     */
    private function together(string $table, \Closure $start): array
    {
        $answers = $this->during(
            fn () => $this->db->run("LOCK TABLE $table IN ACCESS EXCLUSIVE MODE"),
            static fn () => array_map($start, range(1, self::TRIES)),
        );
        $statuses = array_count_values(array_column($answers, 0));
        ksort($statuses);

        return $statuses;
    }

    /** Attend que toutes ces requêtes soient arrêtées par un verrou. */
    private function waitFor(int $requests): void
    {
        for ($i = 0; $i < 600; ++$i) {
            if ($this->connection->fetchOne('SELECT count(DISTINCT pid) FROM pg_locks WHERE NOT granted') === $requests) {
                return;
            }
            usleep(50_000);
        }
        self::fail('Les requêtes n\'attendent pas le verrou.');
    }
}
