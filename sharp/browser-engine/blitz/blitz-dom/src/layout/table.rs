use blitz_traits::node_id::NodeId;
use std::{range, sync::Arc};
use style::logical_geometry::WritingMode;
use style::properties::ComputedValues;
use stylo_taffy::CopyStyleGetters;

use atomic_refcell::AtomicRefCell;
use markup5ever::local_name;
use style::values::specified::box_::{DisplayInside, DisplayOutside};
use style::{
    Atom, computed_values::border_collapse::T as BorderCollapse,
    computed_values::table_layout::T as TableLayout, values::computed::BorderStyle,
};
use taffy::{
    CalcHandle, DetailedGridInfo, LayoutPartialTree as _, ResolveOrZero, TrackSizingFunction,
    style_helpers,
};

use crate::BaseDocument;
use crate::layout::LayoutPassState;

use super::damage::{CONSTRUCT_BOX, CONSTRUCT_DESCENDENT, CONSTRUCT_FC};
use super::resolve_calc_value;
use super::table_boxes::{is_at_home_in_group, is_at_home_in_row, is_at_home_in_table, with_strays_boxed};
use super::table_size::Column;
use crate::node::NodeKind;
use style::selector_parser::PseudoElement;
use thin_vec::ThinVec;

pub struct TableTreeWrapper<'a, 'doc> {
    pub(crate) doc: &'a mut LayoutPassState<'doc>,
    pub(crate) ctx: Arc<TableContext>,
    pub(crate) style: Option<taffy::Style<Atom>>,
    /// How high the captions above the grid are.
    pub(crate) top: f32,
}

impl TableTreeWrapper<'_, '_> {
    fn caption_input(width: taffy::AvailableSpace, known: Option<f32>, run_mode: taffy::RunMode) -> taffy::LayoutInput {
        taffy::LayoutInput {
            run_mode,
            sizing_mode: taffy::SizingMode::InherentSize,
            axis: taffy::RequestedAxis::Both,
            known_dimensions: taffy::Size { width: known, height: None },
            known_dimensions_are_definite: taffy::Size { width: true, height: true },
            parent_size: taffy::Size { width: known, height: None },
            available_space: taffy::Size { width, height: taffy::AvailableSpace::MaxContent },
            vertical_margins_are_collapsible: taffy::Line::FALSE,
        }
    }

    /// The narrowest that a caption can be, which its table is never narrower than.
    pub(super) fn caption_width(&mut self, caption: NodeId) -> f32 {
        use taffy::CoreStyle as _;
        let margin = self.doc.nodes[caption].layout_style().margin().resolve_or_zero(None, resolve_calc_value);
        let asked = Self::caption_input(taffy::AvailableSpace::MinContent, None, taffy::RunMode::ComputeSize);
        self.doc.compute_child_layout(crate::taffy_node_id(caption), asked).size.width + margin.horizontal_axis_sum()
    }

    /// Lays out the captions of a table that is as wide and as high as this, and says how high they are above and below it.
    pub(super) fn captions(&mut self, size: taffy::Size<f32>, run_mode: taffy::RunMode) -> (f32, f32) {
        use taffy::CoreStyle as _;
        let ctx = Arc::clone(&self.ctx);
        let (mut above, mut below) = (0.0, 0.0);
        let mut places = Vec::new();
        for &(caption, is_below) in &ctx.captions {
            let margin = self.doc.nodes[caption].layout_style().margin().resolve_or_zero(Some(size.width), resolve_calc_value);
            let width = (size.width - margin.horizontal_axis_sum()).max(0.0);
            let output = self.doc.compute_child_layout(crate::taffy_node_id(caption), Self::caption_input(taffy::AvailableSpace::Definite(width), Some(width), run_mode));
            let side = if is_below { &mut below } else { &mut above };
            places.push((caption, is_below, *side + margin.top, margin, output));
            *side += output_height(&places) + margin.vertical_axis_sum();
        }
        if run_mode == taffy::RunMode::PerformLayout {
            for (caption, is_below, top, margin, output) in places {
                let style = self.doc.nodes[caption].layout_style();
                let (padding, border) = (style.padding().resolve_or_zero(Some(size.width), resolve_calc_value), style.border().resolve_or_zero(Some(size.width), resolve_calc_value));
                drop(style);
                let layout = self.doc.nodes[caption].unrounded_layout_mut();
                *layout = taffy::Layout::with_order(0);
                (layout.size, layout.padding, layout.border, layout.margin) = (output.size, padding, border, margin);
                layout.location = taffy::Point { x: margin.left, y: top + if is_below { above + size.height } else { 0.0 } };
            }
            *ctx.around.borrow_mut() = (above, below);
        }
        (above, below)
    }
}

