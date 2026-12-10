use std::iter::once;

use mago_span::Span;
use mago_word::WordSet;
use mago_word::word;

use mago_codex::identifier::method::MethodIdentifier;
use mago_codex::metadata::class_like_constant::ClassLikeConstantMetadata;
use mago_codex::metadata::enum_case::EnumCaseMetadata;
use mago_codex::metadata::flags::MetadataFlags;
use mago_codex::metadata::property::PropertyMetadata;
use mago_codex::misc::GenericParent;
use mago_codex::misc::VariableIdentifier;
use mago_codex::symbol::SymbolKind;
use mago_codex::ttype;
use mago_codex::ttype::template::GenericTemplate;
use mago_codex::ttype::template::variance::Variance;
use mago_codex::visibility::Visibility;

use mago_codex::metadata::class_like::ClassLikeMetadata;

fn has_code(issues: &[mago_reporting::Issue], code: &str) -> bool {
    issues.iter().any(|i| i.code.as_deref() == Some(code))
}

fn make(name: &str) -> ClassLikeMetadata {
    let a = word(name);
    ClassLikeMetadata::new(a, a, Span::dummy(0, 10), None, MetadataFlags::empty())
}

#[test]
fn incomplete_hierarchy_dependencies_hide_synthetic_enum_contracts() {
    let mut metadata = make("Example");
    metadata.kind = SymbolKind::Enum;
    metadata.invalid_dependencies.extend([
        word("unitenum"),
        word("backedenum"),
        word("__internal_do_not_use__intbackedenum"),
    ]);

    assert!(!metadata.has_incomplete_hierarchy());
    assert_eq!(metadata.incomplete_hierarchy_dependencies().collect::<Vec<_>>(), []);

    let missing = word("vendor\\missing\\contract");
    metadata.invalid_dependencies.insert(missing);

    assert!(metadata.has_incomplete_hierarchy());
    assert_eq!(metadata.incomplete_hierarchy_dependencies().collect::<Vec<_>>(), [missing]);
}

