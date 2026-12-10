use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::get_mixed;
use mago_codex::ttype::union::*;

use mago_codex::ttype::atomic::mixed::TMixed;
use mago_codex::ttype::get_int;
use mago_codex::ttype::get_list;
use mago_codex::ttype::get_never;
use mago_codex::ttype::get_null;
use mago_codex::ttype::get_string;
use mago_codex::ttype::get_void;

#[test]
fn test_as_nullable_adds_null_as_the_combiner_joins_it() {
    let two_lists =
        TUnion::from_vec([get_list(get_int()).types.as_ref(), get_list(get_string()).types.as_ref()].concat());

    assert_eq!(
        two_lists.clone().as_nullable(),
        TUnion::from_vec([two_lists.types.as_ref(), get_null().types.as_ref()].concat())
    );
    assert_eq!(get_never().as_nullable(), get_null());
    assert_eq!(get_void().as_nullable(), get_null());
    assert_eq!(TUnion::from_atomic(TAtomic::Error).as_nullable(), TUnion::from_atomic(TAtomic::Error));
    assert_eq!(TUnion::from_atomic(TAtomic::Mixed(TMixed::truthy())).as_nullable(), get_mixed());
}