impl TableTreeWrapper<'_, '_> {
    /// Gives the rows, the columns and their groups the boxes that their tracks make, in the table.
    pub(super) fn place_parts(&mut self, table: NodeId) {
        let ctx = Arc::clone(&self.ctx);
        let info = ctx.computed_grid_info.borrow();
        let Some(info) = &*info else { return };
        let (columns, rows) = (&info.columns.positions, &info.rows.positions);
        let over = |tracks: &[taffy::Line<f32>]| tracks.iter().copied().reduce(|one, other| taffy::Line { start: one.start.min(other.start), end: one.end.max(other.end) });
        let (Some(across), Some(down)) = (over(columns), over(rows)) else { return };
        let mut put = |id: NodeId, x: taffy::Line<f32>, y: taffy::Line<f32>| {
            let mut layout = taffy::Layout::with_order(0);
            layout.location = taffy::Point { x: x.start, y: y.start + self.top };
            layout.size = taffy::Size { width: x.end - x.start, height: y.end - y.start };
            let node = &mut self.doc.nodes[id];
            node.layout_parent.set(Some(table));
            *node.unrounded_layout_mut() = layout;
            *node.final_layout_mut() = layout;
        };
        for (row, place) in ctx.rows.iter().zip(rows) {
            put(row.node_id, across, *place);
        }
        for (row, before) in &ctx.collapsed_rows {
            let at = rows.get(*before).map_or(down.end, |place| place.start);
            put(*row, across, taffy::Line { start: at, end: at });
        }
        for part in ctx.rows.chunk_by(|one, other| one.group == other.group) {
            let of_part = ctx.rows.iter().zip(rows).filter(|(row, _)| row.group == part[0].group).map(|(_, place)| *place).collect::<Vec<_>>();
            if let (Some(group), Some(place)) = (part[0].group, over(&of_part)) {
                put(group, across, place);
            }
        }
        for (same, part) in [(false, &ctx.columns), (true, &ctx.columns)] {
            let id_of = |column: &TableColumn| if same { column.group } else { Some(column.node_id) };
            for column in part {
                let of_part = part.iter().zip(columns).filter(|(other, _)| id_of(other) == id_of(column)).map(|(_, place)| *place).collect::<Vec<_>>();
                if let (Some(id), Some(place)) = (id_of(column), over(&of_part)) {
                    put(id, place, down);
                }
            }
        }
    }
}

fn output_height(places: &[(NodeId, bool, f32, taffy::Rect<f32>, taffy::LayoutOutput)]) -> f32 {
    places.last().map_or(0.0, |(.., output)| output.size.height)
}

// Deliberately not `Clone`: `style` may hold raw pointers into `calc_values`.
#[derive(Debug)]
pub struct TableContext {
    pub style: taffy::Style<Atom>,
    pub cells: Vec<TableCell>,
    /// Absolutely positioned descendants of the table's row groups and rows (and of the
    /// table itself). They take no part in the table grid.
    pub oof_children: Vec<(NodeId, taffy::Position)>,
    pub rows: Vec<TableRow>,
    pub columns: Vec<TableColumn>,
    pub computed_grid_info: AtomicRefCell<Option<DetailedGridInfo<Atom>>>,
    pub border_collapse: BorderCollapse,
    /// The lines between the cells of collapsed borders: those above each row and below the last, and those before each
    /// column and after the last.
    pub edges: [Vec<Vec<Option<TableLine>>>; 2],
    /// What the table's `<col>` elements ask for.
    pub(super) asked: Vec<Column>,
    /// The captions, and whether each stands below the table.
    pub(super) captions: Vec<(NodeId, bool)>,
    /// The rows that take no room, and which row each stands before.
    collapsed_rows: Vec<(NodeId, usize)>,
    /// How high the captions are above and below.
    pub around: AtomicRefCell<(f32, f32)>,
    /// The room between the table's border and its outermost cells.
    pub(super) outer: taffy::Size<f32>,
    pub(super) is_fixed: bool,
}

/// A line of collapsed borders: how wide it is, and whose border it is, with the side of that one.
#[derive(Debug, Clone, Copy)]
pub struct TableLine {
    pub width: f32,
    pub node_id: NodeId,
    pub side: usize,
}

#[derive(Debug, Clone)]
pub struct TableCell {
    // kind: TableItemKind,
    pub node_id: NodeId,
    /// Index (into `TableContext::rows`) of the row the cell originates in
    pub row: u16,
    /// Index of the column the cell originates in
    pub column: u16,
    pub(super) colspan: u16,
    pub(super) rowspan: u16,
    /// The size that the cell was given, and its least and greatest width.
    pub(super) own: taffy::Size<taffy::Dimension>,
    pub(super) least: taffy::Dimension,
    pub(super) most: taffy::Dimension,
    pub(super) style: taffy::Style<Atom>,
}

impl TableCell {
    pub(super) fn sides(&self) -> taffy::Rect<f32> {
        self.style.padding.resolve_or_zero(None, resolve_calc_value) + self.style.border.resolve_or_zero(None, resolve_calc_value)
    }

    pub(super) fn percent(&self) -> Option<f32> {
        (self.own.width.tag() == taffy::CompactLength::PERCENT_TAG).then(|| self.own.width.value())
    }

