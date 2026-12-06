use pyo3::prelude::*;
use pyo3_stub_gen::derive::{
    gen_stub_pyclass, gen_stub_pyclass_enum, gen_stub_pyfunction,
};

use crate::formats::svg::color::ColorAttr;
use crate::formats::svg::transform::parse_svg_transform;
use crate::formats::svg::{
    filter_svg_by_color, geometry_to_svg_path, parse_svg_path_data,
    svg_string_to_geometries, svg_string_to_geometries_by_color,
    svg_string_to_geometries_by_layer, svg_string_to_geometry,
    svg_string_to_geometry_by_color, svg_string_to_geometry_by_layer,
    svg_string_to_group_tree, GroupKey, SvgGroup, SvgShape,
};
use crate::geo::matrix::Matrix;
use crate::python::formats::svg::color::PyColorAttr;
use crate::python::geo::geometry::Geometry;

pub(crate) mod color;
pub(crate) mod length;
pub(crate) mod metadata;
pub(crate) mod transform;

pyo3_stub_gen::module_doc!("raygeo.formats.svg", "{}", MODULE_DOC);

pub(crate) const MODULE_DOC: &str = "\
SVG parsing and geometry extraction.

Extracts Geometry objects from SVG documents — as a flat list, grouped
by layer or by color, or as a tree of the document's groups — and
provides parsers for path data and transforms, length handling, metadata
extraction and path export.
";

#[gen_stub_pyfunction(
    python = r#"
    from raygeo.geo import Geometry

    def svg_string_to_geometries(
        svg_str: str,
        scale_x: float = 1.0,
        scale_y: float = 1.0,
    ) -> list[raygeo.geo.Geometry]:
        """Parse an SVG string and extract all path elements as Geometry objects.

        Recursively traverses the SVG XML tree, extracting d attributes
        from path elements and converting them to Geometry.

        :param svg_str: SVG document as a string.
        :param scale_x: X-axis scale factor for coordinate transform.
        :param scale_y: Y-axis scale factor for coordinate transform.
        :returns: List of Geometry objects from all path elements.
        :complexity: O(n) where n = size of SVG document
        """
"#,
    module = "raygeo.formats.svg"
)]
#[pyfunction(name = "svg_string_to_geometries")]
#[pyo3(signature = (svg_str, scale_x=1.0, scale_y=1.0))]
fn py_svg_string_to_geometries(
    svg_str: &str,
    scale_x: f64,
    scale_y: f64,
) -> PyResult<Vec<Geometry>> {
    let geos = svg_string_to_geometries(svg_str, scale_x, scale_y)?;
    Ok(geos.into_iter().map(|g| Geometry { inner: g }).collect())
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo

    def svg_string_to_geometry(
        svg_str: str,
        scale_x: float = 1.0,
        scale_y: float = 1.0,
    ) -> raygeo.geo.Geometry:
        """Parse an SVG string and merge all subpaths into a single Geometry.

        Like svg_string_to_geometries but returns one combined Geometry
        instead of a list, avoiding a Python-side merge loop.

        :param svg_str: SVG document as a string.
        :param scale_x: X-axis scale factor for coordinate transform.
        :param scale_y: Y-axis scale factor for coordinate transform.
        :returns: A single Geometry containing all paths.
        :complexity: O(n) where n = size of SVG document
        """
"#,
    module = "raygeo.formats.svg"
)]
#[pyfunction(name = "svg_string_to_geometry")]
#[pyo3(signature = (svg_str, scale_x=1.0, scale_y=1.0))]
fn py_svg_string_to_geometry(
    svg_str: &str,
    scale_x: f64,
    scale_y: f64,
) -> PyResult<Geometry> {
    let geo = svg_string_to_geometry(svg_str, scale_x, scale_y)?;
    Ok(Geometry { inner: geo })
}

