use mago_allocator::LocalArena;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::constant::ConstantMetadata;
use mago_codex::metadata::flags::MetadataFlags;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::metadata::module::NamespaceImportMetadata;
use mago_codex::metadata::shared::Shared;
use mago_codex::scanner::scan_program;
use mago_database::file::DevPackage;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_hash::HashMap;
use mago_names::resolver::NameResolver;
use mago_php_version::PHPVersion;
use mago_span::Span;
use mago_syntax::parser::parse_file;
use mago_word::Word;
use mago_word::ascii_lowercase_constant_name_word;
use mago_word::ascii_lowercase_word;
use mago_word::empty_word;
use mago_word::word;
use std::borrow::Cow;
mod should_replace_metadata_tests {
    use super::*;

    /// Whether merging a codebase that declares a class-like with `new` into one that declares it with `existing` keeps
    /// the new declaration, as [`CodebaseMetadata::extend`] decides, with the names of the files the merged codebase
    /// knows.
    fn should_replace_metadata(
        file_names: &HashMap<FileId, Word>,
        (existing_flags, existing_span): (MetadataFlags, Span),
        (new_flags, new_span): (MetadataFlags, Span),
    ) -> bool {
        let name = word("Declared");
        let mut existing = CodebaseMetadata::new();
        existing
            .class_likes
            .insert(name, Shared::new(ClassLikeMetadata::new(name, name, existing_span, None, existing_flags)));

        let mut merged = CodebaseMetadata::new();
        for (file, file_name) in file_names {
            merged.name_file(*file, file_name.as_bytes());
        }
        merged.class_likes.insert(name, Shared::new(ClassLikeMetadata::new(name, name, new_span, None, new_flags)));

        existing.extend(merged);

        let kept = &existing.class_likes[&name];
        kept.span == new_span && kept.flags == new_flags
    }

    /// [`should_replace_metadata`] on two declarations of files that no name is known for.
    fn replaces(existing_flags: MetadataFlags, existing_span: Span, new_flags: MetadataFlags, new_span: Span) -> bool {
        should_replace_metadata(&HashMap::default(), (existing_flags, existing_span), (new_flags, new_span))
    }

    /// Of two declarations with the same priority, the one whose file's name sorts first is kept, whichever file id
    /// sorts first and whichever is merged first, and in one file the earlier one.
    #[test]
    fn the_file_whose_name_sorts_first_keeps_the_name() {
        let flags = MetadataFlags::USER_DEFINED;
        let (app, src) = (FileId::new(b"app/Shop/Cart.sharp"), FileId::new(b"src/Shop/Cart.sharp"));
        let file_names: HashMap<FileId, Word> =
            [(app, word("app/Shop/Cart.sharp")), (src, word("src/Shop/Cart.sharp"))].into_iter().collect();
        let (in_app, in_src) = (Span::new(app, 40.into(), 60.into()), Span::new(src, 0.into(), 20.into()));

        assert!(src < app, "the file ids sort the other way from the names");
        assert!(should_replace_metadata(&file_names, (flags, in_src), (flags, in_app)));
        assert!(!should_replace_metadata(&file_names, (flags, in_app), (flags, in_src)));

        let earlier = Span::new(app, 0.into(), 20.into());
        assert!(should_replace_metadata(&file_names, (flags, in_app), (flags, earlier)));
    }

    /// Scans a class `Cart` declared in the file `name`, a file of the standard library when `library` is set.
    fn declare_cart(name: &'static str, library: bool) -> (CodebaseMetadata, FileId) {
        let mut file =
            File::new(Cow::Borrowed(name.as_bytes()), FileType::Host, None, Cow::Borrowed(b"<?php class Cart {}"));
        file.is_standard_library = library;
        let id = file.id;
        let arena = LocalArena::new();
        let program = parse_file(&arena, &file);
        let resolved_names = NameResolver::new(&arena).resolve(program);

        (scan_program(&arena, &file, program, &resolved_names, PHPVersion::LATEST), id)
    }