    pub(super) fn over_columns(&self, count: usize) -> (usize, usize) {
        ((self.column as usize).min(count), (self.column as usize + self.colspan as usize).min(count))
    }

    pub(super) fn over_rows(&self, count: usize) -> (usize, usize) {
        ((self.row as usize).min(count), (self.row as usize + self.rowspan as usize).min(count))
    }
}

/// Tracks the current column position while walking the table's cells, so that
/// cells are assigned the same columns Taffy's dense auto-placement will give them
/// (skipping columns still occupied by rowspan cells from earlier rows).
#[derive(Debug, Default)]
struct ColumnCursor {
    /// The column the next cell in the current row will be placed in
    col: u16,
    /// The total number of columns seen so far
    num_columns: u16,
    /// For each column, the number of rows, with this one, that a rowspan cell occupies it in
    rowspans: Vec<u16>,
}

impl ColumnCursor {
    /// A cell reaches no further than the end of its row group.
    fn start_group(&mut self) {
        self.rowspans.fill(0);
    }

    fn start_row(&mut self) {
        self.col = 0;
        for remaining in self.rowspans.iter_mut() {
            *remaining = remaining.saturating_sub(1);
        }
    }

    /// Advance past occupied columns, returning the column of the next cell
    fn next_free(&mut self) -> u16 {
        while self.rowspans.get(self.col as usize).is_some_and(|r| *r > 0) {
            self.col += 1;
        }
        self.col
    }

    fn place(&mut self, colspan: u16, rowspan: u16) {
        let end = self.col + colspan;
        if self.rowspans.len() < end as usize {
            self.rowspans.resize(end as usize, 0);
        }
        for remaining in &mut self.rowspans[self.col as usize..end as usize] {
            *remaining = (*remaining).max(rowspan);
        }
        self.col = end;
        self.num_columns = self.num_columns.max(end);
    }
}

#[derive(Debug, Clone)]
pub struct TableColumn {
    pub node_id: NodeId,
    /// The column group (if any) that contains the column
    pub group: Option<NodeId>,
}

#[derive(Debug, Clone)]
pub struct TableRow {
    // kind: TableItemKind,
    pub node_id: NodeId,
    /// The row group (if any) that contains the row
    pub group: Option<NodeId>,
    /// The height the row was given, as a length or as a part of the whole.
    pub height: Option<f32>,
    pub percent: Option<f32>,
    /// The height its row group was given, and whether that is a body of the table.
    pub group_height: Option<f32>,
    pub is_body: bool,
    /// Whether it takes no room, with `visibility: collapse`.
    is_collapsed: bool,
}

/// The used width of one border side: border widths are not adjusted for
/// border-style in computed styles, so a border with `none`/`hidden` style
/// must be treated as zero-width.
/// The writing mode the table's grid runs in (the table's own)
#[cfg_attr(not(feature = "writing-mode"), allow(unused_variables))]
fn table_wm(doc: &BaseDocument, table_root_node_id: NodeId) -> WritingMode {
    #[cfg(feature = "writing-mode")]
    {
        if doc.try_root_element().map(|root| root.id) == Some(table_root_node_id) {
            doc.root_layout_wm(table_root_node_id)
        } else {
            doc.nodes[table_root_node_id].writing_mode()
        }
    }
    #[cfg(not(feature = "writing-mode"))]
    {
        WritingMode::empty()
    }
}

/// Convert a table part's style into the table's writing mode
fn table_taffy_style(style: &ComputedValues, table_wm: WritingMode) -> taffy::Style<Atom> {
    stylo_taffy::to_taffy_style_in(style, table_wm)
}

fn side_width(width: app_units::Au, style: BorderStyle) -> f32 {
    if style.none_or_hidden() {
        0.0
    } else {
        width.to_f32_px()
    }
}

