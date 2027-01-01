use mago_codex::metadata::shared::*;

#[test]
fn a_copy_shares_its_entry_until_it_writes_and_then_owns_it_alone() {
    let original = Shared::new(vec![1]);
    let mut copy = original.clone();
    assert!(Shared::ptr_eq(&original, &copy));

    copy.push(2);

    assert_eq!(*original, [1]);
    assert_eq!(*copy, [1, 2]);
    assert!(!Shared::ptr_eq(&original, &copy));
}

#[cfg(feature = "serde")]
#[allow(clippy::unwrap_used)]
mod stored_entries {
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;

    use mago_word::Word;
    use mago_word::word;

    use mago_codex::metadata::flags::MetadataFlags;
    use mago_codex::metadata::shared::*;

    static DECODES: AtomicUsize = AtomicUsize::new(0);

    #[derive(Debug, PartialEq, serde::Serialize)]
    struct Counted(u32);

    impl Headed for Counted {
        fn head(&self) -> Head {
            let flags = if self.0 == 1 { MetadataFlags::POPULATED } else { MetadataFlags::empty() };

            Head { flags, file_id: None }
        }
    }

    impl<'de> serde::Deserialize<'de> for Counted {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            DECODES.fetch_add(1, Ordering::SeqCst);

            u32::deserialize(deserializer).map(Counted)
        }
    }

    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Named(Word);

    impl Headed for Named {}

    fn encode(value: &impl serde::Serialize) -> Vec<u8> {
        bincode::serde::encode_to_vec(value, bincode::config::standard()).unwrap()
    }

    fn decode<T>(bytes: &[u8]) -> T
    where
        T: serde::de::DeserializeOwned,
    {
        bincode::serde::decode_from_slice(bytes, bincode::config::standard()).unwrap().0
    }

    #[test]
    fn an_entry_decodes_on_its_first_read_and_a_never_read_entry_is_never_decoded() {
        let bytes = encode(&vec![Shared::new(Counted(1)), Shared::new(Counted(2))]);
        let before = DECODES.load(Ordering::SeqCst);

        let entries: Vec<Shared<Counted>> = decode(&bytes);

        assert!(Shared::head(&entries[0]).flags.is_populated());
        assert!(!Shared::head(&entries[1]).flags.is_populated());
        assert_eq!(DECODES.load(Ordering::SeqCst) - before, 0, "a decode of the part, or of a head, decoded an entry");
        assert_eq!(*entries[0], Counted(1));
        assert_eq!(DECODES.load(Ordering::SeqCst) - before, 1, "the first read didn't decode its entry once");
        assert_eq!(*entries[0], Counted(1));
        assert_eq!(DECODES.load(Ordering::SeqCst) - before, 1, "a second read decoded the entry again");
    }

    #[test]
    fn a_stored_entry_read_during_an_encode_is_written_with_that_encodes_table() {
        let (bytes, words) = Word::with_indexes(|| encode(&Shared::new(Named(word("alpha")))));
        let stored: Shared<Named> = Word::with_table(words, || decode(&bytes));
        let after = word("gamma");

        let (_, part_words) = Word::with_indexes(|| {
            assert_eq!(*stored, Named(word("alpha")));

            encode(&(&stored, after))
        });

        assert!(part_words.contains(&after), "the word after the first read was written as bytes, not as an index");
        assert!(part_words.contains(&word("alpha")));
    }

    #[test]
    fn a_first_read_during_another_parts_encode_keeps_that_parts_word_table() {
        let after = word("delta");

        let (_, words) = Word::with_indexes(|| {
            Word::with_table(vec![word("epsilon")], || ());

            encode(&after)
        });

        assert_eq!(words, vec![after]);
    }
}
