use mago_allocator::LocalArena;
use mago_analyzer::breaks::breaks;
use mago_analyzer::breaks::together;
use mago_database::file::File;
use mago_span::Span;
use mago_syntax::parser::parse_file;

/// Every break of the PHP# class holding `members`, as `from -> to`, where each method call keeps its receiver's type
/// if `keeps_type`.
fn found(members: &str, keeps_type: bool) -> Vec<String> {
    let source = format!("namespace Billing;\n\nclass Refund\n{{\n{members}\n}}\n");
    let file = File::ephemeral(b"app/Billing/Refund.sharp".into(), source.clone().into_bytes().into());
    let arena = LocalArena::new();
    let program = parse_file(&arena, &file);
    assert!(program.errors.is_empty(), "{:?}", program.errors);
    let kept = |_: Span, _: Span| keeps_type;

    breaks(program, source.as_bytes(), &kept).iter().map(|found| format!("{} -> {}", found.from, found.to)).collect()
}

#[test]
fn a_choice_goes_one_way_and_a_comparisons_edge_moves_by_one() {
    let refund = "
    public static int amount(int paid, int asked)
    {
        return asked > paid ? paid : asked;
    }";

    assert_eq!(found(refund, false), [": asked -> : paid", "? paid -> ? asked", "asked > paid -> asked >= paid"]);
}

#[test]
fn a_condition_becomes_true_then_false_and_a_loops_becomes_false() {
    let method = "
    public static void run(bool a, bool b)
    {
        if (a) {
        } else if (b) {
        }
        while (b) {
        }
    }";

    assert_eq!(found(method, false), ["a -> true", "a -> false", "b -> true", "b -> false", "b -> false"]);
}

#[test]
fn a_statement_is_left_out_except_the_last_return() {
    let method = "
    public static int run(List<int> seen, int n)
    {
        n = 1;
        seen.add(n);
        if (n == 1) {
            return 2;
        }
        throw new Exception();
        return n;
    }";

    assert_eq!(
        found(method, false),
        [
            "n = 1; -> ",
            "seen.add(n); -> ",
            "n == 1 -> true",
            "n == 1 -> false",
            "return 2; -> ",
            "throw new Exception(); -> ",
        ]
    );
}

#[test]
fn one_side_of_an_operator_is_left_out() {
    let method = "
    public static int run(int a, int b)
    {
        return a + b;
    }";

    assert_eq!(found(method, false), ["a + b -> a", "a + b -> b"]);
}

#[test]
fn a_call_that_keeps_its_receivers_type_leaves_the_receiver() {
    let method = "
    public static string run(string text)
    {
        return text.trim();
    }";

    assert_eq!(found(method, true), ["text.trim() -> text"]);
    assert_eq!(found(method, false), Vec::<String>::new());
}

#[test]
fn a_match_arm_gives_what_the_next_gives_and_loses_each_of_several_cases() {
    let method = "
    public static int run(int n)
    {
        return match (n) { 1 or 2 => 10, 3 => 20, default => 30 };
    }";

    assert_eq!(
        found(method, false),
        ["=> 10 -> => 20", "1 or 2 -> 2", "1 or 2 -> 1", "=> 20 -> => 30", "=> 30 -> => 10"]
    );
}

#[test]
fn a_law_is_never_broken() {
    let method = "
    law neverMoreThanPaid(int paid, int asked) => paid + asked > paid;";

    assert_eq!(found(method, false), Vec::<String>::new());
}

#[test]
fn a_break_that_moves_a_case_edits_both_arms() {
    let source = "class Refund
{
    public static int run(int n)
    {
        return match (n) { 1 or 2 => 10, 3 => 20 };
    }
}
";
    let file = File::ephemeral(b"app/Refund.sharp".into(), source.as_bytes().to_vec().into());
    let arena = LocalArena::new();
    let found = breaks(parse_file(&arena, &file), source.as_bytes(), &|_, _| false);
    let broken: Vec<String> = found
        .iter()
        .filter(|found| found.from == "1 or 2" && found.to == "2")
        .map(|found| String::from_utf8_lossy(&found.applied(source.as_bytes())).into_owned())
        .collect();

    assert_eq!(broken, [source.replace("1 or 2 => 10, 3 => 20", "2 => 10, 3 or 1 => 20")]);
}

#[test]
fn an_expression_body_is_broken_as_a_statement() {
    let method = "
    public static int amount(int paid, int asked) => asked > paid ? paid : asked;
    public void run() => this.go();
    public void set(int n) => this.n = n;";

    assert_eq!(
        found(method, false),
        [
            ": asked -> : paid",
            "? paid -> ? asked",
            "asked > paid -> asked >= paid",
            "this.go() -> ",
            "this.n = n -> ",
        ]
    );
}

#[test]
fn every_break_stands_in_one_source_and_a_number_picks_one() {
    let source = "class Refund
{
    public static int twice(int a) { return a + a; }
    public static int same(int a) => a + 0;
    public void run() => this.go();
}
";
    let file = File::ephemeral(b"app/Refund.sharp".into(), source.as_bytes().to_vec().into());
    let arena = LocalArena::new();
    let found = breaks(parse_file(&arena, &file), source.as_bytes(), &|_, _| false);
    let numbered: Vec<_> = (1..).zip(&found).collect();

    let built = String::from_utf8(together(source.as_bytes(), &numbered, "picked()")).unwrap();

    assert_eq!(
        built,
        "class Refund
{
    public static int twice(int a) { if (picked() == 1) { return a; } else if (picked() == 2) { return a; } else { return a + a; } }
    public static int same(int a) { if (picked() == 3) { return a; } else if (picked() == 4) { return 0; } else { return a + 0; } }
    public void run() { if (picked() == 5) {} else { this.go(); } }
}
"
    );
}