pub(crate) fn build_table_context(
    doc: &mut BaseDocument,
    table_root_node_id: NodeId,
    made: &mut ThinVec<NodeId>,
) -> (TableContext, Vec<NodeId>) {
    let mut cells: Vec<TableCell> = Vec::new();
    let mut oof_children: Vec<(NodeId, taffy::Position)> = Vec::new();
    let mut rows: Vec<TableRow> = Vec::new();
    let mut row = 0u16;
    let mut cursor = ColumnCursor::default();

    let wm = table_wm(doc, table_root_node_id);
    let root_node = &mut doc.nodes[table_root_node_id];

    let own_children = std::mem::take(&mut root_node.children);
    let boxed = with_strays_boxed(doc, table_root_node_id, &own_children, is_at_home_in_table, &PseudoElement::ServoAnonymousTableRow, made);
    let children = boxed.unwrap_or_else(|| own_children.clone());
    let root_node = &mut doc.nodes[table_root_node_id];

    let Some(stylo_styles) = root_node.primary_styles() else {
        panic!("Ignoring table because it has no styles");
    };

    let mut style = table_taffy_style(&stylo_styles, wm);
    style.item_is_table = true;
    style.grid_auto_columns = Vec::new();
    style.grid_auto_rows = Vec::new();

    // The fixed table layout algorithm only applies when the table has a non-auto width
    let is_fixed = match stylo_styles.clone_table_layout() {
        TableLayout::Fixed => !style.size.width.is_auto(),
        TableLayout::Auto => false,
    };

    let border_collapse = stylo_styles.clone_border_collapse();
    let border_spacing = stylo_styles.clone_border_spacing().0;

    drop(stylo_styles);

    let mut columns: Vec<TableColumn> = Vec::new();
    let mut column_sizes: Vec<taffy::TrackSizingFunction> = Vec::new();
    for child_id in children.iter().copied() {
        collect_columns(doc, child_id, wm, &mut columns, &mut column_sizes);
    }
    let mut asked: Vec<Column> = column_sizes
        .iter()
        .map(|size| {
            let (own, least) = (size.max.into_raw(), size.min.into_raw());
            let least = if least.tag() == taffy::CompactLength::LENGTH_TAG && own.tag() != taffy::CompactLength::LENGTH_TAG { least.value() } else { 0.0 };
            match own.tag() {
                taffy::CompactLength::LENGTH_TAG => Column { min: 0.0, max: own.value(), percent: None, is_fixed: true },
                taffy::CompactLength::PERCENT_TAG => Column { min: least, max: least, percent: Some(own.value()), is_fixed: false },
                _ => Column { min: least, max: least, ..Column::default() },
            }
        })
        .collect();
    let mut captions = Vec::new();
    for child_id in children.iter().copied() {
        let Some(styles) = doc.nodes[child_id].primary_styles() else { continue };
        if matches!(styles.clone_display().outside(), DisplayOutside::TableCaption) {
            captions.push((child_id, matches!(styles.slow_clone_caption_side(), style::computed_values::caption_side::T::Bottom)));
        }
    }
    // Header row groups are laid out before other rows, and footer row groups after
    let row_group_order = |doc: &BaseDocument, child_id: NodeId| -> u8 {
        let display = doc.nodes[child_id]
            .primary_styles()
            .map(|s| s.clone_display());
        match display.map(|d| d.inside()) {
            Some(DisplayInside::TableHeaderGroup) => 0,
            Some(DisplayInside::TableFooterGroup) => 2,
            _ => 1,
        }
    };
    for order in 0..3 {
        for child_id in children.iter().copied() {
            if row_group_order(doc, child_id) != order {
                continue;
            }
            collect_table_cells(
                doc,
                child_id,
                wm,
                &mut row,
                &mut cursor,
                &mut cells,
                &mut oof_children,
                &mut rows,
                made,
            );
        }
    }
    // A column that no cell starts in, and that was given no width, is none of its own.
    let is_taken = |at: usize| is_fixed || column_sizes.get(at).is_some_and(|size| !size.max.is_auto() || !size.min.is_auto()) || cells.iter().any(|cell| cell.column as usize == at);
    let taken: Vec<bool> = (0..(cursor.num_columns as usize).max(column_sizes.len())).map(is_taken).collect();
    let mut at = taken.iter().chain(std::iter::repeat(&false));
    columns.retain(|_| at.next() == Some(&true));
    let mut at = taken.iter().chain(std::iter::repeat(&false));
    asked.retain(|_| at.next() == Some(&true));
    let kept = |taken: &[bool], from: u16, span: u16| -> (u16, u16) {
        let count = |taken: &[bool]| taken.iter().filter(|is| **is).count() as u16;
        let (from, to) = ((from as usize).min(taken.len()), (from as usize + span as usize).min(taken.len()));
        (count(&taken[..from]), count(&taken[from..to]))
    };
    let num_columns = kept(&taken, 0, u16::MAX).0 + kept(&taken, 0, u16::MAX).1;
    let shown: Vec<bool> = rows.iter().map(|row| !row.is_collapsed).collect();
    let mut collapsed_rows: Vec<(NodeId, usize)> = rows.iter().enumerate().filter(|(_, row)| row.is_collapsed).map(|(at, row)| (row.node_id, kept(&shown, at as u16, 1).0 as usize)).collect();
    cells.retain(|cell| {
        if !shown[cell.row as usize] {
            collapsed_rows.push((cell.node_id, kept(&shown, cell.row, 1).0 as usize));
        }
        shown[cell.row as usize]
    });
    for cell in &mut cells {
        let group = rows[cell.row as usize].group;
        let left = rows[cell.row as usize..].iter().take_while(|row| row.group == group).count() as u16;
        (cell.row, cell.rowspan) = kept(&shown, cell.row, cell.rowspan.min(left));
        (cell.column, cell.colspan) = kept(&taken, cell.column, cell.colspan);
        let line = |from: u16, span: u16| taffy::Line { start: style_helpers::line(from as i16 + 1), end: style_helpers::span(span) };
        cell.style.grid_column = line(cell.column, cell.colspan);
        cell.style.grid_row = line(cell.row, cell.rowspan);
    }
    rows.retain(|row| !row.is_collapsed);
    style.grid_template_columns = vec![style_helpers::auto(); num_columns as usize];
    style.grid_template_rows = vec![style_helpers::auto(); rows.len()];

    let mut outer = taffy::Size::ZERO;
    let mut edges = [Vec::new(), Vec::new()];
    doc.nodes[table_root_node_id].collapsed_border.set(None);
    cells.iter().for_each(|cell| doc.nodes[cell.node_id].collapsed_border.set(None));
    style.gap = match border_collapse {
        BorderCollapse::Separate => {
            // In the separated borders model, `border-spacing` also applies between
            // the table border and the outermost cells, in addition to between cells.
            let spacing_x = border_spacing.width.px();
            let spacing_y = border_spacing.height.px();
            outer = taffy::Size { width: spacing_x, height: spacing_y };
            let padding = style.padding.resolve_or_zero(None, resolve_calc_value);
            style.padding = taffy::Rect {
                left: style_helpers::length(padding.left + spacing_x),
                right: style_helpers::length(padding.right + spacing_x),
                top: style_helpers::length(padding.top + spacing_y),
                bottom: style_helpers::length(padding.bottom + spacing_y),
            };
            taffy::Size {
                width: style_helpers::length(spacing_x),
                height: style_helpers::length(spacing_y),
            }
        }
        BorderCollapse::Collapse => {
            let count = (rows.len(), num_columns as usize);
            edges = collapsed(doc, table_root_node_id, &rows, &columns, &cells, count);
            let [across, down] = &edges;
            let widest = |all: &mut dyn Iterator<Item = &Option<TableLine>>| all.flatten().fold(0.0_f32, |most, edge| most.max(edge.width)) / 2.0;
            for cell in &mut cells {
                let ((top, bottom), (left, right)) = (cell.over_rows(count.0), cell.over_columns(count.1));
                let half = [
                    widest(&mut across[top][left..right].iter()),
                    widest(&mut down[top..bottom].iter().map(|row| &row[right])),
                    widest(&mut across[bottom][left..right].iter()),
                    widest(&mut down[top..bottom].iter().map(|row| &row[left])),
                ];
                doc.nodes[cell.node_id].collapsed_border.set(Some(half));
                cell.style.border = sides_of(half);
            }
            style.padding = taffy::Rect::ZERO.map(style_helpers::length);
            let half = [
                widest(&mut across[0].iter()),
                widest(&mut down.iter().filter_map(|row| row.last())),
                widest(&mut across[count.0].iter()),
                widest(&mut down.iter().filter_map(|row| row.first())),
            ];
            doc.nodes[table_root_node_id].collapsed_border.set(Some(half));
            style.border = sides_of(half);
            taffy::Size::ZERO.map(style_helpers::length)
        }
    };

    let layout_children = cells
        .iter()
        .map(|cell| cell.node_id)
        .chain(oof_children.iter().map(|(node_id, _)| *node_id))
        .chain(captions.iter().map(|(node_id, _)| *node_id))
        .collect();
    let root_node = &mut doc.nodes[table_root_node_id];
    root_node.children = own_children;

    (
        TableContext {
            style,
            cells,
            oof_children,
            rows,
            columns,
            computed_grid_info: AtomicRefCell::new(None),
            border_collapse,
            edges,
            asked,
            captions,
            collapsed_rows,
            around: AtomicRefCell::new((0.0, 0.0)),
            outer,
            is_fixed,
        },
        layout_children,
    )
}

