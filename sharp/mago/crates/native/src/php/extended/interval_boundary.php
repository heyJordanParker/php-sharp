<?php

// ext/random's `Random\IntervalBoundary`, written as a package writes an enum.

namespace Random;

enum IntervalBoundary
{
    case ClosedOpen;
    case ClosedClosed;
    case OpenClosed;
    case OpenOpen;
}