#[gen_stub_pyfunction(
    python = r#"
    import numpy
    import numpy.typing
    from raygeo.geo import Geometry

    def parse_svg_path_data(
        path_data: str,
        transform: numpy.typing.NDArray[numpy.float64] | None = None,
        scale_x: float = 1.0,
        scale_y: float = 1.0,
    ) -> list[raygeo.geo.Geometry]:
        """Parse an SVG path d attribute into a list of Geometry objects.

        Supports M/m, L/l, H/h, V/v, C/c, Z/z commands.
        Cubic Bezier curves are flattened to line segments (20 steps).

        :param path_data: SVG path d attribute string.
        :param transform: 3x3 affine transformation matrix, or None for identity.
        :param scale_x: X-axis scale factor for coordinate transform.
        :param scale_y: Y-axis scale factor for coordinate transform.
        :returns: List of Geometry objects, one per subpath.
        :complexity: O(n) where n = length of path data
        """
"#,
    module = "raygeo.formats.svg"
)]
#[pyfunction(name = "parse_svg_path_data")]
#[pyo3(signature = (path_data, transform=None, scale_x=1.0, scale_y=1.0))]
fn py_parse_svg_path_data(
    py: Python<'_>,
    path_data: &str,
    transform: Option<&Bound<'_, PyAny>>,
    scale_x: f64,
    scale_y: f64,
) -> PyResult<Vec<Geometry>> {
    let matrix = if let Some(t) = transform {
        let numpy = py.import("numpy")?;
        let arr = numpy.call_method1("asarray", (t,))?;
        let flat: Vec<f64> = arr
            .call_method("flatten", (), None)?
            .call_method0("tolist")?
            .extract()?;
        // Flat array is in row-major order; convert to a Matrix
        Matrix::from_cols_array(&[
            flat.first().copied().unwrap_or(1.0),
            flat.get(1).copied().unwrap_or(0.0),
            flat.get(2).copied().unwrap_or(0.0),
            flat.get(3).copied().unwrap_or(0.0),
            flat.get(4).copied().unwrap_or(1.0),
            flat.get(5).copied().unwrap_or(0.0),
            flat.get(6).copied().unwrap_or(0.0),
            flat.get(7).copied().unwrap_or(0.0),
            flat.get(8).copied().unwrap_or(1.0),
        ])
    } else {
        parse_svg_transform("")
    };

    let geos = parse_svg_path_data(path_data, &matrix, scale_x, scale_y)?;
    Ok(geos.into_iter().map(|g| Geometry { inner: g }).collect())
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo

    def geometry_to_svg_path(
        geometry: raygeo.geo.Geometry,
        width: int,
        height: int,
    ) -> str:
        """Convert a normalized Geometry to an SVG path d attribute string.

        The geometry coordinates should be in normalized [0, 1] space.
        Coordinates are scaled to pixel dimensions via width and height,
        with the Y axis flipped (SVG Y increases downward).

        :param geometry: A Geometry object with normalized coordinates.
        :param width: Target pixel width.
        :param height: Target pixel height.
        :returns: SVG path d attribute string.
        :complexity: O(n) where n = number of commands
        """
"#,
    module = "raygeo.formats.svg"
)]
#[pyfunction(name = "geometry_to_svg_path")]
fn py_geometry_to_svg_path(
    geometry: &Geometry,
    width: i32,
    height: i32,
) -> String {
    geometry_to_svg_path(&geometry.inner, width, height)
}

#[gen_stub_pyfunction(
    python = r#"
    from raygeo.geo import Geometry

    def svg_string_to_geometries_by_layer(
        svg_str: str,
        scale_x: float = 1.0,
        scale_y: float = 1.0,
    ) -> list[tuple[str, list[raygeo.geo.Geometry]]]:
        """Extract geometries grouped by top-level <g> layer.

        Returns a list of (layer_id, geometries) tuples. Only top-level
        <g> elements with an id attribute are treated as layers.

        :param svg_str: SVG document as a string.
        :param scale_x: X-axis scale factor for coordinate transform.
        :param scale_y: Y-axis scale factor for coordinate transform.
        :returns: List of (layer_id, geometry_list) tuples.
        :complexity: O(n) where n = size of SVG document
        """
