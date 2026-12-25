//! The methods most like one, by Aroma's code-to-code search: Luan et al., "Aroma: Code Recommendation via Structural
//! Code Search", 2019, sections 3.1 to 3.3.2.
//!
//! A method's body is a simplified parse tree of tokens. Each name and literal has features: itself, its place under
//! up to three ancestors, its neighbors, and how two uses of one local variable relate. Locals are all `#VAR`, so
//! renaming one changes nothing. A method is as alike as the share of the asked method's features that are found in
//! the part of it that resembles the asked one.

use std::collections::hash_map::Entry;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Node;
use mago_syntax::parser::parse_file;
use rayon::prelude::*;

use crate::commands::cst::Word;
use crate::commands::cst::words;

/// How much of the asked method another one has to share to be like it, which the paper calls close enough to reuse
/// with small changes, section 2.
const ALIKE: f64 = 0.71;

/// The most methods one answer lists.
const LISTED: usize = 5;

/// How many methods, by the features they share with the asked one, are compared part by part: the paper's η1.
const COMPARED: usize = 1000;

/// What every local variable is called in a feature.
const VARIABLE: &str = "#VAR";

/// Past this length a literal's features keep its start and its length.
const LONGEST_NAME: usize = 48;

/// A method like the asked one.
pub(crate) struct Alike {
    /// The span of the method's name.
    pub(crate) name: Span,
    /// The share of the asked method's features it has, in percent.
    pub(crate) share: u32,
}

/// A token or a tree of a simplified parse tree, which has no node types.
enum Part {
    Token(usize),
    Tree(Vec<Part>),
}

/// The features of each name and literal of one method, in source order.
struct Method {
    name: Span,
    tokens: Vec<Vec<String>>,
}

/// The features of the asked method, each with how often it has it.
struct Asked {
    ids: HashMap<String, usize>,
    counts: Vec<u32>,
    size: u32,
}

/// Another method, as the features it shares with the asked one.
struct Candidate {
    name: Span,
    tokens: Vec<Vec<usize>>,
    overlap: usize,
}

/// The methods of `files` most like the one whose name is at `name`, most alike first.
pub(crate) fn alike(files: &[std::sync::Arc<File>], name_file: FileId, name_start: u32) -> Vec<Alike> {
    let Some(asked) = files.iter().find(|file| file.id == name_file).and_then(|file| {
        let method = methods(file).into_iter().find(|method| method.name.start.offset == name_start)?;

        Some(Asked::new(method))
    }) else {
        return Vec::new();
    };

    let mut candidates = files
        .par_iter()
        .flat_map_iter(|file| {
            methods(file)
                .into_iter()
                .filter(|method| file.id != name_file || method.name.start.offset != name_start)
                .filter_map(|method| asked.candidate(method))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.overlap));
    candidates.truncate(COMPARED);

    let mut found = candidates
        .into_iter()
        .filter_map(|candidate| {
            let shared = asked.shared(&candidate.tokens);
            let share = f64::from(shared) / f64::from(asked.size);

            (share >= ALIKE).then(|| Alike { name: candidate.name, share: (share * 100.0).round() as u32 })
        })
        .collect::<Vec<_>>();
    // The sort is stable, so equally alike methods keep the order of the features they share.
    found.sort_by_key(|method| std::cmp::Reverse(method.share));
    found.truncate(LISTED);

    found
}

/// Every method of `file` that has a body.
fn methods(file: &File) -> Vec<Method> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let words = words(program).into_iter().filter(|word| word.r#type != "comment").collect::<Vec<_>>();
    let mut methods = Vec::new();
    let mut nodes = vec![Node::Program(program)];
    while let Some(node) = nodes.pop() {
        let Node::Method(method) = node else {
            nodes.extend(node.children().into_iter().rev());
            continue;
        };
        let body = Node::MethodBody(&method.body);
        if let Some(tree) = simplified(body, &words) {
            methods.push(Method { name: method.name.span, tokens: features(&tree, &words) });
        }
    }

    methods
}

