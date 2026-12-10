use std::sync::Arc;

use mago_analyzer::external::ExternalAnalyzerError;
use mago_analyzer::external::ExternalAnalyzerHandle;
use mago_analyzer::plugin::InvocationInfo;
use mago_analyzer::plugin::PluginError;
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

#[test]
fn external_analyzer_errors_remain_structured() {
    let handle = ExternalAnalyzerHandle::pending(Box::new(|| {
        Err(ExternalAnalyzerError::Protocol("broken response".to_string()))
    }));
    let mut registry = PluginRegistry::new();
    registry.set_external_analyzer(Arc::new(handle));

    let result = registry.prepare_external_analyzer();
    assert!(matches!(
        result,
        Err(PluginError::External(source))
            if matches!(source.as_ref(), ExternalAnalyzerError::Protocol(message) if message == "broken response")
    ));
}