"#,
    module = "raygeo.formats.svg"
)]
#[pyfunction(name = "svg_string_to_geometries_by_layer")]
#[pyo3(signature = (svg_str, scale_x=1.0, scale_y=1.0))]
fn py_svg_string_to_geometries_by_layer(
    svg_str: &str,
    scale_x: f64,
    scale_y: f64,
) -> PyResult<Vec<(String, Vec<Geometry>)>> {
    let layers = svg_string_to_geometries_by_layer(svg_str, scale_x, scale_y)?;
    Ok(layers
        .into_iter()
        .map(|(id, geos)| {
            (
                id,
                geos.into_iter()
                    .map(|g| Geometry { inner: g })
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>())
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo

    def svg_string_to_geometry_by_layer(
        svg_str: str,
        scale_x: float = 1.0,
        scale_y: float = 1.0,
    ) -> list[tuple[str, raygeo.geo.Geometry]]:
        """Extract geometries grouped by layer, merged into one Geometry each.

        Like svg_string_to_geometries_by_layer but merges each layer's
        subpaths into a single Geometry, avoiding a Python merge loop.

        :param svg_str: SVG document as a string.
        :param scale_x: X-axis scale factor for coordinate transform.
        :param scale_y: Y-axis scale factor for coordinate transform.
        :returns: List of (layer_id, merged_geometry) tuples.
        :complexity: O(n) where n = size of SVG document
        """
"#,
    module = "raygeo.formats.svg"
)]
#[pyfunction(name = "svg_string_to_geometry_by_layer")]
#[pyo3(signature = (svg_str, scale_x=1.0, scale_y=1.0))]
fn py_svg_string_to_geometry_by_layer(
    svg_str: &str,
    scale_x: f64,
    scale_y: f64,
) -> PyResult<Vec<(String, Geometry)>> {
    let layers = svg_string_to_geometry_by_layer(svg_str, scale_x, scale_y)?;
    Ok(layers
        .into_iter()
        .map(|(id, g)| (id, Geometry { inner: g }))
        .collect())
}

#[gen_stub_pyfunction(
    python = r#"
    from raygeo.geo import Geometry

    def svg_string_to_geometries_by_color(
        svg_str: str,
        scale_x: float = 1.0,
        scale_y: float = 1.0,
        color_attr: raygeo.formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.FILL,
    ) -> list[tuple[str, list[raygeo.geo.Geometry]]]:
        """Extract geometries grouped by color.

        Walks the entire SVG tree and buckets shapes by their resolved
        fill/stroke color, applying SVG inheritance for presentation
        attributes. Bucket keys are lowercase #rrggbb hex strings; shapes
        with no usable color go into a '_no_color' bucket.

        :param svg_str: SVG document as a string.
        :param scale_x: X-axis scale factor for coordinate transform.
        :param scale_y: Y-axis scale factor for coordinate transform.
        :param color_attr: Color attribute to bucket by.
        :returns: List of (color_key, geometry_list) tuples.
        :complexity: O(n) where n = size of SVG document
        """
"#,
    module = "raygeo.formats.svg"
)]
#[pyfunction(name = "svg_string_to_geometries_by_color")]
#[pyo3(signature = (svg_str, scale_x=1.0, scale_y=1.0, color_attr=PyColorAttr::Fill))]
fn py_svg_string_to_geometries_by_color(
    svg_str: &str,
    scale_x: f64,
    scale_y: f64,
    color_attr: PyColorAttr,
) -> PyResult<Vec<(String, Vec<Geometry>)>> {
    let buckets = svg_string_to_geometries_by_color(
        svg_str,
        scale_x,
        scale_y,
        ColorAttr::from(color_attr),
    )?;
    Ok(buckets
        .into_iter()
        .map(|(key, geos)| {
            (
                key,
                geos.into_iter()
                    .map(|g| Geometry { inner: g })
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>())
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo

    def svg_string_to_geometry_by_color(
        svg_str: str,
        scale_x: float = 1.0,
        scale_y: float = 1.0,
        color_attr: raygeo.formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.FILL,
    ) -> list[tuple[str, raygeo.geo.Geometry]]:
        """Extract geometries grouped by color, merged into one Geometry each.

        Like svg_string_to_geometries_by_color but merges each color
        bucket's subpaths into a single Geometry, avoiding a Python merge
        loop.

        :param svg_str: SVG document as a string.
        :param scale_x: X-axis scale factor for coordinate transform.
        :param scale_y: Y-axis scale factor for coordinate transform.
        :param color_attr: Color attribute to bucket by.
        :returns: List of (color_key, merged_geometry) tuples.
        :complexity: O(n) where n = size of SVG document
        """
"#,
    module = "raygeo.formats.svg"
)]
#[pyfunction(name = "svg_string_to_geometry_by_color")]
#[pyo3(signature = (svg_str, scale_x=1.0, scale_y=1.0, color_attr=PyColorAttr::Fill))]
fn py_svg_string_to_geometry_by_color(
    svg_str: &str,
    scale_x: f64,
    scale_y: f64,
    color_attr: PyColorAttr,
) -> PyResult<Vec<(String, Geometry)>> {
    let buckets = svg_string_to_geometry_by_color(
        svg_str,
        scale_x,
        scale_y,
        ColorAttr::from(color_attr),
    )?;
    Ok(buckets
        .into_iter()
        .map(|(key, g)| (key, Geometry { inner: g }))
        .collect())
}

#[gen_stub_pyfunction(
    python = r#"
    def filter_svg_by_color(
        svg_str: str,
        color_key: str,
        color_attr: raygeo.formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.ANY,
    ) -> str:
        """Return a copy of the SVG containing only shapes of one color.

        Non-matching shapes are removed, preserving the rest of the
        document (groups, defs, namespaces) verbatim. Useful for
        rendering a color layer's base image.

        :param svg_str: SVG document as a string.
        :param color_key: Color bucket key to keep (e.g. '#ff0000' or
                          '_no_color').
        :param color_attr: Color attribute to bucket by.
        :returns: The filtered SVG document as a string.
        :complexity: O(n) where n = size of SVG document
        """
"#,
    module = "raygeo.formats.svg"
)]
#[pyfunction(name = "filter_svg_by_color")]
#[pyo3(signature = (svg_str, color_key, color_attr=PyColorAttr::Any))]
fn py_filter_svg_by_color(
    svg_str: &str,
    color_key: &str,
    color_attr: PyColorAttr,
) -> PyResult<String> {
    Ok(filter_svg_by_color(
        svg_str,
        ColorAttr::from(color_attr),
        color_key,
    )?)
}

