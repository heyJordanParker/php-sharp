//! How wide the columns of a table are and how high its rows, as CSS Tables 3 and Chrome have them.

use taffy::{AvailableSpace, LayoutInput, LayoutOutput, LayoutPartialTree, Line, MaybeResolve as _, RequestedAxis, ResolveOrZero as _, RunMode, Size, SizingMode, style_helpers};

use super::table::{TableCell, TableTreeWrapper};
use super::{resolve_calc_value, taffy_node_id};

/// What a column, or a cell in it, asks for: its narrowest and its widest content, and a width of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Column {
    pub min: f32,
    pub max: f32,
    pub percent: Option<f32>,
    pub is_fixed: bool,
}

impl Column {
    fn take(&mut self, other: Self) {
        self.is_fixed |= other.is_fixed;
        self.min = self.min.max(other.min);
        self.max = self.max.max(other.max).max(self.min);
        self.percent = match (self.percent, other.percent) {
            (Some(one), Some(other)) => Some(one.max(other)),
            (one, other) => one.or(other),
        };
    }
}

fn sum(all: &[f32]) -> f32 {
    all.iter().sum()
}

/// Adds room to sizes by the first weights that are not all nothing.
fn add(sizes: &mut [f32], room: f32, weights: &[Vec<f32>]) {
    let Some(weights) = weights.iter().find(|weights| sum(weights) > 0.0) else { return };
    let whole = sum(weights);
    for (size, weight) in sizes.iter_mut().zip(weights) {
        *size += room * weight / whole;
    }
}

/// Shares a width among columns. Each gets its narrowest first, then what it asks for as a part of the whole, as a length,
/// and as its widest content, and what is left goes to those that ask for no width.
pub(super) fn share(width: f32, columns: &[Column]) -> Vec<f32> {
    let guess = |other: fn(&Column) -> f32| -> Vec<f32> { columns.iter().map(|one| one.percent.map_or_else(|| other(one), |percent| (percent * width).max(one.min))).collect() };
    let least: Vec<f32> = columns.iter().map(|one| one.min).collect();
    if width <= sum(&least) {
        return least;
    }
    let guesses = [least, guess(|one| one.min), guess(|one| if one.is_fixed { one.max } else { one.min }), guess(|one| one.max)];
    for pair in guesses.windows(2) {
        let (from, to) = (sum(&pair[0]), sum(&pair[1]));
        if width <= to && to > from {
            let part = (width - from) / (to - from);
            return pair[0].iter().zip(&pair[1]).map(|(from, to)| from + (to - from) * part).collect();
        }
    }
    let [.., mut sizes] = guesses;
    let weigh = |weight: fn(&Column) -> f32| -> Vec<f32> { columns.iter().map(weight).collect() };
    let is_auto = |one: &Column| one.percent.is_none() && !one.is_fixed;
    let room = width - sum(&sizes);
    add(
        &mut sizes,
        room,
        &[
            columns.iter().map(|one| if is_auto(one) { one.max } else { 0.0 }).collect(),
            columns.iter().map(|one| f32::from(u8::from(is_auto(one)))).collect(),
            weigh(|one| if one.percent.is_none() { one.max } else { 0.0 }),
            weigh(|one| one.percent.unwrap_or_default()),
            weigh(|_| 1.0),
        ],
    );
    sizes
}

/// Lengths in the 64ths of a pixel that Chrome counts in, of which the last takes what that leaves.
fn snapped(mut sizes: Vec<f32>) -> Vec<f32> {
    let whole = sum(&sizes);
    let Some((last, others)) = sizes.split_last_mut() else { return sizes };
    others.iter_mut().for_each(|size| *size = (*size * 64.0 + 0.001).floor() / 64.0);
    *last = whole - sum(others);
    sizes
}

