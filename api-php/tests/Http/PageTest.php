<?php

declare(strict_types=1);

namespace App\Tests\Http;

use App\Auth\SessionCookie;
use App\Fields;
use App\Http\Call;
use App\Http\Contract;
use App\Http\Page;
use App\Http\Problem;
use PHPUnit\Framework\TestCase;
use Symfony\Component\HttpFoundation\Request;

final class PageTest extends TestCase
{
    private static function call(string $cursor): Call
    {
        $contract = new Contract(\dirname(__DIR__, 3).'/contract/openapi.yaml', sys_get_temp_dir().'/contract.json', true);

        return new Call(Request::create('/v1/games', 'GET', ['cursor' => $cursor]), 'listGames', null, $contract);
    }

    public function testCursorRoundTrip(): void
    {
        /** @var \Closure(Fields): array<string, mixed> $view */
        $view = static fn (Fields $row): array => $row->values;
        $rows = [new Fields(['sort' => 'été/ÿ', 'id' => '1']), new Fields(['sort' => 'z', 'id' => '2'])];
        $page = Page::of($rows, 1, $view, ['sort', 'id']);
        self::assertSame([$rows[0]->values], $page['items']);
        self::assertIsString($page['next_cursor']);
        self::assertSame(['sort' => 'été/ÿ', 'id' => '1'], Page::after(self::call($page['next_cursor']), ['sort', 'id']));
        self::assertNull(Page::of($rows, 2, $view, ['id'])['next_cursor']);
    }

    public function testUnreadableCursor(): void
    {
        foreach (['invalide', base64_encode('["a"]'), base64_encode('["a", 1]'), base64_encode('{"a": "b"}')] as $cursor) {
            try {
                Page::after(self::call($cursor), ['sort', 'id']);
                self::fail('Curseur accepté à tort.');
            } catch (Problem $problem) {
                self::assertSame(422, $problem->status);
            }
        }
    }

    public function testSessionCookie(): void
    {
        self::assertMatchesRegularExpression('/^ptournois_session=x; .*; secure; httponly; SameSite=Lax$/', (string) new SessionCookie('x', time() + 60));
    }
}
