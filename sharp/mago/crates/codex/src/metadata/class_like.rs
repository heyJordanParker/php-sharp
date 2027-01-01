use foldhash::fast::FixedState;
use indexmap::IndexMap;
use mago_php_version::PHPVersion;
use mago_php_version::PHPVersionRange;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Span;
use mago_word::Word;
use mago_word::WordMap;
use mago_word::WordSet;
use smallvec::SmallVec;

use crate::flags::attribute::AttributeFlags;
use crate::identifier::method::MethodIdentifier;
use crate::issue::ScanningIssueKind;
use crate::metadata::CodebaseMetadata;
use crate::metadata::attribute::AttributeMetadata;
use crate::metadata::class_like_constant::ClassLikeConstantMetadata;
use crate::metadata::enum_case::EnumCaseMetadata;
use crate::metadata::flags::MetadataFlags;
use crate::metadata::function_like::FunctionLikeMetadata;
use crate::metadata::machine::MachineMetadata;
use crate::metadata::property::PropertyMetadata;
use crate::metadata::shared::Head;
use crate::metadata::shared::Headed;
use crate::metadata::shared::Shared;
use crate::metadata::ttype::TypeMetadata;
use crate::metadata::version_constraint::VersionConstraint;
use crate::misc::GenericParent;
use crate::symbol::SymbolKind;
use crate::symbol::Symbols;
use crate::ttype::atomic::TAtomic;
use crate::ttype::template::GenericTemplate;
use crate::ttype::template::variance::Variance;
use crate::ttype::union::TUnion;
use crate::visibility::Visibility;

/// Type alias for template types stored in metadata.
/// Maps template parameter names to their defining entity and constraint type.
pub type TemplateTypes = IndexMap<Word, GenericTemplate, FixedState>;

/// Contains comprehensive metadata for a PHP class-like structure (class, interface, trait, enum).
///
/// Aggregates information about inheritance, traits, generics, methods, properties, constants,
/// attributes, docblock tags, analysis flags, and more.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ClassLikeMetadata {
    pub name: Word,
    pub original_name: Word,
    #[cfg_attr(feature = "serde", serde(default))]
    pub aliases: Vec<Word>,
    pub span: Span,
    pub direct_parent_interfaces: WordSet,
    pub all_parent_interfaces: WordSet,
    pub direct_parent_class: Option<Word>,
    pub require_extends: WordSet,
    pub require_implements: WordSet,
    pub all_parent_classes: WordSet,
    pub used_traits: WordSet,
    /// Each alias a `use` adaptation declares, as written, with the trait its method reference names, when it names
    /// one, and the method, as written: `T::m as x` is `x` to `(Some(T), m)`.
    pub trait_alias_map: WordMap<(Option<Word>, Word)>,
    /// Each visibility a `use` adaptation gives, by the alias, or by the method when it declares no alias, as written,
    /// with the trait its method reference names, when it names one.
    pub trait_visibility_map: WordMap<(Option<Word>, Visibility)>,
    pub trait_final_map: WordSet,
    /// The trait methods an `insteadof` leaves out, as `(trait, method)` as written: `A::m insteadof B` leaves out
    /// `(B, m)`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub trait_exclusions: Vec<(Word, Word)>,
    pub child_class_likes: Option<WordSet>,
    pub name_span: Option<Span>,
    pub kind: SymbolKind,
    pub template_types: TemplateTypes,
    pub template_readonly: WordSet,
    pub template_variance: Vec<Variance>,
    pub template_extended_offsets: WordMap<Vec<TUnion>>,
    pub template_extended_parameters: WordMap<IndexMap<Word, TUnion, FixedState>>,
    pub template_extended_parameter_paths: WordMap<Vec<IndexMap<Word, TUnion, FixedState>>>,
    pub template_type_extends_count: WordMap<usize>,
    pub template_type_implements_count: WordMap<usize>,
    pub template_type_uses_count: WordMap<usize>,
    /// The PHP# named constructors this class-like's code calls through a type parameter, spec section 11, as the
    /// `fromJson` of `new TItem.fromJson(json)`: each with the entity that declares the type parameter and its name.
    #[cfg_attr(feature = "serde", serde(default))]
    pub type_parameter_named_constructors: Vec<(GenericParent, Word, Word)>,
    /// The statics this class-like's code calls through a type parameter, spec section 11, as the `wireName` of
    /// `T.wireName()`: each with the entity that declares the type parameter and its name.
    #[cfg_attr(feature = "serde", serde(default))]
    pub type_parameter_static_calls: Vec<(GenericParent, Word, Word)>,
    /// Whether the class-like or an ancestor of it is PHP#'s, so it keys its methods by their exact names, as the
    /// engine's `SHARP_CLASS_EXACT_NAMES` does, spec section 24: `total` and `Total` are two methods, and each is found
    /// only as declared. Every other class-like keys a method by its lowercase name, as PHP does. The scanner sets it
    /// for a PHP# class-like, and the populator for one that inherits it.
    #[cfg_attr(feature = "serde", serde(default))]
    pub exact_names: bool,
    /// Whether the class is PHP#'s `synchronized`, spec section 34: each call from outside its call chain waits for the
    /// running call to end.
    #[cfg_attr(feature = "serde", serde(default))]
    pub is_synchronized: bool,
    /// The span of the `class` keyword of a class's declaration, where `synchronized` goes, and none for any other
    /// class-like.
    #[cfg_attr(feature = "serde", serde(default))]
    pub class_keyword_span: Option<Span>,
    /// The key of each method the class-like declares, as `exact_names` says.
    pub methods: WordSet,
    pub pseudo_methods: WordSet,
    pub static_pseudo_methods: WordSet,
    pub declaring_method_ids: WordMap<MethodIdentifier>,
    pub appearing_method_ids: WordMap<MethodIdentifier>,
    /// The names in `declaring_method_ids` a child doesn't inherit: each private method that is not a constructor, a
    /// `__clone` or a trait's, and each private method it took from a trait.
    pub uninheritable_method_names: WordSet,
    /// For each method that overrides or implements a parent's, the parents' methods it does, one per parent class, in
    /// the order population found them.
    pub overridden_method_ids: WordMap<SmallVec<[MethodIdentifier; 1]>>,
    /// The PHP# laws the class-like states, spec section 28, by lowercase name: each a static function-like that
    /// returns `bool`. A law is never one of `methods`, so no method rule reaches it.
    #[cfg_attr(feature = "serde", serde(default))]
    pub laws: WordMap<FunctionLikeMetadata>,
    pub properties: WordMap<PropertyMetadata>,
    /// Magic properties documented via `@property`/`@property-read`/`@property-write` in this
    /// class-like's own docblock.
    ///
    /// These describe the external `__get`/`__set` interface and are kept separate from the
    /// real declarations in `properties`; which of the two governs a given access is decided
    /// at resolution time from the call site's scope.  Inherited tags are reachable through
    /// `magic_property_ids`, mirroring how `declaring_property_ids` works for real properties.
    pub magic_properties: WordMap<PropertyMetadata>,
    /// Maps every magic property name reachable on this class-like (own or inherited) to the
    /// class-like whose docblock declares the tag.  An own tag beats inherited ones; between
    /// tags inherited from unrelated parents, the first-populated parent wins (as with real
    /// property inheritance).
    pub magic_property_ids: WordMap<Word>,
    pub appearing_property_ids: WordMap<Word>,
    pub declaring_property_ids: WordMap<Word>,
    pub inheritable_property_ids: WordMap<Word>,
    pub overridden_property_ids: WordMap<WordSet>,
    pub initialized_properties: WordSet,
    pub constants: WordMap<ClassLikeConstantMetadata>,
    pub trait_constant_ids: WordMap<Word>,
    pub enum_cases: WordMap<EnumCaseMetadata>,
    pub invalid_dependencies: WordSet,
    pub attributes: Vec<AttributeMetadata>,
    /// The backing type of a backed enum.
    pub enum_type: Option<TAtomic>,
    /// The built-in type a PHP# struct is stored as, `string`, `int`, `float` or `bool`, spec section 10.
    pub struct_backing_type: Option<TAtomic>,
    pub has_sealed_methods: Option<bool>,
    pub has_sealed_properties: Option<bool>,
    pub permitted_inheritors: Option<WordSet>,
    pub issues: Vec<Issue>,
    pub attribute_flags: Option<AttributeFlags>,
    pub flags: MetadataFlags,
    pub type_aliases: WordMap<TypeMetadata>,
    /// Imported type aliases in the form of (`from_fqcn`, `type_name`, span)
    pub imported_type_aliases: WordMap<(Word, Word, Span)>,
    /// Mixin types from @mixin annotations - these types' methods/properties
    /// can be accessed via magic methods (__call, __get, __set, __callStatic)
    pub mixins: Vec<TypeMetadata>,
    pub version_constraint: VersionConstraint,
    /// The cases and moves of a PHP# machine, spec section 20.2, which runs as this abstract class.
    #[cfg_attr(feature = "serde", serde(default))]
    pub machine: Option<MachineMetadata>,
}

