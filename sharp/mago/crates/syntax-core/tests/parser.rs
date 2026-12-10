use mago_syntax_core::parser::LookaheadBuf;

#[test]
fn roundtrip_smoke() {
    let mut buf: LookaheadBuf<u32, 8> = LookaheadBuf::new();
    assert!(buf.is_empty());
    for i in 0..6 {
        buf.push_back(i);
    }
    assert_eq!(buf.len(), 6);
    assert_eq!(buf.get(0), Some(0));
    assert_eq!(buf.get(5), Some(5));
    assert_eq!(buf.get(6), None);
    for i in 0..6 {
        assert_eq!(buf.pop_front(), Some(i));
    }
    assert!(buf.is_empty());
}

#[test]
fn wraps_around() {
    let mut buf: LookaheadBuf<u32, 4> = LookaheadBuf::new();
    for i in 0..4 {
        buf.push_back(i);
    }
    assert!(buf.is_full());
    for _ in 0..3 {
        buf.pop_front();
    }
    assert_eq!(buf.len(), 1);
    buf.push_back(99);
    buf.push_back(100);
    assert_eq!(buf.get(0), Some(3));
    assert_eq!(buf.get(1), Some(99));
    assert_eq!(buf.get(2), Some(100));
}
