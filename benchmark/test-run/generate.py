#!/usr/bin/env python3
"""Writes one app with its tests in PHP#, TypeScript, Python and PHP: the same classes and the same tests in each.

Usage: generate.py <folder> [modules]

A module is six source files and one test file of twenty tests, a hundred modules by default, so two thousand tests. Each
test makes its own objects, takes its clock and its store from a fake, and checks what the code answers. The folder gets
`sharp/`, `js/`, `py/` and `php/`. `js/` runs under Jest and Vitest, `py/` under pytest and `php/` under PHPUnit.
"""
import pathlib
import re
import sys

root = pathlib.Path(sys.argv[1])
modules = int(sys.argv[2]) if len(sys.argv) > 2 else 100


def write(path, text, module="@"):
    """Writes `text` with each `@` that no name follows as the module's number."""
    path = root / path
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(re.sub(r"@(?![a-z])", str(module), text.lstrip("\n")))


SHARP = {
    "Item": """
namespace App.M@;

public struct Item
{
    public Item(public string sku { get; }, public int price { get; }, public int quantity { get; }) { }

    public int total() => this.price * this.quantity;

    public Item discounted(int percent) => new Item(this.sku, this.price * (100 - percent) / 100, this.quantity);

    public static Item read(string line)
    {
        const parts = line.split(":");
        if (parts.count() != 3) {
            throw new ArgumentException(`"${line}" is not sku:price:quantity.`);
        }

        return new Item(parts[0], Int.parse(parts[1]).ok() ?? 0, Int.parse(parts[2]).ok() ?? 0);
    }
}
""",
    "Cart": """
namespace App.M@;

public class Cart
{
    private List<Item> items = [];

    public void add(Item item)
    {
        if (item.quantity <= 0) {
            throw new ArgumentException("A cart takes at least one of an item.");
        }
        this.items.add(item);
    }

    public int count() => this.items.count();

    public int total()
    {
        let sum = 0;
        for (const item of this.items) {
            sum += item.total();
        }

        return sum;
    }

    public List<string> skus() => this.items.map((Item item) => item.sku);
}
""",
    "Pricing": """
namespace App.M@;

public static class Pricing
{
    public static int tax(int cents) => cents * (19 + @ % 3) / 100;

    public static int shipping(int cents, int count)
    {
        if (cents > 5000) {
            return 0;
        }

        return count > 3 ? 300 + count * 50 : 300;
    }

    public static string money(int cents)
    {
        const rest = cents % 100;

        return rest < 10 ? `${cents / 100}.0${rest}` : `${cents / 100}.${rest}`;
    }
}
""",
    "Stock": """
namespace App.M@;

public class Stock
{
    private Map<string, int> held = [:];

    public void receive(string sku, int count)
    {
        this.held[sku] = this.of(sku) + count;
    }

    public int of(string sku) => this.held.get(sku) ?? 0;

    public bool take(string sku, int count)
    {
        const held = this.of(sku);
        if (held < count) {
            return false;
        }
        this.held[sku] = held - count;

        return true;
    }
}
""",
    "Orders": """
namespace App.M@;

public interface Orders
{
    int save(string line);

    string? find(int id);
}
""",
    "Checkout": """
namespace App.M@;

import Sharp.Time.Clock;

public class Checkout
{
    public Checkout(
        private Orders orders,
        private Clock clock,
    ) {}

    public int place(Cart cart)
    {
        if (cart.count() == 0) {
            throw new ArgumentException("An empty cart can't be placed.");
        }
        const total = cart.total();
        const due = total + Pricing.tax(total) + Pricing.shipping(total, cart.count());

        return this.orders.save(`${this.clock.now().epochSeconds} ${Pricing.money(due)} ${cart.skus().join(",")}`);
    }

    public string receipt(int id) => this.orders.find(id) ?? "no such order";
}
""",
}
SHARP_FAKE = """
namespace App.M@;

public class MemoryOrders : Orders
{
    private List<string> lines = [];

    public int save(string line)
    {
        this.lines.add(line);

        return this.lines.count();
    }

    public string? find(int id) => this.lines.getOrNull(id - 1);
}
"""
SHARP_TEST = """
namespace App.M@;

import Sharp.Testing.Expect;
import Sharp.Testing.FakeClock;
import Sharp.Testing.Test;
import Sharp.Time.Clock;
import Sharp.Time.Duration;
import Sharp.Time.Instant;

public class CheckoutTests
{
    public CheckoutTests(
        private Checkout checkout,
        private Cart cart,
        private Stock stock,
        private FakeClock clock,
    ) {}

    [Test]
    public void anItemTotals()
    {
        Expect.that(new Item(this.text("lamp"), 1250, 2).total() == 2500);
    }

    [Test]
    public void anItemIsDiscounted()
    {
        Expect.that(new Item(this.text("lamp"), 1250, 2).discounted(10).total() == 2250);
    }

    [Test]
    public void anItemIsRead()
    {
        Expect.that(Item.read("desk:45900:1").price == 45900);
    }

    [Test]
    public void aBrokenItemIsRefused()
    {
        Expect.throws<ArgumentException>(() => Item.read("desk:45900"));
    }

    [Test]
    public void aCartStartsEmpty()
    {
        Expect.that(this.cart.count() == 0);
    }

    [Test]
    public void aCartAddsUp()
    {
        this.cart.add(new Item("lamp", 1250, 2));
        this.cart.add(new Item("bulb", 199, 6));
        Expect.that(this.cart.total() == 3694);
        Expect.that(this.cart.count() == 2);
    }

    [Test]
    public void aCartNamesItsItems()
    {
        this.cart.add(new Item("lamp", 1250, 2));
        this.cart.add(new Item("bulb", 199, 6));
        Expect.that(this.cart.skus() == ["lamp", "bulb"]);
    }

    [Test]
    public void aCartRefusesNone()
    {
        Expect.throws<ArgumentException>(() => this.cart.add(new Item("lamp", 1250, 0)));
    }

    [Test]
    public void taxIsAPart()
    {
        Expect.that(Pricing.money(Pricing.tax(100_000)) == `${190 + @ % 3 * 10}.00`);
    }

    [Test]
    public void aLargeOrderShipsFree()
    {
        Expect.that(Pricing.money(Pricing.shipping(5001, 9)) == "0.00");
    }

    [Test]
    public void aSmallOrderShipsForThree()
    {
        Expect.that(Pricing.money(Pricing.shipping(4000, 3)) == "3.00");
    }

    [Test]
    public void manyItemsShipForMore()
    {
        Expect.that(Pricing.money(Pricing.shipping(4000, 4)) == "5.00");
    }

    [Test]
    public void moneyPadsItsCents()
    {
        Expect.that(Pricing.money(1205) == "12.05");
    }

    [Test]
    public void stockIsCounted()
    {
        this.stock.receive("lamp", 2);
        this.stock.receive("lamp", 3);
        Expect.that(this.stock.of("lamp") == 5);
    }

    [Test]
    public void stockIsTaken()
    {
        this.stock.receive("lamp", 2);
        Expect.that(this.stock.take("lamp", 2));
        Expect.that(this.stock.of("lamp") == 0);
    }

    [Test]
    public void stockNeverGoesBelowNone()
    {
        this.stock.receive("lamp", 2);
        Expect.that(!this.stock.take("lamp", 3));
        Expect.that(this.stock.of("lamp") == 2);
    }

    [Test]
    public void anOrderIsPlaced()
    {
        this.cart.add(new Item("desk", 45900, 1));
        Expect.that(this.checkout.place(this.cart) == 1);
        Expect.that(this.checkout.place(this.cart) == 2);
    }

    [Test]
    public void aReceiptHoldsItsTime()
    {
        this.cart.add(new Item("desk", 10000, 1));
        this.clock.advance(Duration.ofSeconds(60));
        const id = this.checkout.place(this.cart);
        Expect.that(this.checkout.receipt(id) == `1060 ${119 + @ % 3}.00 desk`);
    }

    [Test]
    public void anUnknownOrderHasNoReceipt()
    {
        Expect.that(this.checkout.receipt(7) == "no such order");
    }

    [Test]
    public void anEmptyCartIsRefused()
    {
        Expect.throws<ArgumentException>(() => this.checkout.place(this.cart));
    }

    private string text(string value) => value;
}

module : App.M@
{
    singleton Orders = MemoryOrders;
    singleton FakeClock = new FakeClock(new Instant(1000, 0));
    singleton Clock(FakeClock clock) = clock;
    transient Checkout = Checkout;
    transient Cart = Cart;
    transient Stock = Stock;
}
"""