/// A key a PHP# struct's or class's stored form holds, which its `parse` reads, spec section 10: a main constructor
/// parameter, or another stored property, whatever its write visibility.
#[derive(Clone, Copy, Debug)]
pub struct ParsedField<'codebase> {
    /// The name, without `$`.
    pub name: &'codebase [u8],
    /// The key `parse` reads and `Json.encode` writes: the name, or the one `[Key("…")]` gives.
    pub key: &'codebase [u8],
    /// Whether `[Key(omitNull: true)]` leaves the key out of the encoding when the value is null.
    pub omits_null: bool,
    pub r#type: &'codebase TUnion,
    /// Whether a missing key leaves the field to its default value or its initial value.
    pub has_default: bool,
    /// Whether the main constructor takes the field, rather than a write after it runs.
    pub is_parameter: bool,
    /// The class that declares the field's property, whose scope reads and writes it, as a `Field` names it: the class
    /// that declares the main constructor for a parameter.
    pub declaring: Word,
    /// The span of the field's name, where the codex has one.
    pub span: Option<Span>,
}

/// The key the class-like a file declares as `name` has in the codebase's maps, spec section 24.
///
/// It is its exact name when a `.sharp` file declares it, `sharp`, as the engine's class table keys it, and its
/// lowercase name otherwise, as PHP folds a class name's case.
/// [`CodebaseMetadata::class_key`](super::CodebaseMetadata::class_key) gives the key a name that refers to a class-like
/// names.
#[inline]
#[must_use]
pub fn class_like_key(name: &[u8], sharp: bool) -> Word {
    if sharp { mago_word::word(name) } else { mago_word::ascii_lowercase_word(name) }
}

impl Headed for ClassLikeMetadata {
    fn head(&self) -> Head {
        Head { flags: self.flags, file_id: Some(self.span.file_id) }
    }
}

impl ClassLikeMetadata {
    /// Whether each PHP# call of `method`, a method of this class-like, checks the result against the type the method
    /// declares, spec section 22: an instance method of a PHP# interface, which a plain PHP method that declares no
    /// return type implements. The bridge marks the return type of each such method, the engine links an untyped plain
    /// PHP method under it, and the analysis refuses none. A static member runs from the interface's own trait.
    #[must_use]
    pub fn checks_results_at_call(&self, method: &FunctionLikeMetadata) -> bool {
        self.flags.is_sharp()
            && self.kind.is_interface()
            && !method.method_metadata.as_ref().is_some_and(|method| method.is_static)
    }

    /// The properties `==` compares on a PHP# struct, spec section 10: each one with storage that is not static, in the
    /// order the struct declares them.
    #[must_use]
    pub fn struct_properties(&self) -> Vec<&PropertyMetadata> {
        let mut properties: Vec<&PropertyMetadata> = self
            .properties
            .values()
            .filter(|property| !property.flags.is_static() && !property.flags.is_virtual_property())
            .collect();
        // A field has its name's span but no span of its own.
        properties.sort_by_key(|property| property.name_span.map(|span| span.start.offset));

        properties
    }

    /// Returns whether this class-like's inherited metadata is incomplete.
    ///
    /// Synthetic enum contracts are materialized by the scanner and do not make
    /// an enum incomplete when their own metadata is unavailable.
    #[inline]
    #[must_use]
    pub fn has_incomplete_hierarchy(&self) -> bool {
        self.incomplete_hierarchy_dependencies().next().is_some()
    }