/// How the layer key of a shape is chosen in a group tree.
///
/// The key is the bucket a shape's geometry is collected under, so that a
/// caller can turn each key into a layer.
#[gen_stub_pyclass_enum]
#[pyclass(module = "raygeo.formats.svg", name = "GroupKey", from_py_object)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PyGroupKey {
    /// The ``id`` of the top-level ``<g>`` the shape sits in, when it has
    /// one; an empty key for a shape outside every one.
    #[pyo3(name = "TOP_LEVEL_GROUP")]
    TopLevelGroup,
    /// The shape's color, chosen with the ``color_attr`` argument.
    #[pyo3(name = "COLOR")]
    Color,
}

impl From<PyGroupKey> for GroupKey {
    fn from(key: PyGroupKey) -> Self {
        match key {
            PyGroupKey::TopLevelGroup => GroupKey::TopLevelGroup,
            PyGroupKey::Color => GroupKey::Color,
        }
    }
}

#[pymethods]
impl PyGroupKey {
    fn __repr__(&self) -> String {
        match self {
            PyGroupKey::TopLevelGroup => "GroupKey.TOP_LEVEL_GROUP".to_string(),
            PyGroupKey::Color => "GroupKey.COLOR".to_string(),
        }
    }
}

/// One shape of an SVG document: the leaf of the group tree.
#[gen_stub_pyclass(module = "raygeo.formats.svg")]
#[pyclass(
    name = "SvgShape",
    skip_from_py_object,
    module = "raygeo.formats.svg"
)]
#[derive(Clone)]
pub struct PySvgShape {
    /// The ``id`` attribute, or an empty string when there is none.
    #[pyo3(get)]
    pub id: String,
    /// The Inkscape label, else the ``id``.
    #[pyo3(get)]
    pub label: String,
    /// The shape's geometry, in the document's own units.
    #[pyo3(get)]
    pub geometry: Geometry,
    /// The color of the shape's fill, as lowercase ``#rrggbb``, or
    /// ``None`` when it is absent or ``none``.
    #[pyo3(get)]
    pub fill_color: Option<String>,
    /// The color of the shape's stroke, as lowercase ``#rrggbb``, or
    /// ``None`` when it is absent or ``none``.
    ///
    /// Fill and stroke are reported apart because a path can be painted
    /// with two colors, and a color-keyed import makes each of them its
    /// own layer.
    #[pyo3(get)]
    pub stroke_color: Option<String>,
}