    /// `sharp` ships the standard library beside itself, which Composer downloads into a dev-only package's folder, so
    /// the library's files belong to no package, while the package's own stay refused.
    #[test]
    fn the_standard_library_belongs_to_no_dev_only_package_whose_folder_holds_it() {
        const FOLDER: &str = "vendor/heyjordanparker/mago-sharp/";
        let package = DevPackage {
            name: "heyjordanparker/mago-sharp".into(),
            folder: FOLDER.as_bytes().into(),
            features: Vec::new(),
        };
        let scan = |name: String, library: bool, packages: Vec<DevPackage>| {
            let mut file = File::new(
                Cow::Owned(name.into_bytes()),
                FileType::Host,
                None,
                Cow::Borrowed(b"<?php class Console {}"),
            );
            file.is_standard_library = library;
            file.dev_packages = packages.into();
            let id = file.id;
            let arena = LocalArena::new();
            let program = parse_file(&arena, &file);
            let resolved_names = NameResolver::new(&arena).resolve(program);

            (scan_program(&arena, &file, program, &resolved_names, PHPVersion::LATEST), id)
        };

        let (mut codebase, user) = scan("app/Commands.php".to_owned(), false, vec![package.clone()]);
        let (library, console) = scan(format!("{FOLDER}composer/bin/linux/library/Console.php"), true, Vec::new());
        let (own, wrapper) = scan(format!("{FOLDER}composer/src/Wrapper.php"), false, Vec::new());
        codebase.extend(library);
        codebase.extend(own);

        assert_eq!(codebase.dev_package(user, console), None);
        assert_eq!(codebase.dev_package(user, wrapper), Some(&package));
    }

    /// A declaration of the standard library keeps its name over a project's, whichever is merged first.
    #[test]
    fn the_standard_library_keeps_its_name_over_a_project_file() {
        let (library_codebase, library) = declare_cart("library/Sharp/Cart.php", true);
        let (project_codebase, _) = declare_cart("src/App/Cart.php", false);
        let key = ascii_lowercase_word(b"Cart");

        let mut library_first = library_codebase.clone();
        library_first.extend(project_codebase.clone());
        let mut project_first = project_codebase;
        project_first.extend(library_codebase);

        assert_eq!(library_first.class_likes[&key].span.file_id, library);
        assert_eq!(project_first.class_likes[&key].span.file_id, library);
    }

    #[test]
    fn non_polyfill_replaces_polyfill() {
        let polyfill = MetadataFlags::POLYFILL;
        let real = MetadataFlags::empty();
        assert!(replaces(polyfill, Span::dummy(0, 100), real, Span::dummy(0, 100)));
        assert!(!replaces(real, Span::dummy(0, 100), polyfill, Span::dummy(0, 100)));
    }

    #[test]
    fn polyfill_does_not_replace_non_polyfill_even_with_smaller_span() {
        let real = MetadataFlags::empty();
        let polyfill = MetadataFlags::POLYFILL;
        assert!(!replaces(real, Span::dummy(500, 600), polyfill, Span::dummy(0, 10)));
    }

    #[test]
    fn user_defined_beats_polyfill_flag() {
        let polyfill_user = MetadataFlags::POLYFILL | MetadataFlags::USER_DEFINED;
        let plain = MetadataFlags::empty();
        assert!(!replaces(polyfill_user, Span::dummy(0, 10), plain, Span::dummy(0, 10)));
        assert!(replaces(plain, Span::dummy(0, 10), polyfill_user, Span::dummy(0, 10)));
    }

    #[test]
    fn two_user_defined_fall_through_to_polyfill_check() {
        let a = MetadataFlags::POLYFILL | MetadataFlags::USER_DEFINED;
        let b = MetadataFlags::USER_DEFINED;
        assert!(replaces(a, Span::dummy(0, 10), b, Span::dummy(0, 10)));
        assert!(!replaces(b, Span::dummy(0, 10), a, Span::dummy(0, 10)));
    }

