#!/usr/bin/env python3
"""Writes one app three times, in PHP#, Go and TypeScript: the same files, methods and tests in each.

Usage: generate.py <folder> [files]

`files` source files, 500 by default, ten to a module, and one test file of ten tests to a module. Each module's service
calls the module before it, so the program reaches every file. The folder gets `sharp/`, `go/` and `bun/`.
"""
import pathlib
import sys

root = pathlib.Path(sys.argv[1])
modules = int(sys.argv[2] if len(sys.argv) > 2 else 500) // 10


def write(path, text):
    path = root / path
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text.lstrip("\n"))


def fill(text, m):
    return text.replace("@B", str(m - 1)).replace("@", str(m))


SHARP = {
    "Item": """
namespace App.M@;

internal struct Item
{
    internal Item(internal string sku { get; }, internal int price { get; }, internal int quantity { get; }) { }

    internal int total() => this.price * this.quantity;

    internal Item discounted(int percent) => new Item(this.sku, this.price * (100 - percent) / 100, this.quantity);

    internal bool isLarge() => this.total() > 1000 + @;
}
""",
    "Status": """
namespace App.M@;

internal enum Status
{
    case Open;
    case Paid;
    case Shipped;
    case Refunded;

    internal string label() => match (this) {
        Status.Open => "Awaiting payment @",
        Status.Paid => "Paid @",
        Status.Shipped => "On its way @",
        Status.Refunded => "Refunded @",
    };

    internal bool isFinal() => match (this) {
        Status.Open => false,
        Status.Paid => false,
        Status.Shipped => true,
        Status.Refunded => true,
    };
}
""",
    "Cart": """
namespace App.M@;

internal class Cart
{
    private List<Item> items = [];

    internal void add(Item item)
    {
        if (item.quantity <= 0) {
            throw new ArgumentException("A cart takes at least one of an item.");
        }
        this.items.add(item);
    }

    internal int count() => this.items.count();

    internal int total()
    {
        let sum = 0;
        for (const item of this.items) {
            sum += item.total();
        }

        return sum;
    }

    internal int large()
    {
        let found = 0;
        for (const item of this.items) {
            if (item.isLarge()) {
                found += 1;
            }
        }

        return found;
    }
}
""",
    "Pricing": """
namespace App.M@;

internal static class Pricing
{
    internal static int tax(int cents) => cents * (19 + @ % 3) / 100;

    internal static int shipping(int cents, int count)
    {
        if (cents > 5000) {
            return 0;
        }
        if (count > 3) {
            return 300 + count * 50;
        }

        return 300;
    }

    internal static int compound(int cents, int years)
    {
        let value = cents;
        for (let year = 0; year < years; year++) {
            value += value * 3 / 100;
        }

        return value;
    }
}
""",
    "Label": """
namespace App.M@;

internal static class Label
{
    internal static string money(int cents)
    {
        const whole = cents / 100;
        const rest = cents % 100;

        return rest < 10 ? `${whole}.0${rest}` : `${whole}.${rest}`;
    }

    internal static string line(Item item) => `${item.quantity} x ${item.sku} at ${Label.money(item.price)}`;
}
""",
    "Stock": """
namespace App.M@;

internal class Stock
{
    private Map<string, int> held = [:];

    internal void receive(string sku, int count)
    {
        this.held[sku] = (this.held.get(sku) ?? 0) + count;
    }

    internal int of(string sku) => this.held.get(sku) ?? 0;

    internal bool take(string sku, int count)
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
    "Stats": """
namespace App.M@;

internal static class Stats
{
    internal static int largest(List<int> values)
    {
        let found = 0;
        for (const value of values) {
            if (value > found) {
                found = value;
            }
        }

        return found;
    }

    internal static int mean(List<int> values)
    {
        if (values.count() == 0) {
            return 0;
        }
        let sum = 0;
        for (const value of values) {
            sum += value;
        }

        return sum / values.count();
    }
}
""",
    "Reader": """
namespace App.M@;

internal static class Reader
{
    internal static Item read(string line)
    {
        const parts = line.split(":");
        if (parts.count() != 3) {
            throw new ArgumentException(`"${line}" is not sku:price:quantity.`);
        }

        return new Item(parts[0], Reader.number(parts[1]), Reader.number(parts[2]));
    }

    private static int number(string text) => Int.parse(text).ok() ?? 0;
}
""",
    "Report": """
namespace App.M@;

internal class Report
{
    private List<string> lines = [];

    internal void item(Item item)
    {
        this.lines.add(Label.line(item));
    }

    internal void status(Status status)
    {
        this.lines.add(status.isFinal() ? `${status.label()}, closed` : status.label());
    }

    internal string text() => this.lines.join("\\n");
}
""",
    "Service": """
namespace App.M@;
#IMPORT
public class Service
{
    private Cart cart = new Cart();
    private Stock stock = new Stock();
    private Report report = new Report();

    public int run(int seed)
    {
        for (const line of ["lamp:1250:2", "desk:45900:1", "bulb:199:6"]) {
            const item = Reader.read(line);
            this.stock.receive(item.sku, item.quantity + seed % 5);
            if (this.stock.take(item.sku, item.quantity)) {
                this.cart.add(item.discounted(seed % 10));
                this.report.item(item);
            }
        }
        this.report.status(this.cart.large() > 1 ? Status.Shipped : Status.Paid);
        const total = this.cart.total();
        const due = total + Pricing.tax(total) + Pricing.shipping(total, this.cart.count());
        const grown = Pricing.compound(due, 2 + @ % 4);
        const middle = Stats.mean([total, due, grown]) + Stats.largest([total, due]) + this.report.text().length();

        return #BEFORE;
    }
}
""",
}
SHARP_TEST = """
namespace App.M@;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;

public class ServiceTests
{
    [Test]
    public void itemTotals()
    {
        Expect.that(`${new Item("lamp", 1250, 2).total()}` == "2500");
    }

    [Test]
    public void statusReads()
    {
        Expect.that(Status.Paid.label() == "Paid @");
    }

    [Test]
    public void cartAddsUp()
    {
        const cart = new Cart();
        cart.add(new Item("lamp", 1250, 2));
        cart.add(new Item("bulb", 199, 6));
        Expect.that(cart.total() == 3694);
        Expect.that(cart.count() == 2);
    }

    [Test]
    public void taxes()
    {
        Expect.that(`${Pricing.tax(1000)}` == `${10 * (19 + @ % 3)}`);
    }

    [Test]
    public void ships()
    {
        Expect.that(`${Pricing.shipping(100, 4)} ${Pricing.shipping(9000, 4)}` == "500 0");
    }

    [Test]
    public void labels()
    {
        Expect.that(Label.money(1205) == "12.05");
        Expect.that(Label.line(new Item("lamp", 1250, 2)) == "2 x lamp at 12.50");
    }

    [Test]
    public void stocks()
    {
        const stock = new Stock();
        stock.receive("lamp", 2);
        stock.receive("lamp", 3);
        Expect.that(stock.of("lamp") == 5);
    }

    [Test]
    public void averages()
    {
        Expect.that(Stats.mean([1, 2, 6]) == 3);
        Expect.that(Stats.largest([1, 2, 6]) == 6);
    }

    [Test]
    public void reads()
    {
        Expect.that(Reader.read("desk:45900:1").price == 45900);
        const report = new Report();
        report.item(Reader.read("desk:45900:1"));
        report.status(Status.Open);
        Expect.that(report.text() == "1 x desk at 459.00\\nAwaiting payment @");
    }

    [Test]
    public void serves()
    {
        Expect.that(new Service().run(@) > 0);
    }
}
"""

GO = {
    "item": """
package m@

type Item struct {
	Sku      string
	Price    int
	Quantity int
}

func (i Item) Total() int { return i.Price * i.Quantity }

func (i Item) discounted(percent int) Item {
	return Item{i.Sku, i.Price * (100 - percent) / 100, i.Quantity}
}

func (i Item) isLarge() bool { return i.Total() > 1000+@ }
""",
    "status": """
package m@

type Status int

const (
	Open Status = iota
	Paid
	Shipped
	Refunded
)

func (s Status) Label() string {
	switch s {
	case Open:
		return "Awaiting payment @"
	case Paid:
		return "Paid @"
	case Shipped:
		return "On its way @"
	default:
		return "Refunded @"
	}
}

func (s Status) isFinal() bool { return s == Shipped || s == Refunded }
""",
    "cart": """
package m@

type Cart struct{ items []Item }

func (c *Cart) Add(item Item) {
	if item.Quantity <= 0 {
		panic("A cart takes at least one of an item.")
	}
	c.items = append(c.items, item)
}

func (c *Cart) Count() int { return len(c.items) }

func (c *Cart) Total() int {
	sum := 0
	for _, item := range c.items {
		sum += item.Total()
	}
	return sum
}

func (c *Cart) large() int {
	found := 0
	for _, item := range c.items {
		if item.isLarge() {
			found++
		}
	}
	return found
}
""",
    "pricing": """
package m@

func Tax(cents int) int { return cents * (19 + @%3) / 100 }

func Shipping(cents, count int) int {
	if cents > 5000 {
		return 0
	}
	if count > 3 {
		return 300 + count*50
	}
	return 300
}

func compound(cents, years int) int {
	value := cents
	for year := 0; year < years; year++ {
		value += value * 3 / 100
	}
	return value
}
""",
    "label": """
package m@

import "fmt"

func Money(cents int) string {
	whole, rest := cents/100, cents%100
	if rest < 10 {
		return fmt.Sprintf("%d.0%d", whole, rest)
	}
	return fmt.Sprintf("%d.%d", whole, rest)
}

func Line(item Item) string {
	return fmt.Sprintf("%d x %s at %s", item.Quantity, item.Sku, Money(item.Price))
}
""",
    "stock": """
package m@

type Stock struct{ held map[string]int }

func NewStock() *Stock { return &Stock{held: map[string]int{}} }

func (s *Stock) Receive(sku string, count int) { s.held[sku] += count }

func (s *Stock) Of(sku string) int { return s.held[sku] }

func (s *Stock) take(sku string, count int) bool {
	held := s.Of(sku)
	if held < count {
		return false
	}
	s.held[sku] = held - count
	return true
}
""",
    "stats": """
package m@

func Largest(values []int) int {
	found := 0
	for _, value := range values {
		if value > found {
			found = value
		}
	}
	return found
}

func Mean(values []int) int {
	if len(values) == 0 {
		return 0
	}
	sum := 0
	for _, value := range values {
		sum += value
	}
	return sum / len(values)
}
""",
    "reader": """
package m@

import (
	"fmt"
	"strconv"
	"strings"
)

func Read(line string) Item {
	parts := strings.Split(line, ":")
	if len(parts) != 3 {
		panic(fmt.Sprintf("%q is not sku:price:quantity.", line))
	}
	return Item{parts[0], number(parts[1]), number(parts[2])}
}

func number(text string) int {
	value, err := strconv.Atoi(text)
	if err != nil {
		return 0
	}
	return value
}
""",
    "report": """
package m@

import "strings"

type Report struct{ lines []string }

func (r *Report) Item(item Item) { r.lines = append(r.lines, Line(item)) }

func (r *Report) Status(status Status) {
	if status.isFinal() {
		r.lines = append(r.lines, status.Label()+", closed")
	} else {
		r.lines = append(r.lines, status.Label())
	}
}

func (r *Report) Text() string { return strings.Join(r.lines, "\\n") }
""",
    "service": """
package m@
#IMPORT
type Service struct {
	cart   Cart
	stock  *Stock
	report Report
}

func NewService() *Service { return &Service{stock: NewStock()} }

func (s *Service) Run(seed int) int {
	for _, line := range []string{"lamp:1250:2", "desk:45900:1", "bulb:199:6"} {
		item := Read(line)
		s.stock.Receive(item.Sku, item.Quantity+seed%5)
		if s.stock.take(item.Sku, item.Quantity) {
			s.cart.Add(item.discounted(seed % 10))
			s.report.Item(item)
		}
	}
	if s.cart.large() > 1 {
		s.report.Status(Shipped)
	} else {
		s.report.Status(Paid)
	}
	total := s.cart.Total()
	due := total + Tax(total) + Shipping(total, s.cart.Count())
	grown := compound(due, 2+@%4)
	middle := Mean([]int{total, due, grown}) + Largest([]int{total, due}) + len(s.report.Text())
	return #BEFORE
}
""",
}
GO_TEST = """
package m@

import "testing"

func that(t *testing.T, held bool) {
	t.Helper()
	if !held {
		t.Fatal("expected it to hold")
	}
}

func TestItemTotals(t *testing.T) { that(t, Item{"lamp", 1250, 2}.Total() == 2500) }

func TestStatusReads(t *testing.T) { that(t, Paid.Label() == "Paid @") }

func TestCartAddsUp(t *testing.T) {
	cart := Cart{}
	cart.Add(Item{"lamp", 1250, 2})
	cart.Add(Item{"bulb", 199, 6})
	that(t, cart.Total() == 3694)
	that(t, cart.Count() == 2)
}

func TestTaxes(t *testing.T) { that(t, Tax(1000) == 10*(19+@%3)) }

func TestShips(t *testing.T) {
	that(t, Shipping(100, 4) == 500)
	that(t, Shipping(9000, 4) == 0)
}

func TestLabels(t *testing.T) {
	that(t, Money(1205) == "12.05")
	that(t, Line(Item{"lamp", 1250, 2}) == "2 x lamp at 12.50")
}

func TestStocks(t *testing.T) {
	stock := NewStock()
	stock.Receive("lamp", 2)
	stock.Receive("lamp", 3)
	that(t, stock.Of("lamp") == 5)
}

func TestAverages(t *testing.T) {
	that(t, Mean([]int{1, 2, 6}) == 3)
	that(t, Largest([]int{1, 2, 6}) == 6)
}

func TestReads(t *testing.T) {
	that(t, Read("desk:45900:1").Price == 45900)
	report := Report{}
	report.Item(Read("desk:45900:1"))
	report.Status(Open)
	that(t, report.Text() == "1 x desk at 459.00\\nAwaiting payment @")
}

func TestServes(t *testing.T) { that(t, NewService().Run(@) > 0) }
"""

BUN = {
    "Item": """
export class Item {
    constructor(readonly sku: string, readonly price: number, readonly quantity: number) {}

    total(): number { return this.price * this.quantity; }

    discounted(percent: number): Item {
        return new Item(this.sku, Math.trunc(this.price * (100 - percent) / 100), this.quantity);
    }

    isLarge(): boolean { return this.total() > 1000 + @; }
}
""",
    "Status": """
export enum Status { Open, Paid, Shipped, Refunded }

export function label(status: Status): string {
    switch (status) {
        case Status.Open: return "Awaiting payment @";
        case Status.Paid: return "Paid @";
        case Status.Shipped: return "On its way @";
        case Status.Refunded: return "Refunded @";
    }
}

export function isFinal(status: Status): boolean {
    return status === Status.Shipped || status === Status.Refunded;
}
""",
    "Cart": """
import { Item } from "./Item";

export class Cart {
    private items: Item[] = [];

    add(item: Item): void {
        if (item.quantity <= 0) {
            throw new Error("A cart takes at least one of an item.");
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

    large(): number {
        let found = 0;
        for (const item of this.items) {
            if (item.isLarge()) {
                found += 1;
            }
        }
        return found;
    }
}
""",
    "Pricing": """
export function tax(cents: number): number { return Math.trunc(cents * (19 + @ % 3) / 100); }

export function shipping(cents: number, count: number): number {
    if (cents > 5000) {
        return 0;
    }
    if (count > 3) {
        return 300 + count * 50;
    }
    return 300;
}

export function compound(cents: number, years: number): number {
    let value = cents;
    for (let year = 0; year < years; year++) {
        value += Math.trunc(value * 3 / 100);
    }
    return value;
}
""",
    "Label": """
import { Item } from "./Item";

export function money(cents: number): string {
    const whole = Math.trunc(cents / 100);
    const rest = cents % 100;
    return rest < 10 ? `${whole}.0${rest}` : `${whole}.${rest}`;
}

export function line(item: Item): string {
    return `${item.quantity} x ${item.sku} at ${money(item.price)}`;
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
    "Stats": """
export function largest(values: number[]): number {
    let found = 0;
    for (const value of values) {
        if (value > found) {
            found = value;
        }
    }
    return found;
}

export function mean(values: number[]): number {
    if (values.length === 0) {
        return 0;
    }
    let sum = 0;
    for (const value of values) {
        sum += value;
    }
    return Math.trunc(sum / values.length);
}
""",
    "Reader": """
import { Item } from "./Item";

export function read(line: string): Item {
    const parts = line.split(":");
    if (parts.length !== 3) {
        throw new Error(`"${line}" is not sku:price:quantity.`);
    }
    return new Item(parts[0], number(parts[1]), number(parts[2]));
}

function number(text: string): number { return Number.parseInt(text, 10) || 0; }
""",
    "Report": """
import { Item } from "./Item";
import { line } from "./Label";
import { Status, isFinal, label } from "./Status";

export class Report {
    private lines: string[] = [];

    item(item: Item): void { this.lines.push(line(item)); }

    status(status: Status): void {
        this.lines.push(isFinal(status) ? `${label(status)}, closed` : label(status));
    }

    text(): string { return this.lines.join("\\n"); }
}
""",
    "Service": """
import { Cart } from "./Cart";
import { compound, shipping, tax } from "./Pricing";
import { read } from "./Reader";
import { Report } from "./Report";
import { largest, mean } from "./Stats";
import { Status } from "./Status";
import { Stock } from "./Stock";#IMPORT

export class Service {
    private cart = new Cart();
    private stock = new Stock();
    private report = new Report();

    run(seed: number): number {
        for (const line of ["lamp:1250:2", "desk:45900:1", "bulb:199:6"]) {
            const item = read(line);
            this.stock.receive(item.sku, item.quantity + seed % 5);
            if (this.stock.take(item.sku, item.quantity)) {
                this.cart.add(item.discounted(seed % 10));
                this.report.item(item);
            }
        }
        this.report.status(this.cart.large() > 1 ? Status.Shipped : Status.Paid);
        const total = this.cart.total();
        const due = total + tax(total) + shipping(total, this.cart.count());
        const grown = compound(due, 2 + @ % 4);
        const middle = mean([total, due, grown]) + largest([total, due]) + this.report.text().length;
        return #BEFORE;
    }
}
""",
}
BUN_TEST = """
import { expect, test } from "bun:test";
import { Cart } from "../../app/M@/Cart";
import { Item } from "../../app/M@/Item";
import { line, money } from "../../app/M@/Label";
import { shipping, tax } from "../../app/M@/Pricing";
import { read } from "../../app/M@/Reader";
import { Report } from "../../app/M@/Report";
import { Service } from "../../app/M@/Service";
import { largest, mean } from "../../app/M@/Stats";
import { Status, label } from "../../app/M@/Status";
import { Stock } from "../../app/M@/Stock";

test("itemTotals", () => { expect(new Item("lamp", 1250, 2).total()).toBe(2500); });

test("statusReads", () => { expect(label(Status.Paid)).toBe("Paid @"); });

test("cartAddsUp", () => {
    const cart = new Cart();
    cart.add(new Item("lamp", 1250, 2));
    cart.add(new Item("bulb", 199, 6));
    expect(cart.total()).toBe(3694);
    expect(cart.count()).toBe(2);
});

test("taxes", () => { expect(tax(1000)).toBe(10 * (19 + @ % 3)); });

test("ships", () => {
    expect(shipping(100, 4)).toBe(500);
    expect(shipping(9000, 4)).toBe(0);
});

test("labels", () => {
    expect(money(1205)).toBe("12.05");
    expect(line(new Item("lamp", 1250, 2))).toBe("2 x lamp at 12.50");
});

test("stocks", () => {
    const stock = new Stock();
    stock.receive("lamp", 2);
    stock.receive("lamp", 3);
    expect(stock.of("lamp")).toBe(5);
});

test("averages", () => {
    expect(mean([1, 2, 6])).toBe(3);
    expect(largest([1, 2, 6])).toBe(6);
});

test("reads", () => {
    expect(read("desk:45900:1").price).toBe(45900);
    const report = new Report();
    report.item(read("desk:45900:1"));
    report.status(Status.Open);
    expect(report.text()).toBe("1 x desk at 459.00\\nAwaiting payment @");
});

test("serves", () => { expect(new Service().run(@)).toBeGreaterThan(0); });
"""

last = modules - 1
write("sharp/sharp.toml", '[workspace]\nname = "app/shop"\nversion = "0.1.0"\nnamespace = "App"\n\n[dependencies]\n')
write("sharp/.gitignore", ".sharp/\nvendor/\nbin/\n")
write("sharp/app/Module.sharp", "namespace App;\n\nmodule\n{}\n")
write("sharp/app/Commands.sharp", f"""
namespace App;

import App.M{last}.Service;
import Sharp.IO.Console;
import Sharp.System.ExitCode;

public class Commands
{{
    public Commands(private Console console) {{}}

    public ExitCode main()
    {{
        this.console.writeLine(`${{new Service().run(7)}}`);

        return ExitCode.success;
    }}
}}
""")
write("go/go.mod", "module shop\n\ngo 1.27\n")
write("go/main.go", f"""
package main

import (
	"fmt"
	"shop/m{last}"
)

func main() {{ fmt.Println(m{last}.NewService().Run(7)) }}
""")
write("bun/package.json", '{ "name": "shop", "type": "module" }\n')
write("bun/app/main.ts", f"""
import {{ Service }} from "./M{last}/Service";

console.log(new Service().run(7));
""")
for m in range(modules):
    for name, text in SHARP.items():
        before = (f"\nimport App.M{m - 1}.Service as Earlier;\n", "middle + new Earlier().run(seed + 1) % 1000") if m else ("", "middle")
        write(f"sharp/app/M{m}/{name}.sharp", fill(text.replace("#IMPORT\n", before[0] + "\n").replace("#BEFORE", before[1]), m))
    write(f"sharp/tests/M{m}/ServiceTests.sharp", fill(SHARP_TEST, m))
    for name, text in GO.items():
        before = (f'\nimport earlier "shop/m{m - 1}"\n', "middle + earlier.NewService().Run(seed+1)%1000") if m else ("", "middle")
        write(f"go/m{m}/{name}.go", fill(text.replace("#IMPORT\n", before[0] + "\n").replace("#BEFORE", before[1]), m))
    write(f"go/m{m}/service_test.go", fill(GO_TEST, m))
    for name, text in BUN.items():
        before = (f'\nimport {{ Service as Earlier }} from "../M{m - 1}/Service";', "middle + new Earlier().run(seed + 1) % 1000") if m else ("", "middle")
        write(f"bun/app/M{m}/{name}.ts", fill(text.replace("#IMPORT", before[0]).replace("#BEFORE", before[1]), m))
    write(f"bun/tests/M{m}/Service.test.ts", fill(BUN_TEST, m))