/// The simplified parse tree of `node`: its tokens and its children's trees, in source order. A tree that would hold
/// one part alone is that part.
fn simplified(node: Node, words: &[Word]) -> Option<Part> {
    let span = node.span();
    let mut next = words.partition_point(|word| word.start < span.start.offset);
    let end = words.partition_point(|word| word.start < span.end.offset);
    let mut children = node.children().into_iter().collect::<Vec<_>>();
    children.sort_by_key(|child| child.span().start.offset);

    let mut parts = Vec::new();
    for child in children {
        let span = child.span();
        while next < end && words[next].start < span.start.offset {
            parts.push(Part::Token(next));
            next += 1;
        }
        parts.extend(simplified(child, words));
        next = next.max(words.partition_point(|word| word.start < span.end.offset));
    }
    parts.extend((next..end).map(Part::Token));

    if parts.len() > 1 { Some(Part::Tree(parts)) } else { parts.pop() }
}

/// Whether the word is one the language fixes, which labels its tree and has no features.
fn is_keyword(word: &Word) -> bool {
    matches!(word.r#type, "keyword" | "operator" | "punctuation")
}

/// A tree a token stands in, as the token's features name it.
struct Ancestor {
    /// Its keywords, with `#` for each other part.
    label: String,
    /// Its position among its parent's parts that are no keyword.
    index: usize,
    parent: Option<usize>,
    /// Its first name that is no local variable.
    first_name: Option<String>,
}

/// One name or literal of a method.
struct Leaf {
    word: usize,
    name: String,
    index: usize,
    parent: Option<usize>,
}

/// The features of each name and literal of `tree`, in source order, section 3.2.
fn features(tree: &Part, words: &[Word]) -> Vec<Vec<String>> {
    let mut ancestors = Vec::new();
    let mut leaves = Vec::new();
    collect(tree, words, 1, None, &mut ancestors, &mut leaves);

    let context = |leaf: &Leaf| match leaf.parent.map(|parent| &ancestors[parent]) {
        // A variable in a member access is known by the member's name.
        Some(Ancestor { label, first_name: Some(member), .. })
            if label.starts_with("#.") || label.starts_with("#?.") =>
        {
            format!(".{member}")
        }
        parent => format!("{}:{}", leaf.index, parent.map_or("", |parent| parent.label.as_str())),
    };

    let mut found = leaves
        .iter()
        .map(|leaf| {
            let name = leaf.name.as_str();
            let mut features = vec![format!("T\u{1f}{name}")];
            let mut index = leaf.index;
            let mut ancestor = leaf.parent;
            for _ in 0..3 {
                let Some(tree) = ancestor.map(|ancestor| &ancestors[ancestor]) else { break };
                features.push(format!("P\u{1f}{name}\u{1f}{index}\u{1f}{}", tree.label));
                index = tree.index;
                ancestor = tree.parent;
            }

            features
        })
        .collect::<Vec<_>>();

    let mut last_use: HashMap<&str, usize> = HashMap::default();
    for (position, leaf) in leaves.iter().enumerate() {
        if let Some(next) = leaves.get(position + 1) {
            let pair = format!("S\u{1f}{}\u{1f}{}", leaf.name, next.name);
            found[position].push(pair.clone());
            found[position + 1].push(pair);
        }
        let word = &words[leaf.word];
        if word.r#type != "variable" {
            continue;
        }
        if let Some(previous) = last_use.insert(&word.text, position) {
            let pair = format!("U\u{1f}{}\u{1f}{}", context(&leaves[previous]), context(leaf));
            found[previous].push(pair.clone());
            found[position].push(pair);
        }
    }

    found
}

