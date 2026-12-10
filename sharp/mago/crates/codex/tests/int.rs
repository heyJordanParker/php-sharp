use TInteger::From;
use TInteger::Literal;
use TInteger::Range;
use TInteger::To;
use mago_codex::ttype::atomic::scalar::int::*;

#[test]
fn test_add() {
    assert_eq!(TInteger::Literal(5) + TInteger::Literal(3), TInteger::Literal(8));
    assert_eq!(TInteger::From(5) + TInteger::From(3), TInteger::From(8));
    assert_eq!(TInteger::To(5) + TInteger::To(3), TInteger::To(8));
    assert_eq!(TInteger::Range(1, 5) + TInteger::Range(2, 3), TInteger::Range(3, 8));
    assert_eq!(TInteger::Literal(5) + TInteger::From(3), TInteger::From(8));
    assert_eq!(TInteger::From(3) + TInteger::Literal(5), TInteger::From(8));
    assert_eq!(TInteger::Literal(5) + TInteger::To(3), TInteger::To(8));
    assert_eq!(TInteger::To(3) + TInteger::Literal(5), TInteger::To(8));
    assert_eq!(TInteger::Literal(5) + TInteger::Range(1, 3), TInteger::Range(6, 8));
    assert_eq!(TInteger::Range(1, 3) + TInteger::Literal(5), TInteger::Range(6, 8));
    assert_eq!(TInteger::Range(1, 5) + TInteger::From(3), TInteger::From(4));
    assert_eq!(TInteger::From(3) + TInteger::Range(1, 5), TInteger::From(4));
    assert_eq!(TInteger::Range(1, 5) + TInteger::To(3), TInteger::To(8));
    assert_eq!(TInteger::To(3) + TInteger::Range(1, 5), TInteger::To(8));
    assert_eq!(TInteger::From(5) + TInteger::To(3), TInteger::Unspecified);
    assert_eq!(TInteger::To(3) + TInteger::From(5), TInteger::Unspecified);
    assert_eq!(TInteger::Unspecified + TInteger::Literal(5), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(5) + TInteger::Unspecified, TInteger::Unspecified);
    assert_eq!(TInteger::Literal(5) + TInteger::Literal(10), TInteger::Literal(15));
    assert_eq!(TInteger::From(10) + TInteger::Literal(5), TInteger::From(15));
    assert_eq!(TInteger::To(10) + TInteger::Literal(5), TInteger::To(15));
    assert_eq!(TInteger::Range(10, 20) + TInteger::Literal(5), TInteger::Range(15, 25));
    assert_eq!(TInteger::From(10) + TInteger::From(20), TInteger::From(30));
    assert_eq!(TInteger::To(10) + TInteger::To(20), TInteger::To(30));
    assert_eq!(TInteger::Range(1, 5) + TInteger::Range(10, 20), TInteger::Range(11, 25));
    assert_eq!(TInteger::From(10) + TInteger::To(20), TInteger::Unspecified);
}

#[test]
fn test_sub() {
    assert_eq!(TInteger::Literal(5) - TInteger::Literal(3), TInteger::Literal(2));
    assert_eq!(TInteger::From(5) - TInteger::From(3), TInteger::Unspecified);
    assert_eq!(TInteger::To(5) - TInteger::To(3), TInteger::Unspecified);
    assert_eq!(TInteger::Range(5, 10) - TInteger::Range(2, 3), TInteger::Range(2, 8));
    assert_eq!(TInteger::Literal(10) - TInteger::From(3), TInteger::To(7));
    assert_eq!(TInteger::From(5) - TInteger::Literal(3), TInteger::From(2));
    assert_eq!(TInteger::Literal(10) - TInteger::To(5), TInteger::From(5));
    assert_eq!(TInteger::To(10) - TInteger::Literal(3), TInteger::To(7));
    assert_eq!(TInteger::Literal(10) - TInteger::Range(2, 5), TInteger::Range(5, 8));
    assert_eq!(TInteger::Range(5, 10) - TInteger::Literal(3), TInteger::Range(2, 7));
    assert_eq!(TInteger::Literal(20) - TInteger::Literal(5), TInteger::Literal(15));
    assert_eq!(TInteger::Literal(20) - TInteger::From(5), TInteger::To(15));
    assert_eq!(TInteger::Literal(20) - TInteger::To(5), TInteger::From(15));
    assert_eq!(TInteger::Literal(20) - TInteger::Range(5, 10), TInteger::Range(10, 15));
    assert_eq!(TInteger::From(20) - TInteger::Literal(5), TInteger::From(15));
    assert_eq!(TInteger::To(20) - TInteger::Literal(5), TInteger::To(15));
    assert_eq!(TInteger::Range(20, 30) - TInteger::Literal(5), TInteger::Range(15, 25));
    assert_eq!(TInteger::Range(20, 30) - TInteger::Range(5, 10), TInteger::Range(10, 25));
    assert_eq!(TInteger::From(10) - TInteger::From(20), TInteger::Unspecified);
    assert_eq!(TInteger::To(10) - TInteger::To(20), TInteger::Unspecified);
    assert_eq!(TInteger::From(10) - TInteger::To(20), TInteger::Unspecified);
}