impl PySvgShape {
    fn from_core(shape: SvgShape) -> Self {
        PySvgShape {
            id: shape.id,
            label: shape.label,
            geometry: Geometry {
                inner: shape.geometry,
            },
            fill_color: shape.fill_color,
            stroke_color: shape.stroke_color,
        }
    }
}

/// One ``<g>`` element of an SVG document.
#[gen_stub_pyclass(module = "raygeo.formats.svg")]
#[pyclass(
    name = "SvgGroup",
    skip_from_py_object,
    module = "raygeo.formats.svg"
)]
#[derive(Clone)]
pub struct PySvgGroup {
    /// The ``id`` attribute, or an empty string for a group without one.
    #[pyo3(get)]
    pub id: String,
    /// The group's Inkscape label, else its ``id``.
    #[pyo3(get)]
    pub label: String,
    /// The shapes directly inside the group, outside every child group,
    /// as ``(layer_key, [shape, ...])`` pairs in key order. Each entry is
    /// one shape, so a caller can make each one its own object. A key
    /// appears only when it has shapes.
    #[pyo3(get)]
    pub buckets: Vec<(String, Vec<PySvgShape>)>,
    /// The groups directly inside it, in document order.
    #[pyo3(get)]
    pub children: Vec<PySvgGroup>,
}

impl PySvgGroup {
    fn from_core(group: SvgGroup) -> Self {
        PySvgGroup {
            id: group.id,
            label: group.label,
            buckets: group
                .buckets
                .into_iter()
                .map(|(key, shapes)| {
                    let shapes =
                        shapes.into_iter().map(PySvgShape::from_core).collect();
                    (key, shapes)
                })
                .collect(),
            children: group
                .children
                .into_iter()
                .map(PySvgGroup::from_core)
                .collect(),
        }
    }
}

/// The shapes outside every ``<g>`` and the groups directly inside the
/// document root, in document order.
type PyGroupTree = (Vec<(String, Vec<PySvgShape>)>, Vec<PySvgGroup>);

