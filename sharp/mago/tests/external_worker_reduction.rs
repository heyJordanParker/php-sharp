#![allow(clippy::expect_used, clippy::missing_panics_doc)]

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

use mago_analyzer::external::ExternalAnalyzer;
use mago_analyzer::external::ExternalAnalyzerHandle;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings;
use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_orchestrator::service::incremental_analysis::IncrementalAnalysisService;
use mago_php_version::PHPVersion;
use mago_reporting::Issue;
use mago_syntax::settings::ParserSettings;

use crate::common;

/// One rule that reports a method body written in two files, in two extensions of one host: `acme/reduced` collects
/// each file's bodies in an after-file hook on whichever worker analyzes it and reports from its worker reducer, and
/// `acme/walked` walks every file in an after-analysis hook.
const DUPLICATE_BODIES_HOST: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\AfterAnalysisContext;
use Sharp\Analysis\Analyzer\AfterAnalysisHook;
use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\SourceLocation;
use Sharp\Analysis\Span;
use Sharp\Analysis\Syntax\NodeKind;
use Sharp\Analysis\Syntax\SourceFile;
use Sharp\Analysis\Worker;
use Sharp\Analysis\WorkerReducer;
use Sharp\Analysis\WorkerReductionContext;

/** Each method body of `$source`, as [its text, its file, its start, its end]. */
function method_bodies(SourceFile $source): array
{
    $bodies = [];
    foreach ($source->nodes(NodeKind::Method) as $method) {
        $body = $source->firstDescendant($method, NodeKind::MethodBody);
        if ($body !== null) {
            $bodies[] = [$source->text($body), $source->path, $body->span->start, $body->span->end];
        }
    }

    return $bodies;
}

/** Each body of `$bodies` whose text an earlier one in file order has, with the file of that earlier one. */
function repeated_bodies(array $bodies): array
{
    usort($bodies, static fn(array $a, array $b): int => [$a[1], $a[2]] <=> [$b[1], $b[2]]);
    $first = [];
    $repeated = [];
    foreach ($bodies as $body) {
        if (isset($first[$body[0]])) {
            $repeated[] = [$body, $first[$body[0]]];
        } else {
            $first[$body[0]] = $body[1];
        }
    }

    return $repeated;
}

function repeat_issue(array $body, string $first): Issue
{
    return Issue::at("This body repeats the one in {$first}.", new SourceLocation($body[1], new Span($body[2], $body[3])));
}

final class ReducedBodies implements Plugin, AfterFileAnalysisHook, WorkerReducer
{
    private array $bodies = [];

    public PluginDefinition $definition { get
    {
        return new PluginDefinition('reduced-bodies', 'Reduced bodies', 'Reports a method body written twice from its reducer.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook($this);
    }

    public array $requirements { get
    {
        return [];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        array_push($this->bodies, ...method_bodies($context->analysis->sourceFile()));
    }

    public function collect(): string
    {
        $collected = serialize($this->bodies);
        $this->bodies = [];

        return $collected;
    }

    public function reduce(WorkerReductionContext $context): void
    {
        $bodies = array_merge(...array_map('unserialize', $context->workerPayloads));
        foreach (repeated_bodies($bodies) as [$body, $first]) {
            $context->report(Level::Error, 'duplicate-body', repeat_issue($body, $first));
        }
    }
}

final class WalkedBodies implements Plugin, AfterAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('walked-bodies', 'Walked bodies', 'Reports a method body written twice from one walk.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterAnalysisHook($this);
    }

    public function afterAnalysis(AfterAnalysisContext $context): void
    {
        $bodies = [];
        foreach ($context->analysis->files as $file) {
            array_push($bodies, ...method_bodies($file->sourceFile()));
        }
        foreach (repeated_bodies($bodies) as [$body, $first]) {
            $context->report(Level::Error, 'duplicate-body', repeat_issue($body, $first));
        }
    }
}

$reduced = new ReducedBodies();
(new Worker(
    new Extension('acme/reduced', 'Reduced', '1.0.0', analyzerPlugins: [$reduced], workerReducer: $reduced),
    new Extension('acme/walked', 'Walked', '1.0.0', analyzerPlugins: [new WalkedBodies()]),
))->run();
"#;

/// A worker reducer reports from the combined result of every worker, once per analysis, after every worker ran its
/// hooks on every file. `total()` has one body in `src/First.php` and `src/Second.php`, and another in
/// `src/Third.php`, and the analysis runs on three threads, so each worker holds some of the files. The reducer reports
/// the body once, at `src/Second.php`, as the after-analysis hook that walks every file on one thread reports it.
#[test]
fn a_worker_reducer_reports_a_body_written_in_two_files_once_at_the_second()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let temporary = tempfile::tempdir()?;
    let file = temporary.path().join("host.php");
    std::fs::write(&file, DUPLICATE_BODIES_HOST)?;
    let mut database = Database::new(common::database_configuration("/reduction-proof", vec![Cow::Borrowed(b"src")]));
    for (name, body) in [("First", "$this->price * 2"), ("Second", "$this->price * 2"), ("Third", "$this->price + 1")] {
        database.add(File::new(
            Cow::Owned(format!("src/{name}.php").into_bytes()),
            FileType::Host,
            None,
            Cow::Owned(
                format!(
                    "<?php\n\nfinal class {name}\n{{\n    public int $price = 1;\n\n    public function total(): int\n    {{\n        return {body};\n    }}\n}}\n"
                )
                .into_bytes(),
            ),
        ));
    }
    let second = database.get_by_name(b"src/Second.php")?.id;

    let pool = rayon::ThreadPoolBuilder::new().num_threads(3).build()?;
    let issues = pool.install(|| -> Result<Vec<Issue>, Box<dyn std::error::Error + Send + Sync>> {
        let analyzer = ExternalAnalyzer::initialize(
            [common::host(&file, common::NO_DEADLINE, common::NO_DEADLINE, &[])],
            PHPVersion::PHP85,
            &[],
            false,
        )?;
        let mut registry = PluginRegistry::with_library_providers();
        registry.set_external_analyzer(Arc::new(ExternalAnalyzerHandle::ready(analyzer)));
        let mut service = IncrementalAnalysisService::new(
            database.read_only(),
            Default::default,
            Settings::new(PHPVersion::PHP85),
            ParserSettings::default(),
            Arc::new(registry),
        );

        Ok(service.analyze()?.issues.into_iter().collect())
    })?;

    let reported = |code: &str| -> Vec<(String, Option<mago_span::Span>)> {
        issues
            .iter()
            .filter(|issue| issue.code.as_deref() == Some(code))
            .map(|issue| (issue.message.clone(), issue.primary_span()))
            .collect()
    };
    let reduced = reported("acme/reduced/duplicate-body");
    assert_eq!(reduced.len(), 1, "{issues:#?}");
    assert_eq!(reduced[0].0, "This body repeats the one in src/First.php.");
    assert_eq!(reduced[0].1.map(|span| span.file_id), Some(second));
    assert_eq!(reported("walked-bodies/duplicate-body"), reduced, "the walk reports what the reducer reports");

    Ok(())
}