#[test]
fn test_mul() {
    assert_eq!(TInteger::Literal(5) * TInteger::Literal(3), TInteger::Literal(15));
    assert_eq!(TInteger::From(2) * TInteger::From(3), TInteger::From(6));
    assert_eq!(TInteger::From(-2) * TInteger::From(3), TInteger::Unspecified);
    assert_eq!(TInteger::Range(2, 3) * TInteger::Range(4, 5), TInteger::Range(8, 15));
    assert_eq!(TInteger::Literal(0) * TInteger::From(5), TInteger::Literal(0));
    assert_eq!(TInteger::Literal(2) * TInteger::From(3), TInteger::From(6));
    assert_eq!(TInteger::Literal(2) * TInteger::Range(3, 5), TInteger::Range(6, 10));
    assert_eq!(TInteger::Literal(-2) * TInteger::Range(3, 5), TInteger::Range(-10, -6));
    assert_eq!(TInteger::Literal(4) * TInteger::Literal(5), TInteger::Literal(20));
    assert_eq!(TInteger::Range(2, 5) * TInteger::Literal(10), TInteger::Range(20, 50));
    assert_eq!(TInteger::Range(-2, 5) * TInteger::Literal(10), TInteger::Range(-20, 50));
    assert_eq!(TInteger::Range(-5, -2) * TInteger::Literal(-10), TInteger::Range(20, 50));
    assert_eq!(TInteger::Range(2, 3) * TInteger::Range(4, 5), TInteger::Range(8, 15));
    assert_eq!(TInteger::Range(-2, 3) * TInteger::Range(-4, 5), TInteger::Range(-12, 15));
    assert_eq!(TInteger::From(10) * TInteger::Literal(2), TInteger::From(20));
    assert_eq!(TInteger::From(10) * TInteger::Literal(-2), TInteger::To(-20));
    assert_eq!(TInteger::To(10) * TInteger::Literal(2), TInteger::To(20));
    assert_eq!(TInteger::To(10) * TInteger::Literal(-2), TInteger::From(-20));
}