    /// Returns the unresolved dependencies that make this class-like's
    /// inherited metadata incomplete.
    ///
    /// Synthetic enum contracts are materialized by the scanner and are not
    /// exposed as unresolved hierarchy dependencies.
    #[inline]
    pub fn incomplete_hierarchy_dependencies(&self) -> impl Iterator<Item = Word> + '_ {
        let is_enum = self.kind.is_enum();
        self.invalid_dependencies.iter().copied().filter(move |dependency| {
            !is_enum
                || !matches!(
                    dependency.as_bytes(),
                    b"unitenum"
                        | b"backedenum"
                        | b"__internal_do_not_use__intbackedenum"
                        | b"__internal_do_not_use__stringbackedenum"
                )
        })
    }

    #[must_use]
    pub fn new(
        name: Word,
        original_name: Word,
        span: Span,
        name_span: Option<Span>,
        flags: MetadataFlags,
    ) -> ClassLikeMetadata {
        ClassLikeMetadata {
            constants: WordMap::default(),
            trait_constant_ids: WordMap::default(),
            enum_cases: WordMap::default(),
            flags,
            kind: SymbolKind::Class,
            direct_parent_interfaces: WordSet::default(),
            all_parent_classes: WordSet::default(),
            appearing_method_ids: WordMap::default(),
            attributes: Vec::new(),
            all_parent_interfaces: WordSet::default(),
            declaring_method_ids: WordMap::default(),
            appearing_property_ids: WordMap::default(),
            declaring_property_ids: WordMap::default(),
            direct_parent_class: None,
            require_extends: WordSet::default(),
            require_implements: WordSet::default(),
            uninheritable_method_names: WordSet::default(),
            enum_type: None,
            struct_backing_type: None,
            inheritable_property_ids: WordMap::default(),
            initialized_properties: WordSet::default(),
            invalid_dependencies: WordSet::default(),
            span,
            name_span,
            exact_names: flags.is_sharp(),
            is_synchronized: false,
            class_keyword_span: None,
            methods: WordSet::default(),
            pseudo_methods: WordSet::default(),
            static_pseudo_methods: WordSet::default(),
            overridden_method_ids: WordMap::default(),
            overridden_property_ids: WordMap::default(),
            laws: WordMap::default(),
            properties: WordMap::default(),
            magic_properties: WordMap::default(),
            magic_property_ids: WordMap::default(),
            template_variance: Vec::new(),
            template_type_extends_count: WordMap::default(),
            template_extended_parameters: WordMap::default(),
            template_extended_parameter_paths: WordMap::default(),
            template_extended_offsets: WordMap::default(),
            template_type_implements_count: WordMap::default(),
            template_type_uses_count: WordMap::default(),
            type_parameter_named_constructors: Vec::new(),
            type_parameter_static_calls: Vec::new(),
            template_types: TemplateTypes::default(),
            used_traits: WordSet::default(),
            trait_alias_map: WordMap::default(),
            trait_visibility_map: WordMap::default(),
            trait_final_map: WordSet::default(),
            trait_exclusions: Vec::new(),
            name,
            original_name,
            aliases: Vec::new(),
            child_class_likes: None,
            template_readonly: WordSet::default(),
            has_sealed_methods: None,
            has_sealed_properties: None,
            permitted_inheritors: None,
            issues: vec![],
            attribute_flags: None,
            type_aliases: WordMap::default(),
            imported_type_aliases: WordMap::default(),
            mixins: Vec::default(),
            version_constraint: VersionConstraint::unconstrained(),
            machine: None,
        }
    }

    /// Returns `true` when this class-like is available in the given PHP
    /// version.
    #[inline]
    #[must_use]
    pub fn is_available_in_version(&self, version: PHPVersion) -> bool {
        self.version_constraint.allows_version(version)
    }

    /// Returns `true` when this class-like is available across the entire
    /// supplied [`PHPVersionRange`].
    #[inline]
    #[must_use]
    pub fn is_available_in_version_range(&self, range: PHPVersionRange) -> bool {
        self.version_constraint.allows_version_range(range)
    }

    /// Returns a reference to the map of trait method aliases.
    #[inline]
    #[must_use]
    pub fn get_trait_alias_map(&self) -> &WordMap<(Option<Word>, Word)> {
        &self.trait_alias_map
    }

    /// Returns a vector of the generic type parameter names.
    #[inline]
    #[must_use]
    pub fn get_template_type_names(&self) -> Vec<Word> {
        self.template_types.keys().copied().collect()
    }

    /// Returns type parameters for a specific generic parameter name.
    #[inline]
    #[must_use]
    pub fn get_template_type(&self, name: Word) -> Option<&GenericTemplate> {
        self.template_types.get(&name)
    }

    #[must_use]
    pub fn get_template_name_for_index(&self, index: usize) -> Option<Word> {
        self.template_types.get_index(index).map(|(name, _)| *name)
    }

    #[must_use]
    pub fn get_template_index_for_name(&self, name: Word) -> Option<usize> {
        self.template_types.get_index_of(&name)
    }

    /// Checks if a specific parent is either a parent class or interface.
    #[inline]
    #[must_use]
    pub fn has_parent(&self, parent: Word) -> bool {
        self.all_parent_classes.contains(&parent) || self.all_parent_interfaces.contains(&parent)
    }

    /// Checks if a specific method appears in this class-like.
    #[inline]
    #[must_use]
    pub fn has_appearing_method(&self, method: Word) -> bool {
        self.appearing_method_ids.contains_key(&method)
    }

    /// Returns a vector of property names.
    #[inline]
    #[must_use]
    pub fn get_property_names(&self) -> WordSet {
        self.properties.keys().copied().collect()
    }

    /// Checks if a specific property appears in this class-like.
    #[inline]
    #[must_use]
    pub fn has_appearing_property(&self, name: Word) -> bool {
        self.appearing_property_ids.contains_key(&name)
    }

    /// Takes ownership of the issues found for this class-like structure.
    #[inline]
    pub fn take_issues(&mut self) -> Vec<Issue> {
        std::mem::take(&mut self.issues)
    }

    /// Adds a single direct parent interface.
    #[inline]
    pub fn add_direct_parent_interface(&mut self, interface: Word) {
        self.direct_parent_interfaces.insert(interface);
        self.all_parent_interfaces.insert(interface);
    }

    /// Adds a single used trait. Returns `true` if the trait was not already present.
    #[inline]
    pub fn add_used_trait(&mut self, trait_name: Word) -> bool {
        self.used_traits.insert(trait_name)
    }

    /// Adds multiple used traits.
    #[inline]
    pub fn add_used_traits(&mut self, traits: impl IntoIterator<Item = Word>) {
        self.used_traits.extend(traits);
    }

    /// Adds or updates a single trait alias, of the method of the trait `trait_name` names, or of any used trait when it
    /// names none. Returns the previous method if one existed for the alias.
    #[inline]
    pub fn add_trait_alias(
        &mut self,
        alias: Word,
        trait_name: Option<Word>,
        method: Word,
    ) -> Option<(Option<Word>, Word)> {
        self.trait_alias_map.insert(alias, (trait_name, method))
    }

    /// Adds or updates a single trait visibility override, of the method of the trait `trait_name` names, or of any
    /// used trait when it names none. Returns the previous override if one existed.
    #[inline]
    pub fn add_trait_visibility(
        &mut self,
        name: Word,
        trait_name: Option<Word>,
        visibility: Visibility,
    ) -> Option<(Option<Word>, Visibility)> {
        self.trait_visibility_map.insert(name, (trait_name, visibility))
    }

    /// Leaves the method `method` of the trait `trait_name` out of the class-like, as `insteadof` does.
    #[inline]
    pub fn add_trait_exclusion(&mut self, trait_name: Word, method: Word) {
        self.trait_exclusions.push((trait_name, method));
    }

    /// The visibility a `use` adaptation gives the method `name` the class-like takes from the trait `declaring`, the
    /// key of the class-like that declares it, as PHP gives it: none when the class-like declares the method itself, and
    /// none from an adaptation that names another trait, as one of a method an `insteadof` leaves out. The scanner keeps
    /// each adaptation's names as written, so this keys them by the class-like's rule, which it knows only once its
    /// hierarchy is populated, spec section 24.
    #[must_use]
    pub fn trait_visibility(&self, codebase: &CodebaseMetadata, name: Word, declaring: Word) -> Option<Visibility> {
        if declaring == self.name {
            return None;
        }

        let key = self.method_key(name);
        self.trait_visibility_map.iter().find_map(|(written, (trait_name, visibility))| {
            (self.method_key(*written) == key
                && trait_name.is_none_or(|trait_name| codebase.class_key(trait_name) == declaring))
            .then_some(*visibility)
        })
    }

    /// Adds a single template type definition.
    #[inline]
    pub fn add_template_type(&mut self, name: Word, constraint: GenericTemplate) {
        self.template_types.insert(name, constraint);
    }

    /// Set the variance for the template parameters
    #[inline]
    pub fn set_template_variance(&mut self, template_variance: Vec<Variance>) {
        self.template_variance = template_variance;
    }

    /// Adds or replaces the offset types for a specific template parameter name.
    #[inline]
    pub fn add_template_extended_offset(&mut self, name: Word, types: Vec<TUnion>) -> Option<Vec<TUnion>> {
        self.template_extended_offsets.insert(name, types)
    }

    /// Adds or replaces the resolved parameters for a specific parent FQCN.
    #[inline]
    pub fn extend_template_extended_parameters(
        &mut self,
        template_extended_parameters: WordMap<IndexMap<Word, TUnion, FixedState>>,
    ) {
        self.template_extended_parameters.extend(template_extended_parameters);
    }

    /// Adds or replaces a single resolved parameter for the parent FQCN.
    #[inline]
    pub fn add_template_extended_parameter(
        &mut self,
        parent_fqcn: Word,
        parameter_name: Word,
        parameter_type: TUnion,
    ) -> Option<TUnion> {
        self.template_extended_parameters.entry(parent_fqcn).or_default().insert(parameter_name, parameter_type)
    }

    /// Records one complete parameterization of `ancestor` (a single inheritance
    /// path), de-duplicating against parameterizations already recorded.
    #[inline]
    pub fn record_template_extended_path(&mut self, ancestor: Word, parameters: IndexMap<Word, TUnion, FixedState>) {
        if parameters.is_empty() {
            return;
        }

        let paths = self.template_extended_parameter_paths.entry(ancestor).or_default();
        if !paths.contains(&parameters) {
            paths.push(parameters);
        }
    }

    /// Keys each class-like the scanner recorded as written, its parent class, interfaces, traits and the class-likes
    /// its docblock names, by [`Symbols::class_key`], once every file is scanned, spec section 24: a file names a PHP#
    /// class-like exactly and a plain PHP one in any case, and only the whole codebase tells which one a name is.
    pub fn key_header_names(&mut self, symbols: &Symbols) {
        let key = |name: Word| symbols.class_key(name);
        let key_set = |set: &mut WordSet| {
            if set.iter().any(|name| key(*name) != *name) {
                *set = set.iter().map(|name| key(*name)).collect();
            }
        };
        fn key_map<V>(map: &mut WordMap<V>, key: impl Fn(Word) -> Word) {
            if map.keys().any(|name| key(*name) != *name) {
                *map = std::mem::take(map).into_iter().map(|(name, value)| (key(name), value)).collect();
            }
        }

        self.direct_parent_class = self.direct_parent_class.map(key);
        for set in [
            &mut self.direct_parent_interfaces,
            &mut self.all_parent_interfaces,
            &mut self.require_extends,
            &mut self.require_implements,
            &mut self.all_parent_classes,
            &mut self.used_traits,
        ] {
            key_set(set);
        }
        if let Some(inheritors) = self.permitted_inheritors.as_mut() {
            key_set(inheritors);
        }
        key_map(&mut self.template_extended_offsets, key);
        key_map(&mut self.template_type_extends_count, key);
        key_map(&mut self.template_type_implements_count, key);
        key_map(&mut self.template_type_uses_count, key);
        for (source, _, _) in self.imported_type_aliases.values_mut() {
            *source = key(*source);
        }
    }

    /// The key the class-like's method maps hold the method `name` under: `name` as written when it has
    /// `exact_names`, and its lowercase otherwise, as PHP folds a method name's case.
    #[inline]
    #[must_use]
    pub fn method_key(&self, name: Word) -> Word {
        if self.exact_names { name } else { name.to_ascii_lowercase() }
    }

    /// The class-likes it is an instance of besides itself, by key: its parent classes, its interfaces, its traits, and
    /// what it requires its users to extend and implement.
    #[inline]
    #[must_use]
    pub fn instance_of(&self) -> [&WordSet; 5] {
        [
            &self.all_parent_classes,
            &self.all_parent_interfaces,
            &self.used_traits,
            &self.require_extends,
            &self.require_implements,
        ]
    }

    /// Whether an attribute of the class-like the full name `name` names marks the class-like, by `codebase`'s key,
    /// spec section 24: a PHP# attribute only as written, and a plain PHP one in any case.
    #[inline]
    #[must_use]
    pub fn has_attribute(&self, codebase: &CodebaseMetadata, name: Word) -> bool {
        let name = codebase.class_key(name);

        self.attributes.iter().any(|attribute| codebase.class_key(attribute.name) == name)
    }

    /// The key `[Tag("…")]` names on the class-like, a family, spec section 10, whose value names the variant its
    /// `parse` builds, read against `codebase` as [`CodebaseMetadata::attribute_text`] reads it. None without a `Tag`,
    /// and for a `Tag` whose key gives no string.
    #[must_use]
    pub fn tag_key<'codebase>(&'codebase self, codebase: &'codebase CodebaseMetadata) -> Option<&'codebase [u8]> {
        codebase.attribute_text(self.attribute(b"Sharp\\Tag")?, 0, b"key")
    }

    /// Whether the class-like carries `[Tag]`, which a scan reads before any constant its key names is known.
    #[must_use]
    pub fn is_tagged(&self) -> bool {
        self.attribute(b"Sharp\\Tag").is_some()
    }

    /// Whether the class-like is a variant a family's `parse` can build, spec section 10: a class, a struct or an enum
    /// case, and not abstract.
    #[must_use]
    pub fn is_variant_kind(&self) -> bool {
        self.kind.is_class() && !self.flags.is_abstract()
    }

    /// The class-like's attribute `attribute`. `Sharp\Tag` and `Sharp\Key` are PHP# class-likes, named exactly, spec
    /// section 24.
    pub(crate) fn attribute(&self, attribute: &[u8]) -> Option<&AttributeMetadata> {
        self.attributes.iter().find(|found| found.name.as_bytes() == attribute)
    }

    /// Adds or updates the declaring method identifier for a method name.
    #[inline]
    pub fn add_declaring_method_id(
        &mut self,
        method: Word,
        declaring_method_id: MethodIdentifier,
    ) -> Option<MethodIdentifier> {
        self.add_appearing_method_id(method, declaring_method_id);
        self.declaring_method_ids.insert(method, declaring_method_id)
    }

    /// Adds or updates the appearing method identifier for a method name.
    #[inline]
    pub fn add_appearing_method_id(
        &mut self,
        method: Word,
        appearing_method_id: MethodIdentifier,
    ) -> Option<MethodIdentifier> {
        self.appearing_method_ids.insert(method, appearing_method_id)
    }

    /// Adds `parent_method_id` to the parents' methods the method `method` overrides, in place of the one of the same
    /// class. Returns the one it replaced.
    #[inline]
    pub fn add_overridden_method_parent(
        &mut self,
        method: Word,
        parent_method_id: MethodIdentifier,
    ) -> Option<MethodIdentifier> {
        let parents = self.overridden_method_ids.entry(method).or_default();
        let class = parent_method_id.get_class_name();
        match parents.iter_mut().find(|parent| parent.get_class_name() == class) {
            Some(parent) => Some(std::mem::replace(parent, parent_method_id)),
            None => {
                parents.push(parent_method_id);

                None
            }
        }
    }

    /// Adds or updates a property's metadata. Returns the previous metadata if the property existed.
    #[inline]
    pub fn add_property(&mut self, name: Word, property_metadata: PropertyMetadata) -> Option<PropertyMetadata> {
        let class_name = self.name;

        self.add_declaring_property_id(name, class_name);
        if property_metadata.flags.has_default() {
            self.initialized_properties.insert(name);
        }

        if !property_metadata.is_final() {
            self.inheritable_property_ids.insert(name, class_name);
        }

        self.properties.insert(name, property_metadata)
    }

    /// Adds or updates a property's metadata using just the property metadata. Returns the previous metadata if the property existed.
    #[inline]
    pub fn add_property_metadata(&mut self, property_metadata: PropertyMetadata) -> Option<PropertyMetadata> {
        let name = property_metadata.get_name().0;

        self.add_property(name, property_metadata)
    }

    /// Adds or updates the declaring class FQCN for a property name.
    #[inline]
    pub fn add_declaring_property_id(&mut self, prop: Word, declaring_fqcn: Word) -> Option<Word> {
        self.appearing_property_ids.insert(prop, declaring_fqcn);
        self.declaring_property_ids.insert(prop, declaring_fqcn)
    }

    #[must_use]
    pub fn get_missing_required_interface<'meta>(&self, other: &'meta ClassLikeMetadata) -> Option<&'meta Word> {
        for required_interface in &other.require_implements {
            if self.all_parent_interfaces.contains(required_interface) {
                continue;
            }

            if (self.flags.is_abstract() || self.kind.is_trait())
                && self.require_implements.contains(required_interface)
            {
                continue; // Abstract classes and traits can require interfaces they implement
            }

            return Some(required_interface);
        }

        None
    }

    #[must_use]
    pub fn get_missing_required_extends<'meta>(&self, other: &'meta ClassLikeMetadata) -> Option<&'meta Word> {
        for required_extend in &other.require_extends {
            if self.name == *required_extend {
                continue;
            }

            if self.all_parent_classes.contains(required_extend) {
                continue;
            }

            if self.kind.is_interface() && self.all_parent_interfaces.contains(required_extend) {
                continue;
            }

            if (self.flags.is_abstract() || self.kind.is_trait()) && self.require_extends.contains(required_extend) {
                continue; // Abstract classes and traits can require classes they extend
            }

            return Some(required_extend);
        }

        None
    }

    #[must_use]
    pub fn is_permitted_to_inherit(&self, other: &ClassLikeMetadata) -> bool {
        if self.kind.is_trait() || self.flags.is_abstract() {
            return true; // Traits and abstract classes can always inherit
        }

        let Some(permitted_inheritors) = &other.permitted_inheritors else {
            return true; // No restrictions, inheriting is allowed
        };

        if permitted_inheritors.contains(&self.name) {
            return true; // This class-like is explicitly permitted to inherit
        }

        self.all_parent_interfaces.iter().any(|parent_interface| permitted_inheritors.contains(parent_interface))
            || self.all_parent_classes.iter().any(|parent_class| permitted_inheritors.contains(parent_class))
            || self.used_traits.iter().any(|used_trait| permitted_inheritors.contains(used_trait))
    }

    #[inline]
    pub fn mark_as_populated(&mut self) {
        self.flags |= MetadataFlags::POPULATED;
        self.shrink_to_fit();
    }

    /// Applies a patch to this class in place, refining member type information while leaving
    /// structure (hierarchy, override chains, initialization state, enum cases) untouched.
    ///
    /// At most one patch targets a given symbol, so there is no accumulation to worry about.
    /// Diagnostics about the patch are appended to `patch.issues`, where scan-time diagnostics
    /// also live, so they flow out through `take_issues`. The full set of rules a patch must
    /// obey is documented in the `[source]` patching guide.
    pub fn apply_patch(&mut self, patch: &mut ClassLikeMetadata, inherited_methods: &WordSet) {
        // Patches redeclare the same class by name, so their member identifiers
        // already carry the correct class name and merge cleanly.
        debug_assert_eq!(self.name, patch.name, "patch class name must match the patched class");

        // A kind or hierarchy mismatch means the patch targets a different symbol; reject
        // it wholesale rather than refining members against the wrong class.
        if self.report_kind_mismatch(patch) || self.report_hierarchy_mismatch(patch) {
            return;
        }

        self.report_readonly_mismatch(patch);
        self.report_trait_usage(patch);

        self.patch_templates(patch);
        self.patch_methods(patch, inherited_methods);
        self.patch_properties(patch);
        self.patch_constants(patch);
        self.report_enum_cases(patch);

        // Type aliases
        self.type_aliases.extend(patch.type_aliases.iter().map(|(k, v)| (*k, v.clone())));
    }

    /// Reports a `kind` mismatch between the patch and the original symbol.
    ///
    /// Returns `true` when the kinds differ, in which case the patch must be rejected
    /// wholesale because it targets a different kind of symbol.
    fn report_kind_mismatch(&self, patch: &mut ClassLikeMetadata) -> bool {
        if self.kind == patch.kind {
            return false;
        }

        patch.issues.push(
            Issue::error(format!(
                "Patch declares `{}` as a {} but the original symbol is a {}; patch members are ignored.",
                patch.original_name,
                patch.kind.as_str(),
                self.kind.as_str(),
            ))
            .with_code(ScanningIssueKind::PatchKindMismatch)
            .with_annotation(Annotation::primary(patch.span))
            .with_help(format!(
                "Declare `{}` as a {} in the patch so it matches the original symbol, \
                 or remove the patch if it targets the wrong symbol.",
                patch.original_name,
                self.kind.as_str(),
            )),
        );

        true
    }

    /// Reports a hierarchy mismatch between the patch and the original symbol.
    ///
    /// Hierarchy declarations must match the original exactly if declared; a mismatch means
    /// the patch is describing a different class. Returns `true` when they differ, in which
    /// case the patch must be rejected wholesale.
    fn report_hierarchy_mismatch(&self, patch: &mut ClassLikeMetadata) -> bool {
        // A patch runs before the populator keys the names a header gives, and a patch and the class it patches are
        // plain PHP, whose names match in any case.
        let same = |left: &Word, right: &Word| left.as_bytes().eq_ignore_ascii_case(right.as_bytes());
        let differ = |patched: &WordSet, original: &WordSet| {
            !patched.is_empty()
                && (patched.len() != original.len()
                    || patched.iter().any(|name| !original.iter().any(|other| same(name, other))))
        };
        let hierarchy_mismatch = patch
            .direct_parent_class
            .is_some_and(|parent| !self.direct_parent_class.is_some_and(|original| same(&parent, &original)))
            || differ(&patch.direct_parent_interfaces, &self.direct_parent_interfaces)
            || differ(&patch.require_extends, &self.require_extends)
            || differ(&patch.require_implements, &self.require_implements);

        if !hierarchy_mismatch {
            return false;
        }

        patch.issues.push(
            Issue::error(format!(
                "Patch for `{}` declares hierarchy that does not match the original; patch members are ignored.",
                patch.original_name,
            ))
            .with_code(ScanningIssueKind::PatchHierarchyMismatch)
            .with_annotation(Annotation::primary(patch.span))
            .with_help(
                "Patches do not need to restate hierarchy. Drop the parent class, interface, \
                 `@require-extends`, or `@require-implements` declarations from the patch, or \
                 correct them to match the original exactly.",
            ),
        );

        true
    }

    /// Reports a `readonly class` modifier mismatch.
    ///
    /// `readonly class` is a structural modifier — a patch cannot add or remove it. This is a
    /// warning only and does not abort the patch.
    fn report_readonly_mismatch(&self, patch: &mut ClassLikeMetadata) {
        if patch.flags.contains(MetadataFlags::READONLY) == self.flags.contains(MetadataFlags::READONLY) {
            return;
        }

        patch.issues.push(
            Issue::warning(format!(
                "Patch declares `{}` as a {} class but the original is {}; readonly modifier is ignored.",
                patch.original_name,
                if patch.flags.contains(MetadataFlags::READONLY) { "readonly" } else { "non-readonly" },
                if self.flags.contains(MetadataFlags::READONLY) { "readonly" } else { "non-readonly" },
            ))
            .with_code(ScanningIssueKind::PatchReadonlyMismatch)
            .with_annotation(Annotation::primary(patch.span))
            .with_help(
                "The `readonly` class modifier is structural and cannot be changed by a patch. \
                 Match the original by adding or removing `readonly` on the patched class declaration.",
            ),
        );
    }

    /// Reports `use` trait declarations on the patch, which are never valid.
    ///
    /// Patches refine member type information only; trait usage declarations are ignored.
    fn report_trait_usage(&self, patch: &mut ClassLikeMetadata) {
        if patch.used_traits.is_empty() {
            return;
        }

        patch.issues.push(
            Issue::warning(format!(
                "Patch for `{}` declares `use` traits; patches refine member type information only and trait usage declarations are ignored.",
                patch.original_name,
            ))
            .with_code(ScanningIssueKind::PatchDeclaresTrait)
            .with_annotation(Annotation::primary(patch.span))
            .with_help(
                "Remove the `use` trait statement from the patch. To refine the type information \
                 of members the trait contributes, patch those members on the class directly.",
            ),
        );
    }

    /// Merges `@template` declarations from the patch: existing names are overridden, new
    /// names appended.
    ///
    /// `template_variance` is keyed by position in the `template_types` IndexMap and must be
    /// rebuilt after the merge; `template_readonly` is name-keyed and can be extended directly.
    fn patch_templates(&mut self, patch: &ClassLikeMetadata) {
        if patch.template_types.is_empty() {
            return;
        }

        // Collect name → variance for the current (original) state.
        let mut name_to_variance: WordMap<Variance> = self
            .template_types
            .keys()
            .enumerate()
            .map(|(i, name)| (*name, self.template_variance.get(i).copied().unwrap_or(Variance::Invariant)))
            .collect();

        // Patch overrides existing entries and contributes new ones.
        name_to_variance.extend(
            patch
                .template_types
                .keys()
                .enumerate()
                .map(|(i, name)| (*name, patch.template_variance.get(i).copied().unwrap_or(Variance::Invariant))),
        );

        // Extend the IndexMap: existing names get updated definitions, new ones are appended.
        self.template_types.extend(patch.template_types.iter().map(|(k, v)| (*k, v.clone())));

        // Rebuild position-indexed variance vec to match the merged IndexMap order.
        // template_readonly is name-keyed so it doesn't need rebuilding — just extend it.
        self.template_variance = self
            .template_types
            .keys()
            .map(|name| name_to_variance.get(name).copied().unwrap_or(Variance::Invariant))
            .collect();
        self.template_readonly.extend(patch.template_readonly.iter().copied());
    }

    /// Applies method declarations from the patch.
    ///
    /// A real method already declared on the original needs no change here — its type info
    /// flows through `FunctionLikeMetadata::apply_patch` on the function-like. A method
    /// inherited from an ancestor is added to the structural maps so the populator treats this
    /// class as the declaring site, and `apply_patches_pass` then materializes the
    /// function-like. A method that exists nowhere in the chain is rejected as a new member.
    /// Pseudo-methods (`@method`) are class-level and always update the structural maps.
    fn patch_methods(&mut self, patch: &mut ClassLikeMetadata, inherited_methods: &WordSet) {
        for method_name in &patch.methods {
            if patch.pseudo_methods.contains(method_name) || patch.static_pseudo_methods.contains(method_name) {
                continue;
            }
            if inherited_methods.contains(method_name) {
                // The patch introduces an override for an inherited method. Mirror what the
                // scanner records for a directly-declared method so the populator preserves
                // this class as the declaring/appearing site (rather than re-inheriting the
                // ancestor's ids) and the refined function-like at `(self, method)` wins.
                // `apply_patches_pass` materializes that function-like from the ancestor.
                if self.methods.insert(*method_name) {
                    if let Some(id) = patch.declaring_method_ids.get(method_name) {
                        self.declaring_method_ids.insert(*method_name, *id);
                    }
                    if let Some(id) = patch.appearing_method_ids.get(method_name) {
                        self.appearing_method_ids.insert(*method_name, *id);
                    }
                    self.take_inheritability(patch, *method_name);
                }
            } else if !self.methods.contains(method_name) {
                patch.issues.push(
                    Issue::error(format!(
                        "Patch for `{}` declares method `{}` which does not exist in the original \
                         or any of its ancestors; patches cannot introduce new methods.",
                        patch.original_name, method_name,
                    ))
                    .with_code(ScanningIssueKind::PatchIntroducesNewMethod)
                    .with_annotation(Annotation::primary(patch.span))
                    .with_help(format!(
                        "Remove `{method_name}` from the patch, or correct its name to match a method \
                         that already exists on `{}` or one of its ancestors. To annotate a magic \
                         method handled by `__call`/`__callStatic`, declare it with `@method` instead. \
                         Patches can only refine the types of existing methods.",
                        patch.original_name,
                    )),
                );
            }
        }

        for name in patch.pseudo_methods.iter().chain(patch.static_pseudo_methods.iter()) {
            if let Some(id) = patch.declaring_method_ids.get(name) {
                self.declaring_method_ids.insert(*name, *id);
            }
            if let Some(id) = patch.appearing_method_ids.get(name) {
                self.appearing_method_ids.insert(*name, *id);
            }
            self.take_inheritability(patch, *name);
        }

        self.pseudo_methods.extend(patch.pseudo_methods.iter().copied());
        self.static_pseudo_methods.extend(patch.static_pseudo_methods.iter().copied());
    }

    /// Makes the method `name` the patch declares as inheritable here as it is in the patch.
    fn take_inheritability(&mut self, patch: &ClassLikeMetadata, name: Word) {
        if !patch.declaring_method_ids.contains_key(&name) {
            return;
        }
        if patch.uninheritable_method_names.contains(&name) {
            self.uninheritable_method_names.insert(name);
        } else {
            self.uninheritable_method_names.remove(&name);
        }
    }

    /// Refines type annotations on existing properties. New properties are rejected unless
    /// they are magic properties (`@property`/`@property-read`/`@property-write`), which carry
    /// no runtime existence claim. Structural attributes must match the original.
    fn patch_properties(&mut self, patch: &mut ClassLikeMetadata) {
        let patch_span = patch.span;
        let patch_name = patch.original_name;
        for (name, prop_metadata) in &patch.properties {
            if let Some(slot) = self.properties.get_mut(name) {
                // Patches can only refine type annotations. Structural attributes
                // (visibility, modifiers, hooks) must match the original exactly;
                // if they differ the patch is wrong and we should say so rather than
                // silently discarding the mismatch.
                let visibility_mismatch = prop_metadata.read_visibility != slot.read_visibility
                    || prop_metadata.write_visibility != slot.write_visibility;
                // READONLY, STATIC, ABSTRACT: any mismatch is structural.
                // FINAL: only an error when removed (vendor has it, patch doesn't);
                //        adding final via a patch is allowed.
                let structural_flag_mismatch =
                    [MetadataFlags::READONLY, MetadataFlags::STATIC, MetadataFlags::ABSTRACT]
                        .iter()
                        .any(|&f| prop_metadata.flags.contains(f) != slot.flags.contains(f))
                        || (slot.flags.contains(MetadataFlags::FINAL)
                            && !prop_metadata.flags.contains(MetadataFlags::FINAL));
                let has_hooks = !prop_metadata.hooks.is_empty();

                if visibility_mismatch || structural_flag_mismatch || has_hooks {
                    patch.issues.push(
                        Issue::error(format!(
                            "Patch for `{}::{}` declares structural attributes (visibility, modifiers, \
                             or hooks) that differ from the original; only type annotations are applied.",
                            patch_name, name,
                        ))
                        .with_code(ScanningIssueKind::PatchPropertyStructuralMismatch)
                        .with_annotation(Annotation::primary(prop_metadata.span.unwrap_or(patch_span)))
                        .with_help(format!(
                            "Declare `{patch_name}::{name}` with the same visibility and modifiers as \
                             the original and drop any property hooks; a patch may only refine the \
                             property's type.",
                        )),
                    );
                }

                slot.type_declaration_metadata.clone_from(&prop_metadata.type_declaration_metadata);
                slot.type_metadata.clone_from(&prop_metadata.type_metadata);
                slot.write_type_metadata.clone_from(&prop_metadata.write_type_metadata);
            } else {
                patch.issues.push(
                    Issue::error(format!(
                        "Patch declares property `{}::{}` which does not exist in the original; \
                         patches cannot introduce new properties.",
                        patch_name, name,
                    ))
                    .with_code(ScanningIssueKind::PatchIntroducesNewProperty)
                    .with_annotation(Annotation::primary(patch_span))
                    .with_help(format!(
                        "Remove `{patch_name}::{name}` from the patch, or correct its name to match an \
                         existing property. To annotate a magic property handled by `__get`/`__set`, \
                         declare it with `@property`, `@property-read`, or `@property-write` instead.",
                    )),
                );
            }
        }

        // Magic `@property*` annotations carry no runtime existence claim: a patch may both
        // refine an existing annotation and introduce a new one.
        for (name, prop_metadata) in &patch.magic_properties {
            self.magic_properties.insert(*name, prop_metadata.clone());
            self.magic_property_ids.insert(*name, self.name);
        }
    }

    /// Refines type annotations on existing constants; new constants are rejected and
    /// structural attributes must match the original.
    fn patch_constants(&mut self, patch: &mut ClassLikeMetadata) {
        let patch_span = patch.span;
        let patch_name = patch.original_name;
        for (name, const_metadata) in &patch.constants {
            if let Some(slot) = self.constants.get_mut(name) {
                let visibility_mismatch = const_metadata.visibility != slot.visibility;
                // ABSTRACT: any mismatch is structural.
                // FINAL: only an error when removed (vendor has it, patch doesn't);
                //        adding final via a patch is allowed.
                let structural_flag_mismatch = const_metadata.flags.contains(MetadataFlags::ABSTRACT)
                    != slot.flags.contains(MetadataFlags::ABSTRACT)
                    || (slot.flags.contains(MetadataFlags::FINAL)
                        && !const_metadata.flags.contains(MetadataFlags::FINAL));

                if visibility_mismatch || structural_flag_mismatch {
                    patch.issues.push(
                        Issue::error(format!(
                            "Patch for `{}::{}` declares structural attributes (visibility or modifiers) \
                             that differ from the original; only type annotations are applied.",
                            patch_name, name,
                        ))
                        .with_code(ScanningIssueKind::PatchConstantStructuralMismatch)
                        .with_annotation(Annotation::primary(const_metadata.span))
                        .with_help(format!(
                            "Declare `{patch_name}::{name}` with the same visibility and modifiers as \
                             the original; a patch may only refine the constant's type.",
                        )),
                    );
                }

                slot.type_declaration.clone_from(&const_metadata.type_declaration);
                slot.type_metadata.clone_from(&const_metadata.type_metadata);
            } else {
                patch.issues.push(
                    Issue::error(format!(
                        "Patch declares constant `{}::{}` which does not exist in the original; \
                         patches cannot introduce new constants.",
                        patch_name, name,
                    ))
                    .with_code(ScanningIssueKind::PatchIntroducesNewConstant)
                    .with_annotation(Annotation::primary(patch_span))
                    .with_help(format!(
                        "Remove `{patch_name}::{name}` from the patch, or correct its name to match a \
                         constant that already exists on the original. Patches can only refine the \
                         types of existing constants.",
                    )),
                );
            }
        }
    }

    /// Reports enum case declarations on the patch, which are never valid.
    ///
    /// Enum cases are structural (they define the valid runtime values of an enum)
    /// and cannot be modified by a patch.
    fn report_enum_cases(&self, patch: &mut ClassLikeMetadata) {
        if patch.enum_cases.is_empty() {
            return;
        }

        patch.issues.push(
            Issue::error(format!(
                "Patch for `{}` declares enum case(s); enum cases are structural and cannot be \
                 refined — patch enum cases are ignored.",
                patch.original_name,
            ))
            .with_code(ScanningIssueKind::PatchEnumCasesIgnored)
            .with_annotation(Annotation::primary(patch.span))
            .with_help(
                "Remove the enum case declarations from the patch. Enum cases define the runtime \
                 values of the enum and must stay in the original definition; a patch can only \
                 refine the types of existing members.",
            ),
        );
    }

    #[inline]
    pub fn shrink_to_fit(&mut self) {
        self.aliases.shrink_to_fit();
        self.properties.shrink_to_fit();
        self.magic_properties.shrink_to_fit();
        self.magic_property_ids.shrink_to_fit();
        self.initialized_properties.shrink_to_fit();
        self.appearing_property_ids.shrink_to_fit();
        self.declaring_property_ids.shrink_to_fit();
        self.inheritable_property_ids.shrink_to_fit();
        self.overridden_property_ids.shrink_to_fit();
        self.appearing_method_ids.shrink_to_fit();
        self.declaring_method_ids.shrink_to_fit();
        self.uninheritable_method_names.shrink_to_fit();
        self.overridden_method_ids.shrink_to_fit();
        self.laws.shrink_to_fit();
        self.attributes.shrink_to_fit();
        self.constants.shrink_to_fit();
        self.enum_cases.shrink_to_fit();
        self.type_aliases.shrink_to_fit();
    }
}

