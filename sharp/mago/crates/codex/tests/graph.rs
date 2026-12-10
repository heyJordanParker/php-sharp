use mago_codex::graph::*;

fn sorted(parts: Vec<Vec<usize>>) -> Vec<Vec<usize>> {
    parts
        .into_iter()
        .map(|mut part| {
            part.sort_unstable();
            part
        })
        .collect()
}

#[test]
fn a_cycle_is_one_part_after_the_part_it_reaches() {
    let successors = vec![vec![1], vec![0, 2], vec![]];

    assert_eq!(sorted(strongly_connected_parts(&successors)), [vec![2], vec![0, 1]]);
}

#[test]
fn a_chain_gives_one_part_per_node_with_the_last_first() {
    let successors = vec![vec![1], vec![2], vec![]];

    assert_eq!(sorted(strongly_connected_parts(&successors)), [vec![2], vec![1], vec![0]]);
}

#[test]
fn a_long_chain_does_not_overflow_the_stack() {
    let successors: Vec<Vec<usize>> = (0..200_000).map(|node| vec![(node + 1) % 200_000]).collect();

    assert_eq!(strongly_connected_parts(&successors).len(), 1);
}