#[test]
fn test_div() {
    assert_eq!(TInteger::Literal(15) / TInteger::Literal(3), TInteger::Literal(5));
    assert_eq!(TInteger::Literal(15) / TInteger::Literal(0), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(0) / TInteger::Literal(5), TInteger::Literal(0));
    assert_eq!(TInteger::Literal(0) / TInteger::From(5), TInteger::Literal(0));
    assert_eq!(TInteger::From(10) / TInteger::Literal(2), TInteger::From(5));
    assert_eq!(TInteger::From(10) / TInteger::Literal(-2), TInteger::To(-5));
    assert_eq!(TInteger::To(10) / TInteger::Literal(2), TInteger::To(5));
    assert_eq!(TInteger::To(10) / TInteger::Literal(-2), TInteger::From(-5));
    assert_eq!(TInteger::Range(10, 20) / TInteger::Literal(2), TInteger::Range(5, 10));
    assert_eq!(TInteger::Range(10, 20) / TInteger::Literal(-2), TInteger::Range(-10, -5));
    assert_eq!(TInteger::Literal(10) / TInteger::From(2), TInteger::Range(0, 5));
    assert_eq!(TInteger::Literal(-10) / TInteger::From(2), TInteger::Range(-5, 0));
    assert_eq!(TInteger::Literal(20) / TInteger::Literal(4), TInteger::Literal(5));
    assert_eq!(TInteger::Range(10, 20) / TInteger::Literal(2), TInteger::Range(5, 10));
    assert_eq!(TInteger::Range(10, 20) / TInteger::Literal(-2), TInteger::Range(-10, -5));
    assert_eq!(TInteger::Literal(100) / TInteger::From(10), TInteger::Range(0, 10));
    assert_eq!(TInteger::Literal(-100) / TInteger::From(10), TInteger::Range(-10, 0));
    assert_eq!(TInteger::Literal(100) / TInteger::To(-10), TInteger::Range(-10, 0));
    assert_eq!(TInteger::Literal(-100) / TInteger::To(-10), TInteger::Range(0, 10));
    assert_eq!(TInteger::Range(100, 200) / TInteger::Range(2, 4), TInteger::Range(25, 100));
    assert_eq!(TInteger::Literal(10) / TInteger::Literal(0), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(10) / TInteger::Range(-1, 1), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(10) / TInteger::From(-5), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(10) / TInteger::To(5), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(i64::MIN) / TInteger::Literal(-1), TInteger::Unspecified);
    assert_eq!(TInteger::From(10) / TInteger::From(2), TInteger::Unspecified);
}

#[test]
fn test_rem() {
    assert_eq!(TInteger::Literal(15) % TInteger::Literal(7), TInteger::Literal(1));
    assert_eq!(TInteger::Literal(15) % TInteger::Literal(0), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(0) % TInteger::Literal(5), TInteger::Literal(0));
    assert_eq!(TInteger::From(10) % TInteger::Literal(3), TInteger::Range(0, 2));
    assert_eq!(TInteger::To(10) % TInteger::Literal(3), TInteger::Range(-2, 2));
    assert_eq!(TInteger::Range(5, 15) % TInteger::Literal(4), TInteger::Range(0, 3));
    assert_eq!(TInteger::From(10) % TInteger::Literal(-3), TInteger::Range(0, 2));
    assert_eq!(TInteger::Literal(10) % TInteger::From(3), TInteger::Range(0, 10));
    assert_eq!(TInteger::Literal(-5) % TInteger::From(3), TInteger::Range(-5, 0));
    assert_eq!(TInteger::Literal(22) % TInteger::Literal(5), TInteger::Literal(2));
    assert_eq!(TInteger::Literal(22) % TInteger::Literal(-5), TInteger::Literal(2));
    assert_eq!(TInteger::Literal(-22) % TInteger::Literal(5), TInteger::Literal(-2));
    assert_eq!(TInteger::Range(0, 100) % TInteger::Literal(10), TInteger::Range(0, 9));
    assert_eq!(TInteger::Range(-100, -1) % TInteger::Literal(10), TInteger::Range(-9, 0));
    assert_eq!(TInteger::Range(-10, 10) % TInteger::Literal(5), TInteger::Range(-4, 4));
    assert_eq!(TInteger::From(0) % TInteger::Literal(7), TInteger::Range(0, 6));
    assert_eq!(TInteger::From(-100) % TInteger::Literal(7), TInteger::Range(-6, 6));
    assert_eq!(TInteger::Literal(123) % TInteger::Literal(1), TInteger::Literal(0));
    assert_eq!(TInteger::Range(-10, 10) % TInteger::Literal(-1), TInteger::Literal(0));
    assert_eq!(TInteger::Literal(10) % TInteger::Literal(0), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(10) % TInteger::Range(-1, 1), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(100) % TInteger::Range(2, 5), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(i64::MIN) % TInteger::Literal(-1), TInteger::Unspecified);
    assert_eq!(TInteger::Unspecified % TInteger::Literal(5), TInteger::Range(-4, 4));
    assert_eq!(TInteger::Unspecified % TInteger::Range(1, 10), TInteger::Range(-9, 9));
    assert_eq!(TInteger::Unspecified % TInteger::From(5), TInteger::Unspecified);
    assert_eq!(TInteger::Unspecified % TInteger::To(5), TInteger::Unspecified);
    assert_eq!(TInteger::To(10) % TInteger::Literal(-3), TInteger::Range(-2, 2));
    assert_eq!(TInteger::To(-1) % TInteger::Literal(3), TInteger::Range(-2, 0));
    assert_eq!(TInteger::To(-1) % TInteger::Literal(-3), TInteger::Range(-2, 0));
    assert_eq!(TInteger::To(0) % TInteger::Literal(5), TInteger::Range(-4, 0));
    assert_eq!(TInteger::Range(5, 10) % TInteger::Literal(-3), TInteger::Range(0, 2));
    assert_eq!(TInteger::Range(-10, -5) % TInteger::Literal(-3), TInteger::Range(-2, 0));
    assert_eq!(TInteger::Range(0, 2) % TInteger::Literal(-5), TInteger::Range(0, 2));
    assert_eq!(TInteger::Range(-2, 0) % TInteger::Literal(-5), TInteger::Range(-2, 0));
    assert_eq!(TInteger::Range(-5, 5) % TInteger::Literal(-3), TInteger::Range(-2, 2));
    assert_eq!(TInteger::From(-5) % TInteger::Literal(-3), TInteger::Range(-2, 2));
    assert_eq!(TInteger::From(-10) % TInteger::Literal(-7), TInteger::Range(-6, 6));
    assert_eq!(TInteger::From(-1) % TInteger::Literal(-2), TInteger::Range(-1, 1));
}