/// Collects all method names reachable through the ancestors of `class_meta`.
///
/// Each ancestor is found by its key in `symbols`, spec section 24, since the populator has not yet keyed the names a
/// header gives. Does not include methods defined directly on `class_meta` itself.
#[must_use]
pub fn collect_ancestor_methods(
    class_meta: &ClassLikeMetadata,
    class_likes: &WordMap<Shared<ClassLikeMetadata>>,
    symbols: &Symbols,
) -> WordSet {
    let mut visited = WordSet::default();
    let mut methods = WordSet::default();
    collect_ancestor_methods_inner(class_meta, class_likes, symbols, &mut visited, &mut methods);
    methods
}

fn collect_ancestor_methods_inner(
    class_meta: &ClassLikeMetadata,
    class_likes: &WordMap<Shared<ClassLikeMetadata>>,
    symbols: &Symbols,
    visited: &mut WordSet,
    methods: &mut WordSet,
) {
    if !visited.insert(class_meta.name) {
        return;
    }
    let ancestors = class_meta
        .direct_parent_class
        .iter()
        .chain(&class_meta.direct_parent_interfaces)
        .chain(&class_meta.used_traits)
        .filter_map(|name| class_likes.get(&symbols.class_key(*name)));
    for ancestor in ancestors {
        methods.extend(ancestor.methods.iter().copied());
        collect_ancestor_methods_inner(ancestor, class_likes, symbols, visited, methods);
    }
}
