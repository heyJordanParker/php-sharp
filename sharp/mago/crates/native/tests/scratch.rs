#[test]
fn scratch() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::var("HOME")? + "/lanes/engine/tree/Zend/tests/sharp/vendor/illuminate/";
    let scopes = std::fs::read(root.clone() + "database/Eloquent/Concerns/HasGlobalScopes.php")?;
    let item = b"<?php\nnamespace Lib;\nclass Item\n{\n use \\Illuminate\\Database\\Eloquent\\Concerns\\HasGlobalScopes;\n public static function run(int $n): string { return implode(',', static::resolveGlobalScopeAttributes()); }\n}\n";
    let (classes, functions) = mago_native::php::lower(
        &[("HasGlobalScopes.php", &scopes[..]), ("Item.php", &item[..])],
        b"Lib\\Item",
        b"run",
        1,
    )?;
    let text = format!("{classes:?}{functions:?}");
    for at in text.match_indices("ScopedBy") {
        std::fs::write("/tmp/th_ika7yk3twbiz/scratch.out", &text[at.0.saturating_sub(120)..at.0 + 60])?;
        break;
    }
    Ok(())
}