#[test]
fn test_neg() {
    assert_eq!(-TInteger::Literal(5), TInteger::Literal(-5));
    assert_eq!(-TInteger::Literal(-3), TInteger::Literal(3));
    assert_eq!(-TInteger::From(5), TInteger::To(-5));
    assert_eq!(-TInteger::To(5), TInteger::From(-5));
    assert_eq!(-TInteger::Range(2, 7), TInteger::Range(-7, -2));
    assert_eq!(-TInteger::Range(-5, -2), TInteger::Range(2, 5));
    assert_eq!(-TInteger::Unspecified, TInteger::Unspecified);
    assert_eq!(-TInteger::Literal(10), TInteger::Literal(-10));
    assert_eq!(-TInteger::From(10), TInteger::To(-10));
    assert_eq!(-TInteger::To(-5), TInteger::From(5));
    assert_eq!(-TInteger::Range(-10, 20), TInteger::Range(-20, 10));
    assert_eq!(-TInteger::Unspecified, TInteger::Unspecified);
    assert_eq!(-TInteger::Literal(i64::MIN), TInteger::Literal(i64::MAX));
}

#[test]
fn test_bitwise_ops() {
    // AND
    assert_eq!(TInteger::Literal(6) & TInteger::Literal(3), TInteger::Literal(2));
    assert_eq!(TInteger::Literal(5) & TInteger::Range(0, 10), TInteger::Range(0, 5));
    assert_eq!(TInteger::Range(0, 10) & TInteger::Literal(5), TInteger::Range(0, 5));
    assert_eq!(TInteger::From(1) & TInteger::Literal(5), TInteger::Range(0, 5));
    assert_eq!(TInteger::To(10) & TInteger::Literal(5), TInteger::Range(0, 5));
    assert_eq!(TInteger::Unspecified & TInteger::Literal(5), TInteger::Range(0, 5));
    assert_eq!(TInteger::Literal(6) & TInteger::Literal(3), TInteger::Literal(2));
    assert_eq!(TInteger::Literal(0xFF) & TInteger::Literal(0x0F), TInteger::Literal(0x0F));
    assert_eq!(TInteger::Literal(0) & TInteger::Literal(123), TInteger::Literal(0));
    assert_eq!(TInteger::Literal(-1) & TInteger::Literal(7), TInteger::Literal(7));
    assert_eq!(TInteger::Literal(-1) & TInteger::Literal(-1), TInteger::Literal(-1));
    assert_eq!(TInteger::Literal(5) & TInteger::Range(0, 10), TInteger::Range(0, 5));
    assert_eq!(TInteger::Range(0, 10) & TInteger::Literal(5), TInteger::Range(0, 5));
    assert_eq!(TInteger::From(1) & TInteger::Literal(5), TInteger::Range(0, 5));
    assert_eq!(TInteger::To(10) & TInteger::Literal(5), TInteger::Range(0, 5));
    assert_eq!(TInteger::Unspecified & TInteger::Literal(5), TInteger::Range(0, 5));
    assert_eq!(TInteger::Literal(15) & TInteger::Unspecified, TInteger::Range(0, 15));
    assert_eq!(TInteger::Range(0, 10) & TInteger::Range(0, 10), TInteger::Range(0, 10));
    assert_eq!(TInteger::Range(0, 100) & TInteger::Range(0, 10), TInteger::Range(0, 10));
    assert_eq!(TInteger::Range(5, 15) & TInteger::Range(3, 7), TInteger::Range(0, 7));
    assert_eq!(TInteger::Range(0, 255) & TInteger::Range(0, 15), TInteger::Range(0, 15));
    assert_eq!(TInteger::Range(0, 10) & TInteger::From(0), TInteger::Range(0, 10));
    assert_eq!(TInteger::From(0) & TInteger::Range(0, 10), TInteger::Range(0, 10));
    assert_eq!(TInteger::Range(0, 255) & TInteger::From(5), TInteger::Range(0, 255));
    assert_eq!(TInteger::From(0) & TInteger::From(0), TInteger::From(0));
    assert_eq!(TInteger::From(5) & TInteger::From(3), TInteger::From(0));
    assert_eq!(TInteger::Range(0, 10) & TInteger::Unspecified, TInteger::Range(0, 10));
    assert_eq!(TInteger::Unspecified & TInteger::Range(0, 10), TInteger::Range(0, 10));
    assert_eq!(TInteger::From(0) & TInteger::Unspecified, TInteger::From(0));
    assert_eq!(TInteger::Range(0, 10) & TInteger::To(100), TInteger::Range(0, 10));
    assert_eq!(TInteger::Range(0, 10) & TInteger::Range(-5, 20), TInteger::Range(0, 10));
    assert_eq!(TInteger::To(10) & TInteger::To(10), TInteger::Unspecified);
    assert_eq!(TInteger::Unspecified & TInteger::Unspecified, TInteger::Unspecified);
    assert_eq!(TInteger::Range(-10, 10) & TInteger::Range(-10, 10), TInteger::Unspecified);
    // OR
    assert_eq!(TInteger::Literal(6) | TInteger::Literal(3), TInteger::Literal(7));
    assert_eq!(TInteger::Literal(0) | TInteger::Literal(5), TInteger::Literal(5));
    assert_eq!(TInteger::Literal(0xFF) | TInteger::Literal(0x0F), TInteger::Literal(0xFF));
    assert_eq!(TInteger::Literal(-1) | TInteger::Literal(7), TInteger::Literal(-1));
    assert_eq!(TInteger::Range(0, 10) | TInteger::Range(0, 10), TInteger::Range(0, 15));
    assert_eq!(TInteger::Range(0, 15) | TInteger::Range(0, 15), TInteger::Range(0, 15));
    assert_eq!(TInteger::Range(0, 8) | TInteger::Range(0, 1), TInteger::Range(0, 15));
    assert_eq!(TInteger::Range(5, 10) | TInteger::Range(3, 7), TInteger::Range(5, 15));
    assert_eq!(TInteger::Range(0, 255) | TInteger::Range(0, 15), TInteger::Range(0, 255));
    assert_eq!(TInteger::Range(0, 10) | TInteger::Literal(3), TInteger::Range(3, 15));
    assert_eq!(TInteger::Literal(0) | TInteger::Range(0, 255), TInteger::Range(0, 255));
    assert_eq!(TInteger::Range(4, 8) | TInteger::Literal(1), TInteger::Range(4, 15));
    assert_eq!(TInteger::Range(0, 10) | TInteger::From(0), TInteger::From(0));
    assert_eq!(TInteger::From(5) | TInteger::From(3), TInteger::From(5));
    assert_eq!(TInteger::From(0) | TInteger::Literal(7), TInteger::From(7));
    assert_eq!(TInteger::Range(-5, 5) | TInteger::Range(0, 10), TInteger::Unspecified);
    assert_eq!(TInteger::Unspecified | TInteger::Range(0, 10), TInteger::Unspecified);
    assert_eq!(TInteger::Unspecified | TInteger::Unspecified, TInteger::Unspecified);
    assert_eq!(TInteger::To(10) | TInteger::Range(0, 5), TInteger::Unspecified);
    // XOR
    assert_eq!(TInteger::Literal(6) ^ TInteger::Literal(3), TInteger::Literal(5));
    assert_eq!(TInteger::Literal(5) ^ TInteger::Literal(5), TInteger::Literal(0));
    assert_eq!(TInteger::Literal(0xFF) ^ TInteger::Literal(0x0F), TInteger::Literal(0xF0));
    assert_eq!(TInteger::Range(0, 10) ^ TInteger::Range(0, 10), TInteger::Range(0, 15));
    assert_eq!(TInteger::Range(0, 7) ^ TInteger::Range(0, 7), TInteger::Range(0, 7));
    assert_eq!(TInteger::Range(0, 255) ^ TInteger::Range(0, 15), TInteger::Range(0, 255));
    assert_eq!(TInteger::Range(5, 10) ^ TInteger::Range(3, 7), TInteger::Range(0, 15));
    assert_eq!(TInteger::Range(0, 10) ^ TInteger::Literal(3), TInteger::Range(0, 15));
    assert_eq!(TInteger::Range(0, 255) ^ TInteger::Literal(0xFF), TInteger::Range(0, 255));
    assert_eq!(TInteger::Range(0, 10) ^ TInteger::From(0), TInteger::From(0));
    assert_eq!(TInteger::From(0) ^ TInteger::From(0), TInteger::From(0));
    assert_eq!(TInteger::Range(-5, 5) ^ TInteger::Range(0, 10), TInteger::Unspecified);
    assert_eq!(TInteger::Unspecified ^ TInteger::Range(0, 10), TInteger::Unspecified);
    assert_eq!(TInteger::Unspecified ^ TInteger::Unspecified, TInteger::Unspecified);
    assert_eq!(TInteger::Literal(0) ^ TInteger::Range(0, 10), TInteger::Range(0, 10));
    assert_eq!(TInteger::Literal(0) ^ TInteger::Literal(5), TInteger::Literal(5));
    assert_eq!(TInteger::Range(0, 10) ^ TInteger::Literal(0), TInteger::Range(0, 10));
}