JS = {
    "Item": """
export class Item {
    constructor(readonly sku: string, readonly price: number, readonly quantity: number) {}

    total(): number { return this.price * this.quantity; }

    discounted(percent: number): Item {
        return new Item(this.sku, Math.trunc(this.price * (100 - percent) / 100), this.quantity);
    }

    static read(line: string): Item {
        const parts = line.split(":");
        if (parts.length !== 3) {
            throw new RangeError(`"${line}" is not sku:price:quantity.`);
        }

        return new Item(parts[0]!, Number.parseInt(parts[1]!, 10), Number.parseInt(parts[2]!, 10));
    }
}
""",
    "Cart": """
import type { Item } from "./Item";

export class Cart {
    private items: Item[] = [];

    add(item: Item): void {
        if (item.quantity <= 0) {
            throw new RangeError("A cart takes at least one of an item.");
        }
        this.items.push(item);
    }

    count(): number { return this.items.length; }

    total(): number {
        let sum = 0;
        for (const item of this.items) {
            sum += item.total();
        }

        return sum;
    }

    skus(): string[] { return this.items.map((item) => item.sku); }
}
""",
    "Pricing": """
export function tax(cents: number): number { return Math.trunc(cents * (19 + @ % 3) / 100); }

export function shipping(cents: number, count: number): number {
    if (cents > 5000) {
        return 0;
    }

    return count > 3 ? 300 + count * 50 : 300;
}

export function money(cents: number): string {
    return `${Math.trunc(cents / 100)}.${String(cents % 100).padStart(2, "0")}`;
}
""",
    "Stock": """
export class Stock {
    private held = new Map<string, number>();

    receive(sku: string, count: number): void { this.held.set(sku, this.of(sku) + count); }

    of(sku: string): number { return this.held.get(sku) ?? 0; }

    take(sku: string, count: number): boolean {
        const held = this.of(sku);
        if (held < count) {
            return false;
        }
        this.held.set(sku, held - count);

        return true;
    }
}
""",
    "Orders": """
export interface Orders {
    save(line: string): number;
    find(id: number): string | undefined;
}

export interface Clock {
    now(): number;
}
""",
    "Checkout": """
import type { Cart } from "./Cart";
import type { Clock, Orders } from "./Orders";
import { money, shipping, tax } from "./Pricing";

export class Checkout {
    constructor(private orders: Orders, private clock: Clock) {}

    place(cart: Cart): number {
        if (cart.count() === 0) {
            throw new RangeError("An empty cart can't be placed.");
        }
        const total = cart.total();
        const due = total + tax(total) + shipping(total, cart.count());

        return this.orders.save(`${this.clock.now()} ${money(due)} ${cart.skus().join(",")}`);
    }

    receipt(id: number): string { return this.orders.find(id) ?? "no such order"; }
}
""",
}
JS_TEST = """
import { Cart } from "../../app/M@/Cart";
import { Checkout } from "../../app/M@/Checkout";
import { Item } from "../../app/M@/Item";
import type { Clock, Orders } from "../../app/M@/Orders";
import { money, shipping, tax } from "../../app/M@/Pricing";
import { Stock } from "../../app/M@/Stock";

class MemoryOrders implements Orders {
    private lines: string[] = [];
    save(line: string): number { return this.lines.push(line); }
    find(id: number): string | undefined { return this.lines[id - 1]; }
}

class FakeClock implements Clock {
    constructor(private at: number) {}
    now(): number { return this.at; }
    advance(seconds: number): void { this.at += seconds; }
}

describe("checkout", () => {
    let cart: Cart;
    let stock: Stock;
    let clock: FakeClock;
    let checkout: Checkout;
    beforeEach(() => {
        cart = new Cart();
        stock = new Stock();
        clock = new FakeClock(1000);
        checkout = new Checkout(new MemoryOrders(), clock);
    });

    test("an item totals", () => { expect(new Item("lamp", 1250, 2).total()).toBe(2500); });
    test("an item is discounted", () => { expect(new Item("lamp", 1250, 2).discounted(10).total()).toBe(2250); });
    test("an item is read", () => { expect(Item.read("desk:45900:1").price).toBe(45900); });
    test("a broken item is refused", () => { expect(() => Item.read("desk:45900")).toThrow(RangeError); });
    test("a cart starts empty", () => { expect(cart.count()).toBe(0); });
    test("a cart adds up", () => {
        cart.add(new Item("lamp", 1250, 2));
        cart.add(new Item("bulb", 199, 6));
        expect(cart.total()).toBe(3694);
        expect(cart.count()).toBe(2);
    });
    test("a cart names its items", () => {
        cart.add(new Item("lamp", 1250, 2));
        cart.add(new Item("bulb", 199, 6));
        expect(cart.skus()).toEqual(["lamp", "bulb"]);
    });
    test("a cart refuses none", () => { expect(() => cart.add(new Item("lamp", 1250, 0))).toThrow(RangeError); });
    test("tax is a part", () => { expect(money(tax(100_000))).toBe(`${190 + @ % 3 * 10}.00`); });
    test("a large order ships free", () => { expect(money(shipping(5001, 9))).toBe("0.00"); });
    test("a small order ships for three", () => { expect(money(shipping(4000, 3))).toBe("3.00"); });
    test("many items ship for more", () => { expect(money(shipping(4000, 4))).toBe("5.00"); });
    test("money pads its cents", () => { expect(money(1205)).toBe("12.05"); });
    test("stock is counted", () => {
        stock.receive("lamp", 2);
        stock.receive("lamp", 3);
        expect(stock.of("lamp")).toBe(5);
    });
    test("stock is taken", () => {
        stock.receive("lamp", 2);
        expect(stock.take("lamp", 2)).toBe(true);
        expect(stock.of("lamp")).toBe(0);
    });
    test("stock never goes below none", () => {
        stock.receive("lamp", 2);
        expect(stock.take("lamp", 3)).toBe(false);
        expect(stock.of("lamp")).toBe(2);
    });
    test("an order is placed", () => {
        cart.add(new Item("desk", 45900, 1));
        expect(checkout.place(cart)).toBe(1);
        expect(checkout.place(cart)).toBe(2);
    });
    test("a receipt holds its time", () => {
        cart.add(new Item("desk", 10000, 1));
        clock.advance(60);
        expect(checkout.receipt(checkout.place(cart))).toBe(`1060 ${119 + @ % 3}.00 desk`);
    });
    test("an unknown order has no receipt", () => { expect(checkout.receipt(7)).toBe("no such order"); });
    test("an empty cart is refused", () => { expect(() => checkout.place(cart)).toThrow(RangeError); });
});
"""

