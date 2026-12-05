//! The DXF reader: file text in, geometry out.

use std::collections::HashMap;

use glam::{DMat4, DVec2, DVec3};

use crate::error::RaygeoResult;
use crate::formats::dxf::entity::{Block, Entity, Insert};
use crate::formats::dxf::entity_parser::{
    parse_records, record_type, SectionContent,
};
use crate::formats::dxf::geometry_builder::append_shape;
use crate::formats::dxf::group_code::{find, split_records, tokenize, Item};
use crate::formats::dxf::shapes::transform_shape;
use crate::formats::dxf::text::{parse_styles, TextStyle};
use crate::geo::geometry::Geometry;
use crate::geo::read_output::ReadOutput;
use crate::geo::types::Rect;

/// The layer name reported for drawings with no layer structure.
pub const DEFAULT_LAYER: &str = "0";

/// How deep block insertions may nest before the reader stops.
const MAX_BLOCK_DEPTH: usize = 32;

/// One `INSERT`, with the block content it places resolved into world
/// space.
#[derive(Clone, Debug)]
pub struct InsertOutput {
    /// The name of the inserted block.
    pub block_name: String,
    /// The layer the `INSERT` itself is on, after layer-0 inheritance.
    pub layer: String,
    /// The transform mapping the block's local coordinates to world
    /// space.
    pub transform: DMat4,
    /// The block's geometry, grouped by layer, in world space.
    ///
    /// An insertion of a block that is not defined has no layers. The
    /// entry is still reported, with the reason in the output's issues.
    pub layers: Vec<(String, Geometry)>,
}

/// The flattened result plus the block structure that produced it.
#[derive(Clone, Debug)]
pub struct StructuredOutput {
    /// The same result [`read`] returns, with every `INSERT` flattened.
    pub output: ReadOutput,
    /// One entry per `INSERT` in the ENTITIES section, in document
    /// order.
    ///
    /// Insertions nested inside a block are resolved into the entry of
    /// the insertion that placed that block, so the entries do not
    /// overlap.
    pub inserts: Vec<InsertOutput>,
    /// Geometry of entities that are not part of any `INSERT`, grouped
    /// by layer, in world space.
    pub standalone_layers: Vec<(String, Geometry)>,
}

/// One `INSERT` with the structure of the block it places kept intact.
#[derive(Clone, Debug)]
pub struct InsertNode {
    /// The name of the inserted block.
    pub block_name: String,
    /// The layer the `INSERT` itself is on, after layer-0 inheritance.
    pub layer: String,
    /// The transform placing the insertion, composed with the insertions
    /// above it. The block's base point is not subtracted.
    pub transform: DMat4,
    /// The entities the block draws itself, grouped by layer, in world
    /// space. What the insertions inside the block draw is reported in
    /// `children` instead, so nothing is reported twice.
    ///
    /// An insertion of a block that cannot be expanded has no layers and
    /// no children. The entry is still reported, with the reason in the
    /// output's issues.
    pub layers: Vec<(String, Geometry)>,
    /// The insertions the block contains, in block order.
    pub children: Vec<InsertNode>,
}

/// The flattened result plus the block tree that produced it.
#[derive(Clone, Debug)]
pub struct InsertTreeOutput {
    /// The same result [`read`] returns, with every `INSERT` flattened.
    pub output: ReadOutput,
    /// One entry per `INSERT` in the ENTITIES section, in document order,
    /// each keeping the insertions its block contains.
    pub inserts: Vec<InsertNode>,
    /// Geometry of entities that are not part of any `INSERT`, grouped
    /// by layer, in world space.
    pub standalone_layers: Vec<(String, Geometry)>,
}

/// What the reader learned that is not geometry.
#[derive(Clone, Debug, Default)]
pub struct DxfHeader {
    /// The `$INSUNITS` value, or `0` when the file does not state units.
    pub insunits: i64,
    /// The CAD application's format marker, from `$ACADVER`.
    pub acad_version: String,
    /// The declared drawing extents, when present.
    pub extents: Option<Rect>,
}

/// The scale assumed for a drawing that states no units.
pub const DEFAULT_UNITS_TO_MM: f64 = 1000.0;