#[test]
fn test_shift_ops() {
    // SHL
    assert_eq!(TInteger::Literal(1) << TInteger::Literal(4), TInteger::Literal(16));
    assert_eq!(TInteger::Literal(3) << TInteger::Literal(0), TInteger::Literal(3));
    assert_eq!(TInteger::Literal(0) << TInteger::Literal(10), TInteger::Literal(0));
    assert_eq!(TInteger::Range(0, 10) << TInteger::Literal(0), TInteger::Range(0, 10));
    assert_eq!(TInteger::From(5) << TInteger::Literal(0), TInteger::From(5));
    assert_eq!(TInteger::Unspecified << TInteger::Literal(0), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(0) << TInteger::Range(0, 63), TInteger::Literal(0));
    assert_eq!(TInteger::Literal(0) << TInteger::From(0), TInteger::Literal(0));
    // fails: Unspecified min is None, not >= 0
    assert_eq!(TInteger::Literal(0) << TInteger::Unspecified, TInteger::Literal(0));
    assert_eq!(TInteger::Range(0, 10) << TInteger::Literal(2), TInteger::Range(0, 40));
    assert_eq!(TInteger::Range(1, 8) << TInteger::Literal(3), TInteger::Range(8, 64));
    assert_eq!(TInteger::From(1) << TInteger::Literal(1), TInteger::From(2));
    assert_eq!(TInteger::Range(0, 10) << TInteger::Range(0, 2), TInteger::Range(0, 40));
    assert_eq!(TInteger::Range(1, 3) << TInteger::Range(1, 4), TInteger::Range(2, 48));
    assert_eq!(TInteger::Literal(1) << TInteger::Range(0, 3), TInteger::Range(1, 8));
    assert_eq!(TInteger::Literal(1) << TInteger::Literal(64), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(1) << TInteger::Literal(-1), TInteger::Unspecified);
    assert_eq!(TInteger::Range(0, 10) << TInteger::Unspecified, TInteger::Unspecified);
    // SHR
    assert_eq!(TInteger::Literal(16) >> TInteger::Literal(4), TInteger::Literal(1));
    assert_eq!(TInteger::Literal(127) >> TInteger::Literal(4), TInteger::Literal(7));
    assert_eq!(TInteger::Literal(-1) >> TInteger::Literal(4), TInteger::Literal(-1));
    assert_eq!(TInteger::Range(0, 255) >> TInteger::Literal(0), TInteger::Range(0, 255));
    assert_eq!(TInteger::From(5) >> TInteger::Literal(0), TInteger::From(5));
    assert_eq!(TInteger::Literal(0) >> TInteger::Range(0, 63), TInteger::Literal(0));
    assert_eq!(TInteger::Literal(0) >> TInteger::From(0), TInteger::Literal(0));
    assert_eq!(TInteger::Range(16, 127) >> TInteger::Literal(4), TInteger::Range(1, 7));
    assert_eq!(TInteger::Range(0, 255) >> TInteger::Literal(4), TInteger::Range(0, 15));
    assert_eq!(TInteger::From(8) >> TInteger::Literal(3), TInteger::From(1));
    assert_eq!(TInteger::Range(0, 255) >> TInteger::Range(0, 4), TInteger::Range(0, 255));
    assert_eq!(TInteger::Range(0, 255) >> TInteger::Range(4, 8), TInteger::Range(0, 15));
    assert_eq!(TInteger::Range(100, 200) >> TInteger::Range(1, 3), TInteger::Range(12, 100));
    assert_eq!(TInteger::Range(0, 255) >> TInteger::From(0), TInteger::Range(0, 255));
    assert_eq!(TInteger::Range(0, 255) >> TInteger::From(4), TInteger::Range(0, 15));
    assert_eq!(TInteger::Literal(255) >> TInteger::Range(0, 7), TInteger::Range(1, 255));
    assert_eq!(TInteger::Range(0, 1000) >> TInteger::From(0), TInteger::Range(0, 1000));
    assert_eq!(TInteger::From(5) >> TInteger::From(0), TInteger::From(0));
    assert_eq!(TInteger::Range(-10, 10) >> TInteger::Range(0, 4), TInteger::Unspecified);
    assert_eq!(TInteger::Unspecified >> TInteger::Range(0, 4), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(1) >> TInteger::Literal(64), TInteger::Unspecified);
}