/// Gives the columns that a cell lies over what it asks for.
fn lie_over(columns: &mut [Column], cell: Column, between: f32) {
    if let Some(percent) = cell.percent {
        let rest = percent - columns.iter().filter_map(|one| one.percent).sum::<f32>();
        let without: Vec<usize> = (0..columns.len()).filter(|at| columns[*at].percent.is_none()).collect();
        if rest > 0.0 && !without.is_empty() {
            let whole: f32 = without.iter().map(|at| columns[*at].max).sum();
            for at in &without {
                columns[*at].percent = Some(if whole > 0.0 { rest * columns[*at].max / whole } else { rest / without.len() as f32 });
            }
        }
    }
    let least = share((cell.min - between).max(0.0), columns);
    for (column, least) in columns.iter_mut().zip(least) {
        column.min = column.min.max(least);
        column.max = column.max.max(column.min);
    }
    let most = share((cell.max - between).max(0.0), columns);
    for (column, most) in columns.iter_mut().zip(most) {
        column.max = column.max.max(most);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Row {
    pub height: f32,
    pub percent: Option<f32>,
    pub is_fixed: bool,
}

/// Gives rows more height, until they are `wanted` high together. `whole` is what their percentages are of.
fn grow(rows: &mut [Row], wanted: f32, whole: Option<f32>, is_for_cell: bool) {
    let mut heights: Vec<f32> = rows.iter().map(|row| row.height).collect();
    let mut room = wanted - sum(&heights);
    if room <= 0.0 {
        return;
    }
    if let Some(whole) = whole {
        let lacks: Vec<f32> = rows.iter().map(|row| row.percent.map_or(0.0, |percent| (percent * whole - row.height).max(0.0))).collect();
        let given = room.min(sum(&lacks));
        add(&mut heights, given, &[lacks]);
        room -= given;
    }
    let weigh = |weight: &dyn Fn(&Row) -> f32| -> Vec<f32> { rows.iter().map(weight).collect() };
    let one_if = |is: bool| if is { 1.0 } else { 0.0 };
    let mut weights = Vec::new();
    weights.push(weigh(&|row| if row.is_fixed || row.percent.is_some() { 0.0 } else { row.height }));
    if is_for_cell {
        // The last of the empty rows takes it all.
        if rows.iter().all(|row| row.height <= 0.0) {
            let last = rows.len() - 1;
            weights.push((0..rows.len()).map(|at| one_if(at == last)).collect());
        }
    } else {
        weights.push(weigh(&|row| one_if(row.height <= 0.0 && !row.is_fixed && row.percent.is_none())));
    }
    weights.push(weigh(&|row| row.height));
    weights.push(weigh(&|_| 1.0));
    add(&mut heights, room, &weights);
    for (row, height) in rows.iter_mut().zip(heights) {
        row.height = height;
    }
}

/// How wide each column is and how high each row.
#[derive(Debug, Default)]
pub(super) struct Sizes {
    pub columns: Vec<f32>,
    pub rows: Vec<f32>,
}

impl TableTreeWrapper<'_, '_> {
    fn ask(&mut self, cell: &TableCell, width: AvailableSpace, known: Option<f32>) -> LayoutOutput {
        let axis = if known.is_some() { RequestedAxis::Both } else { RequestedAxis::Horizontal };
        let inputs = LayoutInput {
            run_mode: RunMode::ComputeSize,
            sizing_mode: SizingMode::ContentSize,
            axis,
            known_dimensions: Size { width: known, height: None },
            known_dimensions_are_definite: Size { width: true, height: false },
            parent_size: Size { width: known, height: None },
            available_space: Size { width, height: AvailableSpace::MaxContent },
            vertical_margins_are_collapsible: Line::FALSE,
        };
        self.doc.compute_child_layout(taffy_node_id(cell.node_id), inputs)
    }

    /// What a cell asks of its columns.
    fn column_of(&mut self, cell: &TableCell) -> Column {
        let sides = cell.sides().horizontal_axis_sum();
        let more = if cell.style.box_sizing == taffy::BoxSizing::ContentBox { sides } else { 0.0 };
        let length = |one: taffy::Dimension| one.maybe_resolve(None, resolve_calc_value).map(|one| (one + more).max(sides));
        let own = length(cell.own.width);
        let (least, most) = (length(cell.least), length(cell.most));
        // A cell that says how wide it is at most is no wider, also when a word in it is.
        let most = most.unwrap_or(f32::INFINITY);
        let min = self.ask(cell, AvailableSpace::MinContent, None).size.width.min(most).max(least.unwrap_or_default());
        let max = own.unwrap_or_else(|| self.ask(cell, AvailableSpace::MaxContent, None).size.width);
        let (min, max) = ((min * 64.0).ceil() / 64.0, (max * 64.0).ceil() / 64.0);
        Column { min, max: max.min(most).max(min), percent: cell.percent(), is_fixed: own.is_some() }
    }

    fn columns(&mut self, between: f32) -> Vec<Column> {
        let ctx = self.ctx.clone();
        let mut columns = ctx.asked.clone();
        columns.resize(ctx.style.grid_template_columns.len(), Column::default());
        let mut wide: Vec<(&TableCell, Column)> = Vec::new();
        for cell in &ctx.cells {
            let asks = self.column_of(cell);
            let (from, to) = cell.over_columns(columns.len());
            if to - from > 1 {
                wide.push((cell, asks));
            } else if let Some(column) = columns.get_mut(from) {
                column.take(asks);
            }
        }
        wide.sort_by_key(|(cell, _)| cell.colspan);
        for (cell, asks) in wide {
            let (from, to) = cell.over_columns(columns.len());
            lie_over(&mut columns[from..to], asks, between * (to - from - 1) as f32);
        }
        // Together they ask for no more than the whole.
        let mut left = 1.0_f32;
        for percent in columns.iter_mut().filter_map(|column| column.percent.as_mut()) {
            *percent = percent.min(left);
            left -= *percent;
        }
        columns
    }

    /// The widths of a table that takes them from its first row alone.
    fn fixed_columns(&self, room: f32, between: f32) -> Vec<f32> {
        let ctx = &self.ctx;
        let mut columns = ctx.asked.clone();
        columns.resize(ctx.style.grid_template_columns.len(), Column::default());
        let mut more = vec![0.0; columns.len()];
        for cell in ctx.cells.iter().filter(|cell| cell.row == 0) {
            let (from, to) = cell.over_columns(columns.len());
            let (sides, over) = (cell.sides().horizontal_axis_sum(), (to - from) as f32);
            let extra = if cell.style.box_sizing == taffy::BoxSizing::ContentBox { sides } else { 0.0 };
            let length = |one: taffy::Dimension| one.maybe_resolve(None, resolve_calc_value).map(|width| (width + extra).max(sides));
            let own = length(cell.own.width).map(|own| own.min(length(cell.most).unwrap_or(f32::INFINITY)));
            for at in from..to {
                let column = &mut columns[at];
                if column.is_fixed || column.percent.is_some() {
                    continue;
                }
                if let Some(own) = own {
                    column.is_fixed = true;
                    column.max = ((own - between * (over - 1.0)) / over).max(0.0);
                } else if let Some(percent) = cell.percent() {
                    column.percent = Some(percent / over);
                    more[at] = extra / over;
                }
            }
        }
        let mut sizes: Vec<f32> = columns.iter().zip(&more).map(|(one, more)| one.percent.map_or(if one.is_fixed { one.max } else { 0.0 }, |percent| percent * room + more)).collect();
        let left = room - sum(&sizes);
        if left > 0.0 {
            let weights = [
                columns.iter().map(|one| if one.is_fixed || one.percent.is_some() { 0.0 } else { 1.0 }).collect::<Vec<_>>(),
                columns.iter().map(|one| if one.percent.is_none() { one.max } else { 0.0 }).collect(),
                columns.iter().map(|one| one.percent.unwrap_or_default()).collect(),
            ];
            add(&mut sizes, left, &weights);
        }
        sizes
    }

    fn rows(&mut self, columns: &[f32], between: Size<f32>) -> Vec<Row> {
        let ctx = self.ctx.clone();
        let mut rows: Vec<Row> = ctx.rows.iter().map(|row| Row { height: row.height.unwrap_or_default(), percent: row.percent, is_fixed: row.height.is_some() }).collect();
        let mut tall: Vec<(&TableCell, f32)> = Vec::new();
        for cell in &ctx.cells {
            let (from, to) = cell.over_columns(columns.len());
            let width = sum(&columns[from..to]) + between.width * (to - from).saturating_sub(1) as f32;
            let output = self.ask(cell, AvailableSpace::Definite(width), Some(width));
            let sides = cell.sides().vertical_axis_sum();
            let more = if cell.style.box_sizing == taffy::BoxSizing::ContentBox { sides } else { 0.0 };
            let own = cell.own.height.maybe_resolve(None, resolve_calc_value).map(|height| (height + more).max(sides));
            let height = output.size.height.max(own.unwrap_or_default());
            let at = cell.row as usize;
            let (_, end) = cell.over_rows(rows.len());
            let Some(row) = rows.get_mut(at) else { continue };
            if end - at > 1 {
                tall.push((cell, height));
                continue;
            }
            row.is_fixed |= own.is_some();
            row.percent = match (row.percent, (cell.own.height.tag() == taffy::CompactLength::PERCENT_TAG).then(|| cell.own.height.value())) {
                (Some(one), Some(other)) => Some(one.max(other)),
                (one, other) => one.or(other),
            };
            row.height = row.height.max(height);
        }
        tall.sort_by_key(|(cell, _)| cell.rowspan);
        for (cell, height) in tall {
            let (from, to) = cell.over_rows(rows.len());
            grow(&mut rows[from..to], height - between.height * (to - from - 1) as f32, None, true);
        }
        rows
    }

    /// Gives the rows the height that the table, and each of its parts, was given.
    fn fill(&self, rows: &mut [Row], height: Option<f32>, between: f32) {
        let ctx = &self.ctx;
        let mut parts: Vec<(usize, usize)> = Vec::new();
        for at in 0..rows.len() {
            match parts.last_mut() {
                Some(part) if ctx.rows[part.0].group == ctx.rows[at].group => part.1 = at + 1,
                _ => parts.push((at, at + 1)),
            }
        }
        let inside = |(from, to): (usize, usize)| between * (to - from - 1) as f32;
        let high = |rows: &[Row], part: (usize, usize)| rows[part.0..part.1].iter().map(|row| row.height).sum::<f32>() + inside(part);
        for &part in &parts {
            if let Some(own) = ctx.rows[part.0].group_height {
                grow(&mut rows[part.0..part.1], own - inside(part), Some(own), false);
            }
        }
        let Some(height) = height else { return };
        let mut heights: Vec<f32> = parts.iter().map(|part| high(rows, *part)).collect();
        let room = height - sum(&heights) - between * parts.len().saturating_sub(1) as f32;
        if room > 0.0 {
            let before = heights.clone();
            let weigh = |weight: &dyn Fn(usize) -> f32| -> Vec<f32> { (0..parts.len()).map(weight).collect() };
            let is_body = |at: usize| ctx.rows[parts[at].0].is_body;
            let is_free = |at: usize| is_body(at) && ctx.rows[parts[at].0].group_height.is_none();
            add(
                &mut heights,
                room,
                &[
                    weigh(&|at| if is_free(at) { before[at] } else { 0.0 }),
                    weigh(&|at| if is_free(at) { 1.0 } else { 0.0 }),
                    weigh(&|at| if is_body(at) { before[at] } else { 0.0 }),
                    weigh(&|at| before[at]),
                    weigh(&|_| 1.0),
                ],
            );
        }
        for (part, wanted) in parts.iter().zip(heights) {
            grow(&mut rows[part.0..part.1], wanted - inside(*part), Some(height), false);
        }
    }

    /// Works out the tracks of the table, and says how large that makes it.
    pub(super) fn size(&mut self, inputs: LayoutInput) -> (Sizes, Size<f32>) {
        let ctx = self.ctx.clone();
        let parent = inputs.parent_size;
        let (padding, border) = (ctx.style.padding.resolve_or_zero(parent.width, resolve_calc_value), ctx.style.border.resolve_or_zero(parent.width, resolve_calc_value));
        let between = ctx.style.gap.resolve_or_zero(Size::NONE, resolve_calc_value);
        let edges = Size { width: padding.horizontal_axis_sum() + border.horizontal_axis_sum(), height: padding.vertical_axis_sum() + border.vertical_axis_sum() };
        let count = ctx.style.grid_template_columns.len();
        let gaps = Size { width: between.width * count.saturating_sub(1) as f32, height: between.height * ctx.rows.len().saturating_sub(1) as f32 };
        let is_content = ctx.style.box_sizing == taffy::BoxSizing::ContentBox;
        // What lies between the border and the outermost cells is no padding of its own.
        let more = if is_content { Size { width: edges.width - ctx.outer.width * 2.0, height: edges.height - ctx.outer.height * 2.0 } } else { Size::ZERO };
        let own = |one: Size<taffy::Dimension>| -> Size<Option<f32>> {
            let size = one.maybe_resolve(parent, resolve_calc_value);
            Size { width: size.width.map(|one| one + more.width), height: size.height.map(|one| one + more.height) }
        };
        let (set, least, most) = (own(ctx.style.size), own(ctx.style.min_size.map(Into::into)), own(ctx.style.max_size.map(Into::into)));

        let for_captions = ctx.captions.iter().map(|caption| self.caption_width(caption.0)).fold(0.0, f32::max);
        let given = inputs.known_dimensions.width.or(set.width);
        let clamp = |width: f32| width.min(most.width.unwrap_or(f32::INFINITY)).max(least.width.unwrap_or_default());
        let columns = if ctx.is_fixed {
            self.fixed_columns((given.map_or(0.0, clamp) - edges.width - gaps.width).max(0.0), between.width)
        } else {
            let columns = self.columns(between.width);
            let narrowest = columns.iter().map(|one| one.min).sum::<f32>();
            let widest = {
                let (mut by_percent, mut others, mut percents) = (0.0_f32, 0.0, 0.0);
                for one in &columns {
                    match one.percent {
                        Some(percent) => {
                            percents += percent;
                            if percent > 0.0 { by_percent = by_percent.max(one.max / percent); }
                        }
                        None => others += one.max,
                    }
                }
                if percents > 0.0 && percents < 1.0 { by_percent = by_percent.max(others / (1.0 - percents)); }
                // Beside a column that takes the whole, nothing is wide enough for the others, so the table takes all its room.
                if percents >= 1.0 && others > 0.0 { by_percent = by_percent.max(1_000_000.0); }
                by_percent.max(columns.iter().map(|one| one.max).sum())
            };
            let around = edges.width + gaps.width;
            let width = given.unwrap_or_else(|| match inputs.available_space.width {
                AvailableSpace::MinContent => narrowest + around,
                AvailableSpace::MaxContent => widest + around,
                AvailableSpace::Definite(room) => (widest + around).min(room),
            });
            share((clamp(width).max(for_captions) - around).max(narrowest), &columns)
        };
        let columns = snapped(columns);
        let width = (sum(&columns) + edges.width + gaps.width).max(for_captions).max(if count == 0 { given.map_or(edges.width, clamp) } else { 0.0 });

        let mut rows = self.rows(&columns, between);
        let high = inputs.known_dimensions.height.or(set.height).unwrap_or_default().min(most.height.unwrap_or(f32::INFINITY)).max(least.height.unwrap_or_default());
        self.fill(&mut rows, (high > 0.0).then(|| high - edges.height), between.height);
        let rows: Vec<f32> = rows.iter().map(|row| row.height).collect();
        let height = if rows.is_empty() { high.max(edges.height) } else { sum(&rows) + edges.height + gaps.height };
        (Sizes { columns, rows }, Size { width, height })
    }

    /// The grid's tracks, each as long as it was worked out.
    pub(super) fn set_tracks(&mut self, sizes: &Sizes) {
        let mut style = self.ctx.style.clone();
        let tracks = |all: &[f32]| all.iter().map(|one| { let track: taffy::TrackSizingFunction = style_helpers::length(*one); track }).collect::<Vec<_>>();
        style.grid_template_columns = tracks(&sizes.columns).into_iter().map(Into::into).collect();
        style.grid_template_rows = tracks(&sizes.rows).into_iter().map(Into::into).collect();
        self.style = Some(style);
    }
}