fn sides_of([top, right, bottom, left]: [f32; 4]) -> taffy::Rect<taffy::LengthPercentage> {
    taffy::Rect { left, right, top, bottom }.map(style_helpers::length)
}

/// Who wins each line between the cells, as CSS 2.1 17.6.2 has it: one that is hidden, then the widest, then the style that
/// shows most, and then the innermost.
fn collapsed(doc: &BaseDocument, table: NodeId, rows: &[TableRow], columns: &[TableColumn], cells: &[TableCell], (height, width): (usize, usize)) -> [Vec<Vec<Option<TableLine>>>; 2] {
    type Line = Option<(u8, TableLine)>;
    const HIDDEN: u8 = u8::MAX;
    let borders = |node_id: NodeId| -> [Line; 4] {
        let Some(styles) = doc.nodes[node_id].primary_styles() else { return [None; 4] };
        let all = styles.get_border();
        let sides = [
            (all.border_top_style, all.border_top_width.0),
            (all.border_right_style, all.border_right_width.0),
            (all.border_bottom_style, all.border_bottom_width.0),
            (all.border_left_style, all.border_left_width.0),
        ];
        let mut side = 0;
        sides.map(|(style, width)| {
            let edge = TableLine { width: side_width(width, style), node_id, side };
            side += 1;
            let rank = match style {
                BorderStyle::None => return None,
                BorderStyle::Hidden => HIDDEN,
                BorderStyle::Double => 8,
                BorderStyle::Solid => 7,
                BorderStyle::Dashed => 6,
                BorderStyle::Dotted => 5,
                BorderStyle::Ridge => 4,
                BorderStyle::Outset => 3,
                BorderStyle::Groove => 2,
                BorderStyle::Inset => 1,
            };
            Some((rank, edge))
        })
    };
    let (mut across, mut down): (Vec<Vec<Line>>, Vec<Vec<Line>>) = (vec![vec![None; width]; height + 1], vec![vec![None; width + 1]; height]);
    let put = |place: &mut Line, new: Line| {
        let Some((rank, edge)) = new else { return };
        let wins = match place {
            None => true,
            Some((HIDDEN, _)) => false,
            Some((old, held)) => rank == HIDDEN || edge.width > held.width || edge.width == held.width && rank > *old,
        };
        if wins {
            *place = new;
        }
    };
    // Nothing is drawn inside a cell that lies over more rows or columns.
    let (mut inside_across, mut inside_down) = (vec![vec![false; width]; height + 1], vec![vec![false; width + 1]; height]);
    let mut around = |node_id: NodeId, (top, bottom): (usize, usize), (left, right): (usize, usize)| {
        let [above, after, below, before] = borders(node_id);
        for column in left..right {
            put(&mut across[top][column], above);
            put(&mut across[bottom][column], below);
        }
        for row in top..bottom {
            put(&mut down[row][left], before);
            put(&mut down[row][right], after);
        }
    };
    for cell in cells {
        let ((top, bottom), (left, right)) = (cell.over_rows(height), cell.over_columns(width));
        around(cell.node_id, (top, bottom), (left, right));
        for column in left..right {
            (top + 1..bottom).for_each(|row| inside_across[row][column] = true);
        }
        for row in top..bottom {
            (left + 1..right).for_each(|column| inside_down[row][column] = true);
        }
    }
    for (at, row) in rows.iter().enumerate() {
        around(row.node_id, (at, at + 1), (0, width));
    }
    let mut from = 0;
    while from < height {
        let to = (from..height).find(|at| rows[*at].group != rows[from].group).unwrap_or(height);
        if let Some(group) = rows[from].group {
            around(group, (from, to), (0, width));
        }
        from = to;
    }
    for (at, column) in columns.iter().enumerate().take(width) {
        around(column.node_id, (0, height), (at, at + 1));
    }
    around(table, (0, height), (0, width));
    let shown = |lines: Vec<Vec<Line>>, inside: Vec<Vec<bool>>| -> Vec<Vec<Option<TableLine>>> {
        let pick = |(line, inside): (Line, bool)| line.filter(|(rank, _)| *rank != HIDDEN && !inside).map(|(_, edge)| edge);
        lines.into_iter().zip(inside).map(|(lines, inside)| lines.into_iter().zip(inside).map(pick).collect()).collect()
    };
    [shown(across, inside_across), shown(down, inside_down)]
}