#[test]
fn test_edge_cases() {
    assert_eq!(TInteger::Literal(0) + TInteger::From(5), TInteger::From(5));
    assert_eq!(TInteger::Literal(0) * TInteger::Range(1, 10), TInteger::Literal(0));
    assert_eq!(TInteger::Range(-5, -1) + TInteger::Range(2, 4), TInteger::Range(-3, 3));
    assert_eq!(TInteger::Range(-3, 2) * TInteger::Range(-1, 4), TInteger::Range(-12, 8));
    assert_eq!(TInteger::From(5) * TInteger::To(3), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(10) / TInteger::Range(-2, 2), TInteger::Unspecified);
    assert_eq!(TInteger::Literal(10) / TInteger::Range(2, 5), TInteger::Range(2, 5));
}

#[test]
fn test_arithmetic_properties() {
    let a = TInteger::Literal(5);
    let b = TInteger::Range(2, 4);

    let _ = a + b;
    let _ = a - b;
    let _ = a * b;
    let _ = a / b;
    let _ = a % b;
    let _ = -a;

    assert_eq!(a + b, b + a);
    assert_eq!(a * b, b * a);

    assert_eq!(a - b + b - a + a + b, TInteger::Range(5, 11));
}

#[test]
fn test_contains() {
    assert!(Literal(5).contains(Literal(5)));
    assert!(!Literal(5).contains(From(5)));
    assert!(!Literal(5).contains(To(5)));
    assert!(Literal(5).contains(Range(5, 5)));
    assert!(!Literal(5).contains(Literal(6)));
}