PY = {
    "item": """
from __future__ import annotations

from dataclasses import dataclass


@dataclass(frozen=True)
class Item:
    sku: str
    price: int
    quantity: int

    def total(self) -> int:
        return self.price * self.quantity

    def discounted(self, percent: int) -> Item:
        return Item(self.sku, self.price * (100 - percent) // 100, self.quantity)

    @staticmethod
    def read(line: str) -> Item:
        parts = line.split(":")
        if len(parts) != 3:
            raise ValueError(f'"{line}" is not sku:price:quantity.')
        return Item(parts[0], int(parts[1]), int(parts[2]))
""",
    "cart": """
from app.m@.item import Item


class Cart:
    def __init__(self) -> None:
        self._items: list[Item] = []

    def add(self, item: Item) -> None:
        if item.quantity <= 0:
            raise ValueError("A cart takes at least one of an item.")
        self._items.append(item)

    def count(self) -> int:
        return len(self._items)

    def total(self) -> int:
        return sum(item.total() for item in self._items)

    def skus(self) -> list[str]:
        return [item.sku for item in self._items]
""",
    "pricing": """
def tax(cents: int) -> int:
    return cents * (19 + @ % 3) // 100


def shipping(cents: int, count: int) -> int:
    if cents > 5000:
        return 0
    return 300 + count * 50 if count > 3 else 300


def money(cents: int) -> str:
    return f"{cents // 100}.{cents % 100:02}"
""",
    "stock": """
class Stock:
    def __init__(self) -> None:
        self._held: dict[str, int] = {}

    def receive(self, sku: str, count: int) -> None:
        self._held[sku] = self.of(sku) + count

    def of(self, sku: str) -> int:
        return self._held.get(sku, 0)

    def take(self, sku: str, count: int) -> bool:
        held = self.of(sku)
        if held < count:
            return False
        self._held[sku] = held - count
        return True
""",
    "orders": """
from typing import Protocol


class Orders(Protocol):
    def save(self, line: str) -> int: ...

    def find(self, id: int) -> str | None: ...


class Clock(Protocol):
    def now(self) -> int: ...
""",
    "checkout": """
from app.m@.cart import Cart
from app.m@.orders import Clock, Orders
from app.m@.pricing import money, shipping, tax


class Checkout:
    def __init__(self, orders: Orders, clock: Clock) -> None:
        self._orders = orders
        self._clock = clock

    def place(self, cart: Cart) -> int:
        if cart.count() == 0:
            raise ValueError("An empty cart can't be placed.")
        total = cart.total()
        due = total + tax(total) + shipping(total, cart.count())
        return self._orders.save(f"{self._clock.now()} {money(due)} {','.join(cart.skus())}")

    def receipt(self, id: int) -> str:
        return self._orders.find(id) or "no such order"
""",
}
PY_TEST = """
import pytest

from app.m@.cart import Cart
from app.m@.checkout import Checkout
from app.m@.item import Item
from app.m@.pricing import money, shipping, tax
from app.m@.stock import Stock


class MemoryOrders:
    def __init__(self):
        self.lines = []

    def save(self, line):
        self.lines.append(line)
        return len(self.lines)

    def find(self, id):
        return self.lines[id - 1] if 0 < id <= len(self.lines) else None


class FakeClock:
    def __init__(self, at):
        self.at = at

    def now(self):
        return self.at

    def advance(self, seconds):
        self.at += seconds


@pytest.fixture
def cart():
    return Cart()


@pytest.fixture
def stock():
    return Stock()


@pytest.fixture
def clock():
    return FakeClock(1000)


@pytest.fixture
def checkout(clock):
    return Checkout(MemoryOrders(), clock)


def test_an_item_totals():
    assert Item("lamp", 1250, 2).total() == 2500


def test_an_item_is_discounted():
    assert Item("lamp", 1250, 2).discounted(10).total() == 2250


def test_an_item_is_read():
    assert Item.read("desk:45900:1").price == 45900


def test_a_broken_item_is_refused():
    with pytest.raises(ValueError):
        Item.read("desk:45900")


def test_a_cart_starts_empty(cart):
    assert cart.count() == 0


def test_a_cart_adds_up(cart):
    cart.add(Item("lamp", 1250, 2))
    cart.add(Item("bulb", 199, 6))
    assert cart.total() == 3694
    assert cart.count() == 2


def test_a_cart_names_its_items(cart):
    cart.add(Item("lamp", 1250, 2))
    cart.add(Item("bulb", 199, 6))
    assert cart.skus() == ["lamp", "bulb"]


def test_a_cart_refuses_none(cart):
    with pytest.raises(ValueError):
        cart.add(Item("lamp", 1250, 0))


def test_tax_is_a_part():
    assert money(tax(100_000)) == f"{190 + @ % 3 * 10}.00"


def test_a_large_order_ships_free():
    assert money(shipping(5001, 9)) == "0.00"


def test_a_small_order_ships_for_three():
    assert money(shipping(4000, 3)) == "3.00"


def test_many_items_ship_for_more():
    assert money(shipping(4000, 4)) == "5.00"


def test_money_pads_its_cents():
    assert money(1205) == "12.05"


def test_stock_is_counted(stock):
    stock.receive("lamp", 2)
    stock.receive("lamp", 3)
    assert stock.of("lamp") == 5


def test_stock_is_taken(stock):
    stock.receive("lamp", 2)
    assert stock.take("lamp", 2)
    assert stock.of("lamp") == 0


def test_stock_never_goes_below_none(stock):
    stock.receive("lamp", 2)
    assert not stock.take("lamp", 3)
    assert stock.of("lamp") == 2


def test_an_order_is_placed(cart, checkout):
    cart.add(Item("desk", 45900, 1))
    assert checkout.place(cart) == 1
    assert checkout.place(cart) == 2


def test_a_receipt_holds_its_time(cart, checkout, clock):
    cart.add(Item("desk", 10000, 1))
    clock.advance(60)
    assert checkout.receipt(checkout.place(cart)) == f"1060 {119 + @ % 3}.00 desk"


def test_an_unknown_order_has_no_receipt(checkout):
    assert checkout.receipt(7) == "no such order"


def test_an_empty_cart_is_refused(cart, checkout):
    with pytest.raises(ValueError):
        checkout.place(cart)
"""

