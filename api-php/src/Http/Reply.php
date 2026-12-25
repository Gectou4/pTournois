<?php

declare(strict_types=1);

namespace App\Http;

use Symfony\Component\HttpFoundation\JsonResponse;
use Symfony\Component\HttpFoundation\Response;

final class Reply
{
    public const int JSON = \JSON_UNESCAPED_UNICODE | \JSON_UNESCAPED_SLASHES | \JSON_THROW_ON_ERROR;

    /** @param array<string, mixed> $data une ressource avec `version` reçoit son `ETag` */
    public static function ok(array $data, int $status = 200): JsonResponse
    {
        $response = new JsonResponse($data, $status);
        $response->setEncodingOptions(self::JSON);
        $version = $data['version'] ?? null;
        if (\is_int($version)) {
            $response->headers->set('ETag', \sprintf('"%d"', $version));
        }

        return $response;
    }

    /** @param array<string, mixed> $data */
    public static function created(array $data, string $path): JsonResponse
    {
        $response = self::ok($data, 201);
        $response->headers->set('Location', '/v1'.$path);

        return $response;
    }

    public static function none(int $status = 204): Response
    {
        return new Response(status: $status);
    }
}
