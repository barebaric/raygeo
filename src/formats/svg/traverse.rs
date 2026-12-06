use crate::formats::svg::color::{
    resolve_bucket_paint, resolve_paint, ColorAttr, Paint,
};
use crate::formats::svg::parse_svg_path_data;
use crate::formats::svg::shape::{
    circle_to_d, ellipse_to_d, is_hidden, line_to_d, poly_to_d, rect_to_d,
};
use crate::formats::svg::transform::parse_svg_transform;
use crate::formats::svg::{GroupKey, SvgGroup, SvgShape};
use crate::geo::geometry::Geometry;
use crate::geo::matrix::Matrix;

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

const INKSCAPE_NS: &str = "http://www.inkscape.org/namespaces/inkscape";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

pub(crate) const NO_COLOR_BUCKET: &str = "_no_color";

/// Tags whose children are not rendered directly. They are only
/// rendered when referenced by a `<use>` element.
const NON_RENDERING_CONTAINERS: &[&str] = &["defs", "symbol"];

/// Resolve the target element ID from a `<use>` element's `href` or
/// `xlink:href` attribute, stripping the leading `#`.
fn resolve_use_href(node: roxmltree::Node) -> Option<String> {
    // roxmltree 0.21 also matches namespaced attributes by local name.
    let href = node
        .attributes()
        .find(|attr| attr.namespace().is_none() && attr.name() == "href")
        .map(|attr| attr.value())
        .or_else(|| node.attribute((XLINK_NS, "href")))?;
    Some(href.trim_start_matches('#').to_string())
}

/// Find the first element with the given `id` attribute in the document.
fn find_element_by_id<'a, 'input>(
    doc: &'a roxmltree::Document<'input>,
    id: &'a str,
) -> Option<roxmltree::Node<'a, 'input>> {
    doc.descendants()
        .find(|n| n.is_element() && n.attribute("id") == Some(id))
}

/// Check whether `tag` is a non-rendering container whose children
/// should be skipped during normal tree traversal.
fn is_non_rendering_container(tag: &str) -> bool {
    NON_RENDERING_CONTAINERS.contains(&tag)
}

/// Whether `tag` is a shape element: one that draws something itself.
fn is_shape(tag: &str) -> bool {
    matches!(
        tag,
        "path"
            | "rect"
            | "circle"
            | "ellipse"
            | "line"
            | "polyline"
            | "polygon"
    )
}

/// The `d` data of a shape element, converted from the attributes its
/// kind uses.
fn shape_path_data(node: roxmltree::Node) -> Option<String> {
    match node.tag_name().name() {
        "path" => node.attribute("d").map(String::from),
        "rect" => rect_to_d(&node),
        "circle" => circle_to_d(&node),
        "ellipse" => ellipse_to_d(&node),
        "line" => line_to_d(&node),
        "polyline" | "polygon" => poly_to_d(&node),
        _ => None,
    }
}

pub(crate) fn traverse(
    node: roxmltree::Node,
    parent_tfm: Matrix,
    geos: &mut Vec<Geometry>,
    scale_x: f64,
    scale_y: f64,
) {
    let mut visited = HashSet::new();
    traverse_impl(node, parent_tfm, geos, scale_x, scale_y, &mut visited);
}

fn traverse_impl(
    node: roxmltree::Node,
    parent_tfm: Matrix,
    geos: &mut Vec<Geometry>,
    scale_x: f64,
    scale_y: f64,
    visited: &mut HashSet<String>,
) {
    if is_hidden(&node) {
        return;
    }

    let local = parse_svg_transform(node.attribute("transform").unwrap_or(""));
    let combined = parent_tfm * local;

    match node.tag_name().name() {
        "use" => {
            if let Some(href) = resolve_use_href(node) {
                if !visited.contains(&href) {
                    let doc = node.document();
                    if let Some(target) = find_element_by_id(doc, &href) {
                        let x = node
                            .attribute("x")
                            .and_then(|v| v.parse::<f64>().ok())
                            .unwrap_or(0.0);
                        let y = node
                            .attribute("y")
                            .and_then(|v| v.parse::<f64>().ok())
                            .unwrap_or(0.0);
                        let use_tfm = combined * Matrix::from_translation(x, y);
                        visited.insert(href.clone());
                        traverse_impl(
                            target, use_tfm, geos, scale_x, scale_y, visited,
                        );
                        visited.remove(&href);
                    }
                }
            }
            return;
        }
        _ => {
            if is_shape(node.tag_name().name()) {
                if let Some(d) = shape_path_data(node) {
                    if let Ok(geometries) =
                        parse_svg_path_data(&d, &combined, scale_x, scale_y)
                    {
                        geos.extend(geometries);
                    }
                }
            }
        }
    }

    for child in node.children() {
        if child.is_element() {
            let tag = child.tag_name().name();
            if is_non_rendering_container(tag) {
                continue;
            }
            traverse_impl(child, combined, geos, scale_x, scale_y, visited);
        }
    }
}

