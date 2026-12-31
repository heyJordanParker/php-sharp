<?php
namespace Vendor;
class Overhead {
    public int $shown = 1;
    public static int $held = 1;
    public readonly int $fixed;
    protected int $kept = 1;
    public const int LIMIT = 1;
    final public const LAST = 1;
    public const string WORD = "a";
}
