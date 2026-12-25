<?php

declare(strict_types=1);

namespace App\Tests\Http;

use App\Http\Contract;
use App\Http\Problem;
use App\Kernel;
use PHPUnit\Framework\Attributes\DataProvider;
use PHPUnit\Framework\TestCase;
use Symfony\Component\Routing\RouterInterface;

final class ContractTest extends TestCase
{
    private static Kernel $kernel;

    public static function setUpBeforeClass(): void
    {
        self::$kernel = new Kernel('test', true);
        self::$kernel->boot();
    }

    public static function tearDownAfterClass(): void
    {
        self::$kernel->shutdown();
        restore_exception_handler();
    }

    private static function contract(): Contract
    {
        return new Contract(\dirname(__DIR__, 3).'/contract/openapi.yaml', sys_get_temp_dir().'/contract.json', true);
    }

    public function testRoutesMatchTheContract(): void
    {
        $router = self::$kernel->getContainer()->get('router');
        self::assertInstanceOf(RouterInterface::class, $router);
        $routes = $router->getRouteCollection();
        $missing = [];
        foreach (self::contract()->operations() as $name => ['path' => $path, 'method' => $method]) {
            $route = $routes->get($name);
            if (null === $route) {
                $missing[] = $name;
                continue;
            }
            self::assertSame('/v1'.$path, $route->getPath(), $name);
            self::assertSame([strtoupper($method)], $route->getMethods(), $name);
        }
        self::assertSame([], $missing, 'Opérations du contrat absentes.');
    }

    /** @return iterable<string, array{string, string, list<string>}> */
    public static function invalidBodies(): iterable
    {
        $register = '"email":"a@example.org","password":"motdepasse-long","handle":"a"';
        $duel = '"structure":"duel","roster_size":1,"best_of":1,"decision":"games","result_unit":"score"';
        $game = '"name":"T","game_id":"01939f2e-7c1a-7d3e-9a52-0f6a4c1b2d3e","participation":"solo"';
        yield 'champ inconnu' => ['register', "{{$register},\"role\":\"admin\"}", ['/role']];
        yield 'champ absent' => ['register', '{"email":"a@example.org","password":"motdepasse-long"}', ['/handle']];
        yield 'trop court' => ['register', '{"email":"a@example.org","password":"court","handle":"a"}', ['/password']];
        yield 'courriel' => ['register', '{"email":"a","password":"motdepasse-long","handle":"a"}', ['/email']];
        yield 'caractère nul' => ['register', '{"email":"a@example.org","password":"motdepasse-long","handle":"a\u0000"}', ['/handle']];
        yield 'liste au lieu d\'un objet' => ['register', '[]', ['']];
        yield 'étape : réglage inconnu' => ['createTournament', "{{$game},\"ruleset\":{{$duel}},\"stages\":[{\"name\":\"S\",\"type\":\"swiss\",\"config\":{\"tours\":3}}]}", ['/stages/0/config/tours']];
        yield 'étape : seuil isolé' => ['createTournament', "{{$game},\"ruleset\":{{$duel}},\"stages\":[{\"name\":\"S\",\"type\":\"swiss\",\"config\":{\"wins_to_advance\":3}}]}", ['/stages/0/config/losses_to_eliminate']];
    }

    /** @param list<string> $pointers */
    #[DataProvider('invalidBodies')]
    public function testInvalidBody(string $operation, string $body, array $pointers): void
    {
        try {
            self::contract()->checkBody($operation, 'application/json', json_decode($body, false, 64, \JSON_THROW_ON_ERROR));
        } catch (Problem $problem) {
            self::assertSame(422, $problem->status);
            self::assertSame($pointers, array_column($problem->errors, 'pointer'));

            return;
        }
        self::fail('Corps accepté à tort.');
    }

    public function testValidBody(): void
    {
        $body = json_decode('{"email":"a@example.org","password":"motdepasse-long","handle":"a"}', false, 64, \JSON_THROW_ON_ERROR);
        self::contract()->checkBody('register', 'application/json', $body);
        self::assertInstanceOf(\stdClass::class, $body);
        self::assertSame(['email', 'password', 'handle'], array_keys((array) $body), 'Les valeurs par défaut ne sont pas ajoutées.');
    }

    public function testQuery(): void
    {
        self::assertSame(['limit' => 50], self::contract()->query('listGames', []));
        self::assertSame(['q' => '12', 'limit' => 5], self::contract()->query('listGames', ['q' => '12', 'limit' => '5', 'autre' => 'x']));
        foreach ([['limit' => '0'], ['limit' => 'x'], ['q' => ''], ['q' => ['a']], ['q' => "\xff"]] as $query) {
            try {
                self::contract()->query('listGames', $query);
                self::fail('Paramètre accepté à tort.');
            } catch (Problem $problem) {
                self::assertSame(['/'.array_key_first($query)], array_column($problem->errors, 'pointer'));
            }
        }
    }
}