    /// A library's polyfill never replaces what the engine builds in, though it is user-defined, and the built-in
    /// replaces the polyfill whichever the scan met first.
    #[test]
    fn a_built_in_keeps_its_name_from_a_user_defined_polyfill() {
        let builtin = MetadataFlags::BUILTIN;
        let polyfill = MetadataFlags::POLYFILL | MetadataFlags::USER_DEFINED;
        assert!(!replaces(builtin, Span::dummy(0, 10), polyfill, Span::dummy(0, 10)));
        assert!(replaces(polyfill, Span::dummy(0, 10), builtin, Span::dummy(0, 10)));
    }

    #[test]
    fn two_non_polyfills_fall_through_to_priority_rules() {
        let user = MetadataFlags::USER_DEFINED;
        let builtin = MetadataFlags::BUILTIN;
        assert!(!replaces(user, Span::dummy(0, 10), builtin, Span::dummy(0, 10)));
        assert!(replaces(builtin, Span::dummy(0, 10), user, Span::dummy(0, 10)));
    }

    #[test]
    fn patch_beats_vendored() {
        let vendored = MetadataFlags::empty();
        let patch = MetadataFlags::PATCH;
        assert!(replaces(vendored, Span::dummy(0, 100), patch, Span::dummy(0, 100)));
        assert!(!replaces(patch, Span::dummy(0, 100), vendored, Span::dummy(0, 100)));
    }

    #[test]
    fn patch_beats_builtin() {
        let builtin = MetadataFlags::BUILTIN;
        let patch = MetadataFlags::PATCH;
        assert!(replaces(builtin, Span::dummy(0, 100), patch, Span::dummy(0, 100)));
        assert!(!replaces(patch, Span::dummy(0, 100), builtin, Span::dummy(0, 100)));
    }

    #[test]
    fn external_beats_builtin_and_vendored() {
        let external = MetadataFlags::EXTERNAL;
        let builtin = MetadataFlags::BUILTIN;
        let vendored = MetadataFlags::empty();

        assert!(replaces(builtin, Span::dummy(0, 100), external, Span::dummy(500, 600)));
        assert!(!replaces(external, Span::dummy(500, 600), builtin, Span::dummy(0, 100)));
        assert!(replaces(vendored, Span::dummy(0, 100), external, Span::dummy(500, 600)));
        assert!(!replaces(external, Span::dummy(500, 600), vendored, Span::dummy(0, 100)));
    }

    #[test]
    fn patch_and_user_defined_beat_external() {
        let external = MetadataFlags::EXTERNAL;
        let patch = MetadataFlags::PATCH;
        let user = MetadataFlags::USER_DEFINED;

        assert!(replaces(external, Span::dummy(0, 100), patch, Span::dummy(500, 600)));
        assert!(!replaces(patch, Span::dummy(500, 600), external, Span::dummy(0, 100)));
        assert!(replaces(external, Span::dummy(0, 100), user, Span::dummy(500, 600)));
        assert!(!replaces(user, Span::dummy(500, 600), external, Span::dummy(0, 100)));
    }

    #[test]
    fn user_defined_beats_patch() {
        let user = MetadataFlags::USER_DEFINED;
        let patch = MetadataFlags::PATCH;
        assert!(!replaces(user, Span::dummy(0, 100), patch, Span::dummy(0, 100)));
        assert!(replaces(patch, Span::dummy(0, 100), user, Span::dummy(0, 100)));
    }

