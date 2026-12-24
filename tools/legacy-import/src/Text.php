<?php

declare(strict_types=1);

/** Nettoyage des textes : UTF-8 encodé deux fois, entités HTML, caractères de contrôle. */
final class Text
{
    // Octets 0x80-0x9F de Windows-1252 qui ne correspondent pas à leur point de code.
    private const array CP1252 = [
        0x20AC => 0x80, 0x201A => 0x82, 0x0192 => 0x83, 0x201E => 0x84, 0x2026 => 0x85, 0x2020 => 0x86, 0x2021 => 0x87,
        0x02C6 => 0x88, 0x2030 => 0x89, 0x0160 => 0x8A, 0x2039 => 0x8B, 0x0152 => 0x8C, 0x017D => 0x8E, 0x2018 => 0x91,
        0x2019 => 0x92, 0x201C => 0x93, 0x201D => 0x94, 0x2022 => 0x95, 0x2013 => 0x96, 0x2014 => 0x97, 0x02DC => 0x98,
        0x2122 => 0x99, 0x0161 => 0x9A, 0x203A => 0x9B, 0x0153 => 0x9C, 0x017E => 0x9E, 0x0178 => 0x9F,
    ];

    public static function clean(?string $text): string
    {
        $text = self::repair((string) $text);
        $text = html_entity_decode($text, ENT_QUOTES | ENT_HTML5, 'UTF-8');
        return trim(preg_replace('/[\x00-\x08\x0B\x0C\x0E-\x1F\x7F]/u', '', $text) ?? '');
    }

    /** « Ã‰quipe » → « Équipe ». Un texte déjà correct est rendu tel quel. */
    public static function repair(string $text): string
    {
        if (!mb_check_encoding($text, 'UTF-8')) {
            return mb_convert_encoding($text, 'UTF-8', 'Windows-1252');
        }
        for ($i = 0; $i < 2; $i++) {
            $bytes = self::toBytes($text);
            if ($bytes === null || $bytes === $text || !mb_check_encoding($bytes, 'UTF-8')) {
                break;
            }
            $text = $bytes;
        }
        return $text;
    }

    private static function toBytes(string $text): ?string
    {
        $bytes = '';
        foreach (mb_str_split($text, 1, 'UTF-8') as $char) {
            $code = mb_ord($char, 'UTF-8');
            $byte = $code < 0x100 ? $code : (self::CP1252[$code] ?? null);
            if ($byte === null) {
                return null;
            }
            $bytes .= chr($byte);
        }
        return $bytes;
    }

    public static function slug(string $text): string
    {
        $ascii = (string) iconv('UTF-8', 'ASCII//TRANSLIT//IGNORE', $text);
        $slug = trim((string) preg_replace('/[^a-z0-9]+/', '-', strtolower(str_replace(["'", '`', '^', '"', '~'], '', $ascii))), '-');
        return $slug === '' ? 'tournoi' : substr($slug, 0, 70) |> (fn(string $s): string => rtrim($s, '-'));
    }
}