PHP = {
    "Item": """
final readonly class Item
{
    public function __construct(public string $sku, public int $price, public int $quantity) {}

    public function total(): int
    {
        return $this->price * $this->quantity;
    }

    public function discounted(int $percent): self
    {
        return new self($this->sku, intdiv($this->price * (100 - $percent), 100), $this->quantity);
    }

    public static function read(string $line): self
    {
        $parts = explode(':', $line);
        if (count($parts) !== 3) {
            throw new \\InvalidArgumentException("\\"$line\\" is not sku:price:quantity.");
        }

        return new self($parts[0], (int) $parts[1], (int) $parts[2]);
    }
}
""",
    "Cart": """
final class Cart
{
    /** @var list<Item> */
    private array $items = [];

    public function add(Item $item): void
    {
        if ($item->quantity <= 0) {
            throw new \\InvalidArgumentException('A cart takes at least one of an item.');
        }
        $this->items[] = $item;
    }

    public function count(): int
    {
        return count($this->items);
    }

    public function total(): int
    {
        $sum = 0;
        foreach ($this->items as $item) {
            $sum += $item->total();
        }

        return $sum;
    }

    /** @return list<string> */
    public function skus(): array
    {
        return array_map(fn (Item $item) => $item->sku, $this->items);
    }
}
""",
    "Pricing": """
final class Pricing
{
    public static function tax(int $cents): int
    {
        return intdiv($cents * (19 + @ % 3), 100);
    }

    public static function shipping(int $cents, int $count): int
    {
        if ($cents > 5000) {
            return 0;
        }

        return $count > 3 ? 300 + $count * 50 : 300;
    }

    public static function money(int $cents): string
    {
        return sprintf('%d.%02d', intdiv($cents, 100), $cents % 100);
    }
}
""",
    "Stock": """
final class Stock
{
    /** @var array<string, int> */
    private array $held = [];

    public function receive(string $sku, int $count): void
    {
        $this->held[$sku] = $this->of($sku) + $count;
    }

    public function of(string $sku): int
    {
        return $this->held[$sku] ?? 0;
    }

    public function take(string $sku, int $count): bool
    {
        $held = $this->of($sku);
        if ($held < $count) {
            return false;
        }
        $this->held[$sku] = $held - $count;

        return true;
    }
}
""",
    "Orders": """
interface Orders
{
    public function save(string $line): int;

    public function find(int $id): ?string;
}
""",
    "Clock": """
interface Clock
{
    public function now(): int;
}
""",
    "Checkout": """
final class Checkout
{
    public function __construct(private Orders $orders, private Clock $clock) {}

    public function place(Cart $cart): int
    {
        if ($cart->count() === 0) {
            throw new \\InvalidArgumentException("An empty cart can't be placed.");
        }
        $total = $cart->total();
        $due = $total + Pricing::tax($total) + Pricing::shipping($total, $cart->count());

        return $this->orders->save($this->clock->now() . ' ' . Pricing::money($due) . ' ' . implode(',', $cart->skus()));
    }

    public function receipt(int $id): string
    {
        return $this->orders->find($id) ?? 'no such order';
    }
}
""",
}
PHP_TEST = """
<?php

declare(strict_types=1);

namespace App\\Tests\\M@;

use App\\M@\\{Cart, Checkout, Clock, Item, Orders, Pricing, Stock};
use PHPUnit\\Framework\\TestCase;

final class MemoryOrders implements Orders
{
    private array $lines = [];

    public function save(string $line): int
    {
        $this->lines[] = $line;

        return count($this->lines);
    }

    public function find(int $id): ?string
    {
        return $this->lines[$id - 1] ?? null;
    }
}

final class FakeClock implements Clock
{
    public function __construct(private int $at) {}

    public function now(): int
    {
        return $this->at;
    }

    public function advance(int $seconds): void
    {
        $this->at += $seconds;
    }
}

final class CheckoutTest extends TestCase
{
    private Cart $cart;
    private Stock $stock;
    private FakeClock $clock;
    private Checkout $checkout;

    protected function setUp(): void
    {
        $this->cart = new Cart();
        $this->stock = new Stock();
        $this->clock = new FakeClock(1000);
        $this->checkout = new Checkout(new MemoryOrders(), $this->clock);
    }

    public function testAnItemTotals(): void { self::assertSame(2500, (new Item('lamp', 1250, 2))->total()); }

    public function testAnItemIsDiscounted(): void { self::assertSame(2250, (new Item('lamp', 1250, 2))->discounted(10)->total()); }

    public function testAnItemIsRead(): void { self::assertSame(45900, Item::read('desk:45900:1')->price); }

    public function testABrokenItemIsRefused(): void
    {
        $this->expectException(\\InvalidArgumentException::class);
        Item::read('desk:45900');
    }

    public function testACartStartsEmpty(): void { self::assertSame(0, $this->cart->count()); }

    public function testACartAddsUp(): void
    {
        $this->cart->add(new Item('lamp', 1250, 2));
        $this->cart->add(new Item('bulb', 199, 6));
        self::assertSame(3694, $this->cart->total());
        self::assertSame(2, $this->cart->count());
    }

    public function testACartNamesItsItems(): void
    {
        $this->cart->add(new Item('lamp', 1250, 2));
        $this->cart->add(new Item('bulb', 199, 6));
        self::assertSame(['lamp', 'bulb'], $this->cart->skus());
    }

    public function testACartRefusesNone(): void
    {
        $this->expectException(\\InvalidArgumentException::class);
        $this->cart->add(new Item('lamp', 1250, 0));
    }

    public function testTaxIsAPart(): void { self::assertSame((190 + @ % 3 * 10) . '.00', Pricing::money(Pricing::tax(100_000))); }

    public function testALargeOrderShipsFree(): void { self::assertSame('0.00', Pricing::money(Pricing::shipping(5001, 9))); }

    public function testASmallOrderShipsForThree(): void { self::assertSame('3.00', Pricing::money(Pricing::shipping(4000, 3))); }

    public function testManyItemsShipForMore(): void { self::assertSame('5.00', Pricing::money(Pricing::shipping(4000, 4))); }

    public function testMoneyPadsItsCents(): void { self::assertSame('12.05', Pricing::money(1205)); }

    public function testStockIsCounted(): void
    {
        $this->stock->receive('lamp', 2);
        $this->stock->receive('lamp', 3);
        self::assertSame(5, $this->stock->of('lamp'));
    }

    public function testStockIsTaken(): void
    {
        $this->stock->receive('lamp', 2);
        self::assertTrue($this->stock->take('lamp', 2));
        self::assertSame(0, $this->stock->of('lamp'));
    }

    public function testStockNeverGoesBelowNone(): void
    {
        $this->stock->receive('lamp', 2);
        self::assertFalse($this->stock->take('lamp', 3));
        self::assertSame(2, $this->stock->of('lamp'));
    }

    public function testAnOrderIsPlaced(): void
    {
        $this->cart->add(new Item('desk', 45900, 1));
        self::assertSame(1, $this->checkout->place($this->cart));
        self::assertSame(2, $this->checkout->place($this->cart));
    }

    public function testAReceiptHoldsItsTime(): void
    {
        $this->cart->add(new Item('desk', 10000, 1));
        $this->clock->advance(60);
        $id = $this->checkout->place($this->cart);
        self::assertSame('1060 ' . (119 + @ % 3) . '.00 desk', $this->checkout->receipt($id));
    }

    public function testAnUnknownOrderHasNoReceipt(): void { self::assertSame('no such order', $this->checkout->receipt(7)); }

    public function testAnEmptyCartIsRefused(): void
    {
        $this->expectException(\\InvalidArgumentException::class);
        $this->checkout->place($this->cart);
    }
}
"""