    #[test]
    fn patch_does_not_beat_user_defined_even_with_smaller_span() {
        let user = MetadataFlags::USER_DEFINED;
        let patch = MetadataFlags::PATCH;
        assert!(!replaces(user, Span::dummy(500, 600), patch, Span::dummy(0, 10)));
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn patch_function_like_leaves_vendor_owning_slot() {
        // Patches may only refine type information on an existing function-like; they must
        // never become the slot owner. The non-patch source's span/file id stay put so that
        // `extract_owned_keys` records vendor-as-owner — otherwise the patch's entry would
        // outlive a vendor deletion in incremental mode (orphan function-like bug).
        use mago_codex::metadata::function_like::FunctionLikeKind;

        let name = word("foo");
        let key = (empty_word(), name);
        let vendor_span = Span::dummy(0, 100);
        let patch_span = Span::dummy(500, 600);

        let vendor =
            FunctionLikeMetadata::new(FunctionLikeKind::Function, name, name, vendor_span, MetadataFlags::empty());
        let mut codebase = CodebaseMetadata::new();
        codebase.function_likes.insert(key, vendor.into());

        let patch = FunctionLikeMetadata::new(FunctionLikeKind::Function, name, name, patch_span, MetadataFlags::PATCH);
        codebase.patch_function_likes.insert(key, patch);

        codebase.apply_patches_pass();

        let merged = codebase.function_likes.get(&key).expect("function-like must remain after patch");
        assert_eq!(merged.span, vendor_span, "patch must not move the slot's span");
        assert!(!merged.flags.is_patch(), "patch must not flip the slot's flags");
    }

    #[test]
    fn patch_does_not_apply_to_user_defined_class() {
        let class_name = word("MyClass");
        let method_existing = word("doIt");

        let mut user_class =
            ClassLikeMetadata::new(class_name, class_name, Span::dummy(0, 100), None, MetadataFlags::USER_DEFINED);
        user_class.methods.insert(method_existing);

        let mut codebase = CodebaseMetadata::new();
        codebase.class_likes.insert(class_name, user_class.into());

        let mut patch_class =
            ClassLikeMetadata::new(class_name, class_name, Span::dummy(0, 50), None, MetadataFlags::PATCH);
        let method_new = word("patchedMethod");
        patch_class.methods.insert(method_new);

        codebase.patch_class_likes.insert(class_name, patch_class);

        codebase.apply_patches_pass();

        let class = &codebase.class_likes[&class_name];
        // Patch must not apply to a user-defined class.
        assert!(!class.methods.contains(&method_new));
        // User-defined class must be preserved intact.
        assert!(class.methods.contains(&method_existing));
        assert!(class.flags.is_user_defined());
        // No issues should be emitted.
        assert!(class.issues.is_empty(), "{:?}", class.issues);
    }
}

mod get_constant_or_global_tests {
    use super::*;

    fn codebase_with(names: &[&str]) -> CodebaseMetadata {
        let mut codebase = CodebaseMetadata::new();
        for name in names {
            codebase.constants.insert(
                ascii_lowercase_constant_name_word(name.as_bytes()),
                ConstantMetadata::new(word(name), Span::dummy(0, 1), MetadataFlags::empty()).into(),
            );
        }

        codebase
    }

    fn found(codebase: &CodebaseMetadata, resolved: &str, written: &str) -> Option<String> {
        codebase.get_constant_or_global(word(resolved), word(written)).map(|constant| constant.name.to_string())
    }

    #[test]
    fn a_namespaced_constant_wins_over_the_global_one_of_its_name() {
        let codebase = codebase_with(&["Lib\\LIMIT", "LIMIT"]);

        assert_eq!(found(&codebase, "Lib\\LIMIT", "LIMIT").as_deref(), Some("Lib\\LIMIT"));
    }

    #[test]
    fn the_global_constant_is_the_fallback_when_the_namespace_declares_none() {
        let codebase = codebase_with(&["LIMIT"]);

        assert_eq!(found(&codebase, "Lib\\LIMIT", "LIMIT").as_deref(), Some("LIMIT"));
        assert_eq!(found(&codebase, "Lib\\OTHER", "OTHER"), None);
    }
}

mod import_cycle_tests {
    use super::*;

    /// A codebase whose file `{namespace}\File{index}.sharp` imports each of `imports`, a class of another namespace.
    fn importing(files: &[(&str, &[&str])]) -> CodebaseMetadata {
        let mut codebase = CodebaseMetadata::new();
        for (index, (namespace, imports)) in files.iter().enumerate() {
            let file = word(format!("{namespace}\\File{index}.sharp").replace('\\', "/"));
            for (offset, import) in (0u32..).zip(imports.iter()) {
                let span = Span::new(FileId::new(file.as_bytes()), (offset * 10).into(), (offset * 10 + 5).into());
                codebase.namespace_imports.push(NamespaceImportMetadata::new(
                    file,
                    span,
                    word(namespace),
                    word(import),
                ));
            }
        }
        codebase.namespace_imports.sort_unstable();
        codebase.populate_derived_maps();

        codebase
    }