#[test]
fn test_display() {
    assert_eq!(TInteger::Literal(5).to_string(), "int(5)");

    assert_eq!(TInteger::From(2).to_string(), "int<2, max>");
    assert_eq!(TInteger::From(1).to_string(), "positive-int");
    assert_eq!(TInteger::From(0).to_string(), "non-negative-int");
    assert_eq!(TInteger::From(-1).to_string(), "int<-1, max>");

    assert_eq!(TInteger::To(2).to_string(), "int<min, 2>");
    assert_eq!(TInteger::To(0).to_string(), "non-positive-int");
    assert_eq!(TInteger::To(-1).to_string(), "negative-int");
    assert_eq!(TInteger::To(-2).to_string(), "int<min, -2>");

    assert_eq!(TInteger::Range(1, 5).to_string(), "int<1, 5>");
    assert_eq!(TInteger::Range(5, 10).to_string(), "int<5, 10>");

    assert_eq!(TInteger::Unspecified.to_string(), "int");
}

#[test]
fn test_negation_overflow_protection() {
    // Test negation of i64::MIN doesn't panic
    assert_eq!(TInteger::Literal(i64::MIN).negated(), TInteger::Literal(i64::MAX));
    assert_eq!(-TInteger::Literal(i64::MIN), TInteger::Literal(i64::MAX));

    // Test From/To variants with i64::MIN
    assert_eq!(TInteger::From(i64::MIN).negated(), TInteger::To(i64::MAX));
    assert_eq!(-TInteger::From(i64::MIN), TInteger::To(i64::MAX));
    assert_eq!(TInteger::To(i64::MIN).negated(), TInteger::From(i64::MAX));
    assert_eq!(-TInteger::To(i64::MIN), TInteger::From(i64::MAX));

    // Test Range with i64::MIN
    assert_eq!(TInteger::Range(i64::MIN, -100).negated(), TInteger::Range(100, i64::MAX));
    assert_eq!(-TInteger::Range(i64::MIN, -100), TInteger::Range(100, i64::MAX));
    assert_eq!(TInteger::Range(-100, i64::MIN).negated(), TInteger::Range(i64::MAX, 100));

    // Test normal negation still works
    assert_eq!(TInteger::Literal(42).negated(), TInteger::Literal(-42));
    assert_eq!(-TInteger::Literal(-42), TInteger::Literal(42));
}

