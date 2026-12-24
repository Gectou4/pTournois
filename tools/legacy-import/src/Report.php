<?php

declare(strict_types=1);

final class Report implements Stringable
{
    /** @var array<string, int> */
    public array $counts = [];
    /** @var list<string> */
    public array $warnings = [];

    public function count(string $what, int $n = 1): void
    {
        $this->counts[$what] = ($this->counts[$what] ?? 0) + $n;
    }

    public function warn(string $message): void
    {
        $this->warnings[] = $message;
    }

    public function __toString(): string
    {
        $out = "Importé\n";
        foreach ($this->counts as $what => $n) {
            $out .= sprintf("  %6d  %s\n", $n, $what);
        }
        $out .= sprintf("\nÀ vérifier (%d)\n", count($this->warnings));
        foreach ($this->warnings as $warning) {
            $out .= "  - $warning\n";
        }
        return $out;
    }
}
