//! Finds the analyzers of a project: the classes of its `checks/` folder that extend `Sharp.Analysis.Analyzer`.

/// The folder of a project whose classes are its own checks, compiled apart from the app.
pub const CHECKS_FOLDER: &str = "checks";

/// The name of the class every analyzer extends.
pub const ANALYZER_CLASS: &str = "Sharp.Analysis.Analyzer";

/// What discovery needs to know of one class of the project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassFact<'a> {
    /// The class's full name.
    pub name: &'a str,
    /// The path of its file, from the project's root, with `/` between folders.
    pub file: &'a str,
    /// The full names of every class it extends, its parent first.
    pub ancestors: &'a [&'a str],
    /// Whether the class is abstract.
    pub is_abstract: bool,
}

/// The full names of the analyzers among `classes`, in the order of their names.
#[must_use]
pub fn analyzers<'a>(classes: impl IntoIterator<Item = ClassFact<'a>>) -> Vec<&'a str> {
    let mut found: Vec<&str> = classes
        .into_iter()
        .filter(|class| !class.is_abstract)
        .filter(|class| class.file.strip_prefix(CHECKS_FOLDER).is_some_and(|rest| rest.starts_with('/')))
        .filter(|class| class.ancestors.contains(&ANALYZER_CLASS))
        .map(|class| class.name)
        .collect();
    found.sort_unstable();

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact<'a>(name: &'a str, file: &'a str, ancestors: &'a [&'a str], is_abstract: bool) -> ClassFact<'a> {
        ClassFact { name, file, ancestors, is_abstract }
    }

    #[test]
    fn a_class_of_checks_that_extends_the_analyzer_is_found() {
        let classes = [fact("Checks.RequireAuth", "checks/RequireAuth.sharp", &[ANALYZER_CLASS], false)];

        assert_eq!(analyzers(classes), ["Checks.RequireAuth"]);
    }

    #[test]
    fn an_analyzer_of_the_app_is_not_a_check() {
        let classes = [fact("App.Stray", "app/Stray.sharp", &[ANALYZER_CLASS], false)];

        assert!(analyzers(classes).is_empty());
    }

    #[test]
    fn a_folder_that_only_starts_with_checks_is_not_the_checks_folder() {
        let classes = [fact("App.Other", "checks-old/Other.sharp", &[ANALYZER_CLASS], false)];

        assert!(analyzers(classes).is_empty());
    }

    #[test]
    fn a_class_that_extends_an_analyzer_through_another_class_is_found() {
        let ancestors = ["Checks.Base", ANALYZER_CLASS];
        let classes = [fact("Checks.Naming", "checks/rules/Naming.sharp", &ancestors, false)];

        assert_eq!(analyzers(classes), ["Checks.Naming"]);
    }

    #[test]
    fn an_abstract_class_and_a_class_of_another_kind_are_not_found() {
        let classes = [
            fact("Checks.Base", "checks/Base.sharp", &[ANALYZER_CLASS], true),
            fact("Checks.Helper", "checks/Helper.sharp", &[], false),
        ];

        assert!(analyzers(classes).is_empty());
    }

    #[test]
    fn the_analyzers_come_in_the_order_of_their_names() {
        let classes = [
            fact("Checks.Zed", "checks/Zed.sharp", &[ANALYZER_CLASS], false),
            fact("Checks.Alpha", "checks/Alpha.sharp", &[ANALYZER_CLASS], false),
        ];

        assert_eq!(analyzers(classes), ["Checks.Alpha", "Checks.Zed"]);
    }
}