/// Records each tree and each name below `part`.
fn collect(
    part: &Part,
    words: &[Word],
    index: usize,
    parent: Option<usize>,
    ancestors: &mut Vec<Ancestor>,
    leaves: &mut Vec<Leaf>,
) {
    let parts = match part {
        Part::Token(word) => {
            let token = &words[*word];
            if !is_keyword(token) {
                let name = if token.r#type == "variable" { VARIABLE.to_owned() } else { clipped(&token.text) };
                leaves.push(Leaf { word: *word, name, index, parent });
            }

            return;
        }
        Part::Tree(parts) => parts,
    };

    let label = parts
        .iter()
        .map(|part| match part {
            Part::Token(word) if is_keyword(&words[*word]) => words[*word].text.as_ref(),
            _ => "#",
        })
        .collect();
    let at = ancestors.len();
    ancestors.push(Ancestor { label, index, parent, first_name: first_name(parts, words) });

    let others = parts.iter().filter(|part| !matches!(part, Part::Token(word) if is_keyword(&words[*word])));
    for (position, part) in others.enumerate() {
        collect(part, words, position + 1, Some(at), ancestors, leaves);
    }
}

/// The first name of `parts` that is no keyword and no local variable.
fn first_name(parts: &[Part], words: &[Word]) -> Option<String> {
    parts.iter().find_map(|part| match part {
        Part::Tree(parts) => first_name(parts, words),
        Part::Token(word) => {
            let token = &words[*word];

            (!is_keyword(token) && token.r#type != "variable").then(|| clipped(&token.text))
        }
    })
}

/// `name`, or a long literal's start and its length.
fn clipped(name: &str) -> String {
    match name.char_indices().nth(LONGEST_NAME) {
        Some((end, _)) => format!("{}\u{1f}{}", &name[..end], name.len()),
        None => name.to_owned(),
    }
}

impl Asked {
    fn new(method: Method) -> Self {
        let mut ids = HashMap::default();
        let mut counts: Vec<u32> = Vec::new();
        let mut size = 0;
        for feature in method.tokens.into_iter().flatten() {
            size += 1;
            match ids.entry(feature) {
                Entry::Occupied(id) => counts[*id.get()] += 1,
                Entry::Vacant(vacant) => {
                    vacant.insert(counts.len());
                    counts.push(1);
                }
            }
        }

        Self { ids, counts, size }
    }

    /// `method` as the features it shares with this one, or none when it shares none.
    fn candidate(&self, method: Method) -> Option<Candidate> {
        let tokens = method
            .tokens
            .iter()
            .map(|features| features.iter().filter_map(|feature| self.ids.get(feature).copied()).collect::<Vec<_>>())
            .filter(|features| !features.is_empty())
            .collect::<Vec<_>>();
        let mut distinct = tokens.iter().flatten().copied().collect::<Vec<_>>();
        distinct.sort_unstable();
        distinct.dedup();

        (!distinct.is_empty()).then_some(Candidate { name: method.name, overlap: distinct.len(), tokens })
    }

    /// How many features the part of a method that resembles this one shares with it: the paper's Algorithm 1, which
    /// takes the token that adds most, the earliest on a tie, until none adds any.
    fn shared(&self, tokens: &[Vec<usize>]) -> u32 {
        let mut used = vec![0_u32; self.counts.len()];
        let gain = |used: &[u32], features: &[usize]| {
            features
                .iter()
                .enumerate()
                .filter(|(at, feature)| {
                    let earlier = features[..*at].iter().filter(|other| other == feature).count() as u32;

                    used[**feature] + earlier < self.counts[**feature]
                })
                .count()
        };

        // A token's gain never grows as tokens are taken, so one whose gain still stands is the best one left.
        let mut best = tokens
            .iter()
            .enumerate()
            .map(|(token, features)| (gain(&used, features), std::cmp::Reverse(token)))
            .filter(|(gain, _)| *gain > 0)
            .collect::<std::collections::BinaryHeap<_>>();
        let mut shared = 0;
        while let Some((value, std::cmp::Reverse(token))) = best.pop() {
            let current = gain(&used, &tokens[token]);
            if current < value {
                if current > 0 {
                    best.push((current, std::cmp::Reverse(token)));
                }
                continue;
            }
            for feature in &tokens[token] {
                used[*feature] += 1;
            }
            shared += current as u32;
        }

        shared
    }
}
