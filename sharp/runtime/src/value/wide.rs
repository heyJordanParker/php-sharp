//! The functions of a `List` that holds the numbers of small objects in place of the objects.
//!
//! Compiled code has a list of points hold each point as its two numbers, one after the other. No code counts holders of
//! them, and each function here reads and gives them where they stand, as a few words are no one value to a caller.

use std::mem::ManuallyDrop;

use super::List;

/// The numbers of a small object, each an `int` or the bits of a `float`.
#[repr(transparent)]
#[derive(Clone, Copy, Debug)]
pub struct Wide<const COUNT: usize>([u64; COUNT]);

/// The functions for one number of words.
macro_rules! of_words {
    ($($count:literal: $new:ident $join:ident $add:ident $set:ident $own:ident $clear:ident $remove_at:ident $insert:ident
        $extend:ident $addresses:ident;)*) => { $(
        /// The `List` of the `count` elements at `values`.
        ///
        /// # Safety
        ///
        /// `values` points at `count` elements.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $new(values: *const Wide<$count>, count: usize) -> List<Wide<$count>> {
            // SAFETY: the caller's contract above.
            List::copy_of(unsafe { std::slice::from_raw_parts(values, count) })
        }

        /// The `List` of the elements of `left`, then of `right`.
        #[unsafe(no_mangle)]
        pub extern "C" fn $join(left: List<Wide<$count>>, right: List<Wide<$count>>) -> List<Wide<$count>> {
            List::new([&*left, &*right].concat())
        }

        /// Adds an element to the list the slot holds.
        #[unsafe(no_mangle)]
        pub extern "C" fn $add(list: &mut List<Wide<$count>>, value: &Wide<$count>) {
            list.add(*value);
        }

        /// Replaces the element at an index the list the slot holds has.
        #[unsafe(no_mangle)]
        pub extern "C" fn $set(list: &mut List<Wide<$count>>, index: usize, value: &Wide<$count>) {
            list.replace(index, *value);
        }

        /// Makes the slot the only holder of its list.
        #[unsafe(no_mangle)]
        pub extern "C" fn $own(list: &mut List<Wide<$count>>) {
            list.own();
        }

        /// Takes every element out of the list the slot holds.
        #[unsafe(no_mangle)]
        pub extern "C" fn $clear(list: &mut List<Wide<$count>>) {
            list.change(Vec::clear);
        }

        /// Takes the element at an index the list has out of it, and writes it to `taken`.
        #[unsafe(no_mangle)]
        pub extern "C" fn $remove_at(list: &mut List<Wide<$count>>, index: usize, taken: &mut Wide<$count>) {
            *taken = list.remove(index);
        }

        /// Adds an element at an index that is no further than the end of the list.
        #[unsafe(no_mangle)]
        pub extern "C" fn $insert(list: &mut List<Wide<$count>>, index: usize, value: &Wide<$count>) -> bool {
            list.insert(index, *value);

            true
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $extend(list: &mut List<Wide<$count>>, more: ManuallyDrop<List<Wide<$count>>>) {
            list.extend(&more);
        }

        /// The address of each element of the list, which no code changes while it reads them.
        #[unsafe(no_mangle)]
        pub extern "C" fn $addresses(values: ManuallyDrop<List<Wide<$count>>>) -> List<i64> {
            List::new(values.iter().map(|value| std::ptr::from_ref(value) as i64).collect())
        }
    )* };
}

of_words! {
    2: sharp_list_twos sharp_list_join_twos sharp_list_add_two sharp_list_set_two sharp_list_own_two sharp_list_clear_twos
        sharp_list_remove_at_twos sharp_list_insert_twos sharp_list_extend_twos sharp_list_addresses_twos;
    3: sharp_list_threes sharp_list_join_threes sharp_list_add_three sharp_list_set_three sharp_list_own_three sharp_list_clear_threes
        sharp_list_remove_at_threes sharp_list_insert_threes sharp_list_extend_threes sharp_list_addresses_threes;
    4: sharp_list_fours sharp_list_join_fours sharp_list_add_four sharp_list_set_four sharp_list_own_four sharp_list_clear_fours
        sharp_list_remove_at_fours sharp_list_insert_fours sharp_list_extend_fours sharp_list_addresses_fours;
}