    fn cycle(codebase: &CodebaseMetadata, import: &str) -> Option<Vec<String>> {
        let own = codebase.namespace_imports.iter().find(|own| own.name.as_bytes() == import.as_bytes())?;

        Some(codebase.import_cycle(own.span)?.iter().map(|import| import.name.to_string()).collect())
    }

    /// Each import of a cycle names the shortest chain back, and an import into the cycle from outside it, or out of
    /// it, closes none.
    #[test]
    fn each_import_of_a_cycle_names_the_shortest_chain_back_and_no_other_import_names_one() {
        let codebase = importing(&[
            ("App\\Shop", &["App\\Billing\\Ledger", "App\\Stock\\Shelf"]),
            ("App\\Billing", &["App\\Shop\\Cart", "App\\Stock\\Count"]),
            ("App\\Stock", &["App\\Shop\\Order"]),
            ("App\\Web", &["App\\Shop\\Basket"]),
            ("App\\Shop", &["Lib\\Clock"]),
        ]);

        assert_eq!(
            cycle(&codebase, "App\\Billing\\Ledger"),
            Some(vec!["App\\Billing\\Ledger".to_string(), "App\\Shop\\Cart".to_string()])
        );
        assert_eq!(
            cycle(&codebase, "App\\Stock\\Count"),
            Some(vec![
                "App\\Stock\\Count".to_string(),
                "App\\Shop\\Order".to_string(),
                "App\\Billing\\Ledger".to_string()
            ])
        );
        assert_eq!(cycle(&codebase, "App\\Shop\\Basket"), None);
        assert_eq!(cycle(&codebase, "Lib\\Clock"), None);
    }
}

#[allow(clippy::unwrap_used)]
mod derived_maps_tests {
    use mago_codex::metadata::derived::DerivedMaps;

    use super::*;

    fn with_constant(name: &str) -> CodebaseMetadata {
        let mut codebase = CodebaseMetadata::new();
        codebase.constants.insert(
            ascii_lowercase_constant_name_word(name.as_bytes()),
            ConstantMetadata::new(word(name), Span::dummy(0, 1), MetadataFlags::empty()).into(),
        );

        codebase
    }

    #[test]
    fn the_maps_read_back_from_the_bytes_they_were_stored_as() {
        let mut codebase = with_constant("LIMIT");
        let maps = codebase.split_off_derived_maps();
        let stored = maps.encode_changed(None).unwrap();
        assert!(codebase.constants.is_empty());

        let read = DerivedMaps::read(|name| {
            let place = DerivedMaps::NAMES.iter().position(|held| *held == name)?;

            stored[place].clone()
        });
        codebase.put_derived_maps(read.unwrap());

        assert_eq!(codebase.constants, with_constant("LIMIT").constants);
    }

    #[test]
    fn only_a_map_that_changed_is_stored_again() {
        let last = with_constant("LIMIT").split_off_derived_maps();
        let same = with_constant("LIMIT").split_off_derived_maps();
        let changed = with_constant("OTHER").split_off_derived_maps();

        let stored = |maps: &DerivedMaps| -> Vec<&str> {
            let parts = maps.encode_changed(Some(&last)).unwrap();

            DerivedMaps::NAMES.iter().zip(parts).filter_map(|(name, part)| part.map(|_| *name)).collect()
        };

        assert!(stored(&same).is_empty());
        assert_eq!(stored(&changed), ["constants"]);
    }

    #[test]
    fn a_map_that_is_missing_reads_none_of_them() {
        let maps = with_constant("LIMIT").split_off_derived_maps();
        let stored = maps.encode_changed(None).unwrap();

        let read = DerivedMaps::read(|name| {
            let place = DerivedMaps::NAMES.iter().position(|held| *held == name && name != "constants")?;

            stored[place].clone()
        });

        assert!(read.is_none());
    }
}