/// Collect `<col>` elements (and `display: table-column` elements) along with their
/// widths, which take precedence over cell widths in the fixed table layout algorithm.
/// Columns without a specified width are recorded as `auto`.
/// Takes up the columns of one `<col>`, or of a `<colgroup>` that has none.
fn collect_column(node: &crate::Node, wm: WritingMode, columns: &mut Vec<TableColumn>, column_sizes: &mut Vec<TrackSizingFunction>) {
    let style = table_taffy_style(&node.primary_styles().unwrap(), wm);
    let span: u16 = node
        .attr(local_name!("span"))
        .and_then(|val| val.parse::<u16>().ok())
        .map(|v| v.max(1))
        .unwrap_or(1);
    let column: TrackSizingFunction = match style.size.width.tag() {
        taffy::CompactLength::LENGTH_TAG => {
            // A definite `max-width` clamps the column width; a zero width is treated as auto
            let mut width = style.size.width.value();
            if style.max_size.width.into_raw().tag() == taffy::CompactLength::LENGTH_TAG {
                width = width.min(style.max_size.width.into_raw().value());
            }
            if width > 0.0 {
                style_helpers::length(width)
            } else {
                style_helpers::auto()
            }
        }
        taffy::CompactLength::PERCENT_TAG => {
            style_helpers::percent(style.size.width.value())
        }
        // Browsers treat calc() widths on columns as auto
        _ => style_helpers::auto(),
    };
    // A definite `min-width` on a column acts as a floor on its width
    let column = match style.min_size.width.into_raw().tag() {
        taffy::CompactLength::LENGTH_TAG if column.max.is_auto() => style_helpers::minmax(
            style_helpers::length(style.min_size.width.into_raw().value()),
            style_helpers::auto(),
        ),
        _ => column,
    };
    for _ in 0..span {
        columns.push(TableColumn {
            node_id: node.id,
            group: None,
        });
        column_sizes.push(column);
    }
}

