use mago_analyzer::plugin::InvocationInfo;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::plugin::ProviderContext;
use mago_analyzer::plugin::provider::FunctionReturnTypeProvider;
use mago_analyzer::plugin::provider::FunctionTarget;
use mago_analyzer::plugin::provider::Provider;
use mago_analyzer::plugin::provider::ProviderMeta;
use mago_codex::ttype::union::TUnion;

static TEST_META: ProviderMeta = ProviderMeta::new("test::provider", "Test Provider", "A test provider");

struct TestFunctionProvider;

impl Provider for TestFunctionProvider {
    fn meta() -> &'static ProviderMeta {
        &TEST_META
    }
}

impl FunctionReturnTypeProvider for TestFunctionProvider {
    fn targets() -> FunctionTarget {
        FunctionTarget::Exact(b"test_func")
    }

    fn get_return_type(
        &self,
        _context: &ProviderContext<'_, '_, '_>,
        _invocation: &InvocationInfo<'_, '_, '_>,
    ) -> Option<TUnion> {
        None
    }
}

#[test]
fn a_registered_function_provider_is_counted() {
    let mut registry = PluginRegistry::new();
    registry.register_function_provider(TestFunctionProvider);

    assert_eq!(registry.function_provider_count(), 1);
}
