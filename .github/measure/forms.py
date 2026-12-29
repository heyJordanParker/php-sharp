# Writes one small project for each law form in the folder $1, one law each.
import os, sys

root = sys.argv[1]
head = "namespace App.Shared;\n\npublic class Probe\n{\n"
cases = {
    # a product of two unknowns
    "n-cubes": "    law noTwoCubesMakeACube(int a, int b, int c) when a > 0 && b > 0 && c > 0\n        => a * a * a + b * b * b != c * c * c;\n",
    "n-square": "    law squareNotNegative(int a) when a > (0 - 3037000499) && a < 3037000499 => a * a >= 0;\n",
    "n-expand": "    law squareOfSum(int a, int b) when a > 0 && a < 1000 && b > 0 && b < 1000\n        => (a + b) * (a + b) == a * a + 2 * a * b + b * b;\n",
    "n-commute": "    law commutes(int a, int b) when a > 0 && a < 1000 && b > 0 && b < 1000 => a * b == b * a;\n",
    "n-even": "    law consecutiveProductIsEven(int n) when n >= 0 && n < 1000000 => (n * (n + 1)) % 2 == 0;\n",
    "n-grows": "    law productGrows(int a, int b) when a > 0 && a < 1000 && b > 0 && b < 1000 => a * b >= a;\n",
    "n-false": "    law productBigger(int a, int b) when a > 0 && a < 1000 && b > 0 && b < 1000 => a * b > a;\n",
    "n-triple": "    law noTriple(int a, int b, int c) when a > 0 && b > 0 && c > 0 && a < 100 && b < 100 && c < 100\n        => a * a + b * b != c * c;\n",
    "d-remainder": "    law remainderBelow(int a, int b) when b > 0 && a >= 0 => a % b < b;\n",
    "d-divides": "    law divAndRemainder(int a, int b) when b > 0 && a >= 0 && a < 1000000 && b < 1000 => (a / b) * b + a % b == a;\n",
    "d-floor": "    law divNotAbove(int a, int b) when b > 0 && a >= 0 && a < 1000000 && b < 1000 => (a / b) * b <= a;\n",
    # a quantifier, from a map's distinct keys
    "q-sized": "    law sized(Map<string, int> items) => items.toList().count() == items.count();\n",
    "q-kv": "    law keysValues(Map<string, int> items) => items.keys().count() == items.values().count();\n",
    "q-merge-has": "    law mergeKeeps(Map<string, int> a, Map<string, int> b, string k) when a.has(k) => [...a, ...b].has(k);\n",
    "q-merge-false": "    law mergeCommutes(Map<string, int> a, Map<string, int> b) => [...a, ...b] == [...b, ...a];\n",
    "q-merge-count": "    law mergeCount(Map<string, int> a, Map<string, int> b) => [...a, ...b].count() <= a.count() + b.count();\n",
    "q-merge-more": "    law mergeCountLower(Map<string, int> a, Map<string, int> b) => [...a, ...b].count() >= a.count();\n",
    "q-set-count": "    law setCount(Map<string, int> a, string k, int v) => [...a, k: v].count() <= a.count() + 1;\n",
    "q-set-get": "    law setHas(Map<string, int> a, string k, int v) => [...a, k: v].has(k) && [...a, k: v][k] == v;\n",
    "q-set-twice": "    law setTwice(Map<string, int> a, string k, int v, int w) => [...[...a, k: v], k: w] == [...a, k: w];\n",
    "q-count-keys": "    law countIsKeys(Map<string, int> a) => a.count() == a.keys().count();\n",
    # lists and text
    "s-filter-count": "    law filterShrinks(List<int> items) => items.filter(x => x > 0).count() <= items.count();\n",
    "s-filter-twice": "    law filterTwice(List<int> items) => items.filter(x => x > 0).filter(x => x > 0) == items.filter(x => x > 0);\n",
    "s-map-sum": "    law sumOfMap(List<int> items) when items.count() < 100 => items.map(x => x + 1).sum() == items.sum() + items.count();\n",
    "s-map-count": "    law mapKeepsCount(List<int> items) => items.map(x => x * 2).count() == items.count();\n",
    "s-text": "    law lengthOfConcat(string a, string b) => (a + b).length() == a.length() + b.length();\n",
    "s-join": "    law joinCount(List<int> a, List<int> b) => [...a, ...b].count() == a.count() + b.count();\n",
    # recursion
    "r-even": "    public static bool isEven(int n) => n <= 0 ? true : Probe.isOdd(n - 1);\n    public static bool isOdd(int n) => n <= 0 ? false : Probe.isEven(n - 1);\n\n    law alwaysEven(int n) => Probe.isEven(n);\n",
    "r-odd": "    public static bool isEven(int n) => n <= 0 ? true : Probe.isOdd(n - 1);\n    public static bool isOdd(int n) => n <= 0 ? false : Probe.isEven(n - 1);\n\n    law neverEven(int n) => !Probe.isEven(n);\n",
    "r-nonsense": "    public static bool isEven(int n) => n <= 0 ? true : Probe.isOdd(n - 1);\n    public static bool isOdd(int n) => n <= 0 ? false : Probe.isEven(n - 1);\n\n    law nonsense(int n) => Probe.isEven(n) == Probe.isEven(n) && n == 7;\n",
    "r-three": "    public static bool isEven(int n) => n <= 0 ? true : Probe.isOdd(n - 1);\n    public static bool isOdd(int n) => n <= 0 ? false : Probe.isEven(n - 1);\n\n    law alwaysEven(int n) => Probe.isEven(n);\n    law neverEven(int n) => !Probe.isEven(n);\n    law nonsense(int n) => Probe.isEven(n) == Probe.isEven(n) && n == 7;\n",
    "r-true-even": "    public static bool isEven(int n) => n <= 0 ? true : Probe.isOdd(n - 1);\n    public static bool isOdd(int n) => n <= 0 ? false : Probe.isEven(n - 1);\n\n    law oddOrEven(int n) when n >= 0 => Probe.isEven(n) != Probe.isOdd(n);\n",
    "r-sum": "    public static int sumTo(int n) => n <= 0 ? 0 : n + Probe.sumTo(n - 1);\n\n    law closedForm(int n) when n >= 0 && n < 1000 => Probe.sumTo(n) == n * (n + 1) / 2;\n",
    "r-sum-pos": "    public static int sumTo(int n) => n <= 0 ? 0 : n + Probe.sumTo(n - 1);\n\n    law notNegative(int n) when n >= 0 && n < 1000 => Probe.sumTo(n) >= 0;\n",
    "r-fact": "    public static int fact(int n) => n <= 1 ? 1 : n * Probe.fact(n - 1);\n\n    law positive(int n) when n >= 0 && n < 20 => Probe.fact(n) > 0;\n",
    "r-fib": "    public static int fib(int n) => n <= 1 ? n : Probe.fib(n - 1) + Probe.fib(n - 2);\n\n    law nonNegative(int n) when n >= 0 && n < 40 => Probe.fib(n) >= 0;\n",
    "r-gcd": "    public static int gcd(int a, int b) => b == 0 ? a : Probe.gcd(b, a % b);\n\n    law gcdNotNegative(int a, int b) when a >= 0 && b >= 0 => Probe.gcd(a, b) >= 0;\n",
    "r-gcd-divides": "    public static int gcd(int a, int b) => b == 0 ? a : Probe.gcd(b, a % b);\n\n    law gcdDividesA(int a, int b) when a > 0 && b > 0 && a < 1000 && b < 1000 => a % Probe.gcd(a, b) == 0;\n",
    "r-collatz": "    public static int steps(int n) => n <= 1 ? 0 : (n % 2 == 0 ? 1 + Probe.steps(n / 2) : 1 + Probe.steps(3 * n + 1));\n\n    law collatzEnds(int n) when n > 0 && n < 1000 => Probe.steps(n) >= 0;\n",
    "r-count": "    public static int down(int n) => n <= 0 ? 0 : 1 + Probe.down(n - 1);\n\n    law countsDown(int n) when n >= 0 && n < 1000 => Probe.down(n) == n;\n",
}
for name, body in cases.items():
    folder = os.path.join(root, name, "app", "Shared")
    os.makedirs(folder, exist_ok=True)
    open(os.path.join(folder, "Probe.sharp"), "w").write(head + body + "}\n")
    open(os.path.join(root, name, "composer.json"), "w").write('{"type":"library","autoload":{"psr-4":{"App\\\\":"app/"}}}\n')
    open(os.path.join(root, name, "composer.lock"), "w").write("{}\n")
open(os.path.join(root, "names.txt"), "w").write("\n".join(cases) + "\n")
print(len(cases), "forms")
