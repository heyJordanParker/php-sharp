<?php declare(strict_types=1);

namespace App\Calls {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace App\Delegates {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace App\Elsewhere {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace App\Facts {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace App\Invokers {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace App\PlainClosures {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace ConstantDefaults {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace Crossed {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace Demo {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace Demo\Reaching {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace ExternProperties {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace Imports {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace MadeMethods {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace Payloads {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace Queued {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace ReflectedClasses {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace ReflectedConstants {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace Strict {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}

namespace WrittenAttributes {
    final class Reach
    {
        public static function call(object $object, string $method, mixed ...$arguments): mixed
        {
            return $object->$method(...$arguments);
        }

        public static function stat(string $class, string $method, mixed ...$arguments): mixed
        {
            return $class::$method(...$arguments);
        }
    }
}