/// Converts a `$INSUNITS` code to the factor that brings a coordinate to
/// millimetres.
///
/// Returns `None` for unitless drawings (`0`) and for codes raygeo does
/// not know, so the caller can decide on a default.
///
/// A drawing with no `$INSUNITS` at all is treated as metres, which is
/// the default AutoCAD and other writers assume. Resolving it as
/// millimetres would shrink such files by a factor of a thousand.
pub fn insunits_to_mm(insunits: i64) -> Option<f64> {
    match insunits {
        1 => Some(25.4),
        2 => Some(304.8),
        3 => Some(1_609_344.0),
        4 => Some(1.0),
        5 => Some(10.0),
        6 => Some(1000.0),
        7 => Some(1_000_000.0),
        8 => Some(25.4e-6),
        9 => Some(25.4e-3),
        10 => Some(914.4),
        11 => Some(1e-7),
        12 => Some(1e-6),
        13 => Some(1e-3),
        14 => Some(100.0),
        _ => None,
    }
}

/// The unit conversion to use for the document.
///
/// A file with no HEADER section at all was written by something that
/// omits units entirely, and those drawings are conventionally in
/// metres. A file that has a header but leaves `$INSUNITS` out is read
/// as its native units.
fn resolved_units_to_mm(header: &DxfHeader, has_header_section: bool) -> f64 {
    match insunits_to_mm(header.insunits) {
        Some(scale) => scale,
        None if !has_header_section => DEFAULT_UNITS_TO_MM,
        None => 1.0,
    }
}

/// Reads a DXF document.
///
/// Returns the geometry grouped by layer, in native drawing units, Y up.
/// Content the reader cannot represent is listed in the output's issues
/// rather than failing the whole document, so a partly unreadable file
/// still imports.
pub fn read(data: &str) -> RaygeoResult<ReadOutput> {
    read_impl(data, Structure::None).map(|read| read.output)
}

/// Reads a DXF document, keeping each block insertion apart.
///
/// The returned output is the same flattening [`read`] performs. In
/// addition, every `INSERT` is reported with its block name, layer,
/// block-to-world transform and per-layer geometry, and the content
/// outside blocks is reported separately. This lets a caller treat a
/// block as one unit instead of merging it into the layers.
pub fn read_with_inserts(data: &str) -> RaygeoResult<StructuredOutput> {
    let read = read_impl(data, Structure::Flat)?;
    Ok(StructuredOutput {
        output: read.output,
        inserts: read
            .inserts
            .into_iter()
            .map(InsertOutput::from_node)
            .collect(),
        standalone_layers: read.standalone_layers,
    })
}

/// Reads a DXF document, keeping the nesting of its block insertions.
///
/// The returned output is the same flattening [`read`] performs. In
/// addition, every `INSERT` in the ENTITIES section is reported with the
/// entities its block draws itself and, in turn, the insertions the block
/// contains, so a caller can keep nested blocks as nested units. The
/// content outside blocks is reported separately.
pub fn read_with_insert_tree(data: &str) -> RaygeoResult<InsertTreeOutput> {
    let read = read_impl(data, Structure::Tree)?;
    Ok(InsertTreeOutput {
        output: read.output,
        inserts: read.inserts,
        standalone_layers: read.standalone_layers,
    })
}

/// How much of the block structure a read reports alongside the geometry.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Structure {
    /// None at all: every insertion is merged into the layers.
    None,
    /// One entry per top-level insertion, holding its whole content.
    Flat,
    /// One entry per insertion, nested as in the drawing.
    Tree,
}

/// What a read resolved a document to.
struct ReadResult {
    /// Every entity, with insertions expanded.
    output: ReadOutput,
    /// One entry per top-level insertion, or empty when the caller did
    /// not ask for the structure.
    inserts: Vec<InsertNode>,
    /// Content outside blocks, grouped by layer, or empty when the caller
    /// did not ask for the structure.
    standalone_layers: Vec<(String, Geometry)>,
}

fn read_impl(data: &str, structure: Structure) -> RaygeoResult<ReadResult> {
    let items = tokenize(data)?;
    let sections = collect_sections(&items);
    let empty = Vec::new();
    let header = parse_header(sections.get("HEADER").unwrap_or(&empty));
    let has_header_section = sections.contains_key("HEADER");
    let units_to_mm = resolved_units_to_mm(&header, has_header_section);
    let styles = parse_styles(sections.get("TABLES").unwrap_or(&empty));
    let mut issues = Vec::new();
    let blocks = parse_blocks(
        sections.get("BLOCKS").unwrap_or(&empty),
        &styles,
        units_to_mm,
        &mut issues,
    );
    // The section's own SECTION record is metadata; only the records
    // after it are entities.
    let entity_records = sections.get("ENTITIES").map(Vec::as_slice);
    let content = parse_records(
        entity_records
            .map(|records| &records[1..])
            .unwrap_or(&empty),
        DMat4::IDENTITY,
        None,
        &styles,
        units_to_mm,
        &mut issues,
    );
    let resolved = resolve_blocks(content, &blocks, structure, &mut issues);
    let output =
        build_output(resolved.entities, &header, has_header_section, issues);
    Ok(ReadResult {
        output,
        inserts: resolved.inserts,
        standalone_layers: resolved.standalone_layers,
    })
}

