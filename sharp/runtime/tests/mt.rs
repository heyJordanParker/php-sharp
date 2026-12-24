use sharp_runtime::mt::mt_rand;
use sharp_runtime::mt::mt_rand_between;
use sharp_runtime::mt::mt_srand;

#[test]
fn a_seed_gives_phps_numbers() {
    mt_srand(Some(1), 0, &mut |_| {});
    assert_eq!([mt_rand(), mt_rand(), mt_rand()], [895_547_922, 2_141_438_069, 1_546_885_062]);
    mt_srand(Some(1), 0, &mut |_| {});
    assert!((1..=6).contains(&mt_rand_between(1, 6).unwrap_or(0)));
    assert_eq!(
        mt_rand_between(2, 1).err().map(|error| error.0),
        Some("mt_rand(): Argument #2 ($max) must be greater than or equal to argument #1 ($min)")
    );
}