write("sharp/sharp.toml", '[workspace]\nname = "app/shop"\nversion = "0.1.0"\nnamespace = "App"\nlibrary = true\n\n[dependencies]\n')
write("sharp/app/Module.sharp", "namespace App;\n\nmodule\n{}\n")
write("js/package.json", '{"private": true}\n')
write("js/tsconfig.json", '{"compilerOptions": {"target": "es2024", "module": "commonjs", "strict": true}}\n')
write("js/jest.config.js", 'module.exports = { testMatch: ["**/tests/**/*.test.ts"], transform: { "\\\\.ts$": "@swc/jest" } };\n')
write("js/.swcrc", '{"jsc": {"parser": {"syntax": "typescript"}, "target": "es2024"}, "module": {"type": "commonjs"}}\n')
write("js/vitest.config.mjs", 'export default { test: { globals: true, include: ["tests/**/*.test.ts"] } };\n')
write("py/pytest.ini", "[pytest]\ntestpaths = tests\npythonpath = .\naddopts = --import-mode=importlib\n")
write("py/app/__init__.py", "")
write("php/phpunit.xml", '<phpunit bootstrap="autoload.php" cacheDirectory=".phpunit.cache">\n  <testsuites><testsuite name="all"><directory>tests</directory></testsuite></testsuites>\n</phpunit>\n')
write("php/autoload.php", """
<?php

spl_autoload_register(function (string $class): void {
    $path = __DIR__ . '/app/' . strtr(substr($class, 4), '\\\\', '/') . '.php';
    if (str_starts_with($class, 'App\\\\') && is_file($path)) {
        require $path;
    }
});
""")
for m in range(1, modules + 1):
    for name, text in SHARP.items():
        write(f"sharp/app/M{m}/{name}.sharp", text, m)
    write(f"sharp/tests/M{m}/MemoryOrders.sharp", SHARP_FAKE, m)
    write(f"sharp/tests/M{m}/CheckoutTests.sharp", SHARP_TEST, m)
    for name, text in JS.items():
        write(f"js/app/M{m}/{name}.ts", text, m)
    write(f"js/tests/M{m}/Checkout.test.ts", JS_TEST, m)
    write(f"py/app/m{m}/__init__.py", "")
    for name, text in PY.items():
        write(f"py/app/m{m}/{name}.py", text, m)
    write(f"py/tests/m{m}/test_checkout.py", PY_TEST, m)
    for name, text in PHP.items():
        write(f"php/app/M{m}/{name}.php", f"<?php\n\ndeclare(strict_types=1);\n\nnamespace App\\M{m};\n\n" + text.lstrip("\n"), m)
    write(f"php/tests/M{m}/CheckoutTest.php", PHP_TEST, m)
