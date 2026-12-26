//! Why a locked package is installed: the chain from the project to it, through each package that asks for it.

use std::collections::BTreeMap;
use std::collections::VecDeque;

use crate::lock::Lock;
use crate::lock::Package;
use crate::solve::Listed;

/// The lines that say why `name` is installed, or `None` when `lock` holds no such package.
///
/// Each chain starts at the project, and there is one for each place that asks for the package: the project's own lists,
/// and each locked package, by the shortest way to it.
#[must_use]
pub fn why(project: &str, listed: &[Listed], lock: &Lock, platform: &str, name: &str) -> Option<Vec<String>> {
    let package = |name: &str| lock.packages.iter().find(|package| package.name == name);
    package(name)?;

    // The shortest way from the project to each package, as the packages passed.
    let mut ways: BTreeMap<&str, Vec<&Package>> = BTreeMap::new();
    let mut next: VecDeque<&str> = VecDeque::new();
    for one in listed {
        if let Some(found) = package(&one.name)
            && !ways.contains_key(found.name.as_str())
        {
            ways.insert(&found.name, vec![found]);
            next.push_back(&found.name);
        }
    }
    while let Some(at) = next.pop_front() {
        let Some(way) = ways.get(at).cloned() else { continue };
        for required in way.last().into_iter().flat_map(|last| last.requires(platform).into_keys()) {
            if let Some(found) = package(&required)
                && !ways.contains_key(found.name.as_str())
            {
                let mut way = way.clone();
                way.push(found);
                ways.insert(&found.name, way);
                next.push_back(&found.name);
            }
        }
    }

    let mut lines: Vec<String> =
        listed.iter().filter(|one| one.name == name).map(|one| format!("{project} > {name} {}", one.range)).collect();
    for asker in &lock.packages {
        let requires = asker.requires(platform);
        let Some(range) = requires.get(name) else { continue };
        let Some(way) = ways.get(asker.name.as_str()) else { continue };
        for (depth, passed) in way.iter().enumerate() {
            let from = if depth == 0 { project.to_owned() } else { "  ".repeat(depth) };
            lines.push(format!("{from}{}> {} {}", if depth == 0 { " " } else { "" }, passed.name, passed.version));
        }
        lines.push(format!("{}> {name} {range}", "  ".repeat(way.len())));
    }

    Some(lines)
}