#[gen_stub_pyfunction(
    python = r#"
    import raygeo

    def svg_string_to_group_tree(
        svg_str: str,
        scale_x: float = 1.0,
        scale_y: float = 1.0,
        key: raygeo.formats.svg.GroupKey = raygeo.formats.svg.GroupKey.TOP_LEVEL_GROUP,
        color_attr: raygeo.formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.FILL,
    ) -> tuple[list[tuple[str, raygeo.geo.Geometry]], list[raygeo.formats.svg.SvgGroup]]:
        """Parse an SVG string, keeping the group structure of the document.

        Every ``<g>`` becomes one SvgGroup holding the shapes that sit
        directly inside it, outside every child group. Returns the shapes
        outside every ``<g>`` and the groups directly inside the root.

        Each shape is collected under a layer key, chosen with ``key``:
        the ``id`` of the top-level group it sits in (an empty key outside
        every one), or its color. A key appears only when it has geometry.

        A group without shapes and without groups of its own is left out.
        The shapes a ``<use>`` element references belong to the group
        holding the ``<use>``.

        :param svg_str: SVG document as a string.
        :param scale_x: X-axis scale factor for coordinate transform.
        :param scale_y: Y-axis scale factor for coordinate transform.
        :param key: Chooses the layer key of each shape.
        :param color_attr: The color to bucket by when ``key`` is
            ``GroupKey.COLOR``.
        :returns: The shapes outside every group and the root's groups.
        :complexity: O(n) where n = size of SVG document
        """
"#,
    module = "raygeo.formats.svg"
)]
#[pyfunction(name = "svg_string_to_group_tree")]
#[pyo3(signature = (
    svg_str,
    scale_x=1.0,
    scale_y=1.0,
    key=PyGroupKey::TopLevelGroup,
    color_attr=PyColorAttr::Fill
))]
fn py_svg_string_to_group_tree(
    svg_str: &str,
    scale_x: f64,
    scale_y: f64,
    key: PyGroupKey,
    color_attr: PyColorAttr,
) -> PyResult<PyGroupTree> {
    let (root, groups) = svg_string_to_group_tree(
        svg_str,
        scale_x,
        scale_y,
        GroupKey::from(key),
        ColorAttr::from(color_attr),
    )?;
    Ok((
        root.into_iter()
            .map(|(key, shapes)| {
                let shapes =
                    shapes.into_iter().map(PySvgShape::from_core).collect();
                (key, shapes)
            })
            .collect(),
        groups.into_iter().map(PySvgGroup::from_core).collect(),
    ))
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let svg_mod = PyModule::new(m.py(), "svg")?;

    svg_mod.setattr("__doc__", MODULE_DOC)?;

    svg_mod.add_class::<PyGroupKey>()?;
    svg_mod.add_class::<PySvgGroup>()?;
    svg_mod.add_class::<PySvgShape>()?;

    svg_mod.add_function(wrap_pyfunction!(
        py_svg_string_to_geometries,
        &svg_mod
    )?)?;
    svg_mod
        .add_function(wrap_pyfunction!(py_svg_string_to_geometry, &svg_mod)?)?;
    svg_mod
        .add_function(wrap_pyfunction!(py_parse_svg_path_data, &svg_mod)?)?;
    svg_mod
        .add_function(wrap_pyfunction!(py_geometry_to_svg_path, &svg_mod)?)?;
    svg_mod.add_function(wrap_pyfunction!(
        py_svg_string_to_geometries_by_layer,
        &svg_mod
    )?)?;
    svg_mod.add_function(wrap_pyfunction!(
        py_svg_string_to_geometry_by_layer,
        &svg_mod
    )?)?;
    svg_mod.add_function(wrap_pyfunction!(
        py_svg_string_to_geometries_by_color,
        &svg_mod
    )?)?;
    svg_mod.add_function(wrap_pyfunction!(
        py_svg_string_to_geometry_by_color,
        &svg_mod
    )?)?;
    svg_mod
        .add_function(wrap_pyfunction!(py_filter_svg_by_color, &svg_mod)?)?;
    svg_mod.add_function(wrap_pyfunction!(
        py_svg_string_to_group_tree,
        &svg_mod
    )?)?;

    length::register(&svg_mod)?;
    metadata::register(&svg_mod)?;
    transform::register(&svg_mod)?;
    color::register(&svg_mod)?;

    m.add_submodule(&svg_mod)?;

    let sys_modules = m.py().import("sys")?.getattr("modules")?;
    sys_modules.set_item("raygeo.formats.svg", &svg_mod)?;

    Ok(())
}
