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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace App\Names {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace App\Probe {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace Bags {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace CallerChecked {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace Calls {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace Checks {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace Classes {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace ConstantKeys {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace DataInOut {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace Floats {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace InterfaceMembers {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace Intersections {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace IterableKinds {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace ListChanges {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace PreloadedLambdas {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace ReflectedTypes {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace SelfMembers {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace Shelves {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace TableChanges {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}

namespace TypeTests {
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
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

        public static function read(object $object, string $property): mixed
        {
            return $object->$property;
        }

        public static function write(object $object, string $property, mixed $value): mixed
        {
            $object->$property = $value;

            return $object->$property;
        }

        public static function &ref(object $object, string $property): mixed
        {
            return $object->$property;
        }
    }
}