impl InsertOutput {
    /// The same insertion with the content of every insertion it contains
    /// folded into its layers.
    fn from_node(node: InsertNode) -> Self {
        let mut layers = node.layers;
        for child in node.children {
            merge_layers(&mut layers, child.flattened_layers());
        }
        InsertOutput {
            block_name: node.block_name,
            layer: node.layer,
            transform: node.transform,
            layers,
        }
    }
}

impl InsertNode {
    /// The content of this insertion and of every insertion it contains,
    /// grouped by layer.
    fn flattened_layers(self) -> Vec<(String, Geometry)> {
        let mut layers = self.layers;
        for child in self.children {
            merge_layers(&mut layers, child.flattened_layers());
        }
        layers
    }
}

/// Merges `layers` into `into`, keeping the order in which each layer
/// first appears.
fn merge_layers(
    into: &mut Vec<(String, Geometry)>,
    layers: Vec<(String, Geometry)>,
) {
    for (name, geometry) in layers {
        let existing = into.iter_mut().find(|(existing, _)| *existing == name);
        if let Some((_, existing)) = existing {
            existing.extend(&geometry);
        } else {
            into.push((name, geometry));
        }
    }
}

/// Splits the file into sections, keyed by section name, each holding
/// that section's records.
fn collect_sections(items: &[Item]) -> HashMap<String, Vec<&[Item]>> {
    let mut sections: HashMap<String, Vec<&[Item]>> = HashMap::new();
    let records = split_records(items);
    let mut index = 0;
    while index < records.len() {
        let record = records[index];
        let is_section = record_type(record)
            .is_some_and(|kind| kind.eq_ignore_ascii_case("SECTION"));
        if !is_section {
            index += 1;
            continue;
        }
        let name = find(record, 2)
            .map(|item| item.as_str().to_uppercase())
            .unwrap_or_default();
        let body_start = index + 1;
        let mut body_end = body_start;
        while body_end < records.len() {
            let ends = record_type(records[body_end])
                .is_some_and(|kind| kind.eq_ignore_ascii_case("ENDSEC"));
            if ends {
                break;
            }
            body_end += 1;
        }
        // The SECTION record carries the section name and, for the
        // header, the first variable; the records up to ENDSEC carry the
        // rest. Both go into the section's list.
        let section = sections.entry(name).or_default();
        section.push(record);
        section.extend_from_slice(&records[body_start..body_end]);
        index = body_end + 1;
    }
    sections
}