fn collect_columns(
    doc: &mut BaseDocument,
    node_id: NodeId,
    wm: WritingMode,
    columns: &mut Vec<TableColumn>,
    column_sizes: &mut Vec<TrackSizingFunction>,
) {
    let node = &doc.nodes[node_id];
    if !node.is_element() {
        return;
    }
    let Some(display) = node.display_in_place() else {
        return;
    };

    match display.inside() {
        DisplayInside::TableColumnGroup => {
            let first_column = columns.len();
            let children = std::mem::take(&mut doc.nodes[node_id].children);
            for child_id in children.iter().copied() {
                collect_columns(doc, child_id, wm, columns, column_sizes);
            }
            doc.nodes[node_id].children = children;
            if columns.len() == first_column {
                collect_column(&doc.nodes[node_id], wm, columns, column_sizes);
            }
            for column in &mut columns[first_column..] {
                column.group.get_or_insert(node_id);
            }
        }
        DisplayInside::TableColumn => collect_column(node, wm, columns, column_sizes),
        _ => {}
    }
}

fn length_of(size: taffy::Dimension) -> Option<f32> {
    (size.tag() == taffy::CompactLength::LENGTH_TAG).then(|| size.value())
}

#[allow(clippy::too_many_arguments)]
fn collect_table_cells(
    doc: &mut BaseDocument,
    node_id: NodeId,
    wm: WritingMode,
    row: &mut u16,
    cursor: &mut ColumnCursor,
    cells: &mut Vec<TableCell>,
    oof_children: &mut Vec<(NodeId, taffy::Position)>,
    rows: &mut Vec<TableRow>,
    made: &mut ThinVec<NodeId>,
) {
    let node = &mut doc.nodes[node_id];

    if !node.is_element() && node.data.kind() != NodeKind::AnonymousBlock {
        return;
    }

    let Some(display) = node.display_in_place() else {
        #[cfg(feature = "tracing")]
        tracing::info!("Ignoring table descendent because it has no styles");
        return;
    };

    if display.outside() == DisplayOutside::None {
        node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
        return;
    }

    // Absolutely positioned boxes are out-of-flow: they are laid out by their containing
    // block rather than as part of the table grid.
    let position = node.primary_styles().unwrap().clone_position();
    if position.is_absolutely_positioned() {
        oof_children.push((node_id, stylo_taffy::convert::position(position)));
        return;
    }

    match display.inside() {
        DisplayInside::TableRowGroup
        | DisplayInside::TableHeaderGroup
        | DisplayInside::TableFooterGroup
        | DisplayInside::Contents => {
            let first_row = rows.len();
            if display.inside() != DisplayInside::Contents {
                cursor.start_group();
            }
            let children = std::mem::take(&mut doc.nodes[node_id].children);
            let boxed = if display.inside() == DisplayInside::Contents { None } else {
                with_strays_boxed(doc, node_id, &children, is_at_home_in_group, &PseudoElement::ServoAnonymousTableRow, made)
            };
            for child_id in boxed.as_ref().unwrap_or(&children).iter().copied() {
                doc.nodes[child_id]
                    .remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
                collect_table_cells(
                    doc,
                    child_id,
                    wm,
                    row,
                    cursor,
                    cells,
                    oof_children,
                    rows,
                    made,
                );
            }
            doc.nodes[node_id].children = children;
            if display.inside() != DisplayInside::Contents {
                let height = doc.nodes[node_id].primary_styles().and_then(|style| length_of(stylo_taffy::convert::dimension(style.get_height())));
                for row in &mut rows[first_row..] {
                    row.group.get_or_insert(node_id);
                    row.group_height = height;
                    row.is_body = display.inside() == DisplayInside::TableRowGroup;
                }
                cursor.start_group();
            }
        }
        DisplayInside::TableRow => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            *row += 1;
            cursor.start_row();

            let height = node.primary_styles().map(|style| stylo_taffy::convert::dimension(style.get_height()));
            rows.push(TableRow {
                node_id,
                group: None,
                height: height.and_then(length_of),
                percent: height.filter(|height| height.tag() == taffy::CompactLength::PERCENT_TAG).map(|height| height.value()),
                group_height: None,
                is_body: true,
                is_collapsed: node.primary_styles().is_some_and(|style| style.clone_visibility() == style::computed_values::visibility::T::Collapse),
            });

            let children = std::mem::take(&mut doc.nodes[node_id].children);
            let boxed = with_strays_boxed(doc, node_id, &children, is_at_home_in_row, &PseudoElement::ServoAnonymousTableCell, made);
            for child_id in boxed.as_ref().unwrap_or(&children).iter().copied() {
                collect_table_cells(
                    doc,
                    child_id,
                    wm,
                    row,
                    cursor,
                    cells,
                    oof_children,
                    rows,
                    made,
                );
            }
            doc.nodes[node_id].children = children;
        }
        DisplayInside::TableCell => {
            // node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            let stylo_style = &node.primary_styles().unwrap();
            let colspan: u16 = node
                .attr(local_name!("colspan"))
                .and_then(|val| val.parse::<u16>().ok())
                .filter(|span| *span > 0)
                .unwrap_or(1)
                .min(1000);
            let rowspan: u16 = node
                .attr(local_name!("rowspan"))
                .and_then(|val| val.parse::<u16>().ok())
                // None at all means every row that is left.
                .map(|span| if span == 0 { u16::MAX } else { span })
                .unwrap_or(1);
            let mut style = table_taffy_style(stylo_style, wm);
            let col = cursor.next_free();

            // The margin properties do not apply to table-internal elements
            style.margin = taffy::Rect::ZERO.map(style_helpers::length);

            // The tracks are as large as the cell asked for, and it fills them.
            let (own, least, most) = (style.size, style.min_size.width.into(), style.max_size.width.into());
            style.size = taffy::Size::auto();
            style.min_size = taffy::Size { width: style_helpers::length(0.0), height: style_helpers::length(0.0) };
            style.max_size = taffy::Size::auto();
            cells.push(TableCell {
                colspan,
                rowspan,
                own,
                least,
                most,
                node_id,
                row: row.saturating_sub(1),
                column: col,
                style,
            });

            cursor.place(colspan, rowspan);
        }
        DisplayInside::Flow
        | DisplayInside::FlowRoot
        | DisplayInside::Flex
        | DisplayInside::Grid
        | DisplayInside::GridLanes
        | DisplayInside::Ruby
        | DisplayInside::RubyBase
        | DisplayInside::RubyBaseContainer
        | DisplayInside::RubyText
        | DisplayInside::RubyTextContainer
        | DisplayInside::WebkitBox => {
            // A caption is laid out beside the grid.
            if display.outside() != DisplayOutside::TableCaption {
                node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            }
        }
        DisplayInside::TableColumnGroup | DisplayInside::TableColumn | DisplayInside::Table => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            //Ignore
        }
        DisplayInside::Math => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            // Ignore unsupported MathML layout.
        }
        DisplayInside::None => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            // Ignore
        }
    }
}