#[test]
fn test_modulo_overflow_protection() {
    let min = TInteger::Literal(i64::MIN);

    assert_eq!(min % TInteger::Literal(-1), TInteger::Unspecified);

    let _ = min % TInteger::Literal(2);
    let result = TInteger::Literal(i64::MIN) % TInteger::From(-10);
    assert!(matches!(result, TInteger::Range(_, _) | TInteger::Unspecified));
}

#[test]
fn test_arithmetic_with_extreme_values() {
    let a = TInteger::Range(i64::MIN, i64::MIN + 10);
    let b = TInteger::Range(i64::MIN, i64::MIN + 5);
    let result = a - b;

    assert!(matches!(result, TInteger::Range(_, _) | TInteger::Unspecified));

    let range_with_min = TInteger::Range(i64::MIN, 0);
    let negated = range_with_min.negated();
    assert_eq!(negated, TInteger::Range(0, i64::MAX));

    let min_lit = TInteger::Literal(i64::MIN);
    let max_lit = TInteger::Literal(i64::MAX);
    let _ = min_lit + max_lit;
    let _ = min_lit - max_lit;
    let _ = min_lit * TInteger::Literal(2);
    let _ = -min_lit;

    let from_min = TInteger::From(i64::MIN);
    let _ = -from_min;
    let _ = from_min.negated();
}