/// Reads the header variables.
///
/// Header variables are not entities, so they do not start with code 0
/// and do not form records of their own. Each is introduced by a code 9
/// item naming it, followed by one or more value items.
fn parse_header(records: &[&[Item]]) -> DxfHeader {
    let mut header = DxfHeader::default();
    let mut ext_min: Option<glam::DVec2> = None;
    let mut ext_max: Option<glam::DVec2> = None;
    let mut pending: Option<glam::DVec2> = None;
    let mut current: Option<&str> = None;
    for item in records.iter().flat_map(|record| record.iter()) {
        if item.code == 9 {
            current = Some(item.as_str());
            pending = None;
            continue;
        }
        match current {
            Some("$INSUNITS") => header.insunits = item.as_i64_or(0),
            Some("$ACADVER") => header.acad_version = item.as_str().to_string(),
            Some(name @ ("$EXTMIN" | "$EXTMAX")) => {
                let point = pending.get_or_insert(DVec2::ZERO);
                match item.code {
                    10 => point.x = item.as_f64_or(0.0),
                    20 => {
                        point.y = item.as_f64_or(0.0);
                        if name == "$EXTMIN" {
                            ext_min = Some(*point);
                        } else {
                            ext_max = Some(*point);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if let (Some(min), Some(max)) = (ext_min, ext_max) {
        header.extents = Some(Rect::new(min.x, min.y, max.x, max.y));
    }
    header
}

/// Parses the BLOCKS section into named block definitions.
fn parse_blocks(
    records: &[&[Item]],
    styles: &HashMap<String, TextStyle>,
    units_to_mm: f64,
    issues: &mut Vec<String>,
) -> HashMap<String, Block> {
    let mut blocks = HashMap::new();
    let mut index = 0;
    while index < records.len() {
        let record = records[index];
        let is_block = record_type(record)
            .is_some_and(|kind| kind.eq_ignore_ascii_case("BLOCK"));
        if !is_block {
            index += 1;
            continue;
        }
        let name = find(record, 2)
            .map(|item| item.as_str().to_string())
            .unwrap_or_default();
        let base_point = DVec3::new(
            find(record, 10).map(|i| i.as_f64_or(0.0)).unwrap_or(0.0),
            find(record, 20).map(|i| i.as_f64_or(0.0)).unwrap_or(0.0),
            find(record, 30).map(|i| i.as_f64_or(0.0)).unwrap_or(0.0),
        );
        let body_start = index + 1;
        let mut body_end = body_start;
        while body_end < records.len() {
            let is_end = record_type(records[body_end])
                .is_some_and(|kind| kind.eq_ignore_ascii_case("ENDBLK"));
            if is_end {
                break;
            }
            body_end += 1;
        }
        let end = body_end.min(records.len());
        let content = parse_records(
            &records[body_start..end],
            DMat4::IDENTITY,
            None,
            styles,
            units_to_mm,
            issues,
        );
        let SectionContent { shapes, inserts } = content;
        let entities = shapes
            .into_iter()
            .map(|(layer, shape)| Entity { layer, shape })
            .collect();
        blocks.insert(
            name.clone(),
            Block {
                name,
                entities,
                inserts,
                base_point,
            },
        );
        index = end + 1;
    }
    blocks
}

/// The entities a drawing resolves to, and optionally the structure that
/// produced it.
struct ResolvedContent {
    /// Every entity, with insertions expanded.
    entities: Vec<Entity>,
    /// One entry per top-level insertion, or empty when the caller did
    /// not ask for the structure.
    inserts: Vec<InsertNode>,
    /// Content outside blocks, grouped by layer, or empty when the caller
    /// did not ask for the structure.
    standalone_layers: Vec<(String, Geometry)>,
}

/// Replaces each insertion with the block's entities, transformed into
/// world space.
///
/// Unless the caller asked for no structure at all, each top-level
/// insertion is also kept apart as a node, so the caller can treat its
/// block's content as one unit or walk the insertions it contains.
fn resolve_blocks(
    content: SectionContent,
    blocks: &HashMap<String, Block>,
    structure: Structure,
    issues: &mut Vec<String>,
) -> ResolvedContent {
    let mut out = Vec::new();
    let standalone: Vec<Entity> = content
        .shapes
        .into_iter()
        .map(|(layer, shape)| Entity { layer, shape })
        .collect();
    let standalone_layers = if structure == Structure::None {
        Vec::new()
    } else {
        group_entities_by_layer(&standalone)
    };
    out.extend(standalone);
    let mut expansion = Expansion {
        blocks,
        structure,
        issues,
    };
    let mut inserts = Vec::new();
    for (insert_layer, insert) in content.inserts {
        let mut stack = Vec::new();
        let mut placed = Vec::new();
        let node = expansion.insert(
            &insert,
            &insert_layer,
            DMat4::IDENTITY,
            &mut stack,
            &mut placed,
        );
        out.extend(placed);
        if structure != Structure::None {
            inserts.push(node);
        }
    }
    ResolvedContent {
        entities: out,
        inserts,
        standalone_layers,
    }
}

/// Groups world-space entities into one geometry per layer.
///
/// Layers keep the order in which they first appear, and layers that
/// draw nothing are left out.
fn group_entities_by_layer(entities: &[Entity]) -> Vec<(String, Geometry)> {
    let mut by_layer: HashMap<String, Geometry> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for entity in entities {
        let name = normalized_layer_name(&entity.layer);
        if !by_layer.contains_key(&name) {
            order.push(name.clone());
            by_layer.insert(name.clone(), Geometry::new());
        }
        if let Some(geo) = by_layer.get_mut(&name) {
            append_shape(geo, &entity.shape);
        }
    }
    let mut layers = Vec::new();
    for name in order {
        if let Some(geo) = by_layer.remove(&name) {
            if !geo.is_empty() {
                layers.push((name, geo));
            }
        }
    }
    layers
}

/// The layer name to report for an entity, using the default layer for
/// content that names none.
fn normalized_layer_name(name: &str) -> String {
    if name.is_empty() {
        DEFAULT_LAYER.to_string()
    } else {
        name.to_string()
    }
}

/// The layer an entity inside a block is drawn on.
///
/// Entities and nested insertions on layer `0` inherit the layer of the
/// insertion that brought the block in; everything else keeps its own.
fn inherited_layer(name: &str, insert_layer: &str) -> String {
    if name.is_empty() || name == "0" {
        insert_layer.to_string()
    } else {
        name.to_string()
    }
}

/// What an expansion of insertions reads from, and reports to.
struct Expansion<'a> {
    /// The blocks the drawing defines.
    blocks: &'a HashMap<String, Block>,
    /// How much of the insertion structure to report.
    structure: Structure,
    /// What could not be expanded.
    issues: &'a mut Vec<String>,
}

impl Expansion<'_> {
    /// Expands one insertion, recursing into blocks it contains.
    ///
    /// `parent_transform` maps the containing block's coordinates into
    /// world space. `stack` holds the blocks currently being expanded,
    /// so a block that (indirectly) inserts itself is reported instead
    /// of expanded.
    ///
    /// The content of the insertion and of every insertion it contains
    /// is appended to `out` in document order. The returned node keeps
    /// the entities the block draws itself apart from its child
    /// insertions. A read that asks for no structure gets the node bare,
    /// with only `out` filled. A block that cannot be expanded yields a
    /// bare node as well; the reason is added to the issues.
    fn insert(
        &mut self,
        insert: &Insert,
        insert_layer: &str,
        parent_transform: DMat4,
        stack: &mut Vec<String>,
        out: &mut Vec<Entity>,
    ) -> InsertNode {
        let keeps_structure = self.structure != Structure::None;
        let mut node = InsertNode {
            block_name: insert.block_name.clone(),
            layer: normalized_layer_name(insert_layer),
            transform: parent_transform * insert.transform,
            layers: Vec::new(),
            children: Vec::new(),
        };
        if stack.len() >= MAX_BLOCK_DEPTH {
            self.report(format!(
                "block nesting deeper than {MAX_BLOCK_DEPTH} levels"
            ));
            return node;
        }
        if stack.contains(&insert.block_name) {
            self.report(format!(
                "block '{}' is inserted circularly",
                insert.block_name
            ));
            return node;
        }
        let Some(block) = self.blocks.get(&insert.block_name) else {
            self.report(format!(
                "block '{}' is referenced but not defined",
                insert.block_name
            ));
            return node;
        };
        let local_transform = DMat4::from_translation(-block.base_point);
        let transform = parent_transform * insert.transform * local_transform;
        let mut own = Vec::with_capacity(block.entities.len());
        for entity in &block.entities {
            let layer = inherited_layer(&entity.layer, insert_layer);
            own.push(Entity {
                layer,
                shape: transform_shape(&entity.shape, transform),
            });
        }
        stack.push(insert.block_name.clone());
        let mut placed = Vec::new();
        for (nested_layer, nested) in &block.inserts {
            let layer = inherited_layer(nested_layer, insert_layer);
            let child =
                self.insert(nested, &layer, transform, stack, &mut placed);
            if keeps_structure {
                node.children.push(child);
            }
        }
        stack.pop();
        if keeps_structure {
            node.layers = group_entities_by_layer(&own);
        }
        out.extend(own);
        out.extend(placed);
        node
    }

    /// Adds a message to the issues, unless it is already there.
    fn report(&mut self, message: String) {
        push_issue(self.issues, message);
    }
}

fn push_issue(issues: &mut Vec<String>, message: String) {
    if !issues.contains(&message) {
        issues.push(message);
    }
}

fn build_output(
    entities: Vec<Entity>,
    header: &DxfHeader,
    has_header_section: bool,
    issues: Vec<String>,
) -> ReadOutput {
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    for entity in &entities {
        let (shape_min, shape_max) =
            crate::formats::dxf::shapes::shape_z_range(&entity.shape);
        min_z = min_z.min(shape_min);
        max_z = max_z.max(shape_max);
    }
    let mut bounds = Rect::new(
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    let layers = group_entities_by_layer(&entities);
    for (_, geo) in &layers {
        let rect = geo.rect();
        bounds.min.x = bounds.min.x.min(rect.min.x);
        bounds.min.y = bounds.min.y.min(rect.min.y);
        bounds.max.x = bounds.max.x.max(rect.max.x);
        bounds.max.y = bounds.max.y.max(rect.max.y);
    }
    if !bounds.min.x.is_finite() {
        bounds = Rect::new(0.0, 0.0, 0.0, 0.0);
    }
    if !min_z.is_finite() {
        min_z = 0.0;
        max_z = 0.0;
    }
    ReadOutput {
        layers,
        bounds,
        units_to_mm: resolved_units_to_mm(header, has_header_section),
        is_y_down: false,
        z_range: (min_z, max_z),
        issues,
    }
}