#[test]
fn apply_patch_adds_override_for_inherited_real_method() {
    let class_name = word("VendorClass");
    let mut vendored = make("VendorClass");
    let method_existing = word("existing");
    vendored.methods.insert(method_existing);
    vendored.declaring_method_ids.insert(method_existing, MethodIdentifier::new(class_name, method_existing));

    let mut patch = make("VendorClass");
    let method_override = word("inherited_method");
    patch.methods.insert(method_override);
    patch.declaring_method_ids.insert(method_override, MethodIdentifier::new(class_name, method_override));
    patch.appearing_method_ids.insert(method_override, MethodIdentifier::new(class_name, method_override));

    let inherited: WordSet = once(method_override).collect();
    vendored.apply_patch(&mut patch, &inherited);
    let issues = patch.issues;

    // The override is added to the real method set and to all three method-id maps, mirroring
    // what the scanner records for a directly-declared method. Seeding declaring/appearing is
    // what makes the populator keep this class (not the ancestor) as the declaring site, so the
    // refined function-like materialized at `(self, method)` actually wins.
    assert!(vendored.methods.contains(&method_override));
    assert_eq!(
        vendored.declaring_method_ids.get(&method_override),
        Some(&MethodIdentifier::new(class_name, method_override)),
    );
    assert_eq!(
        vendored.appearing_method_ids.get(&method_override),
        Some(&MethodIdentifier::new(class_name, method_override)),
    );
    assert!(!vendored.uninheritable_method_names.contains(&method_override));

    // No warning: patch overrides of inherited methods are expected and intentional.
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn apply_patch_adds_pseudo_methods() {
    let class_name = word("VendorClass");
    let mut vendored = make("VendorClass");

    let mut patch = make("VendorClass");
    let pseudo = word("magicMethod");
    patch.pseudo_methods.insert(pseudo);
    patch.declaring_method_ids.insert(pseudo, MethodIdentifier::new(class_name, pseudo));
    patch.appearing_method_ids.insert(pseudo, MethodIdentifier::new(class_name, pseudo));

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    // Pseudo-method added to the right sets and ID maps.
    assert!(vendored.pseudo_methods.contains(&pseudo));
    assert!(vendored.declaring_method_ids.contains_key(&pseudo));
    assert!(vendored.appearing_method_ids.contains_key(&pseudo));
    assert!(!vendored.uninheritable_method_names.contains(&pseudo));

    // Must not appear as a real method.
    assert!(!vendored.methods.contains(&pseudo));

    // No issues.
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn apply_patch_accepts_new_magic_property() {
    let mut vendored = make("VendorClass");

    let mut patch = make("VendorClass");
    let prop_magic = word("$magic");
    patch
        .magic_properties
        .insert(prop_magic, PropertyMetadata::new(VariableIdentifier(prop_magic), MetadataFlags::PATCH));

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(vendored.magic_properties.contains_key(&prop_magic));
    assert_eq!(vendored.magic_property_ids.get(&prop_magic), Some(&vendored.name));
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn apply_patch_does_not_touch_initialized_or_override_maps() {
    let mut vendored = make("VendorClass");
    let prop = word("$x");
    vendored.properties.insert(prop, PropertyMetadata::new(VariableIdentifier(prop), MetadataFlags::empty()));
    vendored.initialized_properties.insert(prop);
    vendored.overridden_property_ids.insert(prop, once(word("ParentClass")).collect());

    let mut patch = make("VendorClass");
    patch.properties.insert(prop, PropertyMetadata::new(VariableIdentifier(prop), MetadataFlags::PATCH));
    // patch has no initialized_properties entry and no overridden_property_ids

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    // initialized_properties must not be cleared by the patch
    assert!(vendored.initialized_properties.contains(&prop));
    // overridden_property_ids must not be cleared by the patch
    assert!(vendored.overridden_property_ids.contains_key(&prop));
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn apply_patch_adds_template_types() {
    let class_name = word("VendorClass");
    let mut vendored = make("VendorClass");

    let mut patch = make("VendorClass");
    let t = word("T");
    patch.template_types.insert(t, GenericTemplate::new(GenericParent::ClassLike(class_name), ttype::get_mixed()));
    patch.template_variance.push(Variance::Covariant);
    patch.template_readonly.insert(t);

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(vendored.template_types.contains_key(&t));
    assert_eq!(vendored.template_variance.first().copied(), Some(Variance::Covariant));
    assert!(vendored.template_readonly.contains(&t));
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn apply_patch_refines_existing_template_and_appends_new() {
    let class_name = word("VendorClass");
    let mut vendored = make("VendorClass");
    let t = word("T");
    let u = word("U");

    // Original has T (invariant, constraint = mixed) and U (covariant).
    vendored.template_types.insert(t, GenericTemplate::new(GenericParent::ClassLike(class_name), ttype::get_mixed()));
    vendored.template_types.insert(u, GenericTemplate::new(GenericParent::ClassLike(class_name), ttype::get_mixed()));
    vendored.template_variance = vec![Variance::Invariant, Variance::Covariant];

    // Patch refines T (now contravariant) and adds V (invariant).
    let mut patch = make("VendorClass");
    let v = word("V");
    patch.template_types.insert(t, GenericTemplate::new(GenericParent::ClassLike(class_name), ttype::get_int()));
    patch.template_types.insert(v, GenericTemplate::new(GenericParent::ClassLike(class_name), ttype::get_string()));
    patch.template_variance = vec![Variance::Contravariant, Variance::Invariant];

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    // T refined, U preserved, V appended → order T=0, U=1, V=2
    assert_eq!(vendored.template_types.keys().copied().collect::<Vec<_>>(), [t, u, v]);
    assert_eq!(vendored.template_variance, [Variance::Contravariant, Variance::Covariant, Variance::Invariant]);

    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn apply_patch_preserves_original_only_readonly_template() {
    // Original: T is readonly. Patch adds U but does not re-declare T.
    // T must remain readonly after the patch — the patch can add readonly
    // entries but must not strip existing ones by omitting them.
    let class_name = word("VendorClass");
    let mut vendored = make("VendorClass");
    let t = word("T");
    vendored.template_types.insert(t, GenericTemplate::new(GenericParent::ClassLike(class_name), ttype::get_mixed()));
    vendored.template_variance.push(Variance::Invariant);
    vendored.template_readonly.insert(t);

    let mut patch = make("VendorClass");
    let u = word("U");
    patch.template_types.insert(u, GenericTemplate::new(GenericParent::ClassLike(class_name), ttype::get_mixed()));
    patch.template_variance.push(Variance::Invariant);

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(vendored.template_readonly.contains(&t), "T should remain readonly after patch");
    assert!(!vendored.template_readonly.contains(&u), "U was not declared readonly by the patch");
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn apply_patch_rejects_kind_mismatch() {
    let mut vendored = make("VendorClass");
    let mut patch = make("VendorClass");
    patch.kind = SymbolKind::Interface;

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(has_code(&issues, "patch-kind-mismatch"));
}

#[test]
fn apply_patch_rejects_trait_use() {
    let mut vendored = make("VendorClass");
    let mut patch = make("VendorClass");
    patch.used_traits.insert(word("SomeTrait"));

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(has_code(&issues, "patch-declares-trait"));
}

#[test]
fn apply_patch_rejects_hierarchy_mismatch() {
    let mut vendored = make("VendorClass");
    vendored.direct_parent_class = Some(word("ActualParent"));

    let mut patch = make("VendorClass");
    patch.direct_parent_class = Some(word("WrongParent"));

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(has_code(&issues, "patch-hierarchy-mismatch"));
}

#[test]
fn apply_patch_rejects_new_method_not_in_ancestors() {
    let mut vendored = make("VendorClass");
    let mut patch = make("VendorClass");
    patch.methods.insert(word("newMethod"));

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(has_code(&issues, "patch-introduces-new-method"));
}

#[test]
fn apply_patch_rejects_new_property() {
    let mut vendored = make("VendorClass");
    let mut patch = make("VendorClass");
    let prop = word("$newProp");
    patch.properties.insert(prop, PropertyMetadata::new(VariableIdentifier(prop), MetadataFlags::PATCH));

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(has_code(&issues, "patch-introduces-new-property"));
}

#[test]
fn apply_patch_rejects_new_constant() {
    let mut vendored = make("VendorClass");
    let mut patch = make("VendorClass");
    let c = word("NEW_CONST");
    patch
        .constants
        .insert(c, ClassLikeConstantMetadata::new(c, Span::dummy(0, 5), Visibility::Public, MetadataFlags::PATCH));

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(has_code(&issues, "patch-introduces-new-constant"));
}

#[test]
fn apply_patch_rejects_enum_cases() {
    let mut vendored = make("VendorClass");
    let mut patch = make("VendorClass");
    let case = word("CaseA");
    patch
        .enum_cases
        .insert(case, EnumCaseMetadata::new(case, Span::dummy(0, 3), Span::dummy(0, 5), MetadataFlags::PATCH));

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(has_code(&issues, "patch-enum-cases-ignored"));
}

#[test]
fn apply_patch_rejects_property_structural_mismatch() {
    let mut vendored = make("VendorClass");
    let prop = word("$x");
    vendored.properties.insert(prop, PropertyMetadata::new(VariableIdentifier(prop), MetadataFlags::empty()));

    let mut patch = make("VendorClass");
    patch
        .properties
        .insert(prop, PropertyMetadata::new(VariableIdentifier(prop), MetadataFlags::PATCH | MetadataFlags::STATIC));

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(has_code(&issues, "patch-property-structural-mismatch"));
}

#[test]
fn apply_patch_rejects_constant_structural_mismatch() {
    let mut vendored = make("VendorClass");
    let c = word("MY_CONST");
    vendored
        .constants
        .insert(c, ClassLikeConstantMetadata::new(c, Span::dummy(0, 5), Visibility::Private, MetadataFlags::empty()));

    let mut patch = make("VendorClass");
    patch
        .constants
        .insert(c, ClassLikeConstantMetadata::new(c, Span::dummy(0, 5), Visibility::Public, MetadataFlags::PATCH));

    vendored.apply_patch(&mut patch, &WordSet::default());
    let issues = patch.issues;

    assert!(has_code(&issues, "patch-constant-structural-mismatch"));
}