/// Recursively walk the SVG tree, parsing shapes and accumulating
/// geometries keyed by their resolved color bucket. `mode` selects
/// which presentation attribute (`fill`, `stroke`, fill-else-stroke, or
/// `any`) determines the bucket. In `any` mode a shape whose fill differs
/// from its stroke lands in two buckets, one per color. Shapes for which
/// the chosen attribute is `none` (or wholly absent) go into the
/// [`NO_COLOR_BUCKET`].
pub(crate) fn traverse_by_color(
    node: roxmltree::Node,
    parent_tfm: Matrix,
    mode: ColorAttr,
    buckets: &mut std::collections::BTreeMap<String, Vec<Geometry>>,
    scale_x: f64,
    scale_y: f64,
) {
    let mut visited = HashSet::new();
    traverse_by_color_impl(
        node,
        parent_tfm,
        mode,
        buckets,
        scale_x,
        scale_y,
        &mut visited,
    );
}

fn traverse_by_color_impl(
    node: roxmltree::Node,
    parent_tfm: Matrix,
    mode: ColorAttr,
    buckets: &mut std::collections::BTreeMap<String, Vec<Geometry>>,
    scale_x: f64,
    scale_y: f64,
    visited: &mut HashSet<String>,
) {
    if is_hidden(&node) {
        return;
    }

    let local = parse_svg_transform(node.attribute("transform").unwrap_or(""));
    let combined = parent_tfm * local;

    let tag = node.tag_name().name();

    if tag == "use" {
        if let Some(href) = resolve_use_href(node) {
            if !visited.contains(&href) {
                let doc = node.document();
                if let Some(target) = find_element_by_id(doc, &href) {
                    let x = node
                        .attribute("x")
                        .and_then(|v| v.parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let y = node
                        .attribute("y")
                        .and_then(|v| v.parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let use_tfm = combined * Matrix::from_translation(x, y);
                    visited.insert(href.clone());
                    traverse_by_color_impl(
                        target, use_tfm, mode, buckets, scale_x, scale_y,
                        visited,
                    );
                    visited.remove(&href);
                }
            }
        }
        return;
    }

    if is_shape(tag) {
        let bucket_keys = bucket_keys_for(node, mode);
        for key in bucket_keys {
            add_to_bucket(node, combined, &key, buckets, scale_x, scale_y);
        }
    }

    for child in node.children() {
        if child.is_element() {
            let child_tag = child.tag_name().name();
            if is_non_rendering_container(child_tag) {
                continue;
            }
            traverse_by_color_impl(
                child, combined, mode, buckets, scale_x, scale_y, visited,
            );
        }
    }
}

/// Compute the bucket key(s) a shape belongs to for the given mode.
///
/// In [`ColorAttr::Any`] mode the shape is bucketed by both its fill and
/// its stroke when they differ, producing two buckets.
fn bucket_keys_for(node: roxmltree::Node, mode: ColorAttr) -> Vec<String> {
    if mode == ColorAttr::Any {
        let fill_key = paint_color_key(resolve_paint(node, "fill"));
        let stroke_key = paint_color_key(resolve_paint(node, "stroke"));
        let mut keys: Vec<String> = Vec::new();
        if let Some(key) = &fill_key {
            keys.push(key.clone());
        }
        if let Some(key) = &stroke_key {
            if stroke_key != fill_key {
                keys.push(key.clone());
            }
        }
        if keys.is_empty() {
            keys.push(NO_COLOR_BUCKET.to_string());
        }
        return keys;
    }

    let key = match resolve_bucket_paint(node, mode) {
        Some(Paint::Color(c)) => {
            format!("#{:02x}{:02x}{:02x}", c.red, c.green, c.blue)
        }
        _ => NO_COLOR_BUCKET.to_string(),
    };
    vec![key]
}

/// Convert a resolved paint to a lowercase `#rrggbb` bucket key, or `None`
/// when the paint is absent or `none`.
fn paint_color_key(paint: Option<Paint>) -> Option<String> {
    match paint {
        Some(Paint::Color(c)) => {
            Some(format!("#{:02x}{:02x}{:02x}", c.red, c.green, c.blue))
        }
        _ => None,
    }
}

/// Parse a shape's `d` data and append it to the given bucket.
fn add_to_bucket(
    node: roxmltree::Node,
    combined: Matrix,
    key: &str,
    buckets: &mut std::collections::BTreeMap<String, Vec<Geometry>>,
    scale_x: f64,
    scale_y: f64,
) {
    let entry = buckets.entry(key.to_string()).or_default();
    if let Some(d) = shape_path_data(node) {
        if let Ok(g) = parse_svg_path_data(&d, &combined, scale_x, scale_y) {
            entry.extend(g);
        }
    }
}

// ── Group tree extraction ─────────────────────────────────────────

/// The shapes collected per layer key, each one kept separate.
///
/// A group's list holds one entry per shape drawn directly inside it, so
/// a caller can turn each shape into its own object instead of one
/// merged picture for the whole group.
type ShapeBuckets = BTreeMap<String, Vec<SvgShape>>;

/// Walks the SVG tree keeping the group structure it finds.
///
/// Every `<g>` becomes one group holding the shapes directly inside it,
/// including a group that draws nothing: the file states it, so the
/// structure reports it. The definition a `<use>` references is not part
/// of that structure, so its shapes belong to the group holding the
/// `<use>`.
struct GroupWalk {
    key: GroupKey,
    color_attr: ColorAttr,
    scale_x: f64,
    scale_y: f64,
    visited: HashSet<String>,
}

/// Walks the SVG tree keeping its group structure. Returns the shapes
/// outside every `<g>` and the groups directly inside the root, each with
/// its geometry per layer key.
pub(crate) fn traverse_group_tree(
    root: roxmltree::Node,
    key: GroupKey,
    color_attr: ColorAttr,
    scale_x: f64,
    scale_y: f64,
) -> (Vec<(String, Vec<SvgShape>)>, Vec<SvgGroup>) {
    let mut walk = GroupWalk {
        key,
        color_attr,
        scale_x,
        scale_y,
        visited: HashSet::new(),
    };
    let mut buckets = ShapeBuckets::new();
    let mut children = Vec::new();
    if !is_hidden(&root) {
        walk.children_of(
            root,
            Matrix::identity(),
            "",
            &mut buckets,
            &mut children,
        );
    }
    (finish_buckets(buckets), children)
}

/// The buckets of a group or of the document root, without the keys that
/// collected nothing.
fn finish_buckets(buckets: ShapeBuckets) -> Vec<(String, Vec<SvgShape>)> {
    buckets
        .into_iter()
        .map(|(key, shapes)| {
            let kept: Vec<SvgShape> = shapes
                .into_iter()
                .filter(|shape| !shape.geometry.is_empty())
                .collect();
            (key, kept)
        })
        .filter(|(_, shapes)| !shapes.is_empty())
        .collect()
}

/// The name a group is known by: its Inkscape label, else its `id`.
/// The name a shape is known by: its Inkscape label, else its `id`.
fn shape_label(node: roxmltree::Node, id: &str) -> String {
    node.attribute((INKSCAPE_NS, "label"))
        .or_else(|| node.attribute("label"))
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .unwrap_or(id)
        .to_string()
}

fn group_label(node: roxmltree::Node, id: &str) -> String {
    node.attribute((INKSCAPE_NS, "label"))
        .or_else(|| node.attribute("label"))
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .unwrap_or(id)
        .to_string()
}

impl GroupWalk {
    /// Places each element child of `node`. A group becomes a group of
    /// its own, a shape or a `<use>` joins `buckets`, and any other
    /// container is transparent: its children are placed as if they were
    /// `node`'s own.
    ///
    /// `layer_key` is the key of the top-level group the content sits in,
    /// or empty outside every one. A group is top-level when `node` is
    /// the document root.
    fn children_of(
        &mut self,
        node: roxmltree::Node,
        parent_tfm: Matrix,
        layer_key: &str,
        buckets: &mut ShapeBuckets,
        children: &mut Vec<SvgGroup>,
    ) {
        let is_root = node.tag_name().name() == "svg";
        for child in node.children() {
            if !child.is_element() || is_hidden(&child) {
                continue;
            }
            let tag = child.tag_name().name();
            if is_non_rendering_container(tag) {
                continue;
            }
            let local =
                parse_svg_transform(child.attribute("transform").unwrap_or(""));
            let combined = parent_tfm * local;
            if tag == "g" {
                let id = child.attribute("id").unwrap_or("");
                let key = if is_root && !id.is_empty() {
                    id
                } else {
                    layer_key
                };
                let group = self.group(child, id, combined, key);
                children.push(group);
            } else if tag == "use" {
                self.expand_use(child, combined, layer_key, buckets);
            } else if is_shape(tag) {
                self.add_shape(child, combined, layer_key, buckets);
            } else {
                self.children_of(child, combined, layer_key, buckets, children);
            }
        }
    }

    /// One `<g>` element: the shapes directly inside it, and its groups.
    fn group(
        &mut self,
        node: roxmltree::Node,
        id: &str,
        tfm: Matrix,
        layer_key: &str,
    ) -> SvgGroup {
        let mut group = SvgGroup {
            id: id.to_string(),
            label: group_label(node, id),
            buckets: Vec::new(),
            children: Vec::new(),
        };
        let mut buckets = ShapeBuckets::new();
        self.children_of(
            node,
            tfm,
            layer_key,
            &mut buckets,
            &mut group.children,
        );
        group.buckets = finish_buckets(buckets);
        group
    }

    /// Collects the shapes a `<use>` element references into `buckets`.
    fn expand_use(
        &mut self,
        node: roxmltree::Node,
        tfm: Matrix,
        layer_key: &str,
        buckets: &mut ShapeBuckets,
    ) {
        let Some(href) = resolve_use_href(node) else {
            return;
        };
        if self.visited.contains(&href) {
            return;
        }
        let doc = node.document();
        let Some(target) = find_element_by_id(doc, &href) else {
            return;
        };
        if is_hidden(&target) {
            return;
        }
        let x = node
            .attribute("x")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        let y = node
            .attribute("y")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        let use_tfm = tfm * Matrix::from_translation(x, y);
        self.visited.insert(href.clone());
        self.flatten(target, use_tfm, layer_key, buckets);
        self.visited.remove(&href);
    }

    /// Collects every shape below `node` into `buckets`, whatever groups
    /// it passes through.
    fn flatten(
        &mut self,
        node: roxmltree::Node,
        parent_tfm: Matrix,
        layer_key: &str,
        buckets: &mut ShapeBuckets,
    ) {
        if is_hidden(&node) {
            return;
        }
        let local =
            parse_svg_transform(node.attribute("transform").unwrap_or(""));
        let combined = parent_tfm * local;
        let tag = node.tag_name().name();
        if tag == "use" {
            self.expand_use(node, combined, layer_key, buckets);
        } else if is_shape(tag) {
            self.add_shape(node, combined, layer_key, buckets);
        } else {
            for child in node.children() {
                let child_tag = child.tag_name().name();
                if child.is_element() && !is_non_rendering_container(child_tag)
                {
                    self.flatten(child, combined, layer_key, buckets);
                }
            }
        }
    }

    /// Adds one shape to the bucket of each of its layer keys.
    fn add_shape(
        &mut self,
        node: roxmltree::Node,
        combined: Matrix,
        layer_key: &str,
        buckets: &mut ShapeBuckets,
    ) {
        // Fill and stroke travel on the shape itself, so a caller can
        // group by color without reading the document a second time:
        // reading it again would give the shapes in bucket order, and
        // the order a document draws in is its content.
        let fill_color = paint_color_key(resolve_paint(node, "fill"));
        let stroke_color = paint_color_key(resolve_paint(node, "stroke"));
        let keys: Vec<String> = match self.key {
            GroupKey::TopLevelGroup => vec![layer_key.to_string()],
            GroupKey::Color => bucket_keys_for(node, self.color_attr),
        };
        let Some(d) = shape_path_data(node) else {
            return;
        };
        let Ok(geometries) =
            parse_svg_path_data(&d, &combined, self.scale_x, self.scale_y)
        else {
            return;
        };
        let mut merged = Geometry::new();
        for geometry in &geometries {
            merged.extend(geometry);
        }
        let id = node.attribute("id").unwrap_or("").to_string();
        let shape = SvgShape {
            id: id.clone(),
            label: shape_label(node, &id),
            geometry: merged,
            fill_color,
            stroke_color,
        };
        for key in keys {
            buckets.entry(key).or_default().push(shape.clone());
        }
    }
}

/// Recursively collect the byte ranges of shape elements whose resolved
/// color bucket does not include `color_key`.
///
/// The collected ranges can be sliced out of the original SVG string to
/// leave only shapes of the requested color, preserving all surrounding
/// structure (groups, defs, namespaces) untouched.
pub(crate) fn collect_color_remove_ranges(
    node: roxmltree::Node,
    mode: ColorAttr,
    color_key: &str,
    remove: &mut Vec<Range<usize>>,
) {
    let mut visited = HashSet::new();
    collect_color_remove_ranges_impl(
        node,
        mode,
        color_key,
        remove,
        &mut visited,
    );
}

fn collect_color_remove_ranges_impl(
    node: roxmltree::Node,
    mode: ColorAttr,
    color_key: &str,
    remove: &mut Vec<Range<usize>>,
    visited: &mut HashSet<String>,
) {
    if is_hidden(&node) {
        return;
    }

    let tag = node.tag_name().name();

    if tag == "use" {
        if let Some(href) = resolve_use_href(node) {
            if !visited.contains(&href) {
                visited.insert(href.clone());
                let doc = node.document();
                if let Some(target) = find_element_by_id(doc, &href) {
                    if !subtree_matches_color(target, mode, color_key, visited)
                    {
                        remove.push(node.range());
                    }
                }
                visited.remove(&href);
            }
        }
        return;
    }

    if is_shape(tag) {
        let keys = bucket_keys_for(node, mode);
        if !keys.iter().any(|k| k == color_key) {
            remove.push(node.range());
        }
    }

    for child in node.children() {
        if child.is_element() {
            let child_tag = child.tag_name().name();
            if is_non_rendering_container(child_tag) {
                continue;
            }
            collect_color_remove_ranges_impl(
                child, mode, color_key, remove, visited,
            );
        }
    }
}

/// Check whether any shape in the subtree rooted at `node` resolves to
/// `color_key`. Used to decide whether a `<use>` element should be kept
/// when filtering by color.
fn subtree_matches_color(
    node: roxmltree::Node,
    mode: ColorAttr,
    color_key: &str,
    visited: &mut HashSet<String>,
) -> bool {
    if is_hidden(&node) {
        return false;
    }

    let tag = node.tag_name().name();

    if tag == "use" {
        if let Some(href) = resolve_use_href(node) {
            if !visited.contains(&href) {
                visited.insert(href.clone());
                let doc = node.document();
                if let Some(target) = find_element_by_id(doc, &href) {
                    let found =
                        subtree_matches_color(target, mode, color_key, visited);
                    visited.remove(&href);
                    if found {
                        return true;
                    }
                }
            }
        }
        return false;
    }

    if is_shape(tag) {
        let keys = bucket_keys_for(node, mode);
        if keys.iter().any(|k| k == color_key) {
            return true;
        }
    }

    for child in node.children() {
        if child.is_element() {
            let child_tag = child.tag_name().name();
            if is_non_rendering_container(child_tag) {
                continue;
            }
            if subtree_matches_color(child, mode, color_key, visited) {
                return true;
            }
        }
    }

    false
}