pub struct RangeIter(range::RangeIter<usize>);

impl Iterator for RangeIter {
    type Item = taffy::NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(taffy::NodeId::from)
    }
}

impl taffy::TraversePartialTree for TableTreeWrapper<'_, '_> {
    type ChildIter<'a>
        = RangeIter
    where
        Self: 'a;

    #[inline(always)]
    fn child_ids(&self, _node_id: taffy::NodeId) -> Self::ChildIter<'_> {
        RangeIter(range::Range::from(0..self.ctx.cells.len()).into_iter())
    }

    #[inline(always)]
    fn child_count(&self, _node_id: taffy::NodeId) -> usize {
        self.ctx.cells.len()
    }

    #[inline(always)]
    fn get_child_id(&self, _node_id: taffy::NodeId, index: usize) -> taffy::NodeId {
        index.into()
    }
}
impl taffy::TraverseTree for TableTreeWrapper<'_, '_> {}

impl taffy::LayoutPartialTree for TableTreeWrapper<'_, '_> {
    type CoreContainerStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    type CustomIdent = Atom;

    fn get_core_container_style(&self, _node_id: taffy::NodeId) -> &taffy::Style<Atom> {
        self.style.as_ref().unwrap_or(&self.ctx.style)
    }

    fn resolve_calc_value(&self, calc: CalcHandle, parent_size: f32) -> f32 {
        resolve_calc_value(calc, parent_size)
    }

    fn set_unrounded_layout(&mut self, node_id: taffy::NodeId, layout: &taffy::Layout) {
        let node_id = crate::taffy_node_id(self.ctx.cells[usize::from(node_id)].node_id);
        let mut layout = layout.clone();
        layout.location.y += self.top;
        self.doc.set_unrounded_layout(node_id, &layout)
    }

    fn compute_child_layout(
        &mut self,
        node_id: taffy::NodeId,
        inputs: taffy::tree::LayoutInput,
    ) -> taffy::LayoutOutput {
        let cell = &self.ctx.cells[usize::from(node_id)];
        let node_id = crate::taffy_node_id(cell.node_id);
        self.doc.compute_child_layout(node_id, inputs)
    }
}

impl taffy::LayoutGridContainer for TableTreeWrapper<'_, '_> {
    type GridContainerStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    type GridItemStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    fn get_grid_container_style(&self, node_id: taffy::NodeId) -> Self::GridContainerStyle<'_> {
        self.get_core_container_style(node_id)
    }

    fn get_grid_child_style(&self, child_node_id: taffy::NodeId) -> Self::GridItemStyle<'_> {
        &self.ctx.cells[usize::from(child_node_id)].style
    }

    fn set_detailed_grid_info(
        &mut self,
        _node_id: taffy::NodeId,
        detailed_grid_info: DetailedGridInfo<Atom>,
    ) {
        *self.ctx.computed_grid_info.borrow_mut() = Some(detailed_grid_info);
    }
}
